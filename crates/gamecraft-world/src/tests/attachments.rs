//! Attachments: where a two-deep chain lands (the composed transform, to a micrometre and a
//! hundredth of a degree, with a socket turned 90 degrees about the length axis), the checks of
//! the tree, the file format with and without attachments, and what gives no place.

use crate::attachments::{
    Attachment, Attachment as A, AttachmentCollider, DrawDistance, Factors, MAX_ATTACHMENT_DEPTH,
    MAX_ATTACHMENTS, MAX_HIDDEN_NODES, MAX_NODE_NAME_CHARS, SOCKET_PREFIX, Socket, Sockets,
    collider, collider_below, collider_orientation, entity_frame, frame_below, hidden_nodes,
    hidden_nodes_in, in_the_way, is_node_name, is_socket_name, list_sockets, place, shown,
    shown_in, socket_frame, socket_name_of, socket_place, visit_assets, visit_colliders,
    visit_colliders_below, walk, walk_in,
};
use crate::{Component, EntityDraft, Model, World};
use gamecraft_math::{DMat4, DQuat, DVec3, Portable, deg_to_rad};
use std::collections::BTreeMap;

/// A socket at `position`, turned by the unit quaternion `rotation` (`[x, y, z, w]`).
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

/// A turn of 90 degrees about +Z (the length axis of a mount).
const ROLL_Z: [f64; 4] = [
    0.0,
    0.0,
    std::f64::consts::FRAC_1_SQRT_2,
    std::f64::consts::FRAC_1_SQRT_2,
];
/// No turn at all.
const IDENTITY: [f64; 4] = [0.0, 0.0, 0.0, 1.0];

/// A base with `rail_top` (on top, rolled 90 degrees) and `rail_left`, and an adapter with
/// `top` a little forward and up.
fn sockets() -> Sockets {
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
    ]
    .into_iter()
    .collect()
}

/// The base with an adapter (scale 2) on `rail_top` that carries an optic (scale 0.5) on `top`.
fn chain() -> Model {
    Model {
        attachments: vec![Attachment {
            socket: "rail_top".to_string(),
            asset: "models/adapter.glb".to_string(),
            scale: 2.0,
            draw_distance: DrawDistance::Own,
            silences_db: None,
            held_view: None,
            collider: None,
            mass_kg: None,
            recoil_scale: None,
            sway_scale: None,
            aim_zoom: None,
            attachments: vec![Attachment {
                socket: "top".to_string(),
                asset: "models/optic.glb".to_string(),
                scale: 0.5,
                attachments: Vec::new(),
                draw_distance: DrawDistance::Own,
                silences_db: None,
                held_view: None,
                collider: None,
                mass_kg: None,
                recoil_scale: None,
                sway_scale: None,
                aim_zoom: None,
            }],
        }],
        ..Model::of("models/base.glb")
    }
}

