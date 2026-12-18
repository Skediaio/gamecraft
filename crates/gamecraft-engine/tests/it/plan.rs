//! `query.plan`: what `gm.order` would give each character, without giving it. The places and
//! the ways are the order's own, so a plan matches what the order then does; a plan changes
//! nothing (the state hash, the journal, the view); a character with no way says why; the
//! refusals are the order's, naming the parameter.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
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

/// A session on flat ground of `size_m`, 2 m cells.
fn flat(size_m: f64) -> Session {
    let mut s = Session::new(World::new("plan", 1));
    s.run(
        "terrain.set",
        &json!({"kind": "flat", "size_m": size_m, "cell_m": 2}),
    )
    .unwrap();
    s
}

/// A solid box of `size` with its base at y = 0, centred on (`x`, `z`).
fn wall(s: &mut Session, name: &str, x: f64, z: f64, size: [f64; 3]) {
    s.run(
        "entity.add",
        &json!({
            "name": name,
            "position": [x, 0, z],
            "components": [{"type": "shape", "kind": "box", "size": size, "solid": true}],
        }),
    )
    .unwrap();
}

/// A character at the ground point `at`, with a behaviour of no team.
fn soldier(s: &mut Session, name: &str, at: [f64; 2]) -> EntityId {
    let answer = s
        .run(
            "entity.add",
            &json!({
                "name": name,
                "at": at,
                "components": [{"type": "character"}, {"type": "behaviour"}],
            }),
        )
        .unwrap();
    EntityId(answer["id"].as_u64().unwrap())
}

/// A closed courtyard of 20 m around the origin: four walls.
fn courtyard(s: &mut Session) {
    wall(s, "North", 0.0, -10.0, [21.0, 3.0, 1.0]);
    wall(s, "South", 0.0, 10.0, [21.0, 3.0, 1.0]);
    wall(s, "West", -10.0, 0.0, [1.0, 3.0, 20.0]);
    wall(s, "East", 10.0, 0.0, [1.0, 3.0, 20.0]);
}

fn id(s: &Session, name: &str) -> EntityId {
    s.current_world().find(name).unwrap()
}

/// The entries of the journal, or 0 without one.
fn entries(s: &Session) -> usize {
    s.journal().map_or(0, |j| j.entries.len())
}

/// A route as the answers print it, every point to the centimetre, so a plan's rounded route
/// and an order's exact one compare.
fn cm(route: &Value) -> Value {
    Value::Array(
        route
            .as_array()
            .unwrap()
            .iter()
            .map(|p| {
                json!(
                    p.as_array()
                        .unwrap()
                        .iter()
                        .map(|v| (v.as_f64().unwrap() * 100.0).round() / 100.0)
                        .collect::<Vec<_>>()
                )
            })
            .collect(),
    )
}

