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

use gamecraft_math::Portable;
use gamecraft_math::StateHasher;
use gamecraft_sim::{RUNOFF_STEP_DT, RUNOFF_STEP_TICKS, Runoff, Sim, TICK_HZ, sheet_dry_looks};
use gamecraft_world::{
    CHEZY_PER_MANNING, Character, Component, EntityDraft, GridHeights, MovedRect,
    RAIN_M_PER_S_DEFAULT, Terrain, TerrainSource, Water, World, limits::SHEET_CELLS_MAX,
};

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

/// What stands on a tilted map, by rows down the slope: the depth of every cell of a row
/// (cells with the same `z`), summed over the row as the mean depth in metres. The plane rises
/// to the north, so the slope runs from the top at `z = -size_m / 2` to the foot at
/// `z = +size_m / 2`, and row `i` of `n` is at `X = (i + 0.5) / n` of the way down.
/// Whether `x` lies in the middle quarter of the map's columns (`|x|` under an eighth of the
/// map).
fn in_the_middle(x: f64, size_m: f64) -> bool {
    x.abs() < 0.125 * size_m
}

/// What stands on a tilted map from the top to the foot, by rows: the mean depth of the cells
/// of each of `n` rows down the slope, over the middle quarter of the columns only
/// ([`in_the_middle`]). The closed form is for a plane of endless width, and the map ends in
/// `x` too: its outer columns spill over the side edges and draw the columns beside them
/// sideways, so the measure of a slope is the middle, which is the form's own condition. The
/// plane rises to the north, so the slope runs from the top at `z = -size_m / 2` to the foot
/// at `z = +size_m / 2`, and row `i` of `n` is centred at `(i + 0.5) / n` of the way down.
fn profile(layer: &Runoff, size_m: f64, n: usize) -> Vec<f64> {
    let fine_m = layer.cell_m();
    let sheet_m = layer.sheet_cell_m().unwrap_or(fine_m);
    let mut rows = vec![(0.0_f64, 0usize); n];
    for (read, cell_m) in layer
        .read()
        .map(|read| (read, fine_m))
        .chain(layer.sheet_read().map(|read| (read, sheet_m)))
    {
        let z = read.cell[1] as f64 * cell_m + 0.5 * cell_m;
        let x = read.cell[0] as f64 * cell_m + 0.5 * cell_m;
        let down = (z + 0.5 * size_m) / size_m;
        if !(0.0..1.0).contains(&down) || !in_the_middle(x, size_m) {
            continue;
        }
        if let Some(row) = rows.get_mut((down * n as f64) as usize) {
            row.0 += read.depth_m;
            row.1 += 1;
        }
    }
    rows.into_iter()
        .map(|(sum, count)| if count > 0 { sum / count as f64 } else { 0.0 })
        .collect()
}

/// The depth the kinematic wave of a rain `r` stands at on an impervious plane of slope
/// `grade` and Manning's `n`, `x_m` metres below the top, `t_s` seconds after the rain began:
/// the lesser of the rain that fell (`r t`) and the flow's equilibrium, `(r X n / (C
/// sqrt(S)))^(2/3)` with `C` the Chézy per Manning of the flow law
/// (`gamecraft_world::CHEZY_PER_MANNING`). A cell of the flow law is at it within the film
/// it keeps and the order of its faces.
fn kinematic_wave_m(r_mps: f64, x_m: f64, grade: f64, manning_n: f64, t_s: f64) -> f64 {
    let equilibrium =
        (r_mps * x_m * manning_n / (CHEZY_PER_MANNING * grade.sqrt())).ppowf(2.0 / 3.0);
    (r_mps * t_s).min(equilibrium)
}

/// The mean depth over a band of rows of `profile`: rows `from` to `to` of `0..n`.
fn band_mean(profile: &[f64], from: usize, to: usize) -> f64 {
    let rows: Vec<f64> = profile.iter().skip(from).take(to - from).copied().collect();
    rows.iter().sum::<f64>() / rows.len().max(1) as f64
}

