//! What a layer of thin rain water costs a step, by count (AGENTS.md rule 18) and by time
//! (a number for the report, not asserted: a shared build server's clock is not one).
//!
//! The case (`docs/decisions.md`, 2026-12-27: *A layer of thin films is passed over once a
//! step*): full rain on a flat world 8 km wide whose ground takes none of it. The rain's
//! sweep makes the layer's 32,768 cells within seconds, all over the map, and each gives to
//! its four neighbours; after 15 s nearly all of them hold 2 to 5 mm of water, more than the
//! film (2 mm, below which nothing flows) and less than is drawn (5 mm). Every face between
//! two of them carries a thimbleful at every step, for as long as the rain falls and for two
//! minutes after it, until the films have dried. A step of that layer goes through its cells
//! once, to write back what changed; it does not copy them out, find their neighbours or
//! look for empty ones again when the cells are those of the step before.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::{RAIN_VISITS_PER_STEP, RUNOFF_STEP_TICKS, Runoff, Sim, TICK_HZ, Work};
use gamecraft_world::{Material, Terrain, TerrainSource, World, limits::RUNOFF_FILM_M};
use std::time::Instant;

/// Water from this deep is drawn (`gamecraft-render`, `runoff::DRAWS_FROM_M`).
const DRAWN_FROM_M: f64 = 0.005;

/// A material of a world under the name of one of the engine's surfaces.
fn material() -> Material {
    Material {
        spall: None,
        effect: None,
        resistance_mpa: 5.0,
        hard: false,
        ricochet_deg: 0.0,
        deflect_mrad_per_m: 0.0,
        density_kg_m3: Some(1600.0),
        wear: None,
    }
}

/// A flat world 8 km wide of asphalt, which takes no water, at `rain`.
fn wide(rain: f64) -> World {
    let mut world = World::new("wide", 1);
    world.terrain = Some(Terrain {
        size_m: 8192.0,
        cell_m: 8.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        material: Some("asphalt".to_owned()),
        ..Terrain::default()
    });
    world.materials.insert("asphalt".to_owned(), material());
    world.environment.rain = rain;
    world
}

/// The rain of the running world, as a game master's command sets it.
fn rain(sim: &mut Sim, rain: f64) {
    let mut world = sim.world().clone();
    world.environment.rain = rain;
    sim.replace_world(world).unwrap();
}

/// How the films stand: the least and the most held in a cell, how many cells hold less than
/// the film, and how many hold enough to be drawn.
fn films(sim: &Sim) -> (f64, f64, usize, usize) {
    let (mut least, mut most) = (f64::INFINITY, 0.0_f64);
    let (mut under_film, mut drawn) = (0, 0);
    for read in sim.runoff().read() {
        least = least.min(read.depth_m);
        most = most.max(read.depth_m);
        under_film += usize::from(read.depth_m < RUNOFF_FILM_M);
        drawn += usize::from(read.depth_m >= DRAWN_FROM_M);
    }
    (least, most, under_film, drawn)
}

/// A tick that stepped the layer: the work of the step and the time of the tick, ms.
struct Stepped {
    work: Work,
    ms: f64,
}

/// `ticks` ticks: each that stepped the layer with its work and its time, and the times of
/// the others, ms.
fn play(sim: &mut Sim, ticks: u32) -> (Vec<Stepped>, Vec<f64>) {
    let (mut stepped, mut other) = (Vec::new(), Vec::new());
    for _ in 0..ticks {
        let from = Instant::now();
        sim.step(1);
        let ms = from.elapsed().as_secs_f64() * 1000.0;
        let tick = sim.tick_work();
        if tick.runoff_visits > 0 || tick.runoff_cells > 0 {
            stepped.push(Stepped {
                work: sim.runoff().work(),
                ms,
            });
        } else {
            other.push(ms);
        }
    }
    (stepped, other)
}

