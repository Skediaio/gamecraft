//! Rain on maps of three sizes, by numbers (`docs/decisions.md`, 2026-12-27: *the rain itself
//! fills the cap in 2 s, and 92 % of it is refused*).
//!
//! The rain's sweep visits at most [`RAIN_VISITS_PER_STEP`] cells a step, and a visit gives
//! the rain of a whole sweep at once (`docs/design/run-water.md`, *The sweep*). On 8 km a
//! sweep is 16,384 steps, so a cell gets 16 mm in one visit; the layer is at its cap within
//! seconds, and from then on nearly every visit is refused and its water is lost. The size of
//! the map decides how wet it is. The same flat asphalt, which takes no water, under the same
//! full rain on 512 m, 2 km and 8 km: after 10, 60 and 600 s the mean depth of the water
//! standing over the terrain, the rain refused, the cells the layer holds, and the most water
//! one visit gave. The 512 m map holds every cell of its terrain in the layer (16,384 of the
//! 32,768 the cap allows), so it is the reference: what the rain makes there it makes
//! anywhere.
//!
//! The maps are measured one after the other and every reading is judged as soon as it is
//! taken, the small map first: while the rain is refused the test fails at the first wrong
//! reading of the 2 km map, within a minute, and does not step the 8 km map for a quarter of
//! an hour (a layer at its cap with lumps deep enough to be drawn beside unheld ground goes
//! through the films that could give way at every step). Once the rain falls evenly the whole
//! table is gone through.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_math::StateHasher;
use gamecraft_sim::{RAIN_VISITS_PER_STEP, RUNOFF_STEP_DT, Runoff};
use gamecraft_world::{
    HeightField, Material, RAIN_M_PER_S_DEFAULT, RUNOFF_CELL_DEFAULT_M, Terrain, TerrainSource,
    WaterArea, World, limits::SHEET_CELLS_MAX,
};

/// The maps, metres to a side: 512 m holds 16,384 cells of the layer, under its cap; 2 km and
/// 8 km hold more cells than the cap allows, 250,000 and 4,194,304, so a sweep of them is 977
/// and 16,384 steps.
const SIZES_M: [f64; 3] = [512.0, 2048.0, 8192.0];

/// When each map is read, seconds into the rain.
const AT_S: [u64; 3] = [10, 60, 600];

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

/// A flat world `size_m` wide of asphalt, which takes no water, under full rain: the terrain
/// in samples of 8 m, the layer's cells of the default width, 4 m.
fn wide(size_m: f64) -> (World, HeightField) {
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
    let field = world.terrain.as_ref().unwrap().build().unwrap();
    (world, field)
}

/// The layer of `world`, over its ground and waters.
fn layer_of(world: &mut World, heights: &HeightField) -> (Runoff, Vec<WaterArea>) {
    let layer = Runoff::of(world, Some(heights));
    let areas = gamecraft_world::water_areas(world);
    (layer, areas)
}

/// What a map's layer says at a moment.
struct Reading {
    /// Seconds into the rain.
    at_s: u64,
    /// The water standing over the terrain, as a depth over its whole square, mm: the layer's
    /// cells and the sheet's.
    mean_mm: f64,
    /// The rain that fell over the terrain by then, mm.
    fallen_mm: f64,
    /// The rain the layer refused, cubic metres, and its share of the rain that fell.
    refused_m3: f64,
    refused_share: f64,
    /// The cells the layer holds, and those of the sheet that hold water or soak.
    cells: usize,
    sheet_cells: usize,
    /// The most water one cell of the layer stands, and one of the sheet, mm.
    deepest_mm: f64,
    sheet_deepest_mm: f64,
    /// The most water one visit of the rain gave by then, as a depth over a cell, mm.
    visit_mm: f64,
}

/// The work of the busiest step so far.
#[derive(Clone, Copy, Default)]
struct Utmost {
    cells: usize,
    flowed: usize,
    passes: usize,
    lookups: usize,
    visits: usize,
    sheet_cells: usize,
    sheet_passed: usize,
    sheet_edges: usize,
    sheet_fluxes: usize,
    sheet_flowed: usize,
    sheet_lookups: usize,
}

