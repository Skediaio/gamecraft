//! A river's bed through the commands (`water.add`, `water.set` with `river.bed`): the ground
//! under the river is cut to the profile across its width and `query.ground_height` says so;
//! the bed is changed and taken away while editing and while playing, and undo and redo bring
//! the ground back; a walker is stopped by the deep middle and a swimmer crosses, as the
//! navigation mesh says; the ground of a second session and of a saved document is the same;
//! hostile beds are refused by name and change nothing.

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
use gamecraft_world::{Terrain, TerrainSource, World};
use serde_json::{Value, json};

/// A session of a meadow `height` metres high, `size` metres square at `cell` metre cells,
/// without entities.
fn meadow(size: f64, cell: f64, height: f64) -> Session {
    let mut w = World::new("Meadow", 1);
    w.terrain = Some(Terrain {
        size_m: size,
        cell_m: cell,
        source: TerrainSource::Flat { height_m: height },
        ..Default::default()
    });
    Session::new(w)
}

/// A meadow 1 m above the river's surface, 64 m at 1 m cells.
fn above() -> Session {
    meadow(64.0, 1.0, 1.0)
}

/// The river of these tests: along x from one side of the terrain to the other, its surface at
/// 0, 6 m wide, that cuts a bed `depth` metres deep (banks of one in two, a blend of 2 m).
fn river(depth: f64) -> Value {
    json!({"name": "River", "level_m": 0, "river": {
        "points": [[-100, 0], [100, 0]], "levels_m": [0, 0], "width_m": 6,
        "bed": {"depth_m": depth}}})
}

fn add_river(s: &mut Session, depth: f64) -> u64 {
    s.run("water.add", &river(depth)).unwrap()["id"]
        .as_u64()
        .unwrap()
}

/// Within a part in a million of `b` (the ground keeps its samples as `f32`).
fn near(a: f64, b: f64, what: &str) {
    assert!(
        (a - b).abs() <= 1e-6 * b.abs().max(1.0),
        "{what}: {a} against {b}"
    );
}

fn height(s: &Session, x: f64, z: f64) -> f64 {
    s.current_heights().unwrap().height_at(x, z).unwrap()
}

fn live_height(s: &Session, x: f64, z: f64) -> f64 {
    s.live()
        .unwrap()
        .heights()
        .unwrap()
        .height_at(x, z)
        .unwrap()
}

#[test]
fn water_add_with_a_bed_cuts_the_ground_and_every_ground_query_sees_it() {
    let mut s = above();
    let before = s.document_heights().unwrap().clone();
    let id = add_river(&mut s, 1.0);
    // The bed is cut: 1 m down in mid-stream over a meadow 1 m above the surface, the bank
    // rising to the water's edge at 3 m, and the blend back to the meadow over 2 m more.
    for (z, want) in [
        (0.0, -1.0),
        (1.0, -1.0),
        (2.0, -0.5),
        (3.0, 0.0),
        (4.0, 0.5),
        (5.0, 1.0),
        (6.0, 1.0),
    ] {
        for side in [1.0, -1.0] {
            near(
                height(&s, 0.0, side * z),
                want,
                &format!("z = {}", side * z),
            );
        }
    }
    // The queries: the ground is the bed, the water as deep as it goes, and dry ground beyond
    // the bank.
    let ground = s
        .run(
            "query.ground",
            &json!({"points": [[0, 0], [0, 2], [0, 3], [0, 4]]}),
        )
        .unwrap();
    let points = ground["points"].as_array().unwrap();
    let one = |i: usize| &points[i];
    assert_eq!(one(0)["height_m"], -1.0, "{ground}");
    assert_eq!(one(0)["surface"], "water");
    assert_eq!(one(0)["water_depth_m"], 1.0);
    assert_eq!(one(0)["water_level_m"], 0.0);
    assert_eq!(one(1)["height_m"], -0.5);
    assert_eq!(one(1)["water_depth_m"], 0.5);
    assert_eq!(one(2)["height_m"], 0.0);
    // The water's edge, where the ground comes up to the surface, is dry ground: water is
    // where the ground lies below the surface.
    assert_eq!(one(2)["surface"], "ground", "the water's edge: {ground}");
    assert_eq!(one(2)["water_depth_m"], Value::Null, "{ground}");
    assert_eq!(one(3)["height_m"], 0.5);
    assert_eq!(one(3)["surface"], "ground", "{ground}");
    assert_eq!(one(3)["water_depth_m"], Value::Null);
    // The component says what it cuts, and nothing else of the river changed.
    let e = s.run("entity.get", &json!({"id": id})).unwrap();
    assert_eq!(
        e["components"][0]["river"]["bed"],
        json!({"depth_m": 1.0}),
        "{e}"
    );
    // The width is the default, so it is not written; the entity stands at the source.
    assert_eq!(e["components"][0]["river"].get("width_m"), None, "{e}");
    assert_eq!(e["position"], json!([-100.0, 0.0, 0.0]));
    // The terrain's own field is kept beside the ground, for the tile cache.
    assert_eq!(
        s.document_natural_heights().unwrap(),
        &before,
        "the natural ground is the meadow"
    );
}

