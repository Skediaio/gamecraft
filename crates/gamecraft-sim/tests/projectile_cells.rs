//! What a tick with many rounds in flight costs, over few and over many characters: the
//! flight of [`ROUNDS`] rounds over a crowd, counted (the characters a substep tests: a
//! number a machine can check) and timed (numbers for the report; asserted nowhere, since a
//! shared build server's clock is not).
//!
//! [`timings_of_a_tick_with_rounds_in_flight`] prints them; it is ignored, and its numbers mean
//! something in a release build:
//!
//! ```sh
//! cargo test --release -p gamecraft-sim --test projectile_cells -- --ignored --nocapture
//! ```

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_math::{Portable, Rng, rad_to_deg};
use gamecraft_sim::{EventKind, PROJECTILE_SUBSTEPS, Sim};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Launcher, Terrain, TerrainSource, World,
};
use std::time::{Duration, Instant};

/// The side of the world, metres.
const SIZE_M: f64 = 2048.0;
/// Rounds in flight.
const ROUNDS: usize = 200;
/// Half the side of the square the characters stand in, centred on the origin.
const CROWD_HALF_M: f64 = 300.0;
/// Where the guns stand in a row: south of the crowd (north is -Z), so the rounds cross it.
const GUNS_Z_M: f64 = 400.0;
/// Degrees the rounds are fired upwards: a hair above the heads in the middle of the crowd
/// (the apex is 0.4 m over the muzzle, a third of the way), so they cross it all at the height
/// of a body and land beyond it after about fifty ticks.
const PITCH_DEG: f64 = 0.2;
/// Ticks a timing steps.
const TICKS: u32 = 30;

/// A launcher on a post: one round, no spread, heard by nobody.
fn gun() -> Launcher {
    Launcher {
        muzzle_velocity_mps: 800.0,
        dispersion_mrad: 0.0,
        magazine: 1,
        reload_s: 0.0,
        max_flight_s: 60.0,
        sound_range_m: 0.0,
        ..Launcher::default()
    }
}

/// A flat world with `count` characters at random places and facings in the square of
/// [`CROWD_HALF_M`], without wind.
fn crowd(count: usize, seed: u64) -> World {
    let mut world = World::new("rounds over a crowd", 2026);
    world.terrain = Some(Terrain {
        size_m: SIZE_M,
        cell_m: 8.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world.environment.wind_speed_mps = 0.0;
    let mut rng = Rng::new(seed);
    for _ in 0..count {
        world
            .add_entity(EntityDraft {
                name: "bystander".into(),
                position: [
                    rng.range(-CROWD_HALF_M, CROWD_HALF_M),
                    0.0,
                    rng.range(-CROWD_HALF_M, CROWD_HALF_M),
                ],
                rotation_y_deg: rng.range(0.0, 360.0),
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    world
}

/// [`ROUNDS`] guns in a row at `z = GUNS_Z_M`, spread over the crowd's width: their ids.
fn add_guns(world: &mut World) -> Vec<EntityId> {
    (0..ROUNDS)
        .map(|i| {
            let x = -CROWD_HALF_M + 2.0 * CROWD_HALF_M * (i as f64 + 0.5) / ROUNDS as f64;
            world
                .add_entity(EntityDraft {
                    name: "gun".into(),
                    position: [x, 0.0, GUNS_Z_M],
                    components: vec![Component::Launcher(gun())],
                    ..EntityDraft::default()
                })
                .unwrap()
        })
        .collect()
}

/// Fires every gun once, at a random place in the crowd.
fn fire(sim: &mut Sim, guns: &[EntityId], seed: u64) {
    let mut rng = Rng::new(seed);
    for &gun in guns {
        let [gx, _, gz] = sim.world().entity(gun).unwrap().position;
        let to = [
            rng.range(-CROWD_HALF_M, CROWD_HALF_M),
            rng.range(-CROWD_HALF_M, CROWD_HALF_M),
        ];
        let yaw_deg = rad_to_deg(-(to[0] - gx).patan2(-(to[1] - gz)));
        sim.fire(gun, Some(yaw_deg), Some(PITCH_DEG)).unwrap();
    }
    assert_eq!(sim.projectiles().len(), ROUNDS, "every round is in flight");
}

/// Milliseconds per call.
fn per_tick(ticks: u32, elapsed: Duration) -> f64 {
    elapsed.as_secs_f64() * 1000.0 / f64::from(ticks)
}

/// What a tick with the rounds in flight over `characters` characters costs: the time of a
/// tick without any, the time of a tick with them, how many stay in flight, and how many
/// characters their substeps test.
fn timed(characters: usize, seed: u64) {
    let mut world = crowd(characters, seed);
    let guns = add_guns(&mut world);
    let mut sim = Sim::new(world).unwrap();
    // One tick for the bodies to find the ground, then the tick without rounds.
    sim.step(1);
    let start = Instant::now();
    sim.step(TICKS);
    let quiet = per_tick(TICKS, start.elapsed());

    fire(&mut sim, &guns, seed ^ 0xF00D);
    let tests_before = sim.character_tests();
    let (mut substeps, mut hits) = (0u64, 0usize);
    let mut first = 0usize;
    let mut last = 0usize;
    let start = Instant::now();
    for tick in 0..TICKS {
        let flying = sim.projectiles().len();
        if tick == 0 {
            first = flying;
        }
        last = flying;
        substeps += flying as u64 * u64::from(PROJECTILE_SUBSTEPS);
        sim.step(1);
        hits += sim
            .take_events()
            .iter()
            .filter(|e| matches!(e.kind, EventKind::Hit { .. }))
            .count();
    }
    let busy = per_tick(TICKS, start.elapsed());
    let tests = sim.character_tests() - tests_before;
    println!(
        "{characters} characters, a tick with {ROUNDS} rounds in flight: {busy:.3} ms (without \
         rounds {quiet:.3} ms); {first} to {last} rounds in flight over {TICKS} ticks, {hits} \
         hits, {substeps} substeps; {:.2} characters tested per substep ({tests} tests)",
        tests as f64 / substeps as f64
    );
    assert!(substeps > 0, "the rounds flew");
}

/// What the flight of a tick costs over 100 and over 1000 characters, for the report.
#[test]
#[ignore = "a release bench: prints what a tick with 200 rounds in flight costs"]
fn timings_of_a_tick_with_rounds_in_flight() {
    for characters in [100, 1000] {
        timed(characters, 7);
    }
}
