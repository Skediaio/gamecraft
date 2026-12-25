//! `entity.scatter`: copies of a template placed on the ground, deterministically.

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
use gamecraft_engine::{EXAMPLE_SPECIES, Session};
use gamecraft_math::{DQuat, DVec3, Orientation, Portable, deg_to_rad, rad_to_deg};
use gamecraft_world::{Entity, EntityId, World};
use serde_json::{Value, json};

fn oak_template() -> Value {
    json!([{"type": "plant", "species": EXAMPLE_SPECIES, "seed": 5, "growth": 0.7}])
}

fn scatter(s: &mut Session, params: Value) -> Value {
    s.run("entity.scatter", &params).unwrap()
}

/// The entities the scatter result names, in id order.
fn placed<'a>(s: &'a Session, r: &Value) -> Vec<&'a Entity> {
    if r["placed"] == json!(0) {
        return Vec::new();
    }
    let (first, last) = (
        r["first_id"].as_u64().unwrap(),
        r["last_id"].as_u64().unwrap(),
    );
    s.current_world()
        .entities()
        .filter(|e| (first..=last).contains(&e.id.0))
        .collect()
}

/// The turn about +Y of each entity, in order.
fn turns(es: &[&Entity]) -> Vec<f64> {
    es.iter().map(|e| e.rotation_y_deg).collect()
}

/// The tangent of the slope of the test plane: it descends 20 degrees towards +x.
const TAN_20: f64 = 0.363_970_234_266_202_34;

/// A session of an empty world whose ground is a plane descending 20 degrees towards +x
/// (east): a control grid with a node on every 2 m sample of a 64 m terrain.
fn plane() -> Session {
    let mut s = Session::new(World::new("slope", 0));
    let heights: Vec<f64> = (0..33 * 33)
        .map(|i| -(f64::from((i % 33) as u32) - 16.0) * 2.0 * TAN_20)
        .collect();
    s.run(
        "terrain.set",
        &json!({"kind": "grid", "size_m": 64, "cell_m": 2, "cols": 33, "rows": 33,
                "heights": heights}),
    )
    .unwrap();
    s
}

/// A session of an empty world on flat ground.
fn flat() -> Session {
    let mut s = Session::new(World::new("flat", 0));
    s.run(
        "terrain.set",
        &json!({"kind": "flat", "size_m": 128, "cell_m": 2}),
    )
    .unwrap();
    s
}

fn stone() -> Value {
    json!([{"type": "shape", "kind": "box", "size": [0.5, 0.4, 0.6], "color": [0.4, 0.35, 0.3]}])
}

/// The up axis (+Y) of an entity, in world axes.
fn up_of(e: &Entity) -> [f64; 3] {
    e.orientation().turn([0.0, 1.0, 0.0])
}

/// The angle between two unit vectors, degrees.
fn angle_between(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    rad_to_deg(dot.clamp(-1.0, 1.0).pacos())
}

/// Whether every coordinate of `a` is within `tolerance` of `b`.
fn near(a: [f64; 3], b: [f64; 3], tolerance: f64) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tolerance)
}

/// A turn in degrees as the shortest way round: -180 to 180.
fn turn_difference(a: f64, b: f64) -> f64 {
    (a - b + 180.0).rem_euclid(360.0) - 180.0
}

/// The slope of the ground under `x`, `z` in degrees, from its unit normal.
fn slope_of(n: [f64; 3]) -> f64 {
    rad_to_deg((n[0] * n[0] + n[2] * n[2]).sqrt().patan2(n[1]))
}

/// The up axis of a copy that leans `lean_deg` straight downhill of the ground with unit
/// normal `n`: in the vertical plane through the normal.
fn leaning_up(n: [f64; 3], lean_deg: f64) -> [f64; 3] {
    let horizontal = (n[0] * n[0] + n[2] * n[2]).sqrt();
    let (s, c) = deg_to_rad(lean_deg).psin_cos();
    [s * n[0] / horizontal, c, s * n[2] / horizontal]
}

#[test]
fn the_same_parameters_give_the_same_entities() {
    let params = json!({
        "count": 40, "components": oak_template(), "name": "Oak",
        "min_distance_m": 3, "scale_range": [0.5, 1.5], "max_slope_deg": 20
    });
    let mut a = example();
    let mut b = example();
    let ra = scatter(&mut a, params.clone());
    let rb = scatter(&mut b, params.clone());
    assert_eq!(ra, rb);
    assert_eq!(a.document(), b.document());
    assert_eq!(ra["requested"], json!(40));
    assert_eq!(ra["placed"], json!(40), "{ra}");
    assert_eq!(ra["first_id"], json!(4));
    assert_eq!(ra["last_id"], json!(43));

    // Another seed gives another layout; the default seed is the world's.
    let mut c = example();
    let mut with_seed = params.clone();
    with_seed["seed"] = json!(8);
    scatter(&mut c, with_seed);
    assert_ne!(c.document(), a.document());
    let mut d = example();
    let mut world_seed = params;
    world_seed["seed"] = json!(7);
    scatter(&mut d, world_seed);
    assert_eq!(d.document(), a.document());
}

