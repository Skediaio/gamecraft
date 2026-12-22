//! `view.render` hands its pictures the world a picture shows: while nothing plays, the
//! document with every door that stands open where its panel stands, as the running world
//! started from it has the door at its first tick (`Session::picture_world`;
//! `docs/decisions.md`, 2026-12-22). The document itself keeps the closed pose. Until
//! 2026-12-22 the pictures were handed the document as it is written, so they drew the panel
//! of a door that stands open across the doorway, where the queries no longer met it. The
//! pictures the tests take here draw nothing: the fake pictures remember the world they were
//! handed.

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
use gamecraft_automation::{Access, Host};
use gamecraft_world::World;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::rc::Rc;

/// Where an entity stands: its position and its turn, degrees.
type Pose = ([f64; 3], f64);

/// A host on a flat world with the doorway of the engine's door tests (`it/door_queries.rs`):
/// a door 0.9 m wide across x at the origin with `door` beside `open_s` 0.5 s, and a wall on
/// each side of it. No pictures.
fn doorway(door: Value) -> Host {
    let mut h = empty_host();
    ok(
        &mut h,
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 4}),
    );
    let mut component = json!({"type": "door", "open_s": 0.5});
    component
        .as_object_mut()
        .unwrap()
        .extend(door.as_object().unwrap().clone());
    ok(
        &mut h,
        "entity.add",
        json!({"name": "Door", "at": [0, 0], "components": [
            {"type": "shape", "kind": "box", "size": [0.9, 2.0, 0.04], "solid": true}, component]}),
    );
    for (name, x) in [("WallL", -3.45), ("WallR", 3.45)] {
        ok(
            &mut h,
            "entity.add",
            json!({"name": name, "at": [x, 0], "components": [
                {"type": "shape", "kind": "box", "size": [6.0, 3.0, 0.3]}]}),
        );
    }
    h
}

/// Where the world `world` puts the door.
fn door_of(world: &World) -> Pose {
    let id = world.find("Door").unwrap();
    let door = world.entity(id).unwrap();
    (door.position, door.rotation_y_deg)
}

/// Where the last picture was told the door stands.
fn handed(seen: &Rc<RefCell<Vec<Seen>>>) -> Pose {
    door_of(&seen.borrow().last().unwrap().world)
}

/// Where a running world started from `document` puts the door at its first tick: the
/// oracle of every picture of that document.
fn running(document: &World) -> Pose {
    let mut h = Host::new(document.clone(), Access::default());
    h.session_mut().run("sim.start", &json!({})).unwrap();
    door_of(h.session().current_world())
}

/// Where the door of `world` stands as its component says it stands: the pose the simulation
/// gives it at its take-over.
fn standing(document: &World) -> Pose {
    let id = document.find("Door").unwrap();
    let entity = document.entity(id).unwrap();
    let pose = entity
        .door()
        .unwrap()
        .standing_pose(entity.door().unwrap().open, entity)
        .unwrap();
    (pose.position, pose.rotation_y_deg)
}

fn close(a: Pose, b: Pose) -> bool {
    a.1 == b.1 && a.0.iter().zip(&b.0).all(|(x, y)| (x - y).abs() <= 1e-9)
}

/// One picture, which must be drawn.
fn picture(h: &mut Host, seen: &Rc<RefCell<Vec<Seen>>>) -> Pose {
    ok(
        h,
        "view.render",
        json!({"camera": {"position": [0, 2, -5], "target": [0, 1, 0]}}),
    );
    handed(seen)
}

fn run(h: &mut Host, command: &str, params: Value) {
    let reply = execute(h, command, params);
    assert_eq!(reply["ok"], true, "{command}: {reply}");
}