#[test]
fn water_set_changes_the_bed_and_takes_it_away_and_undo_and_redo_move_the_ground() {
    let mut s = above();
    let natural = s.document_heights().unwrap().clone();
    let id = add_river(&mut s, 1.0);
    let shallow = s.document_heights().unwrap().clone();
    // Deeper, and with a steeper bank and no blend: only the fields named change.
    s.run(
        "water.set",
        &json!({"id": id, "river": {"bed": {"depth_m": 3, "bank_slope": 0.5, "blend_m": 0}}}),
    )
    .unwrap();
    near(height(&s, 0.0, 0.0), -3.0, "3 m down");
    // The terrain's samples lie every metre: a flat 1.5 m either side of the centre line, a
    // bank of one for one from 1.5 to 3 m out (two thirds of the way up at 2), the water's
    // edge at the bank 3 m out, and the meadow at the next sample (no blend).
    near(height(&s, 0.0, 1.0), -3.0, "the flat");
    near(height(&s, 0.0, 2.0), -2.0, "the bank, one for one");
    near(height(&s, 0.0, 3.0), 0.0, "the water's edge at the bank");
    near(
        height(&s, 0.0, 4.0),
        1.0,
        "no blend: the meadow beyond the bank",
    );
    let e = s.run("entity.get", &json!({"id": id})).unwrap();
    assert_eq!(
        e["components"][0]["river"]["bed"],
        json!({"depth_m": 3.0, "bank_slope": 0.5, "blend_m": 0.0}),
        "{e}"
    );
    assert_eq!(e["components"][0]["river"].get("width_m"), None, "{e}");
    let deep = s.document_heights().unwrap().clone();
    // Only the depth named: the bank and the blend stay.
    s.run(
        "water.set",
        &json!({"id": id, "river": {"bed": {"depth_m": 2}}}),
    )
    .unwrap();
    let e = s.run("entity.get", &json!({"id": id})).unwrap();
    assert_eq!(
        e["components"][0]["river"]["bed"],
        json!({"depth_m": 2.0, "bank_slope": 0.5, "blend_m": 0.0}),
        "{e}"
    );
    let two = s.document_heights().unwrap().clone();
    // `null` takes the bed away: the ground is the meadow again, to the bit.
    s.run("water.set", &json!({"id": id, "river": {"bed": null}}))
        .unwrap();
    assert_eq!(s.document_heights().unwrap(), &natural);
    let e = s.run("entity.get", &json!({"id": id})).unwrap();
    assert!(e["components"][0]["river"].get("bed").is_none(), "{e}");
    assert!(!s.document().to_json().unwrap().contains("bed"));
    // Undo and redo walk the ground back through every step.
    s.undo().unwrap();
    assert_eq!(s.document_heights().unwrap(), &two);
    s.undo().unwrap();
    assert_eq!(s.document_heights().unwrap(), &deep);
    s.undo().unwrap();
    assert_eq!(s.document_heights().unwrap(), &shallow);
    s.undo().unwrap();
    assert_eq!(s.document_heights().unwrap(), &natural);
    assert!(!s.document().to_json().unwrap().contains("river"));
    s.redo().unwrap();
    assert_eq!(s.document_heights().unwrap(), &shallow);
    s.redo().unwrap();
    assert_eq!(s.document_heights().unwrap(), &deep);
    s.redo().unwrap();
    assert_eq!(s.document_heights().unwrap(), &two);
    s.redo().unwrap();
    assert_eq!(s.document_heights().unwrap(), &natural);
    // A river's speed moves no ground.
    let same = s.document_heights().unwrap().clone();
    s.run("water.set", &json!({"id": id, "river": {"speed_mps": 2}}))
        .unwrap();
    assert_eq!(s.document_heights().unwrap(), &same);
}

