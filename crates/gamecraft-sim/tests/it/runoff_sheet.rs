//! The sheet of rain water (`docs/design/run-water.md`, *The sheet*): where the terrain has
//! more cells than the layer may hold, the rain that ponds stands on a grid of its own over
//! the whole terrain and flows, soaks and dries by the rules of a cell, by the same step
//! code as the layer. What a cell of it is and what its ground is, where the water goes on a
//! slope, that mass is kept, that it is in the hash and in every reading, and that two runs,
//! a run with a snapshot in between and a world taken over end on one hash.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use gamecraft_math::StateHasher;
use gamecraft_sim::{RUNOFF_STEP_DT, Runoff, Sim, TICK_HZ};
use gamecraft_world::{GridHeights, Terrain, TerrainSource, World, limits::SHEET_CELLS_MAX};

/// A world `size_m` wide of asphalt, which takes no water, whose ground is `height` at `x`,
/// `z`, from a grid of `nodes` nodes a side (bilinear between them), at `rain`.
fn ground(
    size_m: f64,
    nodes: usize,
    height: impl Fn(f64, f64) -> f64 + Copy,
    rain: f64,
) -> (World, gamecraft_world::HeightField) {
    let mut world = common::wide_asphalt(size_m, rain);
    let step = size_m / (nodes - 1) as f64;
    let heights: Vec<f64> = (0..nodes)
        .flat_map(|row| {
            (0..nodes).map(move |col| {
                let x = -0.5 * size_m + col as f64 * step;
                let z = -0.5 * size_m + row as f64 * step;
                height(x, z)
            })
        })
        .collect();
    world.terrain = Some(Terrain {
        size_m,
        cell_m: 8.0,
        source: TerrainSource::Grid {
            cols: nodes as u32,
            rows: nodes as u32,
            heights: GridHeights::from(heights),
        },
        material: Some("asphalt".to_owned()),
        ..Terrain::default()
    });
    let field = world.terrain.as_ref().unwrap().build().unwrap();
    (world, field)
}

/// The layer of `world`, with its waters.
fn layer_of(
    world: &mut World,
    heights: &gamecraft_world::HeightField,
) -> (Runoff, Vec<gamecraft_world::WaterArea>) {
    let layer = Runoff::of(world, Some(heights));
    let areas = gamecraft_world::water_areas(world);
    (layer, areas)
}

/// The steps of `seconds`.
fn steps_of(seconds: u64) -> u64 {
    (seconds as f64 / RUNOFF_STEP_DT) as u64
}

/// A plane that rises to the north (`-z`) at `grade` m/m: its foot is the south edge.
fn plane(grade: f64) -> impl Fn(f64, f64) -> f64 + Copy {
    move |_, z| -grade * z
}

/// The layer's hash, as the simulation folds it.
fn hash_of(layer: &Runoff) -> u64 {
    let mut hasher = StateHasher::new();
    layer.write_hash(&mut hasher);
    hasher.finish()
}

/// What stands on a tilted map from the top to the foot, in zones: the slope proper (all but
/// the last `lip_m` before the south edge) and the foot (the last `band_m` of it). The
/// deepest cell of the slope proper in millimetres and how many cells there are deeper than
/// 5 mm; the depth over the foot; and the depth over the whole map.
struct Zones {
    slope_deepest_mm: f64,
    slope_deep: usize,
    foot_mm: f64,
    standing_mm: f64,
}

fn zones(layer: &Runoff, size_m: f64, lip_m: f64, band_m: f64) -> Zones {
    let fine_m = layer.cell_m();
    let sheet_m = layer.sheet_cell_m().unwrap_or(fine_m);
    let foot = size_m / 2.0 - band_m;
    let slope = size_m / 2.0 - lip_m;
    let (mut at_foot, mut deep, mut deepest) = (0.0, 0, 0.0_f64);
    for (read, cell_m) in layer
        .read()
        .map(|read| (read, fine_m))
        .chain(layer.sheet_read().map(|read| (read, sheet_m)))
    {
        let z = read.cell[1] as f64 * cell_m + 0.5 * cell_m;
        if z >= foot {
            at_foot += read.depth_m * cell_m * cell_m;
        } else if z < slope {
            deep += usize::from(read.depth_m > 0.005);
            deepest = deepest.max(read.depth_m);
        }
    }
    Zones {
        slope_deepest_mm: deepest * 1000.0,
        slope_deep: deep,
        foot_mm: at_foot / (band_m * size_m) * 1000.0,
        standing_mm: layer.on_grid_m3() / (size_m * size_m) * 1000.0,
    }
}

