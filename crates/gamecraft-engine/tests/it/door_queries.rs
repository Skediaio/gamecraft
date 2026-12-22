//! The queries of a document meet a door where `open` says it stands
//! (`docs/decisions.md`, 2026-12-22): while nothing plays, `query.raycast`,
//! `query.line_of_sight` and `query.cover` answer of a door that stands open as a running
//! world does. The document poses the panel at its closed pose, always, and says with `open`
//! where it stands; a simulation swings it there, and the session hands the queries the
//! document with every door that stands open where its panel stands (the pose the simulation
//! gives it at its take-over, by the same function). The document itself does not change:
//! `entity.get` answers the closed pose. After `door.open`, `door.close`, a door moved,
//! turned, removed, after undo and redo, the next answer is a fresh session's.
//!
//! The world a picture shows while nothing plays (`Session::picture_world`) is that same
//! world: the picture tests of the command line hold its pixels against a running world's
//! (`apps/gamecraft-cli/tests/door_pictures.rs`); these hold the poses, and what a picture
//! costs.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::Session;
use gamecraft_world::{EntityId, ModelBounds, World, entity_walks};
use serde_json::{Value, json};
use std::borrow::Cow;
use std::collections::BTreeMap;

/// The rays every test casts, `[origin, direction]`, and where each ends. Through the
/// doorway from behind the panel (its back, +z), a little down so that the way ends on the
/// terrain; across where the panel stands once it has swung into its front (along -z from its
/// hinge at x = -0.45), from the west and from the east; from the front (north), horizontal;
/// straight down through the middle of the doorway; and at the wall east of the doorway,
/// away from the door.
const RAYS: [[[f64; 3]; 2]; 6] = [
    [[0.0, 1.0, 1.5], [0.0, -0.1, -1.0]],
    [[-2.0, 1.0, -0.45], [1.0, 0.0, 0.0]],
    [[2.0, 1.0, -0.45], [-1.0, 0.0, 0.0]],
    [[0.2, 1.6, -1.5], [0.0, 0.0, 1.0]],
    [[0.0, 5.0, 0.0], [0.0, -1.0, 0.0]],
    [[3.0, 1.0, 3.0], [0.0, 0.0, -1.0]],
];
/// The ray through the doorway.
const THROUGH: usize = 0;
/// The rays across where the open panel stands, from the west and from the east, with the
/// distance at which they meet it (its faces at x = -0.47 and x = -0.43).
const ACROSS: [usize; 2] = [1, 2];
const ACROSS_AT: [f64; 2] = [1.53, 2.43];
/// The line of sight every test asks: through the doorway, chest height.
const SIGHT: [[f64; 3]; 2] = [[0.0, 1.2, 1.5], [0.0, 1.2, -1.5]];

/// A flat world with the doorway of the door tests (`it/doors.rs`): a door 0.9 m wide across
/// x, `north` metres north of the origin (z = -north), with `door` as its `door` component
/// beside `open_s` 0.5 s, and a wall on each side of it. No character and no body, so that a
/// running world's answers have no capsule or body in them to differ from a document's.
fn doorway_north(door: Value, north: f64) -> Session {
    let mut s = Session::new(World::new("Door queries", 3));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap();
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 4}),
    );
    let mut component = json!({"type": "door", "open_s": 0.5});
    component
        .as_object_mut()
        .unwrap()
        .extend(door.as_object().unwrap().clone());
    run(
        "entity.add",
        json!({"name": "Door", "at": [0, -north], "components": [
            {"type": "shape", "kind": "box", "size": [0.9, 2.0, 0.04]}, component]}),
    );
    for (name, x) in [("WallL", -3.45), ("WallR", 3.45)] {
        run(
            "entity.add",
            json!({"name": name, "at": [x, -north], "components": [
                {"type": "shape", "kind": "box", "size": [6.0, 3.0, 0.3]}]}),
        );
    }
    s
}

/// The doorway at the origin.
fn doorway(door: Value) -> Session {
    doorway_north(door, 0.0)
}

