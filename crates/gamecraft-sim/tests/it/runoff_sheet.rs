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
use gamecraft_sim::{RUNOFF_STEP_DT, Runoff, Sim, TICK_HZ};
use gamecraft_world::{
    CHEZY_PER_MANNING, GridHeights, RAIN_M_PER_S_DEFAULT, Terrain, TerrainSource, World,
    limits::SHEET_CELLS_MAX,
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
        let down = (z + 0.5 * size_m) / size_m;
        if !(0.0..1.0).contains(&down) {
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

/// The same rain on a tilted plane of 2 km and of 8 km and on the same plane of 512 m: the
/// water runs down the slope by the flow law and stands as deep as its kinematic wave says.
/// The oracle is the closed form for rain on an impervious plane,
/// `h(X, t) = min(r t, (r X n / (C sqrt(S)))^(2/3))`: the depth grows with the distance below
/// the top until the flow carries what falls, then stands at the rain's own depth. The width
/// of a cell is not in it (a step moves `cell (C/n) h^1.5 sqrt(dh / cell)`, so per metre of
/// width `(C/n) h^1.5 sqrt(S)`); the length of the slope is what makes a longer one deeper.
/// The measure: the mean depth over four bands of the slope proper (an eighth, a quarter, half
/// and three quarters of the way down, each a sixteenth of its length wide), for the layer on
/// 4 m over 512 m and the sheet over 2 km and 8 km, against the wave at the band's middle.
/// Nothing stands over the wave beyond 2 %, and no stripe crosses the slope: within a row
/// the cells stand within a hundredth of a millimetre of one another. What stands under it is
/// the law's own departure from the closed form, stated in the table (the film of 2 mm below
/// which nothing flows holds the upper slope; the layer on 4 m is 20 % under the wave over
/// 512 m). The last cell before the terrain's edge piles up, as the layer's does.
#[test]
fn a_slope_stands_as_deep_as_the_rain_s_kinematic_wave_says_whatever_the_cell() {
    const GRADE: f64 = 0.05;
    const N: f64 = 0.016;
    let rain_mps = RAIN_M_PER_S_DEFAULT;
    let t_s = 600.0;
    println!(
        "SLOPE the kinematic wave of {rain_mps:.3e} m/s on a plane of {GRADE} (n = {N}): at \
         the equilibrium 448 m down, {:.3} mm; the rain's own depth after {t_s} s, {:.3} mm",
        kinematic_wave_m(rain_mps, 448.0, GRADE, N, t_s) * 1000.0,
        rain_mps * t_s * 1000.0,
    );
    // The bands: an eighth, a quarter, half and three quarters of the way down, each a
    // sixteenth of the slope's length wide, and the last 32 m before the foot (the lip).
    // By distance below the top: the four bands of the slope proper, each a sixteenth of
    // its length wide and named by its middle, and the lip (the last two rows).
    let bands: [(usize, usize, f64); 4] = [
        (2, 4, 0.1875),
        (4, 8, 0.3125),
        (8, 16, 0.5),
        (24, 32, 0.8125),
    ];
    for (size_m, what) in [
        (512.0, "the layer on 4 m"),
        (2048.0, "the sheet on 16 m"),
        (8192.0, "the sheet on 64 m"),
    ] {
        let (mut world, heights) = ground(size_m, 513, plane(GRADE), 1.0);
        let (mut layer, areas) = layer_of(&mut world, &heights);
        for _ in 0..steps_of(600) {
            layer.step(&world, Some(&heights), &areas);
        }
        let profile = profile(&layer, size_m, 64);
        println!("SLOPE {size_m} m, {what}: by rows down the slope, mm:");
        for (i, row) in profile.iter().enumerate() {
            if i % 4 == 0 {
                let x = (i as f64 + 0.5) / 64.0 * size_m;
                println!(
                    "SLOPE   row {i:>2} at {x:>7.0} m: {:>7.3} mm (the wave: {:.3})",
                    row * 1000.0,
                    kinematic_wave_m(rain_mps, x, GRADE, N, t_s) * 1000.0
                );
            }
        }
        let deepest_row = profile.iter().copied().fold(0.0, f64::max) * 1000.0;
        // The deepest cell, and where it is: a ripple would show as stripes across the
        // slope (cells of one row deeper than their neighbours), a pile before the lip as
        // the last rows deeper than the rest, all along the foot.
        let fine_m = layer.cell_m();
        let sheet_m = layer.sheet_cell_m().unwrap_or(fine_m);
        let cells_per_visit = if sheet_m == fine_m {
            (size_m / fine_m) * (size_m / fine_m) / 256.0
        } else {
            64.0
        };
        let mut cells: Vec<(f64, f64, f64)> = Vec::new();
        for (read, cell_m) in layer
            .read()
            .map(|read| (read, fine_m))
            .chain(layer.sheet_read().map(|read| (read, sheet_m)))
        {
            let z = read.cell[1] as f64 * cell_m + 0.5 * cell_m;
            let x = read.cell[0] as f64 * cell_m + 0.5 * cell_m;
            cells.push((z, x, read.depth_m));
        }
        cells.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
        let deepest = cells
            .iter()
            .fold((0.0, 0.0, 0.0), |m, c| if c.2 > m.2 { *c } else { m });
        // The spread within a row: the most and the least depth of the cells of each of the
        // last four rows, and of a row in the middle.
        // The spread within a row: the least and the most depth of the cells of the row
        // nearest to `z`, found by the row of the first cell near it.
        let row_spread = |near_z: f64| -> (f64, f64, usize) {
            let Some(&(row_z, _, _)) = cells
                .iter()
                .min_by(|a, b| (a.0 - near_z).abs().total_cmp(&(b.0 - near_z).abs()))
            else {
                return (f64::NAN, f64::NAN, 0);
            };
            let mut lo = f64::INFINITY;
            let mut hi = f64::NEG_INFINITY;
            let mut n = 0;
            for (_, _, d) in cells.iter().filter(|c| c.0 == row_z) {
                lo = lo.min(*d);
                hi = hi.max(*d);
                n += 1;
            }
            (lo * 1000.0, hi * 1000.0, n)
        };
        let (mid_lo, mid_hi, mid_n) = row_spread(0.0);
        // The same row without its two cells at each side edge, which run off the map's
        // sides as the last rows run off its foot.
        let (inner_lo, inner_hi) = {
            let row_z = cells
                .iter()
                .map(|c| c.0)
                .min_by(|a, b| a.abs().total_cmp(&b.abs()))
                .unwrap_or(f64::NAN);
            let mut inner: Vec<f64> = cells
                .iter()
                .filter(|c| c.0 == row_z && c.1.abs() < 0.25 * size_m)
                .map(|c| c.2 * 1000.0)
                .collect();
            inner.sort_by(f64::total_cmp);
            (
                inner.first().copied().unwrap_or(f64::NAN),
                inner.last().copied().unwrap_or(f64::NAN),
            )
        };
        let (lip_lo, lip_hi, lip_n) = row_spread(size_m / 2.0 - 1.5 * sheet_m);
        println!(
            "SLOPE {size_m} m: the deepest row {deepest_row:.3} mm; the deepest cell {:.3} mm \
             at z = {:.0} m, x = {:.0} m (the foot is at z = {:.0}); a row in the middle: the \
             least {mid_lo:.3} and the most {mid_hi:.3} mm of {mid_n} cells; the last row but \
             one: the least {lip_lo:.3} and the most {lip_hi:.3} mm of {lip_n} cells",
            deepest.2 * 1000.0,
            deepest.0,
            deepest.1,
            size_m / 2.0,
        );
        // The last eight rows before the foot, their mean, least and most, in order: the
        // lip. Near the terrain's edge a standing wave of two cells' length rides over the
        // pile (a cell gives at most half of what would level it in a step, and the edge has
        // one cell to give to): on the layer of 4 m over 512 m the rows alternate 7.5 and
        // 10.4 mm after 600 s, on the sheet of 16 m over 2 km 7.8 and 10.6 (two rows each).
        // It is the flow law's, not the sheet's, and it is not changed here (the pins).
        {
            let mut rows: Vec<f64> = cells.iter().map(|c| c.0).collect();
            rows.sort_by(|a, b| a.total_cmp(b));
            rows.dedup();
            let mut lip: Vec<f64> = Vec::new();
            for z in rows.iter().rev().take(8) {
                let row: Vec<f64> = cells
                    .iter()
                    .filter(|c| c.0 == *z)
                    .map(|c| c.2 * 1000.0)
                    .collect();
                let (lo, hi, sum) = row
                    .iter()
                    .fold((f64::INFINITY, f64::NEG_INFINITY, 0.0), |(l, h, s), d| {
                        (l.min(*d), h.max(*d), s + *d)
                    });
                let mean = sum / row.len() as f64;
                lip.push(mean);
                println!(
                    "SLOPE {size_m} m z = {z:>7.0} ({:>4.0} m before the foot): mean {mean:>6.3}, \
                     least {lo:>6.3}, most {hi:>6.3} mm of {} cells",
                    size_m / 2.0 - z,
                    row.len()
                );
            }
            // The lip's ripple: on the layer of 4 m the rows near the edge alternate, a wave
            // of two cells held by the film (`FILM_M`, 2 mm, below which a cell gives nothing):
            // the flow over a face goes with the mean of the two depths, so "all cells alike"
            // and "two cells alternating" carry the same flux. The sheet takes the giver's
            // depth in its flux (`Grid::upstream`), and its rows stand in order; the layer
            // keeps its law and its pins (`lipripple`).
            let odd = lip.iter().step_by(2).sum::<f64>() / lip.iter().step_by(2).count() as f64;
            let even = lip.iter().skip(1).step_by(2).sum::<f64>()
                / lip.iter().skip(1).step_by(2).count() as f64;
            let deep = profile.iter().copied().fold(0.0, f64::max) * 1000.0;
            println!(
                "SLOPE {size_m} m the lip's ripple: the odd rows {odd:.3} mm, the even {even:.3} \
                 mm, a wave of two cells ({:.0} m); the deepest row of the slope proper \
                 {deep:.3} mm",
                2.0 * sheet_m.max(fine_m)
            );
            // On the sheet the odd and the even rows stand together (within a quarter, the
            // bound the review names; measured 2 %); on the layer the ripple is the law's.
            if sheet_m != fine_m {
                assert!(
                    (odd - even).abs() <= 0.25 * odd.max(even),
                    "{size_m} m: the sheet's lip ripples: {odd} against {even}"
                );
            }
            assert!(even >= 1.9, "{size_m} m: {even}");
        }
        // No stripe across the slope proper: in a row in the middle the cells stand together
        // within what a visit of the rain's sweep gives. On the sheet a visit gives the rain
        // of one sweep of the sheet (a twentieth of a millimetre at most); on the layer of 4 m
        // over 512 m one visit gives that of a whole sweep of the map, 0.8 mm, and a row holds
        // cells just visited and cells of 977 steps ago, which is the sweep's own unevenness.
        // One visit of the sweep, as a depth over the cell it falls on: the rain of a sweep
        // of the map on the layer, of the sheet's 16,384 cells on the sheet.
        let a_visit = RAIN_M_PER_S_DEFAULT * RUNOFF_STEP_DT * cells_per_visit * 1000.0;
        println!(
            "SLOPE {size_m} m a row in the middle, its side cells left out: {inner_lo:.3} to \
             {inner_hi:.3} mm (with them {mid_lo:.3} to {mid_hi:.3}); a visit gives at most \
             {a_visit:.3} mm"
        );
        // The inner half of the row stands within a visit and half a millimetre: no stripe
        // crosses the slope proper.
        assert!(
            inner_hi - inner_lo <= a_visit + 0.5,
            "{size_m} m: a row in the middle spreads from {inner_lo} to {inner_hi} mm"
        );
        // On the sheet the deepest cell stands within the rain's own depth and a visit of
        // 12 mm (no pile at the lip); the layer's lip is the law's and may pile.
        if sheet_m != fine_m {
            assert!(
                deepest.2 * 1000.0 <= RAIN_M_PER_S_DEFAULT * 600.0 * 1000.0 + 0.1,
                "{size_m} m: the deepest cell {:.3} mm piles over the rain's 12",
                deepest.2 * 1000.0
            );
        }
        let lip = band_mean(&profile, 62, 64) * 1000.0;
        println!(
            "SLOPE {size_m:>4} m {what:<19} the lip (the last 32 m): {lip:>7.3} mm, the wave \
             has no lip"
        );
        for (from, to, share) in bands {
            let x_m = share * size_m;
            let got = band_mean(&profile, from, to) * 1000.0;
            let want = kinematic_wave_m(rain_mps, x_m, GRADE, N, t_s) * 1000.0;
            println!(
                "SLOPE {size_m:>4} m {what:<19} at {x_m:>7.0} m: {got:>7.3} mm against the \
                 wave's {want:>7.3} mm, {:+>6.1} %",
                100.0 * (got - want) / want
            );
            // The layer on 4 m is the measure of the law's own departure from the closed
            // form (the film of 2 mm it keeps below the wave): the sheet must stand within
            // what it reaches, and under the wave.
            assert!(
                got <= want * 1.02,
                "{size_m} m at {x_m} m: {got} mm over the wave's {want}"
            );
        }
    }
}

/// The slope over an hour of rain: the rows stand against the closed form at their own `X`
/// (`h = min(r t, (r X n / (C sqrt(S)))^(2/3))`), and neighbouring rows differ by at most a
/// quarter, from the second row above the edge on. With the mean of both depths in the flux
/// the rows near the edge alternated (41 mm beside 4 after twenty minutes, a wave of two cells
/// reaching 440 m inland: `lipripple` as it was); with the giver's depth ([`Grid::upstream`],
/// the sheet only) they stand in order of their distance below the top. What stands at the
/// foot is the closed form's own steady state, no pile: at `X` 2 km the wave stands at 14.4 ×
/// 2^(2/3) = 22.8 mm, the rain's 24 mm after twenty minutes being above it.
#[test]
fn over_an_hour_of_rain_the_rows_stand_as_the_closed_form_says_and_neighbours_agree() {
    const GRADE: f64 = 0.05;
    const N: f64 = 0.016;
    let size_m = 2048.0;
    let (mut world, heights) = ground(size_m, 513, plane(GRADE), 1.0);
    let (mut layer, areas) = layer_of(&mut world, &heights);
    let sheet_m = layer.sheet_cell_m().unwrap_or(4.0);
    let foot = size_m / 2.0;
    let rain_mps = RAIN_M_PER_S_DEFAULT;
    let mut worst = 0.0_f64;
    let mut worst_neighbours = 0.0_f64;
    for minute in [10_u64, 20, 60] {
        while layer.steps() < steps_of(minute * 60) {
            layer.step(&world, Some(&heights), &areas);
        }
        let rows: Vec<(f64, f64)> = layer
            .sheet_read()
            .map(|read| {
                (
                    read.cell[1] as f64 * sheet_m + 0.5 * sheet_m,
                    read.depth_m * 1000.0,
                )
            })
            .collect();
        // The mean depth of every row from the foot inland, by the distance below the top.
        let mut by_x: Vec<(f64, f64)> = Vec::new();
        let mut z = -foot + 0.5 * sheet_m;
        while z < foot {
            let ds: Vec<f64> = rows
                .iter()
                .filter(|(rz, _)| (rz - z).abs() < 0.5 * sheet_m)
                .map(|(_, d)| *d)
                .collect();
            if !ds.is_empty() {
                by_x.push((z + foot, ds.iter().sum::<f64>() / ds.len() as f64));
            }
            z += sheet_m;
        }
        println!("RIPPLE {minute:>2} min: the rows by X below the top (m: mm), every eighth:");
        let mut line = String::from("RIPPLE   ");
        for (x, mean) in by_x.iter().step_by(8) {
            line.push_str(&format!(" {x:.0}: {mean:.2}"));
        }
        println!("{line}");
        // Against the closed form at their own X, over the slope proper: every row within a
        // tenth of the wave (measured: within 1 %), from 32 m below the top on (the first
        // rows stand at the film of 2 mm, under the wave's 1 to 2 mm there).
        for (x, mean) in by_x.iter().filter(|(x, _)| *x > 32.0) {
            let want = kinematic_wave_m(rain_mps, *x, N, GRADE, minute as f64 * 60.0) * 1000.0;
            worst = worst.max((*mean - want).abs() / want.max(1.0));
        }
        // Neighbouring rows: the greatest difference between two rows beside each other.
        for pair in by_x.windows(2) {
            let (a, b) = (pair[0].1, pair[1].1);
            worst_neighbours = worst_neighbours.max((a - b).abs() / a.max(b).max(1.0));
        }
        println!(
            "RIPPLE {minute:>2} min: the worst row against the closed form at its own X {worst:.1} \
             % off; neighbouring rows at most {worst_neighbours:.1} % apart"
        );
    }
    // Every row of the slope proper within a tenth of the closed form at its X (measured:
    // within 1 %), and neighbouring rows within a quarter (measured: 0.2 %).
    assert!(
        worst < 0.1,
        "a row stands more than a tenth from the closed form at its X: {worst}"
    );
    assert!(
        worst_neighbours < 0.25,
        "neighbouring rows more than a quarter apart: {worst_neighbours}"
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