#[test]
fn a_door_that_stands_open_is_handed_to_the_pictures_where_it_stands() {
    let (mut h, seen) = host_with_pictures(doorway(json!({"open": true})));
    let pose = picture(&mut h, &seen);
    // Hinged on its left edge at x = -0.45, the panel turned a quarter turn into its front
    // (the north): its centre is at (-0.45, 0, -0.45) and its length lies along z.
    assert!(close(pose, ([-0.45, 0.0, -0.45], 90.0)), "{pose:?}");
    // It is where a running world started from the same document has it at its first tick,
    // by the one function that says where a door stands.
    assert!(close(pose, running(h.session().document())), "{pose:?}");
    assert!(close(pose, standing(h.session().document())), "{pose:?}");
    // The document keeps the closed pose and says with `open` where the panel stands.
    let document = door_of(h.session().document());
    assert_eq!(document, ([0.0, 0.0, 0.0], 0.0));
    let got = ok(&mut h, "entity.get", json!({"id": "Door"}));
    assert_eq!(got["position"], json!([0.0, 0.0, 0.0]), "{got}");
    let door = got["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "door")
        .unwrap();
    assert_eq!(door["open"], true, "{got}");
    // While it plays, the pictures are handed the running world itself.
    run(&mut h, "sim.start", json!({}));
    ok(&mut h, "view.render", json!({}));
    assert_eq!(handed(&seen), running(h.session().document()));
    assert_eq!(
        seen.borrow().last().unwrap().world,
        *h.session().current_world()
    );
}

#[test]
fn a_closed_door_is_handed_to_the_pictures_as_the_document_has_it() {
    let (mut h, seen) = host_with_pictures(doorway(json!({})));
    let pose = picture(&mut h, &seen);
    assert_eq!(pose, ([0.0, 0.0, 0.0], 0.0));
    // As it is written.
    assert_eq!(&seen.borrow().last().unwrap().world, h.session().document());
    assert!(close(pose, running(h.session().document())), "{pose:?}");
}

#[test]
fn the_world_handed_to_the_pictures_follows_the_document_through_every_change_of_a_door() {
    let (mut h, seen) = host_with_pictures(doorway(json!({})));
    let closed = picture(&mut h, &seen);
    assert_eq!(closed, ([0.0, 0.0, 0.0], 0.0));
    run(&mut h, "door.open", json!({"entity": "Door"}));
    let open = picture(&mut h, &seen);
    assert!(close(open, standing(h.session().document())), "{open:?}");
    assert!(!close(open, closed), "the door did not move");
    run(&mut h, "door.close", json!({"entity": "Door"}));
    assert_eq!(picture(&mut h, &seen), closed);
    // Open again, then swung the other way, into its back, hinged on its right edge.
    run(&mut h, "door.open", json!({"entity": "Door"}));
    assert_eq!(picture(&mut h, &seen), open);
    run(
        &mut h,
        "door.set",
        json!({"entity": "Door", "swing_deg": -90, "hinge": "right"}),
    );
    let other = picture(&mut h, &seen);
    assert!(!close(other, open) && !close(other, closed), "{other:?}");
    assert!(close(other, standing(h.session().document())), "{other:?}");
    // A door taken off, and put back.
    run(&mut h, "door.remove", json!({"entity": "Door"}));
    assert_eq!(picture(&mut h, &seen), closed);
    // Back through undo and redo: each picture is the one of that document.
    run(&mut h, "edit.undo", json!({}));
    assert_eq!(picture(&mut h, &seen), other);
    run(&mut h, "edit.undo", json!({}));
    assert_eq!(picture(&mut h, &seen), open);
    run(&mut h, "edit.undo", json!({}));
    assert_eq!(picture(&mut h, &seen), closed);
    run(&mut h, "edit.redo", json!({}));
    assert_eq!(picture(&mut h, &seen), open);
    run(&mut h, "edit.redo", json!({}));
    assert_eq!(picture(&mut h, &seen), other);
    // After a run was stopped, the document is drawn as it is again.
    run(&mut h, "sim.start", json!({}));
    run(&mut h, "sim.stop", json!({}));
    let after = picture(&mut h, &seen);
    assert!(close(after, other), "{after:?}");
    assert!(close(after, standing(h.session().document())), "{after:?}");
}
