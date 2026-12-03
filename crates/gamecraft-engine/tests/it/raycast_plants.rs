//! A raycast and a line of sight can hit plants (`plants: true`, opt-in): a tree's, a
//! conifer's or a palm's trunk as its species gives it, any other plant as the cylinder around
//! its whole size, both sized by the plant's growth and the entity's scale. Without the flag a
//! ray passes through plants, as it always did.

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
use gamecraft_world::{Terrain, TerrainSource, World};
use serde_json::{Value, json};

/// A session of a flat terrain at height 0, 200 m square, 1 m cells, without entities.
fn flat() -> Session {
    let mut w = World::new("Flat", 1);
    w.terrain = Some(Terrain {
        size_m: 200.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    Session::new(w)
}

/// Adds a plant of `species`, grown to `growth` and scaled by `scale`, at `position`.
fn add_plant(
    s: &mut Session,
    name: &str,
    position: [f64; 3],
    species: &str,
    growth: f64,
    scale: f64,
) -> u64 {
    s.run(
        "entity.add",
        &json!({
            "name": name,
            "position": position,
            "scale": scale,
            "components": [{"type": "plant", "species": species, "growth": growth}],
        }),
    )
    .unwrap()["id"]
        .as_u64()
        .unwrap()
}

fn num(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("{v} is not a number"))
}

// The species' numbers are f32 in the library (a trunk of "0.4 m" is 0.4000000059…), so a hit
// is right to a micrometre, not to the last bit.
fn assert_vec(v: &Value, want: [f64; 3]) {
    let got: Vec<f64> = v.as_array().unwrap().iter().map(num).collect();
    assert!(
        got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-6),
        "{got:?} is not {want:?}"
    );
}

/// `query.raycast` west from `x` at `height`, as far as `max_m`; `plants` left out when
/// `None`.
fn ray_west(s: &mut Session, x: f64, height: f64, max_m: f64, plants: Option<bool>) -> Value {
    let mut p = json!({"origin": [x, height, 0.0], "direction": [-1.0, 0.0, 0.0], "max_m": max_m});
    if let Some(plants) = plants {
        p["plants"] = json!(plants);
    }
    s.run("query.raycast", &p).unwrap()
}

/// What a hit on a plant looks like: the entity, the distance, the point at `x` on the ray's
/// height with the normal towards the ray, and the cylinder the plant was hit as.
#[allow(clippy::too_many_arguments)]
fn assert_plant_hit(
    r: &Value,
    id: u64,
    name: &str,
    species: &str,
    x: f64,
    height: f64,
    distance: f64,
    cylinder: &str,
) {
    assert_eq!(r["hit"], json!(true), "{r}");
    assert_eq!(r["kind"], json!("entity"), "{r}");
    assert_eq!(r["entity"], json!(id), "{r}");
    assert_eq!(r["name"], json!(name), "{r}");
    assert!((num(&r["distance_m"]) - distance).abs() < 1e-6, "{r}");
    assert_vec(&r["point"], [x, height, 0.0]);
    assert_vec(&r["normal"], [1.0, 0.0, 0.0]);
    assert_eq!(
        r["plant"],
        json!({"species": species, "cylinder": cylinder}),
        "{r}"
    );
}

#[test]
fn a_ray_through_a_palm_hits_its_trunk_with_plants_and_passes_without() {
    let mut s = flat();
    // The Canary Island date palm: 10 m tall; its trunk 0.4 m wide, up to 7.15 m (the crown
    // above it is leaves, which a ray does not hit).
    let palm = add_plant(
        &mut s,
        "Palm",
        [0.0, 0.0, 0.0],
        "phoenix-canariensis",
        1.0,
        1.0,
    );
    // Without the flag the ray passes through the palm, as it always did.
    for plants in [None, Some(false)] {
        let r = ray_west(&mut s, 5.0, 2.0, 20.0, plants);
        assert_eq!(r, json!({"hit": false}), "plants {plants:?}: {r}");
    }
    // With it, the trunk is hit at its radius.
    let r = ray_west(&mut s, 5.0, 2.0, 20.0, Some(true));
    assert_plant_hit(
        &r,
        palm,
        "Palm",
        "phoenix-canariensis",
        0.4,
        2.0,
        4.6,
        "trunk",
    );
    // Above the trunk, in the crown: nothing.
    let r = ray_west(&mut s, 5.0, 7.5, 20.0, Some(true));
    assert_eq!(r, json!({"hit": false}), "{r}");
    // A ray from the other side, and one from inside the trunk (blocked where it starts).
    let r = s
        .run(
            "query.raycast",
            &json!({"origin": [-5.0, 2.0, 0.0], "direction": [1.0, 0.0, 0.0], "plants": true}),
        )
        .unwrap();
    assert!((num(&r["distance_m"]) - 4.6).abs() < 1e-6, "{r}");
    assert_vec(&r["normal"], [-1.0, 0.0, 0.0]);
    let r = s
        .run(
            "query.raycast",
            &json!({"origin": [0.1, 2.0, 0.0], "direction": [1.0, 0.0, 0.0], "plants": true}),
        )
        .unwrap();
    assert_eq!(r["hit"], json!(true), "{r}");
    assert_eq!(num(&r["distance_m"]), 0.0, "{r}");
    // Beyond max_m: nothing.
    let r = ray_west(&mut s, 5.0, 2.0, 4.0, Some(true));
    assert_eq!(r, json!({"hit": false}), "{r}");
    // The flag is a boolean.
    for bad in [json!("yes"), json!(1), json!([true])] {
        let mut p = json!({"origin": [5.0, 2.0, 0.0], "direction": [-1.0, 0.0, 0.0]});
        p["plants"] = bad;
        refuse(&mut s, "query.raycast", p, &["`plants`"]);
    }
    let mut p = json!({"from": [5.0, 2.0, 0.0], "to": [-5.0, 2.0, 0.0]});
    p["plants"] = json!("yes");
    refuse(&mut s, "query.line_of_sight", p, &["`plants`"]);
}

