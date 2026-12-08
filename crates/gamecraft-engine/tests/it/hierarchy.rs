//! Any entity can belong to another (`docs/design/journal.md`, *Any entity's parent*):
//! `entity.add` below a parent, `entity.attach` and `entity.detach`, and the children the tick
//! carries while the world plays.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use crate::vehicles::world_with_car;

use common::{example, refuse};
use gamecraft_engine::Session;
use gamecraft_world::hierarchy::relative;
use gamecraft_world::{EntityId, World};
use serde_json::{Value, json};

/// A small box nothing meets, as a component.
fn marker() -> Value {
    json!({"type": "shape", "kind": "box", "size": [0.1, 0.3, 0.1], "solid": false})
}

fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= 1e-9)
}

fn id_of(answer: &Value) -> u64 {
    answer["id"].as_u64().unwrap()
}

/// The entity `reference` names (an id or a name), as `entity.get` shows it.
fn get(s: &mut Session, reference: &str) -> Value {
    s.run("entity.get", &json!({"id": reference})).unwrap()
}

/// The place of `child` in the frame of `parent`, as both stand in the world of `world`.
fn offset_of(world: &World, parent: EntityId, child: EntityId) -> [f64; 3] {
    let (Some(parent), Some(child)) = (world.entity(parent), world.entity(child)) else {
        panic!("both entities are in the world");
    };
    relative(
        parent.position,
        parent.orientation(),
        child.position,
        child.orientation(),
    )
    .0
}

/// The turn of `child` relative to `parent`, in degrees about y.
fn turn_of(world: &World, parent: EntityId, child: EntityId) -> f64 {
    let parent = world.entity(parent).unwrap();
    let child = world.entity(child).unwrap();
    relative(
        parent.position,
        parent.orientation(),
        child.position,
        child.orientation(),
    )
    .1
    .yaw_deg
}

/// The car's box of 1.8 x 0.6 x 4 m with a child on it: the session, not playing.
fn car_session() -> (Session, u64) {
    let mut s = Session::new(world_with_car("Car"));
    let car = id_of(&get(&mut s, "Car"));
    let mirror = s
        .run(
            "entity.add",
            &json!({"name": "Mirror", "parent": "Car", "position": [0.5, 1.0, -1.0], "rotation_y_deg": 10,
                "components": [marker()]}),
        )
        .unwrap();
    assert_eq!(mirror["parent"].as_u64(), Some(car), "{mirror}");
    (s, car)
}

#[test]
fn added_below_a_parent_it_is_placed_in_the_parents_frame_and_rides() {
    let mut s = example();
    let scout = get(&mut s, "Scout");
    let scout_id = scout["id"].as_u64().unwrap();
    // The place given is in the parent's frame: half a metre to Scout's right, 1.7 m up.
    let answer = s
        .run(
            "entity.add",
            &json!({"name": "Banner", "parent": "Scout", "position": [0.5, 1.7, 0.0], "rotation_y_deg": 90,
                "components": [marker()]}),
        )
        .unwrap();
    let banner = id_of(&answer);
    assert_eq!(answer["parent"].as_u64(), Some(scout_id), "{answer}");
    let at = scout["position"].as_array().unwrap();
    let expected = [
        at[0].as_f64().unwrap() + 0.5,
        at[1].as_f64().unwrap() + 1.7,
        at[2].as_f64().unwrap(),
    ];
    let where_it_stands = answer["position"].as_array().unwrap();
    let where_it_stands = [
        where_it_stands[0].as_f64().unwrap(),
        where_it_stands[1].as_f64().unwrap(),
        where_it_stands[2].as_f64().unwrap(),
    ];
    assert!(near(where_it_stands, expected), "{answer}");
    let shown = get(&mut s, &banner.to_string());
    assert_eq!(shown["parent"].as_u64(), Some(scout_id), "{shown}");
    assert_eq!(shown["rotation_y_deg"].as_f64(), Some(90.0), "{shown}");
    s.document().validate().unwrap();
    // The parent moves: the child rides, at its place in the parent's frame.
    let before = offset_of(s.current_world(), EntityId(scout_id), EntityId(banner));
    assert!(near(before, [0.5, 1.7, 0.0]), "{before:?}");
    s.run(
        "entity.set",
        &json!({"id": "Scout", "at": [4, -6], "rotation_y_deg": 45}),
    )
    .unwrap();
    let after = offset_of(s.current_world(), EntityId(scout_id), EntityId(banner));
    assert!(near(after, [0.5, 1.7, 0.0]), "{after:?}");
    // Removed with its parent; and the undo of the add leaves no parent behind.
    let depth = common::undo_depth(&s);
    s.run("entity.remove", &json!({"id": scout_id})).unwrap();
    assert!(s.run("entity.get", &json!({"id": banner})).is_err());
    s.undo().unwrap();
    assert_eq!(common::undo_depth(&s), depth, "one step");
    s.undo().unwrap();
    s.undo().unwrap();
    let shown = s.run("entity.get", &json!({"id": banner}));
    assert!(shown.is_err(), "the add is undone: {shown:?}");
    s.document().validate().unwrap();
    // Without the place, or with a placement of the world, or a parent that is not there.
    refuse(
        &mut s,
        "entity.add",
        json!({"parent": "Scout"}),
        &["`position`"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"parent": "Scout", "at": [4, -6]}),
        &["`at`", "`parent`"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"parent": "Scout", "position": [0, 1, 0], "offset_m": 1}),
        &["`offset_m`"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"parent": "Scout", "span": {"from": [0, 0], "to": [4, 0]}}),
        &["`span`", "`parent`"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"parent": "Nobody", "position": [0, 1, 0]}),
        &["`parent`"],
    );
}

