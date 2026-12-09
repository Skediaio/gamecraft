//! Water through the commands: `water.add` and `water.set` keep the level as a world height
//! and the outline in the entity's frame; `query.ground` and `query.ground_height` say where
//! it is water, how deep and how it flows; a walker wades while playing and is pushed by a
//! flow, and the game master can add water ahead of one; hostile parameters change nothing.
//! A river is the second form of a water: a strip along a course whose surface falls and whose
//! water runs along it, read by every query through the same functions as an area.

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
use gamecraft_engine::{Session, example_world};
use gamecraft_world::{RIVER_BANK_FLOW_SHARE, Terrain, TerrainSource, World, flow_profile};
use serde_json::{Value, json};

/// A session of a flat terrain at height 0, 256 m square, 2 m cells, without entities.
fn flat() -> Session {
    let mut w = World::new("Flat", 1);
    w.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    Session::new(w)
}

/// A pond `level` deep from x = 2 to x = 12, z from -20 to 20 (the west edge at x = 2).
fn pond(level: f64) -> Value {
    json!({"name": "Pond", "level_m": level, "outline": [[2, -20], [12, -20], [12, 20], [2, 20]]})
}

fn x_of(s: &mut Session, name: &str) -> f64 {
    let e = s.run("entity.get", &json!({"id": name})).unwrap();
    e["position"][0].as_f64().unwrap()
}

fn z_of(s: &mut Session, name: &str) -> f64 {
    let e = s.run("entity.get", &json!({"id": name})).unwrap();
    e["position"][2].as_f64().unwrap()
}

