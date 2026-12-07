//! The queries over roads that flatten the ground: `query.road_junctions`,
//! `query.road_walls` and `query.road_profile` (`docs/decisions.md`, 2026-12-07).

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
use gamecraft_world::{EntityId, GridHeights, Terrain, TerrainSource, World};
use serde_json::{Value, json};

/// The tangent of 20 degrees.
const TAN_20: f64 = 0.363_970_234_266_202_34;
/// Half the terrain's side.
const HALF: f64 = 64.0;

/// A session of a 128 m terrain at 1 m cells whose heights are `heights` (2 by 2 grid
/// points: the corners).
fn terrain_of(heights: [f64; 4]) -> Session {
    let mut world = World::new("ground", 1);
    world.terrain = Some(Terrain::new(
        2.0 * HALF,
        1.0,
        TerrainSource::Grid {
            cols: 2,
            rows: 2,
            heights: GridHeights::from(heights.to_vec()),
        },
    ));
    world.validate().unwrap();
    Session::new(world)
}

/// A session of a flat plane.
fn flat() -> Session {
    terrain_of([0.0; 4])
}

/// A session of the slope of `road_flatten`: a plane rising towards +z at 20 degrees.
fn sloped() -> Session {
    let h = HALF * TAN_20;
    terrain_of([-h, -h, h, h])
}

fn add_road(s: &mut Session, name: &str, points: Value, flatten: Value) -> u64 {
    s.run(
        "road.add",
        &json!({"name": name, "points": points, "width_m": 6, "flatten": flatten}),
    )
    .unwrap()["id"]
        .as_u64()
        .unwrap()
}

fn f64_of(v: &Value, key: &str) -> f64 {
    v[key].as_f64().expect("a number")
}