#[test]
fn a_plan_is_what_the_order_then_does_and_changes_nothing() {
    let mut s = flat(128.0);
    wall(&mut s, "Wall", 0.0, 5.0, [1.0, 3.0, 30.0]);
    for (name, z) in [("One", -1.0), ("Two", 0.0), ("Three", 1.0)] {
        soldier(&mut s, name, [-10.0, z]);
    }
    s.run("sim.start", &json!({})).unwrap();
    let (hash, count, revision) = (
        s.live().unwrap().state_hash(),
        entries(&s),
        s.view_revision(),
    );
    let params = json!({"entity": ["One", "Two", "Three"], "order": "move", "point": [10, 0], "path": "nav"});
    let plan = s.run("query.plan", &params).unwrap();
    // Nothing changed: not the hash, not the journal, not the view.
    assert_eq!(s.live().unwrap().state_hash(), hash);
    assert_eq!(entries(&s), count);
    assert_eq!(s.view_revision(), revision);
    assert_eq!(plan["order"], "move");
    assert_eq!(plan["queue"], false);
    assert_eq!(plan["ways_omitted"], 0);
    assert_eq!(plan["heading_deg"], Value::Null, "no formation: no heading");
    let places = plan["places"].as_array().unwrap();
    assert_eq!(places.len(), 3);
    for (i, place) in places.iter().enumerate() {
        assert_eq!(
            place["id"],
            json!([id(&s, "One"), id(&s, "Two"), id(&s, "Three")][i].0)
        );
        assert_eq!(place["at"], json!([10.0, 0.0]), "{place}");
        assert_eq!(place["route"], json!([[10.0, 0.0]]), "{place}");
        assert_eq!(place["mode"], "patrol");
        assert_eq!(place["path"], "nav");
        assert_eq!(place["walk"]["ok"], true, "{place}");
        assert!(place["walk"]["corners"].as_u64().unwrap() >= 3, "{place}");
        assert!(
            place["walk"]["length_m"].as_f64().unwrap() > 20.0,
            "{place}"
        );
        // The way round the wall: from where they stand, past corners, to the point.
        let way = place["way"].as_array().unwrap();
        assert_eq!(
            way.len() as u64,
            place["walk"]["corners"].as_u64().unwrap(),
            "{place}"
        );
        let last = way.last().unwrap();
        assert!(
            ((last[0].as_f64().unwrap() - 10.0).abs() < 0.3)
                && last[1].as_f64().unwrap().abs() < 0.3,
            "{place}"
        );
        // At 1.6 m/s (the default walk) round the wall: under a minute, over the straight 20 m.
        let eta = place["eta_s"].as_f64().unwrap();
        assert!(eta > 20.0 / 1.6 && eta < 60.0, "{place}");
    }
    // The order then gives exactly what the plan said: the same places, the same ways.
    let order = s.run("gm.order", &params).unwrap();
    for (place, ordered) in places.iter().zip(order["ordered"].as_array().unwrap()) {
        assert_eq!(cm(&ordered["route"]), place["route"]);
        assert_eq!(ordered["walk"], place["walk"], "{ordered} vs {place}");
        assert_eq!(ordered["mode"], place["mode"]);
    }
    // The same without the mesh: straight, no walk to plan.
    let mut s = flat(64.0);
    let one = soldier(&mut s, "One", [-10.0, 0.0]);
    s.run("sim.start", &json!({})).unwrap();
    let plan = s
        .run(
            "query.plan",
            &json!({"entity": one.0, "order": "move", "point": [10, 0]}),
        )
        .unwrap();
    let place = &plan["places"][0];
    assert_eq!(place["walk"], Value::Null, "it walks straight: {place}");
    assert_eq!(place["way"], json!([]));
    assert_eq!(place["eta_s"], 12.5, "20 m at 1.6 m/s: {place}");
    // A hold: where it stands, now; a guard: its post, a straight estimate.
    let plan = s
        .run("query.plan", &json!({"entity": one.0, "order": "hold"}))
        .unwrap();
    let place = &plan["places"][0];
    assert_eq!(place["mode"], "idle");
    assert_eq!(place["at"], json!([-10.0, 0.0]));
    assert_eq!(place["eta_s"], 0.0);
    let plan = s
        .run("query.plan", &json!({"entity": one.0, "order": "guard"}))
        .unwrap();
    assert_eq!(plan["places"][0]["mode"], "guard");
    assert_eq!(
        plan["places"][0]["at"],
        json!([-10.0, 0.0]),
        "its post is where it stood"
    );
}

#[test]
fn a_formation_s_places_and_heading_are_the_order_s() {
    let mut s = flat(128.0);
    for (name, z) in [("One", -1.0), ("Two", 0.0), ("Three", 1.0)] {
        soldier(&mut s, name, [-10.0, z]);
    }
    s.run("sim.start", &json!({})).unwrap();
    let params = json!({"entity": ["One", "Two", "Three"], "order": "move", "point": [10, 0], "formation": "line", "spacing_m": 4, "path": "nav"});
    let plan = s.run("query.plan", &params).unwrap();
    // Sent east: the heading is 270 degrees, counter-clockwise from north (90 is west).
    let heading = plan["heading_deg"].as_f64().unwrap();
    assert!((heading - 270.0).abs() < 1e-6, "{plan}");
    let places = plan["places"].as_array().unwrap();
    // A line abreast across the heading, centred on the point: the middle one at the point,
    // the others 4 m to either side along z.
    assert_eq!(places[0]["at"], json!([10.0, -4.0]), "{}", places[0]);
    assert_eq!(places[1]["at"], json!([10.0, 0.0]), "{}", places[1]);
    assert_eq!(places[2]["at"], json!([10.0, 4.0]), "{}", places[2]);
    assert_eq!(places[2]["route"], json!([[10.0, 4.0]]));
    // The order gives the same places.
    let order = s.run("gm.order", &params).unwrap();
    for (place, ordered) in places.iter().zip(order["ordered"].as_array().unwrap()) {
        assert_eq!(
            cm(&ordered["route"]),
            place["route"],
            "{ordered} vs {place}"
        );
        assert_eq!(ordered["walk"], place["walk"]);
    }
}