/// A river `level_m` high at its source: from (0, 0) to (40, 0) to (80, 20), falling 1 m over
/// each piece, 6 m wide, running at 1.5 m/s.
fn river(level_m: f64) -> Value {
    json!({"name": "River", "level_m": level_m, "river": {
        "points": [[0, 0], [40, 0], [80, 20]], "levels_m": [0, -1, -2],
        "width_m": 6, "speed_mps": 1.5}})
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn number(v: &Value) -> f64 {
    v.as_f64().unwrap()
}

#[test]
fn water_add_and_set_keep_the_level_and_the_outline() {
    let mut s = flat();
    let added = s.run("water.add", &pond(0.4)).unwrap();
    assert_eq!(added["position"], json!([7.0, 0.4, 0.0]), "{added}");
    assert!(
        (added["area_m2"].as_f64().unwrap() - 400.0).abs() < 1e-9,
        "{added}"
    );
    assert_eq!(added["level_m"], 0.4);
    let e = s.run("entity.get", &json!({"id": "Pond"})).unwrap();
    let water = &e["components"][0];
    assert_eq!(water["type"], "water");
    assert!(
        water.get("level_m").is_none(),
        "0 above the entity: left out: {water}"
    );
    assert_eq!(
        water["outline"],
        json!([[-5.0, -20.0], [5.0, -20.0], [5.0, 20.0], [-5.0, 20.0]])
    );
    // Only the fields given change; the level moves the entity, the outline stays in its frame.
    let edited = s
        .run("water.set", &json!({"id": "Pond", "level_m": 0.6}))
        .unwrap();
    assert_eq!(edited["level_m"], 0.6);
    assert_eq!(edited["position"], json!([7.0, 0.6, 0.0]));
    let e = s.run("entity.get", &json!({"id": "Pond"})).unwrap();
    assert_eq!(e["components"][0]["outline"].as_array().unwrap().len(), 4);
    let edited = s
        .run(
            "water.set",
            &json!({"id": "Pond", "outline": [[7, -1], [9, -1], [9, 1], [7, 1]]}),
        )
        .unwrap();
    assert_eq!(edited["area_m2"], 4.0);
    assert_eq!(
        edited["position"],
        json!([7.0, 0.6, 0.0]),
        "the entity stays"
    );
    let e = s.run("entity.get", &json!({"id": "Pond"})).unwrap();
    assert_eq!(
        e["components"][0]["outline"],
        json!([[0.0, -1.0], [2.0, -1.0], [2.0, 1.0], [0.0, 1.0]])
    );
    // An entity without water gets some: everywhere with [], an outline otherwise.
    s.run(
        "entity.add",
        &json!({"name": "Rock", "position": [40, 2, 40], "components": [{"type": "shape", "kind": "box"}]}),
    )
    .unwrap();
    let e = s.run("entity.get", &json!({"id": "Rock"})).unwrap();
    let rock_id = e["id"].clone();
    let made = s
        .run("water.set", &json!({"id": "Rock", "outline": []}))
        .unwrap();
    assert_eq!(made["area_m2"], Value::Null, "{made}");
    assert_eq!(
        made["level_m"], 2.0,
        "the surface is where the entity stands"
    );
    assert_eq!(made["id"], rock_id);
    // The world is valid and round-trips through the file; every command is one undo step.
    let text = s.document().to_json().unwrap();
    let back = World::from_json(&text).unwrap();
    assert_eq!(&back, s.document());
    s.run(
        "entity.set",
        &json!({"id": "Rock", "position": [41, 3, 41]}),
    )
    .unwrap();
    assert!(s.can_undo());
    s.undo().unwrap();
    assert_eq!(x_of(&mut s, "Rock"), 40.0);
    // Removing the water: with the entity, or its component alone.
    s.run(
        "entity.remove_component",
        &json!({"id": "Rock", "type": "water"}),
    )
    .unwrap();
    let e = s.run("entity.get", &json!({"id": "Rock"})).unwrap();
    assert_eq!(e["components"].as_array().unwrap().len(), 1);
    s.run("entity.remove", &json!({"id": "Pond"})).unwrap();
    let e = s.run("world.inspect", &json!({"entities": true})).unwrap();
    assert!(
        e["entities"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| !e["components"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["type"] == "water")),
        "{e}"
    );
}

#[test]
fn water_add_and_set_take_a_river_and_every_query_reads_it() {
    let mut s = flat();
    // The entity stands at the source, on its surface; the course is kept from there.
    let added = s.run("water.add", &river(10.0)).unwrap();
    assert_eq!(added["position"], json!([0.0, 10.0, 0.0]), "{added}");
    assert_eq!(added["level_m"], 10.0);
    let length = 40.0 + 2000f64.sqrt();
    assert!(near(number(&added["length_m"]), length), "{added}");
    assert_eq!(added["fall_m"], 2.0);
    assert!(
        near(
            number(&added["area_m2"]),
            length * 6.0 + std::f64::consts::PI * 9.0
        ),
        "{added}"
    );
    assert_eq!(
        added["flow_mps"],
        json!([1.5, 0.0]),
        "in mid-stream at the source"
    );
    let e = s.run("entity.get", &json!({"id": "River"})).unwrap();
    let water = &e["components"][0];
    assert_eq!(water["type"], "water");
    assert_eq!(
        water["river"],
        json!({"points": [[0.0, 0.0], [40.0, 0.0], [80.0, 20.0]], "levels_m": [0.0, -1.0, -2.0],
               "speed_mps": 1.5}),
        "{water}"
    );
    for unset in ["level_m", "outline", "flow"] {
        assert!(water.get(unset).is_none(), "{unset} is left out: {water}");
    }
    // The surface falls along the course, is level across the strip, and the water runs
    // along it: fastest in mid-stream, a quarter of it at the bank, dry beyond.
    let g = s
        .run("query.ground_height", &json!({"x": 20, "z": 0}))
        .unwrap();
    assert_eq!(g["surface"], "water");
    assert_eq!(g["water_level_m"], 9.5);
    assert_eq!(g["water_depth_m"], 9.5, "the flat ground is 9.5 m down");
    assert_eq!(g["water_flow_mps"], json!([1.5, 0.0]));
    let g = s
        .run("query.ground_height", &json!({"x": 20, "z": 2.9}))
        .unwrap();
    assert_eq!(g["water_level_m"], 9.5, "level across the strip");
    assert!(near(
        number(&g["water_flow_mps"][0]),
        1.5 * flow_profile(2.9, 3.0)
    ));
    assert_eq!(g["water_flow_mps"][1], 0.0);
    let g = s
        .run("query.ground_height", &json!({"x": 20, "z": 3.0}))
        .unwrap();
    assert_eq!(g["surface"], "water", "the bank is water");
    assert!(
        near(number(&g["water_flow_mps"][0]), 1.5 * RIVER_BANK_FLOW_SHARE),
        "{g}"
    );
    let dry = s
        .run(
            "query.ground",
            &json!({"points": [[20, 3.1], [60, 10], [-3.1, 0], [81.5, 20.5]]}),
        )
        .unwrap();
    let points = dry["points"].as_array().unwrap();
    assert_eq!(points[0]["surface"], "ground", "{dry}");
    assert_eq!(points[0]["water_flow_mps"], Value::Null);
    // Downstream: the second piece, at its middle, 1.5 m below the source.
    assert_eq!(points[1]["surface"], "water");
    assert_eq!(points[1]["water_level_m"], 8.5);
    let along = 40.0 / 2000f64.sqrt();
    let side = 20.0 / 2000f64.sqrt();
    assert!(
        near(number(&points[1]["water_flow_mps"][0]), 1.5 * along)
            && near(number(&points[1]["water_flow_mps"][1]), 1.5 * side),
        "{dry}"
    );
    assert_eq!(points[2]["surface"], "ground", "beyond the source's disc");
    assert_eq!(points[3]["surface"], "water", "the mouth's disc");
    assert_eq!(points[3]["water_level_m"], 8.0);
    // Only the fields given change: the speed, then the whole river's height with `level_m`.
    let edited = s
        .run(
            "water.set",
            &json!({"id": "River", "river": {"speed_mps": 3}}),
        )
        .unwrap();
    assert_eq!(edited["flow_mps"], json!([3.0, 0.0]));
    assert_eq!(
        edited["position"],
        json!([0.0, 10.0, 0.0]),
        "the entity stays"
    );
    let e = s.run("entity.get", &json!({"id": "River"})).unwrap();
    assert_eq!(e["components"][0]["river"]["speed_mps"], 3.0);
    assert_eq!(
        e["components"][0]["river"]["points"],
        json!([[0.0, 0.0], [40.0, 0.0], [80.0, 20.0]])
    );
    let edited = s
        .run("water.set", &json!({"id": "River", "level_m": 12}))
        .unwrap();
    assert_eq!(edited["position"], json!([0.0, 12.0, 0.0]));
    let g = s
        .run("query.ground_height", &json!({"x": 20, "z": 0}))
        .unwrap();
    assert_eq!(g["water_level_m"], 11.5, "the whole river rose");
    // A new course on a turned entity: world points, kept in its frame.
    s.run("entity.set", &json!({"id": "River", "rotation_y_deg": 90}))
        .unwrap();
    let edited = s
        .run(
            "water.set",
            &json!({"id": "River", "river": {"points": [[0, 5], [0, 15]], "levels_m": [0, -1]}}),
        )
        .unwrap();
    assert_eq!(edited["position"], json!([0.0, 12.0, 0.0]));
    assert!(near(number(&edited["length_m"]), 10.0), "{edited}");
    let e = s.run("entity.get", &json!({"id": "River"})).unwrap();
    let points = e["components"][0]["river"]["points"].as_array().unwrap();
    assert!(near(number(&points[0][0]), -5.0) && number(&points[0][1]).abs() < 1e-12);
    assert!(near(number(&points[1][0]), -15.0) && number(&points[1][1]).abs() < 1e-12);
    let g = s
        .run("query.ground_height", &json!({"x": 0, "z": 5}))
        .unwrap();
    assert_eq!(
        g["water_level_m"], 12.0,
        "the source, where the world point was"
    );
    let g = s
        .run("query.ground_height", &json!({"x": 0, "z": 15}))
        .unwrap();
    assert_eq!(g["water_level_m"], 11.0);
    // The world is valid and round-trips through the file; every command is one undo step.
    let text = s.document().to_json().unwrap();
    assert_eq!(&World::from_json(&text).unwrap(), s.document());
    // One command is one undo step (a query is none): the course comes back to what it was.
    let after = s.document().clone();
    s.undo().unwrap();
    assert_ne!(*s.document(), after);
    s.redo().unwrap();
    assert_eq!(*s.document(), after);
    // An area again with `outline`: the river is forgotten; a river again with `river`: the
    // area is forgotten.
    let made = s
        .run(
            "water.set",
            &json!({"id": "River", "outline": [[-2, -2], [2, -2], [2, 2], [-2, 2]]}),
        )
        .unwrap();
    assert_eq!(made["length_m"], Value::Null, "{made}");
    assert_eq!(made["fall_m"], Value::Null);
    assert!(near(number(&made["area_m2"]), 16.0), "{made}");
    assert_eq!(made["flow_mps"], json!([0.0, 0.0]));
    let e = s.run("entity.get", &json!({"id": "River"})).unwrap();
    assert!(e["components"][0].get("river").is_none(), "{e}");
    let g = s
        .run("query.ground_height", &json!({"x": 1.5, "z": 0}))
        .unwrap();
    assert_eq!(g["water_level_m"], 12.0);
    let g = s
        .run("query.ground_height", &json!({"x": 0, "z": 10}))
        .unwrap();
    assert_eq!(g["surface"], "ground");
    s.run(
        "water.add",
        &json!({"name": "Pond", "level_m": 0.5, "outline": [[30, -5], [34, -5], [34, 5], [30, 5]],
                "flow": [1, 0]}),
    )
    .unwrap();
    let turned = s
        .run(
            "water.set",
            &json!({"id": "Pond", "river": {"points": [[30, 0], [40, 0]], "levels_m": [0.5, -0.5],
                     "speed_mps": 2}}),
        )
        .unwrap();
    assert_eq!(
        turned["position"],
        json!([32.0, 0.5, 0.0]),
        "the entity stays"
    );
    assert_eq!(turned["flow_mps"], json!([2.0, 0.0]));
    assert_eq!(turned["fall_m"], 1.0);
    assert!(near(number(&turned["length_m"]), 10.0));
    let e = s.run("entity.get", &json!({"id": "Pond"})).unwrap();
    for unset in ["outline", "flow"] {
        assert!(e["components"][0].get(unset).is_none(), "{e}");
    }
    let g = s
        .run("query.ground_height", &json!({"x": 35, "z": 0}))
        .unwrap();
    assert_eq!(g["water_level_m"], 0.5);
    assert_eq!(g["water_flow_mps"], json!([2.0, 0.0]));
    s.undo().unwrap();
    let e = s.run("entity.get", &json!({"id": "Pond"})).unwrap();
    assert_eq!(
        e["components"][0]["flow"],
        json!([1.0, 0.0]),
        "the area is back"
    );
    assert!(e["components"][0].get("river").is_none());
    assert_eq!(
        &World::from_json(&s.document().to_json().unwrap()).unwrap(),
        s.document()
    );
}

#[test]
fn bad_rivers_are_refused_by_name_and_change_nothing() {
    let mut s = flat();
    s.run("water.add", &river(0.0)).unwrap();
    s.run(
        "water.add",
        &json!({"name": "Pond", "outline": [[30, -5], [34, -5], [34, 5], [30, 5]]}),
    )
    .unwrap();
    s.run(
        "entity.add",
        &json!({"name": "Rock", "position": [40, 2, 40]}),
    )
    .unwrap();
    for (command, params, needles) in [
        (
            "water.add",
            json!({"river": {"points": [[0, 0], [10, 0]]}}),
            &["`river` has no `levels_m`"][..],
        ),
        (
            "water.add",
            json!({"river": {"levels_m": [0, -1]}}),
            &["`river` has no `points`"][..],
        ),
        (
            "water.add",
            json!({"river": [[0, 0], [10, 0]]}),
            &["`river` must be object"][..],
        ),
        (
            "water.add",
            json!({"river": {"points": [[0, 0]], "levels_m": [0]}}),
            &["`river.points` has 1 points", "2 to 256"][..],
        ),
        (
            "water.add",
            json!({"river": {"points": [[0, 0], [10, 0]], "levels_m": [0]}}),
            &["water.river.levels_m", "one per point"][..],
        ),
        (
            "water.add",
            json!({"river": {"points": [[0, 0], [10, 0]], "levels_m": [0, -1], "flow": 1}}),
            &["`river` has no field `flow`"][..],
        ),
        (
            "water.add",
            json!({"river": {"points": [[0, 0], [10, 0]], "levels_m": [0, -1], "width_m": 0}}),
            &["water.river.width_m", "0.1 to 500"][..],
        ),
        (
            "water.add",
            json!({"river": {"points": [[0, 0], [10, 0]], "levels_m": [0, -1], "speed_mps": 30}}),
            &["water.river.speed_mps", "0 to 20"][..],
        ),
        (
            "water.add",
            json!({"river": {"points": [[0, 0], [10, 0]], "levels_m": [0, 1]}}),
            &["water.river.levels_m[1]", "at most 0"][..],
        ),
        (
            "water.add",
            json!({"river": {"points": [[0, 0], [0, 0]], "levels_m": [0, 0]}}),
            &["water.river.points[1]", "0.01 m apart"][..],
        ),
        (
            "water.add",
            json!({"river": {"points": [[0, 0], [10, 0]], "levels_m": [0, -1]},
                    "outline": [[0, 0], [5, 0], [0, 5]]}),
            &["`outline` is the outline of an area and `river` a river"][..],
        ),
        (
            "water.add",
            json!({"river": {"points": [[0, 0], [10, 0]], "levels_m": [0, -1]}, "flow": [1, 0]}),
            &[
                "`flow` is how the water of an area moves",
                "`river.speed_mps`",
            ][..],
        ),
        (
            "water.add",
            json!({"river": {"points": [[0, 0], ["x", 0]], "levels_m": [0, -1]}}),
            &["`river.points[1]` must be [x, z]"][..],
        ),
        (
            "water.add",
            json!({"river": {"points": [[0, 0], [10, 0]], "levels_m": [0, "high"]}}),
            &["`river.levels_m[1]` must be a number"][..],
        ),
        (
            "water.add",
            json!({"river": {"points": [[0, 0], [10, 0]], "levels_m": [0, -1], "width_m": "wide"}}),
            &["`river.width_m` must be a number"][..],
        ),
        (
            "water.add",
            json!({"river": {"points": [[0, 0], [10, 0]], "levels_m": 0}}),
            &["`river.levels_m` must be [y, ...]"][..],
        ),
        (
            "water.set",
            json!({"id": "River", "river": {"points": [[0, 0], [10, 0]], "levels_m": [0, -1]},
                    "outline": [[0, 0], [5, 0], [0, 5]]}),
            &["a water is one of the two"][..],
        ),
        (
            "water.set",
            json!({"id": "River", "river": {"points": [[0, 0], [10, 0]], "levels_m": [0, -1]}, "flow": [1, 0]}),
            &["a river's runs along its course", "`river.speed_mps`"][..],
        ),
        (
            "water.set",
            json!({"id": "River", "flow": [1, 0]}),
            &["is a river, whose water runs along its course"][..],
        ),
        (
            "water.set",
            json!({"id": "Rock", "river": {"speed_mps": 1}}),
            &["`river` has no `points`"][..],
        ),
        (
            "water.set",
            json!({"id": "Rock", "river": {"points": [[0, 0], [10, 0]]}}),
            &["`river` has no `levels_m`"][..],
        ),
        (
            "water.set",
            json!({"id": "River", "river": {"points": [[0, 0], [10, 0]]}}),
            &["water.river.levels_m", "one per point"][..],
        ),
        (
            "entity.add",
            json!({"name": "Bad", "position": [0, 0, 0], "components": [{"type": "water",
                "river": {"points": [[0, 0], [1, 0]], "levels_m": [0, 0]},
                "outline": [[0, 0], [1, 0], [0, 1]]}]}),
            &["water.outline", "not both"][..],
        ),
        (
            "entity.add",
            json!({"name": "Bad", "position": [0, 0, 0], "components": [{"type": "water",
                "river": {"points": [[0, 0], [1, 0]], "levels_m": [0, 0]}, "flow": [1, 0]}]}),
            &["water.flow", "river.speed_mps"][..],
        ),
        (
            "entity.add",
            json!({"name": "Bad", "position": [0, 0, 0], "components": [{"type": "water",
                "river": {"points": [[0, 0], [1, 0]], "levels_m": [0, 0]}, "level_m": 1}]}),
            &["water.level_m", "river.levels_m"][..],
        ),
    ] {
        refuse(&mut s, command, params, needles);
    }
    let _ = snapshot(&s);
}

#[test]
fn a_walker_fords_a_river_and_is_carried_by_its_current() {
    // Walker at x = -3 walks east at 1.6 m/s. A river 6 m wide runs along z over x = 3 to 9,
    // 0.8 m deep, at 1 m/s towards +z: the walker wades in after 3.75 s and is carried
    // downstream while it crosses (about 0.9 m); over a still river (the same at 0 m/s) it
    // goes straight.
    let mut s = flat();
    let mut still = flat();
    for (t, speed) in [(&mut s, 1.0), (&mut still, 0.0)] {
        t.run(
            "entity.add",
            &json!({"name": "Walker", "position": [-3, 0, 0], "components": [{"type": "character"}]}),
        )
        .unwrap();
        t.run(
            "water.add",
            &json!({"name": "River", "level_m": 0.8, "river": {"points": [[6, -20], [6, 20]],
                     "levels_m": [0, 0], "speed_mps": speed}}),
        )
        .unwrap();
        t.run("sim.start", &json!({})).unwrap();
        t.run(
            "sim.input",
            &json!({"entity": "Walker", "forward": 1, "yaw_deg": -90}),
        )
        .unwrap();
    }
    for t in [&mut s, &mut still] {
        t.run("sim.step", &json!({"seconds": 5})).unwrap();
    }
    // Both are in the river, wading 0.8 m; the one in the current is told the river's flow at
    // its feet, the very answer of the ground query there.
    for t in [&mut s, &mut still] {
        let x = x_of(t, "Walker");
        assert!(x > 3.5 && x < 6.0, "x {x}");
        let state = t.run("sim.state", &json!({})).unwrap();
        assert_eq!(state["characters"][0]["water_depth_m"], 0.8, "{state}");
    }
    let e = s.run("entity.get", &json!({"id": "Walker"})).unwrap();
    let (x, z) = (number(&e["position"][0]), number(&e["position"][2]));
    let g = s
        .run("query.ground_height", &json!({"x": x, "z": z}))
        .unwrap();
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(
        state["characters"][0]["water_flow_mps"], g["water_flow_mps"],
        "the same surface read by the simulation and the query"
    );
    // The river's speed times the share of its profile where the walker is: a metre and a
    // half from the centre line, between four and nine tenths of the current.
    let current = number(&g["water_flow_mps"][1]);
    assert!(
        near(current, flow_profile((x - 6.0).abs(), 3.0)),
        "{g} at x = {x}"
    );
    assert!(current > 0.8 && current < 0.9, "{g}");
    let still_state = still.run("sim.state", &json!({})).unwrap();
    assert!(
        still_state["characters"][0].get("water_flow_mps").is_none(),
        "{still_state}"
    );
    // Out on the east bank at 9 s: carried downstream by the current, straight across the
    // still river; the two runs hash differently.
    for t in [&mut s, &mut still] {
        t.run("sim.step", &json!({"seconds": 4})).unwrap();
    }
    assert!(x_of(&mut s, "Walker") > 9.0);
    assert!(z_of(&mut s, "Walker") > 0.5, "carried towards +z");
    assert!(
        z_of(&mut still, "Walker").abs() < 1e-9,
        "straight across still water"
    );
    let state = s.run("sim.state", &json!({})).unwrap();
    let still_state = still.run("sim.state", &json!({})).unwrap();
    assert_ne!(state["hash"], still_state["hash"]);
}

#[test]
fn bad_water_is_refused_by_name_and_changes_nothing() {
    let mut s = flat();
    s.run("water.add", &pond(0.4)).unwrap();
    s.run(
        "entity.add",
        &json!({"name": "Rock", "position": [40, 2, 40]}),
    )
    .unwrap();
    for (command, params, needles) in [
        (
            "water.add",
            json!({"outline": [[0, 0], [1, 1]]}),
            &["`outline` has 2 points"][..],
        ),
        (
            "water.add",
            json!({"level_m": 2e6}),
            &["`level_m` is 2000000"][..],
        ),
        (
            "water.add",
            json!({"level_m": "high"}),
            &["`level_m` must be number"][..],
        ),
        ("water.set", json!({}), &["missing `id`"][..]),
        (
            "water.add",
            json!({"level_m": 0, "outline": [[0, 0], [1, "x"], [2, 0], [0, 2]]}),
            &["`outline[1]` must be [x, z]"][..],
        ),
        (
            "water.add",
            json!({"level_m": 0, "outline": [[0, 0], [1, 0], [1, 0]]}),
            &["water.outline[2]", "0.01 m apart"][..],
        ),
        (
            "water.add",
            json!({"level_m": 0, "colour": "blue"}),
            &["unknown parameter"][..],
        ),
        (
            "water.set",
            json!({"id": "Nobody", "level_m": 1}),
            &["Nobody"][..],
        ),
        (
            "water.set",
            json!({"id": "Rock"}),
            &["entity", "has no water; give `outline`"][..],
        ),
        (
            "water.set",
            json!({"id": "Pond", "outline": [[0, 0], [1, 0], [1, 0], [0, 1]]}),
            &["water.outline[2]", "0.01 m apart"][..],
        ),
        (
            "entity.add",
            json!({"name": "Bad", "position": [0, 0, 0], "components": [{"type": "water", "level_m": 1e7}]}),
            &["water.level_m"][..],
        ),
        (
            "entity.add",
            json!({"name": "Bad", "position": [0, 0, 0], "components": [{"type": "water", "outline": [[0, 0], [1, 0], [1, 1], [0, 0]]}]}),
            &["water.outline[0]", "0.01 m apart"][..],
        ),
        (
            "entity.add",
            json!({"name": "Bad", "position": [0, 0, 0], "components": [{"type": "water", "depth": 1}]}),
            &["components[0]", "water", "unknown field"][..],
        ),
    ] {
        refuse(&mut s, command, params, needles);
    }
    let _ = snapshot(&s);
}

#[test]
fn the_ground_queries_say_where_it_is_water_and_how_deep() {
    let mut s = flat();
    let dry = s
        .run("query.ground", &json!({"points": [[0, 0], [7, 0]]}))
        .unwrap();
    for p in dry["points"].as_array().unwrap() {
        assert_eq!(p["surface"], "ground", "{p}");
        assert_eq!(p["water_level_m"], Value::Null);
        assert_eq!(p["water_depth_m"], Value::Null);
    }
    s.run("water.add", &pond(0.8)).unwrap();
    let wet = s
        .run(
            "query.ground",
            &json!({"points": [[0, 0], [7, 0], [7, 19.5], [13, 0]]}),
        )
        .unwrap();
    let points = wet["points"].as_array().unwrap();
    assert_eq!(points[0]["surface"], "ground");
    assert_eq!(points[1]["surface"], "water", "{wet}");
    assert_eq!(points[1]["water_depth_m"], 0.8);
    assert_eq!(points[1]["water_level_m"], 0.8);
    assert_eq!(points[1]["height_m"], 0.0, "the ground is still the ground");
    assert_eq!(points[2]["surface"], "water");
    assert_eq!(points[3]["surface"], "ground");
    let one = s
        .run("query.ground_height", &json!({"x": 7, "z": 0}))
        .unwrap();
    assert_eq!(one["surface"], "water");
    assert_eq!(one["water_depth_m"], 0.8);
    // The highest surface counts where areas overlap, and water everywhere covers all.
    s.run(
        "water.add",
        &json!({"name": "Pit", "level_m": 2.5, "outline": [[6, -1], [8, -1], [8, 1], [6, 1]]}),
    )
    .unwrap();
    let one = s
        .run("query.ground_height", &json!({"x": 7, "z": 0}))
        .unwrap();
    assert_eq!(one["water_depth_m"], 2.5);
    assert_eq!(one["water_level_m"], 2.5);
    s.run("water.set", &json!({"id": "Pond", "outline": []}))
        .unwrap();
    let all = s
        .run(
            "query.ground",
            &json!({"points": [[-100, -100], [100, 100]]}),
        )
        .unwrap();
    for p in all["points"].as_array().unwrap() {
        assert_eq!(p["surface"], "water", "{all}");
        assert_eq!(p["water_depth_m"], 0.8);
    }
    // Without ground there is no depth to give.
    let mut bare = Session::new(World::new("Bare", 1));
    bare.run(
        "entity.add",
        &json!({"name": "Sea", "position": [0, 0, 0], "components": [{"type": "water"}]}),
    )
    .unwrap();
    let e = bare
        .run("query.ground_height", &json!({"x": 0, "z": 0}))
        .unwrap();
    assert_eq!(e["surface"], Value::Null, "{e}");
    assert_eq!(e["water_depth_m"], Value::Null);
}

#[test]
fn a_walker_wades_while_playing_and_the_game_master_adds_water_ahead() {
    // Walker at x = -3 walks east. After 3 s the game master drops a 1 m deep pond ahead:
    // from then on the walker wades, and sim.state says how deep.
    let mut s = flat();
    s.run(
        "entity.add",
        &json!({"name": "Walker", "position": [-3, 0, 0], "components": [{"type": "character"}]}),
    )
    .unwrap();
    let mut reference = s.clone();
    for t in [&mut s, &mut reference] {
        t.run("sim.start", &json!({})).unwrap();
        t.run(
            "sim.input",
            &json!({"entity": "Walker", "forward": 1, "yaw_deg": -90}),
        )
        .unwrap();
        t.run("sim.step", &json!({"seconds": 3})).unwrap();
    }
    assert!((x_of(&mut s, "Walker") + 3.0 - 1.6 * 3.0).abs() < 1e-9);
    // The pond is placed on the running world: its edge 0.2 m ahead of the walker.
    s.run("water.add", &pond(1.0)).unwrap();
    assert_eq!(
        s.document().entity_count(),
        1,
        "the document is untouched while playing"
    );
    s.run("sim.step", &json!({"seconds": 7})).unwrap();
    reference.run("sim.step", &json!({"seconds": 7})).unwrap();
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(state["characters"][0]["water_depth_m"], 1.0, "{state}");
    let x = x_of(&mut s, "Walker");
    // 0.2 m more of dry land, then the rest at 0.7 of the speed.
    let expected = 2.0 + 0.7 * 1.6 * (7.0 - 0.2 / 1.6);
    assert!((x - expected).abs() < 0.01, "x {x}, expected {expected}");
    let dry = x_of(&mut reference, "Walker");
    assert!(
        dry > 12.0,
        "without the pond the walker is far past it: {dry}"
    );
    assert_ne!(
        state["hash"],
        reference.run("sim.state", &json!({})).unwrap()["hash"]
    );
    // Deepened under the walker's feet: it is in deep water now, so it may still move, at
    // the slowest share, and it gets out when it walks west.
    s.run("water.set", &json!({"id": "Pond", "level_m": 2.0}))
        .unwrap();
    s.run("sim.step", &json!({"seconds": 2})).unwrap();
    let deeper = x_of(&mut s, "Walker");
    assert!(
        (deeper - x - 0.4 * 1.6 * 2.0).abs() < 0.01,
        "x {deeper} from {x}"
    );
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(state["characters"][0]["water_depth_m"], 2.0, "{state}");
    s.run(
        "sim.input",
        &json!({"entity": "Walker", "forward": 1, "yaw_deg": 90}),
    )
    .unwrap();
    s.run("sim.step", &json!({"seconds": 20})).unwrap();
    assert!(x_of(&mut s, "Walker") < 2.0);
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(
        state["characters"][0]["water_depth_m"],
        Value::Null,
        "{state}"
    );
}

#[test]
fn a_world_without_water_keeps_its_text() {
    // A world without water keeps its file text: the component is written only where it is.
    let mut s = Session::new(example_world());
    let before = s.document().to_json().unwrap();
    assert!(!before.contains("water"));
    s.run("water.add", &json!({"name": "Sea"})).unwrap();
    let with = s.document().to_json().unwrap();
    assert!(with.contains(r#""type": "water""#), "{with}");
    s.undo().unwrap();
    assert_eq!(s.document().to_json().unwrap(), before);
}

// ---------------------------------------------------------------------------------------------
// Splashes: a trigger event and a sound

/// A flat range with a pond 1 m deep (x from 2 to 12, z from -20 to 20) and a sea far off
/// (from -100 to -50 both ways, half a metre deep); with `sound` settings when `sound`, and
/// the material `lake` on the pond's water when `material`. Not yet playing.
fn splashes(sound: bool, material: bool) -> Session {
    let mut s = flat();
    if sound {
        s.run("sound.set", &json!({})).unwrap();
    }
    if material {
        s.run(
            "material.set",
            &json!({"name": "lake", "resistance_mpa": 1}),
        )
        .unwrap();
    }
    let added = s.run("water.add", &pond(1.0)).unwrap();
    assert_eq!(added["position"], json!([7.0, 1.0, 0.0]), "{added}");
    if material {
        s.run(
            "entity.set_component",
            &json!({"id": "Pond", "component": {"type": "material", "material": "lake"}}),
        )
        .unwrap();
    }
    s.run(
        "water.add",
        &json!({"name": "Sea", "level_m": 0.5,
                "outline": [[-100, -100], [-50, -100], [-50, -50], [-100, -50]]}),
    )
    .unwrap();
    s
}

/// Adds the gun (a character with an M855 launcher, at the origin) and the diver (a character
/// tagged `splashy`, held 3 m over the pond): their ids.
fn gun_and_diver(s: &mut Session) -> (Value, Value) {
    let gun = s
        .run(
            "entity.add",
            &json!({"name": "Gun", "position": [0, 0, 0], "components": [
                {"type": "character"}, {"type": "launcher",
                "muzzle_velocity_mps": 922, "mass_kg": 0.00402, "ballistic_coefficient": 135,
                "dispersion_mrad": 0, "rate_s": 0.1, "magazine": 30, "damage_per_joule": 0.05,
                "diameter_mm": 5.7, "penetrator": 0.6}]}),
        )
        .unwrap()["id"]
        .clone();
    let diver = s
        .run(
            "entity.add",
            &json!({"name": "Diver", "position": [7, 3, 0], "components": [
                {"type": "character"}, {"type": "health"}, {"type": "tags", "tags": ["splashy"]}]}),
        )
        .unwrap()["id"]
        .clone();
    (gun, diver)
}

/// Steps one tick at a time up to `max` ticks and hands out every event of the answers, in
/// order; each answer's `fired` rules too.
fn step_events(s: &mut Session, max: u32) -> (Vec<Value>, Vec<Value>) {
    let mut events = Vec::new();
    let mut fired = Vec::new();
    for _ in 0..max {
        let r = s.run("sim.step", &json!({"ticks": 1})).unwrap();
        events.extend(r["events"].as_array().into_iter().flatten().cloned());
        fired.extend(r["fired"].as_array().into_iter().flatten().cloned());
    }
    (events, fired)
}

/// The value of the variable `name` of the world being played.
fn var(s: &Session, name: &str) -> gamecraft_world::VarValue {
    s.current_world().vars[name].clone()
}

/// Aims the gun east and 10 degrees down into the pond.
fn aim(s: &mut Session, gun: &Value) {
    s.run(
        "sim.input",
        &json!({"entity": gun, "yaw_deg": -90, "pitch_deg": -10}),
    )
    .unwrap();
}

#[test]
fn a_splash_fires_a_trigger_by_who_target_and_speed() {
    let mut s = splashes(false, false);
    let (gun, diver) = gun_and_diver(&mut s);
    // Every filter a `splash` takes: none, the water area, who went in (by name or tag), and
    // how fast (a round goes in at hundreds of metres a second, a landing at a few).
    for (id, when) in [
        ("any", json!({"event": "splash"})),
        ("pond", json!({"event": "splash", "target": "Pond"})),
        ("sea", json!({"event": "splash", "target": "Sea"})),
        ("gun", json!({"event": "splash", "who": "Gun"})),
        ("diver", json!({"event": "splash", "who": "Diver"})),
        ("tagged", json!({"event": "splash", "who": "tag:splashy"})),
        ("fast", json!({"event": "splash", "min_speed_mps": 100})),
        ("slow", json!({"event": "splash", "max_speed_mps": 50})),
        (
            "mid",
            json!({"event": "splash", "min_speed_mps": 2, "max_speed_mps": 50}),
        ),
        (
            "none",
            json!({"event": "splash", "min_speed_mps": 50, "max_speed_mps": 100}),
        ),
    ] {
        s.run("var.set", &json!({"name": id, "value": 0})).unwrap();
        s.run(
            "trigger.add",
            &json!({"id": id, "when": when, "once": false,
                    "do": [{"command": "var.set", "params": {"name": id, "add": 1}}]}),
        )
        .unwrap_or_else(|e| panic!("trigger {id}: {e}"));
    }
    // `$who` and `$target` are the event's: the one who went in and the water area.
    s.run(
        "trigger.add",
        &json!({"id": "named", "when": {"event": "splash"}, "once": false,
                "do": [{"command": "message.show", "params": {
                    "text": "{who} splashed {target}", "to": "$who"}}]}),
    )
    .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 2})).unwrap();
    aim(&mut s, &gun);
    s.run("sim.step", &json!({"ticks": 2})).unwrap();
    s.run("sim.fire", &json!({"entity": gun})).unwrap();
    let (events, fired) = step_events(&mut s, 5);
    let splash = events
        .iter()
        .find(|e| e["event"] == "splash")
        .unwrap_or_else(|| panic!("no splash: {events:?}"));
    let tick = splash["tick"].clone();
    assert_eq!(splash["who"], gun, "{splash}");
    assert_eq!(
        splash["target"],
        json!(s.run("entity.get", &json!({"id": "Pond"})).unwrap()["id"])
    );
    assert!(splash["projectile"].is_number() && splash["speed_mps"].as_f64().unwrap() > 900.0);
    let fired_now: Vec<&Value> = fired
        .iter()
        .filter(|f| f["tick"] == tick && f["event"] == "splash")
        .collect();
    let mut names: Vec<&str> = fired_now
        .iter()
        .map(|f| f["trigger"].as_str().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["any", "fast", "gun", "named", "pond"], "{fired:?}");
    assert!(fired_now.iter().all(|f| f["ok"] == true), "{fired_now:?}");
    for id in [
        "any", "pond", "gun", "tagged", "fast", "slow", "mid", "none", "sea", "diver",
    ] {
        assert_eq!(
            var(&s, id),
            gamecraft_world::VarValue::Number(if matches!(id, "any" | "pond" | "gun" | "fast") {
                1.0
            } else {
                0.0
            }),
            "{id}"
        );
    }
    let state = s.run("sim.state", &json!({})).unwrap();
    let messages: Vec<&Value> = state["messages"].as_array().unwrap().iter().collect();
    assert_eq!(messages.len(), 1, "{messages:?}");
    assert_eq!(messages[0]["text"], json!("Gun splashed Pond"));
    assert_eq!(messages[0]["recipients"], json!([gun]));

    // A landing in the pond is a splash of the one who landed, slow: the round's filters do
    // not fire for it, the landing's do; `once` is left out, so the triggers stay armed.
    let (events, fired) = step_events(&mut s, 60);
    let splash = events
        .iter()
        .rfind(|e| e["event"] == "splash")
        .unwrap_or_else(|| panic!("no splash of the landing: {events:?}"));
    assert_eq!(splash["who"], diver, "{splash}");
    assert!(splash["projectile"].is_null(), "{splash}");
    let speed = splash["speed_mps"].as_f64().unwrap();
    assert!(speed > 7.0 && speed < 8.0, "{speed}");
    let tick = splash["tick"].clone();
    let fired_now: Vec<&Value> = fired
        .iter()
        .filter(|f| f["tick"] == tick && f["event"] == "splash")
        .collect();
    let mut names: Vec<&str> = fired_now
        .iter()
        .map(|f| f["trigger"].as_str().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        ["any", "diver", "mid", "named", "pond", "slow", "tagged"],
        "{fired:?}"
    );
    for (id, count) in [
        ("any", 2.0),
        ("pond", 2.0),
        ("gun", 1.0),
        ("diver", 1.0),
        ("tagged", 1.0),
        ("fast", 1.0),
        ("slow", 1.0),
        ("mid", 1.0),
        ("none", 0.0),
        ("sea", 0.0),
    ] {
        assert_eq!(
            var(&s, id),
            gamecraft_world::VarValue::Number(count),
            "{id}"
        );
    }
    let state = s.run("sim.state", &json!({})).unwrap();
    let messages: Vec<&Value> = state["messages"].as_array().unwrap().iter().collect();
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert_eq!(messages[1]["text"], json!("Diver splashed Pond"));
    assert_eq!(messages[1]["recipients"], json!([diver]));
}

