//! What a tick with rounds in flight costs, measured: medians and worst ticks over hundreds of
//! ticks after a warm-up. Nothing here is asserted on (a clock on a shared machine is no
//! oracle; the counts of `projectile_cells.rs` are), so every test is ignored. In release, on
//! one core:
//!
//! ```sh
//! taskset -c 2 cargo test --release -p gamecraft-sim --test it round_cost -- --ignored --nocapture --test-threads=1
//! ```

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::hint::black_box;
use std::time::Instant;

use gamecraft_math::Rng;
use gamecraft_sim::Sim;
use gamecraft_sim::ballistics::{self, Flight};
use gamecraft_sim::index::SpatialIndex;
use gamecraft_sim::ray;
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Launcher, Shape, Terrain, TerrainSource, World,
};

/// Flat ground with `men` characters and 100 walls strewn over 200 m, and 200 launchers in a
/// row south of them.
fn scene(men: usize) -> (World, Vec<EntityId>) {
    let mut world = World::new("round cost", 5);
    world.terrain = Some(Terrain {
        size_m: 1024.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    let mut rng = Rng::new(6);
    let mut place = |world: &mut World, component: Component| {
        let position = [rng.range(-100.0, 100.0), 0.0, rng.range(-100.0, 100.0)];
        world
            .add_entity(EntityDraft {
                position,
                components: vec![component],
                ..EntityDraft::default()
            })
            .unwrap();
    };
    for _ in 0..men {
        place(
            &mut world,
            Component::Character(crate::common::at_rest(Character::default())),
        );
    }
    for _ in 0..100 {
        place(
            &mut world,
            Component::Shape(Shape {
                size: [3.0, 1.2, 0.3],
                solid: true,
                ..Shape::default()
            }),
        );
    }
    let guns = (0..200)
        .map(|i| {
            let launcher = Launcher {
                muzzle_velocity_mps: 800.0,
                dispersion_mrad: 0.0,
                magazine: 1,
                reload_s: 0.0,
                max_flight_s: 60.0,
                sound_range_m: 0.0,
                ..Launcher::default()
            };
            world
                .add_entity(EntityDraft {
                    position: [f64::from(i) - 100.0, 0.0, 200.0],
                    components: vec![Component::Launcher(launcher)],
                    ..EntityDraft::default()
                })
                .unwrap()
        })
        .collect();
    (world, guns)
}

fn median_and_worst(mut ms: Vec<f64>) -> String {
    ms.sort_by(f64::total_cmp);
    format!(
        "median {:.3} ms, worst {:.3} ms of {} ticks",
        ms[ms.len() / 2],
        ms[ms.len() - 1],
        ms.len()
    )
}

#[test]
#[ignore = "a measurement, not a check"]
fn round_cost_of_two_hundred_ordinary_rounds() {
    for men in [100, 1000] {
        let (world, guns) = scene(men);
        let mut sim = Sim::new(world).unwrap();
        sim.step(60);
        let quiet: Vec<f64> = (0..240).map(|_| tick(&mut sim)).collect();
        println!("{men} men, no round: {}", median_and_worst(quiet));
        let (mut busy, mut flew) = (Vec::new(), 0);
        for volley in 0..8 {
            for gun in &guns {
                sim.fire(*gun, Some(0.0), Some(0.4)).unwrap();
            }
            for _ in 0..40 {
                flew += sim.projectiles().len();
                let ms = tick(&mut sim);
                // The first volley warms up.
                if volley > 0 {
                    busy.push(ms);
                }
            }
            sim.step(200);
            sim.take_events();
        }
        println!(
            "{men} men, {} rounds a tick: {}",
            flew / 320,
            median_and_worst(busy)
        );
    }
}

fn tick(sim: &mut Sim) -> f64 {
    let from = Instant::now();
    sim.step(1);
    from.elapsed().as_secs_f64() * 1000.0
}

/// The parts of a substep of a round in free air, each called alone many times, nanoseconds.
#[test]
#[ignore = "a measurement, not a check"]
fn round_cost_of_the_parts_of_a_substep() {
    // No characters: a round does not look for them here (`gamecraft_sim::cells` does).
    let (world, _) = scene(0);
    let sim = Sim::new(world.clone()).unwrap();
    let heights = sim.heights().unwrap();
    let index = SpatialIndex::build(&world);
    let mut rng = Rng::new(7);
    let flights: Vec<([f64; 3], [f64; 3])> = (0..4096)
        .map(|_| {
            let at = [
                rng.range(-100.0, 100.0),
                rng.range(3.0, 60.0),
                rng.range(-100.0, 100.0),
            ];
            let to = [
                rng.range(-1.0, 1.0),
                rng.range(-1.0, 1.0),
                rng.range(-1.0, 1.0),
            ];
            (at, ray::normalize(to).unwrap())
        })
        .collect();
    let time = |what: &str, work: &dyn Fn([f64; 3], [f64; 3])| {
        let from = Instant::now();
        for _ in 0..100 {
            for (at, dir) in &flights {
                work(black_box(*at), black_box(*dir));
            }
        }
        let ns = from.elapsed().as_secs_f64() * 1e9 / (100.0 * flights.len() as f64);
        println!("{what}: {ns:.0} ns");
    };
    let len = 300.0 / 480.0;
    let air = ballistics::air_at(&world.environment, Some(0.0), [0.0, 5.0, 0.0]);
    time("the height under it", &|at, _| {
        black_box(heights.height_at(at[0], at[2]));
    });
    time("the air", &|at, _| {
        black_box(ballistics::air_at(&world.environment, Some(0.0), at));
    });
    time("the drag and the step", &|at, dir| {
        let flight = Flight {
            position: at,
            velocity: dir.map(|d| d * 300.0),
        };
        black_box(ballistics::advance(flight, 200.0, &air));
    });
    time("the ray against the ground", &|at, dir| {
        black_box(heights.raycast(at, dir, len));
    });
    // Without the ground: the walk of the grid and what it finds.
    time("the grid walk and its solids", &|at, dir| {
        let cast = ray::cast_in(&world, None, Some(&index), at, dir, len, |_| false);
        black_box(cast);
    });
}