/// `query.raycast` over every ray, in order.
fn rays(s: &mut Session) -> Vec<Value> {
    RAYS.iter()
        .map(|[origin, direction]| {
            s.run(
                "query.raycast",
                &json!({"origin": origin, "direction": direction, "max_m": 40}),
            )
            .unwrap()
        })
        .collect()
}

/// `query.line_of_sight` through the doorway.
fn sight(s: &mut Session) -> Value {
    s.run(
        "query.line_of_sight",
        &json!({"from": SIGHT[0], "to": SIGHT[1]}),
    )
    .unwrap()
}

/// `query.cover` for a character standing at the origin, from a threat at the height of
/// standing eyes 30 m north, through the doorway 3 m north of the character.
fn cover(s: &mut Session) -> Value {
    s.run(
        "query.cover",
        &json!({"position": [0, 0, 0], "threat": [0, 1.6, -33], "radius_m": 12}),
    )
    .unwrap()
}

/// A session that sees the document of `s` for the first time: the oracle of every answer.
fn fresh(s: &Session) -> Session {
    Session::new(s.document().clone())
}

/// A session playing the document of `s`: the running world's answers.
fn playing(s: &Session) -> Session {
    let mut p = fresh(s);
    p.run("sim.start", &json!({})).unwrap();
    p
}

/// What `ask` answers in a session that sees the document of `s` for the first time.
fn as_fresh<R>(s: &Session, ask: impl FnOnce(&mut Session) -> R) -> R {
    ask(&mut fresh(s))
}

/// What `ask` answers in a session playing the document of `s`.
fn as_playing<R>(s: &Session, ask: impl FnOnce(&mut Session) -> R) -> R {
    ask(&mut playing(s))
}

/// The entity a ray or a line of sight met, by name.
fn met(answer: &Value) -> String {
    answer["name"].as_str().unwrap_or("").to_owned()
}

#[test]
fn query_raycast_of_the_document_is_a_running_world_s_closed_open_and_after_a_toggle() {
    let mut s = doorway(json!({}));
    // Closed: the panel is met where the document puts it.
    let closed = rays(&mut s);
    assert_eq!(met(&closed[THROUGH]), "Door", "{}", closed[THROUGH]);
    let distance = closed[THROUGH]["distance_m"].as_f64().unwrap();
    assert!((1.47..1.49).contains(&distance), "{distance}");
    for across in ACROSS {
        assert_eq!(closed[across]["hit"], json!(false), "{}", closed[across]);
    }
    assert_eq!(met(&closed[3]), "Door", "{}", closed[3]);
    assert_eq!(met(&closed[4]), "Door", "straight down meets the panel");
    // The running world, before its first tick and after a step, answers the same.
    let mut p = playing(&s);
    assert_eq!(rays(&mut p), closed);
    p.run("sim.step", &json!({"ticks": 3})).unwrap();
    assert_eq!(rays(&mut p), closed);
    // Open: the way through the doorway is free to the terrain, and the panel is met where
    // it stands, across the way.
    s.run("door.open", &json!({"entity": "Door"})).unwrap();
    let open = rays(&mut s);
    assert_eq!(open[THROUGH]["kind"], json!("terrain"), "{}", open[THROUGH]);
    assert!(open[THROUGH]["distance_m"].as_f64().unwrap() > 8.0);
    for (across, at) in ACROSS.into_iter().zip(ACROSS_AT) {
        assert_eq!(met(&open[across]), "Door", "{}", open[across]);
        let distance = open[across]["distance_m"].as_f64().unwrap();
        assert!(
            (at - 0.01..at + 0.01).contains(&distance),
            "{}",
            open[across]
        );
    }
    assert_eq!(open[3]["hit"], json!(false), "{}", open[3]);
    assert_eq!(
        open[4]["kind"],
        json!("terrain"),
        "nothing above the doorway"
    );
    // The wall away from the door is met as before.
    assert_eq!(open[5], closed[5]);
    // The document did not change: the entity is at its closed pose, `open` says where the
    // panel stands.
    let got = s.run("entity.get", &json!({"id": "Door"})).unwrap();
    assert_eq!(got["position"], json!([0.0, 0.0, 0.0]));
    assert_eq!(got["rotation_y_deg"], json!(0.0));
    assert_eq!(
        got["components"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["type"] == "door")
            .unwrap()["open"],
        json!(true)
    );
    // A fresh session, and a running world started from the document, before its first tick
    // and after a step.
    assert_eq!(as_fresh(&s, rays), open);
    let mut p = playing(&s);
    assert_eq!(rays(&mut p), open);
    p.run("sim.step", &json!({"ticks": 3})).unwrap();
    assert_eq!(rays(&mut p), open);
    // Closed again, and open again: the answers of before.
    s.run("door.close", &json!({"entity": "Door"})).unwrap();
    assert_eq!(rays(&mut s), closed);
    s.run("door.open", &json!({"entity": "Door"})).unwrap();
    assert_eq!(rays(&mut s), open);
    // Undo and redo follow.
    s.undo().unwrap();
    assert_eq!(rays(&mut s), closed);
    s.redo().unwrap();
    assert_eq!(rays(&mut s), open);
    // While playing, the panel swings: once it has arrived the running world answers as the
    // document does with the door standing open, and closed again as one that is closed.
    let mut p = playing(&s);
    p.run("door.close", &json!({"entity": "Door"})).unwrap();
    p.run("sim.step", &json!({"seconds": 1.0})).unwrap();
    assert_eq!(rays(&mut p), closed);
    p.run("door.open", &json!({"entity": "Door"})).unwrap();
    p.run("sim.step", &json!({"seconds": 1.0})).unwrap();
    assert_eq!(rays(&mut p), open);
    // Half way the panel is somewhere else: a swing is the running world's own.
    p.run("door.close", &json!({"entity": "Door"})).unwrap();
    p.run("sim.step", &json!({"seconds": 0.25})).unwrap();
    let halfway = rays(&mut p);
    assert_ne!(halfway, closed);
    assert_ne!(halfway, open);
}

