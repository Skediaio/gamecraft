//! The water layer's step, pinned bit for bit (`docs/decisions.md`, 2026-12-26: *The water
//! layer steps over its cells in arrays*).
//!
//! The step was rewritten to do the same arithmetic in the same order without asking the map
//! of cells at every face, and to keep what a face to ground the layer does not hold finds
//! there. Nothing it computes may differ in a bit. Each case here folds the state hash of
//! every tick and the layer's ledger into one number, and the numbers were recorded with the
//! step as it was before: rain, run-off and drying on slopes, the terrain's edge, ground
//! that soaks, a water area, ground dug and filled under the water, a water that comes and
//! goes in a world taken over, and a snapshot put back.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_sim::{Sim, Work};
use gamecraft_world::soil::{Amount, Footprint};
use gamecraft_world::{
    Component, EntityDraft, GridHeights, Material, Terrain, TerrainLayer, TerrainSource, Water,
    World,
};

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

/// Ground that falls to the east and to the south with ridges across it, so water runs,
/// gathers behind the ridges and leaves over two edges: plain arithmetic, the same on every
/// platform.
fn hills(x: f64, z: f64) -> f64 {
    let ridge = ((x * 0.11 + z * 0.07).rem_euclid(3.0) - 1.5).abs() * 0.4;
    2.0 - 0.02 * x - 0.01 * z + ridge
}

/// A world 128 m square in samples of 2 m, of the ground `height` gives, made of `ground`,
/// with a layer of sand to dig in.
fn site(ground: &str, height: impl Fn(f64, f64) -> f64) -> World {
    let (size, sample) = (128.0, 2.0);
    let n = (size / sample) as usize + 1;
    let mut heights = Vec::with_capacity(n * n);
    for row in 0..n {
        for col in 0..n {
            let x = -0.5 * size + col as f64 * sample;
            let z = -0.5 * size + row as f64 * sample;
            heights.push(height(x, z));
        }
    }
    let mut world = World::new("pins", 7);
    world.terrain = Some(Terrain {
        size_m: size,
        cell_m: sample,
        source: TerrainSource::Grid {
            cols: n as u32,
            rows: n as u32,
            heights: GridHeights::from(heights),
        },
        layers: vec![TerrainLayer {
            name: "sand".into(),
            color: [0.8, 0.7, 0.5],
            roughness: 0.9,
            material: None,
            made_of: None,
        }]
        .into(),
        material: Some(ground.to_owned()),
        ..Terrain::default()
    });
    world.materials.insert(ground.to_owned(), material());
    // Rain twenty times the engine's, so that a shower of seconds runs.
    world.runoff = Some(gamecraft_world::Runoff {
        rain_m_per_s: Some(4.0e-4),
        ..gamecraft_world::Runoff::default()
    });
    world.environment.wetting_rate_per_s = Some(0.2);
    world.environment.drying_rate_per_s = Some(0.05);
    world
}

/// The fold of a run: the state hash of every tick, and at the end the layer's ledger and
/// how many cells it holds.
struct Fold(u64);

impl Fold {
    fn take(&mut self, bits: u64) {
        self.0 = (self.0.rotate_left(5) ^ bits).wrapping_mul(0x1000_0000_01b3);
    }

    fn play(&mut self, sim: &mut Sim, ticks: u32) {
        for _ in 0..ticks {
            sim.step(1);
            self.take(sim.state_hash());
        }
    }

    fn end(mut self, sim: &Sim) -> u64 {
        let ledger = sim.runoff().ledger();
        for value in [
            ledger.given_m3,
            ledger.soaked_m3,
            ledger.percolated_m3,
            ledger.evaporated_m3,
            ledger.spilled_m3,
            ledger.refused_m3,
            sim.runoff().on_grid_m3(),
        ] {
            self.take(value.to_bits());
        }
        self.take(sim.runoff().len() as u64);
        self.take(sim.runoff().revision());
        self.0
    }
}

fn rain(sim: &mut Sim, rain: f64) {
    let mut world = sim.world().clone();
    world.environment.rain = rain;
    sim.replace_world(world).unwrap();
}

/// Takes `depth_m` of the ground at the sample `at`, as `soil.take` does while a world plays.
fn dig(sim: &mut Sim, at: [f64; 2], depth_m: f64) {
    let mut next = sim.world().clone();
    let firm = next.build_ground().unwrap().unwrap().firm;
    next.soil_take(
        &Footprint::Disc {
            center: at,
            radius_m: 0.1,
            falloff: 0.0,
        },
        Amount::Depth(depth_m),
        firm.as_deref(),
    )
    .unwrap();
    sim.replace_world(next).unwrap();
}