/// The side of a cell of the sheet: the smallest whole multiple of the layer's cell that
/// covers the terrain with at most [`SHEET_CELLS_MAX`] cells, and no sheet where the layer
/// holds the map whole. 16 m on 2 km, 64 m on 8 km, 128 m on 16 km at 4 m; the 8 km sheet is
/// 128 by 128.
#[test]
fn the_sheet_s_cell_is_the_smallest_that_covers_the_terrain_within_its_cap() {
    for (size_m, sheet_m) in [
        (512.0, None),
        (720.0, None),
        (1024.0, Some(8.0)),
        (2048.0, Some(16.0)),
        (4096.0, Some(32.0)),
        (8192.0, Some(64.0)),
        (16384.0, Some(128.0)),
    ] {
        let (mut world, heights) = ground(size_m, 3, |_, _| 0.0, 1.0);
        let (mut layer, areas) = layer_of(&mut world, &heights);
        assert_eq!(
            layer.sheet_cell_m(),
            sheet_m,
            "the sheet's cell on {size_m} m"
        );
        let Some(sheet_m) = sheet_m else {
            layer.step(&world, Some(&heights), &areas);
            assert_eq!(layer.work().sheet_cells, 0, "no sheet on {size_m} m");
            continue;
        };
        layer.step(&world, Some(&heights), &areas);
        let per_side = (size_m / sheet_m).ceil();
        let cells = layer.work().sheet_cells;
        assert_eq!(
            cells as f64,
            per_side * per_side,
            "the sheet holds every cell of the terrain on {size_m} m"
        );
        assert!(
            cells <= SHEET_CELLS_MAX,
            "at most {SHEET_CELLS_MAX} cells on {size_m} m: {cells}"
        );
        // The smallest such: half the cell would need four times the cells.
        assert!(
            (per_side * 2.0) * (per_side * 2.0) > SHEET_CELLS_MAX as f64,
            "and no finer sheet fits on {size_m} m"
        );
    }
}

/// The ground of a sheet cell is the mean of the terrain's samples in its square, so the
/// slope of the water over it is the ground's mean slope and its mass is right. On a plane
/// the mean is the plane at the mean of the samples' places; in a narrow valley it is above
/// the valley's floor, so the valley's water stands on the mean and runs along it, not in
/// it (the floor is the next card's, `rainpools`).
#[test]
fn the_ground_of_a_sheet_cell_is_the_mean_of_the_samples_in_it() {
    // A plane: the ground of every cell is the mean of the samples in it, worked out here
    // from the field, to the bit.
    let (mut world, heights) = ground(2048.0, 3, plane(0.05), 1.0);
    let (mut layer, areas) = layer_of(&mut world, &heights);
    let sheet_m = layer.sheet_cell_m().unwrap();
    // A sweep of the sheet is its cells over the visits, 64 steps; every cell holds water
    // after one.
    for _ in 0..64 {
        layer.step(&world, Some(&heights), &areas);
    }
    let [mx, mz] = heights.min();
    let sample_m = heights.cell_m();
    let (mut worst, mut at_plane, mut cells) = (0.0_f64, 0.0_f64, 0usize);
    for read in layer.sheet_read() {
        let (x0, z0) = (read.cell[0] as f64 * sheet_m, read.cell[1] as f64 * sheet_m);
        let (mut sum, mut n, mut sz) = (0.0_f64, 0usize, 0.0_f64);
        for row in 0..heights.rows() {
            let z = mz + row as f64 * sample_m;
            if z < z0 || z >= z0 + sheet_m {
                continue;
            }
            for col in 0..heights.cols() {
                let x = mx + col as f64 * sample_m;
                if x < x0 || x >= x0 + sheet_m {
                    continue;
                }
                sum += f64::from(heights.sample(col, row).unwrap());
                sz += z;
                n += 1;
            }
        }
        assert!(n > 0, "samples in the cell");
        let mean = sum / n as f64;
        // The cell's ground as the layer keeps it.
        let ground_m = layer.sheet_ground_of(read.cell).unwrap();
        worst = worst.max((ground_m - mean).abs());
        // The plane at the mean of the samples' places: the same within the rounding of a
        // sample (the field keeps heights as f32).
        at_plane = at_plane.max((ground_m - (-0.05 * (sz / n as f64))).abs());
        cells += 1;
    }
    println!(
        "MEAN a plane: {cells} cells, the worst difference from the mean of the samples \
         {worst:.3e} m, from the plane at their mean place {at_plane:.3e} m"
    );
    assert!(
        cells > 16_000,
        "every cell of the sheet holds water: {cells}"
    );
    assert!(
        worst < 1e-12,
        "the ground of a sheet cell is the mean of the samples in it: {worst}"
    );
    assert!(
        at_plane < 1e-5,
        "and the mean of a plane is the plane at the mean of their places: {at_plane}"
    );

    // A narrow valley, 32 m wide and 4 m deep, every 256 m along x on a flat map of 2 km:
    // the mean of a 16 m cell over it is above the floor and below the field.
    let valley = |x: f64, _: f64| {
        let d = (x.rem_euclid(256.0) - 128.0).abs();
        if d < 16.0 {
            -4.0 * (1.0 - d / 16.0)
        } else {
            0.0
        }
    };
    let (mut world, heights) = ground(2048.0, 513, valley, 1.0);
    let (mut layer, areas) = layer_of(&mut world, &heights);
    for _ in 0..64 {
        layer.step(&world, Some(&heights), &areas);
    }
    let (mut least, mut most) = (f64::INFINITY, f64::NEG_INFINITY);
    for read in layer.sheet_read() {
        let ground_m = layer.sheet_ground_of(read.cell).unwrap();
        least = least.min(ground_m);
        most = most.max(ground_m);
    }
    println!(
        "VALLEY the ground of the sheet's cells runs from {least:.4} to {most:.4} m; the \
         valley's floor is at -4"
    );
    assert!(
        least < -0.5,
        "the cells over the valley are below the field: {least}"
    );
    assert!(least > -4.0, "and above the floor, being means: {least}");
    assert!(most <= 1e-9, "and the field is at 0: {most}");
}