#[test]
fn names_scale_rotation_and_seeds() {
    let mut s = example();
    let r = scatter(
        &mut s,
        json!({"count": 30, "components": oak_template(), "name": "Oak", "scale_range": [0.5, 1.5]}),
    );
    let es = placed(&s, &r);
    assert_eq!(es.len(), 30);
    for (i, e) in es.iter().enumerate() {
        assert_eq!(e.name, format!("Oak {}", i + 1));
        assert!((0.5..=1.5).contains(&e.scale.x), "{:?}", e.scale);
        assert!((0.0..360.0).contains(&e.rotation_y_deg));
        let p = e.plant().unwrap();
        assert_eq!((p.species.as_str(), p.growth), (EXAMPLE_SPECIES, 0.7));
    }
    let mut seeds: Vec<u64> = es.iter().map(|e| e.plant().unwrap().seed).collect();
    seeds.sort_unstable();
    seeds.dedup();
    assert!(seeds.len() > 25, "plant seeds vary: {seeds:?}");
    assert!(es.iter().any(|e| e.rotation_y_deg != es[0].rotation_y_deg));

    // Defaults: no name, scale 1, no random rotation, the template's seed.
    let mut s = example();
    let r = scatter(
        &mut s,
        json!({"count": 10, "components": oak_template(), "random_rotation": false, "vary_seed": false}),
    );
    for e in placed(&s, &r) {
        assert_eq!(e.name, "");
        assert_eq!(
            (e.scale, e.rotation_y_deg),
            (gamecraft_world::Scale::ONE, 0.0)
        );
        assert_eq!(e.plant().unwrap().seed, 5);
    }
}

#[test]
fn copies_stand_on_the_ground_inside_the_area() {
    let mut s = example();
    let r = scatter(
        &mut s,
        json!({"count": 50, "components": [{"type": "shape", "kind": "box"}], "center": [10, -20], "radius_m": 15}),
    );
    assert_eq!(r["placed"], json!(50));
    let field = s.current_heights().unwrap();
    for e in placed(&s, &r) {
        let [x, y, z] = e.position;
        let d = ((x - 10.0) * (x - 10.0) + (z + 20.0) * (z + 20.0)).sqrt();
        assert!(d <= 15.0 + 1e-9, "{d}");
        assert_eq!(y, field.height_at(x, z).unwrap());
    }

    // The whole terrain when no area is given: within 64 m of the origin on both axes, and
    // spread over it.
    let mut s = example();
    let r = scatter(
        &mut s,
        json!({"count": 200, "components": [{"type": "shape", "kind": "box"}]}),
    );
    let es = placed(&s, &r);
    assert!(
        es.iter()
            .all(|e| e.position[0].abs() <= 64.0 && e.position[2].abs() <= 64.0)
    );
    assert!(es.iter().any(|e| e.position[0] > 40.0) && es.iter().any(|e| e.position[0] < -40.0));
    assert!(es.iter().any(|e| e.position[2] > 40.0) && es.iter().any(|e| e.position[2] < -40.0));
}

#[test]
fn min_distance_and_max_slope_are_respected() {
    let mut s = example();
    let r = scatter(
        &mut s,
        json!({"count": 300, "components": oak_template(), "min_distance_m": 6, "max_slope_deg": 8}),
    );
    let placed_n = r["placed"].as_u64().unwrap();
    assert!(placed_n > 20, "{r}");
    let es = placed(&s, &r);
    assert_eq!(es.len() as u64, placed_n);
    for (i, a) in es.iter().enumerate() {
        for b in &es[i + 1..] {
            let (dx, dz) = (a.position[0] - b.position[0], a.position[2] - b.position[2]);
            let d = (dx * dx + dz * dz).sqrt();
            assert!(d >= 6.0, "{} and {} are {d} m apart", a.id, b.id);
        }
    }
    let positions: Vec<[f64; 3]> = es.iter().map(|e| e.position).collect();
    for [x, _, z] in positions {
        let g = s
            .run("query.ground_height", &json!({"x": x, "z": z}))
            .unwrap();
        let slope = g["slope_deg"].as_f64().unwrap();
        assert!(slope <= 8.0 + 1e-9, "slope {slope} at {x}, {z}");
    }

    // The example valley is steeper than 1 degree nearly everywhere: few or none fit, and the
    // command still ends.
    let mut s = example();
    let r = scatter(
        &mut s,
        json!({"count": 5000, "components": oak_template(), "max_slope_deg": 0.01}),
    );
    assert!(r["placed"].as_u64().unwrap() < 5000);
    // More than fit: bounded tries.
    let mut s = example();
    let r = scatter(
        &mut s,
        json!({"count": 5000, "components": oak_template(), "min_distance_m": 10}),
    );
    let n = r["placed"].as_u64().unwrap();
    assert!(n > 50 && n < 400, "{r}");
}