/// Steps the layer `steps` times and keeps the most of every count and of what a visit gave.
fn play(
    layer: &mut Runoff,
    world: &World,
    heights: &HeightField,
    areas: &[WaterArea],
    steps: u64,
    visit_most: &mut f64,
    utmost: &mut Utmost,
) {
    for _ in 0..steps {
        layer.step(world, Some(heights), areas);
        let work = layer.work();
        *visit_most = visit_most.max(work.visit_most_m3);
        utmost.cells = utmost.cells.max(work.cells);
        utmost.flowed = utmost.flowed.max(work.flowed);
        utmost.passes = utmost.passes.max(work.passes);
        utmost.lookups = utmost.lookups.max(work.lookups);
        utmost.visits = utmost.visits.max(work.visits);
        utmost.sheet_cells = utmost.sheet_cells.max(work.sheet_cells);
        utmost.sheet_passed = utmost.sheet_passed.max(work.sheet_passed);
        utmost.sheet_edges = utmost.sheet_edges.max(work.sheet_edges);
        utmost.sheet_fluxes = utmost.sheet_fluxes.max(work.sheet_fluxes);
        utmost.sheet_flowed = utmost.sheet_flowed.max(work.sheet_flowed);
        utmost.sheet_lookups = utmost.sheet_lookups.max(work.sheet_lookups);
    }
}

/// What the layer says now, after `at_s` seconds of rain over a map `size_m` wide, with the
/// most a visit gave (`visit_most_m3`) so far, as a depth over the cell it was given to.
fn read(layer: &Runoff, size_m: f64, at_s: u64, visit_most_m3: f64) -> Reading {
    let ledger = layer.ledger();
    let fallen_m3 = ledger.given_m3 + ledger.refused_m3;
    let terrain_m2 = size_m * size_m;
    // The cell a visit gives to: the layer's where the map has no sheet, the sheet's where
    // it has one.
    let cell_m = layer.sheet_cell_m().unwrap_or(layer.cell_m());
    let cell_m2 = cell_m * cell_m;
    let deepest_m = layer
        .read()
        .fold(0.0_f64, |most, read| most.max(read.depth_m));
    // The sheet's cells that hold anything ([`Runoff::sheet_read`]): on the wide maps all the
    // water stands there.
    let sheet: Vec<_> = layer.sheet_read().collect();
    let sheet_deepest_m = sheet
        .iter()
        .fold(0.0_f64, |most, read| most.max(read.depth_m));
    Reading {
        at_s,
        mean_mm: layer.on_grid_m3() / terrain_m2 * 1000.0,
        fallen_mm: fallen_m3 / terrain_m2 * 1000.0,
        refused_m3: ledger.refused_m3,
        refused_share: if fallen_m3 > 0.0 {
            ledger.refused_m3 / fallen_m3
        } else {
            0.0
        },
        cells: layer.len(),
        sheet_cells: sheet.len(),
        deepest_mm: deepest_m * 1000.0,
        sheet_deepest_mm: sheet_deepest_m * 1000.0,
        visit_mm: visit_most_m3 / cell_m2 * 1000.0,
    }
}

/// One line of the table.
fn line(size_m: f64, reading: &Reading, utmost: &Utmost) -> String {
    format!(
        "RAIN {:>4} m {:>3} s: standing {:8.3} mm over the terrain, of {:7.3} mm fallen \
         ({:5.1} %); refused {:12.3} m3 ({:5.1} %); {:5} cells, the deepest {:7.3} mm; the \
         sheet {:5} cells, the deepest {:7.3} mm; a visit {:7.3} mm; the busiest step: {} \
         cells, {} flowed, passed over {}, {} lookups, {} visits; the sheet {} cells, {} \
         faces, {} fluxes, passed over {}, {} lookups",
        size_m as u64,
        reading.at_s,
        reading.mean_mm,
        reading.fallen_mm,
        100.0 * reading.mean_mm / reading.fallen_mm.max(f64::MIN_POSITIVE),
        reading.refused_m3,
        100.0 * reading.refused_share,
        reading.cells,
        reading.deepest_mm,
        reading.sheet_cells,
        reading.sheet_deepest_mm,
        reading.visit_mm,
        utmost.cells,
        utmost.flowed,
        utmost.passes,
        utmost.lookups,
        utmost.visits,
        utmost.sheet_cells,
        utmost.sheet_edges,
        utmost.sheet_fluxes,
        utmost.sheet_passed,
        utmost.sheet_lookups,
    )
}

