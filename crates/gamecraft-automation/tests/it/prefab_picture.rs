//! `prefab.picture`: the engine describes the shot and the host's pictures draw it, as they
//! draw `view.render`; without pictures it is refused as a picture is.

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
use gamecraft_automation::{CameraRequest, Pictures, RenderRequest, Rendered, base64};
use gamecraft_engine::PrefabShot;
use gamecraft_world::{HeightField, World};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::rc::Rc;

/// The command list (`engine.commands`) as the JSON-lines server answers it.
fn commands(h: &mut gamecraft_automation::Host, params: Value) -> Vec<Value> {
    let reply = ask(
        h,
        json!({"id": 1, "method": "engine.commands", "params": params}),
    );
    assert_eq!(reply["ok"], true, "{reply}");
    reply["result"]["commands"].as_array().unwrap().clone()
}

#[test]
fn without_pictures_a_renderer_is_needed() {
    let mut h = host();
    let error = err(&mut h, "prefab.picture", json!({"prefab": "marker"}));
    assert_eq!(
        error,
        "prefab.picture: this host has no renderer, and a picture needs one"
    );
    // The command list says so before it is sent.
    let list = commands(&mut h, json!({"id": "prefab.picture"}));
    assert_eq!(list[0]["enabled"], false, "{list:?}");
    assert_eq!(
        list[0]["disabledReason"],
        "this host has no renderer, and a picture needs one"
    );
    // The parameters are still checked first, as every command's are.
    let error = err(&mut h, "prefab.picture", json!({"prefab": "markers"}));
    assert!(
        error.starts_with("prefab.picture: bad parameters: `prefab` names no prefab")
            && error.contains("\"marker\""),
        "{error}"
    );
}