#[test]
fn while_playing_the_bed_is_the_ground_of_the_running_world_and_the_document_waits() {
    let mut s = above();
    let id = add_river(&mut s, 1.0);
    s.run(
        "entity.add",
        &json!({"name": "Walker", "position": [0, 0, 2], "components": [{"type": "character"}]}),
    )
    .unwrap();
    s.run("sim.start", &json!({})).unwrap();
    // The walker stands on the bank of the bed, in half a metre of water.
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(state["characters"][0]["water_depth_m"], 0.5, "{state}");
    near(live_height(&s, 0.0, 0.0), -1.0, "the live ground is cut");
    // The game master deepens the river while it is played: the running world takes it.
    s.run(
        "water.set",
        &json!({"id": id, "river": {"bed": {"depth_m": 3}}}),
    )
    .unwrap();
    near(
        live_height(&s, 0.0, 0.0),
        -3.0,
        "deeper in the running world",
    );
    let ground = s
        .run("query.ground_height", &json!({"x": 0, "z": 0}))
        .unwrap();
    assert_eq!(ground["height_m"], -3.0, "{ground}");
    assert_eq!(ground["water_depth_m"], 3.0, "{ground}");
    s.run("sim.step", &json!({"ticks": 30})).unwrap();
    let state = s.run("sim.state", &json!({})).unwrap();
    assert_eq!(state["characters"][0]["water_depth_m"], 1.0, "{state}");
    // The document is untouched while playing.
    near(
        s.document_heights().unwrap().height_at(0.0, 0.0).unwrap(),
        -1.0,
        "the document keeps the bed it had",
    );
    // And takes the bed away again.
    s.run("water.set", &json!({"id": id, "river": {"bed": null}}))
        .unwrap();
    near(
        live_height(&s, 0.0, 0.0),
        1.0,
        "the meadow again in the running world",
    );
    let ground = s
        .run("query.ground_height", &json!({"x": 0, "z": 0}))
        .unwrap();
    assert_eq!(ground["height_m"], 1.0, "{ground}");
    assert_eq!(ground["surface"], "ground", "{ground}");
}

#[test]
fn the_navigation_mesh_wades_the_shallow_bank_swims_the_deep_middle_and_walks_when_there_is_no_bed()
{
    // A flat meadow at 0, 64 m at 2 m cells, and a river along z, 12 m wide, 3 m deep.
    let mut s = meadow(64.0, 2.0, 0.0);
    let add = |s: &mut Session, depth: f64| {
        let mut params = json!({"name": "River", "level_m": 0, "river": {
            "points": [[0, -100], [0, 100]], "levels_m": [0, 0], "width_m": 12}});
        if depth > 0.0 {
            params["river"]["bed"] = json!({"depth_m": depth});
        }
        s.run("water.add", &params).unwrap()["id"].as_u64().unwrap()
    };
    let across = |s: &mut Session, agent: Value| {
        s.run(
            "nav.path",
            &json!({"from": [-12, 0], "to": [12, 0], "agent": agent}),
        )
        .unwrap()
    };
    // Without a bed the water is at the height of the ground: a walk.
    add(&mut s, 0.0);
    let dry = across(&mut s, json!({}));
    assert_eq!(dry["ok"], true, "{dry}");
    assert_eq!(dry["swim_m"].as_f64().unwrap_or(0.0), 0.0, "{dry}");
    // With one (banks of one in two, too narrow for a flat: a V), the river is 3 m deep in
    // mid-stream and 1.5 m deep 3 m from its centre line: too deep to wade, all the way
    // across the meadow. One that does not swim finds no way.
    let id = add(&mut s, 3.0);
    let waded = across(&mut s, json!({}));
    assert_eq!(waded["ok"], false, "{waded}");
    // One that swims crosses straight, swimming the 6 m that are deeper than wading.
    let swum = across(&mut s, json!({"swim": true}));
    assert_eq!(swum["ok"], true, "{swum}");
    let swim_m = swum["swim_m"].as_f64().unwrap();
    assert!(
        (5.5..=6.5).contains(&swim_m),
        "about 6 m of 24 swum, the middle deeper than 1.5 m: {swum}"
    );
    assert!(
        (swum["length_m"].as_f64().unwrap() - 24.0).abs() < 0.5,
        "{swum}"
    );
    // A shallower bed can be forded again: 1 m deep at its deepest.
    s.run(
        "water.set",
        &json!({"id": id, "river": {"bed": {"depth_m": 1}}}),
    )
    .unwrap();
    let ford = across(&mut s, json!({}));
    assert_eq!(ford["ok"], true, "{ford}");
    assert_eq!(ford["swim_m"].as_f64().unwrap_or(0.0), 0.0, "{ford}");
}