/// Manning's n of the world's own ground, as the layer reads it (`ground_of`: the engine's
/// row for the terrain's material, never a number beside the test; asphalt 0.012).
fn mannings_of(world: &World, heights: &gamecraft_world::HeightField) -> f64 {
    world
        .surface(world.ground_material_at(heights, 0.0, 0.0))
        .manning_n()
}

/// The same rain on a tilted plane of 2 km and of 8 km and on the same plane of 512 m: the
/// water runs down the slope by the flow law and stands as deep as its kinematic wave says,
/// the layer on 4 m and the sheet on 16 and 64 m alike. The oracle is the closed form for
/// rain on an impervious plane, `h(X, t) = min(r t, (r X n / (C sqrt(S)))^(2/3))`, with `n`
/// the ground's own (asphalt 0.012). The measure: the mean depth over bands of rows spread
/// over the whole slope, each a sixteenth of its length wide, over the middle quarter of the
/// columns ([`in_the_middle`]), against the wave at the band's middle, computed from the
/// band's rows. Two-sided, within 3 %, for every band where the wave is over 2.5 mm (under
/// that the film of 2 mm (`RUNOFF_FILM_M`) holds the row: at the top) and away from the form's
/// kink, where `r t` meets the equilibrium and a grid rounds it off. Measured: within 2 %
/// everywhere.
#[test]
fn a_slope_stands_as_deep_as_the_rain_s_kinematic_wave_says_whatever_the_cell() {
    const GRADE: f64 = 0.05;
    const ROWS: usize = 64;
    let rain_mps = RAIN_M_PER_S_DEFAULT;
    let t_s = 600.0;
    // The bands by their rows of `ROWS`, a sixteenth wide: at a thirty-second, a sixteenth,
    // an eighth, a quarter, a half and three quarters of the way down.
    let bands: [(usize, usize); 6] = [(1, 5), (3, 7), (6, 10), (14, 18), (30, 34), (46, 50)];
    let mut worst = 0.0_f64;
    for (size_m, what) in [
        (512.0, "the layer on 4 m"),
        (2048.0, "the sheet on 16 m"),
        (8192.0, "the sheet on 64 m"),
    ] {
        let (mut world, heights) = ground(size_m, 513, plane(GRADE), 1.0);
        let n = mannings_of(&world, &heights);
        let (mut layer, areas) = layer_of(&mut world, &heights);
        for _ in 0..steps_of(600) {
            layer.step(&world, Some(&heights), &areas);
        }
        let profile = profile(&layer, size_m, ROWS);
        let rain_depth = rain_mps * t_s;
        // The kink of the form: the least X at which the equilibrium reaches the rain's own
        // depth.
        let kink = (1..100_000)
            .map(|k| k as f64 * size_m / 100_000.0)
            .find(|x| kinematic_wave_m(rain_mps, *x, GRADE, n, f64::INFINITY) >= rain_depth - 1e-12)
            .unwrap_or(f64::INFINITY);
        println!(
            "SLOPE {size_m} m, {what}: Manning's n {n}; the form's kink at X = {kink:.0} m, the \
             rain's own depth after {t_s} s {:.3} mm",
            rain_depth * 1000.0
        );
        for (from, to) in bands {
            // The band's middle, from its rows: never a number beside it.
            let x_m = 0.5 * ((from + to) as f64) / ROWS as f64 * size_m;
            let got = band_mean(&profile, from, to) * 1000.0;
            let want = kinematic_wave_m(rain_mps, x_m, GRADE, n, t_s) * 1000.0;
            // The wave under 2.5 mm at this time: the film of 2 mm holds the row there, at
            // the top of the slope, and the row stands at the film over the wave's own depth.
            let at_the_film = want < 2.5;
            let at_the_kink = (x_m - kink).abs() < 2.0 * size_m / ROWS as f64;
            let off = (got - want).abs() / want;
            println!(
                "SLOPE {size_m:>4} m {what:<19} rows {from:>2} to {to:>2}, X = {x_m:>5.0} m: \
                 {got:>6.3} mm against the wave's {want:>6.3} mm, {:>5.1} %{}",
                100.0 * (got - want) / want,
                if at_the_film {
                    " (at the film)"
                } else if at_the_kink {
                    " (at the kink)"
                } else {
                    ""
                }
            );
            if at_the_film {
                continue;
            }
            // Two-sided, within 3 %: more than fell cannot stand on an even slope.
            assert!(
                got <= want * 1.03,
                "{size_m} m at {x_m} m: {got} mm over the wave's {want}"
            );
            if at_the_kink {
                // The form's kink, which a grid rounds off: within 10 % (measured 6.8 % on
                // 64 m cells at 640 m).
                assert!(
                    got >= want * 0.9,
                    "{size_m} m at the kink {x_m} m: {got} mm under the wave's {want} by more \
                     than 10 %"
                );
                continue;
            }
            assert!(
                got >= want * 0.97,
                "{size_m} m at {x_m} m: {got} mm under the wave's {want} by more than 3 %"
            );
            worst = worst.max(off);
        }
    }
    println!(
        "SLOPE the worst band away from the film and the kink: {:.1} %",
        100.0 * worst
    );
}