#[test]
fn attached_it_keeps_its_world_pose_detached_it_stays_and_undo_restores_the_parent() {
    let mut s = example();
    let crate_ = get(&mut s, "Crate")["id"].as_u64().unwrap();
    let post = id_of(
        &s.run(
            "entity.add",
            &json!({"name": "Post", "position": [3.0, 0.0, 3.0], "components": [marker()]}),
        )
        .unwrap(),
    );
    let where_it_stands = get(&mut s, &post.to_string())["position"].clone();
    let answer = s
        .run("entity.attach", &json!({"id": post, "parent": "Crate"}))
        .unwrap();
    assert_eq!(
        answer,
        json!({"id": post, "parent": crate_, "position": where_it_stands}),
        "{answer}"
    );
    let shown = get(&mut s, &post.to_string());
    assert_eq!(shown["parent"].as_u64(), Some(crate_), "{shown}");
    assert_eq!(shown["position"], where_it_stands, "it did not move");
    s.document().validate().unwrap();
    // The crate turns and goes elsewhere: the post keeps its place in its frame.
    let before = offset_of(s.current_world(), EntityId(crate_), EntityId(post));
    s.run(
        "entity.set",
        &json!({"id": "Crate", "at": [10, 10], "rotation_y_deg": 90}),
    )
    .unwrap();
    let after = offset_of(s.current_world(), EntityId(crate_), EntityId(post));
    assert!(near(after, before), "{before:?} then {after:?}");
    // Detached: it stays where it is, on its own, and the crate moves without it.
    let where_it_is = get(&mut s, &post.to_string())["position"].clone();
    let answer = s.run("entity.detach", &json!({"id": post})).unwrap();
    assert_eq!(
        answer,
        json!({"id": post, "parent": null, "position": where_it_is})
    );
    let shown = get(&mut s, &post.to_string());
    assert_eq!(shown["parent"], Value::Null, "{shown}");
    assert_eq!(shown["position"], where_it_is, "it did not move");
    s.run("entity.set", &json!({"id": "Crate", "at": [20, 20]}))
        .unwrap();
    assert_eq!(get(&mut s, &post.to_string())["position"], where_it_is);
    s.run("entity.remove", &json!({"id": crate_})).unwrap();
    assert!(s.run("entity.get", &json!({"id": post})).is_ok());
    s.undo().unwrap();
    s.undo().unwrap();
    // Undo takes the detach back, and the attach with it.
    let depth = common::undo_depth(&s);
    s.undo().unwrap();
    assert_eq!(
        get(&mut s, &post.to_string())["parent"].as_u64(),
        Some(crate_)
    );
    // Then the crate's last move, then the attach.
    s.undo().unwrap();
    s.undo().unwrap();
    assert_eq!(get(&mut s, &post.to_string())["parent"], Value::Null);
    assert_eq!(common::undo_depth(&s) + 3, depth, "three steps");
    s.redo().unwrap();
    assert_eq!(
        get(&mut s, &post.to_string())["parent"].as_u64(),
        Some(crate_)
    );
    s.document().validate().unwrap();
    // Twice is an error that says so.
    s.run("entity.detach", &json!({"id": post})).unwrap();
    refuse(&mut s, "entity.detach", json!({"id": post}), &["no parent"]);
}