#[test]
fn the_metres_swum_are_counted_on_both_sides_of_a_way_over_a_flat_floored_bed() {
    // The river of the test above with banks of 1.5 m out for every metre up: a floor 3 m
    // wide and banks 4.5 m long. Between the terrain's samples at 2 m and 4 m the field rises
    // two thirds of a metre per metre, from -2.667 to -1.333, so the water is deeper than the
    // 1.5 m a character wades up to 3.75 m from the centre line: 7.5 m of the way across lie
    // over deep water, 3.75 on either side. (Found on 2026-12-10: the way the mesh finds here
    // takes a jump down the west bank and has a corner on the tile border x = 0, and the leg
    // beyond that corner crosses the tile border z = 0 on the slant, between the two tiles'
    // polygons; `swim_m` said 3.732.) Within 0.15 m: half a voxel at either edge of the deep
    // water.
    let mut s = meadow(64.0, 2.0, 0.0);
    s.run(
        "water.add",
        &json!({"name": "River", "level_m": 0, "river": {
            "points": [[0, -100], [0, 100]], "levels_m": [0, 0], "width_m": 12,
            "bed": {"depth_m": 3, "bank_slope": 1.5, "blend_m": 2}}}),
    )
    .unwrap();
    let way = s
        .run(
            "nav.path",
            &json!({"from": [-12, 0], "to": [12, 0], "agent": {"swim": true}}),
        )
        .unwrap();
    assert_eq!(way["ok"], true, "{way}");
    assert!(
        (way["length_m"].as_f64().unwrap() - 24.0).abs() < 0.5,
        "{way}"
    );
    let swim_m = way["swim_m"].as_f64().unwrap();
    assert!(
        (swim_m - 7.5).abs() < 0.15,
        "7.5 m of the way lie over water deeper than wading, 3.75 on either side of the \n         centre line: {way}"
    );
}