/// What is wrong with a reading of the map `size_m` against the same moment on the 512 m map
/// (`reference`, `None` for the 512 m map itself): a line each.
fn wrong_of(size_m: f64, reading: &Reading, reference: Option<&Reading>) -> Vec<String> {
    let mut wrong = Vec::new();
    if let Some(reference) = reference {
        // The sweep gives the rain's depth over the terrain, whatever it does with it.
        if (reading.fallen_mm - reference.fallen_mm).abs() > 1e-6 * reference.fallen_mm {
            wrong.push(format!(
                "after {} s {fallen:.3} mm fell over {size_m} m, {reference:.3} mm over 512 m",
                reading.at_s,
                fallen = reading.fallen_mm,
                reference = reference.fallen_mm
            ));
        }
        if reading.mean_mm < 0.99 * reference.mean_mm {
            wrong.push(format!(
                "the size of the map decides how wet it is: after {} s of the same rain \
                 {mean:.3} mm stands over {size_m} m, {reference:.3} mm over 512 m",
                reading.at_s,
                mean = reading.mean_mm,
                reference = reference.mean_mm
            ));
        }
        // The deepest cell of either: what a player would step in.
        let deepest = reading.deepest_mm.max(reading.sheet_deepest_mm);
        let reference_deepest = reference.deepest_mm.max(reference.sheet_deepest_mm);
        if deepest > 2.0 * reference_deepest {
            wrong.push(format!(
                "the rain does not fall evenly: after {} s the deepest cell on {size_m} m \
                 stands {deepest:.3} mm, on 512 m {reference:.3} mm",
                reading.at_s,
                deepest = deepest,
                reference = reference_deepest
            ));
        }
    }
    if reading.refused_share > 0.01 {
        wrong.push(format!(
            "the rain is refused: after {} s on {size_m} m the layer refused {refused:.3} m3 \
             of the rain, {share:.1} % of what fell",
            reading.at_s,
            refused = reading.refused_m3,
            share = 100.0 * reading.refused_share
        ));
    }
    wrong
}

/// The same ground, soil and rain on 512 m, 2 km and 8 km: the rain falls evenly and is not
/// refused, whatever the size of the map.
#[test]
fn the_same_rain_wets_maps_of_three_sizes_alike() {
    let steps_of = |seconds: u64| (seconds as f64 / RUNOFF_STEP_DT) as u64;
    let mut small: Vec<Reading> = Vec::new();
    for (map, size_m) in SIZES_M.into_iter().enumerate() {
        let (mut world, heights) = wide(size_m);
        let (mut layer, areas) = layer_of(&mut world, &heights);
        let mut visit_most = 0.0;
        let mut stepped = 0;
        for at_s in AT_S {
            let mut utmost = Utmost::default();
            let steps = steps_of(at_s) - stepped;
            play(
                &mut layer,
                &world,
                &heights,
                &areas,
                steps,
                &mut visit_most,
                &mut utmost,
            );
            stepped += steps;
            let reading = read(&layer, size_m, at_s, visit_most);
            println!("{}", line(size_m, &reading, &utmost));
            let reference = if map == 0 {
                None
            } else {
                small.get(AT_S.iter().position(|at| *at == at_s).unwrap_or(0))
            };
            let wrong = wrong_of(size_m, &reading, reference);
            assert!(
                wrong.is_empty(),
                "the rain on a large map falls in lumps and is refused:\n  {}",
                wrong.join("\n  ")
            );
            if map == 0 {
                small.push(reading);
            }
        }
    }
}

/// The cost of a step on 8 km under full rain, counted (AGENTS.md rule 18): before the sheet
/// the layer was full, 32,768 cells and 130,912 faces, and the give-way pass went over some
/// 30,000 films at every step. Now the layer holds no cell of the rain and the sheet is gone
/// through once: its cells, its faces, its fluxes and its lookups are at most half as much
/// again as the layer's were, and nothing is weighed for the give-way rule.
#[test]
fn a_step_on_8_km_under_rain_costs_at_most_half_as_much_again_as_the_full_layer_did() {
    let (mut world, heights) = wide(8192.0);
    let (mut layer, areas) = layer_of(&mut world, &heights);
    // A minute of rain: the sheet holds water everywhere and flows.
    let steps_of = |seconds: u64| (seconds as f64 / RUNOFF_STEP_DT) as u64;
    let mut visit_most = 0.0;
    let mut utmost = Utmost::default();
    play(
        &mut layer,
        &world,
        &heights,
        &areas,
        steps_of(60),
        &mut visit_most,
        &mut utmost,
    );
    let mut most = Utmost::default();
    play(
        &mut layer,
        &world,
        &heights,
        &areas,
        20,
        &mut visit_most,
        &mut most,
    );
    println!(
        "COST a step on 8 km under rain: the layer {} cells, {} flowed, passed over {}, {} \
         lookups; the sheet {} cells, {} faces, {} fluxes, {} flowed, passed over {}, {} \
         lookups; {} visits",
        utmost.cells,
        utmost.flowed,
        utmost.passes,
        utmost.lookups,
        utmost.sheet_cells,
        utmost.sheet_edges,
        utmost.sheet_fluxes,
        utmost.sheet_flowed,
        utmost.sheet_passed,
        utmost.sheet_lookups,
        utmost.visits,
    );
    // The full layer of before: 32,768 cells, 130,912 faces (32,768 cells, four faces each,
    // a face between two held cells once), 32,768 flowed, 32,768 passed over a step at rest.
    const CELLS: usize = 32_768;
    const FACES: usize = 130_912;
    let again = 1.5;
    assert_eq!(utmost.cells, 0, "the layer holds no cell of the rain");
    assert!(
        utmost.sheet_cells as f64 <= again * CELLS as f64,
        "sheet cells {} against {CELLS}",
        utmost.sheet_cells
    );
    assert!(
        utmost.sheet_edges as f64 <= again * FACES as f64,
        "sheet faces {} against {FACES}",
        utmost.sheet_edges
    );
    assert!(
        utmost.sheet_passed as f64 <= again * CELLS as f64,
        "sheet passes {} against {CELLS}",
        utmost.sheet_passed
    );
    assert!(
        utmost.sheet_flowed as f64 <= again * CELLS as f64,
        "sheet flowed {} against {CELLS}",
        utmost.sheet_flowed
    );
    assert!(
        utmost.sheet_lookups + utmost.lookups <= 2 * RAIN_VISITS_PER_STEP,
        "lookups {} + {}",
        utmost.lookups,
        utmost.sheet_lookups
    );
    assert_eq!(utmost.visits, RAIN_VISITS_PER_STEP);
    assert_eq!(utmost.sheet_cells, SHEET_CELLS_MAX);
}

