//! `nav.build`, `nav.path` and `nav.info` through the session: what they answer, what an edit
//! rebuilds, the running world, and the bench of a large generated world (`bench_`, ignored
//! unless asked for: `cargo test -p gamecraft-engine --release --test it nav:: -- --ignored`).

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
use gamecraft_math::Portable;
use gamecraft_world::World;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// A session on flat ground of `size_m`, 2 m cells.
fn flat(size_m: f64) -> Session {
    let mut s = Session::new(World::new("nav", 1));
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

/// A solid box of `size` with its base at y = `y`, centred on (`x`, `z`). A wall laid out
/// along a slope has its base a little under the ground at its upper end.
fn wall_at(s: &mut Session, name: &str, x: f64, y: f64, z: f64, size: [f64; 3]) {
    s.run(
        "entity.add",
        &json!({
            "name": name,
            "position": [x, y, z],
            "components": [{"type": "shape", "kind": "box", "size": size, "solid": true}],
        }),
    )
    .unwrap();
}

/// The tiles `nav.info` lists as dirty.
fn dirty(s: &mut Session) -> Vec<[i64; 2]> {
    let info = s.run("nav.info", &json!({})).unwrap();
    let mut out: Vec<[i64; 2]> = info["list"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["dirty"] == json!(true))
        .map(|t| {
            [
                t["tile"][0].as_i64().unwrap(),
                t["tile"][1].as_i64().unwrap(),
            ]
        })
        .collect();
    out.sort();
    out
}

/// The tiles of `nav.info` with their hash.
fn hashes(s: &mut Session) -> BTreeMap<[i64; 2], String> {
    let info = s.run("nav.info", &json!({})).unwrap();
    info["list"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            (
                [
                    t["tile"][0].as_i64().unwrap(),
                    t["tile"][1].as_i64().unwrap(),
                ],
                t["hash"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

fn points(answer: &Value) -> Vec<[f64; 3]> {
    answer["points"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            [
                p[0].as_f64().unwrap(),
                p[1].as_f64().unwrap(),
                p[2].as_f64().unwrap(),
            ]
        })
        .collect()
}

/// How far a point is from the wall of `size` centred on (`x`, `z`) (a box from y = 0).
fn clearance(p: [f64; 3], x: f64, z: f64, size: [f64; 3]) -> f64 {
    let dx = ((p[0] - x).abs() - size[0] / 2.0).max(0.0);
    let dz = ((p[2] - z).abs() - size[2] / 2.0).max(0.0);
    (dx * dx + dz * dz).sqrt()
}

#[test]
fn an_edit_rebuilds_only_the_tiles_it_touches() {
    let mut s = flat(128.0);
    let built = s.run("nav.build", &json!({"tile_m": 16})).unwrap();
    assert_eq!(built["tile_m"], 16.0);
    assert_eq!(built["tiles"], 64);
    assert_eq!(built["built"], 64);
    assert_eq!(built["kept"], 0);
    assert_eq!(built["polygons"], 64, "{built}");
    assert_eq!(built["cells"], Value::Null);
    assert_eq!(built["ms"], Value::Null, "no clock in a bare session");
    assert_eq!(built["agent"]["radius_m"], 0.3);
    // Again: nothing to build.
    let again = s.run("nav.build", &json!({})).unwrap();
    assert_eq!(
        (again["built"].as_u64(), again["kept"].as_u64()),
        (Some(0), Some(64))
    );
    // A wall from z = -10 to 20 at x = 0: the tiles it meets, and only those.
    wall(&mut s, "Wall", 0.0, 5.0, [1.0, 3.0, 30.0]);
    let expected: Vec<[i64; 2]> = [-1, 0]
        .into_iter()
        .flat_map(|tx| [-1, 0, 1].into_iter().map(move |tz| [tx, tz]))
        .collect();
    assert_eq!(dirty(&mut s), expected);
    let rebuilt = s.run("nav.build", &json!({})).unwrap();
    assert_eq!(rebuilt["built"], 6, "{rebuilt}");
    assert_eq!(rebuilt["kept"], 58);
    assert_eq!(rebuilt["tiles"], 64);
    assert!(dirty(&mut s).is_empty());
    // Moving it touches its old tiles and its new ones.
    s.run("entity.set", &json!({"id": "Wall", "position": [20, 0, 5]}))
        .unwrap();
    // Its old tiles (x -1 and 0) and its new ones (x 0 and 1).
    let moved: Vec<[i64; 2]> = [-1, 0, 1]
        .into_iter()
        .flat_map(|tx| [-1, 0, 1].into_iter().map(move |tz| [tx, tz]))
        .collect();
    assert_eq!(dirty(&mut s), moved);
    s.run("nav.build", &json!({})).unwrap();
    // An entity that is no obstacle marks nothing; neither does a plant.
    s.run(
        "entity.add",
        &json!({"name": "Lamp", "position": [3, 0, 3]}),
    )
    .unwrap();
    assert!(dirty(&mut s).is_empty());
    // A sculpt edit marks the tiles of its area.
    s.run(
        "terrain.sculpt",
        &json!({"op": "raise", "center": [40, 40], "radius_m": 3, "strength_m": 1}),
    )
    .unwrap();
    // The area is x and z from 37 to 43, grown by the margin of 5 m: 32 to 48, tiles 2 and 3.
    assert_eq!(
        dirty(&mut s),
        vec![[2, 2], [2, 3], [3, 2], [3, 3]],
        "a 6 m crater touches the four tiles round it"
    );
    s.run("nav.build", &json!({})).unwrap();
    // Removing an entity is followed like any edit: one that was no obstacle marks nothing,
    // and every tile stays as it is.
    let done = s.run("nav.info", &json!({})).unwrap()["built_tiles"]
        .as_u64()
        .unwrap();
    s.run("entity.remove", &json!({"id": "Lamp"})).unwrap();
    assert!(dirty(&mut s).is_empty());
    let kept = s.run("nav.info", &json!({})).unwrap();
    assert_eq!(kept["tiles"], 64);
    let by_cells = s
        .run("nav.build", &json!({"cells": [[0, 0]], "cell_size_m": 16}))
        .unwrap();
    assert_eq!(
        (by_cells["tiles"].as_u64(), by_cells["built"].as_u64()),
        (Some(1), Some(0)),
        "{by_cells}"
    );
    assert_eq!(by_cells["cells"], 1);
    // The wall that went marks the tiles where it stood, and only those: at x = 20, z from
    // -10 to 20 (x 14.5 to 25.5 with the margin, z -15 to 25): two by three tiles.
    s.run("entity.remove", &json!({"id": "Wall"})).unwrap();
    let gone: Vec<[i64; 2]> = [0, 1]
        .into_iter()
        .flat_map(|tx| [-1, 0, 1].into_iter().map(move |tz| [tx, tz]))
        .collect();
    assert_eq!(dirty(&mut s), gone);
    let after = s.run("nav.build", &json!({})).unwrap();
    assert_eq!(
        (after["built"].as_u64(), after["kept"].as_u64()),
        (Some(6), Some(58)),
        "{after}"
    );
    let info = s.run("nav.info", &json!({})).unwrap();
    // The work, counted: six tiles more than before the wall went.
    assert_eq!(info["built_tiles"].as_u64(), Some(done + 6), "{info}");
    // Another tile size drops every tile.
    let resized = s.run("nav.build", &json!({"tile_m": 32})).unwrap();
    assert_eq!(
        (resized["tile_m"].as_f64(), resized["tiles"].as_u64()),
        (Some(32.0), Some(16))
    );
    assert_eq!(resized["built"], 16);
    let list = s.run("nav.info", &json!({})).unwrap();
    assert_eq!(list["list"].as_array().unwrap().len(), 16);
    assert_eq!(
        list["vertices"].as_u64(),
        Some(list["polygons"].as_u64().unwrap() * 4)
    );
    // The wall is gone: no tile is cut by it, each is one plain polygon.
    assert_eq!(list["polygons"], 16, "{list}");
}

#[test]
fn a_removed_block_opens_the_way_through_the_gap() {
    let mut s = flat(128.0);
    // A wall along z at x = 0, from z = -30 to 30: twenty blocks 3 m long.
    for i in 0..20 {
        let z = -30.0 + 1.5 + 3.0 * f64::from(i);
        wall(&mut s, &format!("Block {i:02}"), 0.0, z, [2.0, 3.0, 3.0]);
    }
    let round = s
        .run("nav.path", &json!({"from": [-10, 0, 0], "to": [10, 0, 0]}))
        .unwrap();
    assert_eq!(round["ok"], true, "{round}");
    // Round an end of the wall: more than 60 m for 20 m as the crow flies.
    assert!(round["length_m"].as_f64().unwrap() > 60.0, "{round}");
    s.run("nav.build", &json!({"tile_m": 16})).unwrap();
    let done = s.run("nav.info", &json!({})).unwrap()["built_tiles"]
        .as_u64()
        .unwrap();
    // The middle block goes (it stood at z 0 to 3): the tiles of where it was, x -6 to 6
    // and z -5 to 8 with the margin, and only those.
    s.run("entity.remove", &json!({"id": "Block 10"})).unwrap();
    assert_eq!(dirty(&mut s), vec![[-1, -1], [-1, 0], [0, -1], [0, 0]]);
    let built = s.run("nav.build", &json!({})).unwrap();
    assert_eq!(built["built"], 4, "{built}");
    let info = s.run("nav.info", &json!({})).unwrap();
    assert_eq!(info["built_tiles"].as_u64(), Some(done + 4), "{info}");
    assert_eq!(info["ways"], 1, "the way planned round the wall, {info}");
    let through = s
        .run("nav.path", &json!({"from": [-10, 0, 0], "to": [10, 0, 0]}))
        .unwrap();
    assert_eq!(through["ok"], true, "{through}");
    // Through the gap: every corner within a block's length of the middle block's line.
    let length_m = through["length_m"].as_f64().unwrap();
    assert!(length_m < 30.0, "{through}");
    for p in points(&through) {
        assert!((p[2] - 1.5).abs() < 3.0, "{through}");
    }
    let info = s.run("nav.info", &json!({})).unwrap();
    assert_eq!(info["ways"], 2, "{info}");
}

#[test]
fn a_path_goes_round_a_wall_and_keeps_the_agent_s_reach() {
    let mut s = flat(128.0);
    wall(&mut s, "Wall", 0.0, 5.0, [1.0, 3.0, 30.0]);
    // A clock that advances a tenth of a millisecond a tick: the answers say how long.
    s.set_clock(Some(tick));
    s.run("nav.build", &json!({"tile_m": 16})).unwrap();
    let answer = s
        .run("nav.path", &json!({"from": [-10, 0], "to": [10, 0]}))
        .unwrap();
    assert_eq!(answer["ok"], true, "{answer}");
    let pts = points(&answer);
    assert!(pts.len() >= 3 && pts.len() <= 7, "{answer}");
    assert!(answer["length_m"].as_f64().unwrap() > 28.0, "{answer}");
    assert!(
        (pts[0][0] + 10.0).abs() < 1e-9 && pts[0][2].abs() < 0.126,
        "{pts:?}"
    );
    assert!((pts[pts.len() - 1][0] - 10.0).abs() < 1e-9, "{pts:?}");
    for p in &pts {
        assert!(p[1].abs() < 1e-9, "on flat ground: {p:?}");
        assert!(clearance(*p, 0.0, 5.0, [1.0, 3.0, 30.0]) >= 0.29, "{p:?}");
    }
    assert!(
        pts.iter().map(|p| p[2]).fold(f64::MAX, f64::min) <= -10.0,
        "{pts:?}"
    );
    assert_eq!(answer["corners"], pts.len());
    assert!(answer["polygons"].as_u64().unwrap() >= 2);
    assert!(answer["tiles"].as_u64().unwrap() >= 2);
    assert!(
        answer["ms"].as_f64().is_some_and(|ms| ms >= 0.0),
        "{answer}"
    );
    assert!(
        answer["from"]["snapped_m"]
            .as_f64()
            .is_some_and(|m| m <= 0.126),
        "{answer}"
    );
    let info = s.run("nav.info", &json!({})).unwrap();
    assert!(
        info["built_ms"].as_f64().is_some_and(|ms| ms > 0.0),
        "{info}"
    );
    // Without a clock the answers have no time.
    s.set_clock(None);
    let untimed = s
        .run("nav.path", &json!({"from": [-10, 0], "to": [10, 0]}))
        .unwrap();
    assert_eq!(untimed["ms"], Value::Null);
    // The same question gives the same path.
    assert_eq!(untimed["points"], answer["points"]);
    // The example's shape: from the character, to a point east.
    let mut example = common::example();
    let r = example
        .run("nav.path", &json!({"from": "Scout", "to": [10, 0]}))
        .unwrap();
    assert_eq!(r["ok"], true, "{r}");
}

#[test]
fn a_wall_sunk_into_the_ground_is_walked_round() {
    // A wall from z = -10 to 20 at x = 0 with its base 5 cm under the ground, as a wall laid
    // out along a slope is at its upper end. The simulation holds a character back with it,
    // so the mesh keeps the way round it (2026-11-29: it gave the ground under it room, a way
    // was planned through the wall on a large map, and the patrol stood against it for good).
    let mut s = flat(128.0);
    wall_at(&mut s, "Wall", 0.0, -0.05, 5.0, [1.0, 3.05, 30.0]);
    let answer = s
        .run("nav.path", &json!({"from": [-10, 0], "to": [10, 0]}))
        .unwrap();
    assert_eq!(answer["ok"], true, "{answer}");
    let pts = points(&answer);
    assert!(pts.len() >= 3, "round an end, not through: {answer}");
    assert!(answer["length_m"].as_f64().unwrap() > 28.0, "{answer}");
    for p in &pts {
        assert!(
            clearance(*p, 0.0, 5.0, [1.0, 3.05, 30.0]) >= 0.29,
            "in the wall's reach: {p:?}"
        );
    }
    // The same wall standing on the ground gives the same way.
    let mut on_ground = flat(128.0);
    wall(&mut on_ground, "Wall", 0.0, 5.0, [1.0, 3.0, 30.0]);
    let same = on_ground
        .run("nav.path", &json!({"from": [-10, 0], "to": [10, 0]}))
        .unwrap();
    assert_eq!(same["points"], answer["points"], "{same}");
    // A kerb 30 cm high sunk the same way, from z = -15 to 15 at x = 40: a step, not a wall.
    // The way is straight, and where it crosses the kerb one stands on its top.
    wall_at(&mut s, "Kerb", 40.0, -0.05, 0.0, [1.0, 0.35, 30.0]);
    let over = s
        .run("nav.path", &json!({"from": [30, 0], "to": [50, 0]}))
        .unwrap();
    assert_eq!(over["ok"], true, "{over}");
    assert_eq!(over["corners"], 2, "straight over the step: {over}");
    assert!(
        (over["length_m"].as_f64().unwrap() - 20.0).abs() < 1e-9,
        "{over}"
    );
    let on_top = s
        .run("nav.path", &json!({"from": [40, 0], "to": [40, 0]}))
        .unwrap();
    assert_eq!(
        on_top["from"]["position"][1],
        json!(0.3),
        "the kerb's top is what one stands on: {on_top}"
    );
    assert_eq!(on_top["ok"], true, "{on_top}");
}

#[test]
fn a_closed_courtyard_opens_with_its_gate() {
    let mut s = flat(80.0);
    wall(&mut s, "North", 0.0, -10.0, [21.0, 3.0, 1.0]);
    wall(&mut s, "South", 0.0, 10.0, [21.0, 3.0, 1.0]);
    wall(&mut s, "West", -10.0, 0.0, [1.0, 3.0, 20.0]);
    wall(&mut s, "East", 10.0, 0.0, [1.0, 3.0, 20.0]);
    let closed = s
        .run("nav.path", &json!({"from": [-25, 0], "to": [0, 0]}))
        .unwrap();
    assert_eq!(closed["ok"], false, "{closed}");
    assert!(
        closed["reason"].as_str().unwrap().contains("not connected"),
        "{closed}"
    );
    assert!(
        closed["nearest"].is_array() && closed["ms"].is_null(),
        "{closed}"
    );
    let inside = s
        .run("nav.path", &json!({"from": [-5, -5], "to": [5, 5]}))
        .unwrap();
    assert_eq!(inside["ok"], true);
    assert!(inside["length_m"].as_f64().unwrap() < 15.0, "{inside}");
    // A gate: the west wall in two pieces with a 3 m gap, shut by a solid gate.
    s.run("entity.remove", &json!({"id": "West"})).unwrap();
    wall(&mut s, "West N", -10.0, -6.25, [1.0, 3.0, 8.5]);
    wall(&mut s, "West S", -10.0, 6.25, [1.0, 3.0, 8.5]);
    wall(&mut s, "Gate", -10.0, 0.0, [1.0, 3.0, 3.0]);
    let shut = s
        .run("nav.path", &json!({"from": [-25, 0], "to": [0, 0]}))
        .unwrap();
    assert_eq!(shut["ok"], false, "{shut}");
    // The gate is not solid any more: the path goes through the gap.
    s.run(
        "entity.set_component",
        &json!({"id": "Gate", "component": {"type": "shape", "kind": "box", "size": [1, 3, 3], "solid": false}}),
    )
    .unwrap();
    let through = s
        .run("nav.path", &json!({"from": [-25, 5], "to": [0, 0]}))
        .unwrap();
    assert_eq!(through["ok"], true, "{through}");
    for p in points(&through) {
        let in_the_walls_x = p[0] > -10.5 && p[0] < -9.5;
        assert!(!in_the_walls_x || p[2].abs() < 1.5, "through a wall: {p:?}");
    }
    // The gap is 4 m (the pieces end at z -2 and 2): an agent of 1.5 m still fits through
    // it (it needs 3 m), one of 2 m needs all of it and does not.
    let fits = s
        .run(
            "nav.path",
            &json!({"from": [-25, 5], "to": [0, 0], "agent": {"radius_m": 1.5}}),
        )
        .unwrap();
    assert_eq!(fits["ok"], true, "{fits}");
    let wide = s
        .run(
            "nav.path",
            &json!({"from": [-25, 5], "to": [0, 0], "agent": {"radius_m": 2.0}}),
        )
        .unwrap();
    assert_eq!(wide["ok"], false, "{wide}");
    assert_eq!(wide["agent"]["radius_m"], 2.0);
    // Undo takes the gate back: one undo step per command, the path is shut again.
    s.undo().unwrap();
    let shut_again = s
        .run("nav.path", &json!({"from": [-25, 0], "to": [0, 0]}))
        .unwrap();
    assert_eq!(shut_again["ok"], false, "{shut_again}");
}

#[test]
fn a_path_keeps_off_ground_steeper_than_the_agent_walks() {
    let mut s = Session::new(World::new("step", 1));
    // A step of 10 m along x: steep (51 degrees) in the middle, a ramp of 32 degrees in its
    // north band.
    let mut heights = Vec::new();
    for row in 0..33 {
        let z = -32.0 + 2.0 * row as f64;
        for col in 0..33 {
            let x = -32.0 + 2.0 * col as f64;
            let steep = if x <= -4.0 {
                0.0
            } else if x >= 4.0 {
                10.0
            } else {
                10.0 * (x + 4.0) / 8.0
            };
            let ramp = if x <= -16.0 {
                0.0
            } else if x >= 0.0 {
                10.0
            } else {
                10.0 * (x + 16.0) / 16.0
            };
            heights.push(if z <= -20.0 { ramp } else { steep });
        }
    }
    s.run(
        "terrain.set",
        &json!({"kind": "grid", "size_m": 64, "cell_m": 2, "cols": 33, "rows": 33, "heights": heights}),
    )
    .unwrap();
    let answer = s
        .run("nav.path", &json!({"from": [-12, 0], "to": [12, 0]}))
        .unwrap();
    assert_eq!(answer["ok"], true, "{answer}");
    let pts = points(&answer);
    let length = answer["length_m"].as_f64().unwrap();
    assert!(length > 40.0, "{length} {pts:?}");
    let heights = s.current_heights().unwrap();
    for p in &pts {
        assert!(
            p[2] <= -20.0 || !(p[0] > -4.0 && p[0] < 4.0),
            "over the steep band: {p:?}"
        );
        let normal = heights.normal_at(p[0], p[2]).unwrap();
        assert!(
            normal[1] >= 2f64.sqrt() / 2.0 - 1e-9,
            "steeper than 45: {p:?}"
        );
    }
    assert!(pts.iter().any(|p| p[2] < -20.0), "{pts:?}");
    // The direct way is shut; a surer-footed agent takes it.
    let direct = s
        .run(
            "nav.path",
            &json!({"from": [-12, 0], "to": [12, 0], "agent": {"max_slope_deg": 60}}),
        )
        .unwrap();
    assert!(direct["length_m"].as_f64().unwrap() < 30.0, "{direct}");
}

#[test]
fn while_playing_the_mesh_is_that_of_the_running_world() {
    let mut s = flat(64.0);
    let straight = s
        .run("nav.path", &json!({"from": [-10, 0], "to": [10, 0]}))
        .unwrap();
    assert!(
        (straight["length_m"].as_f64().unwrap() - 20.0).abs() < 0.3,
        "{straight}"
    );
    s.run("sim.start", &json!({})).unwrap();
    // The game master drops a wall into the running world.
    wall(&mut s, "Wall", 0.0, 0.0, [1.0, 3.0, 30.0]);
    assert!(s.document().entities().all(|e| e.name != "Wall"));
    let round = s
        .run("nav.path", &json!({"from": [-10, 0], "to": [10, 0]}))
        .unwrap();
    assert!(round["length_m"].as_f64().unwrap() > 28.0, "{round}");
    // Ticks move a character; that marks no tile.
    s.run(
        "entity.add",
        &json!({"name": "Walker", "position": [0, 0, -2], "components": [{"type": "character"}]}),
    )
    .unwrap();
    assert!(dirty(&mut s).is_empty(), "a character is no obstacle");
    s.run("sim.input", &json!({"entity": "Walker", "right": 1.0}))
        .unwrap();
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    assert!(
        dirty(&mut s).is_empty(),
        "a walking character is no obstacle"
    );
    // Stopped without keeping: the document never had the wall.
    s.run("sim.stop", &json!({})).unwrap();
    let again = s
        .run("nav.path", &json!({"from": [-10, 0], "to": [10, 0]}))
        .unwrap();
    assert!(
        (again["length_m"].as_f64().unwrap() - 20.0).abs() < 0.3,
        "{again}"
    );
}

#[test]
fn without_terrain_there_is_nothing_to_walk_on() {
    let mut s = Session::new(World::new("empty", 1));
    refuse(
        &mut s,
        "nav.build",
        json!({}),
        &["nav.build: ", "no terrain"],
    );
    let path = s
        .run("nav.path", &json!({"from": [0, 0], "to": [10, 0]}))
        .unwrap();
    assert_eq!(path["ok"], false, "{path}");
    assert!(
        path["reason"]
            .as_str()
            .unwrap()
            .contains("nothing walkable"),
        "{path}"
    );
    let info = s.run("nav.info", &json!({})).unwrap();
    assert_eq!(
        info["tiles"], 4,
        "the four tiles round the places, kept empty: {info}"
    );
    assert_eq!(info["polygons"], 0);
    assert_eq!(info["built_ms"], Value::Null);
    assert_eq!(info["list"].as_array().unwrap().len(), 4);
    // Cells name tiles even without terrain: nothing walkable is in them.
    let built = s
        .run("nav.build", &json!({"cells": [[0, 0]], "cell_size_m": 32}))
        .unwrap();
    assert_eq!(built["tiles"], 1, "{built}");
    assert_eq!(built["polygons"], 0);
}

#[test]
fn the_same_tiles_hash_the_same_in_two_sessions() {
    let make = || {
        let mut s = flat(64.0);
        wall(&mut s, "Wall", 1.5, 5.0, [1.0, 3.0, 20.0]);
        wall(&mut s, "Crate", -9.0, -7.0, [1.0, 1.0, 1.0]);
        s.run("nav.build", &json!({})).unwrap();
        s
    };
    let mut a = make();
    let mut b = make();
    let (ha, hb) = (hashes(&mut a), hashes(&mut b));
    assert_eq!(ha.len(), 4);
    assert_eq!(ha, hb);
    assert!(ha.values().all(|h| h.len() == 16), "{ha:?}");
    // Another wall: other bytes in the tiles it meets, the same elsewhere.
    let mut c = make();
    c.run(
        "entity.set",
        &json!({"id": "Crate", "position": [-20, 0, 15]}),
    )
    .unwrap();
    c.run("nav.build", &json!({})).unwrap();
    let hc = hashes(&mut c);
    let changed = ha.iter().filter(|(t, h)| hc.get(*t) != Some(*h)).count();
    assert!(changed >= 2, "{changed} tiles changed");
}

#[test]
fn bad_parameters_name_what_is_wrong() {
    let mut s = flat(64.0);
    refuse(
        &mut s,
        "nav.path",
        json!({"from": [0, 0]}),
        &["missing `to`"],
    );
    refuse(
        &mut s,
        "nav.path",
        json!({"from": [0, 0], "to": [1]}),
        &["`to` must be [x, z]"],
    );
    refuse(
        &mut s,
        "nav.path",
        json!({"from": [0, 0], "to": [1, 0], "agent": {"widht_m": 1}}),
        &["widht_m"],
    );
    refuse(
        &mut s,
        "nav.path",
        json!({"from": [0, 0], "to": [1, 0], "agent": {"radius_m": 0}}),
        &["radius_m"],
    );
    refuse(
        &mut s,
        "nav.path",
        json!({"from": [0, 0], "to": [1, 0], "agent": "Nobody"}),
        &["Nobody"],
    );
    refuse(
        &mut s,
        "nav.path",
        json!({"from": [0, 0], "to": [1, 0], "snap_m": 0}),
        &["snap_m"],
    );
    refuse(
        &mut s,
        "nav.path",
        json!({"from": [1e7, 0], "to": [1, 0]}),
        &["from"],
    );
    refuse(
        &mut s,
        "nav.build",
        json!({"tile_m": 48}),
        &["tile_m", "16"],
    );
    refuse(&mut s, "nav.build", json!({"cells": [[0]]}), &["cells[0]"]);
    refuse(&mut s, "nav.build", json!({"cells": []}), &["cells"]);
    refuse(
        &mut s,
        "nav.build",
        json!({"cell_size_m": 4}),
        &["cell_size_m"],
    );
    refuse(&mut s, "nav.info", json!({"agent": 5}), &["5"]);
}

/// Whether a corner of a way is where it should be for the dock of a ramp `k` steep (the
/// tangent of its angle) that runs `run` along z: on the ground before the ramp, on the
/// ramp's plane inside its width, or on the deck.
fn on_the_way(p: [f64; 3], run: f64, k: f64) -> bool {
    if p[2] <= 0.25 {
        p[1].abs() < 0.15
    } else if p[2] < run - 0.05 {
        p[0].abs() <= 1.0 + 1e-6 && (p[1] - p[2] * k).abs() < 0.15
    } else {
        p[1] > 1.85 && p[1] <= 2.0 + 1e-6 && p[0].abs() <= 3.0
    }
}

#[test]
fn a_path_climbs_a_ramp_of_a_trimesh_model_within_the_agent_s_slope() {
    // A model with the `trimesh` collider: a ramp of 20 degrees, 2 m wide, rising 2 m onto a
    // deck with a wall round it, open only where the ramp lands. Until 2026-12-21 the ramp
    // was a block to the mesh and the deck had no way onto it.
    let mut s = flat(64.0);
    let run = common::add_dock(&mut s, 20.0, [0.0; 3]);
    s.run("nav.build", &json!({"tile_m": 16})).unwrap();
    let answer = s
        .run(
            "nav.path",
            &json!({"from": [2.5, -2.5], "to": [0, 2, run + 2.0]}),
        )
        .unwrap();
    assert_eq!(answer["ok"], true, "{answer}");
    let pts = points(&answer);
    let k = gamecraft_math::deg_to_rad(20.0).ptan();
    assert!(pts.len() >= 3, "{pts:?}");
    assert!(
        pts.iter().all(|p| on_the_way(*p, run, k)),
        "a corner off the ramp and the deck: {pts:?}"
    );
    assert!(
        pts.iter().any(|p| p[2] > 1.2 && p[2] < run && p[1] > 1.0),
        "no corner up the ramp: {pts:?}"
    );
    let last = pts[pts.len() - 1];
    assert!(
        (last[0]).abs() <= 0.126
            && (last[1] - 2.0).abs() < 1e-3
            && (last[2] - (run + 2.0)).abs() <= 0.126,
        "it ends on the deck: {pts:?}"
    );
    assert!(answer["length_m"].as_f64().unwrap() < run + 6.5, "{answer}");
    // The same question for an agent of 15 degrees: the ramp is a block to it.
    let steep = s
        .run(
            "nav.path",
            &json!({"from": [2.5, -2.5], "to": [0, 2, run + 2.0], "agent": {"max_slope_deg": 15}}),
        )
        .unwrap();
    assert_eq!(steep["ok"], false, "{steep}");
    assert!(
        steep["reason"].as_str().unwrap().contains("not connected"),
        "{steep}"
    );
    // At the ramp's own 20 degrees it is a way: the limit itself is within.
    let limit = s
        .run(
            "nav.path",
            &json!({"from": [2.5, -2.5], "to": [0, 2, run + 2.0], "agent": {"max_slope_deg": 20}}),
        )
        .unwrap();
    assert_eq!(limit["ok"], true, "{limit}");
    // A ramp of 60 degrees, over the default 45: still a block, and no way onto the deck.
    let mut s = flat(64.0);
    let run = common::add_dock(&mut s, 60.0, [0.0; 3]);
    let answer = s
        .run(
            "nav.path",
            &json!({"from": [2.5, -2.5], "to": [0, 2, run + 2.0]}),
        )
        .unwrap();
    assert_eq!(answer["ok"], false, "{answer}");
    assert!(
        answer["reason"].as_str().unwrap().contains("not connected"),
        "{answer}"
    );
    // The ground before the ramp and the deck itself are walkable: only the ramp is not.
    let answer = s
        .run("nav.path", &json!({"from": [2.5, -2.5], "to": [0, -1]}))
        .unwrap();
    assert_eq!(answer["ok"], true, "{answer}");
    let answer = s
        .run(
            "nav.path",
            &json!({"from": [-2, 2, run + 2.0], "to": [2, 2, run + 2.0]}),
        )
        .unwrap();
    assert_eq!(answer["ok"], true, "{answer}");
}

/// A large generated world: noise terrain of 2 km at 4 m, and blocks of houses.
fn city(seed: u64, blocks: usize, every_m: f64) -> Session {
    let mut s = Session::new(World::new("city", seed));
    s.run(
        "terrain.set",
        &json!({"kind": "noise", "size_m": 2048, "cell_m": 4, "seed": seed, "relief_m": 30, "feature_m": 300, "octaves": 5}),
    )
    .unwrap();
    let half = (blocks as f64 - 1.0) * every_m / 2.0;
    let heights = s.current_heights().unwrap().clone();
    for bx in 0..blocks {
        for bz in 0..blocks {
            let (x, z) = (bx as f64 * every_m - half, bz as f64 * every_m - half);
            // A block: four walls round a courtyard of 12 m, a house of 10 m by 6 m by 10 m.
            let y = |x: f64, z: f64| heights.height_at(x, z).unwrap_or(0.0);
            for (dx, dz, size) in [
                (0.0, -6.5, [13.0, 4.0, 1.0]),
                (0.0, 6.5, [13.0, 4.0, 1.0]),
                (-6.5, 0.0, [1.0, 4.0, 13.0]),
                (6.5, 0.0, [1.0, 4.0, 13.0]),
                (2.5, 2.5, [6.0, 6.0, 6.0]),
            ] {
                s.run(
                    "entity.add",
                    &json!({
                        "name": "Block",
                        "position": [x + dx, y(x + dx, z + dz), z + dz],
                        "components": [{"type": "shape", "kind": "box", "size": size, "solid": true}],
                    }),
                )
                .unwrap();
            }
        }
    }
    s
}

#[test]
#[ignore = "a bench: cargo test -p gamecraft-engine --release --test it nav:: -- --ignored"]
fn bench_a_large_generated_world() {
    let started = std::time::Instant::now();
    let mut s = city(7, 25, 40.0);
    eprintln!(
        "world: {} entities, terrain built in {:.2} s",
        s.document().entity_count(),
        started.elapsed().as_secs_f64()
    );
    s.set_clock(Some(clock_ms));
    // The tiles of the cells round the middle (512 m each): 16 by 16 tiles of 32 m.
    let built = s
        .run("nav.build", &json!({"cells": [[0, 0]], "cell_size_m": 512}))
        .unwrap();
    eprintln!("nav.build {{cells: [[0, 0]]}}: {built}");
    let info = s.run("nav.info", &json!({})).unwrap();
    eprintln!(
        "nav.info: tiles {}, polygons {}, cells {}, built_ms {}",
        info["tiles"], info["polygons"], info["cells"], info["built_ms"]
    );
    let stats = |info: &Value, what: &str| {
        let per_tile: Vec<f64> = info["list"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["ms"].as_f64().unwrap_or(0.0))
            .collect();
        let (count, total) = (per_tile.len() as f64, per_tile.iter().sum::<f64>());
        let mut sorted = per_tile.clone();
        sorted.sort_by(f64::total_cmp);
        eprintln!(
            "{what}: {} tiles, polygons {}, walkable columns {}, per tile mean {:.2} ms, median \
             {:.2} ms, max {:.2} ms",
            count,
            info["polygons"],
            info["cells"],
            total / count,
            sorted.get(sorted.len() / 2).copied().unwrap_or(0.0),
            sorted.last().copied().unwrap_or(0.0)
        );
    };
    stats(&info, "city cell");
    // A cell of open terrain beside the city (the city ends at 480 m; the terrain at 1024 m):
    // the cost of the ground alone.
    s.run("nav.build", &json!({"cells": [[1, 1]], "cell_size_m": 512}))
        .unwrap();
    let open = s.run("nav.info", &json!({})).unwrap();
    let open: Vec<&Value> = open["list"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| (16..32).contains(&t["tile"][0].as_i64().unwrap()))
        .collect();
    let per_tile: Vec<f64> = open
        .iter()
        .map(|t| t["ms"].as_f64().unwrap_or(0.0))
        .collect();
    let mut sorted = per_tile.clone();
    sorted.sort_by(f64::total_cmp);
    eprintln!(
        "open cell: {} tiles, polygons {}, per tile mean {:.2} ms, median {:.2} ms, max {:.2} ms",
        per_tile.len(),
        open.iter()
            .map(|t| t["polygons"].as_u64().unwrap())
            .sum::<u64>(),
        per_tile.iter().sum::<f64>() / per_tile.len() as f64,
        sorted.get(sorted.len() / 2).copied().unwrap_or(0.0),
        sorted.last().copied().unwrap_or(0.0)
    );
    // Paths between places in the built cells: seeded, so the same every run.
    let mut rng = gamecraft_math::Rng::new(11);
    let mut lengths = Vec::new();
    let mut times = Vec::new();
    let mut built_on_the_way = 0usize;
    let mut misses = 0usize;
    for _ in 0..40 {
        let point =
            |rng: &mut gamecraft_math::Rng| (rng.range(-250.0, 250.0), rng.range(-250.0, 250.0));
        let (fx, fz) = point(&mut rng);
        let (tx, tz) = point(&mut rng);
        let before = s.run("nav.info", &json!({})).unwrap();
        let answer = s
            .run("nav.path", &json!({"from": [fx, fz], "to": [tx, tz]}))
            .unwrap();
        let after = s.run("nav.info", &json!({})).unwrap();
        built_on_the_way +=
            (after["tiles"].as_u64().unwrap() - before["tiles"].as_u64().unwrap()) as usize;
        let ms = answer["ms"].as_f64().unwrap_or(0.0);
        times.push(ms);
        if answer["ok"] == json!(true) {
            lengths.push(answer["length_m"].as_f64().unwrap());
        } else {
            misses += 1;
            eprintln!(
                "  no path {fx:.0},{fz:.0} -> {tx:.0},{tz:.0}: {}",
                answer["reason"]
            );
        }
    }
    eprintln!(
        "nav.path: {} paths, {} not found, mean length {:.0} m, mean {:.3} ms, max {:.3} ms; \
         {} tiles built on the way",
        lengths.len(),
        misses,
        lengths.iter().sum::<f64>() / lengths.len().max(1) as f64,
        times.iter().sum::<f64>() / times.len() as f64,
        times.iter().cloned().fold(0.0, f64::max),
        built_on_the_way,
    );
    // A second pass over the same questions: nothing left to build.
    let mut again = Vec::new();
    let mut rng = gamecraft_math::Rng::new(11);
    for _ in 0..40 {
        let point =
            |rng: &mut gamecraft_math::Rng| (rng.range(-250.0, 250.0), rng.range(-250.0, 250.0));
        let (fx, fz) = point(&mut rng);
        let (tx, tz) = point(&mut rng);
        let answer = s
            .run("nav.path", &json!({"from": [fx, fz], "to": [tx, tz]}))
            .unwrap();
        again.push(answer["ms"].as_f64().unwrap_or(0.0));
    }
    eprintln!(
        "nav.path again (tiles current): mean {:.3} ms, max {:.3} ms",
        again.iter().sum::<f64>() / again.len() as f64,
        again.iter().cloned().fold(0.0, f64::max)
    );
}

/// A clock for a test: a tenth of a millisecond more on every reading.
fn tick() -> f64 {
    thread_local! {
        static NOW: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
    }
    NOW.with(|now| {
        now.set(now.get() + 0.1);
        now.get()
    })
}

/// Milliseconds since the process started.
fn clock_ms() -> f64 {
    use std::sync::OnceLock;
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_secs_f64()
        * 1000.0
}

/// A platform 1.5 m high, 4 by 5 m, centred at (0, 5.5): its top is a ledge on every side,
/// too high to step down and low enough to jump off.
fn ledge(s: &mut Session) {
    wall_at(s, "Platform", 0.0, 0.0, 5.5, [4.0, 1.5, 5.0]);
}

/// A ladder from the ground east of the platform onto its top, as an entity with a `nav_link`.
fn ladder(s: &mut Session) -> u64 {
    s.run(
        "entity.add",
        &json!({
            "name": "Ladder",
            "position": [0, 0, 0],
            "components": [{"type": "nav_link", "kind": "ladder", "from": [2.5, 0, 5.5], "to": [1, 1.5, 5.5]}],
        }),
    )
    .unwrap()["id"]
        .as_u64()
        .unwrap()
}

#[test]
fn a_path_jumps_down_a_ledge_for_an_agent_that_can_drop() {
    let mut s = flat(80.0);
    ledge(&mut s);
    s.run("nav.build", &json!({"tile_m": 16})).unwrap();
    let answer = s
        .run(
            "nav.path",
            &json!({"from": [0, 1.5, 5.5], "to": [0, 0, -4]}),
        )
        .unwrap();
    assert_eq!(answer["ok"], true, "{answer}");
    let links = answer["links"].as_array().unwrap();
    assert_eq!(links.len(), 1, "{answer}");
    assert_eq!(links[0]["kind"], "drop");
    assert_eq!(links[0]["entity"], Value::Null, "found by the mesh");
    assert_eq!(answer["agent"]["can"], json!(["drop"]));
    assert_eq!(answer["agent"]["max_drop_m"], 2.0);
    let pts = points(&answer);
    let at = links[0]["at"].as_u64().unwrap() as usize;
    // The start of the jump on the platform, the landing on the ground: both corners.
    assert!((pts[at][1] - 1.5).abs() < 1e-9, "{pts:?}");
    assert!(pts[at + 1][1].abs() < 1e-9, "{pts:?}");
    assert!(
        links[0]["from"][1].as_f64().unwrap() == 1.5 && links[0]["to"][1].as_f64().unwrap() == 0.0,
        "{links:?}"
    );
    assert!(answer["length_m"].as_f64().unwrap() < 16.0, "{answer}");
    // An agent that drops at most 1 m has no way off the platform: the link is not for it.
    let short = s
        .run(
            "nav.path",
            &json!({"from": [0, 1.5, 5.5], "to": [0, 0, -4], "agent": {"max_drop_m": 1}}),
        )
        .unwrap();
    assert_eq!(short["ok"], false, "{short}");
    assert!(
        short["reason"]
            .as_str()
            .unwrap()
            .contains("not connected for this agent"),
        "{short}"
    );
    assert_eq!(short["agent"]["max_drop_m"], 1.0);
    // One that crosses nothing does not either, and the answer says what it can.
    let walker = s
        .run(
            "nav.path",
            &json!({"from": [0, 1.5, 5.5], "to": [0, 0, -4], "agent": {"can": []}}),
        )
        .unwrap();
    assert_eq!(walker["ok"], false, "{walker}");
    assert_eq!(walker["agent"]["can"], json!([]));
    assert_eq!(walker["agent"]["max_drop_m"], 2.0, "still said");
}

#[test]
fn a_ladder_link_is_climbed_by_a_character_that_can_and_not_by_one_that_cannot() {
    let mut s = flat(80.0);
    ledge(&mut s);
    let ladder = ladder(&mut s);
    s.run(
        "entity.add",
        &json!({
            "name": "Climber",
            "at": [6, 5.5],
            "components": [{"type": "character", "can": ["ladder"], "max_drop_m": 0.5}],
        }),
    )
    .unwrap();
    s.run("nav.build", &json!({"tile_m": 16})).unwrap();
    // Up, by name: the character's own agent.
    let up = s
        .run(
            "nav.path",
            &json!({"from": [6, 0, 5.5], "to": [0, 1.5, 6.5], "agent": "Climber"}),
        )
        .unwrap();
    assert_eq!(up["ok"], true, "{up}");
    let links = up["links"].as_array().unwrap();
    assert_eq!(links.len(), 1, "{up}");
    assert_eq!(links[0]["kind"], "ladder");
    assert_eq!(links[0]["entity"], ladder);
    assert_eq!(up["agent"]["can"], json!(["ladder"]));
    assert_eq!(up["agent"]["max_drop_m"], 0.5);
    let pts = points(&up);
    let at = links[0]["at"].as_u64().unwrap() as usize;
    assert!(
        pts[at][1].abs() < 1e-9 && (pts[at + 1][1] - 1.5).abs() < 1e-9,
        "{pts:?}"
    );
    // Back down the ladder for the same character (no drop of 1.5 m for it).
    let down = s
        .run(
            "nav.path",
            &json!({"from": [0, 1.5, 5.5], "to": [6, 0, 5.5], "agent": "Climber"}),
        )
        .unwrap();
    assert_eq!(down["links"].as_array().unwrap().len(), 1, "{down}");
    assert_eq!(down["links"][0]["kind"], "ladder");
    // The default character drops off instead: it cannot climb, and 1.5 m is within its drop.
    let plain = s
        .run(
            "nav.path",
            &json!({"from": [0, 1.5, 5.5], "to": [6, 0, 5.5]}),
        )
        .unwrap();
    assert_eq!(plain["ok"], true, "{plain}");
    assert_eq!(plain["links"][0]["kind"], "drop", "{plain}");
    // A character that crosses nothing and drops 10 cm has no way off.
    let stuck = s
        .run(
            "entity.add",
            &json!({
                "name": "Walker",
                "at": [6, 5.5],
                "components": [{"type": "character", "can": [], "max_drop_m": 0.1}],
            }),
        )
        .unwrap();
    assert!(stuck["id"].is_u64(), "{stuck}");
    let off = s
        .run(
            "nav.path",
            &json!({"from": [0, 1.5, 5.5], "to": [6, 0, 5.5], "agent": "Walker"}),
        )
        .unwrap();
    assert_eq!(off["ok"], false, "{off}");
    // The kinds are checked: a misspelt one names the parameter.
    refuse(
        &mut s,
        "nav.path",
        json!({"from": [0, 0], "to": [1, 0], "agent": {"can": ["fly"]}}),
        &["agent.can[0]"],
    );
    refuse(
        &mut s,
        "nav.path",
        json!({"from": [0, 0], "to": [1, 0], "agent": {"max_drop_m": 20}}),
        &["max_drop_m"],
    );
    refuse(
        &mut s,
        "nav.path",
        json!({"from": [0, 0], "to": [1, 0], "agent": {"can": "ladder"}}),
        &["agent.can"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Bad", "at": [0, 0], "components": [{"type": "character", "can": ["ladder", "ladder"]}]}),
        &["character.can[1]"],
    );
    refuse(
        &mut s,
        "entity.add",
        json!({"name": "Bad", "at": [0, 0], "components": [{"type": "nav_link", "kind": "drop"}]}),
        &["kind"],
    );
}

#[test]
fn nav_links_lists_the_links_and_the_rejected_and_info_counts_them() {
    let mut s = flat(80.0);
    ledge(&mut s);
    let ladder = ladder(&mut s);
    // A link that cannot be placed: its start is 3 m in the air over flat ground.
    let floating = s
        .run(
            "entity.add",
            &json!({
                "name": "Floating",
                "position": [0, 0, 0],
                "components": [{"type": "nav_link", "kind": "vault", "from": [-20, 3, 0], "to": [20, 0, 0]}],
            }),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    s.run("nav.build", &json!({"tile_m": 16})).unwrap();
    // Around the platform: the drops at its ledges and the ladder both ways.
    let listed = s
        .run("nav.links", &json!({"near": [0, 5.5], "radius_m": 8}))
        .unwrap();
    let links = listed["links"].as_array().unwrap();
    assert!(
        links.iter().filter(|l| l["kind"] == "drop").count() >= 2,
        "{listed}"
    );
    let ladders: Vec<&Value> = links.iter().filter(|l| l["kind"] == "ladder").collect();
    assert_eq!(ladders.len(), 2, "{listed}");
    for l in ladders {
        assert_eq!(l["entity"], ladder);
        assert_eq!(
            l["can_cross"], false,
            "the default character does not climb"
        );
        assert!(l["polygon"].is_u64() && l["to_polygon"].is_u64(), "{l}");
        assert_eq!(l["tile"], json!([0, 0]));
        assert_eq!(l["to_tile"], json!([0, 0]));
    }
    assert!(
        links
            .iter()
            .filter(|l| l["kind"] == "drop")
            .all(|l| l["can_cross"] == true)
    );
    assert_eq!(listed["rejected"].as_array().unwrap().len(), 0, "{listed}");
    assert_eq!(listed["agent"]["can"], json!(["drop"]));
    // Farther out: the floating one's start is refused, with the reason; its other direction
    // is placed (it starts on the ground) and lands nowhere: said so too.
    let all = s.run("nav.links", &json!({"radius_m": 64})).unwrap();
    let rejected = all["rejected"].as_array().unwrap();
    assert_eq!(rejected.len(), 1, "{all}");
    assert_eq!(rejected[0]["entity"], floating);
    assert_eq!(rejected[0]["name"], "Floating");
    assert_eq!(rejected[0]["tile"], json!([-2, 0]));
    assert!(
        rejected[0]["reason"]
            .as_str()
            .unwrap()
            .contains("its start [-20, 3, 0]"),
        "{rejected:?}"
    );
    let dead: Vec<&Value> = all["links"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|l| l["entity"] == floating)
        .collect();
    assert_eq!(dead.len(), 1, "{all}");
    assert_eq!(dead[0]["to_polygon"], Value::Null, "{dead:?}");
    assert_eq!(dead[0]["to_tile"], Value::Null);
    assert_eq!(
        dead[0]["can_cross"], false,
        "the default character does not vault"
    );
    // The counts, over all and per tile: the ladder both ways, and the one way of the
    // floating link that starts on the ground (dead on the way, but placed).
    let info = s.run("nav.info", &json!({})).unwrap();
    assert!(
        info["links"]["drop"].as_u64().unwrap() >= 2,
        "the ledges: {info}"
    );
    assert_eq!(info["links"]["ladder"], 2, "{info}");
    assert_eq!(info["links"]["vault"], 1, "{info}");
    assert_eq!(info["rejected"], 1);
    let tile = info["list"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["tile"] == json!([0, 0]))
        .unwrap();
    assert!(
        tile["links"]["drop"].is_u64() && tile["links"]["ladder"] == 2,
        "{tile}"
    );
    // A character that crosses nothing is told so per link: it can cross none of them.
    let walker = s
        .run(
            "nav.links",
            &json!({"near": [0, 5.5], "radius_m": 8, "agent": {"can": []}}),
        )
        .unwrap();
    assert!(
        walker["links"]
            .as_array()
            .unwrap()
            .iter()
            .all(|l| l["can_cross"] == false),
        "{walker}"
    );
    assert_eq!(walker["agent"]["can"], json!([]));
    // Bad parameters name what is wrong.
    refuse(&mut s, "nav.links", json!({"radius_m": 0}), &["radius_m"]);
    refuse(
        &mut s,
        "nav.links",
        json!({"radius_m": 5000}),
        &["tiles", "radius_m"],
    );
    refuse(&mut s, "nav.links", json!({"near": "here"}), &["near"]);
    refuse(
        &mut s,
        "nav.links",
        json!({"agent": {"can": ["fly"]}}),
        &["agent.can[0]"],
    );
}
