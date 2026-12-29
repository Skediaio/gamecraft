//! Water that is placed is never kept out by a film (`docs/decisions.md`, 2026-12-27: *Placed
//! water takes the place of a film*): when the layer is full, a cell needed by a pour, a
//! source or the flow out of water deep enough to be drawn takes the place of the shallowest
//! cell under that depth; the rain's visits and the flow out of films are refused as before.
//!
//! The case is the one of `runoff_cost.rs`: full rain on a flat world 8 km wide whose ground
//! takes none of it, the layer full of the films a kept run left (until the sheet the rain
//! filled it within seconds; `docs/design/run-water.md`, *The sheet*). Then, on dry ground
//! 2 km from the origin, a pond is poured and a spring is set: before the rule the pour was
//! refused as `Full` and the spring's water was counted as refused, and nothing stood there.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach its helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_math::Rng;
use gamecraft_sim::{RAIN_VISITS_PER_STEP, RUNOFF_STEP_TICKS, RunoffError, Sim, TICK_HZ, Work};
use gamecraft_world::{
    Component, EntityDraft, Material, RunoffSource, Terrain, TerrainSource, World,
    limits::{RUNOFF_CELLS_MAX, RUNOFF_DRAWN_M, RUNOFF_GIVE_WAY_MAX},
};

/// Where the pond is poured and the spring stands: dry ground, far from the origin.
const AT: [f64; 2] = [2000.0, 2000.0];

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
    world.materials.insert(
        "asphalt".to_owned(),
        Material {
            spall: None,
            effect: None,
            resistance_mpa: 5.0,
            hard: false,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 0.0,
            density_kg_m3: Some(1600.0),
            wear: None,
        },
    );
    world.environment.rain = rain;
    world
}

/// A simulation of the case with the layer full of the films a kept run left, the rain still
/// falling, and no film where the pond will be poured.
fn full_of_films() -> Sim {
    let mut world = wide(1.0);
    let pond = [(AT[0] / 4.0).floor() as i64, (AT[1] / 4.0).floor() as i64];
    let kept = gamecraft_world::Runoff {
        cells: common::kept_films(&[pond]),
        ..gamecraft_world::Runoff::default()
    };
    world.runoff = Some(kept);
    let mut sim = Sim::new(world).unwrap();
    sim.step(15 * TICK_HZ);
    assert_eq!(sim.runoff().len(), RUNOFF_CELLS_MAX, "the layer is full");
    assert!(
        sim.runoff().read_at(AT[0], AT[1]).is_none(),
        "no cell is held where the pond will be"
    );
    sim
}

/// The rain of the running world, as a game master's command sets it.
fn rain(sim: &mut Sim, rain: f64) {
    let mut world = sim.world().clone();
    world.environment.rain = rain;
    sim.replace_world(world).unwrap();
}