#[test]
fn attached_without_keeping_its_world_pose_it_takes_its_position_as_its_offset() {
    let mut s = example();
    let crate_ = get(&mut s, "Crate");
    let at = crate_["position"].clone();
    let post = id_of(
        &s.run(
            "entity.add",
            &json!({"name": "Post", "position": [0.5, 1.0, 0.0], "rotation_y_deg": 10, "components": [marker()]}),
        )
        .unwrap(),
    );
    let answer = s
        .run(
            "entity.attach",
            &json!({"id": post, "parent": "Crate", "keep_world": false}),
        )
        .unwrap();
    // Half a metre to the crate's right and a metre up: the crate faces north, so that is
    // +x of the world.
    assert_eq!(
        answer["position"],
        json!([
            at[0].as_f64().unwrap() + 0.5,
            at[1].as_f64().unwrap() + 1.0,
            at[2].as_f64().unwrap()
        ]),
        "{answer}"
    );
    let shown = get(&mut s, &post.to_string());
    assert_eq!(shown["rotation_y_deg"].as_f64(), Some(10.0), "{shown}");
    assert!(near(
        offset_of(
            s.current_world(),
            EntityId(crate_["id"].as_u64().unwrap()),
            EntityId(post)
        ),
        [0.5, 1.0, 0.0]
    ));
    s.document().validate().unwrap();
}

#[test]
fn a_cycle_is_refused_naming_both_entities() {
    let mut s = example();
    let a = id_of(
        &s.run(
            "entity.add",
            &json!({"name": "A", "position": [0.0, 0.0, 0.0], "components": [marker()]}),
        )
        .unwrap(),
    );
    let b = id_of(
        &s.run(
            "entity.add",
            &json!({"name": "B", "position": [0.0, 0.0, 0.0], "components": [marker()]}),
        )
        .unwrap(),
    );
    let c = id_of(
        &s.run(
            "entity.add",
            &json!({"name": "C", "position": [0.0, 0.0, 0.0], "components": [marker()]}),
        )
        .unwrap(),
    );
    s.run("entity.attach", &json!({"id": b, "parent": a}))
        .unwrap();
    s.run("entity.attach", &json!({"id": c, "parent": b}))
        .unwrap();
    for (id, parent) in [(a, a), (a, b), (a, c)] {
        let (of_id, of_parent) = (format!("entity {id}"), format!("entity {parent}"));
        refuse(
            &mut s,
            "entity.attach",
            json!({"id": id, "parent": parent}),
            &[of_id.as_str(), of_parent.as_str()],
        );
    }
    // A chain of parents deeper than sixteen is refused too: sixteen below A, and B under
    // the last of them makes seventeen.
    let mut below = a;
    for _ in 0..16 {
        below = id_of(
            &s.run(
                "entity.add",
                &json!({"parent": below, "position": [0, 0, 0]}),
            )
            .unwrap(),
        );
    }
    refuse(
        &mut s,
        "entity.attach",
        json!({"id": b, "parent": below}),
        &["deeper than"],
    );
    assert_eq!(get(&mut s, &b.to_string())["parent"].as_u64(), Some(a));
    s.document().validate().unwrap();
}