/// The entity of the tests: at [10, 0, 20], turned 30 degrees, its model twice as large, its
/// sockets measured.
fn rifle(world: &mut World) -> crate::Entity {
    world
        .add_entity(EntityDraft {
            name: "Rifle".into(),
            position: [10.0, 0.0, 20.0],
            rotation_y_deg: 30.0,
            components: vec![Component::Model(Model {
                scale: 2.0,
                ..chain()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    world.set_model_sockets(sockets());
    world.entity(crate::EntityId(1)).unwrap().clone()
}

/// The assets of every attachment of `model`, depth first, as `visit_assets` visits them.
fn assets(model: &Model) -> Vec<String> {
    let mut out = Vec::new();
    visit_assets(model, &mut |a| out.push(a.to_string()));
    out
}

#[test]
fn every_attachment_s_asset_is_visited_in_the_order_of_the_file() {
    // The chain of the tests: the adapter on `rail_top`, the optic on its `top`; the model's
    // own asset is not among them.
    let mut model = chain();
    assert_eq!(assets(&model), ["models/adapter.glb", "models/optic.glb"]);
    // A second on the base, after the first branch; an asset mounted twice is visited twice.
    model
        .attachments
        .push(Attachment::new("rail_left", "models/adapter.glb"));
    assert_eq!(
        assets(&model),
        [
            "models/adapter.glb",
            "models/optic.glb",
            "models/adapter.glb"
        ]
    );
    assert_eq!(assets(&Model::of("models/base.glb")), Vec::<String>::new());
}

fn close(a: f64, b: f64, tolerance: f64) -> bool {
    (a - b).abs() <= tolerance
}

#[test]
fn a_two_deep_chain_lands_at_the_composed_transform() {
    let mut world = World::new("w", 1);
    let rifle = rifle(&mut world);
    let model = rifle.model().unwrap();
    let sockets = world.all_model_sockets();

    // Depth 1: on top of the base, at the model's scale, rolled 90 degrees, turned with it.
    let adapter = place(&rifle, model, sockets, &["rail_top".to_string()]).unwrap();
    for k in 0..3 {
        assert!(
            close(adapter.position[k], [10.0, 2.0, 20.0][k], 1e-9),
            "{adapter:?}"
        );
        assert!(close(adapter.scale.unwrap()[k], 4.0, 1e-9), "{adapter:?}");
    }
    // The entity's yaw and the socket's roll: ry(30) * rz(90), its parts from the half angles.
    let (s, c) = deg_to_rad(15.0).psin_cos();
    let want = [
        s * std::f64::consts::FRAC_1_SQRT_2,
        s * std::f64::consts::FRAC_1_SQRT_2,
        c * std::f64::consts::FRAC_1_SQRT_2,
        c * std::f64::consts::FRAC_1_SQRT_2,
    ];
    for k in 0..4 {
        assert!(close(adapter.rotation[k], want[k], 1e-12), "{adapter:?}");
    }
    // The same composed with glam, operation for operation: the same bits.
    let frame = DMat4::from_scale_rotation_translation(
        DVec3::splat(2.0),
        DQuat::from_rotation_y(deg_to_rad(30.0)),
        DVec3::new(10.0, 0.0, 20.0),
    );
    let with_glam = frame
        * DMat4::from_rotation_translation(
            DQuat::from_xyzw(ROLL_Z[0], ROLL_Z[1], ROLL_Z[2], ROLL_Z[3]),
            DVec3::new(0.0, 1.0, 0.0),
        )
        * DMat4::from_scale(DVec3::splat(2.0));
    assert_eq!(adapter.matrix, with_glam.to_cols_array());

    // Depth 2: on the adapter's `top`, in the adapter's (rolled) frame, half the adapter's size.
    let optic = place(
        &rifle,
        model,
        sockets,
        &["rail_top".to_string(), "top".to_string()],
    )
    .unwrap();
    // The roll turns the adapter's +y (0.05 up) into the base's -x, before the entity's yaw:
    // to a millimetre, 10 + 4 (0.05 sin30 + 0.2 cos30), 2, 20 + 4 (-0.05 cos30 + 0.2 sin30).
    assert!(close(optic.position[0], 10.2268, 1e-3), "{optic:?}");
    assert!(close(optic.position[1], 2.0, 1e-3), "{optic:?}");
    assert!(close(optic.position[2], 20.7928, 1e-3), "{optic:?}");
    for k in 0..3 {
        assert!(close(optic.scale.unwrap()[k], 2.0, 1e-9), "{optic:?}");
    }
    for k in 0..4 {
        assert!(close(optic.rotation[k], want[k], 1e-12), "{optic:?}");
    }
    let with_glam2 = with_glam
        * DMat4::from_rotation_translation(
            DQuat::from_xyzw(IDENTITY[0], IDENTITY[1], IDENTITY[2], IDENTITY[3]),
            DVec3::new(0.0, 0.05, 0.2),
        )
        * DMat4::from_scale(DVec3::splat(0.5));
    assert_eq!(optic.matrix, with_glam2.to_cols_array());
    // What is reported is read from the composed frame's own terms: the translation, the
    // turns (the entity's yaw and the sockets' turns, multiplied), and the lengths of the
    // frame's axes, which are a scale along the attachment's own axes when they are at right
    // angles (a decomposition of the frame agrees to the last bit of a double here).
    let (s2, r2, t2) = with_glam2.to_scale_rotation_translation();
    assert_eq!(optic.position, t2.to_array());
    assert_eq!(
        optic.rotation,
        (DQuat::from_rotation_y(deg_to_rad(30.0)) * DQuat::from_array(ROLL_Z)).to_array()
    );
    for k in 0..3 {
        assert!(
            close(optic.scale.unwrap()[k], s2.to_array()[k], 1e-12),
            "{optic:?}"
        );
        assert!(
            close(optic.rotation[k], r2.to_array()[k], 1e-12),
            "{optic:?}"
        );
    }
}

/// Below a model that is not an entity's own (a slot's model, which is no attachment of the
/// entity's), the frame of a chain is the one `place` composes for the entity's own model
/// without the entity's frame: the same bits, level for level.
#[test]
fn a_chain_below_a_foreign_model_is_place_without_the_entity() {
    let mut world = World::new("w", 1);
    let rifle = rifle(&mut world);
    let model = rifle.model().unwrap();
    let sockets = world.all_model_sockets();
    let own = entity_frame(&rifle, model).inverse();
    let one = ["rail_top".to_string()];
    let two = ["rail_top".to_string(), "top".to_string()];
    for path in [&one[..], &two[..]] {
        let placed = place(&rifle, model, sockets, path).unwrap();
        let below = frame_below(&model.asset, &model.attachments, sockets, path).unwrap();
        // The same bits up to round-off: the two paths multiply in another order.
        for (a, b) in std::iter::zip(
            below.to_cols_array(),
            (own * DMat4::from_cols_array(&placed.matrix)).to_cols_array(),
        ) {
            assert!((a - b).abs() < 1e-9, "{path:?}: {a} against {b}");
        }
    }
    // The model itself; a path that names no attachment; a socket nobody measured.
    assert_eq!(
        frame_below(&model.asset, &model.attachments, sockets, &[]).unwrap(),
        DMat4::IDENTITY
    );
    assert!(frame_below(&model.asset, &model.attachments, sockets, &["nope".into()]).is_none());
    let mut unmeasured = sockets.clone();
    unmeasured.remove("models/adapter.glb");
    assert!(frame_below(&model.asset, &model.attachments, &unmeasured, &two).is_none());
    assert_eq!(walk_in(&model.attachments, &two).unwrap().len(), 2);
    assert!(walk_in(&model.attachments, &["rail_left".into()]).is_none());
    // What is shown below it, and what is hidden on it, as for an entity's own model.
    assert_eq!(shown_in(&model.attachments), shown(model));
    assert_eq!(
        hidden_nodes_in(&model.asset, &model.attachments, sockets),
        hidden_nodes(model, sockets, &[])
    );
    assert_eq!(
        hidden_nodes_in(
            "models/adapter.glb",
            &model.attachments[0].attachments,
            sockets
        ),
        hidden_nodes(model, sockets, &one)
    );
}

/// A socket's rest frame is where a mount on it lands before its own scale: `socket_place` is
/// `place` with that scale taken off, on a chain too, bitwise; its scale is the entity's and
/// the chain's mounts' (the optic on the rail is twice the size), not the mount's own; a
/// socket nothing is mounted on has one as well, where `place` has nothing; an empty path, or
/// a name that is no socket, none.
#[test]
fn a_socket_is_placed_where_a_mount_on_it_lands() {
    let mut world = World::new("w", 1);
    let rifle = rifle(&mut world);
    let model = rifle.model().unwrap();
    let sockets = world.all_model_sockets();
    let one = ["rail_top".to_string()];
    let two = ["rail_top".to_string(), "top".to_string()];
    for (path, scale) in [(&one[..], 2.0), (&two[..], 0.5)] {
        let placed = place(&rifle, model, sockets, path).unwrap();
        let socket = socket_place(&rifle, model, sockets, path).unwrap();
        assert_eq!(socket.position, placed.position, "{path:?}");
        assert_eq!(socket.rotation, placed.rotation, "{path:?}");
        // The scale without the mount's own, up to round-off.
        let (Some([a, b, c]), Some([x, y, z])) = (socket.scale, placed.scale) else {
            panic!()
        };
        for (without, with) in [(a, x), (b, y), (c, z)] {
            assert!(
                (without - with / scale).abs() < 1e-9,
                "{path:?}: {without} against {with} over {scale}"
            );
        }
        let expected =
            DMat4::from_cols_array(&socket.matrix) * DMat4::from_scale(DVec3::splat(scale));
        assert_eq!(expected.to_cols_array(), placed.matrix, "{path:?}");
    }
    // A socket nothing is mounted on: its frame, as the entity's frame and the socket's make it.
    let left = ["rail_left".to_string()];
    assert!(place(&rifle, model, sockets, &left).is_none());
    let socket = socket_place(&rifle, model, sockets, &left).unwrap();
    let expected = entity_frame(&rifle, model) * socket_frame(&sockets[&model.asset]["rail_left"]);
    assert_eq!(socket.matrix, expected.to_cols_array());
    // Nothing: an empty path, a name that is no socket, one below a chain.
    assert!(socket_place(&rifle, model, sockets, &[]).is_none());
    assert!(socket_place(&rifle, model, sockets, &["nope".into()]).is_none());
    assert!(socket_place(&rifle, model, sockets, &["rail_top".into(), "nope".into()]).is_none());
}

#[test]
fn what_gives_no_place() {
    let mut world = World::new("w", 1);
    let rifle = rifle(&mut world);
    let model = rifle.model().unwrap();
    let sockets = world.all_model_sockets();
    // No path: the entity itself is not an attachment.
    assert!(place(&rifle, model, sockets, &[]).is_none());
    // A socket nobody mounted anything on, a wrong name, a wrong second step.
    assert!(place(&rifle, model, sockets, &["rail_left".to_string()]).is_none());
    assert!(
        place(
            &rifle,
            model,
            sockets,
            &["rail_top".to_string(), "side".to_string()]
        )
        .is_none()
    );
    // The walk and the accessor agree with the tree.
    assert_eq!(walk(model, &[]).unwrap().len(), 0);
    assert_eq!(walk(model, &["rail_top".to_string()]).unwrap().len(), 1);
    assert!(
        model
            .attachment(&["rail_top".to_string(), "top".to_string()])
            .is_some()
    );
    assert!(model.attachment(&["top".to_string()]).is_none());
    assert_eq!(list_sockets(&BTreeMap::new()), "none");
    assert_eq!(
        list_sockets(
            world
                .model_sockets("models/base.glb")
                .expect("the base's sockets are measured")
        ),
        "rail_left, rail_top"
    );
    // The size and depth of a tree.
    assert_eq!(model.attachments[0].size(), 2);
    assert_eq!(model.attachments[0].depth(), 2);
    // Sockets not measured (a world opened alone): no place.
    let mut alone = World::new("alone", 1);
    alone
        .add_entity(EntityDraft {
            name: "Rifle".into(),
            components: vec![Component::Model(chain())],
            ..EntityDraft::default()
        })
        .unwrap();
    let e = alone.entity(crate::EntityId(1)).unwrap();
    assert!(
        place(
            e,
            e.model().unwrap(),
            alone.all_model_sockets(),
            &["rail_top".to_string()]
        )
        .is_none()
    );
}

#[test]
fn names_are_checked() {
    assert_eq!(SOCKET_PREFIX, "socket_");
    assert!(is_socket_name("rail_top") && is_socket_name("a") && is_socket_name("x-1_Y"));
    assert!(
        !is_socket_name("") && !is_socket_name("with space") && !is_socket_name(&"x".repeat(65))
    );
    assert_eq!(socket_name_of("socket_rail_top"), Some("rail_top"));
    assert_eq!(socket_name_of("socket_"), None);
    assert_eq!(socket_name_of("rail_top"), None);
}

#[test]
fn the_tree_round_trips_and_an_empty_one_writes_nothing() {
    let plain = serde_json::to_string(&Component::Model(Model::of("models/base.glb"))).unwrap();
    assert_eq!(
        plain,
        r#"{"type":"model","asset":"models/base.glb","scale":1.0,"solid":false,"collider":"box"}"#
    );
    let text = serde_json::to_string(&Component::Model(chain())).unwrap();
    assert_eq!(
        text,
        r#"{"type":"model","asset":"models/base.glb","scale":1.0,"solid":false,"collider":"box","attachments":[{"socket":"rail_top","asset":"models/adapter.glb","scale":2.0,"attachments":[{"socket":"top","asset":"models/optic.glb","scale":0.5}]}]}"#
    );
    let back: Component = serde_json::from_str(&text).unwrap();
    assert_eq!(back, Component::Model(chain()));
    // A default scale is not written, and an unknown field is refused.
    let one = serde_json::to_string(&Component::Model(Model {
        attachments: vec![A::new("rail_top", "models/sight.glb")],
        ..Model::of("models/base.glb")
    }))
    .unwrap();
    assert!(
        one.contains(r#"{"socket":"rail_top","asset":"models/sight.glb"}"#),
        "{one}"
    );
    assert!(
        serde_json::from_str::<Component>(
            r#"{"type":"model","asset":"models/a.glb","attachments":[{"socket":"a","asset":"models/b.glb","mount":"x"}]}"#
        )
        .is_err()
    );
    // A world without attachments keeps its text and its hash: the field is written only when
    // there is one.
    let mut world = World::new("w", 1);
    world
        .add_entity(EntityDraft {
            name: "Rifle".into(),
            components: vec![Component::Model(Model::of("models/base.glb"))],
            ..EntityDraft::default()
        })
        .unwrap();
    let before = world.to_json().unwrap();
    assert!(!before.contains("attachments"), "{before}");
}

#[test]
fn an_attachment_says_how_far_it_is_drawn_and_only_root_is_written() {
    // The chain of the tests, its optic drawn as far as the rifle: `draw_distance` is written
    // then, and only then.
    let root = r#"{"type":"model","asset":"models/base.glb","scale":1.0,"solid":false,"collider":"box","attachments":[{"socket":"rail_top","asset":"models/adapter.glb","scale":2.0,"attachments":[{"socket":"top","asset":"models/optic.glb","scale":0.5,"draw_distance":"root"}]}]}"#;
    let drawn: Component = serde_json::from_str(root).unwrap();
    assert_eq!(serde_json::to_string(&drawn).unwrap(), root);
    // The default spelled out is the default: the same attachment as without the field, and
    // written again without it.
    let own = root.replace(r#""draw_distance":"root""#, r#""draw_distance":"own""#);
    let spelled: Component = serde_json::from_str(&own).unwrap();
    assert_eq!(spelled, Component::Model(chain()));
    assert_eq!(
        serde_json::to_string(&spelled).unwrap(),
        serde_json::to_string(&Component::Model(chain())).unwrap()
    );
    // Anything else is refused, naming the field.
    for wrong in [
        r#""draw_distance":"far""#,
        r#""draw_distance":"Root""#,
        r#""draw_distance":120"#,
        r#""draw_distance":true"#,
    ] {
        let text = root.replace(r#""draw_distance":"root""#, wrong);
        let e = serde_json::from_str::<Component>(&text).unwrap_err();
        assert!(e.to_string().contains("draw_distance"), "{wrong}: {e}");
    }
}

#[test]
fn a_broken_tree_is_refused_by_name() {
    let mut world = World::new("w", 1);
    let mut add = |attachments: Vec<Attachment>| {
        world.add_entity(EntityDraft {
            name: "Rifle".into(),
            components: vec![Component::Model(Model {
                attachments,
                ..Model::of("models/base.glb")
            })],
            ..EntityDraft::default()
        })
    };
    // Two on one socket.
    let e = add(vec![
        A::new("rail_top", "models/a.glb"),
        A::new("rail_top", "models/b.glb"),
    ])
    .unwrap_err()
    .to_string();
    assert!(
        e.contains("model.attachments[1].socket") && e.contains("holds one attachment"),
        "{e}"
    );
    // A bad name, a bad asset, a bad scale.
    let e = add(vec![A::new("with space", "models/a.glb")])
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("model.attachments[0].socket") && e.contains("socket_"),
        "{e}"
    );
    let e = add(vec![A::new("rail_top", "models/a.obj")])
        .unwrap_err()
        .to_string();
    assert!(e.contains("model.attachments[0].asset"), "{e}");
    let e = add(vec![Attachment {
        scale: 0.0,
        ..A::new("rail_top", "models/a.glb")
    }])
    .unwrap_err()
    .to_string();
    assert!(e.contains("model.attachments[0].scale"), "{e}");
    // Too deep: a chain of MAX_ATTACHMENT_DEPTH levels is fine, one more is not.
    let mut deep = A::new("s0", "models/a.glb");
    for i in 1..MAX_ATTACHMENT_DEPTH {
        deep = Attachment {
            attachments: vec![deep],
            ..A::new(format!("s{i}"), "models/a.glb")
        };
    }
    assert_eq!(deep.depth(), MAX_ATTACHMENT_DEPTH);
    assert!(add(vec![deep.clone()]).is_ok());
    let too_deep = Attachment {
        attachments: vec![deep],
        ..A::new("top", "models/a.glb")
    };
    let e = add(vec![too_deep]).unwrap_err().to_string();
    assert!(
        e.contains(&format!("level {}", MAX_ATTACHMENT_DEPTH + 1))
            && e.contains(&format!("{MAX_ATTACHMENT_DEPTH} levels")),
        "{e}"
    );
    // Too many: MAX_ATTACHMENTS is fine, one more is not.
    let many: Vec<Attachment> = (0..MAX_ATTACHMENTS)
        .map(|i| A::new(format!("s{i}"), "models/a.glb"))
        .collect();
    assert!(add(many.clone()).is_ok());
    let mut too_many = many;
    too_many.push(A::new("more", "models/a.glb"));
    let e = add(too_many).unwrap_err().to_string();
    assert!(
        e.contains(&format!("{}", MAX_ATTACHMENTS + 1))
            && e.contains(&format!("at most {MAX_ATTACHMENTS}")),
        "{e}"
    );
}

#[test]
fn sockets_handed_over_are_kept_and_the_odd_ones_dropped() {
    let mut world = World::new("w", 1);
    let _ = rifle(&mut world);
    assert_eq!(
        world.model_sockets("models/base.glb").map(BTreeMap::len),
        Some(2)
    );
    assert!(world.model_sockets("models/none.glb").is_none());
    let mut odd = sockets();
    odd.get_mut("models/base.glb")
        .unwrap()
        .insert("far".to_string(), socket([f64::NAN, 0.0, 0.0], IDENTITY));
    world.set_model_sockets(odd);
    assert_eq!(
        world.model_sockets("models/base.glb").map(BTreeMap::len),
        Some(2)
    );
    // Derived data: the text does not change.
    let text = world.to_json().unwrap();
    assert!(
        text.contains("rail_top"),
        "the attachment is in the file: {text}"
    );
    world.set_model_sockets(sockets());
    assert_eq!(world.to_json().unwrap(), text);
}

/// A socket at `position`, turned by `rotation`, that hides the nodes `names` of its model while
/// something is mounted on it.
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

#[test]
fn node_names_are_short_and_printable() {
    assert!(is_node_name("Compensator_LOD0") && is_node_name("with space.dots:"));
    assert!(!is_node_name(""));
    assert!(!is_node_name(&"x".repeat(MAX_NODE_NAME_CHARS + 1)));
    assert!(is_node_name(&"x".repeat(MAX_NODE_NAME_CHARS)));
    for control in ["a\nb", "a\u{7f}", "\u{0}"] {
        assert!(!is_node_name(control), "{control:?}");
    }
    assert_eq!(MAX_HIDDEN_NODES, 32);
}

#[test]
fn a_mount_hides_what_its_socket_declares_of_its_model_and_taking_it_off_hides_nothing() {
    let mut world = World::new("w", 1);
    let _ = rifle(&mut world);
    let mut measured = sockets();
    // As the host measured it: the base's `rail_top` hides its iron sights and its flash
    // hider; `rail_left` hides nothing; the adapter's `top` hides the adapter's own cap.
    measured.get_mut("models/base.glb").unwrap().insert(
        "muzzle_thread".to_string(),
        hiding([0.0, 0.05, -0.4], IDENTITY, &["FlashHider", "Sights"]),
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
    world.set_model_sockets(measured);
    let entity = world.entity(crate::EntityId(1)).unwrap();
    let model = entity.model().unwrap();
    let all = world.all_model_sockets();
    // The base: what is mounted on it hides, sorted, each name once. The adapter: what the
    // optic on it hides. The optic's model carries nothing.
    assert_eq!(
        hidden_nodes(model, all, &[]),
        ["Sights"],
        "the adapter on rail_top"
    );
    assert_eq!(hidden_nodes(model, all, &["rail_top".to_string()]), ["Cap"]);
    assert!(hidden_nodes(model, all, &["rail_top".to_string(), "top".to_string()]).is_empty());
    // A path that names no attachment, and a mount whose socket was not measured: nothing.
    assert!(hidden_nodes(model, all, &["rail_left".to_string()]).is_empty());
    assert!(hidden_nodes(model, all, &["nowhere".to_string()]).is_empty());
    assert!(hidden_nodes(model, &Sockets::new(), &[]).is_empty());
    // Another mount, on the muzzle thread: two sockets name the sights, said once.
    let mut with_mount = model.clone();
    with_mount
        .attachments
        .push(Attachment::new("muzzle_thread", "models/suppressor.glb"));
    assert_eq!(
        hidden_nodes(&with_mount, all, &[]),
        ["FlashHider", "Sights"]
    );
    // Taken off, a mount hides nothing: without the adapter only the muzzle mount's names
    // stay; with nothing mounted the base hides nothing, though its sockets still declare.
    let mut bare = with_mount.clone();
    bare.attachments.remove(0);
    assert_eq!(hidden_nodes(&bare, all, &[]), ["FlashHider", "Sights"]);
    let mut bare = with_mount;
    bare.attachments.clear();
    assert!(hidden_nodes(&bare, all, &[]).is_empty());
    // A mount on a socket that was not measured hides nothing.
    let mut unmeasured = bare.clone();
    unmeasured
        .attachments
        .push(Attachment::new("unmeasured", "models/suppressor.glb"));
    unmeasured
        .attachments
        .push(Attachment::new("rail_top", "models/adapter.glb"));
    assert_eq!(hidden_nodes(&unmeasured, all, &[]), ["Sights"]);
    // Derived data: what the sockets declare is in no file, so the text is the same.
    let text = world.to_json().unwrap();
    assert!(
        !text.contains("Sights") && !text.contains("hides"),
        "{text}"
    );
    let mut plain = sockets();
    plain
        .get_mut("models/base.glb")
        .unwrap()
        .remove("muzzle_thread");
    world.set_model_sockets(plain);
    assert_eq!(world.to_json().unwrap(), text);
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

#[test]
fn under_a_scale_per_axis_the_rotation_is_the_turns_and_the_scale_is_honest() {
    // Two entities stretched to three times their depth (z), each with an optic on a socket
    // turned about x: by a right angle, and by half a right angle.
    let mut world = World::new("w", 1);
    for (name, asset) in [("Post", "models/base.glb"), ("Tilt", "models/base45.glb")] {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: [10.0, 0.0, 20.0],
                scale: crate::Scale::per_axis(1.0, 1.0, 3.0),
                components: vec![Component::Model(Model {
                    attachments: vec![Attachment::new("side", "models/optic.glb")],
                    ..Model::of(asset)
                })],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    world.set_model_sockets(
        [
            (
                "models/base.glb".to_string(),
                [("side".to_string(), socket([0.0, 1.0, 0.0], ROLL_X))]
                    .into_iter()
                    .collect(),
            ),
            (
                "models/base45.glb".to_string(),
                [("side".to_string(), socket([0.0, 1.0, 0.0], TILT_X))]
                    .into_iter()
                    .collect(),
            ),
        ]
        .into_iter()
        .collect(),
    );
    let path = ["side".to_string()];
    for (name, turn, scale) in [
        ("Post", ROLL_X, Some([1.0, 3.0, 1.0])),
        ("Tilt", TILT_X, None),
    ] {
        let e = world.entities().find(|e| e.name == name).unwrap();
        let placed = place(e, e.model().unwrap(), world.all_model_sockets(), &path).unwrap();
        assert_eq!(placed.position, [10.0, 1.0, 20.0], "{name}");
        // The turns: the entity's (none) and the socket's, the same bits as the product.
        assert_eq!(placed.rotation, turn, "{name}: {placed:?}");
        // A right angle puts the entity's depth scale on the attachment's height: a scale
        // along its own axes. Half a right angle shears the frame: there is none, and it is
        // not reported.
        match (placed.scale, scale) {
            (Some(found), Some(want)) => {
                for k in 0..3 {
                    assert!(close(found[k], want[k], 1e-12), "{name}: {placed:?}");
                }
            }
            (None, None) => {}
            _ => panic!("{name}: {placed:?}"),
        }
        // The frame itself is the composed one, turned with the scale, sheared or not.
        let frame = DMat4::from_scale_rotation_translation(
            DVec3::new(1.0, 1.0, 3.0),
            DQuat::IDENTITY,
            DVec3::new(10.0, 0.0, 20.0),
        ) * DMat4::from_rotation_translation(
            DQuat::from_array(turn),
            DVec3::new(0.0, 1.0, 0.0),
        );
        assert_eq!(placed.matrix, frame.to_cols_array(), "{name}");
    }
}

#[test]
fn a_socket_that_covers_another_is_in_its_way_whichever_is_filled_first() {
    // A receiver with a top rail in two stretches: a carry handle on the rear one covers the
    // front one while it is there. The left rail declares nothing.
    let covers = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<String>>();
    let measured: BTreeMap<String, Socket> = [
        ("rail_top".to_string(), socket([0.0, 1.0, 0.0], ROLL_Z)),
        (
            "rail_top_rear".to_string(),
            Socket {
                covers: covers(&["rail_top"]),
                ..socket([0.0, 1.0, 0.1], ROLL_Z)
            },
        ),
        ("rail_left".to_string(), socket([-0.3, 0.6, 0.1], IDENTITY)),
    ]
    .into_iter()
    .collect();
    let mounts = [Attachment::new("rail_top_rear", "models/adapter.glb")];
    let optic = [Attachment::new("rail_top", "models/optic.glb")];
    // The handle is there: nothing mounts on the rail it covers, and it would not have
    // mounted on the rear socket had the optic been there first.
    assert_eq!(
        in_the_way(&mounts, &measured, "rail_top").map(|a| a.asset.as_str()),
        Some("models/adapter.glb")
    );
    assert_eq!(
        in_the_way(&optic, &measured, "rail_top_rear").map(|a| a.asset.as_str()),
        Some("models/optic.glb")
    );
    // The mount on the socket itself is not in the way (a socket holds one attachment:
    // that is another refusal), and the left rail is free.
    assert_eq!(in_the_way(&mounts, &measured, "rail_top_rear"), None);
    assert_eq!(in_the_way(&mounts, &measured, "rail_left"), None);
    assert_eq!(in_the_way(&optic, &measured, "rail_top"), None);
    // A socket that declares nothing covers nothing and is covered by none.
    let mut plain = measured.clone();
    for socket in plain.values_mut() {
        socket.covers.clear();
    }
    assert_eq!(in_the_way(&mounts, &plain, "rail_top"), None);
    assert_eq!(in_the_way(&optic, &plain, "rail_top_rear"), None);
    // A model whose sockets were not measured is in nobody's way, and neither is a socket
    // that is not there.
    let none: BTreeMap<String, Socket> = BTreeMap::new();
    assert_eq!(in_the_way(&mounts, &none, "rail_top"), None);
    assert_eq!(in_the_way(&mounts, &measured, "socket_not_there"), None);
}

/// A rifle at [10, 0, 20], turned 90 degrees (its left side towards -Z... see `turn` below),
/// scale 1, with a box collider declared on the adapter on `rail_top` (on top, rolled 90
/// degrees about the length axis) and a suppressor on `rail_left` (identity turn) whose box
/// sticks out forward: the cases of the collider tests.
fn colliding(world: &mut World) -> (crate::Entity, Model) {
    let model = Model {
        scale: 1.0,
        attachments: vec![
            Attachment::with_body(
                "rail_top",
                "models/adapter.glb",
                AttachmentCollider::at([0.2, 0.1, 0.4], [0.0, 0.05, 0.1]),
                0.3,
            ),
            Attachment::with_body(
                "rail_left",
                "models/suppressor.glb",
                AttachmentCollider::of([0.04, 0.04, 0.3]),
                0.6,
            ),
        ],
        ..Model::of("models/base.glb")
    };
    let id = world
        .add_entity(EntityDraft {
            name: "Rifle".into(),
            position: [10.0, 0.0, 20.0],
            rotation_y_deg: 90.0,
            components: vec![Component::Model(model.clone())],
            ..EntityDraft::default()
        })
        .unwrap();
    world.set_model_sockets(sockets());
    world.set_model_bounds(
        [(
            "models/base.glb".to_string(),
            crate::ModelBounds {
                min: [-0.5, 0.0, -0.4],
                max: [0.5, 0.3, 0.6],
            },
        )]
        .into_iter()
        .collect(),
    );
    (world.entity(id).unwrap().clone(), model)
}

/// `[x, y, z]` turned by a yaw about +Y (counter-clockwise seen from above, as
/// [`crate::ModelBox`] is turned).
fn turn(yaw_deg: f64, v: [f64; 3]) -> [f64; 3] {
    gamecraft_math::Orientation::yaw(yaw_deg).turn(v)
}

fn close_to(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-9)
}

#[test]
fn an_attachment_with_a_collider_is_a_box_of_its_root_where_it_lands() {
    let mut world = World::new("w", 1);
    let (rifle, _) = colliding(&mut world);
    let mut boxes: Vec<(crate::ModelBox, Option<Vec<String>>)> = Vec::new();
    let given = world.model_boxes_described(&rifle, &mut |b, _, path| {
        boxes.push((b, path.map(|p| p.iter().map(|s| s.to_string()).collect())))
    });
    assert_eq!(given, 3);
    let own = &boxes[0].0;
    // The model's own box comes first, as it always did: the bounds' centre [0, 0.15, 0.1]
    // turned by the entity's yaw of 90 degrees (+z goes to +x).
    assert!(boxes[0].1.is_none());
    assert!(close_to(own.center, [10.1, 0.15, 20.0]) && close_to(own.half, [0.5, 0.15, 0.5]));
    // The adapter on `rail_top` (at [0, 1, 0], rolled 90 degrees about z): its box, 0.2 x 0.1
    // x 0.4, centred 5 cm along the socket's up and 10 cm along its length, *in the socket's
    // frame*; the roll of 90 degrees about z takes the frame's up (y) to -x and its x to +y.
    // So the centre is at [0, 1, 0] + R * [0, 0.05, 0.1] = [-0.05, 1.0, 0.1] in the entity's
    // frame, then the entity's yaw of 90 degrees (counter-clockwise seen from above).
    let adapter = &boxes[1];
    assert_eq!(adapter.1.as_deref(), Some(&["rail_top".to_string()][..]));
    let local = [-0.05, 1.0, 0.1];
    let expected = [10.0, 0.0, 20.0]
        .iter()
        .zip(turn(90.0, local))
        .map(|(a, b)| a + b)
        .collect::<Vec<_>>()
        .try_into()
        .unwrap();
    assert!(close_to(adapter.0.center, expected), "{:?}", adapter.0);
    // Its turn is the entity's yaw and the socket's roll, read back as the angles of a box.
    assert!((adapter.0.yaw_deg - 90.0).abs() < 1e-9, "{:?}", adapter.0);
    assert!((adapter.0.pitch_deg - 0.0).abs() < 1e-9, "{:?}", adapter.0);
    assert!((adapter.0.roll_deg - 90.0).abs() < 1e-9, "{:?}", adapter.0);
    assert!(close_to(adapter.0.half, [0.1, 0.05, 0.2]));
    // The suppressor on `rail_left` (at [-0.3, 0.6, 0.1], turned by nothing), its box centred
    // on the socket: an upright box turned by the entity's yaw alone.
    let suppressor = &boxes[2];
    assert_eq!(
        suppressor.1.as_deref(),
        Some(&["rail_left".to_string()][..])
    );
    assert!(close_to(
        suppressor.0.center,
        [
            10.0 + turn(90.0, [-0.3, 0.6, 0.1])[0],
            0.6,
            20.0 + turn(90.0, [-0.3, 0.6, 0.1])[2]
        ]
    ));
    assert!(close_to(suppressor.0.half, [0.02, 0.02, 0.15]));
    assert!((suppressor.0.yaw_deg - 90.0).abs() < 1e-9);
    assert_eq!(
        (suppressor.0.pitch_deg, suppressor.0.roll_deg),
        (0.0, 0.0),
        "a socket that turns by nothing leaves the box upright, to the bit"
    );
    // The plain visitors see the same boxes, without the paths.
    let mut plain = 0;
    world.model_boxes(&rifle, &mut |_| plain += 1);
    assert_eq!(plain, 3);
    let mut with_materials = 0;
    world.model_boxes_with_materials(&rifle, &mut |_, material| {
        assert!(material.is_none());
        with_materials += 1;
    });
    assert_eq!(with_materials, 3);
    // The collider in the entity's own frame: unturned, where the socket puts it.
    let model = rifle.model().unwrap();
    let below = collider_below(
        &rifle,
        model,
        world.all_model_sockets(),
        &["rail_left".to_string()],
    )
    .unwrap();
    assert!(close_to(below.center, [-0.3, 0.6, 0.1]));
    assert!(close_to(below.half, [0.02, 0.02, 0.15]));
    assert_eq!(below.rotation, IDENTITY);
    let world_box = collider(
        &rifle,
        model,
        world.all_model_sockets(),
        &["rail_left".to_string()],
    )
    .unwrap();
    assert!(close_to(
        world_box.center,
        [
            10.0 + turn(90.0, [-0.3, 0.6, 0.1])[0],
            0.6,
            20.0 + turn(90.0, [-0.3, 0.6, 0.1])[2]
        ]
    ));
    // Every collider in one walk, as `World::model_boxes_described` and a body take them:
    // the same boxes as one at a time, in the file's order, and in the entity's frame.
    let model = rifle.model().unwrap();
    let mut walked = Vec::new();
    visit_colliders(&rifle, model, world.all_model_sockets(), &mut |path, b| {
        walked.push((
            path.iter().map(|s| s.to_string()).collect::<Vec<String>>(),
            b,
        ))
    });
    assert_eq!(
        walked,
        vec![
            (
                vec!["rail_top".to_string()],
                collider(
                    &rifle,
                    model,
                    world.all_model_sockets(),
                    &["rail_top".to_string()]
                )
                .unwrap()
            ),
            (
                vec!["rail_left".to_string()],
                collider(
                    &rifle,
                    model,
                    world.all_model_sockets(),
                    &["rail_left".to_string()]
                )
                .unwrap()
            ),
        ]
    );
    let mut below = Vec::new();
    visit_colliders_below(
        &rifle,
        model,
        world.all_model_sockets(),
        &mut |path, placed| {
            let owned: Vec<String> = path.iter().map(|s| s.to_string()).collect();
            assert_eq!(
                placed,
                collider_below(&rifle, model, world.all_model_sockets(), &owned).unwrap_or(placed)
            );
            below.push((
                owned.clone(),
                collider_below(&rifle, model, world.all_model_sockets(), &owned).unwrap(),
            ))
        },
    );
    assert_eq!(below.len(), 2);
    assert_eq!(below[0].0, vec!["rail_top".to_string()]);
    // The angles a box is turned by, read from a turn: no turn is upright to the bit (the
    // reading's rounding of a hundredth of a billionth of a degree is no tilt), and a roll of
    // 90 degrees is read as that.
    let upright = collider_orientation(IDENTITY);
    assert_eq!(
        (upright.yaw_deg, upright.pitch_deg, upright.roll_deg),
        (0.0, 0.0, 0.0)
    );
    let rolled = collider_orientation(ROLL_Z);
    assert!(
        (rolled.roll_deg - 90.0).abs() < 1e-9 && rolled.pitch_deg == 0.0,
        "{rolled:?}"
    );
    // No collider, no box; a mass alone is no box.
    assert!(
        collider(
            &rifle,
            model,
            world.all_model_sockets(),
            &["nope".to_string()]
        )
        .is_none()
    );
    let mut bare = model.clone();
    bare.attachments[1].collider = None;
    assert!(
        collider(
            &rifle,
            &bare,
            world.all_model_sockets(),
            &["rail_left".to_string()]
        )
        .is_none()
    );
}

#[test]
fn a_collider_follows_the_scales_of_its_chain_and_the_root_s_own_collider_is_kept_apart() {
    let mut world = World::new("w", 1);
    let (rifle, _) = colliding(&mut world);
    let model = rifle.model().unwrap();
    // The adapter is scaled by nothing but the entity here; give the entity a scale of 2 on x
    // and 3 on y and z, and the adapter a scale of 2: its box's half extents are its size's
    // half times the model's scale (1), the attachment's own and the entity's, along the
    // entity's axis each of the box's axes lies on: the socket's roll of 90 degrees puts the
    // box's x along the entity's up (scale 3), its y along the entity's x (scale 2) and its
    // z along the entity's z (scale 3).
    let mut scaled = rifle.clone();
    scaled.scale = crate::Scale {
        x: 2.0,
        y: 3.0,
        z: 3.0,
    };
    let mut model = model.clone();
    model.attachments[0].scale = 2.0;
    let below = collider_below(
        &scaled,
        &model,
        world.all_model_sockets(),
        &["rail_top".to_string()],
    )
    .unwrap();
    assert!(close_to(
        below.half,
        [0.1 * 2.0 * 3.0, 0.05 * 2.0 * 2.0, 0.2 * 2.0 * 3.0]
    ));
    // A socket nobody measured gives no place: no box.
    let mut unmeasured = world.clone();
    unmeasured.set_model_sockets(BTreeMap::new());
    let mut boxes = 0;
    unmeasured.model_boxes(&rifle, &mut |_| boxes += 1);
    assert_eq!(boxes, 1, "only the model's own box");
    // The root's own collider `none`: the union is what the attachments declare.
    let mut none = rifle.clone();
    let mut model = model.clone();
    model.collider = crate::ModelCollider::None;
    none.set_component(Component::Model(model.clone()));
    let mut paths = Vec::new();
    let given = world.model_boxes_described(&none, &mut |_, _, path| {
        paths.push(path.map(|p| p.iter().map(|s| s.to_string()).collect::<Vec<String>>()))
    });
    assert_eq!(given, 2);
    assert_eq!(
        paths,
        vec![
            Some(vec!["rail_top".to_string()]),
            Some(vec!["rail_left".to_string()])
        ]
    );
}

#[test]
fn a_collider_and_a_mass_are_written_only_when_set_and_checked_by_name() {
    // The file: the offset only when it is not the socket, the collider and the mass only
    // when declared.
    let text = r#"{"type":"model","asset":"models/base.glb","scale":1.0,"solid":false,"collider":"box","attachments":[{"socket":"muzzle","asset":"models/suppressor.glb","collider":{"size":[0.04,0.04,0.3]},"mass_kg":0.6},{"socket":"rail_top","asset":"models/adapter.glb","collider":{"size":[0.2,0.1,0.4],"offset":[0.0,0.05,0.1]}}]}"#;
    let read: Component = serde_json::from_str(text).unwrap();
    assert_eq!(serde_json::to_string(&read).unwrap(), text);
    let Component::Model(model) = read else {
        panic!()
    };
    assert_eq!(model.carried_mass_kg(), 0.6);
    // The same, built.
    let built = Model {
        attachments: vec![
            Attachment::with_body(
                "muzzle",
                "models/suppressor.glb",
                AttachmentCollider::of([0.04, 0.04, 0.3]),
                0.6,
            ),
            Attachment {
                collider: Some(AttachmentCollider::at([0.2, 0.1, 0.4], [0.0, 0.05, 0.1])),
                ..Attachment::new("rail_top", "models/adapter.glb")
            },
        ],
        ..Model::of("models/base.glb")
    };
    assert_eq!(built, model);
    // The weights of a tree: depth first, every `mass_kg`.
    let mut tree = chain();
    tree.attachments[0].mass_kg = Some(0.3);
    tree.attachments[0].attachments[0].mass_kg = Some(0.1);
    assert_eq!(tree.carried_mass_kg(), 0.4);
    assert_eq!(Model::of("models/base.glb").carried_mass_kg(), 0.0);
    // What is broken names the field.
    let mut w = World::new("w", 1);
    let model = |attachments: Vec<Attachment>| Model {
        attachments,
        ..Model::of("models/base.glb")
    };
    let cases: Vec<(Model, &str)> = vec![
        (
            model(vec![Attachment::with_body(
                "muzzle",
                "models/suppressor.glb",
                AttachmentCollider::of([0.0, 0.04, 0.3]),
                0.6,
            )]),
            "model.attachments[0].collider.size[0]",
        ),
        (
            model(vec![Attachment::with_body(
                "muzzle",
                "models/suppressor.glb",
                AttachmentCollider::at([0.04, 0.04, 0.3], [0.0, 2.0e6, 0.0]),
                0.6,
            )]),
            "model.attachments[0].collider.offset[1]",
        ),
        (
            model(vec![Attachment::with_body(
                "muzzle",
                "models/suppressor.glb",
                AttachmentCollider::of([0.04, 0.04, 0.3]),
                0.0,
            )]),
            "model.attachments[0].mass_kg",
        ),
        (
            model(vec![Attachment::new("rail_top", "models/adapter.glb")]).tap(|m| {
                m.attachments[0].attachments.push(Attachment::with_body(
                    "top",
                    "models/optic.glb",
                    AttachmentCollider::of([0.1, 0.1, 0.1]),
                    -1.0,
                ))
            }),
            "model.attachments[0].attachments[0].mass_kg",
        ),
    ];
    for (model, field) in cases {
        let e = w
            .add_entity(EntityDraft {
                name: "Rifle".into(),
                components: vec![Component::Model(model)],
                ..EntityDraft::default()
            })
            .unwrap_err();
        assert!(e.to_string().contains(field), "{e}");
    }
    // A collider's unknown key is refused by the file's reader.
    assert!(
        serde_json::from_str::<Component>(
            r#"{"type":"model","asset":"models/a.glb","attachments":[{"socket":"a","asset":"models/b.glb","collider":{"size":[1,1,1],"kind":"sphere"}}]}"#
        )
        .is_err()
    );
}

#[test]
fn a_mount_s_factors_are_written_only_when_set_checked_by_name_and_multiply_in_the_order_of_the_tree()
 {
    // The file: each factor only when declared, and round-trip as it reads.
    let text = r#"{"type":"model","asset":"models/base.glb","scale":1.0,"solid":false,"collider":"box","attachments":[{"socket":"rail_top","asset":"models/adapter.glb","attachments":[{"socket":"top","asset":"models/optic.glb","aim_zoom":4.0}],"recoil_scale":0.7,"sway_scale":0.8},{"socket":"muzzle","asset":"models/suppressor.glb"}]}"#;
    let read: Component = serde_json::from_str(text).unwrap();
    assert_eq!(serde_json::to_string(&read).unwrap(), text);
    let Component::Model(model) = read else {
        panic!()
    };
    // The same, built: a mount that declares nothing and one that declares a factor of 1.
    let built = Model {
        attachments: vec![
            Attachment {
                recoil_scale: Some(0.7),
                sway_scale: Some(0.8),
                attachments: vec![Attachment {
                    aim_zoom: Some(4.0),
                    ..Attachment::new("top", "models/optic.glb")
                }],
                ..Attachment::new("rail_top", "models/adapter.glb")
            },
            Attachment::new("muzzle", "models/suppressor.glb"),
        ],
        ..Model::of("models/base.glb")
    };
    assert_eq!(built, model);
    // Nothing declared: every factor 1, nothing to say.
    let bare = Factors::of(&[]);
    assert_eq!(bare, Factors::NONE);
    assert!(bare.changes_nothing() && !bare.declared);
    assert_eq!(
        Factors::of(&[Attachment::new("muzzle", "models/suppressor.glb")]),
        Factors::NONE
    );
    // The tree: the optic's zoom on its own, and the adapter's scales; a mount that declares
    // nothing counts for one.
    let factors = Factors::of(&built.attachments);
    assert_eq!(
        factors,
        Factors {
            recoil_scale: 0.7,
            sway_scale: 0.8,
            aim_zoom: 4.0,
            declared: true,
        }
    );
    // Factors of several mounts multiply in the fixed order of the tree: each mount, then
    // what is mounted on it, then the next mount, as the file lists them, one factor into the
    // next from 1 (the bits of a product are its order's: 0.17 x 0.7 x 0.91 left to right is
    // not 0.17 x (0.7 x 0.91)). The recoil and the zoom stay 1: nothing says them.
    let tree = Model {
        attachments: vec![
            Attachment {
                sway_scale: Some(0.17),
                attachments: vec![Attachment {
                    sway_scale: Some(0.7),
                    ..Attachment::new("top", "models/optic.glb")
                }],
                ..Attachment::new("rail_top", "models/adapter.glb")
            },
            Attachment {
                sway_scale: Some(0.91),
                ..Attachment::new("muzzle", "models/suppressor.glb")
            },
        ],
        ..Model::of("models/base.glb")
    };
    let factors = Factors::of(&tree.attachments);
    assert_eq!(factors.sway_scale, (0.17f64 * 0.7) * 0.91);
    assert_ne!(factors.sway_scale, 0.17f64 * (0.7 * 0.91));
    assert_eq!((factors.recoil_scale, factors.aim_zoom), (1.0, 1.0));
    assert!(factors.declared);
    // A declared 1 is declared (something to say) and changes nothing.
    let one = Factors::of(&[Attachment {
        recoil_scale: Some(1.0),
        ..Attachment::new("muzzle", "models/suppressor.glb")
    }]);
    assert!(one.declared && one.changes_nothing());
    assert_eq!(one.recoil_scale, 1.0);
    // A number that is not a factor (not finite, zero or negative: a world built in code, not
    // one the file checked) is left out, as if never declared, and poisons nothing.
    let mut in_code = Model::of("models/base.glb");
    in_code.attachments.push(Attachment {
        recoil_scale: Some(f64::NAN),
        sway_scale: Some(0.0),
        aim_zoom: Some(-4.0),
        ..Attachment::new("muzzle", "models/suppressor.glb")
    });
    assert_eq!(Factors::of(&in_code.attachments), Factors::NONE);
    // What is broken names the field, at every level of the tree.
    let mut w = World::new("w", 1);
    let model = |attachments: Vec<Attachment>| Model {
        attachments,
        ..Model::of("models/base.glb")
    };
    let cases: Vec<(Model, &str)> = vec![
        (
            model(vec![Attachment {
                recoil_scale: Some(0.0),
                ..Attachment::new("muzzle", "models/suppressor.glb")
            }]),
            "model.attachments[0].recoil_scale",
        ),
        (
            model(vec![Attachment {
                recoil_scale: Some(11.0),
                ..Attachment::new("muzzle", "models/suppressor.glb")
            }]),
            "model.attachments[0].recoil_scale",
        ),
        (
            model(vec![Attachment {
                sway_scale: Some(-0.5),
                ..Attachment::new("muzzle", "models/suppressor.glb")
            }]),
            "model.attachments[0].sway_scale",
        ),
        (
            model(vec![Attachment {
                sway_scale: Some(f64::INFINITY),
                ..Attachment::new("muzzle", "models/suppressor.glb")
            }]),
            "model.attachments[0].sway_scale",
        ),
        (
            model(vec![Attachment::new("rail_top", "models/adapter.glb").tap(
                |m| {
                    m.attachments[0].attachments.push(Attachment {
                        aim_zoom: Some(0.5),
                        ..Attachment::new("top", "models/optic.glb")
                    })
                },
            )]),
            "model.attachments[0].attachments[0].aim_zoom",
        ),
        (
            model(vec![Attachment::new("rail_top", "models/adapter.glb").tap(
                |m| {
                    m.attachments[0].attachments.push(Attachment {
                        aim_zoom: Some(51.0),
                        ..Attachment::new("top", "models/optic.glb")
                    })
                },
            )]),
            "model.attachments[0].attachments[0].aim_zoom",
        ),
    ];
    for (model, field) in cases {
        let e = w
            .add_entity(EntityDraft {
                name: "Rifle".to_string(),
                components: vec![Component::Model(model)],
                ..EntityDraft::default()
            })
            .unwrap_err();
        assert!(e.to_string().contains(field), "{e}");
    }
    // The ends of the ranges are taken, and an unknown key is refused by the file's reader.
    let ends = Model {
        attachments: vec![Attachment {
            recoil_scale: Some(0.1),
            sway_scale: Some(10.0),
            aim_zoom: Some(50.0),
            ..Attachment::new("muzzle", "models/suppressor.glb")
        }],
        ..Model::of("models/base.glb")
    };
    let mut w = World::new("w", 1);
    w.add_entity(EntityDraft {
        name: "Rifle".to_string(),
        components: vec![Component::Model(ends)],
        ..EntityDraft::default()
    })
    .unwrap();
    w.validate().unwrap();
    assert!(
        serde_json::from_str::<Component>(
            r#"{"type":"model","asset":"models/a.glb","attachments":[{"socket":"a","asset":"models/b.glb","recoil":1.5}]}"#
        )
        .is_err()
    );
}

/// For a test's one step on a value.
trait Tap: Sized {
    fn tap(self, f: impl FnOnce(&mut Self)) -> Self {
        let mut this = self;
        f(&mut this);
        this
    }
}
impl<T> Tap for T {}