#[test]
fn query_line_of_sight_of_the_document_is_a_running_world_s() {
    let mut s = doorway(json!({}));
    let closed = sight(&mut s);
    assert_eq!(closed["clear"], json!(false), "{closed}");
    assert_eq!(met(&closed["blocked_by"]), "Door");
    assert_eq!(as_playing(&s, sight), closed);
    s.run("door.open", &json!({"entity": "Door"})).unwrap();
    let open = sight(&mut s);
    assert_eq!(open["clear"], json!(true), "{open}");
    assert_eq!(as_fresh(&s, sight), open);
    let mut p = playing(&s);
    assert_eq!(sight(&mut p), open);
    p.run("sim.step", &json!({"ticks": 3})).unwrap();
    assert_eq!(sight(&mut p), open);
    s.run("door.close", &json!({"entity": "Door"})).unwrap();
    assert_eq!(sight(&mut s), closed);
}

#[test]
fn query_cover_of_the_document_is_a_running_world_s_and_follows_a_toggle() {
    let mut s = doorway_north(json!({}), 3.0);
    let door = s.document().find("Door").unwrap().0;
    let closed = cover(&mut s);
    assert_eq!(s.cover_builds(), 1);
    // A door the document poses closed is met closed: places behind the panel are protected
    // by it.
    let protected = |answer: &Value| {
        answer["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["protected_by"] == json!(door))
    };
    assert!(protected(&closed), "{closed}");
    assert_eq!(as_playing(&s, cover), closed);
    // Open: the doorway is no cover, and the answer is the running world's and a fresh
    // session's.
    s.run("door.open", &json!({"entity": "Door"})).unwrap();
    let open = cover(&mut s);
    assert_ne!(open, closed);
    assert_eq!(s.cover_builds(), 2, "gathered again after the edit");
    let best = &open["candidates"].as_array().unwrap()[0];
    assert!(
        best["protected_by"] != json!(door),
        "the best place is protected by the panel where it stands open: {open}"
    );
    assert_eq!(as_fresh(&s, cover), open);
    assert_eq!(as_playing(&s, cover), open);
    // Kept from question to question.
    assert_eq!(cover(&mut s), open);
    assert_eq!(s.cover_builds(), 2);
    // Back, and undo and redo.
    s.run("door.close", &json!({"entity": "Door"})).unwrap();
    assert_eq!(cover(&mut s), closed);
    assert_eq!(s.cover_builds(), 3);
    s.undo().unwrap();
    assert_eq!(cover(&mut s), open);
    s.redo().unwrap();
    assert_eq!(cover(&mut s), closed);
}

#[test]
fn after_every_edit_the_queries_answer_as_a_fresh_session_does() {
    let mut s = doorway(json!({}));
    // A second doorway behind the character, for a door that stands open while another
    // comes and goes.
    s.run(
        "entity.add",
        &json!({"name": "Back door", "at": [0, 6], "components": [
            {"type": "shape", "kind": "box", "size": [0.9, 2.0, 0.04]},
            {"type": "door", "open_s": 0.5, "open": true, "swing_deg": -90}]}),
    )
    .unwrap();
    let edits: [(&str, Value); 15] = [
        ("door.open", json!({"entity": "Door"})),
        ("door.close", json!({"entity": "Door"})),
        ("door.open", json!({"entity": "Door"})),
        (
            "door.set",
            json!({"entity": "Door", "swing_deg": -90, "hinge": "right"}),
        ),
        ("door.close", json!({"entity": "Door"})),
        (
            "entity.set",
            json!({"id": "Door", "at": [1.5, -1.0], "rotation_y_deg": 37.0}),
        ),
        ("door.open", json!({"entity": "Door"})),
        ("door.remove", json!({"entity": "Door"})),
        ("entity.remove", json!({"id": "Door"})),
        ("door.open", json!({"entity": "Back door"})),
        ("door.close", json!({"entity": "Back door"})),
        ("entity.remove", json!({"id": "Back door"})),
        (
            "entity.add",
            json!({"name": "Side door", "at": [-5, 2], "rotation_y_deg": 20.0, "components": [
                {"type": "shape", "kind": "box", "size": [0.9, 2.0, 0.04]},
                {"type": "door", "open": true}]}),
        ),
        ("entity.set", json!({"id": "WallL", "at": [-3.45, -0.5]})),
        ("edit.undo", json!({})),
    ];
    let answers = |s: &mut Session| (rays(s), sight(s), cover(s));
    assert_eq!(answers(&mut s), as_fresh(&s, answers));
    for (command, params) in edits {
        s.run(command, &params).unwrap();
        // A session that saw the document all along answers as one that sees it now.
        let expected = as_fresh(&s, answers);
        assert_eq!(answers(&mut s), expected, "after {command} {params}");
        // And as the running world of that document.
        let mut run = playing(&s);
        run.run("sim.step", &json!({"ticks": 2})).unwrap();
        assert_eq!(
            answers(&mut run),
            expected,
            "while playing, after {command} {params}"
        );
    }
    // Undo and redo all the way back, and again.
    while s.undo_left() > 0 {
        s.undo().unwrap();
        assert_eq!(answers(&mut s), as_fresh(&s, answers), "after undo");
    }
    while s.redo_left() > 0 {
        s.redo().unwrap();
        assert_eq!(answers(&mut s), as_fresh(&s, answers), "after redo");
    }
    // A door that is taken out leaves a box where the document puts it, and with the entity
    // gone too the way through the gap is free: each as a session that sees it now.
    let mut p = doorway(json!({"open": true}));
    assert_eq!(rays(&mut p)[THROUGH]["kind"], json!("terrain"));
    p.run("door.remove", &json!({"entity": "Door"})).unwrap();
    assert_eq!(rays(&mut p), as_fresh(&p, rays));
    assert_eq!(
        met(&rays(&mut p)[THROUGH]),
        "Door",
        "a box where the document puts it"
    );
    p.run("entity.remove", &json!({"id": "Door"})).unwrap();
    assert_eq!(rays(&mut p), as_fresh(&p, rays));
    assert_eq!(rays(&mut p)[THROUGH]["kind"], json!("terrain"));
}

#[test]
fn a_door_that_swings_into_its_back_is_met_there_too() {
    // Hinged on its right edge (x = 0.45), swinging into its back (+z): the open panel
    // stands along z from z = 0 to z = 0.9.
    let mut s = doorway(json!({"open": true, "swing_deg": 90, "hinge": "right"}));
    let across = |s: &mut Session| {
        s.run(
            "query.raycast",
            &json!({"origin": [2.0, 1.0, 0.45], "direction": [-1.0, 0.0, 0.0], "max_m": 40.0}),
        )
        .unwrap()
    };
    let answer = across(&mut s);
    assert_eq!(met(&answer), "Door", "{answer}");
    let distance = answer["distance_m"].as_f64().unwrap();
    assert!((1.52..1.54).contains(&distance), "{answer}");
    // The doorway itself is free: the panel is not where it stood closed.
    assert_eq!(rays(&mut s)[THROUGH]["kind"], json!("terrain"));
    assert_eq!(as_fresh(&s, |s| across(s)), answer);
    let mut run = playing(&s);
    run.run("sim.step", &json!({"ticks": 2})).unwrap();
    assert_eq!(across(&mut run), answer);
    assert_eq!(rays(&mut run), rays(&mut s));
}

/// Where an entity stands: its position and its turn, degrees.
type Pose = ([f64; 3], f64);

/// Where `world` puts the door.
fn door_pose(world: &World) -> Pose {
    let door = world.entity(world.find("Door").unwrap()).unwrap();
    (door.position, door.rotation_y_deg)
}

/// The doors of `world` and where it puts them, in id order.
fn doors(world: &World) -> Vec<(EntityId, Pose)> {
    world
        .entities()
        .filter(|e| e.door().is_some())
        .map(|e| (e.id, (e.position, e.rotation_y_deg)))
        .collect()
}

fn close([a, b]: [Pose; 2]) -> bool {
    a.1 == b.1 && a.0.iter().zip(&b.0).all(|(x, y)| (x - y).abs() <= 1e-9)
}

/// The doors of the world a running world started from the document of `s` is at its first
/// tick: the oracle of every picture of that document.
fn running_doors(s: &Session) -> Vec<(EntityId, Pose)> {
    doors(playing(s).current_world())
}

/// The world a picture shows while nothing plays is the world the queries read: a door that
/// stands open is where a running world started from the document has it at its first tick,
/// and the document keeps the closed pose. It is a copy only while a door stands open.
#[test]
fn the_world_a_picture_shows_poses_a_door_that_stands_open_as_a_running_world_does() {
    let s = doorway(json!({"open": true}));
    let shown = s.picture_world();
    let pose = door_pose(&shown);
    // Hinged on its left edge at x = -0.45, the panel turned a quarter turn into its front
    // (the north): its centre is at (-0.45, 0, -0.45).
    assert!(close([pose, ([-0.45, 0.0, -0.45], 90.0)]), "{pose:?}");
    assert!(matches!(shown, Cow::Owned(_)), "a copy: a door stands open");
    // A running world's, at its first tick, and a fresh session's picture.
    assert_eq!(doors(&shown), running_doors(&s));
    assert_eq!(
        doors(&shown),
        as_fresh(&s, |f| doors(f.picture_world().as_ref()))
    );
    drop(shown);
    // The document itself keeps the closed pose, and is what `current_world` answers.
    assert_eq!(door_pose(s.document()), ([0.0, 0.0, 0.0], 0.0));
    assert!(std::ptr::eq(s.current_world(), s.document()));
    // While it plays, the picture is handed the running world itself.
    let mut p = playing(&s);
    let shown = p.picture_world();
    assert!(matches!(shown, Cow::Borrowed(_)));
    assert!(std::ptr::eq(shown.as_ref(), p.current_world()));
    assert_eq!(doors(&shown), running_doors(&s));
    drop(shown);
    p.run("sim.step", &json!({"ticks": 3})).unwrap();
    let shown = p.picture_world();
    assert!(std::ptr::eq(shown.as_ref(), p.current_world()));
}

/// While no door of the document stands open the world a picture shows is the document
/// itself, borrowed: nothing is copied for it.
#[test]
fn the_world_a_picture_shows_is_the_document_itself_while_no_door_stands_open() {
    let mut s = doorway(json!({}));
    let shown = s.picture_world();
    assert!(matches!(shown, Cow::Borrowed(_)));
    assert!(std::ptr::eq(shown.as_ref(), s.document()));
    assert_eq!(doors(&shown), running_doors(&s));
    drop(shown);
    // Open: a copy. Closed again: the document itself again.
    s.run("door.open", &json!({"entity": "Door"})).unwrap();
    assert!(matches!(s.picture_world(), Cow::Owned(_)));
    s.run("door.close", &json!({"entity": "Door"})).unwrap();
    let shown = s.picture_world();
    assert!(std::ptr::eq(shown.as_ref(), s.document()));
    drop(shown);
    // A door that stands open and is taken off the entity: a box where the document puts it.
    s.run("door.open", &json!({"entity": "Door"})).unwrap();
    s.run("door.remove", &json!({"entity": "Door"})).unwrap();
    let shown = s.picture_world();
    assert!(std::ptr::eq(shown.as_ref(), s.document()));
    assert_eq!(door_pose(&shown), ([0.0, 0.0, 0.0], 0.0));
    drop(shown);
    // Back through the undo stack: the door is back standing open (a copy), closed again,
    // open again, and closed as the document was made.
    s.undo().unwrap();
    let shown = s.picture_world();
    assert!(
        matches!(shown, Cow::Owned(_)),
        "after undo: the door is back, open"
    );
    assert_eq!(doors(&shown), running_doors(&s));
    drop(shown);
    s.undo().unwrap();
    assert!(std::ptr::eq(s.picture_world().as_ref(), s.document()));
    s.undo().unwrap();
    assert!(matches!(s.picture_world(), Cow::Owned(_)));
    s.undo().unwrap();
    assert!(std::ptr::eq(s.picture_world().as_ref(), s.document()));
    assert!(
        s.document()
            .entity(s.document().find("Door").unwrap())
            .unwrap()
            .door()
            .is_some_and(|door| !door.open),
        "a closed door again, as the document was made"
    );
}

/// After every change of a door the picture is the picture of that document: what a running
/// world started from it shows at its first tick, and what a fresh session's picture shows.
#[test]
fn the_world_a_picture_shows_follows_the_document_through_every_change_of_a_door() {
    let mut s = doorway(json!({}));
    // A second doorway behind the first, for a door that stands open while another comes and
    // goes.
    s.run(
        "entity.add",
        &json!({"name": "Back door", "at": [0, 6], "components": [
            {"type": "shape", "kind": "box", "size": [0.9, 2.0, 0.04]},
            {"type": "door", "open_s": 0.5, "open": true, "swing_deg": -90}]}),
    )
    .unwrap();
    let picture = |s: &mut Session| doors(s.picture_world().as_ref());
    assert_eq!(picture(&mut s), running_doors(&s));
    let edits: [(&str, Value); 14] = [
        ("door.open", json!({"entity": "Door"})),
        ("door.close", json!({"entity": "Door"})),
        ("door.open", json!({"entity": "Door"})),
        (
            "door.set",
            json!({"entity": "Door", "swing_deg": -90, "hinge": "right"}),
        ),
        ("door.close", json!({"entity": "Door"})),
        (
            "entity.set",
            json!({"id": "Door", "at": [1.5, -1.0], "rotation_y_deg": 37.0}),
        ),
        ("door.open", json!({"entity": "Door"})),
        ("door.remove", json!({"entity": "Door"})),
        ("entity.remove", json!({"id": "Door"})),
        ("door.open", json!({"entity": "Back door"})),
        ("door.close", json!({"entity": "Back door"})),
        ("entity.remove", json!({"id": "Back door"})),
        (
            "entity.add",
            json!({"name": "Side door", "at": [-5, 2], "rotation_y_deg": 20.0, "components": [
                {"type": "shape", "kind": "box", "size": [0.9, 2.0, 0.04]},
                {"type": "door", "open": true}]}),
        ),
        ("entity.set", json!({"id": "WallL", "at": [-3.45, -0.5]})),
    ];
    for (command, params) in edits {
        s.run(command, &params).unwrap();
        let expected = running_doors(&s);
        assert_eq!(picture(&mut s), expected, "after {command} {params}");
        assert_eq!(
            as_fresh(&s, picture),
            expected,
            "a fresh session's, after {command} {params}"
        );
    }
    // Undo and redo all the way back, and again.
    while s.undo_left() > 0 {
        s.undo().unwrap();
        assert_eq!(picture(&mut s), running_doors(&s), "after undo");
        assert_eq!(as_fresh(&s, picture), picture(&mut s), "after undo");
    }
    while s.redo_left() > 0 {
        s.redo().unwrap();
        assert_eq!(picture(&mut s), running_doors(&s), "after redo");
        assert_eq!(as_fresh(&s, picture), picture(&mut s), "after redo");
    }
}

/// What a picture costs while nothing plays, counted with `entity_walks` and never by the
/// clock (AGENTS.md rule 18): the doors of the document are found in one walk the first time,
/// and nothing is walked again between two changes or after one: the door is followed through
/// the entities the change touched. The spatial index is a query's: a picture alone never
/// builds it, and a query after pictures answers as a fresh session's.
#[test]
fn a_picture_while_nothing_plays_walks_the_world_once_and_never_builds_the_index() {
    let mut s = doorway(json!({"open": true}));
    let before = entity_walks();
    let first = s.picture_world();
    assert_eq!(
        entity_walks() - before,
        1,
        "the doors of the document, once"
    );
    drop(first);
    let before = entity_walks();
    let _ = s.picture_world();
    let _ = s.picture_world();
    assert_eq!(
        entity_walks() - before,
        0,
        "nothing changed between the pictures"
    );
    // A change that touched one entity: the door is looked at, the world is not walked.
    s.run("door.close", &json!({"entity": "Door"})).unwrap();
    let before = entity_walks();
    let _ = s.picture_world();
    assert_eq!(
        entity_walks() - before,
        0,
        "followed through the entity the change touched"
    );
    // A host's handing over of a model's bounds changes the document without changing its
    // revision: the next picture is brought up to date all the same, without a walk, and is
    // the document as it is now.
    let bounds = BTreeMap::from([(
        "props/crate.glb".to_string(),
        ModelBounds {
            min: [-0.5; 3],
            max: [0.5; 3],
        },
    )]);
    let revision = s.revision();
    s.set_model_bounds(bounds);
    assert_eq!(
        s.revision(),
        revision,
        "a handing over is not a change of the document's text"
    );
    let before = entity_walks();
    let shown = s.picture_world();
    assert_eq!(entity_walks() - before, 0, "after a handing over");
    assert_eq!(
        shown.all_model_bounds(),
        s.document().all_model_bounds(),
        "the picture's world is the document as it is now"
    );
    assert_eq!(doors(&shown), running_doors(&s));
    drop(shown);
    // A query builds the index of what the queries read; the pictures go on walking nothing,
    // and the queries answer as a fresh session's.
    let answers = rays(&mut s);
    let before = entity_walks();
    let _ = s.picture_world();
    assert_eq!(
        entity_walks() - before,
        0,
        "after a query, between two changes"
    );
    assert_eq!(rays(&mut s), answers);
    s.run("door.open", &json!({"entity": "Door"})).unwrap();
    assert_eq!(rays(&mut s), as_fresh(&s, rays));
    let before = entity_walks();
    let _ = s.picture_world();
    assert_eq!(entity_walks() - before, 0, "after a query, after a change");
    assert_eq!(rays(&mut s), as_fresh(&s, rays));
    assert_eq!(sight(&mut s), as_fresh(&s, sight));
    assert_eq!(cover(&mut s), as_fresh(&s, cover));
}