#[test]
fn a_dynamic_body_is_not_attached_and_holds_no_collider_below_it() {
    let mut s = example();
    s.run(
        "entity.set_component",
        &json!({"id": "Crate", "component": {"type": "body"}}),
    )
    .unwrap();
    let crate_ = get(&mut s, "Crate")["id"].as_u64().unwrap();
    let post = id_of(
        &s.run(
            "entity.add",
            &json!({"name": "Post", "position": [3.0, 0.0, 3.0], "components": [{"type": "shape", "kind": "box"}]}),
        )
        .unwrap(),
    );
    // The body itself is not carried by a parent: the physics moves it.
    refuse(
        &mut s,
        "entity.attach",
        json!({"id": "Crate", "parent": post}),
        &["free entity"],
    );
    // Below the body: no collider, and no character.
    refuse(
        &mut s,
        "entity.attach",
        json!({"id": post, "parent": "Crate"}),
        &["collider"],
    );
    refuse(
        &mut s,
        "entity.attach",
        json!({"id": "Scout", "parent": "Crate"}),
        &["no character"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"parent": "Crate", "position": [0, 1, 0], "components": [{"type": "shape", "kind": "box"}]}),
        &["collider"],
    );
    // A box nothing meets rides on it.
    let flag = s
        .run(
            "entity.add",
            &json!({"name": "Flag", "parent": "Crate", "position": [0.5, 1.0, 0.0], "components": [marker()]}),
        )
        .unwrap();
    assert_eq!(flag["parent"].as_u64(), Some(crate_), "{flag}");
    s.document().validate().unwrap();
    // Giving a body to an entity with a child that holds a collider is refused on the body.
    let table = s
        .run(
            "entity.add",
            &json!({"name": "Table", "at": [20, 20], "components": [{"type": "shape", "kind": "box", "size": [2, 1, 1]}]}),
        )
        .unwrap();
    let leg = s
        .run(
            "entity.add",
            &json!({"name": "Leg", "parent": table["id"].clone(), "position": [0.5, -0.5, 0.5],
                "components": [{"type": "shape", "kind": "box", "size": [0.2, 1, 0.2]}]}),
        )
        .unwrap();
    refuse(
        &mut s,
        "body.add",
        json!({"entity": table["id"].clone()}),
        &["children", "collider"],
    );
    assert_eq!(leg["parent"].as_u64(), table["id"].as_u64());
    s.document().validate().unwrap();
}

#[test]
fn a_box_on_a_driving_car_rides_at_its_offset_while_playing() {
    let (mut s, car) = car_session();
    let mirror = get(&mut s, "Mirror")["id"].as_u64().unwrap();
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 120})).unwrap();
    let start = get(&mut s, "Car")["position"].clone();
    s.run("sim.input", &json!({"entity": "Car", "throttle": 1}))
        .unwrap();
    s.run("sim.step", &json!({"seconds": 2})).unwrap();
    let driven = get(&mut s, "Car");
    assert!(
        driven["position"][2].as_f64().unwrap() - start[2].as_f64().unwrap() < -5.0,
        "the car drove: {driven}"
    );
    // Within a nanometre of the car's frame times its offset.
    let offset = offset_of(s.current_world(), EntityId(car), EntityId(mirror));
    assert!(near(offset, [0.5, 1.0, -1.0]), "{offset:?}");
    assert!((turn_of(s.current_world(), EntityId(car), EntityId(mirror)) - 10.0).abs() <= 1e-9);
    // Steering: still at its offset.
    s.run(
        "sim.input",
        &json!({"entity": "Car", "steer": 0.5, "throttle": 0.3}),
    )
    .unwrap();
    s.run("sim.step", &json!({"seconds": 1})).unwrap();
    let offset = offset_of(s.current_world(), EntityId(car), EntityId(mirror));
    assert!(near(offset, [0.5, 1.0, -1.0]), "{offset:?}");
    assert!((turn_of(s.current_world(), EntityId(car), EntityId(mirror)) - 10.0).abs() <= 1e-9);
    s.current_world().validate().unwrap();
}