/// Sets `volume_m3` of sand down round `center`, as `soil.put` does while a world plays.
fn fill(sim: &mut Sim, center: [f64; 2], volume_m3: f64) {
    let mut next = sim.world().clone();
    next.soil_put(
        &Footprint::Box {
            center,
            size_m: [6.0, 6.0],
            rotation_deg: 0.0,
            falloff: 0.0,
        },
        volume_m3,
        "sand",
    )
    .unwrap();
    sim.replace_world(next).unwrap();
}

fn pond(at: [f64; 3], level_m: f64) -> EntityDraft {
    EntityDraft {
        name: "Pond".into(),
        position: at,
        components: vec![Component::Water(Water {
            level_m,
            outline: vec![[-9.0, -9.0], [9.0, -9.0], [9.0, 9.0], [-9.0, 9.0]],
            ..Water::default()
        })],
        ..EntityDraft::default()
    }
}

/// Rain on hills of `ground`, the run-off to two edges, then the drying.
fn shower(ground: &str) -> (u64, usize, f64) {
    let mut sim = Sim::new(site(ground, hills)).unwrap();
    let mut fold = Fold(1);
    fold.play(&mut sim, 30);
    rain(&mut sim, 1.0);
    sim.pour_water([-40.0, -40.0], 6.0).unwrap();
    sim.pour_water([58.0, 30.0], 6.0).unwrap();
    fold.play(&mut sim, 1500);
    let (held, spilled) = (sim.runoff().len(), sim.runoff().ledger().spilled_m3);
    rain(&mut sim, 0.0);
    fold.play(&mut sim, 1500);
    (fold.end(&sim), held, spilled)
}

/// Rain and a pour on hills with a water area in the way; then the water area goes, and
/// later another comes where water stands, each in a world taken over.
fn waters() -> (u64, f64) {
    let mut world = site("asphalt", hills);
    world.add_entity(pond([10.0, 0.0, 10.0], 3.0)).unwrap();
    let mut sim = Sim::new(world).unwrap();
    let mut fold = Fold(2);
    rain(&mut sim, 0.6);
    sim.pour_water([-6.0, 6.0], 8.0).unwrap();
    fold.play(&mut sim, 600);
    let spilled = sim.runoff().ledger().spilled_m3;
    // The pond goes: the faces that dropped into it are ground again.
    let mut next = sim.world().clone();
    let id = next.entities().find(|e| e.name == "Pond").unwrap().id;
    next.remove_entity(id).unwrap();
    sim.replace_world(next).unwrap();
    fold.play(&mut sim, 450);
    // Another comes where water runs: the cells under it are spilt, the faces beside it drop.
    let mut next = sim.world().clone();
    next.add_entity(pond([-14.0, 0.0, -4.0], 3.6)).unwrap();
    sim.replace_world(next).unwrap();
    fold.play(&mut sim, 450);
    rain(&mut sim, 0.0);
    fold.play(&mut sim, 600);
    (fold.end(&sim), spilled)
}

/// A pour on flat ground, dug and filled under and beside the water while it runs.
fn digs() -> u64 {
    let mut world = site("asphalt", |_, _| 0.0);
    world.runoff = Some(gamecraft_world::Runoff {
        rain_m_per_s: Some(4.0e-4),
        evaporation_mps: Some(f64::MIN_POSITIVE),
        ..gamecraft_world::Runoff::default()
    });
    let mut sim = Sim::new(world).unwrap();
    let mut fold = Fold(3);
    sim.pour_water([2.0, 2.0], 12.0).unwrap();
    fold.play(&mut sim, 240);
    // Beside the sheet, where a face to ground the layer does not hold was looked at.
    dig(&mut sim, [22.0, 2.0], 0.6);
    dig(&mut sim, [2.0, -18.0], 0.4);
    fold.play(&mut sim, 240);
    // Under it.
    dig(&mut sim, [6.0, 2.0], 0.5);
    fold.play(&mut sim, 240);
    // A bank in the way, beside and under.
    fill(&mut sim, [-10.0, 2.0], 9.0);
    fold.play(&mut sim, 240);
    rain(&mut sim, 1.0);
    fold.play(&mut sim, 300);
    fold.end(&sim)
}

/// A shower played on from a snapshot, twice, with a dig beside the water on the way: the
/// copy put back goes the way the first went, with what it kept of its faces.
fn snapshot() -> (u64, u64) {
    let mut sim = Sim::new(site("grass", hills)).unwrap();
    rain(&mut sim, 1.0);
    sim.pour_water([-30.0, -30.0], 5.0).unwrap();
    sim.step(700);
    let kept = sim.clone();
    let way = |mut sim: Sim| {
        let mut fold = Fold(4);
        fold.play(&mut sim, 200);
        dig(&mut sim, [-22.0, -30.0], 0.5);
        fold.play(&mut sim, 300);
        fold.end(&sim)
    };
    (way(sim), way(kept))
}

