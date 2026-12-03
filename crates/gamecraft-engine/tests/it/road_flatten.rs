//! Roads that flatten the ground (`road.add`, `road.set` with `flatten`): the ground under a
//! road on a side slope, the cap on the cut, junctions, undo, a running world, and the ground
//! of a second session and of a saved document.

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
use gamecraft_engine::Session;
use gamecraft_world::{
    EntityId, GridHeights, HeightField, Terrain, TerrainSource, World, entity_diffs, entity_walks,
};

use serde_json::{Value, json};

/// The tangent of 20 degrees.
const TAN_20: f64 = 0.363_970_234_266_202_34;
/// Half the terrain's side.
const HALF: f64 = 64.0;

/// The terrain of these tests: 128 m at 1 m cells, a plane rising towards +z at 20 degrees
/// (`height = z * tan(20 degrees)`).
fn slope() -> Terrain {
    let h = HALF * TAN_20;
    Terrain::new(
        2.0 * HALF,
        1.0,
        TerrainSource::Grid {
            cols: 2,
            rows: 2,
            heights: GridHeights::from(vec![-h, -h, h, h]),
        },
    )
}

/// A session of the slope, without roads.
fn sloped() -> Session {
    let mut world = World::new("slope", 1);
    world.terrain = Some(slope());
    world.validate().unwrap();
    Session::new(world)
}

/// The ground of a slope without roads, as the terrain builds it.
fn natural() -> HeightField {
    slope().build().unwrap()
}

fn sample(field: &HeightField, x: f64, z: f64) -> f32 {
    let col = (x + HALF).round() as usize;
    let row = (z + HALF).round() as usize;
    field.sample(col, row).unwrap()
}

fn add_road(s: &mut Session, flatten: Value) -> u64 {
    s.run(
        "road.add",
        &json!({"name": "Level", "points": [[-40, 0], [40, 0]], "width_m": 6, "flatten": flatten}),
    )
    .unwrap()["id"]
        .as_u64()
        .unwrap()
}

#[test]
fn a_flattening_road_levels_the_ground_across_its_width_and_leaves_the_rest() {
    let mut s = sloped();
    let before = s.current_heights().unwrap().clone();
    assert_eq!(before, natural());
    let id = add_road(&mut s, json!({"shoulder_m": 4}));
    assert!(s.document().entity(EntityId(id)).is_some());
    let field = s.current_heights().unwrap();
    // Across the road the ground is level, at the height of the centre line (0 m: the slope
    // runs along z only).
    let mut worst = 0.0f64;
    for x in [-38, -20, -7, -3, 0, 3, 7, 20, 38] {
        let centre = field.height_at(x as f64, 0.0).unwrap();
        for z in [-3, -2, -1, 0, 1, 2, 3] {
            let h = field.height_at(x as f64, z as f64).unwrap();
            worst = worst.max((h - centre).abs());
            assert!(
                (h - centre).abs() < 0.01,
                "({x}, {z}): {h} against {centre}"
            );
        }
    }
    assert!(worst < 1e-9, "{worst}");
    // The shoulder blends back: half way it is half the natural slope.
    for x in [-20, 0, 20] {
        let h = field.height_at(x as f64, 5.0).unwrap();
        assert!((h - 0.5 * 5.0 * TAN_20).abs() < 1e-3, "({x}, 5): {h}");
        let h = field.height_at(x as f64, -5.0).unwrap();
        assert!((h + 0.5 * 5.0 * TAN_20).abs() < 1e-3, "({x}, -5): {h}");
    }
    // Beyond the shoulder nothing moved, to the bit.
    let natural = natural();
    for row in 0..129 {
        let z = row as f64 - HALF;
        if z.abs() < 7.0 {
            continue;
        }
        for col in (0..129).step_by(3) {
            let x = col as f64 - HALF;
            assert_eq!(
                sample(field, x, z),
                sample(&natural, x, z),
                "({x}, {z}) moved"
            );
        }
    }
    // The ends are round: the half disc beyond the last point is level too.
    let h = field.height_at(42.0, 0.0).unwrap();
    assert!(h.abs() < 1e-9, "{h}");
}

