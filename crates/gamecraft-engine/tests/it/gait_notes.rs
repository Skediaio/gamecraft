//! The notes of how every character moved (`Session::gaits`) are taken only for a host that
//! asked for them, go along with a running world that is saved, loaded or handed over, and
//! change nothing of the simulation. [`what_the_notes_cost_five_hundred_walkers`] prints what
//! they cost; its numbers are asserted nowhere (a shared build server's clock is not stable), so
//! it is ignored, and they mean something in a release build:
//!
//! ```sh
//! cargo test --release -p gamecraft-engine --test it gait_notes:: -- --ignored --nocapture
//! ```

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(clippy::unwrap_used, clippy::indexing_slicing)]

use gamecraft_engine::{GaitRun, Session};
use gamecraft_world::{Character, Component, EntityDraft, Terrain, TerrainSource, World};
use serde_json::json;
use std::time::Instant;

/// `n` characters on flat ground, playing: each walks sideways round a point it keeps facing, so
/// it turns, and its velocity changes, on every tick.
fn circling(n: usize, notes: bool) -> Session {
    let mut world = World::new("circling", 1);
    world.terrain = Some(Terrain {
        size_m: 512.0,
        cell_m: 8.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let place = |i: usize| {
        (
            (i % 25) as f64 * 14.0 - 170.0,
            (i / 25) as f64 * 14.0 - 170.0,
        )
    };
    let mut ids = Vec::new();
    for i in 0..n {
        let (x, z) = place(i);
        ids.push(
            world
                .add_entity(EntityDraft {
                    name: format!("Walker {i}"),
                    position: [x, 0.0, z],
                    components: vec![Component::Character(Character::default())],
                    ..EntityDraft::default()
                })
                .unwrap(),
        );
    }
    let mut session = Session::new(world);
    session.keep_gaits(notes);
    session.run("sim.start", &json!({})).unwrap();
    for (i, id) in ids.iter().enumerate() {
        let (x, z) = place(i);
        session
            .run(
                "sim.input",
                &json!({"entity": id.0, "right": 1, "face": [x, z - 3.0]}),
            )
            .unwrap();
    }
    session
}

fn step(session: &mut Session, ticks: u32) -> serde_json::Value {
    session.run("sim.step", &json!({"ticks": ticks})).unwrap()
}

/// How many ticks are noted, over every character.
fn noted(session: &Session) -> u64 {
    session
        .gaits()
        .values()
        .flat_map(|t| &t.runs)
        .map(|r| u64::from(r.ticks))
        .sum()
}

#[test]
fn only_a_host_that_asks_has_the_gaits_noted_and_the_hash_is_the_same() {
    let mut without = circling(3, false);
    let mut with = circling(3, true);
    let (a, b) = (step(&mut without, 30), step(&mut with, 30));
    assert_eq!(a["hash"], b["hash"], "the notes are the picture's alone");
    assert_eq!(noted(&without), 0, "nobody asked");
    assert_eq!(noted(&with), 90);
    assert_eq!(without.gaits().len(), 3, "a track each, with nothing in it");

    with.keep_gaits(false);
    assert_eq!(noted(&with), 0, "let go of at once");
    with.keep_gaits(true);
    step(&mut with, 5);
    assert_eq!(noted(&with), 15, "from where they were asked for");
}

#[test]
fn a_loaded_game_has_its_gaits_noted_as_the_session_it_loads_into() {
    let mut played = circling(2, true);
    step(&mut played, 40);
    let save = played.run("sim.save", &json!({})).unwrap();
    for notes in [true, false] {
        let mut session = Session::new(played.document().clone());
        session.keep_gaits(notes);
        session.run("sim.load", &json!({"save": save})).unwrap();
        assert_eq!(noted(&session), if notes { 80 } else { 0 });
        if notes {
            assert_eq!(session.gaits(), played.gaits());
        }
        step(&mut session, 1);
        assert_eq!(noted(&session), if notes { 82 } else { 0 });
    }
}

#[test]
fn a_running_world_another_session_steps_is_noted_for_the_one_that_shows_it() {
    let mut shown = circling(1, true);
    let mut stepping = circling(1, false);
    shown.take_running_from(&mut stepping);
    for _ in 0..4 {
        shown.swap_running(&mut stepping);
        step(&mut stepping, 1);
        shown.swap_running(&mut stepping);
    }
    assert_eq!(noted(&shown), 4);
}

#[test]
#[ignore = "a measurement: run it in a release build and read what it prints"]
fn what_the_notes_cost_five_hundred_walkers() {
    let mut without = circling(500, false);
    let mut with = circling(500, true);
    // Past the point where the tracks are full, so that letting go of the oldest is in it.
    let (blocks, ticks) = (60, 60);
    let mut ms = [Vec::new(), Vec::new()];
    for block in 0..blocks {
        // Taking turns at who goes first.
        for k in [block % 2, 1 - block % 2] {
            let session = if k == 0 { &mut without } else { &mut with };
            let t = Instant::now();
            session
                .run("sim.step", &json!({"ticks": ticks, "hash": false}))
                .unwrap();
            ms[k].push(t.elapsed().as_secs_f64() * 1000.0 / f64::from(ticks));
        }
    }
    let [off, on] = ms.map(|mut of| {
        of.sort_by(f64::total_cmp);
        of[of.len() / 2]
    });
    println!(
        "500 walking, turning characters, median of {blocks} blocks of {ticks} ticks: without \
         the notes {off:.3} ms a tick ({:.0} ticks/s), with them {on:.3} ms ({:.0} ticks/s): \
         {:+.2} %",
        1000.0 / off,
        1000.0 / on,
        (on / off - 1.0) * 100.0
    );
    let gaits = with.gaits();
    let runs: usize = gaits.values().map(|t| t.runs.len()).sum();
    let most = gaits.len() * gamecraft_engine::GAIT_RUNS_MAX * std::mem::size_of::<GaitRun>();
    println!(
        "{runs} runs of {} bytes kept: {:.1} MB; full tracks are {:.1} MB",
        std::mem::size_of::<GaitRun>(),
        (runs * std::mem::size_of::<GaitRun>()) as f64 / 1e6,
        most as f64 / 1e6
    );
}