#[test]
fn rain_run_off_and_drying_on_hills_of_asphalt_are_bit_for_bit_what_they_were() {
    let (fold, held, spilled) = shower("asphalt");
    println!("PIN asphalt {fold:#018x} held {held} spilled {spilled}");
    assert!(held > 500, "the rain stands in cells: {held}");
    assert!(spilled > 0.0, "water left over the terrain's edge");
    assert_eq!(fold, PIN_ASPHALT);
}

#[test]
fn rain_run_off_and_drying_on_hills_of_grass_are_bit_for_bit_what_they_were() {
    let (fold, held, spilled) = shower("grass");
    println!("PIN grass {fold:#018x} held {held} spilled {spilled}");
    assert!(held > 100, "the rain stands in cells: {held}");
    assert!(spilled > 0.0, "water left over the terrain's edge");
    assert_eq!(fold, PIN_GRASS);
}

#[test]
fn water_areas_that_come_and_go_are_bit_for_bit_what_they_were() {
    let (fold, spilled) = waters();
    println!("PIN waters {fold:#018x} spilled {spilled}");
    assert!(spilled > 0.0, "water ran into the pond");
    assert_eq!(fold, PIN_WATERS);
}

#[test]
fn ground_dug_and_filled_under_the_water_is_bit_for_bit_what_it_was() {
    let fold = digs();
    println!("PIN digs {fold:#018x}");
    assert_eq!(fold, PIN_DIGS);
}

#[test]
fn a_snapshot_put_back_goes_the_way_the_run_went() {
    let (first, again) = snapshot();
    println!("PIN snapshot {first:#018x}");
    assert_eq!(first, again, "the copy goes the same way");
    assert_eq!(first, PIN_SNAPSHOT);
}