/// The most of every count over the steps.
fn utmost<'a>(steps: impl IntoIterator<Item = &'a Stepped>) -> Work {
    let mut utmost = Work::default();
    for step in steps {
        let work = step.work;
        utmost.cells = utmost.cells.max(work.cells);
        utmost.edges = utmost.edges.max(work.edges);
        utmost.fluxes = utmost.fluxes.max(work.fluxes);
        utmost.visits = utmost.visits.max(work.visits);
        utmost.lookups = utmost.lookups.max(work.lookups);
        utmost.probes = utmost.probes.max(work.probes);
        utmost.flowed = utmost.flowed.max(work.flowed);
        utmost.passes = utmost.passes.max(work.passes);
    }
    utmost
}

/// How the times `of` spread, ms: the middle, a tenth from either end and the worst. The time
/// of a step is not one number on a shared machine, so a line says how it spreads.
fn spread(of: &[f64]) -> String {
    let mut sorted = of.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let at = |share: f64| {
        let i = ((sorted.len() as f64) * share) as usize;
        sorted.get(i.min(sorted.len().saturating_sub(1))).copied()
    };
    let none = sorted.is_empty();
    format!(
        "middle {:.2}, a tenth of them under {:.2}, a tenth over {:.2}, the least {:.2}, the \
         worst {:.2} ms{}",
        at(0.5).unwrap_or(0.0),
        at(0.1).unwrap_or(0.0),
        at(0.9).unwrap_or(0.0),
        sorted.first().copied().unwrap_or(0.0),
        at(1.0).unwrap_or(0.0),
        if none { " (no step)" } else { "" }
    )
}

/// The counts of `work` on one line.
fn counts(work: &Work) -> String {
    format!(
        "cells {}, faces {}, fluxes {}, visits {}, lookups {}, probes {}, flowed {}, passed \
         over {}",
        work.cells,
        work.edges,
        work.fluxes,
        work.visits,
        work.lookups,
        work.probes,
        work.flowed,
        work.passes
    )
}

/// A simulation of the case, 15 s into the rain: the layer full, its films spread.
fn full_of_films() -> Sim {
    let mut sim = Sim::new(wide(1.0)).unwrap();
    sim.step(15 * TICK_HZ);
    sim
}

/// The case, counted and timed: 100 steps of the layer while it rains, then the drying
/// after the rain, timed until the last film is gone.
#[test]
fn a_full_layer_of_films_is_counted_and_timed() {
    let mut sim = full_of_films();
    let held = sim.runoff().len();
    assert_eq!(held, Runoff::cap(), "the layer is full");
    let (least, most, under_film, drawn) = films(&sim);
    println!(
        "COUNT the full layer 15 s into the rain: {held} cells holding {:.4} to {:.4} mm; \
         {under_film} hold less than the film, {drawn} enough to be drawn",
        least * 1000.0,
        most * 1000.0
    );

    // 100 steps of the layer under rain.
    #[cfg(feature = "profile")]
    let stages = stages::start();
    let (stepping, other) = play(&mut sim, 100 * RUNOFF_STEP_TICKS as u32);
    #[cfg(feature = "profile")]
    stages::say(&stages, stepping.len());
    let ms: Vec<f64> = stepping.iter().map(|step| step.ms).collect();
    println!(
        "COUNT under rain the most cells that gave way in a step for water that was placed or \
         spread: {}",
        utmost(&stepping).gave_way
    );
    println!(
        "TIME under rain, {} steps of the layer: {}; the ticks between them, {}; {}",
        stepping.len(),
        spread(&ms),
        spread(&other),
        counts(&utmost(&stepping))
    );
    assert!(
        utmost(&stepping).visits <= RAIN_VISITS_PER_STEP,
        "{}",
        counts(&utmost(&stepping))
    );

    // The rain stops: the films dry into the air, the cells fall below the film one by one,
    // and the layer empties. Timed until it is empty.
    rain(&mut sim, 0.0);
    #[cfg(feature = "profile")]
    let stages = stages::start();
    let mut ticks = 0u32;
    let mut stepping = Vec::new();
    while !sim.runoff().is_empty() {
        let (more, _) = play(&mut sim, RUNOFF_STEP_TICKS as u32 * 10);
        ticks += RUNOFF_STEP_TICKS as u32 * 10;
        stepping.extend(more);
        assert!(
            ticks < 10 * 60 * TICK_HZ,
            "the films dry within ten minutes"
        );
    }
    #[cfg(feature = "profile")]
    stages::say(&stages, stepping.len());
    let ms: Vec<f64> = stepping.iter().map(|step| step.ms).collect();
    println!(
        "TIME after the rain: the layer emptied {} s after the rain stopped, {} steps of it; \
         {}; {}",
        ticks / TICK_HZ,
        stepping.len(),
        spread(&ms),
        counts(&utmost(&stepping))
    );
    // How the drying goes: every tenth of it, the cells held, how many of them the flow
    // looked at, and the middle time of the steps around it.
    for share in [0, 1, 2, 3, 4, 5, 6, 7, 8, 9] {
        let at = (stepping.len() * share / 10).min(stepping.len().saturating_sub(1));
        let Some(step) = stepping.get(at) else {
            continue;
        };
        let around: Vec<f64> = stepping
            .iter()
            .skip(at.saturating_sub(15))
            .take(30)
            .map(|step| step.ms)
            .collect();
        println!(
            "TIME   a tenth into the drying: {} cells held, {} flowed, {} passed over, the \
             steps around it {}",
            step.work.cells,
            step.work.flowed,
            step.work.passes,
            spread(&around)
        );
    }
    assert_eq!(
        utmost(&stepping).cells,
        held,
        "no cell left before the rain stopped"
    );
}