#[test]
fn a_tree_s_trunk_and_a_shrub_s_whole_size_by_growth_and_scale() {
    let mut s = flat();
    // The oak: 22 m; its trunk 0.032 of the height wide (0.704 m) up to the crown base, 0.14
    // of the height (3.08 m).
    let oak = add_plant(&mut s, "Oak", [30.0, 0.0, 0.0], "quercus-robur", 1.0, 1.0);
    let r = ray_west(&mut s, 35.0, 2.0, 20.0, Some(true));
    assert_plant_hit(
        &r,
        oak,
        "Oak",
        "quercus-robur",
        30.704,
        2.0,
        5.0 - 0.704,
        "trunk",
    );
    let r = ray_west(&mut s, 35.0, 4.0, 20.0, Some(true));
    assert_eq!(r, json!({"hit": false}), "{r}");
    // A shrub of several stems has no trunk to name: the cylinder around it, as wide as the
    // plant (1.5 m) and as tall.
    let boxwood = add_plant(
        &mut s,
        "Box",
        [60.0, 0.0, 0.0],
        "buxus-sempervirens",
        1.0,
        1.0,
    );
    let r = ray_west(&mut s, 64.0, 0.5, 20.0, Some(true));
    assert_plant_hit(
        &r,
        boxwood,
        "Box",
        "buxus-sempervirens",
        60.75,
        0.5,
        4.0 - 0.75,
        "bounding cylinder",
    );
    let r = ray_west(&mut s, 64.0, 1.6, 20.0, Some(true));
    assert_eq!(r, json!({"hit": false}), "{r}");
    // Half grown: half the size.
    add_plant(
        &mut s,
        "Young palm",
        [90.0, 0.0, 0.0],
        "phoenix-canariensis",
        0.5,
        1.0,
    );
    let r = ray_west(&mut s, 95.0, 2.0, 20.0, Some(true));
    assert!((num(&r["distance_m"]) - 4.8).abs() < 1e-6, "{r}");
    let r = ray_west(&mut s, 95.0, 4.0, 20.0, Some(true));
    assert_eq!(r, json!({"hit": false}), "{r}");
    // Scaled twice: twice the size.
    add_plant(
        &mut s,
        "Big palm",
        [120.0, 0.0, 0.0],
        "phoenix-canariensis",
        1.0,
        2.0,
    );
    let r = ray_west(&mut s, 125.0, 2.0, 20.0, Some(true));
    assert!((num(&r["distance_m"]) - 4.2).abs() < 1e-6, "{r}");
    let r = ray_west(&mut s, 125.0, 10.0, 20.0, Some(true));
    assert!((num(&r["distance_m"]) - 4.2).abs() < 1e-6, "{r}");
    // The nearest of a plant and a shape wins by distance, as between shapes.
    let wall = s
        .run(
            "entity.add",
            &json!({"name": "Wall", "position": [32.0, 0.0, 0.0], "components": [
                {"type": "shape", "kind": "box", "size": [1.0, 4.0, 10.0]}
            ]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    let r = ray_west(&mut s, 35.0, 2.0, 20.0, Some(true));
    assert_eq!(r["entity"], json!(wall), "{r}");
    assert!((num(&r["distance_m"]) - 2.5).abs() < 1e-6, "{r}");
    assert!(r.get("plant").is_none(), "{r}");
}

#[test]
fn a_line_of_sight_is_blocked_by_a_palm_only_with_plants() {
    let mut s = flat();
    let palm = add_plant(
        &mut s,
        "Palm",
        [0.0, 0.0, 0.0],
        "phoenix-canariensis",
        1.0,
        1.0,
    );
    let sight = |s: &mut Session, plants: Option<bool>| {
        let mut p = json!({"from": [5.0, 2.0, 0.0], "to": [-5.0, 2.0, 0.0]});
        if let Some(plants) = plants {
            p["plants"] = json!(plants);
        }
        s.run("query.line_of_sight", &p).unwrap()
    };
    let r = sight(&mut s, None);
    assert_eq!(r["clear"], json!(true), "{r}");
    assert!(r["blocked_by"].is_null(), "{r}");
    let r = sight(&mut s, Some(false));
    assert_eq!(r["clear"], json!(true), "{r}");
    let r = sight(&mut s, Some(true));
    assert_eq!(r["clear"], json!(false), "{r}");
    assert_eq!(r["blocked_by"]["kind"], json!("entity"), "{r}");
    assert_eq!(r["blocked_by"]["entity"], json!(palm), "{r}");
    assert_eq!(r["blocked_by"]["name"], json!("Palm"), "{r}");
    assert!(
        (num(&r["blocked_by"]["distance_m"]) - 4.6).abs() < 1e-6,
        "{r}"
    );
    assert_eq!(
        r["blocked_by"]["plant"],
        json!({"species": "phoenix-canariensis", "cylinder": "trunk"}),
        "{r}"
    );
    // A line above the trunk is clear.
    let r = s
        .run(
            "query.line_of_sight",
            &json!({"from": [5.0, 9.0, 0.0], "to": [-5.0, 9.0, 0.0], "plants": true}),
        )
        .unwrap();
    assert_eq!(r["clear"], json!(true), "{r}");
}