/// The same rain on a tilted plane of 2 km and of 8 km and on the same plane of 512 m: the
/// water runs down and gathers at the foot of each, and on the slope proper nothing stands
/// beyond the film the flow keeps. The measure, said plainly. The film a slope keeps grows
/// with the cell: a coarser cell carries the same flow at a greater depth (the flow over a
/// face goes with the depth to the power 1.5, and a cell gives at most half of what would
/// level it in a step, so water travels a cell a step whatever its size). So the reference
/// is the 512 m plane with the **layer on cells of the sheet's size** (16 m on 2 km, 64 m on
/// 8 km: 1,024 and 64 cells, under the cap, no sheet): what the layer does at that size the
/// sheet must do, at most twice as deep. The 512 m map on its own 4 m cells is printed for
/// the eye. The last 128 m are the lip: its cells drop the terrain's edge and take the whole
/// slope's inflow, 16 times the 512 m map's on 8 km, so more stands there; the wide maps must
/// bring the foot at least as much as the small map does, and keep over the whole map what
/// fell less what ran off.
#[test]
fn the_rain_runs_down_a_slope_and_gathers_at_its_foot_like_on_a_small_map() {
    let grade = 0.05;
    let mut measured = Vec::new();
    // The reference at the sheet's own cell size: the 512 m plane with the layer on cells of
    // the sheet's size (16 and 64 m: 1,024 and 64 cells, under the cap, so no sheet). A
    // coarser cell stands a thicker film for the same flow, sheet or layer; what the layer
    // does at that size is what the sheet must do.
    let mut reference = Vec::new();
    for cell_m in [16.0, 64.0] {
        let (mut world, heights) = ground(512.0, 513, plane(grade), 1.0);
        world.runoff = Some(gamecraft_world::Runoff {
            cell_m: Some(cell_m),
            ..gamecraft_world::Runoff::default()
        });
        let (mut layer, areas) = layer_of(&mut world, &heights);
        assert_eq!(layer.sheet_cell_m(), None, "the reference has no sheet");
        for _ in 0..steps_of(600) {
            layer.step(&world, Some(&heights), &areas);
        }
        let zones = zones(&layer, 512.0, 128.0, 64.0);
        println!(
            "SLOPE 512 m, the layer on {cell_m} m cells (the reference): the slope proper {} \
             cells deeper than 5 mm, the deepest {:.3} mm; {:.3} mm at the foot; {:.3} mm over \
             the terrain",
            zones.slope_deep, zones.slope_deepest_mm, zones.foot_mm, zones.standing_mm,
        );
        reference.push(zones.slope_deepest_mm);
    }
    for size_m in [512.0, 2048.0, 8192.0] {
        let (mut world, heights) = ground(size_m, 513, plane(grade), 1.0);
        let (mut layer, areas) = layer_of(&mut world, &heights);
        for _ in 0..steps_of(600) {
            layer.step(&world, Some(&heights), &areas);
        }
        let zones = zones(&layer, size_m, 128.0, 64.0);
        println!(
            "SLOPE {size_m} m: the slope proper {} cells deeper than 5 mm, the deepest {:.3} \
             mm; {:.3} mm over the last 64 m at the foot; {:.3} mm over the terrain; {:.3} m3 \
             run off the edge",
            zones.slope_deep,
            zones.slope_deepest_mm,
            zones.foot_mm,
            zones.standing_mm,
            layer.ledger().spilled_m3,
        );
        assert!(
            zones.foot_mm > 1.0,
            "{size_m} m: the rain gathered at the foot: {}",
            zones.foot_mm
        );
        measured.push(zones);
    }
    let (small, two, eight) = (&measured[0], &measured[1], &measured[2]);
    for (size_m, zones, at_size) in [(2048.0, two, reference[0]), (8192.0, eight, reference[1])] {
        assert!(
            zones.slope_deepest_mm <= 2.0 * at_size.max(1.0),
            "{size_m} m: the deepest cell on the slope proper is {:.3} mm, the layer on that \
             cell size {:.3} mm",
            zones.slope_deepest_mm,
            at_size,
        );
        assert!(
            zones.foot_mm >= small.foot_mm,
            "{size_m} m: {:.3} mm at the foot against {:.3} mm on 512 m",
            zones.foot_mm,
            small.foot_mm
        );
        assert!(
            zones.standing_mm > 0.9 * small.standing_mm,
            "{size_m} m: {:.3} mm over the terrain against {:.3} mm on 512 m",
            zones.standing_mm,
            small.standing_mm
        );
    }
}