#[test]
fn with_pictures_the_shot_is_drawn_as_a_picture_of_a_world() {
    let (mut h, seen) = host_with_pictures(host());
    let r = ok(&mut h, "prefab.picture", json!({"prefab": "marker"}));
    assert_eq!(r["drawn"], true);
    assert_eq!(r["mime"], "image/png");
    assert_eq!(r["base64"], base64(PNG_1X1));
    assert_eq!(
        (r["width"].clone(), r["height"].clone()),
        (json!(96), json!(96))
    );
    assert_eq!(r["prefab"], "marker");
    assert_eq!(r["yaw_deg"], 0.0);
    assert_eq!(
        r["renderer"], "fake",
        "what the renderer says is in the answer too"
    );
    assert_eq!(r["extent_m"]["height"], 1.5);
    assert!(r["content"].is_string());
    // What the pictures were asked: the shot's world and camera, at the clock 0, with
    // nothing of a running world in the request, under a revision of its own.
    let seen = seen.borrow();
    let s = seen.last().unwrap();
    let CameraRequest::LookAt {
        position,
        target,
        fov_y_deg,
    } = &s.request.camera
    else {
        panic!("a camera that looks at the prefab: {:?}", s.request.camera);
    };
    assert_eq!(target, &[0.0, 0.75, 0.0]);
    assert_eq!(*fov_y_deg, 35.0);
    let said: Vec<f64> = r["camera"]["position"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    assert_eq!(position.as_slice(), said.as_slice());
    // In front of the prefab (-Z) and to its left (-X), above it.
    assert!(
        position[0] < 0.0 && position[2] < 0.0 && position[1] > 0.75,
        "{position:?}"
    );
    assert_eq!((s.request.width, s.request.height), (96, 96));
    assert_eq!(s.request.time_s, 0.0);
    assert!(!s.has_heights);
    assert!(s.request.bodies.is_empty() && s.request.effects.is_empty());
    assert!(s.request.hud.is_none() && s.request.ui.is_none());
    assert_eq!(s.world.entity_count(), 2, "the plate and the instance");
    assert!(s.world.terrain.is_none());
    assert_eq!(
        s.view_revision >> 63,
        1,
        "never a revision of the session's world"
    );
    assert_ne!(s.view_revision, h.session().view_revision());
    // The world shown is as it was, and the history and the journal have nothing of it.
    assert_eq!(h.session().document(), &gamecraft_engine::example_world());
    assert!(!h.session().can_undo());
}

#[test]
fn the_size_and_the_turn_are_given_to_the_shot() {
    let (mut h, seen) = host_with_pictures(host());
    let r = ok(
        &mut h,
        "prefab.picture",
        json!({"prefab": "marker", "size_px": 64, "yaw_deg": 90}),
    );
    assert_eq!(
        (r["width"].clone(), r["height"].clone()),
        (json!(64), json!(64))
    );
    assert_eq!(r["yaw_deg"], 90.0);
    let seen = seen.borrow();
    let s = seen.last().unwrap();
    assert_eq!((s.request.width, s.request.height), (64, 64));
    let instance = s
        .world
        .entity(s.world.prefab_instances("marker")[0])
        .unwrap();
    assert_eq!(instance.rotation_y_deg, 90.0);
    drop(seen);
    // Out of range or ill-typed: refused naming the parameter.
    for (params, parameter) in [
        (json!({"prefab": "marker", "size_px": 8}), "`size_px`"),
        (json!({"prefab": "marker", "size_px": 4097}), "`size_px`"),
        (json!({"prefab": "marker", "yaw_deg": 361}), "`yaw_deg`"),
        (json!({"prefab": "marker", "size_px": 96.5}), "`size_px`"),
        (json!({"prefab": "no-such"}), "`prefab`"),
        (json!({"prefab": "marker", "spin": 4}), "`spin`"),
        (json!({"size_px": 96}), "`prefab`"),
    ] {
        let e = err(&mut h, "prefab.picture", params.clone());
        assert!(
            e.starts_with("prefab.picture: bad parameters: ") && e.contains(parameter),
            "{params}: {e}"
        );
    }
}

/// What a window's pictures are: no world on request (its frames are its own), and a prefab
/// alone for its catalog, drawn its own way.
struct Tiles {
    drawn: Rc<RefCell<Vec<(String, u32, f64)>>>,
}

impl Pictures for Tiles {
    fn render(
        &mut self,
        _world: &World,
        _heights: Option<&HeightField>,
        _view_revision: u64,
        _request: &RenderRequest,
    ) -> Result<Rendered, String> {
        Err("a window's pictures draw no world on request".to_string())
    }

    fn draws_worlds(&self) -> bool {
        false
    }

    fn prefab(&mut self, shot: &PrefabShot) -> Result<Rendered, String> {
        self.drawn
            .borrow_mut()
            .push((shot.prefab.clone(), shot.size_px, shot.yaw_deg));
        Ok(Rendered {
            png: PNG_1X1.to_vec(),
            info: json!({"renderer": "tiles", "problems": []}),
        })
    }
}

#[test]
fn a_windows_pictures_draw_the_prefab_and_no_world_on_request() {
    let drawn = Rc::new(RefCell::new(Vec::new()));
    let mut h = host().with_pictures(Box::new(Tiles {
        drawn: drawn.clone(),
    }));
    let e = err(&mut h, "view.render", json!({}));
    assert!(e.contains("draw no world on request"), "{e}");
    // The command list says which, before either is sent.
    let list = commands(&mut h, json!({}));
    let of = |id: &str| {
        list.iter()
            .find(|c| c["id"] == id)
            .unwrap_or_else(|| panic!("{id} is listed: {list:?}"))
            .clone()
    };
    assert_eq!(of("view.render")["enabled"], false);
    assert_eq!(of("attachment.posed")["enabled"], false);
    assert_eq!(of("prefab.picture")["enabled"], true);
    assert_eq!(
        of("view.screenshot")["enabled"],
        false,
        "no window frame in this host"
    );
    let r = ok(
        &mut h,
        "prefab.picture",
        json!({"prefab": "marker", "size_px": 48}),
    );
    assert_eq!(r["drawn"], true);
    assert_eq!(r["renderer"], "tiles");
    assert_eq!(r["width"], 48);
    assert_eq!(*drawn.borrow(), vec![("marker".to_string(), 48, 0.0)]);
}

#[test]
fn a_windows_pictures_stream_nothing_so_view_streaming_asks_the_window_s_frame() {
    // With pictures that draw no world on request, `view.streaming` is as for a host
    // without pictures: it needs the window's frame, and the tiles are never asked.
    let mut h = host().with_pictures(Box::new(Tiles {
        drawn: Rc::new(RefCell::new(Vec::new())),
    }));
    let e = err(&mut h, "view.streaming", json!({"on": true}));
    assert!(
        e.ends_with("needs one: the command line's pictures, or a window"),
        "{e}"
    );
    let list = commands(&mut h, json!({"id": "view.streaming"}));
    assert_eq!(list[0]["enabled"], false, "no window frame: {list:?}");
    assert_eq!(
        list[0]["disabledReason"],
        "this host has no renderer, and streaming cells needs one: the command line's pictures, \
         or a window"
    );
    // With the frame, the command is enabled and the window's frame is the one asked: a
    // frame that was not asked for its streamer before the line says so (the control asks
    // it, as for `view.screenshot`), where the tiles would have said they cannot stream.
    let mut h = host_with_frame(
        host().with_pictures(Box::new(Tiles {
            drawn: Rc::new(RefCell::new(Vec::new())),
        })),
        json!({}),
    );
    let list = commands(&mut h, json!({"id": "view.streaming"}));
    assert_eq!(list[0]["enabled"], true, "{list:?}");
    let e = err(&mut h, "view.streaming", json!({"on": true}));
    assert!(e.contains("was not asked for its streamer"), "{e}");
    assert!(!e.contains("does not stream cells"), "{e}");
}

#[test]
fn while_the_world_plays_the_picture_is_asked_and_nothing_of_it_is_journaled() {
    let (mut h, seen) = host_with_pictures(host());
    ok(&mut h, "sim.start", json!({}));
    ok(
        &mut h,
        "sim.input",
        json!({"entity": "Scout", "forward": 1, "yaw_deg": 0}),
    );
    ok(&mut h, "sim.step", json!({"ticks": 30}));
    let r = ok(&mut h, "prefab.picture", json!({"prefab": "marker"}));
    assert_eq!(r["drawn"], true);
    let entries: Vec<String> = h
        .session()
        .journal()
        .unwrap()
        .entries
        .iter()
        .map(|e| e.command.clone())
        .collect();
    assert!(entries.iter().all(|c| c != "prefab.picture"), "{entries:?}");
    // A query: the simulation stands where it stood, and the shot is the same as ever.
    let seen = seen.borrow();
    let s = seen.last().unwrap();
    assert_eq!(s.world.entity_count(), 2);
    assert!(
        s.request.bodies.is_empty(),
        "the prefab's world has no bodies"
    );
    assert_eq!(s.request.tick, 0);
    assert_eq!(s.request.time_s, 0.0);
}

#[test]
fn the_command_list_shows_the_command_as_the_engines() {
    let mut h = host();
    let list = commands(&mut h, json!({"id": "prefab.picture"}));
    assert_eq!(list.len(), 1);
    let doc = &list[0];
    assert_eq!(doc["scope"], "query");
    assert_eq!(doc["right"], "local");
    let names: Vec<&str> = doc["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["prefab", "size_px", "yaw_deg", "path"], "{doc}");
}