#[test]
fn one_undo_step_removes_all_of_it() {
    let mut s = example();
    let before = s.document().clone();
    let r = scatter(&mut s, json!({"count": 25, "components": oak_template()}));
    assert_eq!(s.document().entity_count(), 28);
    assert!(
        s.document()
            .entity(EntityId(r["last_id"].as_u64().unwrap()))
            .is_some()
    );
    s.undo().unwrap();
    assert_eq!(*s.document(), before);
    assert!(!s.can_undo());
}

#[test]
fn works_on_a_running_world() {
    let mut s = playing();
    let doc = s.document().clone();
    let r = scatter(
        &mut s,
        json!({"count": 5, "components": [{"type": "character"}], "name": "Guard"}),
    );
    assert_eq!(r["placed"], json!(5));
    assert_eq!(s.current_world().entity_count(), 8);
    assert_eq!(*s.document(), doc);
    // The new characters take part in the simulation.
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(state["characters"].as_array().unwrap().len(), 6, "{state}");
}

#[test]
fn variants_bound_the_different_plants_and_move_nothing() {
    let params = json!({
        "count": 60, "components": oak_template(), "scale_range": [0.5, 1.5], "align": "slope"
    });
    let mut own = example();
    let r = scatter(&mut own, params.clone());
    let every = placed(&own, &r);
    let mut few = example();
    let mut with = params;
    with["variants"] = json!(4);
    let r = scatter(&mut few, with.clone());
    let shared = placed(&few, &r);
    assert_eq!(every.len(), shared.len());
    for (a, b) in every.iter().zip(&shared) {
        // The seed apart, a copy is the copy it was, to the bit.
        let mut b = (*b).clone();
        for c in &mut b.components {
            if let gamecraft_world::Component::Plant(p) = c {
                p.seed = a.plant().unwrap().seed;
            }
        }
        assert_eq!(**a, b);
    }
    // The four seeds from the template's 5 up, and a second wood of the same template shares
    // them.
    with["seed"] = json!(99);
    scatter(&mut few, with);
    let of_wood: Vec<u64> = few
        .document()
        .entities()
        .filter(|e| e.name.is_empty())
        .filter_map(|e| e.plant().map(|p| p.seed))
        .collect();
    assert!(of_wood.len() >= 100, "{}", of_wood.len());
    let different: std::collections::BTreeSet<u64> = of_wood.into_iter().collect();
    assert_eq!(different, (5..9).collect());
}

#[test]
fn bad_variants_are_named() {
    let mut s = example();
    let c = oak_template();
    for wrong in [json!(0), json!(257), json!(-1), json!(1.5), json!("many")] {
        refuse(
            &mut s,
            "entity.scatter",
            json!({"count": 3, "components": c, "variants": wrong}),
            &["`variants`"],
        );
    }
    refuse(
        &mut s,
        "entity.scatter",
        json!({"count": 3, "components": c, "variants": 2, "vary_seed": false}),
        &["`variants`", "`vary_seed`"],
    );
}