/// Mass is kept: fallen = soaked + percolated + evaporated + standing (the layer's and the
/// sheet's) + spilled + refused, to the usual tolerance, on a slope while it rains and after
/// the rain stops and the sheet dries.
#[test]
fn the_mass_of_the_rain_is_kept_where_the_sheet_stands() {
    let (mut world, heights) = ground(2048.0, 257, plane(0.02), 1.0);
    let (mut layer, areas) = layer_of(&mut world, &heights);
    // The layer's own tests hold its ledger to an absolute 1e-9 m3 over a run. Here every
    // step adds to and takes from 16,384 cells of a volume of their own, so the bound is the
    // roundings of the cells' volumes, 1e-9 relative to what was given, for every hundred
    // steps.
    let leak = |layer: &Runoff| {
        let ledger = layer.ledger();
        let fallen = ledger.given_m3 + ledger.refused_m3;
        let gone = ledger.soaked_m3
            + ledger.percolated_m3
            + ledger.evaporated_m3
            + ledger.spilled_m3
            + ledger.refused_m3;
        (fallen - gone - layer.on_grid_m3()).abs()
    };
    let bound = |layer: &Runoff| {
        1e-9 * layer.ledger().given_m3.max(1.0) * (layer.steps() as f64 / 100.0).max(1.0)
    };
    for seconds in [60, 600] {
        let until = steps_of(seconds);
        while layer.steps() < until {
            layer.step(&world, Some(&heights), &areas);
        }
        let leaked = leak(&layer);
        println!(
            "MASS {seconds} s: a leak of {leaked:.3e} m3 of {:.3} m3 fallen, the bound {:.3e}",
            layer.ledger().given_m3,
            bound(&layer)
        );
        assert!(
            leaked <= bound(&layer),
            "{seconds} s: a leak of {leaked:.3e} m3 over {:.3} m3",
            layer.ledger().given_m3
        );
        assert_eq!(
            layer.ledger().refused_m3,
            0.0,
            "nothing of the rain is refused"
        );
    }
    world.environment.rain = 0.0;
    let until = steps_of(600 + 3600);
    while layer.steps() < until {
        layer.step(&world, Some(&heights), &areas);
    }
    let leaked = leak(&layer);
    println!(
        "MASS dry: a leak of {leaked:.3e} m3 of {:.3} m3 fallen, the bound {:.3e}",
        layer.ledger().given_m3,
        bound(&layer)
    );
    assert!(
        leaked <= bound(&layer),
        "dry: a leak of {leaked:.3e} m3 over {:.3} m3",
        layer.ledger().given_m3
    );
    assert!(
        layer.is_empty(),
        "the sheet dried: {} cells, {:.6} m3",
        layer.sheet_len(),
        layer.sheet_standing_m3()
    );
}

