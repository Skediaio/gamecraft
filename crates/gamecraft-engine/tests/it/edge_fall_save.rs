//! The bound of a settling is part of the state: a simulation saved while a body settles and
//! loaded again (a replay from tick 0) rests the body on the tick the uninterrupted run does,
//! with the same hash (`docs/decisions.md`, 2026-12-27, *a settling is bounded*).

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_engine::Session;
use gamecraft_sim::collapse::FallStage;
use gamecraft_world::World;
use serde_json::{Value, json};

fn ok(s: &mut Session, c: &str, p: Value) -> Value {
    let r = s.run(c, &p);
    r.unwrap_or_else(|e| panic!("{c} {p}: {e}"))
}

/// A flat terrain of 64 m with one man at its east edge, facing it: downed by a command, his
/// body swings towards the edge and settles there.
fn at_the_edge() -> Session {
    let mut s = Session::new(World::new("The edge", 7));
    ok(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 64, "cell_m": 1}),
    );
    ok(
        &mut s,
        "entity.add",
        json!({"name": "Man", "at": [30.8, 0], "rotation_y_deg": 270, "components": [
            {"type": "character", "collapse": {}},
            {"type": "health", "max": 100, "current": 100}]}),
    );
    s
}

fn down(s: &mut Session) {
    ok(
        s,
        "entity.set_component",
        json!({"id": "Man", "component": {"type": "health", "max": 100, "current": 0}}),
    );
}

/// Steps `s` until the man rests (and says so) or for `most` ticks; the ticks it took and the
/// hash at the end.
fn to_rest(s: &mut Session, most: u64) -> (u64, String) {
    let mut ticks = 0;
    while ticks < most {
        ok(s, "sim.step", json!({"ticks": 1}));
        ticks += 1;
        if s.live().is_some_and(|sim| {
            sim.all_fallen()
                .values()
                .any(|f| f.rested && f.stage == FallStage::Resting)
        }) {
            break;
        }
    }
    let hash = ok(s, "sim.state", json!({}));
    (ticks, hash["hash"].as_str().unwrap_or("").to_owned())
}

/// Saved on tick 20 of the settling and loaded again, the body rests on the same tick, with
/// the same hash, as the run that went through.
#[test]
fn a_settling_saved_and_loaded_rests_on_the_same_tick_with_the_same_hash() {
    let mut through = at_the_edge();
    ok(&mut through, "sim.start", json!({}));
    ok(&mut through, "sim.step", json!({"ticks": 1}));
    down(&mut through);
    // Into the settling: the swing takes a tick or so.
    let mut settle_ticks = 0;
    while settle_ticks < 400 {
        ok(&mut through, "sim.step", json!({"ticks": 1}));
        if through.live().is_some_and(|sim| {
            sim.all_fallen()
                .values()
                .any(|f| f.stage == FallStage::Settling)
        }) {
            settle_ticks += 1;
            if settle_ticks == 20 {
                break;
            }
        }
    }
    let save = ok(&mut through, "sim.save", json!({}));
    let (ticks_through, hash_through) = to_rest(&mut through, 1000);

    let mut loaded = Session::new(World::new("The edge", 7));
    ok(&mut loaded, "sim.load", json!({"save": save}));
    let (ticks_loaded, hash_loaded) = to_rest(&mut loaded, 1000);
    println!(
        "through: {ticks_through} ticks after the save, hash {hash_through}; loaded: \
         {ticks_loaded} ticks, hash {hash_loaded}"
    );
    assert_eq!(
        through
            .live()
            .and_then(|sim| sim.fallen(man(&through)))
            .map(|f| f.stage),
        Some(FallStage::Resting)
    );
    assert_eq!(ticks_loaded, ticks_through);
    assert_eq!(hash_loaded, hash_through);
}

/// The man's id.
fn man(s: &Session) -> gamecraft_world::EntityId {
    s.live()
        .unwrap()
        .world()
        .entities()
        .find(|e| e.name == "Man")
        .map(|e| e.id)
        .unwrap()
}