#[test]
fn bad_parameters_are_named() {
    let mut s = example();
    let c = oak_template();
    refuse(
        &mut s,
        "entity.scatter",
        json!({"count": 0, "components": c}),
        &["`count`", "5000"],
    );
    refuse(
        &mut s,
        "entity.scatter",
        json!({"count": 5001, "components": c}),
        &["`count`"],
    );
    refuse(
        &mut s,
        "entity.scatter",
        json!({"count": 3}),
        &["`components`"],
    );
    refuse(
        &mut s,
        "entity.scatter",
        json!({"count": 3, "components": [{"type": "shap"}]}),
        &["components[0]", "shape"],
    );
    refuse(
        &mut s,
        "entity.scatter",
        json!({"count": 3, "components": [{"type": "shape", "kind": "box"}, {"type": "shape", "kind": "box"}]}),
        &["shape"],
    );
    refuse(
        &mut s,
        "entity.scatter",
        json!({"count": 3, "components": c, "center": [0, 0]}),
        &["`radius_m`"],
    );
    refuse(
        &mut s,
        "entity.scatter",
        json!({"count": 3, "components": c, "radius_m": 5}),
        &["`center`"],
    );
    refuse(
        &mut s,
        "entity.scatter",
        json!({"count": 3, "components": c, "center": [0, 0], "radius_m": 0}),
        &["`radius_m`"],
    );
    refuse(
        &mut s,
        "entity.scatter",
        json!({"count": 3, "components": c, "min_distance_m": -1}),
        &["`min_distance_m`"],
    );
    refuse(
        &mut s,
        "entity.scatter",
        json!({"count": 3, "components": c, "max_slope_deg": 91}),
        &["`max_slope_deg`", "90"],
    );
    for range in [
        json!([2, 1]),
        json!([0, 1]),
        json!([1]),
        json!([1, "a"]),
        json!([1, 2000]),
    ] {
        refuse(
            &mut s,
            "entity.scatter",
            json!({"count": 3, "components": c, "scale_range": range}),
            &["`scale_range`"],
        );
    }
    for range in [
        json!([100, 40]),
        json!([40]),
        json!([40, "a"]),
        json!([-361, 0]),
        json!([0, 361]),
        json!(40),
    ] {
        refuse(
            &mut s,
            "entity.scatter",
            json!({"count": 3, "components": c, "rotation_range": range}),
            &["`rotation_range`"],
        );
    }
    refuse(
        &mut s,
        "entity.scatter",
        json!({"count": 3, "components": c, "align": "normal"}),
        &["`align`", "\"up\", \"slope\""],
    );
    refuse(
        &mut s,
        "entity.scatter",
        json!({"count": 3000, "components": c, "name": "n".repeat(198)}),
        &["`name`", "200"],
    );
    let mut bare = example().document().clone();
    bare.terrain = None;
    let mut s = Session::new(bare);
    refuse(
        &mut s,
        "entity.scatter",
        json!({"count": 3, "components": c}),
        &["terrain", "terrain.set"],
    );
    let mut s = Session::new(World::new("", 0));
    refuse(
        &mut s,
        "entity.scatter",
        json!({"count": 3, "components": c}),
        &["terrain"],
    );
}

#[test]
fn an_area_outside_the_terrain_places_nothing() {
    let mut s = example();
    let r = scatter(
        &mut s,
        json!({"count": 3, "components": oak_template(), "center": [1000, 1000], "radius_m": 10}),
    );
    assert_eq!(
        r,
        json!({"placed": 0, "requested": 3, "first_id": null, "last_id": null})
    );
}

#[test]
fn exclude_keeps_circles_clear() {
    let mut s = example();
    let clear = [([0.0, 0.0], 25.0), ([40.0, -30.0], 15.0)];
    let r = scatter(
        &mut s,
        json!({"count": 80, "components": oak_template(), "name": "Oak", "seed": 3,
               "exclude": [{"center": [0, 0], "radius_m": 25}, {"center": [40, -30], "radius_m": 15}]}),
    );
    let es = placed(&s, &r);
    assert_eq!(es.len(), 80, "{r}");
    for e in &es {
        for ([cx, cz], radius) in clear {
            let (dx, dz) = (e.position[0] - cx, e.position[2] - cz);
            assert!(
                (dx * dx + dz * dz).sqrt() >= radius,
                "{} at {:?} is inside the clearing at [{cx}, {cz}]",
                e.name,
                e.position
            );
        }
    }
    // Numbered from 1 within the call, every name its own.
    let names: std::collections::BTreeSet<&str> = es.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names.len(), 80);
    assert!(names.contains("Oak 1") && names.contains("Oak 80"));
    // Without `exclude` the same seed puts copies there.
    let mut t = example();
    let r = scatter(
        &mut t,
        json!({"count": 80, "components": oak_template(), "seed": 3}),
    );
    assert!(placed(&t, &r).iter().any(|e| {
        let (dx, dz) = (e.position[0], e.position[2]);
        (dx * dx + dz * dz).sqrt() < 25.0
    }));
}