/// The sheet is in the hash only while it holds water: a dry sheet hashes as a world without
/// one, the rain moves the hash, and the same rain gives the same hash.
#[test]
fn the_sheet_is_in_the_hash_only_while_it_holds_water() {
    let (mut world, heights) = ground(2048.0, 3, |_, _| 0.0, 0.0);
    let (layer, _) = layer_of(&mut world, &heights);
    assert!(layer.sheet_cell_m().is_some(), "the map has a sheet");
    let mut without = StateHasher::new();
    without.write_u64(layer.len() as u64);
    assert_eq!(
        hash_of(&layer),
        without.finish(),
        "a dry sheet is not in the hash"
    );

    let (mut world, heights) = ground(2048.0, 3, |_, _| 0.0, 1.0);
    let (mut layer, areas) = layer_of(&mut world, &heights);
    let before = hash_of(&layer);
    for _ in 0..steps_of(60) {
        layer.step(&world, Some(&heights), &areas);
    }
    let wet = hash_of(&layer);
    assert_ne!(wet, before, "the rain moves the hash");

    let (mut other_world, other_heights) = ground(2048.0, 3, |_, _| 0.0, 1.0);
    let (mut other, other_areas) = layer_of(&mut other_world, &other_heights);
    for _ in 0..steps_of(60) {
        other.step(&other_world, Some(&other_heights), &other_areas);
    }
    assert_eq!(hash_of(&other), wet, "the same rain gives the same sheet");
}

/// Every reading sees the sheet: `depth_at` and `wetness_at` read the layer's cell where it
/// holds one and else the sheet's; `view` carries the sheet at its own size; `on_grid_m3`
/// counts both; a pour goes to the layer and is read first.
#[test]
fn every_reading_sees_the_sheet() {
    let (world, _) = ground(2048.0, 3, |_, _| 0.0, 1.0);
    let mut sim = Sim::new(world).unwrap();
    sim.step(60 * TICK_HZ);
    assert_eq!(sim.runoff().sheet_cell_m(), Some(16.0));
    assert!(sim.runoff().sheet_len() > 0, "the sheet holds water");
    assert_eq!(sim.runoff().len(), 0, "the layer holds no cell of the rain");
    let depth = sim.runoff().depth_at(100.0, 100.0);
    assert!(depth > 0.0, "the depth is read from the sheet");
    assert!((sim.runoff_depth_at(100.0, 100.0) - depth).abs() < 1e-15);
    assert!(sim.runoff_state_at(100.0, 100.0).name() == "wet");
    let view = sim.runoff_view().unwrap();
    let sheet = view.sheet.as_ref().expect("the view carries the sheet");
    assert_eq!(sheet.cell_m, 16.0);
    assert_eq!(sheet.cells.len(), sim.runoff().sheet_len());
    assert_eq!(view.len(), 0, "the layer's cells");
    assert!(!view.is_empty());
    let both = sim.runoff().on_grid_m3();
    sim.pour_water([0.0, 0.0], 50.0).unwrap();
    assert!(
        sim.runoff().read_at(0.0, 0.0).is_some(),
        "the pour made a cell"
    );
    assert!(sim.runoff().on_grid_m3() > both + 49.0);
    // The layer's cell is read first, and its depth is the pour's, not the sheet's film.
    assert!(sim.runoff().depth_at(0.0, 0.0) > depth);
}

