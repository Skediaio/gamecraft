//! What it costs to know who sees whom when many men fight: the pairs asked, the lines cast and
//! the entities they are tested against in every tick, and where the time of a tick goes (for
//! the report, not asserted: a shared build server's clock is not one).

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;
use std::time::Instant;

use crate::cover_load::{fight, middle_and_worst, town};
use gamecraft_sim::Sim;
use gamecraft_sim::perception::sight_work;
use gamecraft_world::{Component, Shape, ShapeKind, Terrain, TerrainSource, World};

/// The ticks a scene is measured over.
const TICKS: usize = 5 * 60;

/// An open field: the ground of the town and nothing on it.
pub fn open_field() -> World {
    let mut w = World::new("field", 5);
    w.terrain = Some(Terrain {
        size_m: 1024.0,
        cell_m: 8.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    w.environment.time_of_day_h = 12.0;
    w.environment.wind_speed_mps = 0.0;
    w
}

/// Gives every man a shape of his own, as a soldier of a game has a model.
pub fn embodied(w: &mut World) {
    let men: Vec<_> = w
        .entities()
        .filter(|e| e.character().is_some())
        .map(|e| e.id)
        .collect();
    for id in men {
        w.entity_mut(id)
            .unwrap()
            .set_component(Component::Shape(Shape {
                kind: ShapeKind::Box,
                size: [0.5, 1.8, 0.3],
                solid: false,
                ..Shape::default()
            }));
    }
}

/// The table: a tick in which nobody searches for cover, by part, with the counts of the work
/// of sight, for 20, 60 and 120 men and a quarter as many against them.
#[test]
#[ignore = "a measurement: minutes in a release build"]
fn where_a_quiet_tick_goes() {
    for scene in ["town", "field", "town, men with a shape"] {
        for men in [20, 60, 120] {
            let mut w = if scene == "field" {
                open_field()
            } else {
                town(false)
            };
            fight(&mut w, men);
            if scene.ends_with("shape") {
                embodied(&mut w);
            }
            let mut sim = Sim::new(w).unwrap();
            // Of the ticks without a search: milliseconds, pairs, lines, entities looked at.
            let mut quiet: Vec<[f64; 4]> = Vec::new();
            let mut parts: BTreeMap<&'static str, f64> = BTreeMap::new();
            #[cfg(feature = "profile")]
            let stages = crate::cover_load::stages::start();
            for _ in 0..TICKS {
                let before = sight_work();
                let from = Instant::now();
                sim.step(1);
                let ms = from.elapsed().as_secs_f64() * 1000.0;
                sim.take_events();
                sim.take_fired();
                let work = sight_work();
                #[cfg(feature = "profile")]
                let spent = crate::cover_load::stages::take(&stages);
                #[cfg(not(feature = "profile"))]
                let spent: BTreeMap<&'static str, f64> = BTreeMap::new();
                if sim.tick_work().cover_weighs > 0 {
                    continue;
                }
                quiet.push([
                    ms,
                    (work.asked - before.asked) as f64,
                    (work.lines - before.lines) as f64,
                    (work.looked - before.looked) as f64,
                ]);
                for (stage, ms) in spent {
                    *parts.entry(stage).or_default() += ms;
                }
            }
            #[cfg(feature = "profile")]
            gamecraft_sim::profile::set_hook(None);
            let of = |k: usize| middle_and_worst(quiet.iter().map(|t| t[k]).collect());
            println!(
                "SIGHT {scene}, {men} men: {} quiet ticks of {TICKS}, {:.2} ms (worst {:.2}); \
                 {} pairs, {} lines, {} looked at; hash {:016x}",
                quiet.len(),
                of(0).0,
                of(0).1,
                of(1).0,
                of(2).0,
                of(3).0,
                sim.state_hash()
            );
            let mut parts: Vec<_> = parts.into_iter().collect();
            parts.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (stage, ms) in parts.iter().take(12) {
                println!("SIGHT   {stage}: {:.3} ms", ms / quiet.len() as f64);
            }
        }
    }
}

/// How often each fight of [`what_a_tick_costs_on_a_busy_machine`] is run.
const ROUNDS: usize = 7;

/// A tick at the shortest time it took in any run: that time, what its searches for cover did,
/// and where the time went.
#[derive(Clone)]
struct Tick {
    ms: f64,
    lines: u64,
    places: u64,
    parts: BTreeMap<&'static str, f64>,
}

impl Default for Tick {
    fn default() -> Self {
        Tick {
            ms: f64::INFINITY,
            lines: 0,
            places: 0,
            parts: BTreeMap::new(),
        }
    }
}

/// The ticks of the first 10 s under fire, each at the shortest time of [`ROUNDS`] runs. A
/// fight is the same in every run, so what a tick took longer was the machine's other work.
#[test]
#[ignore = "a measurement: minutes in a release build"]
fn what_a_tick_costs_on_a_busy_machine() {
    for scene in ["town", "field", "town, men with a shape"] {
        for men in [20, 60, 120] {
            let mut w = if scene == "field" {
                open_field()
            } else {
                town(true)
            };
            fight(&mut w, men);
            if scene.ends_with("shape") {
                embodied(&mut w);
            }
            let mut ticks = vec![Tick::default(); 10 * 60];
            #[cfg(feature = "profile")]
            let stages = crate::cover_load::stages::start();
            for _ in 0..ROUNDS {
                let mut sim = Sim::new(w.clone()).unwrap();
                for tick in &mut ticks {
                    let from = Instant::now();
                    sim.step(1);
                    let ms = from.elapsed().as_secs_f64() * 1000.0;
                    sim.take_events();
                    sim.take_fired();
                    #[cfg(feature = "profile")]
                    let parts = crate::cover_load::stages::take(&stages);
                    #[cfg(not(feature = "profile"))]
                    let parts = BTreeMap::new();
                    if ms < tick.ms {
                        let work = sim.tick_work();
                        *tick = Tick {
                            ms,
                            lines: work.cover_rays,
                            places: work.cover_weighs,
                            parts,
                        };
                    }
                }
            }
            #[cfg(feature = "profile")]
            gamecraft_sim::profile::set_hook(None);
            for (what, of) in [
                ("quiet", (|t| t.places == 0) as fn(&Tick) -> bool),
                ("searching", |t| t.places > 0),
                ("over 16 ms", |t| t.ms > 16.0),
            ] {
                let some: Vec<&Tick> = ticks.iter().filter(|t| of(t)).collect();
                if some.is_empty() {
                    continue;
                }
                let late = some.iter().filter(|t| t.ms > 16.0).count();
                let of = |value: fn(&Tick) -> f64| {
                    middle_and_worst(some.iter().map(|t| value(t)).collect())
                };
                let (ms, lines, places) = (
                    of(|t| t.ms),
                    of(|t| t.lines as f64),
                    of(|t| t.places as f64),
                );
                println!(
                    "TICK {scene}, {men} men, {what}: {} ticks, median {:.2} ms, worst {:.2}, \
                     {late} over 16 ms; lines for cover {} (most {}), places {} (most {})",
                    some.len(),
                    ms.0,
                    ms.1,
                    lines.0,
                    lines.1,
                    places.0,
                    places.1
                );
                let mut parts: BTreeMap<&'static str, f64> = BTreeMap::new();
                for (stage, ms) in some.iter().flat_map(|t| &t.parts) {
                    *parts.entry(stage).or_default() += ms / some.len() as f64;
                }
                let mut parts: Vec<_> = parts.into_iter().collect();
                parts.sort_by(|a, b| b.1.total_cmp(&a.1));
                for (stage, ms) in parts.iter().take(6) {
                    println!("PART   {what}, {stage}: {ms:.2} ms");
                }
            }
        }
    }
}