#[test]
fn the_ground_of_a_second_session_and_of_a_saved_document_is_the_same_with_a_bed() {
    // A river with a bed that crosses a road that flattens the ground, then a series of edits.
    let mut a = meadow(64.0, 1.0, 1.0);
    let id = add_river(&mut a, 1.0);
    a.run(
        "water.set",
        &json!({"id": id, "river": {"points": [[-100, 0], [20, 0], [60, 20]], "levels_m": [0, 0, -0.5], "widths_m": [8, 2, 6]}}),
    )
    .unwrap();
    a.run(
        "road.add",
        &json!({"name": "Ford", "points": [[0, -40], [0, 40]], "width_m": 5, "flatten": {"shoulder_m": 3}}),
    )
    .unwrap();
    a.run(
        "water.set",
        &json!({"id": id, "river": {"bed": {"depth_m": 2, "blend_m": 4}}}),
    )
    .unwrap();
    a.run(
        "terrain.sculpt",
        &json!({"op": "raise", "center": [30, 30], "radius_m": 6, "strength_m": 2}),
    )
    .unwrap();
    a.run(
        "entity.add",
        &json!({"name": "Walker", "at": [10, 0], "components": [{"type": "character"}]}),
    )
    .unwrap();
    let edited = a.document_heights().unwrap().clone();
    // The same document, loaded as text: built in one go, the same bits.
    let text = a.document().to_json().unwrap();
    assert!(text.contains("bed"), "{text}");
    let mut b = Session::new(World::from_json(&text).unwrap());
    assert_eq!(b.document_heights().unwrap(), &edited);
    // And played the same way: the same state hash, tick for tick.
    a.run("sim.start", &json!({})).unwrap();
    b.run("sim.start", &json!({})).unwrap();
    for ticks in [60, 240, 600] {
        for s in [&mut a, &mut b] {
            s.run("sim.step", &json!({"ticks": ticks})).unwrap();
        }
        assert_eq!(
            a.live().unwrap().state_hash(),
            b.live().unwrap().state_hash()
        );
    }
    let walker = |s: &Session| {
        s.live()
            .unwrap()
            .world()
            .entities()
            .find(|e| e.name == "Walker")
            .unwrap()
            .position
    };
    let (pa, pb) = (walker(&a), walker(&b));
    assert_eq!(pa, pb);
    assert!(
        (pa[1]
            - a.live()
                .unwrap()
                .heights()
                .unwrap()
                .height_at(pa[0], pa[2])
                .unwrap())
        .abs()
            < 1e-9,
        "the walker stands on the bed: {pa:?}"
    );
}

#[test]
fn bad_beds_are_refused_by_name_and_change_nothing() {
    let mut s = above();
    let cases: Vec<(Value, Vec<&str>)> = vec![
        (json!({}), vec!["river.bed", "depth_m"]),
        (json!({"depth_m": "deep"}), vec!["river.bed.depth_m"]),
        (
            json!({"depth_m": 1, "slope": 2}),
            vec!["river.bed", "slope"],
        ),
        (json!(1), vec!["river.bed"]),
        (
            json!({"depth_m": -1}),
            vec!["water.river.bed.depth_m", "-1"],
        ),
        (json!({"depth_m": 1001}), vec!["water.river.bed.depth_m"]),
        (
            json!({"depth_m": 1, "bank_slope": 0}),
            vec!["water.river.bed.bank_slope"],
        ),
        (
            json!({"depth_m": 1, "bank_slope": 0.05}),
            vec!["water.river.bed.bank_slope", "0.05"],
        ),
        (
            json!({"depth_m": 1, "blend_m": -1}),
            vec!["water.river.bed.blend_m", "-1"],
        ),
        (
            json!({"depth_m": 1, "blend_m": 1001}),
            vec!["water.river.bed.blend_m"],
        ),
    ];
    for (bed, needles) in &cases {
        let mut params = river(1.0);
        params["river"]["bed"] = bed.clone();
        refuse(&mut s, "water.add", params, needles);
    }
    // The ends of the ranges are taken.
    for bed in [
        json!({"depth_m": 0}),
        json!({"depth_m": 1000}),
        json!({"depth_m": 1, "bank_slope": 0.1, "blend_m": 0}),
        json!({"depth_m": 1, "bank_slope": 100, "blend_m": 1000}),
    ] {
        let mut params = river(1.0);
        params["river"]["bed"] = bed;
        let r = s.run("water.add", &params);
        assert!(r.is_ok(), "{r:?}");
        s.undo().unwrap();
    }
    assert_eq!(snapshot(&s).undo_depth, 0);
    // The same of `water.set`, on a river without a bed and on one with.
    let id = add_river(&mut s, 1.0);
    let cases: Vec<(Value, Vec<&str>)> = vec![
        (json!({}), vec!["river.bed", "depth_m"]),
        (json!({"depth_m": "deep"}), vec!["river.bed.depth_m"]),
        (json!({"bank_slope": 1}), vec!["river.bed", "depth_m"]),
        (
            json!({"depth_m": -1}),
            vec!["water.river.bed.depth_m", "-1"],
        ),
        (
            json!({"depth_m": 1, "bank_slope": 0}),
            vec!["water.river.bed.bank_slope"],
        ),
    ];
    for (bed, needles) in &cases {
        refuse(
            &mut s,
            "water.set",
            json!({"id": id, "river": {"bed": bed.clone()}}),
            needles,
        );
    }
    // A river that is not a river: the bed is refused before anything is read.
    refuse(
        &mut s,
        "water.add",
        json!({"name": "Sea", "river": {"bed": {"depth_m": -1}}}),
        &["`river` has no `points`"],
    );
    // Too much work: a blend of 1000 m under a long course on a fine grid.
    let mut wide = Session::new(World::new("wide", 1));
    wide.run(
        "terrain.set",
        &json!({"kind": "flat", "size_m": 512, "cell_m": 0.25}),
    )
    .unwrap();
    let points: Vec<Value> = (0..=200)
        .map(|i| {
            if i % 2 == 0 {
                json!([-250.0 + i as f64, -250.0])
            } else {
                json!([-250.0 + i as f64, 250.0])
            }
        })
        .collect();
    let e = refuse(
        &mut wide,
        "water.add",
        json!({"name": "River", "river": {
            "points": points, "levels_m": vec![0.0; 201], "bed": {"depth_m": 1, "blend_m": 1000}}}),
        &["water.river.bed", "at most 16777216 terrain samples"],
    );
    assert!(e.to_string().contains("two rivers end to end"), "{e}");
    let short: Vec<Value> = points.iter().take(5).cloned().collect();
    let r = wide.run(
        "water.add",
        &json!({"name": "River", "river": {
            "points": short, "levels_m": vec![0.0; 5], "bed": {"depth_m": 1}}}),
    );
    assert!(r.is_ok(), "{r:?}");
}