#[test]
fn without_flatten_the_ground_and_the_file_are_as_they_were() {
    let mut s = sloped();
    let id = add_road(&mut s, Value::Null);
    assert_eq!(s.current_heights().unwrap(), &natural());
    let road =
        serde_json::to_value(s.document().entity(EntityId(id)).unwrap().road().unwrap()).unwrap();
    assert!(road.get("flatten").is_none(), "{road}");
    let text = s.document().to_json().unwrap();
    assert!(!text.contains("flatten"), "{text}");
}

#[test]
fn max_cut_m_caps_how_far_the_ground_moves() {
    let mut s = sloped();
    add_road(&mut s, json!({"shoulder_m": 4, "max_cut_m": 1}));
    let field = s.current_heights().unwrap();
    let natural = natural();
    let mut capped = 0;
    for row in 0..129 {
        let z = row as f64 - HALF;
        for col in (0..129).step_by(2) {
            let x = col as f64 - HALF;
            let (h, n) = (
                f64::from(sample(field, x, z)),
                f64::from(sample(&natural, x, z)),
            );
            let moved = (h - n).abs();
            assert!(moved <= 1.0 + 1e-5, "({x}, {z}) moved {moved}");
            if (moved - 1.0).abs() < 1e-5 {
                capped += 1;
            }
        }
    }
    assert!(capped >= 40, "{capped} samples at the cap");
    // The centre line is the road's height; the uphill edge keeps 9 cm of its slope.
    let h = field.height_at(10.0, 0.0).unwrap();
    assert!(h.abs() < 1e-9, "{h}");
    let h = field.height_at(10.0, 3.0).unwrap();
    assert!((h - (3.0 * TAN_20 - 1.0)).abs() < 1e-4, "{h}");
}

#[test]
fn at_a_junction_the_higher_tier_road_has_the_last_word() {
    let mut s = sloped();
    let level = add_road(&mut s, json!({"shoulder_m": 4}));
    let climbing = s
        .run(
            "road.add",
            &json!({"name": "Climb", "points": [[0, -40], [0, 40]], "width_m": 6, "flatten": {"shoulder_m": 4}}),
        )
        .unwrap();
    assert_eq!(climbing["tier"], json!(1), "{climbing}");
    // The climbing road crosses the level one: inside both the ground is the climbing road's
    // (its centre line's profile, the slope itself), beside it the level road's.
    let field = s.current_heights().unwrap();
    let h = field.height_at(0.0, 2.0).unwrap();
    assert!(
        (h - 2.0 * TAN_20).abs() < 2e-3,
        "under the climbing road: {h}"
    );
    for x in [10, -10] {
        let h = field.height_at(x as f64, 2.0).unwrap();
        assert!(h.abs() < 1e-9, "({x}, 2): {h}");
    }
    // The other way round: the level road on top.
    s.run("road.set", &json!({"id": climbing["id"], "tier": 0}))
        .unwrap();
    s.run("road.set", &json!({"id": level, "tier": 1})).unwrap();
    let field = s.current_heights().unwrap();
    let h = field.height_at(0.0, 2.0).unwrap();
    assert!(h.abs() < 1e-9, "under the level road: {h}");
    // Its shoulder blends from what the climbing road made.
    let h = field.height_at(0.0, 5.0).unwrap();
    assert!((h - 0.5 * 5.0 * TAN_20).abs() < 1e-3, "(0, 5): {h}");
    let h = field.height_at(10.0, 2.0).unwrap();
    assert!(h.abs() < 1e-9, "(10, 2): {h}");
}

#[test]
fn undo_and_redo_restore_the_ground() {
    let mut s = sloped();
    let before = s.current_heights().unwrap().clone();
    let id = add_road(&mut s, json!({"shoulder_m": 4}));
    let level = s.current_heights().unwrap().clone();
    assert_ne!(level, before);
    s.run(
        "road.set",
        &json!({"id": id, "points": [[-40, 20], [40, 20]], "width_m": 8, "flatten": {"shoulder_m": 2, "max_cut_m": 3}}),
    )
    .unwrap();
    let moved = s.current_heights().unwrap().clone();
    assert_ne!(moved, level);
    s.undo().unwrap();
    assert_eq!(s.current_heights().unwrap(), &level);
    s.undo().unwrap();
    assert_eq!(s.current_heights().unwrap(), &before);
    s.redo().unwrap();
    assert_eq!(s.current_heights().unwrap(), &level);
    s.redo().unwrap();
    assert_eq!(s.current_heights().unwrap(), &moved);
    // Taking the option away gives the slope back.
    s.run("road.set", &json!({"id": id, "flatten": null}))
        .unwrap();
    assert_eq!(s.current_heights().unwrap(), &before);
}