#[test]
fn bad_exclusions_are_named() {
    let mut s = example();
    let c = oak_template();
    for (exclude, needle) in [
        (json!({"center": [0, 0], "radius_m": 5}), "`exclude`"),
        (json!([{"center": [0, 0]}]), "`exclude[0].radius_m`"),
        (
            json!([{"center": [0, 0], "radius_m": -1}]),
            "`exclude[0].radius_m`",
        ),
        (
            json!([{"center": [0], "radius_m": 1}]),
            "`exclude[0].center`",
        ),
        (
            json!([{"center": [0, 0], "radius_m": 1, "size": 3}]),
            "`size`",
        ),
    ] {
        refuse(
            &mut s,
            "entity.scatter",
            json!({"count": 3, "components": c, "exclude": exclude}),
            &[needle],
        );
    }
}

#[test]
fn rotation_range_is_honoured() {
    // A fan: every copy turns inside it, on both sides of its middle.
    let mut s = example();
    let r = scatter(
        &mut s,
        json!({"count": 60, "components": oak_template(), "seed": 3, "rotation_range": [40, 100]}),
    );
    assert_eq!(r["placed"], json!(60), "{r}");
    let ts = turns(&placed(&s, &r));
    assert!(ts.iter().all(|t| (40.0..=100.0).contains(t)), "{ts:?}");
    assert!(ts.iter().any(|t| *t < 70.0), "{ts:?}");
    assert!(ts.iter().any(|t| *t > 70.0), "{ts:?}");

    // One value: every copy faces that way, draw or no draw.
    let mut s = example();
    let r = scatter(
        &mut s,
        json!({"count": 20, "components": oak_template(), "rotation_range": [90, 90]}),
    );
    assert!(turns(&placed(&s, &r)).iter().all(|t| *t == 90.0));

    // Around north: negative degrees are taken into [0, 360).
    let mut s = example();
    let r = scatter(
        &mut s,
        json!({"count": 60, "components": oak_template(), "seed": 3, "rotation_range": [-30, 30]}),
    );
    assert_eq!(r["placed"], json!(60), "{r}");
    let ts = turns(&placed(&s, &r));
    assert!(ts.iter().all(|t| *t >= 330.0 || *t <= 30.0), "{ts:?}");
    assert!(ts.iter().any(|t| *t >= 330.0), "{ts:?}");
    assert!(ts.iter().any(|t| *t <= 30.0), "{ts:?}");
}

#[test]
fn a_range_needs_random_rotation() {
    let mut s = example();
    refuse(
        &mut s,
        "entity.scatter",
        json!({"count": 3, "components": oak_template(), "random_rotation": false, "rotation_range": [0, 90]}),
        &["`random_rotation`", "`rotation_range`"],
    );
}

#[test]
fn align_up_changes_nothing() {
    let mut a = example();
    let bare = scatter(
        &mut a,
        json!({"count": 20, "components": oak_template(), "seed": 3}),
    );
    let mut b = example();
    let up = scatter(
        &mut b,
        json!({"count": 20, "components": oak_template(), "seed": 3, "align": "up"}),
    );
    assert_eq!(up, bare);
    assert_eq!(b.document(), a.document());
    for e in placed(&b, &up) {
        assert_eq!((e.pitch_deg, e.roll_deg), (0.0, 0.0));
    }
}

