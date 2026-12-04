//! `attachment.posed`: its parameters and its errors, up to the renderer that poses the body
//! (the CLI's GPU tests have the posed frames: without one the command says so).

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::*;
use gamecraft_automation::{Host, Pictures, RenderRequest, Rendered};
use gamecraft_world::{HeightField, Socket, World};
use serde_json::json;

/// A host on an empty world with one model, `models/rifle.glb`, whose sockets were measured:
/// `hand_r`, on the grip.
fn measured() -> Host {
    let mut h = empty_host();
    ok(
        &mut h,
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 2}),
    );
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Rifle", "at": [0, 0], "components": [
            {"type": "model", "asset": "models/rifle.glb"}]}),
    );
    h.session_mut().set_model_sockets(
        [(
            "models/rifle.glb".to_string(),
            [(
                "hand_r".to_string(),
                Socket {
                    position: [0.0, 0.13, -0.75],
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    joint: None,
                    local: gamecraft_world::LocalFrame::IDENTITY,
                    hides: Vec::new(),
                    covers: Vec::new(),
                },
            )]
            .into(),
        )]
        .into(),
    );
    h
}

#[test]
fn its_parameters_are_checked_before_any_renderer_is_needed() {
    let mut h = host();
    // Without `entity` the parameter is named.
    let error = err(&mut h, "attachment.posed", json!({}));
    assert!(
        error.starts_with("attachment.posed: ") && error.contains("`entity`"),
        "{error}"
    );
    // An entity that is not there, by name, by number and by anything else.
    for entity in [
        json!("nobody"),
        json!(-1),
        json!(1e300),
        json!([0, 0]),
        json!({}),
        json!(null),
    ] {
        let error = err(&mut h, "attachment.posed", json!({"entity": entity}));
        assert!(error.starts_with("attachment.posed: "), "{entity}: {error}");
    }
    // An entity without a model carries no sockets.
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Rock", "at": [0, 0], "components": [{"type": "shape", "kind": "box"}]}),
    );
    let error = err(&mut h, "attachment.posed", json!({"entity": "Rock"}));
    assert!(error.contains("`model`"), "{error}");
    // A model the host did not measure: its sockets cannot be posed, and `sockets` is checked
    // for what it holds.
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Boxed", "at": [2, 0], "components": [
            {"type": "model", "asset": "models/crate.glb"}]}),
    );
    let error = err(&mut h, "attachment.posed", json!({"entity": "Boxed"}));
    assert!(error.contains("were not measured"), "{error}");
    let error = err(
        &mut h,
        "attachment.posed",
        json!({"entity": "Boxed", "sockets": "hand_r"}),
    );
    assert!(
        error.contains("`sockets`") && error.contains("array"),
        "{error}"
    );
    for sockets in [
        json!([3]),
        json!([null]),
        json!([["hand_r"]]),
        json!([{}]),
        json!([true]),
    ] {
        let error = err(
            &mut h,
            "attachment.posed",
            json!({"entity": "Boxed", "sockets": sockets}),
        );
        assert!(
            error.contains("`sockets`") && error.contains("name"),
            "{sockets}: {error}"
        );
    }
    // Many names, none of them a socket: one error, not a panic.
    let many: Vec<String> = (0..10_000).map(|k| format!("socket{k}")).collect();
    let error = err(
        &mut h,
        "attachment.posed",
        json!({"entity": "Boxed", "sockets": many}),
    );
    assert!(error.contains("`sockets`"), "{error}");
}

#[test]
fn without_a_renderer_that_poses_it_says_so_and_with_one_that_poses_nothing_it_gives_the_document()
{
    // Measured, with no renderer: a renderer is needed, as `view.render` says.
    let error = err(
        &mut measured(),
        "attachment.posed",
        json!({"entity": "Rifle"}),
    );
    assert!(
        error.starts_with("attachment.posed: ") && error.contains("renderer is needed"),
        "{error}"
    );
    // With a renderer that poses nothing: every socket asked for is the document's, as `rest`;
    // the socket's own prefix is taken off; nothing plays, so no tick and no weapon.
    let (mut h, seen) = host_with_pictures(measured());
    let reply = ok(
        &mut h,
        "attachment.posed",
        json!({"entity": "Rifle", "sockets": ["socket_hand_r"]}),
    );
    assert_eq!(reply["entity"], 1, "{reply}");
    assert_eq!(reply["name"], "Rifle");
    assert_eq!(reply["asset"], "models/rifle.glb");
    assert_eq!(reply["tick"], json!(0));
    assert_eq!(reply["time_s"], json!(0.0));
    assert_eq!(reply["playing"], json!(false));
    assert!(reply["weapon"].is_null(), "{reply}");
    let rest = json!({"position": [0.0, 0.13, -0.75], "rotation": [0.0, 0.0, 0.0, 1.0]});
    assert_eq!(
        reply["sockets"],
        json!({"hand_r": {"joint": null, "rest": rest, "posed": rest}})
    );
    // Left out, every socket its model has.
    let reply = ok(&mut h, "attachment.posed", json!({"entity": "Rifle"}));
    assert_eq!(reply["sockets"].as_object().unwrap().len(), 1);
    {
        let requests = seen.borrow();
        let last = requests.last().unwrap();
        assert_eq!(
            last.request.width, 16,
            "the picture that is not drawn is the smallest"
        );
        assert_eq!(last.request.height, 16);
        assert!(last.has_heights, "the ground goes with the pose request");
    }
    // An unknown socket names the ones the model has.
    let error = err(
        &mut h,
        "attachment.posed",
        json!({"entity": "Rifle", "sockets": ["hand_x"]}),
    );
    assert!(
        error.contains("`sockets`") && error.contains("`hand_x`") && error.contains("`hand_r`"),
        "{error}"
    );
}

/// A renderer that was never taught to pose: the trait's own answer, which says so.
struct PlainPictures;

impl Pictures for PlainPictures {
    fn render(
        &mut self,
        _world: &World,
        _heights: Option<&HeightField>,
        _view_revision: u64,
        _request: &RenderRequest,
    ) -> Result<Rendered, String> {
        Err("not drawn here".into())
    }
}

#[test]
fn a_renderer_that_was_never_taught_to_pose_says_so() {
    let mut h = measured().with_pictures(Box::new(PlainPictures));
    let error = err(&mut h, "attachment.posed", json!({"entity": "Rifle"}));
    assert!(
        error.starts_with("attachment.posed: ") && error.contains("does not pose sockets"),
        "{error}"
    );
}