#[test]
fn a_running_world_takes_a_flattening_edit_too() {
    let mut s = sloped();
    let id = add_road(&mut s, Value::Null);
    s.run("sim.start", &json!({})).unwrap();
    let h = s
        .live()
        .unwrap()
        .heights()
        .unwrap()
        .height_at(10.0, 2.0)
        .unwrap();
    assert!((h - 2.0 * TAN_20).abs() < 1e-6, "{h}");
    s.run("road.set", &json!({"id": id, "flatten": {"shoulder_m": 4}}))
        .unwrap();
    let h = s
        .live()
        .unwrap()
        .heights()
        .unwrap()
        .height_at(10.0, 2.0)
        .unwrap();
    assert!(h.abs() < 1e-9, "{h}");
    // The document is untouched while playing.
    let h = s.document_heights().unwrap().height_at(10.0, 2.0).unwrap();
    assert!((h - 2.0 * TAN_20).abs() < 1e-6, "{h}");
}

#[test]
fn the_ground_of_a_second_session_and_of_a_saved_document_is_the_same() {
    let mut a = sloped();
    let id = add_road(&mut a, json!({"shoulder_m": 4, "max_cut_m": 2}));
    // A series of edits, each rebuilt from the ground before it.
    a.run("road.set", &json!({"id": id, "flatten": {"shoulder_m": 6}}))
        .unwrap();
    a.run(
        "road.set",
        &json!({"id": id, "points": [[-40, 4], [10, -2], [40, 1]], "widths_m": [4, 8, 6]}),
    )
    .unwrap();
    a.run(
        "road.add",
        &json!({"name": "Side", "points": [[12, -40], [12, 40]], "width_m": 5, "ends": "flat", "flatten": {"shoulder_m": 3, "max_cut_m": 1.5}}),
    )
    .unwrap();
    a.run(
        "terrain.sculpt",
        &json!({"op": "raise", "center": [30, 30], "radius_m": 6, "strength_m": 2}),
    )
    .unwrap();
    a.run(
        "entity.add",
        &json!({"name": "Walker", "at": [0, 1], "components": [{"type": "character"}]}),
    )
    .unwrap();
    let edited = a.document_heights().unwrap().clone();
    // The same document, loaded as text: built in one go.
    let text = a.document().to_json().unwrap();
    let mut b = Session::new(World::from_json(&text).unwrap());
    assert_eq!(b.document_heights().unwrap(), &edited);
    // And played the same way.
    a.run("sim.start", &json!({})).unwrap();
    b.run("sim.start", &json!({})).unwrap();
    for s in [&mut a, &mut b] {
        s.run("sim.step", &json!({"ticks": 600})).unwrap();
    }
    assert_eq!(
        a.live().unwrap().state_hash(),
        b.live().unwrap().state_hash()
    );
    let y = |s: &Session| {
        s.live()
            .unwrap()
            .world()
            .entities()
            .find(|e| e.name == "Walker")
            .unwrap()
            .position[1]
    };
    assert!((y(&a) - y(&b)).abs() < 1e-12);
    // The walker stands on the levelled bed, not on the slope at its own place: its height is
    // the ground under it, smoothed along the road.
    let walker = |s: &Session| {
        s.live()
            .unwrap()
            .world()
            .entities()
            .find(|e| e.name == "Walker")
            .unwrap()
            .position
    };
    let [x, _, z] = walker(&a);
    let ground = a
        .live()
        .unwrap()
        .heights()
        .unwrap()
        .height_at(x, z)
        .unwrap();
    assert!((y(&a) - ground).abs() < 1e-3, "{} against {ground}", y(&a));
    assert!(
        (ground - 1.0 * TAN_20).abs() > 0.3,
        "the slope itself: {ground}"
    );
}