#[test]
fn slope_lays_every_copy_flush_on_the_ground_and_spins_it_about_the_normal() {
    let call = json!({"count": 60, "components": stone(), "seed": 3});
    let mut upright = plane();
    let mut laid = plane();
    let up_run = scatter(&mut upright, call.clone());
    let mut slope_call = call.clone();
    slope_call["align"] = json!("slope");
    let slope_run = scatter(&mut laid, slope_call);
    assert_eq!(slope_run["placed"], json!(60), "{slope_run}");
    // The same copies, at the same places: only their turn differs.
    assert_eq!(slope_run, up_run);
    let field = laid.current_heights().unwrap();
    for (u, e) in placed(&upright, &up_run)
        .into_iter()
        .zip(placed(&laid, &slope_run))
    {
        assert_eq!(e.position, u.position, "the lean moves {}", e.id);
        let [x, _, z] = e.position;
        let n = field.normal_at(x, z).unwrap();
        let up = up_of(e);
        assert!(
            near(up, n, 1e-9),
            "{} leans towards {up:?}, the ground's normal is {n:?}",
            e.id
        );
        // It is the 20 degree plane, within what an f32 sample holds.
        let slope = slope_of(n);
        assert!((slope - 20.0).abs() < 1e-4, "{slope}");
        assert!(!e.orientation().is_upright());
        // The upright copy laid onto the ground: the shortest arc from +Y to the normal,
        // then its drawn yaw about the normal (as a yaw turns an upright copy about +Y).
        let normal = DVec3::new(n[0], n[1], n[2]);
        let ground = DQuat::from_rotation_arc(DVec3::Y, normal);
        let expected = DQuat::from_axis_angle(normal, deg_to_rad(u.rotation_y_deg)) * ground;
        for v in [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]] {
            let a = e.orientation().turn(v);
            let b = expected * DVec3::new(v[0], v[1], v[2]);
            assert!(
                near(a, [b.x, b.y, b.z], 1e-9),
                "{} turned {v:?}: {a:?} against {b:?}",
                e.id
            );
        }
        // In the frame of the ground there is a yaw only, and it is the drawn one.
        let relative = e
            .orientation()
            .relative_to(Orientation::of_quaternion(ground));
        assert!(
            relative.pitch_deg.abs() < 1e-9 && relative.roll_deg.abs() < 1e-9,
            "{relative:?}"
        );
        assert!(
            turn_difference(relative.yaw_deg, u.rotation_y_deg).abs() < 1e-9,
            "{relative:?} against {}",
            u.rotation_y_deg
        );
    }
    // Without a random turn every copy of the plane has the same turn (the samples are f32,
    // so the triangles lean up to 3e-5 degrees apart): the lean is the ground's, the yaw the
    // copy's.
    let mut s = plane();
    let r = scatter(
        &mut s,
        json!({"count": 40, "components": stone(), "random_rotation": false, "align": "slope"}),
    );
    assert_eq!(r["placed"], json!(40), "{r}");
    let rolls: Vec<f64> = placed(&s, &r).iter().map(|e| e.roll_deg).collect();
    let (lo, hi) = rolls
        .iter()
        .fold((f64::MAX, f64::MIN), |(lo, hi), r| (lo.min(*r), hi.max(*r)));
    assert!(hi - lo < 1e-4, "{lo} {hi}");
    assert!(
        placed(&s, &r)
            .iter()
            .all(|e| e.rotation_y_deg == 0.0 && e.pitch_deg == 0.0),
        "a copy facing north leans sideways: a roll only"
    );
    // Copies that share a triangle have the same turn to the bit.
    let mut s = plane();
    let r = scatter(
        &mut s,
        json!({"count": 60, "components": stone(), "random_rotation": false, "align": "slope",
               "center": [2, 0], "radius_m": 3}),
    );
    assert!(r["placed"].as_u64().unwrap() >= 40, "{r}");
    // The triangle a copy stands on: its cell and which half of it.
    let triangle_of = |e: &Entity| {
        let (x, z) = (e.position[0], e.position[2]);
        let (u, v) = ((x + 32.0) / 2.0, (z + 32.0) / 2.0);
        let (col, row) = (u.floor(), v.floor());
        (col as i64, row as i64, u - col >= v - row)
    };
    type Turn = (f64, f64, f64);
    let mut by_triangle: std::collections::BTreeMap<(i64, i64, bool), Vec<Turn>> =
        std::collections::BTreeMap::new();
    for e in placed(&s, &r) {
        by_triangle.entry(triangle_of(e)).or_default().push((
            e.rotation_y_deg,
            e.pitch_deg,
            e.roll_deg,
        ));
    }
    let shared: Vec<&Vec<Turn>> = by_triangle.values().filter(|t| t.len() > 1).collect();
    assert!(!shared.is_empty(), "{by_triangle:?}");
    for turns in shared {
        assert!(turns.iter().all(|t| *t == turns[0]), "{turns:?}");
    }
    // The plane's own normal, within what the f32 samples hold.
    let e = placed(&s, &r)[0];
    let k = TAN_20;
    assert!(
        near(
            up_of(e),
            [k, 1.0, 0.0].map(|v| v / (1.0 + k * k).sqrt()),
            1e-5
        ),
        "{:?}",
        up_of(e)
    );
}

#[test]
fn slope_on_flat_ground_is_upright_to_the_bit() {
    let call =
        json!({"count": 40, "components": oak_template(), "seed": 3, "scale_range": [0.5, 1.5]});
    let mut a = flat();
    let up = scatter(&mut a, call.clone());
    let mut b = flat();
    let mut slope_call = call;
    slope_call["align"] = json!("slope");
    let slope = scatter(&mut b, slope_call);
    assert_eq!(slope, up);
    assert_eq!(b.document(), a.document());
    assert_eq!(
        b.document().to_json().unwrap(),
        a.document().to_json().unwrap()
    );
    for e in placed(&b, &slope) {
        assert_eq!((e.pitch_deg, e.roll_deg), (0.0, 0.0), "{}", e.id);
        assert_eq!(up_of(e), [0.0, 1.0, 0.0]);
    }
}