/// Two runs end on one hash; a copy of the run put back in between ends where the run without
/// one does; and the world a run keeps, taken over by the next, holds the same water.
#[test]
fn two_runs_a_copy_and_a_take_over_end_on_one_hash() {
    let mut straight = Sim::new(ground(2048.0, 3, plane(0.01), 1.0).0).unwrap();
    straight.step(600);
    let hash = straight.state_hash();
    let mut again = Sim::new(ground(2048.0, 3, plane(0.01), 1.0).0).unwrap();
    again.step(600);
    assert_eq!(again.state_hash(), hash, "two runs, one hash");

    // A copy in between: the run goes the same way from the same state.
    let mut copied = Sim::new(ground(2048.0, 3, plane(0.01), 1.0).0).unwrap();
    copied.step(300);
    let copy = copied.clone();
    copied.step(300);
    assert_eq!(copied.state_hash(), hash, "the copy changed nothing");
    let mut copy = copy;
    copy.step(300);
    assert_eq!(
        copy.state_hash(),
        hash,
        "and the run from the copy goes the same way"
    );

    // A joiner: the world the run keeps, taken over, holds the same water to the bit. The
    // document keeps the sheet's cells (`sheet`, `sheet_cell_m`), and the next run makes
    // the sheet of the map from them.
    let run = straight.clone();
    let kept = straight.into_world();
    let sheet = kept
        .runoff
        .as_ref()
        .and_then(|runoff| runoff.sheet_cell_size());
    assert_eq!(
        sheet,
        Some(16.0),
        "the document keeps the sheet at its size"
    );
    let cells = kept.runoff.as_ref().map_or(0, |runoff| runoff.sheet.len());
    assert!(cells > 0, "the document keeps the sheet's cells: {cells}");
    // The joiner's sheet is the run's, cell for cell, to the bit, and goes the way a run
    // does from the same world (a joiner steps where the running world did).
    let sheet_cells = |sim: &Sim| -> Vec<([i64; 2], u64, u64)> {
        let mut cells: Vec<([i64; 2], u64, u64)> = sim
            .runoff()
            .sheet_read()
            .map(|read| (read.cell, read.depth_m.to_bits(), read.wetness.to_bits()))
            .collect();
        cells.sort_unstable();
        cells
    };
    let mut joiner = Sim::new(kept).unwrap();
    let mut other = Sim::new(run.into_world()).unwrap();
    assert!(!sheet_cells(&joiner).is_empty(), "the sheet holds water");
    assert_eq!(
        sheet_cells(&joiner),
        sheet_cells(&other),
        "a joiner gets the sheet as a run from the same world does"
    );
    joiner.step(300);
    other.step(300);
    assert_eq!(
        sheet_cells(&joiner),
        sheet_cells(&other),
        "and goes the same way"
    );
}

/// A regrid of the layer's cell carries the sheet's water whole.
#[test]
fn a_regrid_carries_the_sheet_s_water() {
    let (mut world, heights) = ground(2048.0, 3, |_, _| 0.0, 1.0);
    let (mut layer, areas) = layer_of(&mut world, &heights);
    for _ in 0..steps_of(60) {
        layer.step(&world, Some(&heights), &areas);
    }
    let before = layer.sheet_standing_m3();
    layer.regrid(8.0, Some(&heights));
    assert_eq!(layer.sheet_cell_m(), Some(16.0), "the sheet keeps its cell");
    assert_eq!(
        layer.sheet_standing_m3(),
        before,
        "the sheet's water is carried"
    );
}

/// The sheet's cost is bounded on every map: a 16 km map has 128 m cells, 16,384 of them,
/// and a step goes through them once, as on 8 km.
#[test]
fn the_sheet_s_cost_is_bounded_on_every_map() {
    for (size_m, sheet_m) in [(2048.0, 16.0), (8192.0, 64.0), (16384.0, 128.0)] {
        let (mut world, heights) = ground(size_m, 3, |_, _| 0.0, 1.0);
        let (mut layer, areas) = layer_of(&mut world, &heights);
        assert_eq!(layer.sheet_cell_m(), Some(sheet_m));
        // The first steps make the arrays (the copy, the neighbours, the cells that can
        // flow); then a step goes through the sheet once, to write back what changed.
        for _ in 0..3 {
            layer.step(&world, Some(&heights), &areas);
        }
        let mut most = 0;
        for _ in 0..steps_of(60) {
            layer.step(&world, Some(&heights), &areas);
            most = most.max(layer.work().sheet_passed);
        }
        assert!(
            most <= SHEET_CELLS_MAX,
            "{size_m} m: the sheet is gone through once: {most}"
        );
        assert!(
            layer.sheet_len() <= SHEET_CELLS_MAX,
            "{size_m} m: {} cells hold water",
            layer.sheet_len()
        );
    }
}
