//! A queue of orders: `gm.order {queue: true}` lets an order wait behind the one a character
//! follows, the engine takes the next when a move arrived, and `gm.waypoint` shifts or takes
//! off one order.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::refuse;
use gamecraft_engine::Session;
use gamecraft_world::{EntityId, World};
use serde_json::{Value, json};

const A: u64 = 1;
const B: u64 = 2;

/// A flat field with two walkers side by side at the origin.
fn field() -> Session {
    let mut s = Session::new(World::new("Queue", 3));
    let mut run = |c: &str, p: Value| s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"));
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 256, "cell_m": 4}),
    );
    for (name, x) in [("A", 0.0), ("B", 3.0)] {
        run(
            "entity.add",
            json!({"name": name, "at": [x, 0], "components": [
                {"type": "character"}, {"type": "behaviour", "mode": "idle"},
                {"type": "tags", "tags": ["squad"]}]}),
        );
    }
    s
}

fn ok(s: &mut Session, c: &str, p: Value) -> Value {
    s.run(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"))
}

fn behaviour(s: &Session, id: u64) -> Value {
    let e = s.current_world().entity(EntityId(id)).unwrap();
    serde_json::to_value(e.behaviour().unwrap()).unwrap()
}

fn at(s: &Session, id: u64) -> [f64; 2] {
    let p = s.current_world().entity(EntityId(id)).unwrap().position;
    [p[0], p[2]]
}

fn near(a: [f64; 2], b: [f64; 2], within: f64) -> bool {
    let (dx, dz) = (a[0] - b[0], a[1] - b[1]);
    (dx * dx + dz * dz).sqrt() <= within
}

#[test]
fn queued_moves_are_walked_one_after_the_other_and_end_in_a_patrol() {
    let mut s = field();
    ok(&mut s, "sim.start", json!({}));
    // The first queued order of a character that holds starts at once: a hold has no end.
    let r = ok(
        &mut s,
        "gm.order",
        json!({"entity": "A", "order": "move", "point": [0, -12], "queue": true}),
    );
    assert_eq!(r["ordered"][0]["route"], json!([[0.0, -12.0]]), "{r}");
    assert!(r["ordered"][0].get("queue").is_none(), "{r}");
    // The next ones wait.
    ok(
        &mut s,
        "gm.order",
        json!({"entity": "A", "order": "move", "point": [12, -12], "queue": true}),
    );
    let r = ok(
        &mut s,
        "gm.order",
        json!({"entity": "A", "order": "patrol", "route": [[12, 0], [20, 0]], "queue": true}),
    );
    assert_eq!(
        r["ordered"][0]["queue"],
        json!([{"order": "move", "route": [[12.0, -12.0]]},
               {"order": "patrol", "route": [[12.0, 0.0], [20.0, 0.0]]}]),
        "{r}"
    );
    assert_eq!(behaviour(&s, A)["route"], json!([[0.0, -12.0]]));
    let overview = ok(&mut s, "gm.overview", json!({}));
    let row = overview["characters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == A)
        .unwrap();
    assert_eq!(row["queue"][0]["order"], "move", "{row}");
    // Nothing waits behind a patrol: it has no end.
    refuse(
        &mut s,
        "gm.order",
        json!({"entity": "A", "order": "hold", "queue": true}),
        &["`queue`", "patrol", "gm.waypoint"],
    );
    // It walks to the first point, then takes the second.
    let mut second_at = None;
    for step in 0..60 {
        ok(&mut s, "sim.step", json!({"seconds": 0.5}));
        if behaviour(&s, A)["route"] == json!([[12.0, -12.0]]) {
            second_at = Some(step);
            break;
        }
    }
    assert!(second_at.is_some(), "the second move never started");
    assert!(near(at(&s, A), [0.0, -12.0], 2.5), "{:?}", at(&s, A));
    assert_eq!(behaviour(&s, A)["queue"].as_array().unwrap().len(), 1);
    // Then the patrol, which stays: the queue is empty and is no longer written.
    ok(&mut s, "sim.step", json!({"seconds": 40}));
    let b = behaviour(&s, A);
    assert_eq!(b["route"], json!([[12.0, 0.0], [20.0, 0.0]]), "{b}");
    assert_eq!(b["mode"], "patrol");
    assert!(b.get("queue").is_none(), "{b}");
    // B was never ordered and stands where it stood.
    assert!(near(at(&s, B), [3.0, 0.0], 0.1));
    // An order without `queue` empties a queue.
    ok(
        &mut s,
        "gm.order",
        json!({"entity": "A", "order": "move", "point": [0, 0]}),
    );
    ok(
        &mut s,
        "gm.order",
        json!({"entity": "A", "order": "move", "point": [5, 5], "queue": true}),
    );
    assert_eq!(behaviour(&s, A)["queue"].as_array().unwrap().len(), 1);
    ok(&mut s, "gm.order", json!({"entity": "A", "order": "hold"}));
    assert!(behaviour(&s, A).get("queue").is_none());
}

#[test]
fn a_directed_queue_replays_to_the_same_hash() {
    let run = || {
        let mut s = field();
        ok(&mut s, "sim.start", json!({}));
        for point in [[0, -8], [8, -8], [8, 0]] {
            ok(
                &mut s,
                "gm.order",
                json!({"entity": "tag:squad", "order": "move", "point": point,
                       "formation": "line", "spacing_m": 2, "queue": true}),
            );
        }
        ok(&mut s, "sim.step", json!({"seconds": 30}))["hash"].clone()
    };
    let first = run();
    assert!(first.is_string(), "{first}");
    assert_eq!(first, run());
}

#[test]
fn a_waypoint_is_shifted_and_taken_off() {
    let mut s = field();
    for point in [[0, -10], [10, -10], [10, 0]] {
        ok(
            &mut s,
            "gm.order",
            json!({"entity": "tag:squad", "order": "move", "point": point, "queue": true}),
        );
    }
    // The second waiting order moves 2 m east for both.
    let r = ok(
        &mut s,
        "gm.waypoint",
        json!({"entity": "tag:squad", "index": 2, "by": [2, 0]}),
    );
    assert_eq!(r["changed"].as_array().unwrap().len(), 2, "{r}");
    assert_eq!(behaviour(&s, B)["queue"][1]["route"], json!([[12.0, 0.0]]));
    // The first waiting one is taken off: the other moves up.
    ok(
        &mut s,
        "gm.waypoint",
        json!({"entity": "A", "index": 1, "remove": true}),
    );
    let b = behaviour(&s, A);
    assert_eq!(
        b["queue"],
        json!([{"mode": "patrol", "route": [[12.0, 0.0]]}])
    );
    // The order followed is shifted, then taken off: the one waiting starts; then none
    // waits and the character holds.
    ok(
        &mut s,
        "gm.waypoint",
        json!({"entity": "A", "index": 0, "by": [-1, 1]}),
    );
    assert_eq!(behaviour(&s, A)["route"], json!([[-1.0, -9.0]]));
    ok(
        &mut s,
        "gm.waypoint",
        json!({"entity": "A", "index": 0, "remove": true}),
    );
    assert_eq!(behaviour(&s, A)["route"], json!([[12.0, 0.0]]));
    let r = ok(
        &mut s,
        "gm.waypoint",
        json!({"entity": "A", "index": 0, "remove": true}),
    );
    assert_eq!(r["changed"][0]["mode"], "idle", "{r}");
    assert_eq!(behaviour(&s, A)["mode"], "idle");
}

#[test]
fn a_waypoint_refuses_what_it_cannot_do() {
    let mut s = field();
    ok(
        &mut s,
        "gm.order",
        json!({"entity": "A", "order": "move", "point": [0, -10]}),
    );
    refuse(
        &mut s,
        "gm.waypoint",
        json!({"entity": "A", "index": 3, "remove": true}),
        &["`index`", "3", "0 waiting"],
    );
    refuse(
        &mut s,
        "gm.waypoint",
        json!({"entity": "A", "index": 0}),
        &["`by`", "`remove: true`"],
    );
    refuse(
        &mut s,
        "gm.waypoint",
        json!({"entity": "A", "index": 0, "by": [1, 1], "remove": true}),
        &["`by`", "`remove: true`"],
    );
    refuse(
        &mut s,
        "gm.waypoint",
        json!({"entity": "B", "index": 0, "by": [1, 1]}),
        &["`by`", "hold", "no point"],
    );
    refuse(
        &mut s,
        "gm.waypoint",
        json!({"entity": "A", "index": 0, "by": [1e12, 0]}),
        &["`by`"],
    );
    refuse(
        &mut s,
        "gm.waypoint",
        json!({"entity": "Nobody", "index": 0, "remove": true}),
        &["Nobody"],
    );
}

#[test]
fn a_group_is_tags_an_order_can_name_and_keeps_a_formation_and_a_stance() {
    let mut s = field();
    let r = ok(
        &mut s,
        "gm.group",
        json!({"entity": ["A", "B"], "group": "alpha", "formation": "wedge", "stance": "crouch"}),
    );
    assert_eq!(
        r["grouped"][1],
        json!({"id": B, "name": "B", "group": "alpha", "formation": "wedge", "stance": "crouch"}),
        "{r}"
    );
    let tags = |s: &Session, id: u64| {
        s.current_world()
            .entity(EntityId(id))
            .unwrap()
            .tags()
            .to_vec()
    };
    assert_eq!(
        tags(&s, A),
        ["squad", "group:alpha", "formation:wedge", "stance:crouch"]
    );
    // The group is ordered as one, and gm.overview names it.
    let r = ok(
        &mut s,
        "gm.order",
        json!({"entity": "tag:group:alpha", "order": "move", "point": [0, -10]}),
    );
    assert_eq!(r["ordered"].as_array().unwrap().len(), 2, "{r}");
    let overview = ok(&mut s, "gm.overview", json!({}));
    assert_eq!(overview["characters"][0]["group"], "alpha", "{overview}");
    assert_eq!(overview["characters"][0]["formation"], "wedge");
    // Another group replaces the first; `none`, `stand` and an empty name take the tags off.
    ok(&mut s, "gm.group", json!({"entity": "A", "group": "bravo"}));
    assert_eq!(
        tags(&s, A),
        ["squad", "formation:wedge", "stance:crouch", "group:bravo"]
    );
    ok(
        &mut s,
        "gm.group",
        json!({"entity": "A", "group": "", "formation": "none", "stance": "stand"}),
    );
    assert_eq!(tags(&s, A), ["squad"]);
    refuse(
        &mut s,
        "gm.group",
        json!({"entity": "A"}),
        &["`group`", "`formation`", "`stance`"],
    );
    refuse(
        &mut s,
        "gm.group",
        json!({"entity": "A", "group": "two words"}),
        &["`group`", "two words"],
    );
    refuse(
        &mut s,
        "gm.group",
        json!({"entity": "A", "formation": "blob"}),
        &["formation", "blob"],
    );
}

#[test]
fn an_order_to_stay_low_is_a_tag_beside_the_stance_and_goes_with_it() {
    let mut s = field();
    let tags = |s: &Session| {
        s.current_world()
            .entity(EntityId(A))
            .unwrap()
            .tags()
            .to_vec()
    };
    let r = ok(
        &mut s,
        "gm.order",
        json!({"entity": "A", "order": "hold", "stance": "crouch", "stay_low": true}),
    );
    assert_eq!(r["ordered"][0]["stay_low"], true, "{r}");
    assert_eq!(tags(&s), ["squad", "stance:crouch", "stay_low"]);
    // A stance ordered without it is the one at rest and in cover only.
    let r = ok(
        &mut s,
        "gm.group",
        json!({"entity": "A", "stance": "prone"}),
    );
    assert!(r["grouped"][0].get("stay_low").is_none(), "{r}");
    assert_eq!(tags(&s), ["squad", "stance:prone"]);
    let r = ok(
        &mut s,
        "gm.group",
        json!({"entity": "A", "stance": "prone", "stay_low": true}),
    );
    assert_eq!(r["grouped"][0]["stay_low"], true, "{r}");
    ok(
        &mut s,
        "gm.order",
        json!({"entity": "A", "order": "hold", "stance": "stand"}),
    );
    assert_eq!(tags(&s), ["squad"]);
    for (command, params) in [
        (
            "gm.order",
            json!({"entity": "A", "order": "hold", "stay_low": true}),
        ),
        (
            "gm.group",
            json!({"entity": "A", "stance": "stand", "stay_low": true}),
        ),
    ] {
        refuse(&mut s, command, params, &["`stay_low`", "`stance`"]);
    }
}