#[test]
fn max_tilt_deg_caps_the_lean_downhill() {
    let mut s = plane();
    let r = scatter(
        &mut s,
        json!({"count": 80, "components": stone(), "seed": 3, "align": "slope", "max_tilt_deg": 10}),
    );
    assert_eq!(r["placed"], json!(80), "{r}");
    let field = s.current_heights().unwrap();
    for e in placed(&s, &r) {
        let [x, _, z] = e.position;
        let n = field.normal_at(x, z).unwrap();
        assert!(slope_of(n) > 19.99, "the ground is {n:?}");
        let up = up_of(e);
        assert!(
            (angle_between(up, [0.0, 1.0, 0.0]) - 10.0).abs() < 1e-9,
            "{} leans {up:?} on {n:?}",
            e.id
        );
        assert!(
            near(up, leaning_up(n, 10.0), 1e-9),
            "{} leans {up:?}, downhill of {n:?}",
            e.id
        );
    }
    // A cap past the slope is the slope itself; a cap of 0 stands every copy upright.
    let mut a = plane();
    let plain = scatter(
        &mut a,
        json!({"count": 30, "components": stone(), "seed": 3, "align": "slope"}),
    );
    let mut b = plane();
    let past = scatter(
        &mut b,
        json!({"count": 30, "components": stone(), "seed": 3, "align": "slope", "max_tilt_deg": 89.9}),
    );
    assert_eq!(past, plain);
    assert_eq!(b.document(), a.document());
    let mut c = plane();
    let still = scatter(
        &mut c,
        json!({"count": 30, "components": stone(), "seed": 3, "align": "slope", "max_tilt_deg": 0}),
    );
    let mut d = plane();
    let up = scatter(
        &mut d,
        json!({"count": 30, "components": stone(), "seed": 3}),
    );
    assert_eq!(still, up);
    assert_eq!(c.document(), d.document());
}

#[test]
fn align_strength_takes_part_of_the_slope() {
    let mut s = plane();
    let r = scatter(
        &mut s,
        json!({"count": 80, "components": stone(), "seed": 3, "align": "slope", "align_strength": 0.5}),
    );
    assert_eq!(r["placed"], json!(80), "{r}");
    let field = s.current_heights().unwrap();
    for e in placed(&s, &r) {
        let [x, _, z] = e.position;
        let n = field.normal_at(x, z).unwrap();
        let half = slope_of(n) * 0.5;
        let up = up_of(e);
        assert!(
            (angle_between(up, [0.0, 1.0, 0.0]) - half).abs() < 1e-9,
            "{} leans {up:?} on {n:?}: half the slope is {half}",
            e.id
        );
        assert!(
            near(up, leaning_up(n, half), 1e-9),
            "{} leans {up:?}, downhill of {n:?}",
            e.id
        );
    }
    // None of it is upright to the bit.
    let mut a = plane();
    let none = scatter(
        &mut a,
        json!({"count": 30, "components": stone(), "seed": 3, "align": "slope", "align_strength": 0}),
    );
    let mut b = plane();
    let up = scatter(
        &mut b,
        json!({"count": 30, "components": stone(), "seed": 3}),
    );
    assert_eq!(none, up);
    assert_eq!(a.document(), b.document());
    // The cap comes first, then the strength: a 20 degree slope capped at 10, half of it.
    let mut c = plane();
    let both = scatter(
        &mut c,
        json!({"count": 30, "components": stone(), "seed": 3, "align": "slope",
               "max_tilt_deg": 10, "align_strength": 0.5}),
    );
    assert_eq!(both["placed"], json!(30));
    for e in placed(&c, &both) {
        let lean = angle_between(up_of(e), [0.0, 1.0, 0.0]);
        assert!((lean - 5.0).abs() < 1e-9, "{lean}");
    }
}