/// The sweep itself is right: over a sweep every cell of the terrain has the rain's depth,
/// whatever the size of the map. The rain that fell over a map by `t` is the default rain's
/// depth times `t`, so the three maps get the same rain and the table above is of one rain.
#[test]
fn the_sweep_gives_every_map_the_rain_of_its_own_clock() {
    for size_m in SIZES_M {
        let (mut world, heights) = wide(size_m);
        let (mut layer, areas) = layer_of(&mut world, &heights);
        let seconds = 10;
        let mut visit_most = 0.0;
        let mut utmost = Utmost::default();
        play(
            &mut layer,
            &world,
            &heights,
            &areas,
            (seconds as f64 / RUNOFF_STEP_DT) as u64,
            &mut visit_most,
            &mut utmost,
        );
        let reading = read(&layer, size_m, seconds, visit_most);
        let fallen = RAIN_M_PER_S_DEFAULT * seconds as f64 * 1000.0;
        assert!(
            (reading.fallen_mm - fallen).abs() < 1e-9 * fallen,
            "on {size_m} m {fallen_c:.6} mm fell in {seconds} s, the rain gives {fallen:.6} mm",
            fallen_c = reading.fallen_mm
        );
        assert_eq!(
            utmost.visits, RAIN_VISITS_PER_STEP,
            "a step visits 256 cells"
        );
    }
}

/// A map of one sweep a step: 32 m in cells of 4 m are 64 cells, fewer than the sweep's
/// visits, so every cell is rained on at every step and a visit gives the rain of one step
/// alone, 0.001 mm. There the rain already falls evenly, and whatever is done for the large
/// maps must leave this bit for bit. The fold of the layer's state at every step and of its
/// ledger at the end, over 30 s of full rain from dry and 30 s of drying.
#[test]
fn a_map_of_one_sweep_a_step_is_bit_for_bit_what_it_was() {
    let (mut world, heights) = wide(32.0);
    assert_eq!(
        (32.0 / RUNOFF_CELL_DEFAULT_M) * (32.0 / RUNOFF_CELL_DEFAULT_M),
        64.0,
        "the map holds 64 cells"
    );
    let (mut layer, areas) = layer_of(&mut world, &heights);
    let mut fold = Fold(1);
    for _ in 0..2 {
        for _ in 0..600 {
            layer.step(&world, Some(&heights), &areas);
            fold.take_layer(&layer);
        }
        world.environment.rain = 0.0;
    }
    fold.end(&layer);
    println!("PIN one sweep a step {fold:#018x}", fold = fold.0);
    assert_eq!(fold.0, PIN_ONE_SWEEP_A_STEP);
    assert!(
        layer.is_empty(),
        "the films dried: {} cells left",
        layer.len()
    );
}

/// The fold of a run.
struct Fold(u64);

impl Fold {
    fn take(&mut self, bits: u64) {
        self.0 = (self.0.rotate_left(5) ^ bits).wrapping_mul(0x1000_0000_01b3);
    }

    fn take_layer(&mut self, layer: &Runoff) {
        let mut hasher = StateHasher::new();
        layer.write_hash(&mut hasher);
        self.take(hasher.finish());
    }

    fn end(&mut self, layer: &Runoff) {
        let ledger = layer.ledger();
        for value in [
            ledger.given_m3,
            ledger.soaked_m3,
            ledger.percolated_m3,
            ledger.evaporated_m3,
            ledger.spilled_m3,
            ledger.refused_m3,
        ] {
            self.take(value.to_bits());
        }
        self.take(layer.revision());
    }
}

const PIN_ONE_SWEEP_A_STEP: u64 = 0x2dd8_06e2_4513_37cf;