/// The count gate (AGENTS.md rule 18): the layer full of films under rain, as above. It is
/// at its cap, so the rain makes no cell, and on asphalt nothing soaks or dries while it
/// rains, so no cell leaves: the cells of every step are those of the step before. A step
/// then goes through them once, to write back what the flow moved, and does not copy them
/// out of the map of cells, find their neighbours again, or go through them for the empty
/// ones.
#[test]
fn a_step_of_a_layer_whose_cells_did_not_change_passes_over_them_once() {
    let mut sim = full_of_films();
    let (stepping, _) = play(&mut sim, 10 * RUNOFF_STEP_TICKS as u32);
    let most = utmost(&stepping);
    println!(
        "COUNT {} steps of a full layer at its cap under rain: {}",
        stepping.len(),
        counts(&most)
    );
    assert_eq!(stepping.len(), 10, "the layer steps every third tick");
    assert_eq!(most.cells, Runoff::cap(), "the layer is full");
    assert_eq!(most.visits, RAIN_VISITS_PER_STEP, "it rains on it");
    assert!(
        most.passes <= most.cells,
        "a step whose cells are those of the step before goes through them once: {}",
        counts(&most)
    );
}

/// Where the time of the layer's step goes, stage by stage (`cargo test --features
/// profile`).
#[cfg(feature = "profile")]
pub mod stages {
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    pub type Sums = Rc<RefCell<BTreeMap<&'static str, Duration>>>;

    /// Adds up the time of the stages of this thread's ticks from here on.
    pub fn start() -> Sums {
        let sums: Sums = Rc::default();
        let (into, mut last) = (sums.clone(), Instant::now());
        gamecraft_sim::profile::set_hook(Some(Box::new(move |stage| {
            let now = Instant::now();
            *into.borrow_mut().entry(stage).or_default() += now - last;
            last = Instant::now();
        })));
        sums
    }

    /// Prints the sums over the stages of the water layer as milliseconds a step of it, the
    /// largest first, and stops adding.
    pub fn say(sums: &Sums, steps: usize) {
        gamecraft_sim::profile::set_hook(None);
        let mut of: Vec<(&str, f64)> = sums
            .borrow()
            .iter()
            .filter(|(stage, _)| stage.starts_with("runoff: "))
            .map(|(stage, t)| (*stage, t.as_secs_f64() * 1000.0 / steps.max(1) as f64))
            .collect();
        of.sort_by(|a, b| b.1.total_cmp(&a.1));
        for (stage, ms) in of {
            println!("TIME stage {stage}: {ms:.3} ms a step");
        }
    }
}