#[test]
fn a_river_with_a_bed_scales_and_turns_with_its_entity() {
    // The river of a scaled, turned entity: its bed scales with it, and the ground follows.
    let mut s = meadow(128.0, 1.0, 1.0);
    let id = add_river(&mut s, 1.0);
    s.run(
        "entity.set",
        &json!({"id": id, "position": [-100, 0, 0], "scale": 2}),
    )
    .unwrap();
    // Twice as deep, twice as wide, the banks as steep and the blend twice as long.
    near(height(&s, -60.0, 0.0), -2.0, "2 m down");
    near(height(&s, -60.0, 2.0), -2.0, "the flat out to 2 m");
    near(
        height(&s, -60.0, 4.0),
        -1.0,
        "the bank from 2 to 6 m out, half way at 4",
    );
    near(height(&s, -60.0, 5.0), -0.5, "and a quarter down at 5");
    near(height(&s, -60.0, 6.0), 0.0, "the water's edge at 6 m out");
    near(height(&s, -60.0, 8.0), 0.5, "the blend from 6 to 10 m out");
    near(
        height(&s, -60.0, 10.0),
        1.0,
        "the meadow again from 10 m out",
    );
}

#[test]
fn component_list_describes_the_bed_and_its_example_runs() {
    let mut s = above();
    let list = s.run("component.list", &json!({})).unwrap();
    let water = list["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "water")
        .expect("a `water` kind");
    let river = water["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "river")
        .expect("the `river` field");
    let doc = river["doc"].as_str().unwrap();
    for needle in ["bed", "depth_m", "bank_slope", "blend_m", "never stored"] {
        assert!(doc.contains(needle), "`{needle}` is not described: {doc}");
    }
    // The example of a river that cuts its bed, 1 m deep at its source, over the meadow.
    let examples = water["examples"].as_array().unwrap();
    assert_eq!(examples.len(), 1, "{examples:?}");
    let id = s
        .run(
            "entity.add",
            &json!({"name": "Brook", "position": [0, 0, 0], "components": [examples[0]]}),
        )
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    assert!(id > 0);
    near(height(&s, 0.0, 0.0), -1.0, "the bed at the source");
    near(
        height(&s, 20.0, -1.0),
        -1.3,
        "and half way to its second point, where the surface is 0.3 m lower: 1.3 m down",
    );
}