#[test]
fn three_roads_that_meet_have_one_patch_and_it_is_the_ground_under_them() {
    let mut s = flat();
    let a = add_road(
        &mut s,
        "Main",
        json!([[-40, 0], [40, 0]]),
        json!({"shoulder_m": 24}),
    );
    let b = add_road(
        &mut s,
        "North",
        json!([[0, 0], [0, 40]]),
        json!({"shoulder_m": 24}),
    );
    let c = add_road(
        &mut s,
        "South",
        json!([[0, 0], [0, -40]]),
        json!({"shoulder_m": 24}),
    );
    let out = s.run("query.road_junctions", &json!({})).unwrap();
    let junctions = out["junctions"].as_array().unwrap();
    assert_eq!(junctions.len(), 1, "{out}");
    let j = &junctions[0];
    let centre = j["centre"].as_array().unwrap();
    assert!(
        centre[0].as_f64().unwrap().abs() < 2.0 && centre[1].as_f64().unwrap().abs() < 2.0,
        "{j}"
    );
    assert!(f64_of(j, "radius_m") >= 3.0, "{j}");
    let roads: Vec<u64> = j["roads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_u64().unwrap())
        .collect();
    assert_eq!(roads.len(), 3, "{j}");
    for id in [a, b, c] {
        assert!(roads.contains(&id), "{j}: {id}");
    }
    let top = j["top"].as_u64().unwrap();
    assert!(roads.contains(&top), "{j}");
    assert_eq!(f64_of(j, "shoulder_m"), 24.0);
    assert!(f64_of(j, "offset_m") > 0.03, "{j}");
    // The level is the ground at the centre: on a plane, zero.
    let level = f64_of(j, "level_m");
    assert!(level.abs() < 1e-9, "{j}");
    let ground = s.current_heights().unwrap().height_at(0.0, 0.0).unwrap();
    assert!((ground - level).abs() < 1e-6, "{j}: {ground}");
    // The answer is the same asked again.
    assert_eq!(s.run("query.road_junctions", &json!({})).unwrap(), out);
}

#[test]
fn without_flattening_roads_there_is_no_patch() {
    let mut s = flat();
    let out = s.run("query.road_junctions", &json!({})).unwrap();
    assert_eq!(out, json!({"junctions": []}));
    add_road(&mut s, "Main", json!([[-40, 0], [40, 0]]), Value::Null);
    add_road(&mut s, "North", json!([[0, 0], [0, 40]]), Value::Null);
    add_road(&mut s, "South", json!([[0, 0], [0, -40]]), Value::Null);
    let out = s.run("query.road_junctions", &json!({})).unwrap();
    assert_eq!(
        out,
        json!({"junctions": []}),
        "three roads that do not flatten"
    );
}

#[test]
fn the_walls_of_a_balanced_road_on_a_slope_are_listed_and_filtered() {
    let mut s = sloped();
    let id = add_road(
        &mut s,
        "Cut",
        json!([[0, -40], [0, 40]]),
        json!({"shoulder_m": 4, "profile": "balanced", "max_grade": 8, "wall": {"above_m": 0.5}}),
    );
    let all = s.run("query.road_walls", &json!({})).unwrap();
    let count = all["count"].as_u64().unwrap();
    assert!(count > 0, "{all}");
    assert_eq!(all["walls"].as_array().unwrap().len() as u64, count);
    for w in all["walls"].as_array().unwrap() {
        assert_eq!(w["road"].as_u64().unwrap(), id, "{w}");
        let plan = w["plan"].as_array().unwrap();
        assert_eq!(plan.len(), 3, "{w}");
        for corner in plan {
            assert_eq!(corner.as_array().unwrap().len(), 2, "{w}");
        }
        assert!(f64_of(w, "top_m") > f64_of(w, "bottom_m"), "{w}");
        assert!(w["road_high"].is_boolean(), "{w}");
    }
    // The same list for the road by id and by name.
    let by_id = s.run("query.road_walls", &json!({"id": id})).unwrap();
    assert_eq!(by_id, all);
    let by_name = s.run("query.road_walls", &json!({"id": "cut"})).unwrap();
    assert_eq!(by_name, all);
    // A road without a wall has none.
    let other = add_road(
        &mut s,
        "Plain",
        json!([[-40, 30], [40, 30]]),
        json!({"shoulder_m": 4}),
    );
    let none = s.run("query.road_walls", &json!({"id": other})).unwrap();
    assert_eq!(none, json!({"count": 0, "walls": []}));
    refuse(
        &mut s,
        "query.road_walls",
        json!({"id": "Nobody"}),
        &["id", "Nobody"],
    );
}

#[test]
fn a_world_without_walls_answers_an_empty_list() {
    let mut s = flat();
    assert_eq!(
        s.run("query.road_walls", &json!({})).unwrap(),
        json!({"count": 0, "walls": []})
    );
    add_road(&mut s, "Plain", json!([[-40, 0], [40, 0]]), Value::Null);
    assert_eq!(
        s.run("query.road_walls", &json!({})).unwrap(),
        json!({"count": 0, "walls": []})
    );
}

#[test]
fn the_profile_of_a_balanced_road_keeps_its_grade_and_balances_cut_and_fill() {
    let mut s = sloped();
    // Along z the slope rises 20 %: a profile under 8 % cuts into the upper half and fills
    // the lower one.
    let id = add_road(
        &mut s,
        "Ramp",
        json!([[0, -40], [0, 40]]),
        json!({"shoulder_m": 4, "profile": "balanced", "max_grade": 8}),
    );
    let out = s.run("query.road_profile", &json!({"id": id})).unwrap();
    assert_eq!(out["id"].as_u64().unwrap(), id);
    assert_eq!(out["profile"], json!("balanced"));
    assert_eq!(out["max_grade"].as_f64(), Some(8.0));
    assert_eq!(out["balance_window_m"].as_f64(), Some(100.0));
    let stations = out["stations"].as_array().unwrap();
    // 80 m at 4 m a station, and the end: the 21st is the 20th step's.
    assert_eq!(stations.len(), 21, "{out}");
    for (k, st) in stations.iter().enumerate() {
        assert!((f64_of(st, "s_m") - 4.0 * k as f64).abs() < 1e-9, "{st}");
        // The ground under the station is the slope's (the field keeps f32 samples).
        let z = f64_of(st, "z");
        assert!((f64_of(st, "ground_m") - z * TAN_20).abs() < 1e-4, "{st}");
    }
    let seen = f64_of(&out, "max_grade_seen_pct");
    assert!(seen <= 8.0 + 1e-9, "{out}");
    let (cut, fill) = (f64_of(&out, "cut_m3"), f64_of(&out, "fill_m3"));
    assert!(cut > 0.0 && fill > 0.0, "{out}");
    assert!(
        cut / fill > 0.8 && cut / fill < 1.25,
        "{out}: cut {cut}, fill {fill}"
    );
    // By name too, the same answer.
    let by_name = s.run("query.road_profile", &json!({"id": "ramp"})).unwrap();
    assert_eq!(by_name, out);
}

#[test]
fn the_profile_of_a_following_road_is_the_ground() {
    let mut s = sloped();
    let id = add_road(
        &mut s,
        "Follow",
        json!([[0, -40], [0, 40]]),
        json!({"shoulder_m": 4}),
    );
    let out = s.run("query.road_profile", &json!({"id": id})).unwrap();
    assert_eq!(out["profile"], json!("follow"));
    // What a balanced profile would have had: the defaults.
    assert_eq!(out["max_grade"].as_f64(), Some(8.0));
    assert_eq!(out["balance_window_m"].as_f64(), Some(100.0));
    for st in out["stations"].as_array().unwrap() {
        assert!(
            (f64_of(st, "height_m") - f64_of(st, "ground_m")).abs() < 1e-6,
            "{st}"
        );
    }
    // The field keeps f32 samples: what is left is rounding, far under a litre.
    assert!(f64_of(&out, "cut_m3").abs() < 0.01, "{}", out["cut_m3"]);
    assert!(f64_of(&out, "fill_m3").abs() < 0.01, "{}", out["fill_m3"]);
}

#[test]
fn bad_parameters_name_the_parameter() {
    let mut s = sloped();
    let plain = add_road(&mut s, "Plain", json!([[-40, 0], [40, 0]]), Value::Null);
    let lane = add_road(
        &mut s,
        "Lane",
        json!([[-40, 20], [40, 20]]),
        json!({"shoulder_m": 4}),
    );
    // `id` is required, and an unknown entity is refused by name.
    refuse(&mut s, "query.road_profile", json!({}), &["id"]);
    refuse(
        &mut s,
        "query.road_profile",
        json!({"id": EntityId(999).0}),
        &["id", "999"],
    );
    // A road without `flatten`.
    refuse(
        &mut s,
        "query.road_profile",
        json!({"id": plain}),
        &["id", "flatten"],
    );
    // An unknown name.
    refuse(
        &mut s,
        "query.road_profile",
        json!({"id": "Nobody"}),
        &["id", "Nobody"],
    );
    refuse(
        &mut s,
        "query.road_walls",
        json!({"id": "Nobody"}),
        &["id", "Nobody"],
    );
    // Unknown keys are refused, and the queries change nothing.
    refuse(&mut s, "query.road_walls", json!({"roads": []}), &["roads"]);
    refuse(&mut s, "query.road_junctions", json!({"x": 1}), &["x"]);
    let out = s.run("query.road_profile", &json!({"id": lane})).unwrap();
    assert_eq!(out["id"].as_u64().unwrap(), lane);
}