#[test]
fn a_character_with_no_way_says_why_and_the_order_says_the_same() {
    let mut s = flat(80.0);
    courtyard(&mut s);
    let scout = soldier(&mut s, "Scout", [-25.0, 0.0]);
    s.run("sim.start", &json!({})).unwrap();
    let params = json!({"entity": scout.0, "order": "move", "point": [0, 0], "path": "nav"});
    let plan = s.run("query.plan", &params).unwrap();
    let place = &plan["places"][0];
    assert_eq!(place["walk"]["ok"], false, "{place}");
    let reason = place["walk"]["reason"].as_str().unwrap();
    assert!(reason.contains("not connected"), "{place}");
    assert_eq!(place["way"], json!([]), "no corners to draw");
    assert_eq!(
        place["eta_s"],
        Value::Null,
        "no time of arrival without a way"
    );
    // The order, given, answers the same.
    let order = s.run("gm.order", &params).unwrap();
    assert_eq!(order["ordered"][0]["walk"], place["walk"]);
}

#[test]
fn a_plan_while_editing_plans_over_the_document_and_the_refusals_name_the_parameter() {
    // No simulation: the document's mesh.
    let mut s = flat(64.0);
    let one = soldier(&mut s, "One", [-10.0, 0.0]);
    let plan = s
        .run(
            "query.plan",
            &json!({"entity": one.0, "order": "move", "point": [10, 0], "path": "nav"}),
        )
        .unwrap();
    let place = &plan["places"][0];
    assert_eq!(place["walk"]["ok"], true, "{place}");
    assert!(place["walk"]["corners"].as_u64().unwrap() >= 1);
    assert!(place["eta_s"].is_number(), "{place}");
    // The order's refusals, naming the parameter.
    refuse(
        &mut s,
        "query.plan",
        json!({"entity": one.0, "order": "move"}),
        &["`point`"],
    );
    refuse(
        &mut s,
        "query.plan",
        json!({"entity": one.0, "order": "hold", "point": [0, 0]}),
        &["`point`"],
    );
    refuse(
        &mut s,
        "query.plan",
        json!({"entity": one.0, "order": "move", "point": [0, 0], "formation": "line", "spacing_m": 0}),
        &["`spacing_m`"],
    );
    refuse(
        &mut s,
        "query.plan",
        json!({"entity": one.0, "order": "move", "point": [0, 0], "path": "mesh"}),
        &["`path`"],
    );
    refuse(
        &mut s,
        "query.plan",
        json!({"entity": one.0, "order": "patrol", "formation": "line"}),
        &["`route`"],
    );
    refuse(
        &mut s,
        "query.plan",
        json!({"entity": "Nobody home", "order": "move", "point": [0, 0]}),
        &["`entity`"],
    );
    refuse(
        &mut s,
        "query.plan",
        json!({"order": "move", "point": [0, 0]}),
        &["`entity`"],
    );
    // A patrol: its route, and a queue behind an order without an end is refused as the
    // order refuses it.
    let plan = s
        .run(
            "query.plan",
            &json!({"entity": one.0, "order": "patrol", "route": [[0, 0], [10, 0]]}),
        )
        .unwrap();
    let place = &plan["places"][0];
    assert_eq!(place["mode"], "patrol");
    assert_eq!(place["route"], json!([[0.0, 0.0], [10.0, 0.0]]));
    assert_eq!(
        place["at"],
        json!([0.0, 0.0]),
        "the first point of the loop"
    );
    // A queued plan says it queues, and the place is where that order would send it: behind
    // a move, which ends.
    let two = soldier(&mut s, "Two", [-20.0, 0.0]);
    s.run(
        "gm.order",
        &json!({"entity": two.0, "order": "move", "point": [20, 0]}),
    )
    .unwrap();
    s.run(
        "gm.order",
        &json!({"entity": two.0, "order": "move", "point": [10, 0], "queue": true}),
    )
    .unwrap();
    let plan = s
        .run(
            "query.plan",
            &json!({"entity": two.0, "order": "move", "point": [30, 0], "queue": true}),
        )
        .unwrap();
    assert_eq!(plan["queue"], true);
    assert_eq!(plan["places"][0]["at"], json!([30.0, 0.0]));
    // A queue whose last order has no end: nothing can wait behind it, and the plan says so
    // as the order does.
    s.run(
        "gm.order",
        &json!({"entity": one.0, "order": "move", "point": [20, 0]}),
    )
    .unwrap();
    s.run(
        "gm.order",
        &json!({"entity": one.0, "order": "patrol", "route": [[0, 0], [10, 0]], "queue": true}),
    )
    .unwrap();
    refuse(
        &mut s,
        "query.plan",
        json!({"entity": one.0, "order": "move", "point": [0, 0], "queue": true}),
        &["`queue`", "without an end"],
    );
}
