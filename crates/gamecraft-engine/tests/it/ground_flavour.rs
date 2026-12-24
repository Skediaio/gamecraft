//! One ground through the session (`docs/decisions.md`, 2026-12-22, *One ground*): on
//! a quarry's document, which opens with moved ground and has roads that level it, the ground
//! a host is handed to draw (`Session::current_ground`) is bit for bit a whole build of the
//! world it shows, heights and painted weights: at open, after a paint edit of next to nothing
//! and moved ground in edit mode, while the world plays and its ground is moved, after the
//! running world is saved and loaded back in the same session, after it is loaded in a fresh
//! session that opened the document, and after a paint edit on top of that.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::Session;
use gamecraft_world::{HeightField, World};
use serde_json::{Value, json};

/// A quarry that opens with moved ground in two tiles, a stockpile and three heaps on a building
/// pad, and has roads that level it: the commands that build it.
fn build_script() -> Vec<(String, Value)> {
    serde_json::from_str(include_str!("../fixtures/moved_ground_build.json")).unwrap()
}

/// The quarry's document.
fn quarry() -> World {
    let mut s = Session::new(World::new("Quarry", 21));
    for (command, params) in build_script() {
        run(&mut s, &command, params);
    }
    s.current_world().clone()
}

/// Where two fields part: how many samples differ in height and in weights, and the first;
/// `None` when they are the same to the bit.
fn parted(a: &HeightField, b: &HeightField) -> Option<String> {
    let (mut heights, mut weights, mut first) = (0usize, 0usize, None);
    for r in 0..a.rows() {
        for c in 0..a.cols() {
            let h = a.sample(c, r).map(f32::to_bits) != b.sample(c, r).map(f32::to_bits);
            let w = a.weight(c, r) != b.weight(c, r);
            heights += usize::from(h);
            weights += usize::from(w);
            if (h || w) && first.is_none() {
                first = Some(format!(
                    "({c}, {r}): {:?} against {:?}",
                    a.sample(c, r),
                    b.sample(c, r)
                ));
            }
        }
    }
    first.map(|f| format!("{heights} heights and {weights} weights differ, first at {f}"))
}

/// The ground `s` hands a host is a whole build of the world it shows, and so is the ground
/// before the soil layer, which digging and settling stand on.
fn assert_whole(s: &Session, step: &str) {
    let got = s.current_ground().unwrap();
    let want = s.current_world().build_ground().unwrap().unwrap();
    if let Some(why) = parted(&got.field, &want.field) {
        panic!("{step}: the ground is not a whole build's: {why}");
    }
    assert_eq!(got.firm.is_some(), want.firm.is_some(), "{step}");
    if let (Some(got), Some(want)) = (&got.firm, &want.firm)
        && let Some(why) = parted(got, want)
    {
        panic!("{step}: the firm ground is not a whole build's: {why}");
    }
}

fn run(s: &mut Session, c: &str, p: Value) -> Value {
    s.run(c, &p).unwrap_or_else(|e| panic!("{c}: {e}"))
}

/// A paint edit of next to nothing at the quarry's building pad.
fn paint(s: &mut Session) {
    run(
        s,
        "terrain.paint",
        json!({"layer": "dirt", "center": [74.34, 25.66], "radius_m": 3, "strength": 0.001}),
    );
}

/// Ground moved at the pad and beside it.
fn move_ground(s: &mut Session) {
    run(
        s,
        "soil.take",
        json!({"at": [74, 26], "radius_m": 4, "depth_m": 0.5}),
    );
    run(
        s,
        "soil.put",
        json!({"at": [70, 22], "volume_m3": 30, "soil": "spoil"}),
    );
}

#[test]
fn a_quarry_s_ground_is_a_whole_build_s_at_open_after_edits_and_after_save_and_load() {
    let doc = quarry();
    assert!(
        doc.soil.as_ref().is_some_and(|s| !s.is_empty()),
        "the quarry opens with moved ground"
    );
    let mut s = Session::new(doc.clone());
    assert_whole(&s, "at open");
    paint(&mut s);
    assert_whole(&s, "a paint edit");
    move_ground(&mut s);
    assert_whole(&s, "moved ground in edit mode");

    let mut s = Session::new(doc.clone());
    run(&mut s, "sim.start", Value::Null);
    run(&mut s, "sim.step", json!({"ticks": 10}));
    assert_whole(&s, "playing");
    move_ground(&mut s);
    run(&mut s, "sim.step", json!({"ticks": 30}));
    assert_whole(&s, "moved ground while playing");
    let save = run(&mut s, "sim.save", json!({}));
    let live = s.current_ground().unwrap();
    run(&mut s, "sim.load", json!({"save": save.clone()}));
    assert_whole(&s, "saved and loaded in the same session");
    assert_eq!(
        parted(&s.current_ground().unwrap().field, &live.field),
        None,
        "the load gives the ground the running world had"
    );

    let mut fresh = Session::new(doc);
    run(&mut fresh, "sim.load", json!({"save": save}));
    assert_whole(&fresh, "loaded in a fresh session");
    assert_eq!(
        parted(&fresh.current_ground().unwrap().field, &live.field),
        None,
        "a fresh load gives the ground the running world had"
    );
    paint(&mut fresh);
    assert_whole(&fresh, "a paint edit after the load");
}