/// The count gate (AGENTS.md rule 18), on worlds under full rain on ground that takes none of
/// it. Three maps, and what a step of the layer does in each, counted (`Work`):
///
/// - **8 km, the sheet alone**: the layer holds no cell of the rain since the sheet
///   (`docs/design/run-water.md`, *The sheet*); the step asks its map of cells for nothing,
///   and the sheet's for the cells the visits gave to, at most the visits; the sheet is gone
///   through once; the ground at the faces is known; nothing is weighed for the give-way rule.
/// - **720 m, the layer alone**: 32,400 cells of 4 m, under the cap by 368, so the rain fills
///   it as before the sheet, and every held cell takes the rain of its own area each step; a
///   step asks the map for the visits and for the cells they give to: at most twice the visits.
/// - **8 km, the full layer and the sheet**: 32,768 films as a kept run left them
///   (`common::kept_films`) and the sheet over the whole map, rain on every held cell. This is
///   the dearest step there is now: the layer's faces and flows as before the sheet, the
///   sheet's beside them, and no give-way pass (a film under 5 mm beside ground the layer
///   holds is not weighed). Its cost is said against the full layer of before, which was
///   32,768 cells, 130,912 faces and a give-way pass over some 30,000 films a step.
#[test]
fn a_step_under_rain_passes_over_the_sheet_once_and_asks_for_what_is_new_only() {
    for (size_m, whole, films) in [
        (8192.0, false, false),
        (720.0, true, false),
        (8192.0, false, true),
    ] {
        let mut world = World::new("wide", 1);
        world.terrain = Some(Terrain {
            size_m,
            cell_m: 8.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            material: Some("asphalt".to_owned()),
            ..Terrain::default()
        });
        world.materials.insert("asphalt".to_owned(), material());
        world.environment.rain = 1.0;
        if films {
            world.runoff = Some(gamecraft_world::Runoff {
                cells: common::kept_films(&[]),
                ..gamecraft_world::Runoff::default()
            });
        }
        let mut sim = Sim::new(world).unwrap();
        sim.step(600);
        let held = sim.runoff().len();
        let sheet = sim.runoff().sheet_len();
        if whole {
            assert_eq!(held, 32_400, "the layer holds every cell of the map");
            assert!(
                held <= gamecraft_sim::Runoff::cap(),
                "under the cap: {held}"
            );
            assert_eq!(sheet, 0, "a map the layer holds whole has no sheet");
        } else if films {
            assert_eq!(
                held,
                gamecraft_sim::Runoff::cap(),
                "the layer is at its cap"
            );
            assert_eq!(
                sheet, 16_384,
                "and the sheet holds every cell of the terrain"
            );
        } else {
            assert_eq!(held, 0, "the rain stands on the sheet, not on the layer");
            assert_eq!(sheet, 16_384, "the sheet holds every cell of the terrain");
        }
        let (mut most, mut most_sheet) = (Work::default(), Work::default());
        let mut films_weighed = 0;
        for _ in 0..30 {
            sim.step(1);
            let work = sim.runoff().work();
            most.cells = most.cells.max(work.cells);
            most.lookups = most.lookups.max(work.lookups);
            most.probes = most.probes.max(work.probes);
            most.edges = most.edges.max(work.edges);
            most.flowed = most.flowed.max(work.flowed);
            most.passes = most.passes.max(work.passes);
            most.visits = most.visits.max(work.visits);
            most_sheet.cells = most_sheet.cells.max(work.sheet_cells);
            most_sheet.passes = most_sheet.passes.max(work.sheet_passed);
            most_sheet.lookups = most_sheet.lookups.max(work.sheet_lookups);
            most_sheet.edges = most_sheet.edges.max(work.sheet_edges);
            most_sheet.flowed = most_sheet.flowed.max(work.sheet_flowed);
            films_weighed = films_weighed.max(work.films);
        }
        println!(
            "COUNT a step under rain on {size_m} m{}: the layer {held} cells and {} faces, {} \
             flowed, at most {} lookups in its map, {} probes of the ground, {} films weighed \
             for the give-way rule; the sheet {sheet} cells, passed over {}, {} faces, {} \
             flowed, {} lookups; {} visits",
            if films {
                ", the full layer beside it"
            } else {
                ""
            },
            most.edges,
            most.flowed,
            most.lookups,
            most.probes,
            films_weighed,
            most_sheet.passes,
            most_sheet.edges,
            most_sheet.flowed,
            most_sheet.lookups,
            most.visits,
        );
        let visits = gamecraft_sim::RAIN_VISITS_PER_STEP;
        // The layer's map is asked for the rain's visits only, and for the cells they give
        // to where it holds the map whole (720 m: 512, measured) or films the visits land on
        // (8 km: 256, the films are one cell in 128).
        assert!(
            most.lookups <= if whole { 2 * visits } else { visits },
            "a step asks the layer for what is new only: {}",
            most.lookups
        );
        assert!(
            most_sheet.lookups <= visits,
            "and the sheet for the cells the visits gave to: {}",
            most_sheet.lookups
        );
        assert!(
            most_sheet.passes <= gamecraft_world::limits::SHEET_CELLS_MAX,
            "the sheet is gone through once: {}",
            most_sheet.passes
        );
        assert_eq!(most.probes, 0, "the ground at the faces is known");
        if !films {
            assert_eq!(films_weighed, 0, "nothing is weighed for the give-way rule");
        }
        if films {
            // The full layer of before: 32,768 cells, 130,912 faces, 32,768 flowed a step at
            // rest under rain, and the give-way pass. The dearest step now is that layer and
            // the sheet's 16,384 cells, 33,024 faces and 16,384 flows beside it. The give-way
            // pass is still weighed over the films a kept run left (a film under 5 mm beside
            // held ground): counted, and bounded by what the full layer of before weighed.
            assert_eq!(most.cells, gamecraft_sim::Runoff::cap());
            // The layer's faces for the films a kept run left: 130,960 exactly. The full
            // square of 32,768 cells has 130,912 (4 a cell, less the map's edge);
            // `common::kept_films` spreads its 32,768 cells with holes between them, and
            // every hole shows the faces of the cells around it: 48 more.
            assert_eq!(most.edges, 130_960, "the layer's faces over the kept films");
            assert_eq!(most_sheet.cells, 16_384);
            assert!(
                films_weighed <= gamecraft_sim::Runoff::cap(),
                "the give-way pass weighs at most the layer's cells: {films_weighed}"
            );
            println!(
                "COUNT the dearest step, against the full layer of before: cells {} against \
                 32,768 (+50 %), faces {} against 130,912 (+25 %), flowed {} against \
                 32,768 (+50 %), the give-way pass {} films against some 30,000",
                most.cells + most_sheet.cells,
                most.edges + most_sheet.edges,
                most.flowed + most_sheet.flowed,
                films_weighed,
            );
        }
    }
}

const PIN_ASPHALT: u64 = 0xc606_190f_8316_df7e;
const PIN_GRASS: u64 = 0x743a_9418_b84e_c0d2;
const PIN_WATERS: u64 = 0x0c5d_9cbd_ff10_dab2;
const PIN_DIGS: u64 = 0x6bcf_b0cc_aff3_7e56;
const PIN_SNAPSHOT: u64 = 0xc5ef_50cd_991f_cda9;