#[test]
fn slope_is_deterministic_and_works_while_playing() {
    let call = json!({"count": 100, "components": oak_template(), "seed": 3, "min_distance_m": 2, "align": "slope"});
    let mut a = plane();
    let mut b = plane();
    let ra = scatter(&mut a, call.clone());
    let rb = scatter(&mut b, call.clone());
    assert_eq!(ra["placed"], json!(100), "{ra}");
    assert_eq!(ra, rb);
    assert_eq!(a.document(), b.document());
    let text = a.document().to_json().unwrap();
    assert_eq!(text, b.document().to_json().unwrap());
    // The file gives the same turns back.
    let back = World::from_json(&text).unwrap();
    assert_eq!(back, *a.document());
    assert!(placed(&a, &ra).iter().any(|e| e.pitch_deg != 0.0));
    assert!(placed(&a, &ra).iter().all(|e| e.orientation().is_finite()));
    // One undo step.
    let before = plane();
    a.undo().unwrap();
    assert_eq!(*a.document(), *before.document());

    // On a running world the copies lean too; the document is untouched.
    let mut p = plane();
    p.run("sim.start", &json!({})).unwrap();
    let doc = p.document().clone();
    let r = scatter(&mut p, call);
    assert_eq!(r["placed"], json!(100), "{r}");
    assert_eq!(*p.document(), doc);
    let es: Vec<&Entity> = p
        .current_world()
        .entities()
        .filter(|e| e.pitch_deg != 0.0 || e.roll_deg != 0.0)
        .collect();
    assert_eq!(es.len(), 100);
    p.run("sim.step", &json!({"ticks": 10})).unwrap();
}

#[test]
fn bad_alignment_parameters_are_named() {
    let mut s = example();
    let c = oak_template();
    for (extra, needles) in [
        (json!({"max_tilt_deg": 91}), &["`max_tilt_deg`", "90"][..]),
        (json!({"max_tilt_deg": -1}), &["`max_tilt_deg`", "0"]),
        (json!({"max_tilt_deg": 1.5e99}), &["`max_tilt_deg`"]),
        (json!({"align_strength": 1.5}), &["`align_strength`", "1"]),
        (json!({"align_strength": -0.1}), &["`align_strength`", "0"]),
        (json!({"align_strength": [0.5]}), &["`align_strength`"]),
        (json!({"max_tilt_deg": "30"}), &["`max_tilt_deg`"]),
    ] {
        let mut params = json!({"count": 3, "components": c, "align": "slope"});
        for (k, v) in extra.as_object().unwrap() {
            params[k] = v.clone();
        }
        refuse(&mut s, "entity.scatter", params, needles);
    }
    // With upright copies the two would be ignored without a word: refused instead.
    refuse(
        &mut s,
        "entity.scatter",
        json!({"count": 3, "components": c, "max_tilt_deg": 20}),
        &["`align`", "`max_tilt_deg`", "slope"],
    );
    refuse(
        &mut s,
        "entity.scatter",
        json!({"count": 3, "components": c, "align": "up", "align_strength": 0.5}),
        &["`align`", "`align_strength`", "slope"],
    );
    // A character stands upright: it cannot be laid on a slope.
    refuse(
        &mut s,
        "entity.scatter",
        json!({"count": 3, "components": [{"type": "character"}], "align": "slope"}),
        &["`align`", "character", "upright"],
    );
    // In the example valley too, not only on the plane.
    let mut v = example();
    let r = scatter(
        &mut v,
        json!({"count": 100, "components": stone(), "align": "slope", "max_tilt_deg": 15}),
    );
    assert_eq!(r["placed"], json!(100), "{r}");
    let field = v.current_heights().unwrap();
    for e in placed(&v, &r) {
        let lean = angle_between(up_of(e), [0.0, 1.0, 0.0]);
        assert!(lean <= 15.0 + 1e-9, "{lean}");
        let [x, _, z] = e.position;
        let n = field.normal_at(x, z).unwrap();
        let want = slope_of(n).min(15.0);
        assert!((lean - want).abs() < 1e-9, "{lean} against {want}");
    }
}

#[test]
fn a_scatter_without_the_new_parameters_gives_what_it_gave() {
    // Pinned on 2026-11-27 from the code of before `rotation_range` and `align` existed:
    // every copy's turn, so the draw, the order and the file text.
    let call = json!({"count": 12, "components": oak_template(), "name": "Oak", "seed": 3});
    let mut s = example();
    let r = scatter(&mut s, call.clone());
    assert_eq!(
        r,
        json!({"placed": 12, "requested": 12, "first_id": 4, "last_id": 15})
    );
    assert_eq!(
        turns(&placed(&s, &r)),
        [
            26.232025237842723,
            176.78248382212035,
            120.9602147543355,
            62.28904262790792,
            68.79741025006027,
            230.8385861138439,
            323.5701333693658,
            136.21145414163774,
            308.2726402743158,
            196.16997389138825,
            194.5751739537027,
            215.07089523260322,
        ]
    );

    // The two parameters at their default values are the same call.
    let mut t = example();
    let mut spelled_out = call;
    spelled_out["rotation_range"] = json!([0, 360]);
    spelled_out["align"] = json!("up");
    assert_eq!(scatter(&mut t, spelled_out), r);
    assert_eq!(t.document(), s.document());
}