#[test]
fn attached_and_detached_while_the_world_plays() {
    let mut s = Session::new(world_with_car("Car"));
    let car = id_of(&get(&mut s, "Car"));
    let start = get(&mut s, "Car")["position"].clone();
    // A box on the ground beside where the car stands, on its own.
    let mirror = id_of(
        &s.run(
            "entity.add",
            &json!({"name": "Mirror", "position": [start[0].as_f64().unwrap() + 0.5, start[1].as_f64().unwrap() + 1.0, start[2].as_f64().unwrap() + 1.0],
                "components": [marker()]}),
        )
        .unwrap(),
    );
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 60})).unwrap();
    // Attached while playing: the running world takes it over, and it does not move.
    let where_it_stands = get(&mut s, &mirror.to_string())["position"].clone();
    let answer = s
        .run("entity.attach", &json!({"id": mirror, "parent": car}))
        .unwrap();
    assert_eq!(answer["position"], where_it_stands, "{answer}");
    // Its place in the car's frame, from where both stand (the car rests on its springs).
    let expected = offset_of(s.current_world(), EntityId(car), EntityId(mirror));
    s.run("sim.input", &json!({"entity": "Car", "throttle": 1}))
        .unwrap();
    s.run("sim.step", &json!({"seconds": 2})).unwrap();
    let offset = offset_of(s.current_world(), EntityId(car), EntityId(mirror));
    assert!(near(offset, expected), "{offset:?} vs {expected:?}");
    // Detached while playing: it stays where the car left it, and the car drives on.
    let where_it_is = get(&mut s, &mirror.to_string())["position"].clone();
    let answer = s.run("entity.detach", &json!({"id": mirror})).unwrap();
    assert_eq!(answer["position"], where_it_is, "{answer}");
    s.run("sim.step", &json!({"seconds": 1})).unwrap();
    assert_eq!(get(&mut s, &mirror.to_string())["position"], where_it_is);
    assert!(
        (get(&mut s, "Car")["position"][2].as_f64().unwrap() - where_it_is[2].as_f64().unwrap())
            .abs()
            > 5.0,
        "the car drove on"
    );
    s.current_world().validate().unwrap();
    // The parent of the document did not change: stopping without keeping leaves it as it was.
    assert_eq!(s.document().entity(EntityId(mirror)).unwrap().parent, None);
}

#[test]
fn a_child_of_a_walking_character_is_carried_while_playing() {
    let mut s = example();
    let scout = get(&mut s, "Scout")["id"].as_u64().unwrap();
    let banner = s
        .run(
            "entity.add",
            &json!({"name": "Banner", "parent": "Scout", "position": [0.4, 1.7, 0.2], "components": [marker()]}),
        )
        .unwrap();
    let banner = id_of(&banner);
    s.run("sim.start", &json!({})).unwrap();
    let start = get(&mut s, "Scout")["position"].clone();
    s.run("sim.input", &json!({"entity": "Scout", "forward": 1}))
        .unwrap();
    s.run("sim.step", &json!({"seconds": 1})).unwrap();
    let scout_now = get(&mut s, "Scout");
    let went = scout_now["position"][2].as_f64().unwrap() - start[2].as_f64().unwrap();
    assert!(went < -0.5, "Scout walked: {scout_now}");
    let offset = offset_of(s.current_world(), EntityId(scout), EntityId(banner));
    assert!(near(offset, [0.4, 1.7, 0.2]), "{offset:?}");
    s.run("sim.step", &json!({"seconds": 2})).unwrap();
    let offset = offset_of(s.current_world(), EntityId(scout), EntityId(banner));
    assert!(near(offset, [0.4, 1.7, 0.2]), "{offset:?}");
    s.current_world().validate().unwrap();
}

#[test]
fn bad_parameters_name_the_parameter() {
    let mut s = example();
    for (command, params, needles) in [
        ("entity.attach", json!({}), vec!["missing `id`"]),
        (
            "entity.attach",
            json!({"id": "Crate"}),
            vec!["missing `parent`"],
        ),
        (
            "entity.attach",
            json!({"id": "Nobody", "parent": 1}),
            vec!["`id`"],
        ),
        (
            "entity.attach",
            json!({"id": 1, "parent": "Nobody"}),
            vec!["`parent`"],
        ),
        (
            "entity.attach",
            json!({"id": "Crate", "parent": 1}),
            vec!["below"],
        ),
        (
            "entity.attach",
            json!({"id": "Crate", "parent": 2, "keep_world": "yes"}),
            vec!["`keep_world`"],
        ),
        ("entity.detach", json!({}), vec!["missing `id`"]),
        ("entity.detach", json!({"id": "Nobody"}), vec!["`id`"]),
        ("entity.detach", json!({"id": "Crate"}), vec!["no parent"]),
    ] {
        refuse(&mut s, command, params, &needles);
    }
}
