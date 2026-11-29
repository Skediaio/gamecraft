//! A road that starts or stops flattening the ground marks the tiles of the navigation mesh
//! under its zone stale, so a way is planned over the bed as it is (`road.set {flatten}`;
//! `docs/design/navigation.md`, *Derived data, cached per tile*): the same zones the ground
//! rebuilds from (`gamecraft_world::World::rebuild_ground`), asked of the same change.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::Session;
use gamecraft_world::{GridHeights, Terrain, TerrainSource, World};
use serde_json::{Value, json};

/// The tangent of 20 degrees.
const TAN_20: f64 = 0.363_970_234_266_202_34;
/// Half the terrain's side.
const HALF: f64 = 64.0;
/// The side of the tiles of the mesh, and how far beyond an edit the cache marks.
const TILE_M: f64 = 32.0;
const MARGIN_M: f64 = 5.0;
/// The zone of the road of these tests, 40 m either way along x at z = 0, 6 m wide: with a
/// shoulder of 4 m it reaches 7 m beyond the centre line.
const ZONE: ([f64; 2], [f64; 2]) = ([-47.0, -7.0], [47.0, 7.0]);

/// A session of a slope (128 m at 1 m cells, a plane rising towards +z at 20 degrees) with one
/// road along x at z = 0 that levels the ground when `flatten` is given: its id.
fn sloped(flatten: Value) -> (Session, u64) {
    let h = HALF * TAN_20;
    let mut world = World::new("slope", 1);
    world.terrain = Some(Terrain::new(
        2.0 * HALF,
        1.0,
        TerrainSource::Grid {
            cols: 2,
            rows: 2,
            heights: GridHeights::from(vec![-h, -h, h, h]),
        },
    ));
    world.validate().unwrap();
    let mut s = Session::new(world);
    let id = s
        .run(
            "road.add",
            &json!({"name": "Level", "points": [[-40, 0], [40, 0]], "width_m": 6, "flatten": flatten}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    (s, id)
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

/// The tiles that meet the box `(min, max)` of the ground plane as the cache marks them:
/// grown by its margin.
fn tiles_of((min, max): ([f64; 2], [f64; 2])) -> Vec<[i64; 2]> {
    let at = |v: f64| ((v - MARGIN_M) / TILE_M).floor() as i64;
    let to = |v: f64| ((v + MARGIN_M) / TILE_M).floor() as i64;
    let mut out = Vec::new();
    for tx in at(min[0])..=to(max[0]) {
        for tz in at(min[1])..=to(max[1]) {
            out.push([tx, tz]);
        }
    }
    out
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

/// The ground of the running world at (`x`, `z`).
fn ground(s: &Session, x: f64, z: f64) -> f64 {
    s.current_heights().unwrap().height_at(x, z).unwrap()
}

/// A path 2.5 m beside the road's centre line, from one end of the road to the other: the
/// ground there is the levelled bed under the road and the slope without it.
fn beside_the_centre_line(s: &mut Session) -> Value {
    s.run("nav.path", &json!({"from": [-36, 2.5], "to": [36, 2.5]}))
        .unwrap()
}

#[test]
fn a_road_that_starts_flattening_marks_the_tiles_under_its_zone_stale() {
    let (mut s, id) = sloped(Value::Null);
    s.run("sim.start", &json!({})).unwrap();
    let built = s.run("nav.build", &json!({})).unwrap();
    assert_eq!(
        (built["tiles"].as_u64(), built["built"].as_u64()),
        (Some(16), Some(16))
    );
    assert!(dirty(&mut s).is_empty());
    assert!((ground(&s, 10.0, 2.0) - 2.0 * TAN_20).abs() < 1e-6);
    s.run("road.set", &json!({"id": id, "flatten": {"shoulder_m": 4}}))
        .unwrap();
    assert!(
        ground(&s, 10.0, 2.0).abs() < 1e-6,
        "the running world's bed is level"
    );
    assert_eq!(
        dirty(&mut s),
        tiles_of(ZONE),
        "the tiles under the zone are stale, and only those"
    );
    let rebuilt = s.run("nav.build", &json!({})).unwrap();
    assert_eq!(
        (rebuilt["built"].as_u64(), rebuilt["kept"].as_u64()),
        (Some(8), Some(8))
    );
    assert!(dirty(&mut s).is_empty());
}

#[test]
fn after_the_rebuild_a_path_along_the_road_follows_the_levelled_bed() {
    let (mut s, id) = sloped(Value::Null);
    s.run("sim.start", &json!({})).unwrap();
    s.run("nav.build", &json!({})).unwrap();
    // Over the slope, 2.5 m beside the centre line, the way is that far up the slope.
    let slope = beside_the_centre_line(&mut s);
    assert_eq!(slope["ok"], true, "{slope}");
    for p in points(&slope) {
        assert!((p[1] - 2.5 * TAN_20).abs() < 0.1, "{p:?}");
    }
    s.run("road.set", &json!({"id": id, "flatten": {"shoulder_m": 4}}))
        .unwrap();
    let bed = beside_the_centre_line(&mut s);
    assert_eq!(bed["ok"], true, "{bed}");
    let bed = points(&bed);
    assert!(bed.len() >= 2, "{bed:?}");
    for p in &bed {
        let g = ground(&s, p[0], p[2]);
        assert!((p[1] - g).abs() < 1e-3, "{p:?}: the bed is {g} there");
        assert!(p[1].abs() < 1e-3, "{p:?}: not on the slope any more");
    }
}

#[test]
fn a_road_that_stops_flattening_marks_the_same_tiles_stale_again() {
    let (mut s, id) = sloped(json!({"shoulder_m": 4}));
    s.run("sim.start", &json!({})).unwrap();
    s.run("nav.build", &json!({})).unwrap();
    assert!(dirty(&mut s).is_empty());
    assert!(ground(&s, 10.0, 2.0).abs() < 1e-6);
    s.run("road.set", &json!({"id": id, "flatten": null}))
        .unwrap();
    assert!(
        (ground(&s, 10.0, 2.0) - 2.0 * TAN_20).abs() < 1e-6,
        "the slope is back"
    );
    assert_eq!(
        dirty(&mut s),
        tiles_of(ZONE),
        "the tiles under the zone are stale, and only those"
    );
    let slope = beside_the_centre_line(&mut s);
    assert_eq!(slope["ok"], true, "{slope}");
    for p in points(&slope) {
        let g = ground(&s, p[0], p[2]);
        // A column's height is its centre's: within a voxel along the slope.
        assert!((p[1] - g).abs() < 0.1, "{p:?}: the slope is {g} there");
        assert!(
            (p[1] - 2.5 * TAN_20).abs() < 0.1,
            "{p:?}: on the slope again"
        );
    }
}

#[test]
fn a_wider_shoulder_and_a_moved_road_mark_the_zones_before_and_after() {
    let (mut s, id) = sloped(json!({"shoulder_m": 4}));
    s.run("sim.start", &json!({})).unwrap();
    s.run("nav.build", &json!({})).unwrap();
    // A road 40 m long with a shoulder of 30 m: its zone runs from x -53 to 53 and from
    // z -33 to 33. Both zones; the tiles kept are those over the terrain.
    s.run(
        "road.set",
        &json!({"id": id, "points": [[-20, 0], [20, 0]], "flatten": {"shoulder_m": 30}}),
    )
    .unwrap();
    let mut expected = tiles_of(ZONE);
    expected.extend(tiles_of(([-53.0, -33.0], [53.0, 33.0])));
    expected.sort();
    expected.dedup();
    assert_eq!(dirty(&mut s), expected);
    s.run("nav.build", &json!({})).unwrap();
    assert!(dirty(&mut s).is_empty());
    // The road moves north and grows wide (10 m half, 4 m shoulder: 14 m beyond the centre
    // line): the zone as it was and the zone as it is, which lies inside the old tiles.
    s.run(
        "road.set",
        &json!({"id": id, "points": [[-20, 40], [20, 40]], "width_m": 20, "flatten": {"shoulder_m": 4}}),
    )
    .unwrap();
    let mut expected = tiles_of(([-53.0, -33.0], [53.0, 33.0]));
    expected.extend(tiles_of(([-34.0, 26.0], [34.0, 54.0])));
    expected.sort();
    expected.dedup();
    assert_eq!(dirty(&mut s), expected);
}

#[test]
fn a_change_that_moves_no_ground_marks_no_tile() {
    let (mut s, id) = sloped(json!({"shoulder_m": 4}));
    s.run("sim.start", &json!({})).unwrap();
    s.run("nav.build", &json!({})).unwrap();
    assert!(dirty(&mut s).is_empty());
    // The colour of the levelling road.
    s.run("road.set", &json!({"id": id, "color": [0.6, 0.1, 0.1]}))
        .unwrap();
    assert!(dirty(&mut s).is_empty(), "a colour moves no ground");
    // A road that does not level the ground lies on it: no solid, no change to the mesh.
    s.run(
        "road.add",
        &json!({"name": "Plain", "points": [[-40, 30], [40, 30]], "width_m": 6}),
    )
    .unwrap();
    assert!(dirty(&mut s).is_empty(), "a road without flatten");
    // An entity that is no obstacle.
    s.run(
        "entity.add",
        &json!({"name": "Lamp", "position": [3, 0, 3]}),
    )
    .unwrap();
    assert!(dirty(&mut s).is_empty(), "a lamp");
    // The mesh is still the levelled bed.
    for p in points(&beside_the_centre_line(&mut s)) {
        assert!(p[1].abs() < 1e-3, "{p:?}");
    }
}

#[test]
fn a_sculpt_edit_that_meets_a_flattening_road_marks_its_whole_zone_stale() {
    let (mut s, _id) = sloped(json!({"shoulder_m": 4}));
    s.run("sim.start", &json!({})).unwrap();
    s.run("nav.build", &json!({})).unwrap();
    assert!(dirty(&mut s).is_empty());
    // A lift at the road's east end. Its own tiles, and the road's zone whole: the bed
    // follows the ground along the whole road (its profile is smoothed over 16 m each way).
    s.run(
        "terrain.sculpt",
        &json!({"op": "raise", "center": [30, 0], "radius_m": 6, "strength_m": 3}),
    )
    .unwrap();
    let mut expected = tiles_of(([24.0, -6.0], [36.0, 6.0]));
    expected.extend(tiles_of(ZONE));
    expected.sort();
    expected.dedup();
    assert_eq!(dirty(&mut s), expected);
    // Far from every road, an edit marks its own tiles only.
    s.run("nav.build", &json!({})).unwrap();
    s.run(
        "terrain.sculpt",
        &json!({"op": "raise", "center": [-40, 50], "radius_m": 6, "strength_m": 3}),
    )
    .unwrap();
    assert_eq!(dirty(&mut s), tiles_of(([-46.0, 44.0], [-34.0, 56.0])));
    s.run("nav.build", &json!({})).unwrap();
    // The way along the road is over the lifted bed.
    let along = s
        .run("nav.path", &json!({"from": [-36, 2.5], "to": [36, 2.5]}))
        .unwrap();
    assert_eq!(along["ok"], true, "{along}");
    for p in points(&along) {
        let g = ground(&s, p[0], p[2]);
        assert!((p[1] - g).abs() < 0.35, "{p:?}: the bed is {g} there");
    }
    // The profile is a mean over 16 m each way, so the bed rises before the lift and dips
    // a little beyond the road's end (the ground mirrored): about a metre at x = 32.
    assert!(ground(&s, 32.0, 2.5) > 0.5, "the bed rose towards the lift");
    assert!(
        (ground(&s, -20.0, 2.5)).abs() < 1e-3,
        "the bed far from the lift"
    );
}

#[test]
fn while_editing_the_document_s_the_same_zones_go_stale() {
    let (mut s, id) = sloped(Value::Null);
    s.run("nav.build", &json!({})).unwrap();
    assert!(dirty(&mut s).is_empty());
    s.run("road.set", &json!({"id": id, "flatten": {"shoulder_m": 4}}))
        .unwrap();
    assert_eq!(dirty(&mut s), tiles_of(ZONE));
    s.run("nav.build", &json!({})).unwrap();
    // Undo takes the option away: the same tiles again.
    s.undo().unwrap();
    assert_eq!(dirty(&mut s), tiles_of(ZONE));
    for p in points(&beside_the_centre_line(&mut s)) {
        assert!((p[1] - 2.5 * TAN_20).abs() < 0.1, "{p:?}");
    }
}