/// Places a spring of `rate` m³/s at `at`.
fn spring(sim: &mut Sim, at: [f64; 2], rate: f64) {
    let mut world = sim.world().clone();
    world
        .add_entity(EntityDraft {
            name: "Spring".into(),
            position: [at[0], 0.0, at[1]],
            components: vec![Component::RunoffSource(RunoffSource {
                rate_m3_per_s: rate,
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    sim.replace_world(world).unwrap();
}

/// The pond round `at` on the flat ground: how many cells hold the drawn depth or more
/// within `reach` metres (a pond, not the films round it), their cubic metres, and the
/// deepest, metres.
fn pond_cells(sim: &Sim, at: [f64; 2], reach: f64) -> (usize, f64, f64) {
    let area = sim.runoff().cell_m() * sim.runoff().cell_m();
    let (mut cells, mut volume, mut deepest) = (0usize, 0.0_f64, 0.0_f64);
    for read in sim.runoff().read() {
        let x = (read.cell[0] as f64 + 0.5) * sim.runoff().cell_m();
        let z = (read.cell[1] as f64 + 0.5) * sim.runoff().cell_m();
        if (x - at[0]).abs() <= reach
            && (z - at[1]).abs() <= reach
            && read.depth_m >= RUNOFF_DRAWN_M
        {
            cells += 1;
            volume += read.depth_m * area;
            deepest = deepest.max(read.depth_m);
        }
    }
    (cells, volume, deepest)
}

/// The water standing within `reach` metres of `at`, cubic metres, and the most any cell
/// there holds, metres.
fn pond_around(sim: &Sim, at: [f64; 2], reach: f64) -> (f64, f64) {
    let area = sim.runoff().cell_m() * sim.runoff().cell_m();
    let (mut volume, mut deepest) = (0.0_f64, 0.0_f64);
    for read in sim.runoff().read() {
        let x = (read.cell[0] as f64 + 0.5) * sim.runoff().cell_m();
        let z = (read.cell[1] as f64 + 0.5) * sim.runoff().cell_m();
        if (x - at[0]).abs() <= reach && (z - at[1]).abs() <= reach {
            volume += read.depth_m * area;
            deepest = deepest.max(read.depth_m);
        }
    }
    (volume, deepest)
}

/// The most of every count over the steps in `ticks` ticks.
fn most(sim: &mut Sim, ticks: u32) -> Work {
    let mut most = Work::default();
    for _ in 0..ticks {
        sim.step(1);
        let tick = sim.tick_work();
        if tick.runoff_visits > 0 || tick.runoff_cells > 0 {
            let work = sim.runoff().work();
            most.gave_way = most.gave_way.max(work.gave_way);
            most.cells = most.cells.max(work.cells);
        }
    }
    most
}

/// The oracle: the same pour and the same spring on the same flat ground, the rain off, so
/// the layer is never full and nothing gives way. How the pond lies then is how it must lie
/// while films hold the layer.
fn oracle_pond() -> (usize, f64, f64) {
    let mut sim = Sim::new(wide(0.0)).unwrap();
    sim.pour_water(AT, 50.0).unwrap();
    spring(&mut sim, AT, 1.0);
    sim.step(20 * TICK_HZ);
    pond_cells(&sim, AT, 400.0)
}

#[test]
fn a_pour_and_a_spring_stand_as_a_pond_that_spreads_while_films_hold_the_layer() {
    let (oracle_cells, oracle_volume, oracle_deepest) = oracle_pond();
    println!(
        "PLACED the oracle, the rain off: the pond lies over {oracle_cells} cells, \
         {oracle_volume} m3, the deepest {oracle_deepest} m"
    );
    assert!(
        oracle_cells > 100,
        "the oracle's pond spreads: {oracle_cells} cells"
    );

    let mut sim = full_of_films();
    let films = sim.runoff().on_grid_m3();
    let ledger = sim.runoff().ledger();

    // A pond of 50 m3 on dry ground: taken, and it stands.
    sim.pour_water(AT, 50.0)
        .expect("a pour takes the place of a film");
    let (volume, deepest) = pond_around(&sim, AT, 8.0);
    assert!(
        volume >= 50.0 - 1e-6 && deepest > 0.5,
        "the pour stands where it was poured: {volume} m3, {deepest} m deep"
    );
    assert_eq!(sim.runoff().len(), RUNOFF_CELLS_MAX, "a film gave way");
    let after = sim.runoff().ledger();
    assert!(
        (after.given_m3 - ledger.given_m3 - 50.0).abs() < 1e-9,
        "the pour counts as given: {:?}",
        after
    );
    assert!(
        after.evaporated_m3 > ledger.evaporated_m3,
        "the film that gave way counts as evaporated"
    );
    let identity = |sim: &Sim| {
        let l = sim.runoff().ledger();
        l.given_m3
            - (sim.runoff().on_grid_m3()
                + l.soaked_m3
                + l.percolated_m3
                + l.evaporated_m3
                + l.spilled_m3)
    };
    assert!(
        identity(&sim).abs() < 1e-6 * films.max(1.0),
        "the ledger closes after the pour: {:?}",
        identity(&sim)
    );

    // A spring of a cubic metre a second, the rain still falling: its water is taken too,
    // and the pond spreads as it does when the layer is not full. The flow makes room for
    // the cells the pond spreads to.
    spring(&mut sim, AT, 1.0);
    let before = sim.runoff().ledger();
    let gave_way = most(&mut sim, 20 * TICK_HZ).gave_way;
    let after = sim.runoff().ledger();
    let taken = after.given_m3 - before.given_m3;
    assert!(
        taken > 19.0,
        "the spring's water is taken while films hold the layer: {taken} m3 of 20"
    );
    let (cells, volume, deepest) = pond_cells(&sim, AT, 400.0);
    println!(
        "PLACED after 20 s: the spring gave {taken} m3; the pond lies over {cells} cells, \
         {volume} m3, the deepest {deepest} m (the oracle: {oracle_cells} cells, \
         {oracle_volume} m3, {oracle_deepest} m); the most films that gave way in a step: \
         {gave_way}"
    );
    assert!(
        gave_way > 0,
        "the flow makes room for the pond as it spreads"
    );
    // The pond is flat as the oracle's (no column) and spreads over many cells. That it
    // spreads slower than the oracle's, and comes to rest on fewer cells, is the rule's
    // second condition at work (a cell is made only while it would hold more than the film
    // it displaces): without it the films of the card's own world are destroyed under the
    // rain, 256 a step. Decided: `decisions.md`, 2026-12-27, with the three variants' figures.
    assert!(
        deepest < oracle_deepest * 2.0 + 0.02,
        "no column stands where the oracle's pond is flat: {deepest} m against {oracle_deepest} m"
    );
    assert!(cells >= 50, "the pond spreads over many cells: {cells}");
    assert!(
        (identity(&sim)).abs() < 1e-3,
        "the ledger closes: {:?}",
        identity(&sim)
    );
}

/// The layer as a joiner gets it: every cell as it stands, to the bit.
fn layer_cells(sim: &Sim) -> Vec<([i64; 2], u64, u64)> {
    sim.runoff()
        .read()
        .map(|read| (read.cell, read.depth_m.to_bits(), read.wetness.to_bits()))
        .collect()
}

#[test]
fn the_layer_as_a_joiner_gets_it_the_same_way() {
    // A joiner, a kept run and a replay all start from the document and the commands, and
    // the layer comes to them cell by cell from the document; the layer steps every third
    // tick, on ticks that are a multiple of three, so a replay steps it where the running
    // world did. Nothing that decides which cell gives way may live in the running layer
    // between calls, or a joiner would choose another cell. So: the same commands on two
    // layers, with pours between the steps and springs on a full layer of films, and a
    // joiner made anew from the other's kept world twice over: right after a step of the
    // layer, and after the pours but before the step (two ticks of every three are that:
    // a joiner that arrives then has no memory of the pours, and must choose as the
    // running layer does). Small pours are among them: under 0.08 m3 on 16 m2 is a film,
    // the kind a first build protected by a list of its own. After every step of the layer
    // the two are the same to the bit.
    let mut straight = full_of_films();
    rain(&mut straight, 0.0);
    let mut again = Sim::new(straight.clone().into_world()).unwrap();
    assert_eq!(layer_cells(&straight), layer_cells(&again), "at the start");
    let mut rng = Rng::new(11);
    let (mut pours, mut gave) = (0usize, 0usize);
    for step in 0..60 {
        let mut poured: Vec<([f64; 2], f64)> = Vec::new();
        for _ in 0..3 {
            let at = [rng.range(-4000.0, 4000.0), rng.range(-4000.0, 4000.0)];
            // One pour in two is small: a film, under the drawn depth on this cell.
            let v = if rng.below(2) == 0 {
                rng.range(0.01, 0.08)
            } else {
                rng.range(0.5, 30.0)
            };
            poured.push((at, v));
        }
        // Half the steps: the joiner arrives right after the step, before the pours.
        if step % 2 == 0 {
            again = Sim::new(straight.clone().into_world()).unwrap();
        }
        for &(at, v) in &poured {
            let ra = straight.pour_water(at, v);
            let rb = again.pour_water(at, v);
            assert_eq!(ra, rb, "both pour, or both refuse, before step {step}");
            pours += usize::from(ra.is_ok());
        }
        if step == 20 || step == 45 {
            let at = [rng.range(-4000.0, 4000.0), rng.range(-4000.0, 4000.0)];
            for sim in [&mut straight, &mut again] {
                spring(sim, at, 0.5);
            }
        }
        // The other half: the joiner arrives after the pours, before the step, and pours
        // nothing itself: the running layer's pours are the document's cells now.
        if step % 2 == 1 {
            again = Sim::new(straight.clone().into_world()).unwrap();
        }
        straight.step(RUNOFF_STEP_TICKS as u32);
        again.step(RUNOFF_STEP_TICKS as u32);
        let (a, b) = (layer_cells(&straight), layer_cells(&again));
        if a != b {
            let only_a: Vec<_> = a.iter().filter(|x| !b.contains(x)).collect();
            let only_b: Vec<_> = b.iter().filter(|x| !a.contains(x)).collect();
            panic!(
                "the layers after step {step}: {} cells of {} differ; only straight: {:?}; \
                 only again: {:?}; gave way {} and {}",
                only_a.len().max(only_b.len()),
                a.len(),
                &only_a[..only_a.len().min(4)],
                &only_b[..only_b.len().min(4)],
                straight.runoff().work().gave_way,
                again.runoff().work().gave_way
            );
        }
        assert!(
            a.len() <= RUNOFF_CELLS_MAX && b.len() <= RUNOFF_CELLS_MAX,
            "the layer stays under its cap after step {step}: {} and {}",
            a.len(),
            b.len()
        );
        gave = gave.max(straight.runoff().work().gave_way);
    }
    println!(
        "PLACED the layer as a joiner, made anew before and after the pours: {pours} pours \
         took, the most films that gave way in a step {gave}"
    );
    assert!(gave > 0, "the test reaches the rule");
}

#[test]
fn a_cell_the_layer_has_room_for_is_made_whatever_it_would_hold() {
    // (a) Near the cap but not at it, a cell the flow makes out of drawn-deep water is
    // made whatever it would receive: the layer has room for it, and no film gives way.
    // A first build refused it when it would receive less than the shallowest film, and
    // stopped every cell after it.
    // The layer is filled through the document to the cap less three: films, with a block
    // of 2 cm beside dry ground, whose east faces would make cells that receive little.
    let cell_m = 4.0;
    let mut world = wide(0.0);
    world.terrain = Some(gamecraft_world::Terrain {
        size_m: 8192.0,
        cell_m: 8.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        material: Some("asphalt".to_owned()),
        ..gamecraft_world::Terrain::default()
    });
    let mut cells: Vec<gamecraft_world::RunoffCell> = Vec::new();
    // Films from [-128, -128) west to east, north to south, up to the cap less three; the
    // deep block at (0..4, -2..2), with dry ground east of it.
    for ix in -128..128 {
        for iz in -128..128 {
            if cells.len() >= RUNOFF_CELLS_MAX - 3 {
                break;
            }
            // Dry ground in a notch east of the block, which lies at (-6..-2, -2..2): the
            // first columns come first, so the block is in before the cap is reached.
            if (-2..2).contains(&ix) && (-2..2).contains(&iz) {
                continue;
            }
            let deep = (-6..-2).contains(&ix) && (-2..2).contains(&iz);
            cells.push(gamecraft_world::RunoffCell {
                cell: [ix, iz],
                depth_m: if deep { 0.02 } else { 0.001 },
                wetness: 0.0,
            });
        }
    }
    let held = cells.len();
    world.runoff = Some(gamecraft_world::Runoff {
        cells,
        cell_m: Some(cell_m),
        ..gamecraft_world::Runoff::default()
    });
    let mut sim = Sim::new(world).unwrap();
    assert_eq!(
        sim.runoff().len(),
        held,
        "the layer holds what the document gave"
    );
    let deep = sim
        .runoff()
        .read()
        .filter(|read| read.depth_m >= RUNOFF_DRAWN_M)
        .count();
    println!("PLACED room for three: {held} cells, {deep} of them drawn-deep");
    assert!(deep > 0, "the block is in");
    sim.step(RUNOFF_STEP_TICKS as u32);
    let len = sim.runoff().len();
    let made = len - held;
    println!(
        "PLACED room for three: after a step the layer holds {len} cells ({made} made); gave \
         way {}",
        sim.runoff().work().gave_way
    );
    assert_eq!(
        sim.runoff().work().gave_way,
        0,
        "no film gives way while there is room"
    );
    assert!(made >= 1, "the block's cells are made: {made}");
}

#[test]
fn no_cell_over_the_cap_is_made_when_no_film_is_left() {
    // (b) Two cells under the cap, and every cell drawn-deep: the flow out of the block
    // beside dry ground wants to make more cells than there is room for, and no film is
    // left to give way. Two are made, and not one more: a first build made one cell more
    // than there was room for, and the layer went over its cap.
    let mut world = wide(0.0);
    // Every cell at 2 cm (drawn-deep), so none is a film: two under the cap.
    let mut cells: Vec<gamecraft_world::RunoffCell> = Vec::with_capacity(RUNOFF_CELLS_MAX);
    for ix in -128..128 {
        for iz in -128..128 {
            if cells.len() >= RUNOFF_CELLS_MAX - 2 {
                break;
            }
            // Dry ground in a notch at the square's east edge, so the block's east side
            // has faces to ground the layer holds no cell of.
            if ix >= 124 && (-4..4).contains(&iz) {
                continue;
            }
            cells.push(gamecraft_world::RunoffCell {
                cell: [ix, iz],
                depth_m: 0.02,
                wetness: 0.0,
            });
        }
    }
    let held = cells.len();
    cells.sort_by_key(|c| c.cell);
    world.runoff = Some(gamecraft_world::Runoff {
        cells,
        cell_m: Some(4.0),
        ..gamecraft_world::Runoff::default()
    });
    let mut sim = Sim::new(world).unwrap();
    assert_eq!(sim.runoff().len(), held, "two under the cap");
    assert_eq!(held, RUNOFF_CELLS_MAX - 2);
    let mut most = 0usize;
    for _ in 0..6 {
        sim.step(RUNOFF_STEP_TICKS as u32);
        assert!(
            sim.runoff().len() <= RUNOFF_CELLS_MAX,
            "the layer never goes over its cap: {}",
            sim.runoff().len()
        );
        most = most.max(sim.runoff().len());
    }
    println!(
        "PLACED two under the cap, all drawn: the layer grew to {most} (the cap is \
         {RUNOFF_CELLS_MAX}); gave way {}",
        sim.runoff().work().gave_way
    );
    assert_eq!(most, RUNOFF_CELLS_MAX, "the room is taken, and no more");
}

#[test]
fn the_rain_and_the_films_push_no_cell_out() {
    // The rain alone, on the full layer: no cell gives way at any step, and the visits
    // make no cell of the layer: on this map the rain stands on the sheet
    // (`docs/design/run-water.md`, *The sheet*), and nothing is refused.
    let mut sim = full_of_films();
    let refused = sim.runoff().ledger().refused_m3;
    let sheet = sim.runoff().sheet_standing_m3();
    let most = most(&mut sim, 30 * RUNOFF_STEP_TICKS as u32);
    assert_eq!(most.gave_way, 0, "the rain pushes no film out");
    assert_eq!(
        sim.runoff().ledger().refused_m3,
        refused,
        "nothing of the rain is refused"
    );
    assert!(
        sim.runoff().sheet_standing_m3() > sheet,
        "the visits' rain stands on the sheet"
    );
    // A film's own flow makes no cell either: on flat ground every film is level with its
    // neighbours and nothing runs out of one that holds less than the drawn depth.
    assert_eq!(sim.runoff().len(), RUNOFF_CELLS_MAX);
}

#[test]
fn at_most_the_named_number_of_cells_give_way_a_step() {
    // The layer full of films under the rain, then a thousand springs come at once, on
    // dry ground spread over the map: each needs a cell in the same step, and no step
    // makes more cells give way than the named number.
    let mut sim = full_of_films();
    let cell_m = sim.runoff().cell_m();
    let held = sim
        .runoff()
        .read()
        .map(|read| read.cell)
        .collect::<std::collections::BTreeSet<_>>();
    let mut rng = Rng::new(7);
    let mut placed = 0;
    while placed < 1000 {
        let at = [rng.range(-4000.0, 4000.0), rng.range(-4000.0, 4000.0)];
        let cell = [
            (at[0] / cell_m).floor() as i64,
            (at[1] / cell_m).floor() as i64,
        ];
        if held.contains(&cell) {
            continue;
        }
        spring(&mut sim, at, 0.5);
        placed += 1;
    }
    let mut most = 0usize;
    let mut gave = 0usize;
    let mut worst_step = 0.0_f64;
    for _ in 0..60 {
        let from = std::time::Instant::now();
        sim.step(1);
        let ms = from.elapsed().as_secs_f64() * 1000.0;
        let work = sim.runoff().work();
        most = most.max(work.gave_way);
        gave += work.gave_way;
        if work.gave_way == RUNOFF_GIVE_WAY_MAX {
            worst_step = worst_step.max(ms);
        }
    }
    println!(
        "PLACED {placed} springs on dry ground while the layer is full: the most cells that \
         gave way in a step {most} (the named number is {RUNOFF_GIVE_WAY_MAX}), {gave} in 2 s; \
         the worst of those steps {worst_step:.1} ms"
    );
    assert!(most > 0, "springs make films give way");
    assert!(most <= RUNOFF_GIVE_WAY_MAX, "{most} gave way in a step");
}

#[test]
fn nothing_under_the_drawn_depth_left_is_full() {
    // A layer full of cells that each hold the drawn depth or more: a pour on ground it
    // holds no cell of is refused, and says why.
    let mut world = wide(0.0);
    world.runoff = Some(gamecraft_world::Runoff {
        // In the order of their index (`[ix, iz]`: west to east, then north to south): 181
        // columns of 181 and the rest, from [-128, -128].
        cells: (0..RUNOFF_CELLS_MAX)
            .map(|i| gamecraft_world::RunoffCell {
                cell: [i as i64 / 181 - 128, i as i64 % 181 - 128],
                depth_m: RUNOFF_DRAWN_M,
                wetness: 0.0,
            })
            .collect(),
        ..gamecraft_world::Runoff::default()
    });
    let mut sim = Sim::new(world).unwrap();
    assert_eq!(sim.runoff().len(), RUNOFF_CELLS_MAX, "the films stand");
    let error = sim
        .pour_water(AT, 1.0)
        .expect_err("nothing under the drawn depth is left to give way");
    println!("PLACED a pour where every cell holds the drawn depth: {error}");
    assert!(
        matches!(error, RunoffError::FullOfDrawnWater(_)),
        "it says that every cell holds drawn water: {error}"
    );
    assert!(
        error.to_string().contains("drawn"),
        "the error says that every cell holds water deep enough to be drawn: {error}"
    );
}

#[test]
fn the_pond_goes_the_same_way_from_a_snapshot() {
    // Determinism: the case played twice from a snapshot taken after the pour, with the
    // spring and the rain on, gives one hash; and the rain's sweep visits as many cells as
    // before.
    let mut sim = full_of_films();
    sim.pour_water(AT, 50.0).unwrap();
    spring(&mut sim, AT, 1.0);
    sim.step(5 * TICK_HZ);
    let kept = sim.clone();
    let way = |mut sim: Sim| {
        let mut fold = 0u64;
        for _ in 0..600 {
            sim.step(1);
            fold = (fold.rotate_left(5) ^ sim.state_hash()).wrapping_mul(0x1000_0000_01b3);
            assert!(sim.tick_work().runoff_visits <= RAIN_VISITS_PER_STEP as u64);
        }
        (fold, sim.runoff().ledger().evaporated_m3.to_bits())
    };
    let (first, again) = (way(sim), way(kept));
    println!("PLACED two runs from a snapshot: {first:#x?} and {again:#x?}");
    assert_eq!(first, again, "the copy goes the same way");
}

#[test]
fn a_source_is_never_made_to_give_way() {
    // The layer full of films under the drawn depth, the rain on, so that it stays full. A
    // spring comes on a film, then a second on dry ground beside it: the second needs a
    // cell, and the cell the first feeds never gives way for it.
    let mut sim = full_of_films();
    let cell_m = sim.runoff().cell_m();
    let centre = |cell: [i64; 2]| {
        [
            (cell[0] as f64 + 0.5) * cell_m,
            (cell[1] as f64 + 0.5) * cell_m,
        ]
    };
    let a = sim
        .runoff()
        .read()
        .filter(|read| read.depth_m < RUNOFF_DRAWN_M)
        .map(|read| read.cell)
        .find(|cell| {
            let east = centre([cell[0] + 1, cell[1]]);
            sim.runoff().read_at(east[0], east[1]).is_none() && (cell[0] + 1) * 4 < 4096
        })
        .expect("a film beside dry ground");
    let (a, b) = (centre(a), centre([a[0] + 1, a[1]]));
    assert!(
        sim.runoff().read_at(b[0], b[1]).is_none(),
        "dry ground beside it"
    );
    spring(&mut sim, a, 0.5);
    sim.step(2 * TICK_HZ);
    assert_eq!(sim.runoff().len(), RUNOFF_CELLS_MAX, "the layer is full");
    spring(&mut sim, b, 0.5);
    sim.step(20 * TICK_HZ);
    let (near_a, deep_a) = pond_around(&sim, a, 0.0);
    let (near_b, deep_b) = pond_around(&sim, b, 0.0);
    println!(
        "PLACED a spring on a film and one on dry ground beside it: the first's cell holds \
         {near_a} m3 ({deep_a} m), the second's {near_b} m3 ({deep_b} m); the layer holds {} \
         cells",
        sim.runoff().len()
    );
    assert!(deep_a > RUNOFF_DRAWN_M, "the first spring keeps its cell");
    assert!(deep_b > RUNOFF_DRAWN_M, "the second spring got a cell");
    assert_eq!(sim.runoff().len(), RUNOFF_CELLS_MAX, "the layer stays full");
}