/// What a command makes of a document does not depend on how the session came by it: every
/// soil command of the quarry's build script (a stockpile in one tile, then three heaps on the
/// building pad in another) gives the session that ran the script so far the same moved
/// ground as a session opened on the document as it was, and the ground is a whole build's.
/// Settling stands on the firm ground: one that held the stockpile already let the pile slump
/// again with every heap put on the pad, 150 m away.
#[test]
fn a_quarry_s_build_script_moves_the_ground_as_sessions_opened_on_each_step_do() {
    let mut s = Session::new(World::new("Quarry", 21));
    let mut puts = 0;
    for (n, (command, params)) in build_script().into_iter().enumerate() {
        if command != "soil.put" {
            run(&mut s, &command, params);
            continue;
        }
        let mut opened = Session::new(s.current_world().clone());
        run(&mut s, &command, params.clone());
        run(&mut opened, &command, params);
        let step = format!("step {n}, {command}");
        let (ran, fresh) = (s.current_world(), opened.current_world());
        let moved = |w: &World| -> Vec<gamecraft_world::SoilSample> {
            w.soil.iter().flat_map(|l| l.iter().cloned()).collect()
        };
        assert_eq!(moved(ran), moved(fresh), "{step}");
        assert_whole(&s, &step);
        puts += 1;
    }
    assert_eq!(puts, 4, "a stockpile and three heaps");
}

/// A settle that finds everything at rest changes nothing: not the ground, and its answer
/// tells the range of the ground with the moved soil on it. The scene of `gamecraft-wasmcheck`'s
/// `soil-dig-dump`: one tile, no road, a trench, a dump and a heap of clay. A rebuild of no
/// tile gave back the ground before the soil layer; the session kept its own, but the answer
/// said that the ground lay between 0 and 0 m, over a trench of -0.5 m and heaps of 1 m.
#[test]
fn a_settle_of_ground_at_rest_leaves_the_trench_and_the_heaps_where_they_are() {
    const POINTS: [[f64; 2]; 3] = [[8.0, -10.0], [-30.0, 20.0], [40.0, 40.0]];
    let mut s = Session::new(World::new("soil", 1));
    for (command, params) in [
        (
            "terrain.set",
            json!({"kind": "flat", "size_m": 128, "cell_m": 2, "height_m": 0}),
        ),
        (
            "soil.take",
            json!({"at": [8, -10], "radius_m": 4, "depth_m": 0.5}),
        ),
        (
            "soil.put",
            json!({"at": [40, 40], "volume_m3": 38, "soil": "earth", "spread_m": 3}),
        ),
        (
            "soil.put",
            json!({"at": [-30, 20], "volume_m3": 16, "soil": "clay"}),
        ),
    ] {
        run(&mut s, command, params);
    }
    let settle = json!({"at": [40, 40], "radius_m": 12});
    run(&mut s, "soil.settle", settle.clone());
    let heights = |s: &Session| {
        let ground = s.current_ground().unwrap();
        POINTS.map(|[x, z]| ground.field.height_at(x, z).unwrap())
    };
    let whole = s.current_world().build_ground().unwrap().unwrap();
    let want = POINTS.map(|[x, z]| whole.field.height_at(x, z).unwrap());
    assert!(want[0] < -0.4 && want[1] > 1.0 && want[2] > 0.5, "{want:?}");
    let answer = run(&mut s, "soil.settle", settle);
    assert_eq!(answer["moves"], 0, "{answer}");
    assert_eq!(heights(&s), want, "{answer}");
    let (lo, hi) = whole.field.height_range();
    assert_eq!(answer["min_height_m"], json!(f64::from(lo)), "{answer}");
    assert_eq!(answer["max_height_m"], json!(f64::from(hi)), "{answer}");
    assert_whole(&s, "a settle at rest");
}
