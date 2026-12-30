//! The query commands: `entity.get`, `entity.find`, `query.ground_height`, `query.raycast`,
//! `query.line_of_sight`, `species.list` and `component.list`.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{example, playing, refuse};
use gamecraft_engine::Session;
use gamecraft_math::{Portable, rad_to_deg};
use gamecraft_world::{Sheet, Terrain, TerrainSource, World};
use serde_json::{Value, json};

/// A session of a flat terrain at height 0, 100 m square, 1 m cells, without entities.
fn flat() -> Session {
    let mut w = World::new("Flat", 1);
    w.terrain = Some(Terrain {
        size_m: 100.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    Session::new(w)
}

/// A session without terrain and without entities.
fn empty() -> Session {
    Session::new(World::new("Empty", 1))
}

/// Adds an entity with one shape and returns its id.
fn add_shape(s: &mut Session, name: &str, position: [f64; 3], rot: f64, shape: Value) -> u64 {
    let mut c = shape;
    c["type"] = json!("shape");
    s.run(
        "entity.add",
        &json!({"name": name, "position": position, "rotation_y_deg": rot, "components": [c]}),
    )
    .unwrap()["id"]
        .as_u64()
        .unwrap()
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("{v} is not a number"))
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

fn assert_vec(v: &Value, want: [f64; 3]) {
    let got: Vec<f64> = v.as_array().unwrap().iter().map(num).collect();
    assert!(
        got.iter().zip(want).all(|(g, w)| close(*g, w)),
        "{got:?} is not {want:?}"
    );
}

fn ray(s: &mut Session, origin: [f64; 3], direction: [f64; 3]) -> Value {
    s.run(
        "query.raycast",
        &json!({"origin": origin, "direction": direction}),
    )
    .unwrap()
}

// ---------------------------------------------------------------------------------------------
// query.raycast

#[test]
fn a_ray_down_onto_a_box_top_hits_the_top_with_normal_up() {
    let mut s = flat();
    let id = add_shape(
        &mut s,
        "Block",
        [0.0, 0.0, 0.0],
        0.0,
        json!({"kind": "box", "size": [2, 2, 2]}),
    );
    let r = ray(&mut s, [0.3, 10.0, -0.2], [0.0, -1.0, 0.0]);
    assert_eq!(r["hit"], json!(true));
    assert_eq!(r["kind"], json!("entity"));
    assert_eq!(r["entity"], json!(id));
    assert_eq!(r["name"], json!("Block"));
    assert_vec(&r["point"], [0.3, 2.0, -0.2]);
    assert_vec(&r["normal"], [0.0, 1.0, 0.0]);
    assert!(close(num(&r["distance_m"]), 8.0));
}

#[test]
fn the_entity_scale_sizes_the_shape() {
    let mut s = flat();
    s.run(
        "entity.add",
        &json!({"position": [0, 0, 0], "scale": 3, "components": [{"type": "shape", "kind": "box", "size": [1, 1, 1]}]}),
    )
    .unwrap();
    let r = ray(&mut s, [0.0, 10.0, 0.0], [0.0, -2.0, 0.0]);
    assert!(close(num(&r["distance_m"]), 7.0), "{r}");
}

#[test]
fn a_horizontal_ray_hits_a_rotated_box_where_trigonometry_says() {
    // A 4 x 2 x 2 box turned 90 degrees spans x from -1 to 1 and z from -2 to 2.
    let mut s = flat();
    add_shape(
        &mut s,
        "Long",
        [0.0, 0.0, 0.0],
        90.0,
        json!({"kind": "box", "size": [4, 2, 2]}),
    );
    let r = ray(&mut s, [0.0, 1.0, 10.0], [0.0, 0.0, -1.0]);
    assert!(close(num(&r["distance_m"]), 8.0), "{r}");
    assert_vec(&r["normal"], [0.0, 0.0, 1.0]);
    let r = ray(&mut s, [10.0, 1.0, 0.0], [-1.0, 0.0, 0.0]);
    assert!(close(num(&r["distance_m"]), 9.0), "{r}");
    assert_vec(&r["normal"], [1.0, 0.0, 0.0]);

    // A 2 m cube turned 30 degrees: its face normal (cos 30, 0, -sin 30) meets the x axis at
    // x = 1 / cos 30.
    let mut s = flat();
    add_shape(
        &mut s,
        "Cube",
        [0.0, 0.0, 0.0],
        30.0,
        json!({"kind": "box", "size": [2, 2, 2]}),
    );
    let cos30 = 3f64.sqrt() / 2.0;
    let r = ray(&mut s, [10.0, 1.0, 0.0], [-1.0, 0.0, 0.0]);
    assert!(close(num(&r["distance_m"]), 10.0 - 1.0 / cos30), "{r}");
    assert_vec(&r["normal"], [cos30, 0.0, -0.5]);
    assert_vec(&r["point"], [1.0 / cos30, 1.0, 0.0]);
}

#[test]
fn a_ray_through_a_sphere_centre_hits_at_centre_distance_minus_radius() {
    let mut s = flat();
    add_shape(
        &mut s,
        "Ball",
        [0.0, 0.0, 0.0],
        0.0,
        json!({"kind": "sphere", "size": [2, 2, 2]}),
    );
    let r = ray(&mut s, [5.0, 1.0, 0.0], [-1.0, 0.0, 0.0]);
    assert!(close(num(&r["distance_m"]), 4.0), "{r}");
    assert_vec(&r["normal"], [1.0, 0.0, 0.0]);
    // Diagonal through the centre [0, 1, 0].
    let r = ray(&mut s, [3.0, 4.0, 0.0], [-1.0, -1.0, 0.0]);
    assert!(close(num(&r["distance_m"]), 18f64.sqrt() - 1.0), "{r}");
    let h = 0.5f64.sqrt();
    assert_vec(&r["normal"], [h, h, 0.0]);
}

#[test]
fn a_cylinder_is_hit_on_its_side_and_its_cap() {
    let mut s = flat();
    add_shape(
        &mut s,
        "Post",
        [0.0, 0.0, 0.0],
        0.0,
        json!({"kind": "cylinder", "size": [2, 4, 2]}),
    );
    let r = ray(&mut s, [5.0, 2.0, 0.0], [-1.0, 0.0, 0.0]);
    assert!(close(num(&r["distance_m"]), 4.0), "{r}");
    assert_vec(&r["normal"], [1.0, 0.0, 0.0]);
    let r = ray(&mut s, [0.5, 10.0, 0.0], [0.0, -1.0, 0.0]);
    assert!(close(num(&r["distance_m"]), 6.0), "{r}");
    assert_vec(&r["normal"], [0.0, 1.0, 0.0]);
    // Past the corner of the cap (radius 1): the ray misses the cylinder, hits the ground.
    let r = ray(&mut s, [1.2, 10.0, 0.0], [0.0, -1.0, 0.0]);
    assert_eq!(r["kind"], json!("terrain"));
}

#[test]
fn misses_and_max_m() {
    let mut s = flat();
    add_shape(
        &mut s,
        "Block",
        [0.0, 0.0, 0.0],
        0.0,
        json!({"kind": "box", "size": [2, 2, 2]}),
    );
    assert_eq!(
        ray(&mut s, [5.0, 1.0, 5.0], [1.0, 0.0, 0.0]),
        json!({"hit": false})
    );
    assert_eq!(
        ray(&mut s, [0.0, 5.0, 0.0], [0.0, 1.0, 0.0]),
        json!({"hit": false})
    );
    let r = s
        .run(
            "query.raycast",
            &json!({"origin": [0, 10, 0], "direction": [0, -1, 0], "max_m": 5}),
        )
        .unwrap();
    assert_eq!(r, json!({"hit": false}));
    let r = s
        .run(
            "query.raycast",
            &json!({"origin": [0, 10, 0], "direction": [0, -1, 0], "max_m": 8.5}),
        )
        .unwrap();
    assert_eq!(r["hit"], json!(true));
    // Without terrain nothing but shapes can be hit.
    assert_eq!(
        ray(&mut empty(), [0.0, 10.0, 0.0], [0.0, -1.0, 0.0]),
        json!({"hit": false})
    );
}

#[test]
fn the_nearest_of_several_shapes_wins_and_non_solid_ones_count() {
    let mut s = flat();
    let far = add_shape(
        &mut s,
        "Far",
        [-5.0, 0.0, 0.0],
        0.0,
        json!({"kind": "box", "size": [1, 2, 1]}),
    );
    let near = add_shape(
        &mut s,
        "Near",
        [2.0, 0.0, 0.0],
        0.0,
        json!({"kind": "sphere", "size": [2, 2, 2], "solid": false}),
    );
    let r = ray(&mut s, [10.0, 1.0, 0.0], [-1.0, 0.0, 0.0]);
    assert_eq!(r["entity"], json!(near));
    assert!(close(num(&r["distance_m"]), 7.0), "{r}");
    let r = ray(&mut s, [-10.0, 1.0, 0.0], [1.0, 0.0, 0.0]);
    assert_eq!(r["entity"], json!(far));
    assert!(close(num(&r["distance_m"]), 4.5), "{r}");
}

#[test]
fn terrain_and_entities_are_ordered_by_distance() {
    // The ray from [0, 10, 0] towards [20, -10, 0] meets the flat ground at x = 10.
    let dir = [1.0, -1.0, 0.0];
    let mut s = flat();
    let r = ray(&mut s, [0.0, 10.0, 0.0], dir);
    assert_eq!(r["kind"], json!("terrain"));
    assert!(r.get("entity").is_none());
    assert_vec(&r["point"], [10.0, 0.0, 0.0]);
    assert_vec(&r["normal"], [0.0, 1.0, 0.0]);
    assert!(close(num(&r["distance_m"]), 200f64.sqrt()), "{r}");

    // A tall box beyond that point is not reached...
    add_shape(
        &mut s,
        "Behind",
        [15.0, -10.0, 0.0],
        0.0,
        json!({"kind": "box", "size": [2, 20, 2]}),
    );
    assert_eq!(ray(&mut s, [0.0, 10.0, 0.0], dir)["kind"], json!("terrain"));
    // ...a box before it is.
    let id = add_shape(
        &mut s,
        "Before",
        [5.0, 0.0, 0.0],
        0.0,
        json!({"kind": "box", "size": [2, 10, 2]}),
    );
    let r = ray(&mut s, [0.0, 10.0, 0.0], dir);
    assert_eq!(
        (r["kind"].clone(), r["entity"].clone()),
        (json!("entity"), json!(id))
    );
    assert!(close(num(&r["distance_m"]), 32f64.sqrt()), "{r}");
    assert_vec(&r["normal"], [-1.0, 0.0, 0.0]);
}

#[test]
fn a_ray_from_inside_a_shape_hits_at_distance_zero() {
    let mut s = flat();
    add_shape(
        &mut s,
        "Room",
        [0.0, 0.0, 0.0],
        0.0,
        json!({"kind": "box", "size": [4, 4, 4]}),
    );
    let r = ray(&mut s, [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]);
    assert_eq!(num(&r["distance_m"]), 0.0);
    assert_vec(&r["point"], [0.0, 1.0, 0.0]);
    assert_vec(&r["normal"], [-1.0, 0.0, 0.0]);
}

#[test]
fn raycast_on_the_noise_terrain_agrees_with_the_height_field() {
    let mut s = example();
    let r = ray(&mut s, [20.0, 50.0, 20.0], [0.0, -1.0, 0.0]);
    let field = s.current_heights().unwrap();
    let h = field.height_at(20.0, 20.0).unwrap();
    let n = field.normal_at(20.0, 20.0).unwrap();
    assert_eq!(r["kind"], json!("terrain"));
    assert!((num(&r["distance_m"]) - (50.0 - h)).abs() < 1e-6, "{r}");
    assert_vec(&r["normal"], n);
}

#[test]
fn raycast_refuses_bad_parameters_naming_them() {
    let mut s = flat();
    for d in [json!([0, 0, 0]), json!([0.0, -0.0, 0.0])] {
        refuse(
            &mut s,
            "query.raycast",
            json!({"origin": [0, 1, 0], "direction": d}),
            &["`direction`"],
        );
    }
    refuse(
        &mut s,
        "query.raycast",
        json!({"origin": [0, 1, 0], "direction": [1e300, 1e300, 1e300], "max_m": 0}),
        &["`max_m`", "0.01"],
    );
    refuse(
        &mut s,
        "query.raycast",
        json!({"origin": [0, 1, 0], "direction": [0, -1, 0], "max_m": 100001}),
        &["`max_m`", "100000"],
    );
    refuse(
        &mut s,
        "query.raycast",
        json!({"direction": [0, -1, 0]}),
        &["`origin`"],
    );
    // A huge but finite direction is fine.
    let r = ray(&mut s, [0.0, 1.0, 0.0], [0.0, -1e300, 0.0]);
    assert_eq!(r["kind"], json!("terrain"));
}

/// The dogwood: a shrub of the library 2.5 m wide and tall, its leaves 4 per metre.
const BUSH: &str = "cornus-alba";

/// Adds a plant of `BUSH` at `x` on the ground, with a density of its own where `density` is
/// given.
fn add_bush(s: &mut Session, name: &str, x: f64, density: Option<f64>) -> u64 {
    let mut plant = json!({"type": "plant", "species": BUSH});
    if let Some(density) = density {
        plant["leaf_density_per_m"] = json!(density);
    }
    s.run(
        "entity.add",
        &json!({"name": name, "position": [x, 0.0, 0.0], "components": [plant]}),
    )
    .unwrap()["id"]
        .as_u64()
        .unwrap()
}

/// `query.raycast` west to east at the height of the crowns' middle (1.25 m), from `x`, with
/// `leaves: true` and the rest of the parameters given.
fn ray_leaves(s: &mut Session, x: f64, extra: Value) -> Value {
    let mut p = json!({"origin": [x, 1.25, 0.0], "direction": [1.0, 0.0, 0.0], "leaves": true});
    for (k, v) in extra.as_object().into_iter().flatten() {
        p[k] = v.clone();
    }
    s.run("query.raycast", &p).unwrap()
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

/// `query.raycast {leaves: true}` reports the leaves along its way: every crown the ray
/// passes through up to its hit (or `max_m`), in id order, with where it enters, the length
/// inside it, the density used and the visibility left after each; and the visibility left at
/// the end, the number `query.line_of_sight` gives over the same way (`docs/design/ballistics.md`,
/// *Cover in vegetation*).
#[test]
fn raycast_lists_the_leaves_along_its_way() {
    let mut s = flat();
    let bush = add_bush(&mut s, "Bush", 0.0, None);
    let sparse = add_bush(&mut s, "Sparse", 10.0, Some(1.0));
    // From x = -10, as far as x = 20: both crowns, in id order (here also along the ray).
    let r = ray_leaves(&mut s, -10.0, json!({"max_m": 30}));
    assert_eq!(r["hit"], json!(false), "{r}");
    let leaves = r["leaves"].as_array().unwrap();
    assert_eq!(leaves.len(), 2, "{r}");
    assert_eq!(leaves[0]["entity"], json!(bush));
    assert_eq!(leaves[0]["name"], json!("Bush"));
    assert_eq!(leaves[0]["species"], json!(BUSH));
    assert!(near(num(&leaves[0]["enter_m"]), 8.75), "{r}");
    assert!(near(num(&leaves[0]["length_m"]), 2.5), "{r}");
    assert_eq!(leaves[0]["leaf_density_per_m"], json!(4.0));
    assert!(
        (num(&leaves[0]["visibility"]) - (-10.0f64).pexp()).abs() < 1e-12,
        "{r}"
    );
    assert_eq!(leaves[1]["entity"], json!(sparse));
    assert!(near(num(&leaves[1]["enter_m"]), 18.75), "{r}");
    assert!(near(num(&leaves[1]["length_m"]), 2.5), "{r}");
    assert_eq!(leaves[1]["leaf_density_per_m"], json!(1.0));
    let both = (-12.5f64).pexp();
    assert!((num(&leaves[1]["visibility"]) - both).abs() < 1e-12, "{r}");
    // The visibility left at the end is what query.line_of_sight says over the same way.
    assert!((num(&r["visibility"]) - both).abs() < 1e-12, "{r}");
    let los = s
        .run(
            "query.line_of_sight",
            &json!({"from": [-10.0, 1.25, 0.0], "to": [20.0, 1.25, 0.0]}),
        )
        .unwrap();
    assert_eq!(r["visibility"], los["visibility"], "{r} vs {los}");
    // A shorter way: up to x = -10 + 9: a quarter metre of the first crown.
    let r = ray_leaves(&mut s, -10.0, json!({"max_m": 9}));
    let leaves = r["leaves"].as_array().unwrap();
    assert_eq!(leaves.len(), 1, "{r}");
    assert!(near(num(&leaves[0]["length_m"]), 0.25), "{r}");
    assert!(
        (num(&r["visibility"]) - (-1.0f64).pexp()).abs() < 1e-12,
        "{r}"
    );
    // Nothing on the way: an empty list and a visibility of 1.
    let r = ray_leaves(&mut s, -10.0, json!({"max_m": 8}));
    assert_eq!(
        r,
        json!({"hit": false, "leaves": [], "visibility": 1.0}),
        "{r}"
    );
    // A hit ends the way: a wall at x = 5, the sparse bush lies beyond it.
    add_shape(
        &mut s,
        "Wall",
        [5.0, 0.0, 0.0],
        0.0,
        json!({"kind": "box", "size": [1, 3, 6]}),
    );
    let r = ray_leaves(&mut s, -10.0, json!({}));
    assert_eq!(r["hit"], json!(true), "{r}");
    assert_eq!(r["name"], json!("Wall"));
    let leaves = r["leaves"].as_array().unwrap();
    assert_eq!(leaves.len(), 1, "{r}");
    assert_eq!(leaves[0]["entity"], json!(bush));
    assert!(
        (num(&r["visibility"]) - (-10.0f64).pexp()).abs() < 1e-12,
        "{r}"
    );
    // Starting inside the first crown: entered at 0, its first metre free.
    let r = ray_leaves(&mut s, 0.0, json!({"max_m": 5}));
    let leaves = r["leaves"].as_array().unwrap();
    assert_eq!(leaves.len(), 1, "{r}");
    assert!(near(num(&leaves[0]["enter_m"]), 0.0), "{r}");
    assert!(near(num(&leaves[0]["length_m"]), 0.25), "{r}");
    assert!(
        (num(&r["visibility"]) - (-1.0f64).pexp()).abs() < 1e-12,
        "{r}"
    );
    // A crown out of leaf (the world's leaf_fraction 0): a tenth of the density, said with it.
    ok_env(&mut s);
    let r = ray_leaves(&mut s, -10.0, json!({"max_m": 12}));
    let leaves = r["leaves"].as_array().unwrap();
    assert_eq!(leaves[0]["leaf_density_per_m"], json!(0.4), "{r}");
    assert!(
        (num(&leaves[0]["visibility"]) - (-1.0f64).pexp()).abs() < 1e-12,
        "{r}"
    );
    // Without the flag, the answer is what it was: no leaves, no visibility.
    let r = ray(&mut s, [-10.0, 1.25, 0.0], [1.0, 0.0, 0.0]);
    assert!(
        r.get("leaves").is_none() && r.get("visibility").is_none(),
        "{r}"
    );
    // The flag is a boolean.
    for bad in [json!("yes"), json!(1), json!([true])] {
        let mut p = json!({"origin": [-10.0, 1.25, 0.0], "direction": [1.0, 0.0, 0.0]});
        p["leaves"] = bad;
        refuse(&mut s, "query.raycast", p, &["`leaves`"]);
    }
}

fn ok_env(s: &mut Session) {
    s.run("environment.set", &json!({"leaf_fraction": 0.0}))
        .unwrap();
}

// ---------------------------------------------------------------------------------------------
// query.line_of_sight

#[test]
fn line_of_sight_clear_and_blocked() {
    let mut s = flat();
    let r = s
        .run(
            "query.line_of_sight",
            &json!({"from": [-10, 1, 0], "to": [10, 1, 0]}),
        )
        .unwrap();
    assert_eq!(r["clear"], json!(true));
    assert!(close(num(&r["distance_m"]), 20.0));
    assert!(r.get("blocked_by").is_none());

    // A point on the ground can be seen: the ground it lies on does not block it.
    let r = s
        .run(
            "query.line_of_sight",
            &json!({"from": [0, 5, 0], "to": [10, 0, 10]}),
        )
        .unwrap();
    assert_eq!(r["clear"], json!(true), "{r}");

    let id = add_shape(
        &mut s,
        "Wall",
        [0.0, 0.0, 0.0],
        0.0,
        json!({"kind": "box", "size": [2, 3, 6]}),
    );
    let r = s
        .run(
            "query.line_of_sight",
            &json!({"from": [-10, 1, 0], "to": [10, 1, 0]}),
        )
        .unwrap();
    assert_eq!(r["clear"], json!(false));
    let b = &r["blocked_by"];
    assert_eq!(b["kind"], json!("entity"));
    assert_eq!(b["entity"], json!(id));
    assert_eq!(b["name"], json!("Wall"));
    assert_vec(&b["point"], [-1.0, 1.0, 0.0]);
    assert!(close(num(&b["distance_m"]), 9.0));

    // Over the wall: clear. Under the ground: blocked by the terrain.
    let r = s
        .run(
            "query.line_of_sight",
            &json!({"from": [-10, 5, 0], "to": [10, 5, 0]}),
        )
        .unwrap();
    assert_eq!(r["clear"], json!(true));
    let r = s
        .run(
            "query.line_of_sight",
            &json!({"from": [-10, 5, 20], "to": [10, -5, 20]}),
        )
        .unwrap();
    assert_eq!(r["blocked_by"]["kind"], json!("terrain"));
    assert!(close(
        num(&r["blocked_by"]["distance_m"]),
        num(&r["distance_m"]) / 2.0
    ));

    // From a point to itself: clear, distance 0.
    let r = s
        .run(
            "query.line_of_sight",
            &json!({"from": [3, 1, 3], "to": [3, 1, 3]}),
        )
        .unwrap();
    assert_eq!(
        r,
        json!({"clear": true, "distance_m": 0.0, "visibility": 1.0, "under_water_m": 0.0, "water": []})
    );
}

/// A truss of bars across the range at z = -5, between a shooter `S` at `[x, 0, 0]` facing
/// north and a target `T` at `[x, 0, -10]` (the same x): four verticals 0.12 m square and
/// 2.6 m tall at x = 0, 1, 2 and 3, a bottom chord from 0 to 0.2 m up and a top chord from
/// 2.4 to 2.6 m up, and one diagonal 0.5 m thick from the bottom of x = 2 up to the top of
/// x = 3 (a box rolled about its own Z, standing on its lower end). Returns the ids of S, T,
/// the verticals and the diagonal.
fn truss(x: f64) -> (Session, u64, u64, [u64; 4], u64) {
    let mut s = flat();
    s.run(
        "environment.set",
        &json!({"time_of_day_h": 12, "mist": 0, "rain": 0}),
    )
    .unwrap();
    let bar = |s: &mut Session, name: &str, at: [f64; 3], size: [f64; 3]| {
        s.run(
            "entity.add",
            &json!({"name": name, "position": at, "components": [
                {"type": "shape", "kind": "box", "size": size, "solid": true}]}),
        )
        .unwrap()["id"]
            .as_u64()
            .unwrap()
    };
    let mut bars = [0; 4];
    for (i, at) in bars.iter_mut().enumerate() {
        *at = bar(
            &mut s,
            &format!("Bar {i}"),
            [i as f64, 0.0, -5.0],
            [0.12, 2.6, 0.12],
        );
    }
    let _ = bar(&mut s, "Bottom chord", [1.5, 0.0, -5.0], [4.12, 0.2, 0.12]);
    let _ = bar(&mut s, "Top chord", [1.5, 2.4, -5.0], [4.12, 0.2, 0.12]);
    // From (2, 0.2) to (3, 2.4): 2.4166 m long, tipped 24.44 degrees off the vertical, its
    // top towards +X (a negative roll tips it towards the entity's right).
    let diagonal = bar(&mut s, "Diagonal", [2.0, 0.2, -5.0], [0.5, 2.416_609, 0.06]);
    s.run(
        "entity.set",
        &json!({"id": diagonal, "roll_deg": -24.443_954}),
    )
    .unwrap();
    let shooter = s
        .run(
            "entity.add",
            &json!({"name": "S", "at": [x, 0], "components": [
                {"type": "character"},
                {"type": "launcher", "dispersion_mrad": 0, "damage_per_joule": 0.03},
                {"type": "behaviour", "mode": "guard", "team": "blue", "view_range_m": 100},
                {"type": "tags", "tags": ["team:blue"]}]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    let target = s
        .run(
            "entity.add",
            &json!({"name": "T", "at": [x, -10], "components": [
                {"type": "character"}, {"type": "health"},
                {"type": "tags", "tags": ["team:red"]}]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    (s, shooter, target, bars, diagonal)
}

/// A point `up` metres above the entity `id`'s position.
fn above(s: &mut Session, id: u64, up: f64) -> Value {
    let v = s.run("entity.get", &json!({"id": id})).unwrap();
    let p = v["position"].as_array().unwrap();
    json!([num(&p[0]), num(&p[1]) + up, num(&p[2])])
}

/// `query.line_of_sight` from `from` to `to`: the entity that blocks, `None` when clear.
fn blocked_by(s: &mut Session, from: Value, to: Value) -> Option<u64> {
    let r = s
        .run("query.line_of_sight", &json!({"from": from, "to": to}))
        .unwrap();
    (r["clear"] == json!(false)).then(|| {
        r["blocked_by"]["entity"]
            .as_u64()
            .unwrap_or_else(|| panic!("{r}"))
    })
}

/// What the three say of the line from S's eye to T's chest in `s`: `query.line_of_sight`
/// (and who blocks), whether S's behaviour notices T after a tick, where the round S fires
/// along its facing lands, and the protection `query.cover` gives T where it stands.
fn judged(s: &mut Session, shooter: u64, target: u64) -> (Option<u64>, bool, Vec<u64>, f64) {
    // Both lines a character's sight takes: to the eyes and to the chest (0.65 of its
    // height). Blocked when both are, by the same bar.
    let mut blockers = Vec::new();
    for up in [1.65, 1.8 * 0.65] {
        let from = above(s, shooter, 1.65);
        let to = above(s, target, up);
        blockers.push(blocked_by(s, from, to));
    }
    let blocker = match (blockers[0], blockers[1]) {
        (Some(a), Some(b)) => {
            assert_eq!(a, b, "both lines meet the same bar");
            Some(a)
        }
        _ => None,
    };
    let cover = s
        .run("query.cover", &json!({"entity": target, "threat": shooter}))
        .unwrap();
    let here = cover["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["source"] == "here")
        .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    let seen = s.run("sim.step", &json!({"ticks": 2})).unwrap();
    let _ = seen;
    // Whether the behaviour noticed T: its brain is on T (alert on it, with a spot time of 0
    // it knows nothing more of it, so its state says it, not its knowledge).
    let v = s.run("ai.inspect", &json!({"entity": shooter})).unwrap();
    let seen = v["state"]["target"] == json!(target)
        && matches!(
            v["state"]["state"].as_str(),
            Some("alert" | "engage" | "search")
        );
    s.run(
        "sim.fire",
        &json!({"entity": shooter, "yaw_deg": 0, "pitch_deg": 0}),
    )
    .unwrap();
    let r = s.run("sim.step", &json!({"ticks": 30})).unwrap();
    let hit: Vec<u64> = r["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == "hit")
        .map(|e| e["target"].as_u64().unwrap())
        .collect();
    (blocker, seen, hit, num(&here["protection"]))
}

/// A lattice is the same to the queries as to the simulation (2026-12-06): a line through a
/// gap of the truss is clear to `query.line_of_sight`, seen by the shooter's behaviour and
/// taken by its round, and gives no cover; a line into a bar, upright or diagonal, is blocked
/// for all three and is cover. Each judges the bars themselves, never the box around them.
#[test]
fn a_line_through_a_truss_is_the_same_to_the_queries_and_the_simulation() {
    // Between the verticals at x = 0 and x = 1: a gap.
    let (mut s, shooter, target, _, _) = truss(0.5);
    let (blocker, seen, hit, protection) = judged(&mut s, shooter, target);
    assert_eq!(
        (blocker, seen, hit.as_slice(), protection),
        (None, true, [target].as_slice(), 0.0)
    );
    // Straight into the vertical at x = 1.
    let (mut s, shooter, target, bars, _) = truss(1.0);
    let (blocker, seen, hit, protection) = judged(&mut s, shooter, target);
    assert_eq!(
        (blocker, seen, hit.as_slice(), protection),
        (Some(bars[1]), false, [bars[1]].as_slice(), 1.0)
    );
    // Into the diagonal: where its middle is 1.45 m up, x = 2 + 1.25 / 2.2.
    let (mut s, shooter, target, _, diagonal) = truss(2.0 + 1.25 / 2.2);
    let (blocker, seen, hit, protection) = judged(&mut s, shooter, target);
    assert_eq!(
        (blocker, seen, hit.as_slice(), protection),
        (Some(diagonal), false, [diagonal].as_slice(), 1.0)
    );
}

/// A wall to the neck is no cover (2026-12-06): a wall 1.5 m tall between the shooter and the
/// target hides the target's chest and not its eyes, so the shooter's behaviour sees it and
/// fires. `query.cover` judges as the simulation does: a threat sees a place by its eyes or
/// by its chest, from where the threat's own eyes are. Until 2026-12-06 it cast one line,
/// from the threat's chest to the point's chest, and called this protection 1.0.
#[test]
fn a_wall_to_the_neck_is_no_cover() {
    let mut s = flat();
    s.run(
        "environment.set",
        &json!({"time_of_day_h": 12, "mist": 0, "rain": 0}),
    )
    .unwrap();
    let id = |s: &mut Session, p: Value| s.run("entity.add", &p).unwrap()["id"].as_u64().unwrap();
    let shooter = id(
        &mut s,
        json!({"name": "S", "at": [0, 0], "components": [
            {"type": "character"},
            {"type": "launcher", "dispersion_mrad": 0, "damage_per_joule": 0.03},
            {"type": "behaviour", "mode": "guard", "team": "blue", "view_range_m": 100},
            {"type": "tags", "tags": ["team:blue"]}]}),
    );
    let target = id(
        &mut s,
        json!({"name": "T", "at": [0, -10], "components": [
            {"type": "character"}, {"type": "health"},
            {"type": "tags", "tags": ["team:red"]}]}),
    );
    let wall = id(
        &mut s,
        json!({"name": "Wall", "position": [0, 0, -5], "components": [
            {"type": "shape", "kind": "box", "size": [4, 1.5, 0.1], "solid": true}]}),
    );
    // Half way, the line to the chest is at 1.41 m up (under the wall's top) and the line
    // to the eyes at 1.65 m (over it).
    let (eye, chest, their_eyes) = (
        above(&mut s, shooter, 1.65),
        above(&mut s, target, 1.8 * 0.65),
        above(&mut s, target, 1.65),
    );
    assert_eq!(blocked_by(&mut s, eye.clone(), chest), Some(wall));
    assert_eq!(blocked_by(&mut s, eye, their_eyes), None);
    let cover = s
        .run("query.cover", &json!({"entity": target, "threat": shooter}))
        .unwrap();
    let here = cover["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["source"] == "here")
        .unwrap();
    assert_eq!(here["protection"], 0.0, "seen by the eyes: {here}");
    assert_eq!(cover["threats"][0]["point"][1].as_f64().unwrap(), 1.65);
    // The simulation agrees: S notices T, and a round aimed level over the wall reaches it.
    s.run("sim.start", &json!({})).unwrap();
    let _ = s.run("sim.step", &json!({"ticks": 2})).unwrap();
    let v = s.run("ai.inspect", &json!({"entity": shooter})).unwrap();
    assert_eq!(v["state"]["target"], json!(target), "{v}");
    let _ = s
        .run(
            "sim.fire",
            &json!({"entity": shooter, "yaw_deg": 0, "pitch_deg": -0.5}),
        )
        .unwrap();
    let r = s.run("sim.step", &json!({"ticks": 30})).unwrap();
    let hit: Vec<u64> = r["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["event"] == "hit")
        .map(|e| e["target"].as_u64().unwrap())
        .collect();
    assert_eq!(hit, [target], "{r}");
}

// ---------------------------------------------------------------------------------------------
// query.ground_height

#[test]
fn ground_height_on_flat_and_noise_terrain_and_without_ground() {
    let mut s = flat();
    let r = s
        .run("query.ground_height", &json!({"x": 3, "z": -4}))
        .unwrap();
    assert_eq!(r["height_m"], json!(0.0));
    assert_vec(&r["normal"], [0.0, 1.0, 0.0]);
    assert_eq!(num(&r["slope_deg"]), 0.0);
    assert_eq!((r["x"].clone(), r["z"].clone()), (json!(3.0), json!(-4.0)));

    let none = json!({"x": 500.0, "z": 0.0, "height_m": null, "normal": null, "slope_deg": null,
                      "surface": null, "water_level_m": null, "water_depth_m": null,
                      "water_flow_mps": null, "rut_depth_m": null, "runoff_depth_m": null,
                      "runoff_wetness": null, "material": null});
    assert_eq!(
        s.run("query.ground_height", &json!({"x": 500, "z": 0}))
            .unwrap(),
        none
    );
    assert_eq!(
        empty()
            .run("query.ground_height", &json!({"x": 500, "z": 0}))
            .unwrap(),
        none
    );

    let mut s = example();
    let r = s
        .run("query.ground_height", &json!({"x": 13.3, "z": -7.1}))
        .unwrap();
    let field = s.current_heights().unwrap();
    let n = field.normal_at(13.3, -7.1).unwrap();
    assert_eq!(num(&r["height_m"]), field.height_at(13.3, -7.1).unwrap());
    assert_vec(&r["normal"], n);
    let slope = rad_to_deg(n[1].pacos());
    assert!((num(&r["slope_deg"]) - slope).abs() < 1e-9, "{r}");
    assert!(num(&r["slope_deg"]) > 0.0);
    refuse(&mut s, "query.ground_height", json!({"x": 1}), &["`z`"]);
}

// ---------------------------------------------------------------------------------------------
// entity.get

#[test]
fn entity_get_while_editing() {
    let mut s = example();
    let r = s.run("entity.get", &json!({"id": "crate"})).unwrap();
    assert_eq!(r["id"], json!(1));
    assert_eq!(r["name"], json!("Crate"));
    assert_eq!(r["position"], json!([-6.0, 0.0, 4.0]));
    assert_eq!(r["rotation_y_deg"], json!(0.0));
    assert_eq!(r["scale"], json!(1.0));
    assert_eq!(r["components"][0]["type"], json!("shape"));
    let g = s.current_heights().unwrap().height_at(-6.0, 4.0).unwrap();
    assert_eq!(num(&r["ground_height_m"]), g);
    assert!(close(num(&r["height_above_ground_m"]), -g));
    assert_eq!(r["body"], json!(null));
    assert_eq!(r["input"], json!(null));

    // Without ground beneath: nulls.
    s.run("entity.set", &json!({"id": 1, "position": [900, 0, 0]}))
        .unwrap();
    let r = s.run("entity.get", &json!({"id": 1})).unwrap();
    assert_eq!(r["ground_height_m"], json!(null));
    assert_eq!(r["height_above_ground_m"], json!(null));

    refuse(&mut s, "entity.get", json!({"id": 99}), &["99"]);
    refuse(&mut s, "entity.get", json!({}), &["`id`"]);
}

#[test]
fn entity_get_while_playing_shows_body_and_input() {
    let mut s = playing();
    let r = s.run("entity.get", &json!({"id": "Scout"})).unwrap();
    assert_eq!(r["body"]["grounded"], json!(false));
    assert_eq!(r["body"]["velocity"], json!([0.0, 0.0, 0.0]));
    // No input record yet.
    assert_eq!(r["input"], json!(null));
    s.run("sim.input", &json!({"entity": "Scout", "forward": 1}))
        .unwrap();
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    let r = s.run("entity.get", &json!({"id": "Scout"})).unwrap();
    assert_eq!(r["body"]["grounded"], json!(true), "{r}");
    assert_eq!(r["input"]["forward"], json!(1.0));
    let v = &r["body"]["velocity"];
    assert!(num(&v[2]) < -1.0, "walking north: {r}");
    // The running world, not the document.
    let z = num(&r["position"][2]);
    assert!(z < -0.5, "{r}");
    assert!(close(num(&r["height_above_ground_m"]), 0.0), "{r}");
    // A non-character has neither.
    let r = s.run("entity.get", &json!({"id": "Crate"})).unwrap();
    assert_eq!(
        (r["body"].clone(), r["input"].clone()),
        (json!(null), json!(null))
    );
}

// ---------------------------------------------------------------------------------------------
// entity.find

/// Red box (1) at the origin, Blue box (2) at x 10, Oak (3) at (3, 4), red tree (4) at x -1,
/// Scout (5), a character, at (0, -2).
fn town() -> Session {
    let mut s = flat();
    let shape = json!([{"type": "shape", "kind": "box"}]);
    let plant = json!([{"type": "plant", "species": "quercus-robur"}]);
    for (name, at, components) in [
        ("Red box", [0, 0], &shape),
        ("Blue box", [10, 0], &shape),
        ("Oak", [3, 4], &plant),
        ("red tree", [-1, 0], &plant),
        ("Scout", [0, -2], &json!([{"type": "character"}])),
    ] {
        s.run(
            "entity.add",
            &json!({"name": name, "at": at, "components": components}),
        )
        .unwrap();
    }
    s
}

fn ids(r: &Value) -> Vec<u64> {
    r["entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_u64().unwrap())
        .collect()
}

#[test]
fn entity_find_by_each_filter_and_combined() {
    let mut s = town();
    let all = s.run("entity.find", &json!({})).unwrap();
    assert_eq!(all["total"], json!(5));
    assert_eq!(ids(&all), [1, 2, 3, 4, 5]);
    assert_eq!(all["entities"][0]["name"], json!("Red box"));
    assert_eq!(all["entities"][0]["components"], json!(["shape"]));
    assert_eq!(all["entities"][0]["position"], json!([0.0, 0.0, 0.0]));
    assert!(all["entities"][0].get("distance_m").is_none());

    let r = s.run("entity.find", &json!({"name": "RED"})).unwrap();
    assert_eq!(ids(&r), [1, 4]);
    let r = s
        .run("entity.find", &json!({"component": "plant"}))
        .unwrap();
    assert_eq!(ids(&r), [3, 4]);
    let r = s
        .run("entity.find", &json!({"near": [0, 0], "radius_m": 5}))
        .unwrap();
    // By distance: Red box 0, red tree 1, Scout 2, Oak 5 (the radius is inclusive).
    assert_eq!(ids(&r), [1, 4, 5, 3]);
    let d: Vec<f64> = r["entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| num(&e["distance_m"]))
        .collect();
    assert_eq!(d, [0.0, 1.0, 2.0, 5.0]);
    let r = s
        .run(
            "entity.find",
            &json!({"name": "red", "component": "plant", "near": [0, 0], "radius_m": 2}),
        )
        .unwrap();
    assert_eq!(ids(&r), [4]);
    assert_eq!(r["total"], json!(1));
    let r = s.run("entity.find", &json!({"name": "nobody"})).unwrap();
    assert_eq!(r, json!({"total": 0, "entities": []}));
}

#[test]
fn entity_find_orders_by_distance_then_id_and_limits() {
    let mut s = town();
    // Red box and Blue box are both 5 m from (5, 0): the lower id first.
    let r = s.run("entity.find", &json!({"near": [5, 0]})).unwrap();
    assert_eq!(ids(&r)[..2], [3, 1]);
    let r = s
        .run(
            "entity.find",
            &json!({"near": [5, 0], "component": "shape"}),
        )
        .unwrap();
    assert_eq!(ids(&r), [1, 2]);
    let r = s.run("entity.find", &json!({"limit": 2})).unwrap();
    assert_eq!(r["total"], json!(5));
    assert_eq!(ids(&r), [1, 2]);
    refuse(&mut s, "entity.find", json!({"radius_m": 3}), &["`near`"]);
    refuse(
        &mut s,
        "entity.find",
        json!({"limit": 0}),
        &["`limit`", "1000"],
    );
    refuse(&mut s, "entity.find", json!({"limit": 1001}), &["`limit`"]);
    refuse(
        &mut s,
        "entity.find",
        json!({"near": [0, 0], "radius_m": -1}),
        &["`radius_m`"],
    );
    refuse(
        &mut s,
        "entity.find",
        json!({"component": "tree"}),
        &["`component`"],
    );
}

#[test]
fn entity_find_reads_the_running_world() {
    let mut s = playing();
    s.run("entity.add", &json!({"name": "Live", "at": [1, 1]}))
        .unwrap();
    let r = s.run("entity.find", &json!({"name": "live"})).unwrap();
    assert_eq!(r["total"], json!(1));
}

// ---------------------------------------------------------------------------------------------
// species.list and component.list

#[test]
fn species_list_filters() {
    let mut s = example();
    let all = s.run("species.list", &json!({"limit": 1000})).unwrap();
    let total = all["total"].as_u64().unwrap();
    assert!(total > 10);
    assert_eq!(all["species"].as_array().unwrap().len() as u64, total);
    let oak = all["species"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == json!("quercus-robur"))
        .unwrap();
    for key in [
        "common_name",
        "botanical_name",
        "category",
        "mature_height_m",
        "mature_width_m",
        "evergreen",
    ] {
        assert!(oak.get(key).is_some(), "{key}");
    }

    for filter in ["QUERCUS-rob", "pedunculate OAK", "quercus robur"] {
        let r = s.run("species.list", &json!({"filter": filter})).unwrap();
        assert!(
            r["species"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["id"] == json!("quercus-robur")),
            "{filter}: {r}"
        );
    }
    let r = s.run("species.list", &json!({"category": "tree"})).unwrap();
    assert!(r["total"].as_u64().unwrap() >= 1);
    assert!(
        r["species"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["category"] == json!("tree"))
    );
    let r = s.run("species.list", &json!({"limit": 1})).unwrap();
    assert_eq!(r["total"].as_u64().unwrap(), total);
    assert_eq!(r["species"].as_array().unwrap().len(), 1);
    let r = s
        .run("species.list", &json!({"filter": "no such plant"}))
        .unwrap();
    assert_eq!(r, json!({"total": 0, "species": []}));
    refuse(
        &mut s,
        "species.list",
        json!({"category": "cactus"}),
        &["`category`"],
    );
    refuse(&mut s, "species.list", json!({"limit": 0}), &["`limit`"]);
}

#[test]
fn component_list_describes_every_component_and_its_examples_parse() {
    let mut s = example();
    // The collision example names layers and the sprite and tilemap examples name sheets: the
    // document gets them (not a command's doing).
    let mut world = s.document().clone();
    world.physics = Some(gamecraft_world::Layers::of(&["props", "fx"]));
    for name in ["hero", "town"] {
        world.sheets.insert(
            name.into(),
            Sheet::new(format!("sprites/{name}.png"), [4, 2]),
        );
    }
    s.replace_document(world);
    let r = s.run("component.list", &json!({})).unwrap();
    let list = r["components"].as_array().unwrap();
    let types: Vec<&str> = list.iter().map(|c| c["type"].as_str().unwrap()).collect();
    assert_eq!(
        types,
        [
            "shape",
            "plant",
            "character",
            "zone",
            "interactable",
            "light",
            "tags",
            "launcher",
            "weapons",
            "health",
            "behaviour",
            "model",
            "road",
            "water",
            "camera",
            "cable",
            "nav_link",
            "decal",
            "material",
            "hit_zones",
            "plates",
            "body",
            "audio_zone",
            "item",
            "magazine",
            "container",
            "collision",
            "treatment",
            "team",
            "joint",
            "vehicle",
            "door",
            "glow",
            "effect",
            "task",
            "worker",
            "sprite",
            "tilemap",
            "load",
            "runoff_source",
            "breakable",
            "tool",
            "actuator_sound"
        ]
    );
    for c in list {
        assert!(!c["summary"].as_str().unwrap().is_empty());
        for f in c["fields"].as_array().unwrap() {
            for key in ["name", "type", "unit", "default", "doc"] {
                assert!(f.get(key).is_some(), "{c}: {key}");
            }
            assert!(!f["doc"].as_str().unwrap().is_empty());
        }
        // The example is a component entity.add accepts. A `body` goes on an entity with a
        // shape: that shape is what the physics moves; a door's panel is its solid box.
        let mut example = c["example"].clone();
        assert_eq!(example["type"], c["type"]);
        if example["type"] == "door" {
            // Its example names a key: an item of the world, which gets one first.
            s.run(
                "entity.add",
                &json!({"name": "Brass key", "position": [0, 0, 0], "components": [
                    {"type": "item"}]}),
            )
            .unwrap();
            let id = s.current_world().find("Brass key").unwrap().0;
            example["key"] = json!(id);
        }
        if example["type"] == "character" {
            // Its example seats the character in a vehicle: one with a driver's seat, which
            // gets one first.
            s.run(
                "entity.add",
                &json!({"name": "Car", "position": [0, 0, 0], "components": [
                    {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]},
                    {"type": "body"},
                    {"type": "vehicle", "wheels": [
                        {"position": [-0.8, 0.0, -1.3], "steer": true},
                        {"position": [0.8, 0.0, -1.3], "steer": true},
                        {"position": [-0.8, 0.0, 1.3], "drive": true},
                        {"position": [0.8, 0.0, 1.3], "drive": true}
                    ], "seats": [{"id": "driver", "role": "driver", "position": [-0.4, 0.1, -0.5], "exit": [-1.6, 0.0, -0.5]}]}
                ]}),
            )
            .unwrap();
            let id = s.current_world().find("Car").unwrap().0;
            example["seated"] = json!({"vehicle": id, "seat": "driver"});
            // Its example has the character drag a body that is down: a character, which
            // gets one first (a body is dragged by one character, and not by itself).
            s.run(
                "entity.add",
                &json!({"name": "Casualty", "position": [0, 0, -1.2], "components": [
                    {"type": "character"}, {"type": "health", "current": 0}]}),
            )
            .unwrap();
            let id = s.current_world().find("Casualty").unwrap().0;
            example["dragging"] = json!(id);
        }
        if example["type"] == "actuator_sound" {
            // The sound of an actuator stands beside a joint that has one, on a body.
            let mut with = gamecraft_engine::Session::new(gamecraft_engine::example_world());
            let components = vec![
                json!({"type": "shape", "kind": "box"}),
                json!({"type": "body"}),
                json!({"type": "joint", "kind": "revolute", "axis": [0, 0, 1], "actuator": {"speed_dps": 30, "max_torque_nm": 6000}}),
                example,
            ];
            with.run(
                "entity.add",
                &json!({"position": [0, 0, 0], "components": components}),
            )
            .unwrap_or_else(|e| panic!("{c}: {e}"));
            continue;
        }
        if example["type"] == "worker" {
            // A worker is a character that does tasks.
            let mut with = gamecraft_engine::Session::new(gamecraft_engine::example_world());
            let components = vec![json!({"type": "character"}), example];
            with.run(
                "entity.add",
                &json!({"position": [0, 0, 0], "components": components}),
            )
            .unwrap_or_else(|e| panic!("{c}: {e}"));
            continue;
        }
        if matches!(
            example["type"].as_str(),
            Some("material" | "plates" | "hit_zones")
        ) {
            // It names a material the example world does not have: ones that do.
            let mut world = gamecraft_engine::example_world();
            for name in ["concrete_block", "sheet_steel"] {
                world.materials.insert(
                    name.to_string(),
                    gamecraft_world::Material {
                        spall: None,
                        effect: None,
                        resistance_mpa: 5400.0,
                        hard: true,
                        ricochet_deg: 20.0,
                        deflect_mrad_per_m: 100.0,
                        density_kg_m3: None,
                        wear: None,
                    },
                );
            }
            let mut with = gamecraft_engine::Session::new(world);
            // Zones and plates belong to a character.
            let components = vec![json!({"type": "character"}), example];
            with.run(
                "entity.add",
                &json!({"position": [0, 0, 0], "components": components}),
            )
            .unwrap_or_else(|e| panic!("{c}: {e}"));
            continue;
        }
        let mut components = Vec::new();
        // A body, a joint, a vehicle, a door, a breakable or a tool needs the entity's shape.
        if matches!(
            c["type"].as_str(),
            Some("body" | "joint" | "vehicle" | "door" | "breakable" | "tool")
        ) {
            components.push(json!({"type": "shape", "kind": "box"}));
            if matches!(c["type"].as_str(), Some("joint" | "vehicle" | "tool")) {
                // A joint, a vehicle or a tool needs the entity's body.
                components.push(json!({"type": "body"}));
            }
        }
        components.push(example);
        s.run(
            "entity.add",
            &json!({"position": [0, 0, 0], "components": components}),
        )
        .unwrap_or_else(|e| panic!("{c}: {e}"));
    }
    let field = |kind: usize, name: &str| -> Value {
        list[kind]["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["name"] == json!(name))
            .unwrap_or_else(|| panic!("{name}"))
            .clone()
    };
    assert_eq!(field(0, "size")["default"], json!([1.0, 1.0, 1.0]));
    assert_eq!(field(0, "solid")["default"], json!(true));
    assert_eq!(field(0, "kind")["default"], json!(null));
    assert_eq!(field(1, "growth")["default"], json!(1.0));
    assert_eq!(field(1, "leaf_density_per_m")["default"], json!(null));
    assert_eq!(field(1, "leaf_density_per_m")["unit"], json!("1/m"));
    assert_eq!(field(1, "seed")["default"], json!(0));
    assert_eq!(field(2, "height_m")["default"], json!(1.8));
    assert_eq!(field(2, "height_m")["unit"], json!("m"));
    assert_eq!(field(2, "max_slope_deg")["default"], json!(45.0));
}