/// The slope over an hour of rain: every row stands against the closed form at its own X
/// (`h = min(r t, (r X n / (C sqrt(S)))^(2/3))`, `n` the ground's own), at ten, twenty and
/// sixty minutes, within 3 % over the slope proper (from 48 m below the top to two cells
/// short of the foot) and within 6 % within four cells of the form's kink, where `r t` meets
/// the equilibrium and a grid rounds it off; neighbouring rows differ by at most a quarter.
/// Measured over the middle quarter of the columns: the worst row 2.0 % from the form at ten
/// minutes, 1.6 at twenty, 0.6 at sixty, 4.3 at the kink. With the mean of both depths in the
/// flux the rows near the
/// edge alternated (41 mm beside 4 after twenty minutes, a wave of two cells reaching 440 m
/// inland: `lipripple` as it was); with the giver's depth ([`Grid::upstream`], the sheet only)
/// they stand in order of their distance below the top.
#[test]
fn over_an_hour_of_rain_the_rows_stand_as_the_closed_form_says_and_neighbours_agree() {
    const GRADE: f64 = 0.05;
    let size_m = 2048.0;
    let (mut world, heights) = ground(size_m, 513, plane(GRADE), 1.0);
    let n = mannings_of(&world, &heights);
    let (mut layer, areas) = layer_of(&mut world, &heights);
    let sheet_m = layer.sheet_cell_m().unwrap_or(4.0);
    let foot = size_m / 2.0;
    let rain_mps = RAIN_M_PER_S_DEFAULT;
    let mut worst = 0.0_f64;
    let (mut worst_rows, mut worst_kink) = (0.0_f64, 0.0_f64);
    for minute in [10_u64, 20, 60] {
        while layer.steps() < steps_of(minute * 60) {
            layer.step(&world, Some(&heights), &areas);
        }
        // The row (`z`), the column (`x`) and the depth of every cell of the sheet.
        let rows: Vec<(f64, f64, f64)> = layer
            .sheet_read()
            .map(|read| {
                (
                    read.cell[1] as f64 * sheet_m + 0.5 * sheet_m,
                    read.cell[0] as f64 * sheet_m + 0.5 * sheet_m,
                    read.depth_m * 1000.0,
                )
            })
            .collect();
        // The mean depth of every row from the foot inland, by the distance below the top.
        let mut by_x: Vec<(f64, f64)> = Vec::new();
        let mut z = -foot + 0.5 * sheet_m;
        while z < foot {
            // The middle quarter of the columns only: the closed form knows no sides.
            let ds: Vec<f64> = rows
                .iter()
                .filter(|(rz, rx, _)| (rz - z).abs() < 0.5 * sheet_m && in_the_middle(*rx, size_m))
                .map(|(_, _, d)| *d)
                .collect();
            if !ds.is_empty() {
                by_x.push((z + foot, ds.iter().sum::<f64>() / ds.len() as f64));
            }
            z += sheet_m;
        }
        // The row by column at four places, every fourth column: how far the sides reach in.
        if minute == 60 {
            for x_at in [520.0, 1032.0, 1544.0, 1928.0] {
                let z_at = x_at - foot;
                // The cells of the row, by x, with their depth.
                let mut line =
                    format!("RIPPLE   X = {x_at:.0} m, the row by column (x: mm), every fourth:");
                let mut cells: Vec<(f64, f64)> = layer
                    .sheet_read()
                    .filter(|read| {
                        let rz = read.cell[1] as f64 * sheet_m + 0.5 * sheet_m;
                        (rz - z_at).abs() < 0.5 * sheet_m
                    })
                    .map(|read| {
                        (
                            read.cell[0] as f64 * sheet_m + 0.5 * sheet_m,
                            read.depth_m * 1000.0,
                        )
                    })
                    .collect();
                cells.sort_by(|a, b| a.0.total_cmp(&b.0));
                for (cx, d) in cells.iter().step_by(4) {
                    line.push_str(&format!(" {cx:.0}: {d:.2}"));
                }
                println!("{line}");
            }
        }
        println!(
            "RIPPLE {minute:>2} min: Manning's n {n}; the rows by X below the top (m: mm), every \
             eighth:"
        );
        let mut line = String::from("RIPPLE   ");
        for (x, mean) in by_x.iter().step_by(8) {
            line.push_str(&format!(" {x:.0}: {mean:.2}"));
        }
        println!("{line}");
        // The slope proper: from 48 m below the top (the film stands at 2 mm there, and the
        // wave reaches it only at 31 m) to two cells short of the foot (the last cells run
        // off the edge). Every row within 3 % of the closed form at its own X.
        // The kink of the form: the X where the rain's own depth `r t` meets the equilibrium
        // `h_eq` (743 m at n 0.012 after ten minutes, 2,104 m after twenty, none within the
        // map after sixty). A grid rounds the kink off, so the rows within four cells of it
        // on either side get a bound of their own (6 %); every other row 3 %.

        let t_s = minute as f64 * 60.0;
        let rain_depth = rain_mps * t_s;
        let kink = (0..2000)
            .map(|k| k as f64 * 2.0)
            .find(|x| kinematic_wave_m(rain_mps, *x, GRADE, n, t_s) >= rain_depth - 1e-12)
            .unwrap_or(f64::INFINITY);
        let near_kink = |x: f64| (x - kink).abs() <= 4.0 * sheet_m;
        let (mut worst_here, mut worst_x, mut worst_near) = (0.0_f64, 0.0_f64, 0.0_f64);
        for (x, mean) in by_x
            .iter()
            .filter(|(x, _)| *x > 48.0 && *x < size_m - 2.0 * sheet_m)
        {
            let want = kinematic_wave_m(rain_mps, *x, GRADE, n, t_s) * 1000.0;
            let off = (*mean - want).abs() / want.max(1e-9);
            if near_kink(*x) {
                worst_near = worst_near.max(off);
            } else if off >= worst_here {
                worst_here = off;
                worst_x = *x;
            }
        }
        println!(
            "RIPPLE {minute:>2} min: the kink of the form at X = {kink:.0} m; the worst row away \
             from it X = {worst_x:.0} m; within four cells of it the worst is {:.1} %",
            100.0 * worst_near
        );
        for pair in by_x.windows(2) {
            let (a, b) = (pair[0].1, pair[1].1);
            worst_rows = worst_rows.max((a - b).abs() / a.max(b).max(1e-9));
        }
        println!(
            "RIPPLE {minute:>2} min: the worst row of the slope proper {:>5.1} % from the closed \
             form at its own X, away from the kink; neighbouring rows at most {:.1} % apart",
            100.0 * worst_here,
            100.0 * worst_rows
        );
        worst = worst.max(worst_here);
        worst_kink = worst_kink.max(worst_near);
    }
    // Every row of the slope proper (but the film's at the top and the last two at the foot)
    // within 3 % of the closed form at its own X; the rows within four cells of the form's
    // kink, which a grid rounds off, within 6 %.
    assert!(
        worst < 0.03,
        "a row stands more than 3 % from the closed form at its X: {:.1} %",
        100.0 * worst
    );
    assert!(
        worst_kink < 0.06,
        "a row near the kink stands more than 6 % from the closed form: {:.1} %",
        100.0 * worst_kink
    );
    assert!(
        worst_rows < 0.25,
        "neighbouring rows more than a quarter apart: {:.1} %",
        100.0 * worst_rows
    );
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

/// Whether anything stands on a dry sheet is read once a step of the water, whoever asks and
/// however many: a character asks several times a tick, and reading every cell for each of
/// them cost a kilometre with a hundred characters 47 ms a tick (2026-12-31). Counted, on
/// every size of map and on flat ground as on hills.
#[test]
fn a_dry_sheet_is_read_once_a_step_however_many_characters_stand_on_it() {
    let looks_of = |size_m: f64, source: TerrainSource, men: u32| {
        let mut world = World::new("dry", 3);
        world.terrain = Some(Terrain {
            size_m,
            cell_m: 4.0,
            source,
            ..Terrain::default()
        });
        for i in 0..men {
            world
                .add_entity(EntityDraft {
                    position: [f64::from(i % 10) * 3.0, 0.0, f64::from(i / 10) * 3.0],
                    components: vec![Component::Character(Character::default())],
                    ..EntityDraft::default()
                })
                .unwrap();
        }
        let mut sim = Sim::new(world).unwrap();
        sim.step(RUNOFF_STEP_TICKS as u32);
        let before = sheet_dry_looks();
        sim.step(10 * RUNOFF_STEP_TICKS as u32);
        assert!(sim.runoff().is_empty(), "nothing rains");
        sheet_dry_looks() - before
    };
    let flat = || TerrainSource::Flat { height_m: 0.0 };
    let hills = || TerrainSource::Noise {
        seed: 3,
        relief_m: 40.0,
        feature_m: 200.0,
        octaves: 5,
        roughness: 0.5,
    };
    let mut most = 0;
    for size_m in [512.0, 768.0, 1024.0, 2048.0] {
        for (ground, source) in [("flat", flat()), ("hills", hills())] {
            let one = looks_of(size_m, source.clone(), 1);
            let many = looks_of(size_m, source, 100);
            println!(
                "{size_m} m, {ground}: 1 character {one} cells, 100 characters {many} cells \
                 in 10 steps; {} a character a tick",
                many / 100 / (10 * RUNOFF_STEP_TICKS)
            );
            most = most.max(many.max(one));
        }
    }
    // Ten steps and the question above.
    let bound = 11 * SHEET_CELLS_MAX as u64;
    assert!(most <= bound, "{most} cells looked at, {bound} at most");
}

/// Whether the ground is dry is what its cells say, after every step of a rain that begins
/// and ends, and after the document's sheet came back in a take-over.
#[test]
fn a_sheet_is_dry_exactly_while_none_of_its_cells_holds_anything() {
    let mut world = common::wide_asphalt(1024.0, 0.0);
    let field = world.terrain.as_ref().unwrap().build().unwrap();
    let (mut layer, areas) = layer_of(&mut world, &field);
    let agrees = |layer: &Runoff| {
        let holds = layer.len() + layer.sheet_len() > 0;
        assert_eq!(layer.is_empty(), !holds);
        assert_eq!(layer.view().is_none(), !holds);
        holds
    };
    assert!(!agrees(&layer));
    layer.step(&world, Some(&field), &areas);
    assert!(!agrees(&layer), "no rain yet");
    world.environment.rain = 1.0;
    layer.step(&world, Some(&field), &areas);
    assert!(agrees(&layer), "the first step of rain");
    // The water kept in the document, and taken over by a layer that is dry.
    world.runoff = layer.document();
    let mut taken = Runoff::of(&mut World::new("other", 1), Some(&field));
    assert!(!agrees(&taken));
    taken.take_over(&mut world, Some(&field), &areas, true, &[], None);
    assert!(agrees(&taken), "the document's sheet");
    // A copy (a checkpoint, a replica) and what a stop keeps and a new play begins from.
    assert!(agrees(&taken.clone()));
    world.runoff = taken.document();
    assert!(agrees(&Runoff::of(&mut world, Some(&field))));
    // One cell alone holds water, and the ground under it is dug below a pond: the cell
    // leaves with its water, and what is left is dry. The other way round it is not.
    let mut lone = World::new("other", 1);
    let mut dug = Runoff::of(&mut lone, Some(&field));
    world.runoff = Some(gamecraft_world::Runoff {
        sheet_cell_m: Some(8.0),
        sheet: vec![gamecraft_world::RunoffCell {
            cell: [10, 10],
            depth_m: 0.05,
            wetness: 1.0,
        }],
        ..gamecraft_world::Runoff::default()
    });
    dug.take_over(&mut world, Some(&field), &areas, true, &[], None);
    assert!(agrees(&dug), "one cell holds");
    assert_eq!(dug.sheet_len(), 1);
    let before = dug.clone();
    world
        .add_entity(EntityDraft {
            position: [84.0, 0.0, 84.0],
            components: vec![Component::Water(Water {
                level_m: 0.5,
                outline: vec![[-6.0, -6.0], [6.0, -6.0], [6.0, 6.0], [-6.0, 6.0]],
                ..Water::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let pond = gamecraft_world::water_areas(&world);
    let moved = [MovedRect {
        min: [80.0, 80.0],
        max: [88.0, 88.0],
    }];
    dug.take_over(&mut world, Some(&field), &pond, false, &moved, None);
    assert!(!agrees(&dug), "the one wet cell went under the pond");
    assert!(agrees(&before), "the copy taken before holds what it held");
    // A thin film dries up: from some step on it is dry, and says so in that step.
    world.environment.rain = 0.0;
    let mut dried = false;
    for _ in 0..20_000 {
        layer.step(&world, Some(&field), &areas);
        if !agrees(&layer) {
            dried = true;
            break;
        }
    }
    assert!(dried, "{} cells still hold", layer.sheet_len());
}

/// On a slope the ground of a cell of the sheet, the mean of its square, lies over the feet of
/// whoever stands on its lower half. A dry cell has no water to stand in there: forty
/// characters on dry ground read none, wade in none and float in none while one cell of the
/// map, 700 m away, holds a puddle. Until 2026-12-31 they did. Whoever stands in the puddle
/// reads it.
#[test]
fn a_dry_cell_of_the_sheet_is_no_water_to_stand_in() {
    let (mut world, field) = ground(1024.0, 129, |x, z| -0.12 * x - 0.04 * z, 0.0);
    let stand = |world: &mut World, x: f64, z: f64| {
        world
            .add_entity(EntityDraft {
                position: [x, field.height_at(x, z).unwrap(), z],
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .unwrap()
    };
    let dry: Vec<_> = (0..40u32)
        .map(|i| {
            let (column, row) = (f64::from(i % 8), f64::from(i / 8));
            stand(&mut world, column * 1.3 - 5.0, row * 1.7)
        })
        .collect();
    // In the puddle's cell, which begins at (480, 480).
    let wet = stand(&mut world, 482.0, 484.0);
    world.runoff = Some(gamecraft_world::Runoff {
        sheet_cell_m: Some(8.0),
        sheet: vec![gamecraft_world::RunoffCell {
            cell: [60, 60],
            depth_m: 0.3,
            wetness: 1.0,
        }],
        ..gamecraft_world::Runoff::default()
    });
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    assert!(sim.runoff().sheet_len() > 0, "the puddle stands");
    let read: Vec<f64> = dry.iter().filter_map(|id| sim.water_depth(*id)).collect();
    let deepest = read.iter().copied().fold(0.0, f64::max);
    assert!(
        read.is_empty(),
        "{} of 40 on dry ground read water, up to {deepest:.3} m deep",
        read.len()
    );
    assert!(sim.water_depth(wet).is_some_and(|depth| depth > 0.0));
}