#[test]
fn a_splash_trigger_refuses_what_is_out_of_range_naming_the_field() {
    let mut s = splashes(false, false);
    for (when, needles) in [
        (
            json!({"event": "splash", "min_speed_mps": -1}),
            &["when.min_speed_mps", "-1"][..],
        ),
        (
            json!({"event": "splash", "max_speed_mps": -5}),
            &["when.max_speed_mps", "-5"][..],
        ),
        (
            json!({"event": "splash", "min_speed_mps": 50, "max_speed_mps": 10}),
            &["when.min_speed_mps", "when.max_speed_mps"][..],
        ),
        (
            json!({"event": "splash", "speed_mps": 5}),
            &["speed_mps"][..],
        ),
        (json!({"event": "splash", "who": "tag:"}), &["when.who"][..]),
        (json!({"event": "splash", "speedy": true}), &["speedy"][..]),
    ] {
        refuse(
            &mut s,
            "trigger.add",
            json!({"id": "t", "when": when,
                    "do": [{"command": "message.show", "params": {"text": "Splash!"}}]}),
            needles,
        );
    }
    assert!(s.document().triggers.is_empty());
    // Accepted: the bounds are 0 and up, and equal bounds are one speed.
    s.run(
        "trigger.add",
        &json!({"id": "t", "when": {"event": "splash", "min_speed_mps": 0, "max_speed_mps": 0},
                "do": [{"command": "message.show", "params": {"text": "Splash!"}}]}),
    )
    .unwrap();
    let text = s.document().to_json().unwrap();
    assert!(text.contains(r#""event": "splash""#), "{text}");
    assert!(text.contains(r#""min_speed_mps": 0.0"#), "{text}");
    // A script rule waits for a splash as a trigger does.
    s.run(
        "script.add",
        &json!({"id": "on-splash",
                "when": {"event": "splash", "target": "Pond", "max_speed_mps": 50},
                "source": "emit(\"message.show\", #{\"text\": \"Somebody fell in\"})"}),
    )
    .unwrap();
}

/// The level a sound of `level_1m` at 1 m has `distance_m` from the ear, through air of
/// `air_db_per_km` a kilometre: the rule every sound follows, over no nearer than a metre.
fn at_ear(level_1m: f64, distance_m: f64, air_db_per_km: f64) -> f64 {
    use gamecraft_math::Portable;
    let over = distance_m.max(1.0);
    level_1m - 20.0 * over.plog10() - air_db_per_km * over / 1000.0
}

/// A range with `sound` settings and the lake material on its pond, the host's ear 25 m north
/// of the pond and the gun aimed into it, ready to fire: playing, with the gun, the diver and
/// the pond.
fn listening() -> (Session, Value, Value, Value) {
    let mut s = splashes(true, true);
    let (gun, diver) = gun_and_diver(&mut s);
    let pond = s.run("entity.get", &json!({"id": "Pond"})).unwrap()["id"].clone();
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
    s.run("sim.listen", &json!({"at": [2.84, 1.65, -25.0]}))
        .unwrap();
    aim(&mut s, &gun);
    s.run("sim.step", &json!({"ticks": 2})).unwrap();
    (s, gun, diver, pond)
}

#[test]
fn a_splash_is_heard_with_the_level_of_what_went_in_and_the_water_s_material() {
    use gamecraft_math::Portable;
    let (mut s, gun, diver, pond) = listening();
    s.run("sim.fire", &json!({"entity": gun})).unwrap();
    let (events, _) = step_events(&mut s, 8);
    let splash = events
        .iter()
        .find(|e| e["event"] == "splash")
        .unwrap_or_else(|| panic!("no splash: {events:?}"));
    assert_eq!(splash["target"], pond, "{splash}");
    // A round's splash: 75 dB at 1 m for one of 300 m/s, 20 dB more per tenfold speed, by
    // its way to the ear (20 dB a tenfold of the 25 m, and the air's 10 dB a kilometre).
    let round_1m = 75.0 + 20.0 * (splash["speed_mps"].as_f64().unwrap() / 300.0).plog10();
    let heard: Vec<&Value> = events
        .iter()
        .filter(|e| e["event"] == "heard" && e["kind"] == "splash")
        .collect();
    // The ear's, and the diver's 5 m off; the shooter does not hear its round's.
    assert_eq!(heard.len(), 2, "{events:?}");
    assert!(heard.iter().all(|h| h["who"] != gun), "{heard:?}");
    let h = heard
        .iter()
        .find(|h| h.get("who").is_none())
        .unwrap_or_else(|| panic!("the ear hears it: {heard:?}"));
    assert_eq!(h["target"], gun, "{h}");
    assert_eq!(h["surface"], json!("lake"), "the water's material: {h}");
    assert_eq!(h["point"], splash["point"], "{h}");
    let distance = h["distance_m"].as_f64().unwrap();
    assert!((distance - 25.0).abs() < 0.05, "{h}");
    let round_level = h["level_db"].as_f64().unwrap();
    assert!(
        (round_level - at_ear(round_1m, distance, 10.0)).abs() < 1e-9,
        "{round_level}"
    );
    assert!(round_level > 56.0 && round_level < 57.0, "{round_level}");
    // It starts with the tick's sounds, at the end of the tick before, and travels 25 m
    // (4.4 ticks): it arrives in the fourth tick after the splash's.
    assert_eq!(
        h["arrive_tick"],
        splash["tick"].as_u64().unwrap() + 4,
        "{h}"
    );
    assert!(
        h["direction_deg"].is_number() && h["arrive_offset_s"].is_number(),
        "{h}"
    );
    // The same rule `sound.audible` lists, with the water's material as the surface.
    let r = s
        .run("sound.audible", &json!({"at": [2.84, 1.65, -25.0]}))
        .unwrap();
    let listed: Vec<&Value> = r["sounds"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["kind"] == "splash")
        .collect();
    assert_eq!(listed.len(), 1, "{r}");
    assert_eq!(listed[0]["source"], gun);
    assert_eq!(listed[0]["surface"], json!("lake"));
    // Listed to a hundredth of a decibel.
    assert!((listed[0]["level_db"].as_f64().unwrap() - round_level).abs() < 0.01);

    // A landing from 3 m is a splash of the one who landed: 95 dB at 1 m for one of 5 m/s,
    // so louder than the round's at the same ear. The diver hears its own, the gun 7 m off
    // hears it too; the shooter never heard its round's.
    let (events, _) = step_events(&mut s, 60);
    let splash = events
        .iter()
        .rfind(|e| e["event"] == "splash")
        .unwrap_or_else(|| panic!("no splash of the landing: {events:?}"));
    assert_eq!(splash["target"], pond, "{splash}");
    assert_eq!(splash["who"], diver, "{splash}");
    let landing_1m = 95.0 + 20.0 * (splash["speed_mps"].as_f64().unwrap() / 5.0).plog10();
    let splashes: Vec<&Value> = events
        .iter()
        .filter(|e| e["event"] == "heard" && e["kind"] == "splash")
        .collect();
    assert_eq!(splashes.len(), 3, "{events:?}");
    let own = splashes
        .iter()
        .find(|h| h["who"] == diver)
        .unwrap_or_else(|| panic!("the diver hears its own: {splashes:?}"));
    assert_eq!(own["target"], diver);
    assert_eq!(own["surface"], json!("lake"));
    let own_level = own["level_db"].as_f64().unwrap();
    let own_distance = own["distance_m"].as_f64().unwrap();
    assert!(
        (own_level - at_ear(landing_1m, own_distance, 10.0)).abs() < 1e-9,
        "{own_level}"
    );
    let by = splashes
        .iter()
        .find(|h| h["who"] == gun)
        .unwrap_or_else(|| panic!("the gun hears the diver's: {splashes:?}"));
    assert_eq!(by["target"], diver, "{by}");
    assert!(
        (by["distance_m"].as_f64().unwrap() - 7.0).abs() < 0.1,
        "{by}"
    );
    let h = splashes
        .iter()
        .find(|h| h.get("who").is_none())
        .unwrap_or_else(|| panic!("the ear hears it: {splashes:?}"));
    let level = h["level_db"].as_f64().unwrap();
    assert!(
        (level - at_ear(landing_1m, h["distance_m"].as_f64().unwrap(), 10.0)).abs() < 1e-9,
        "{level}"
    );
    assert!(
        level > round_level + 10.0,
        "a body moves more water than a round"
    );
}

#[test]
fn without_sound_settings_a_splash_is_silent_and_water_without_a_material_names_no_surface() {
    // With settings, water that names no material: heard, without a surface.
    let mut s = splashes(true, false);
    let (gun, _diver) = gun_and_diver(&mut s);
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
    s.run("sim.listen", &json!({"at": [2.84, 1.65, -25.0]}))
        .unwrap();
    aim(&mut s, &gun);
    s.run("sim.step", &json!({"ticks": 2})).unwrap();
    s.run("sim.fire", &json!({"entity": gun})).unwrap();
    let (events, _) = step_events(&mut s, 8);
    let h = events
        .iter()
        .find(|e| e["event"] == "heard" && e["kind"] == "splash")
        .unwrap_or_else(|| panic!("no splash heard: {events:?}"));
    assert!(h.get("surface").is_none(), "{h}");

    // Without settings nothing sounds, as for an impact: the splash is said and not heard.
    let mut s = splashes(false, false);
    let (gun, _diver) = gun_and_diver(&mut s);
    s.run("sim.start", &json!({})).unwrap();
    s.run("sim.step", &json!({"ticks": 1})).unwrap();
    s.run("sim.listen", &json!({"at": [2.84, 1.65, -25.0]}))
        .unwrap();
    aim(&mut s, &gun);
    s.run("sim.step", &json!({"ticks": 2})).unwrap();
    s.run("sim.fire", &json!({"entity": gun})).unwrap();
    let (events, _) = step_events(&mut s, 8);
    assert!(events.iter().any(|e| e["event"] == "splash"), "{events:?}");
    assert!(
        events.iter().all(|e| e["kind"] != "splash"),
        "nothing sounds without settings: {events:?}"
    );
}

#[test]
fn water_add_and_water_set_take_a_flow_and_say_it() {
    let mut s = flat();
    // Left out: still water. No flow is written, and the answer says [0, 0].
    let still = s.run("water.add", &pond(0.4)).unwrap();
    assert_eq!(still["flow_mps"], json!([0.0, 0.0]), "{still}");
    let e = s.run("entity.get", &json!({"id": "Pond"})).unwrap();
    assert!(e["components"][0].get("flow").is_none(), "{e}");
    // A river 2 m deep flowing east at 1.5 m/s: the flow is written, on the world's axes.
    let mut river = pond(2.0);
    river["name"] = json!("River");
    river["flow"] = json!([1.5, 0]);
    let added = s.run("water.add", &river).unwrap();
    assert_eq!(added["flow_mps"], json!([1.5, 0.0]), "{added}");
    assert_eq!(added["position"], json!([7.0, 2.0, 0.0]), "{added}");
    let flow_of = |s: &mut Session| {
        let e = s.run("entity.get", &json!({"id": "River"})).unwrap();
        e["components"][0]["flow"].clone()
    };
    assert_eq!(flow_of(&mut s), json!([1.5, 0.0]));
    // `water.set` changes the flow and nothing else: the level and the outline stay.
    let edited = s
        .run("water.set", &json!({"id": "River", "flow": [0, -2]}))
        .unwrap();
    assert_eq!(edited["flow_mps"], json!([0.0, -2.0]), "{edited}");
    assert_eq!(edited["level_m"], 2.0, "{edited}");
    assert_eq!(flow_of(&mut s), json!([0.0, -2.0]));
    let e = s.run("entity.get", &json!({"id": "River"})).unwrap();
    assert_eq!(
        e["components"][0]["outline"],
        json!([[-5.0, -20.0], [5.0, -20.0], [5.0, 20.0], [-5.0, 20.0]])
    );
    // A flow of 0 on both axes is still water again: none is written.
    let edited = s
        .run("water.set", &json!({"id": "River", "flow": [0, 0]}))
        .unwrap();
    assert_eq!(edited["flow_mps"], json!([0.0, 0.0]), "{edited}");
    let e = s.run("entity.get", &json!({"id": "River"})).unwrap();
    assert!(e["components"][0].get("flow").is_none(), "{e}");
    // Left out of `water.set`, the water keeps its flow.
    s.run("water.set", &json!({"id": "River", "flow": [-0.5, 0.25]}))
        .unwrap();
    let edited = s
        .run("water.set", &json!({"id": "River", "level_m": 1.2}))
        .unwrap();
    assert_eq!(edited["flow_mps"], json!([-0.5, 0.25]), "{edited}");
    assert_eq!(edited["level_m"], 1.2);
    // The document round-trips with it, and a changed flow is one undo step.
    let text = s.document().to_json().unwrap();
    let back = World::from_json(&text).unwrap();
    assert_eq!(&back, s.document());
    assert!(text.contains(r#""flow""#), "{text}");
    s.run("water.set", &json!({"id": "River", "flow": [0, 3]}))
        .unwrap();
    assert_eq!(flow_of(&mut s), json!([0.0, 3.0]));
    s.undo().unwrap();
    assert_eq!(flow_of(&mut s), json!([-0.5, 0.25]));
}

#[test]
fn a_bad_flow_is_refused_by_name_and_changes_nothing() {
    let mut s = flat();
    s.run("water.add", &pond(0.4)).unwrap();
    s.run(
        "entity.add",
        &json!({"name": "Rock", "position": [40, 2, 40]}),
    )
    .unwrap();
    let shape: &[&str] = &["`flow` must be [x, z]"];
    let beyond: &[&str] = &["`flow` must be [x, z]", "±20"];
    let any: &[&str] = &["`flow`"];
    for (flow, needles) in [
        (json!([1, 25]), beyond),
        (json!([-20.5, 0]), beyond),
        (json!([1]), shape),
        (json!([1, 2, 3]), shape),
        (json!([1, "north"]), shape),
        (json!([null, 0]), shape),
        (json!([[1], 0]), shape),
        (json!([]), shape),
        (json!(2.5), any),
        (json!("fast"), any),
    ] {
        for (command, mut params) in [
            ("water.add", pond(0.4)),
            ("water.set", json!({"id": "Pond"})),
        ] {
            params["flow"] = flow.clone();
            refuse(&mut s, command, params, needles);
        }
    }
    // The named maximum is a flash flood, not an error.
    let added = s
        .run("water.add", &json!({"name": "Flood", "flow": [0, -20]}))
        .unwrap();
    assert_eq!(added["flow_mps"], json!([0.0, -20.0]), "{added}");
    // A flow alone makes no water, as a level alone makes none.
    refuse(
        &mut s,
        "water.set",
        json!({"id": "Rock", "flow": [1, 0]}),
        &["has no water"],
    );
    // A water component given to `entity.add` is checked by the document, naming the axis.
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Bad", "position": [0, 0, 0], "components": [{"type": "water", "flow": [0, 1e9]}]}),
        &["water.flow[1]"],
    );
}

#[test]
fn the_ground_queries_say_how_the_water_there_flows() {
    let mut s = flat();
    let dry = s
        .run("query.ground_height", &json!({"x": 7, "z": 0}))
        .unwrap();
    assert_eq!(dry["water_flow_mps"], Value::Null, "{dry}");
    // Still water flows at [0, 0].
    s.run("water.add", &pond(0.8)).unwrap();
    let still = s
        .run("query.ground_height", &json!({"x": 7, "z": 0}))
        .unwrap();
    assert_eq!(still["water_flow_mps"], json!([0.0, 0.0]), "{still}");
    // A river flows north-east over the pond's east half and on past it. Where the two overlap
    // the pond's surface is the higher one, so its stillness counts; past the pond the
    // river's flow does.
    s.run(
        "water.add",
        &json!({"name": "River", "level_m": 0.5, "outline": [[7, -20], [17, -20], [17, 20], [7, 20]], "flow": [1.5, -0.5]}),
    )
    .unwrap();
    let asked = s
        .run(
            "query.ground",
            &json!({"points": [[0, 0], [5, 0], [9, 0], [15, 0], [20, 0]]}),
        )
        .unwrap();
    let flows: Vec<Value> = asked["points"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["water_flow_mps"].clone())
        .collect();
    assert_eq!(
        flows,
        [
            Value::Null,
            json!([0.0, 0.0]),
            json!([0.0, 0.0]),
            json!([1.5, -0.5]),
            Value::Null,
        ],
        "{asked}"
    );
    // The river made still: the same point says [0, 0].
    s.run("water.set", &json!({"id": "River", "flow": [0, 0]}))
        .unwrap();
    let one = s
        .run("query.ground_height", &json!({"x": 15, "z": 0}))
        .unwrap();
    assert_eq!(one["water_flow_mps"], json!([0.0, 0.0]), "{one}");
}

#[test]
fn while_playing_a_wader_is_pushed_by_the_flow_and_the_state_says_it() {
    // Nobody moves: the water does. A pond 1 m deep flows east at 2 m/s: a character
    // standing in it is pushed by a third of the flow (1 m of water is a third of the way
    // from nothing to 1.5 m), 0.67 m/s, and a loose ball drifts with it.
    let mut s = flat();
    let mut river = pond(1.0);
    river["flow"] = json!([2, 0]);
    s.run("water.add", &river).unwrap();
    for (name, x) in [("Wader", 3.0), ("Dry", 20.0)] {
        s.run(
            "entity.add",
            &json!({"name": name, "position": [x, 0, 0], "components": [{"type": "character"}]}),
        )
        .unwrap();
    }
    s.run(
        "entity.add",
        &json!({"name": "Ball", "position": [5, 1.5, 5], "components": [
            {"type": "shape", "kind": "sphere", "size": [0.2, 0.2, 0.2]},
            {"type": "body", "mass_kg": 1},
        ]}),
    )
    .unwrap();
    let character = |state: &Value, who: &str| -> Value {
        state["characters"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == who)
            .unwrap_or_else(|| panic!("no {who} in {state}"))
            .clone()
    };
    s.run("sim.start", &json!({})).unwrap();
    let state = s.run("sim.state", &json!({})).unwrap();
    let wader = character(&state, "Wader");
    assert_eq!(wader["water_flow_mps"], json!([2.0, 0.0]), "{wader}");
    assert_eq!(wader["water_depth_m"], 1.0);
    assert!(character(&state, "Dry").get("water_flow_mps").is_none());
    // 5 s: 3.33 m downstream, to within a pushed step; the dry one has not moved and the
    // ball has drifted with the water, no faster than it.
    s.run("sim.step", &json!({"seconds": 5})).unwrap();
    let x = x_of(&mut s, "Wader");
    assert!((x - 3.0 - 10.0 / 3.0).abs() < 1e-6, "x {x}");
    assert_eq!(x_of(&mut s, "Dry"), 20.0);
    let ball = x_of(&mut s, "Ball");
    assert!((5.5..=15.0).contains(&ball), "the ball: x {ball}");
    // The game master stills the water under the wader's feet: from then on nothing pushes
    // it, and the state says so.
    s.run("water.set", &json!({"id": "Pond", "flow": [0, 0]}))
        .unwrap();
    let state = s.run("sim.state", &json!({})).unwrap();
    assert!(
        character(&state, "Wader").get("water_flow_mps").is_none(),
        "still water carries nothing"
    );
    s.run("sim.step", &json!({"seconds": 5})).unwrap();
    assert_eq!(x_of(&mut s, "Wader"), x, "still water carries nothing");
}

/// A river along the x axis from (0, 0) through (40, 0) to (80, 0), 1 m over the flat ground,
/// 8 m wide at its source and its mouth and 4 m wide at its middle point, running at 1 m/s
/// where it is 8 m wide.
fn narrowing_river() -> Value {
    json!({"name": "Narrows", "level_m": 1, "river": {
        "points": [[0, 0], [40, 0], [80, 0]], "levels_m": [0, 0, 0],
        "width_m": 8, "speed_mps": 1, "widths_m": [null, 4, null]}})
}

#[test]
fn a_river_with_a_width_per_point_narrows_and_runs_faster_where_it_does() {
    let mut s = flat();
    let added = s.run("water.add", &narrowing_river()).unwrap();
    // Two trapezoids of 40 m between 8 m and 4 m, and half a disc of 8 m at either end.
    assert!(
        near(
            number(&added["area_m2"]),
            2.0 * 40.0 * 6.0 + core::f64::consts::PI * 16.0
        ),
        "{added}"
    );
    assert_eq!(added["flow_mps"], json!([1.0, 0.0]), "at the source");
    let e = s.run("entity.get", &json!({"id": "Narrows"})).unwrap();
    assert_eq!(
        e["components"][0]["river"]["widths_m"],
        json!([null, 4.0, null]),
        "{e}"
    );
    // At the narrow point the bank is 2 m from the centre line and the water runs twice as
    // fast in mid-stream; a quarter of the way to it the river is 7 m wide.
    let said = s
        .run(
            "query.ground",
            &json!({"points": [[40, 0], [40, 1.9], [40, 2.1], [10, 3.4], [10, 3.6], [0, 0], [20, 0]]}),
        )
        .unwrap();
    let points = said["points"].as_array().unwrap();
    assert_eq!(points[0]["surface"], "water", "{said}");
    assert_eq!(points[0]["water_flow_mps"], json!([2.0, 0.0]));
    assert_eq!(points[1]["surface"], "water", "inside the narrow bank");
    assert_eq!(points[1]["water_level_m"], 1.0);
    assert_eq!(points[2]["surface"], "ground", "outside the narrow bank");
    assert_eq!(points[2]["water_flow_mps"], Value::Null);
    assert_eq!(points[3]["surface"], "water");
    assert_eq!(points[4]["surface"], "ground");
    assert_eq!(points[5]["water_flow_mps"], json!([1.0, 0.0]));
    assert!(near(number(&points[6]["water_flow_mps"][0]), 8.0 / 6.0));
    // The document round-trips with its widths.
    assert_eq!(
        &World::from_json(&s.document().to_json().unwrap()).unwrap(),
        s.document()
    );
    // `water.set` changes the fields it names: another speed keeps the widths, and other
    // widths keep the speed.
    let edited = s
        .run(
            "water.set",
            &json!({"id": "Narrows", "river": {"speed_mps": 2}}),
        )
        .unwrap();
    assert_eq!(edited["flow_mps"], json!([2.0, 0.0]));
    let g = s
        .run("query.ground_height", &json!({"x": 40, "z": 0}))
        .unwrap();
    assert_eq!(g["water_flow_mps"], json!([4.0, 0.0]));
    s.run(
        "water.set",
        &json!({"id": "Narrows", "river": {"widths_m": [4, null, null]}}),
    )
    .unwrap();
    let g = s
        .run("query.ground_height", &json!({"x": 0, "z": 0}))
        .unwrap();
    assert_eq!(
        g["water_flow_mps"],
        json!([4.0, 0.0]),
        "narrow at the source"
    );
    let g = s
        .run("query.ground_height", &json!({"x": 40, "z": 3.9}))
        .unwrap();
    assert_eq!(g["surface"], "water", "8 m wide at the middle point now");
    // No widths: the river of one width it was before it had any.
    s.run(
        "water.set",
        &json!({"id": "Narrows", "river": {"widths_m": []}}),
    )
    .unwrap();
    let e = s.run("entity.get", &json!({"id": "Narrows"})).unwrap();
    assert!(e["components"][0]["river"].get("widths_m").is_none(), "{e}");
    let g = s
        .run("query.ground_height", &json!({"x": 0, "z": 3.9}))
        .unwrap();
    assert_eq!(g["surface"], "water");
    assert_eq!(
        s.run("query.ground_height", &json!({"x": 40, "z": 0}))
            .unwrap()["water_flow_mps"],
        json!([2.0, 0.0])
    );
    // Undo brings the widths back.
    s.undo().unwrap();
    let e = s.run("entity.get", &json!({"id": "Narrows"})).unwrap();
    assert_eq!(
        e["components"][0]["river"]["widths_m"],
        json!([4.0, null, null])
    );
}

#[test]
fn bad_widths_of_a_river_are_refused_by_name_and_change_nothing() {
    let mut s = flat();
    s.run("water.add", &narrowing_river()).unwrap();
    let two = json!([[0, 0], [10, 0]]);
    for (command, params, needles) in [
        (
            "water.add",
            json!({"river": {"points": two, "levels_m": [0, -1], "widths_m": 4}}),
            &["`river.widths_m` must be [w or null, ...]"][..],
        ),
        (
            "water.add",
            json!({"river": {"points": two, "levels_m": [0, -1], "widths_m": [4, "wide"]}}),
            &["`river.widths_m[1]` must be a number", "null"][..],
        ),
        (
            "water.add",
            json!({"river": {"points": two, "levels_m": [0, -1], "widths_m": [4]}}),
            &["water.river.widths_m", "1 widths", "one per point"][..],
        ),
        (
            "water.add",
            json!({"river": {"points": two, "levels_m": [0, -1], "widths_m": [4, 0]}}),
            &["water.river.widths_m[1]", "0.1 to 500"][..],
        ),
        (
            "water.add",
            json!({"river": {"points": two, "levels_m": [0, -1], "widths_m": [501, null]}}),
            &["water.river.widths_m[0]", "501"][..],
        ),
        (
            "water.add",
            json!({"river": {"points": two, "levels_m": [0, -1], "width_m": 8, "speed_mps": 10,
                             "widths_m": [null, 2]}}),
            &["water.river.widths_m[1]", "40 m/s", "at most 20 m/s"][..],
        ),
        (
            "water.add",
            json!({"river": {"points": two, "levels_m": [0, -1], "widths": [4, 4]}}),
            &["`river` has no field `widths`", "widths_m"][..],
        ),
        (
            // A speed its narrow point does not allow.
            "water.set",
            json!({"id": "Narrows", "river": {"speed_mps": 12}}),
            &["water.river.widths_m[1]", "24 m/s"][..],
        ),
        (
            // Another course keeps the widths it had: one per point of the new one is needed.
            "water.set",
            json!({"id": "Narrows", "river": {"points": two, "levels_m": [0, -1]}}),
            &[
                "water.river.widths_m",
                "3 widths",
                "one per point of the course: 2",
            ][..],
        ),
        (
            "entity.add",
            json!({"name": "Bad", "position": [0, 0, 0], "components": [{"type": "water",
                "river": {"points": [[0, 0], [1, 0]], "levels_m": [0, 0], "widths_m": [1, -2]}}]}),
            &["water.river.widths_m[1]", "-2"][..],
        ),
    ] {
        refuse(&mut s, command, params, needles);
    }
    let _ = snapshot(&s);
}