/// The work oracle (AGENTS.md rule 18): whether the ground changed is asked of the document
/// one step before, so commands that leave it alone cost what they cost on a world without
/// flattening roads, however many entities were added since the ground was built.
#[test]
fn commands_that_leave_the_ground_alone_do_not_look_back_at_everything_since_its_ground() {
    let mut s = sloped();
    add_road(&mut s, json!({"shoulder_m": 4}));
    let n = 2000;
    let (diffs, walks) = (entity_diffs(), entity_walks());
    for i in 0..n {
        s.run(
            "entity.add",
            &json!({"name": format!("Box {i}"), "position": [0, 0, 0]}),
        )
        .unwrap();
    }
    let (seen, walked) = (entity_diffs() - diffs, entity_walks() - walks);
    // Each add compares the entity it changed, for the validation and once more for the
    // ground: a handful per command, never the thousands before it, and never a walk of the
    // world.
    assert!(seen < n * 6, "{seen} entries looked at for {n} adds");
    assert_eq!(
        walked, 0,
        "the world was walked for commands that left the ground alone"
    );
    // The ground is still the one built for the road, and a change to it is still seen.
    let g = s.document_heights().unwrap().height_at(10.0, 2.0).unwrap();
    assert!(g.abs() < 1e-9, "{g}");
    s.run("road.set", &json!({"id": 1, "flatten": null}))
        .unwrap();
    let g = s.document_heights().unwrap().height_at(10.0, 2.0).unwrap();
    assert!((g - 2.0 * TAN_20).abs() < 1e-6, "{g}");
}

#[test]
fn entity_get_shows_the_flatten_of_a_road() {
    let mut s = sloped();
    let id = add_road(&mut s, json!({"shoulder_m": 4, "max_cut_m": 2}));
    let e = s.run("entity.get", &json!({"id": id})).unwrap();
    let shown = e.to_string();
    assert!(
        shown.contains("\"flatten\":{\"max_cut_m\":2.0,\"shoulder_m\":4.0}"),
        "{shown}"
    );
    s.run("road.set", &json!({"id": id, "flatten": null}))
        .unwrap();
    let e = s.run("entity.get", &json!({"id": id})).unwrap();
    assert!(!e.to_string().contains("flatten"), "{e}");
}

#[test]
fn bad_flatten_names_what_is_wrong_and_changes_nothing() {
    let mut s = sloped();
    let points = json!([[-40, 0], [40, 0]]);
    for (flatten, needle) in [
        (json!({}), "shoulder_m"),
        (json!({"shoulder_m": -1}), "road.flatten.shoulder_m"),
        (json!({"shoulder_m": 2000}), "road.flatten.shoulder_m"),
        (
            json!({"shoulder_m": 4, "max_cut_m": -1}),
            "road.flatten.max_cut_m",
        ),
        (
            json!({"shoulder_m": 4, "max_cut_m": 5000}),
            "road.flatten.max_cut_m",
        ),
        (json!({"shoulder_m": 4, "slope": 1}), "flatten"),
        (json!([4]), "flatten"),
    ] {
        refuse(
            &mut s,
            "road.add",
            json!({"points": points, "flatten": flatten}),
            &[needle],
        );
    }
    let id = add_road(&mut s, Value::Null);
    for (flatten, needle) in [
        (json!({"shoulder_m": "wide"}), "flatten"),
        (json!({"shoulder_m": 4, "cut": 1}), "flatten"),
        (json!(7), "flatten"),
    ] {
        refuse(
            &mut s,
            "road.set",
            json!({"id": id, "flatten": flatten}),
            &[needle],
        );
    }
}

#[test]
fn a_road_that_would_level_too_much_is_refused() {
    let mut s = Session::new(World::new("wide", 1));
    s.run(
        "terrain.set",
        &json!({"kind": "flat", "size_m": 512, "cell_m": 1}),
    )
    .unwrap();
    // 200 segments crossing one area, each with a shoulder of 1000 m: far over the cap.
    let points: Vec<Value> = (0..=200)
        .map(|i| {
            let (a, b) = if i % 2 == 0 {
                (-200.0, -200.0)
            } else {
                (200.0, 200.0)
            };
            json!([a + i as f64, b])
        })
        .collect();
    let e = refuse(
        &mut s,
        "road.add",
        json!({"points": points, "flatten": {"shoulder_m": 1000}}),
        &["road.flatten", "at most 16777216 terrain samples"],
    );
    assert!(e.to_string().contains("shorter roads"), "{e}");
    // A shorter zigzag with a shoulder it can afford is taken.
    let short: Vec<Value> = points.iter().take(21).cloned().collect();
    let r = s.run(
        "road.add",
        &json!({"points": short, "flatten": {"shoulder_m": 2}}),
    );
    assert!(r.is_ok(), "{r:?}");
    assert!(s.current_heights().is_some());
    assert_eq!(snapshot(&s).revision, 2);
}
