//! Water runs downhill in every direction (`docs/design/run-water.md`, *The flow*): over a
//! face between two cells the water goes from the higher water surface to the lower, whichever
//! side of the face it is on. A plane tilted down to the west, the north, the east and the
//! south takes a pour at its high side to its low edge in one time and in one volume,
//! whichever way it is tilted, since a mirrored world gives the same physics; an L-shaped pit
//! filled at one end levels to one surface in a bounded time; and the ledger closes at every
//! tick of both.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::{RUNOFF_STEP_DT, RUNOFF_STEP_TICKS, Sim};
use gamecraft_world::limits::RUNOFF_FILM_M as FILM_M;
use gamecraft_world::{
    CHEZY_PER_MANNING, GridHeights, Material, Runoff, Surface, Terrain, TerrainSource, World,
};

/// The side of the ground's square, metres.
const SIZE_M: f64 = 64.0;
/// The ground's sample, metres. A cell of the layer (4 m, the engine's) has its centre on a
/// sample, so the ground a cell reads is the sample under its centre and no interpolation.
const SAMPLE_M: f64 = 2.0;
/// A cell of the layer's side, metres.
const CELL_M: f64 = 4.0;
/// How far the tilted planes drop a metre.
const SLOPE: f64 = 0.05;
/// The pit's depth, metres.
const PIT_M: f64 = 1.0;
/// The pour on a tilted plane, cubic metres: a metre of water on one cell.
const POUR_M3: f64 = 16.0;
/// Where the pour stands on the plane tilted down east: the centre of the cell x -24 to -20,
/// z -4 to 0, two cells from the high edge and in a row by the middle of the side edges.
const POUR_AT: [f64; 2] = [-22.0, -2.0];
/// How long a pour on a tilted plane is followed, steps of the layer (a minute): what ran off
/// the low edge by then is the volume that arrived.
const HORIZON_STEPS: u64 = 1200;
/// The latest step of the layer by which the pour reaches the low edge, on any of the four
/// planes (30 s). A sheet of water `h` deep on a slope `S` runs at `C * h^(3/2) * sqrt(S)` a
/// metre of width, so a kinematic wave of it travels at `1.5 * C * sqrt(S) * sqrt(h)`
/// (the derivative of the flow by the depth): with `C` 50 and `S` 0.05, 5.3 m/s where the
/// sheet is 10 cm deep and 2.7 m/s at 2.5 cm. From the pour to the low edge is 52 m: 10 s
/// for a sheet that never thinned below 10 cm, 19 s for one at 2.5 cm all the way, which is
/// the metre poured spread over four rows of thirteen cells.
const ARRIVAL_BOUND_STEPS: u64 = 600;
/// How far apart the arrival steps of the four planes may be: one step of the layer either way
/// of the mean, for the summations differ in their order where the planes are mirrored.
const ARRIVAL_TOLERANCE_STEPS: f64 = 1.0;
/// How far the volumes may differ between the four planes, relative: the planes are the same
/// world mirrored, so their steps differ only in the order of their sums.
const SAME_RELATIVE: f64 = 1e-6;
/// How far the depth on a cell may differ between two planes, metres: a micron, where a cell
/// that holds the film or more is compared. What a cell holds under the film it keeps: it
/// stopped flowing by the rule, and on one plane the last bit of a sum may have left it a
/// hair under the film and on the other a hair over.
const SAME_DEPTH_M: f64 = 1e-6;
/// The level a pit is said to have levelled to: its cells' water surfaces within this, metres.
const FLAT_M: f64 = 1e-3;
/// The centre of the first cell's of a row of the plane tilted down east, and of the last's.
const FIRST_M: f64 = -30.0;
const LAST_M: f64 = 30.0;
/// How high the rim along three edges of a tilted plane stands over the plane, metres: more
/// than the pour is deep over its own ground, so the water leaves over the low edge alone.
const RIM_M: f64 = 5.0;

/// Asphalt as a material of a world: the surface under that name is the engine's, which takes
/// no water and is smooth to a sheet of it.
fn asphalt() -> Material {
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

/// A world of asphalt, `SIZE_M` square in samples of `SAMPLE_M` metres, with the ground
/// `height` gives and standing water that never dries: nothing soaks and nothing evaporates,
/// so only the flow is seen.
fn site(name: &str, height: impl Fn(f64, f64) -> f64) -> World {
    let n = (SIZE_M / SAMPLE_M) as usize + 1;
    let mut heights = Vec::with_capacity(n * n);
    for row in 0..n {
        for col in 0..n {
            let x = -0.5 * SIZE_M + col as f64 * SAMPLE_M;
            let z = -0.5 * SIZE_M + row as f64 * SAMPLE_M;
            heights.push(height(x, z));
        }
    }
    let mut world = World::new(name, 7);
    world.terrain = Some(Terrain {
        size_m: SIZE_M,
        cell_m: SAMPLE_M,
        source: TerrainSource::Grid {
            cols: n as u32,
            rows: n as u32,
            heights: GridHeights::from(heights),
        },
        material: Some("asphalt".to_owned()),
        ..Terrain::default()
    });
    world.materials.insert("asphalt".to_owned(), asphalt());
    world.runoff = Some(Runoff {
        evaporation_mps: Some(f64::MIN_POSITIVE),
        ..Runoff::default()
    });
    world
}

/// The ground at the point, metres.
fn ground(sim: &Sim, x: f64, z: f64) -> f64 {
    sim.heights().unwrap().height_at(x, z).unwrap()
}

/// How deep the water stands at the point, metres: 0 where the layer holds no cell.
fn depth(sim: &Sim, x: f64, z: f64) -> f64 {
    sim.runoff_depth_at(x, z)
}

/// The water surface at the point, metres: `None` where the layer holds no cell.
fn level(sim: &Sim, x: f64, z: f64) -> Option<f64> {
    sim.runoff().read_at(x, z).map(|read| read.level_m)
}

/// The ledger's identity of the water on the ground (`run-water.md`, *The ledger*), as a
/// relative error: what was given less what is on the ground, in the soil, percolated,
/// evaporated and spilt, over the larger of 1 m3 and what was given.
fn leak(sim: &Sim) -> f64 {
    let runoff = sim.runoff();
    let ledger = runoff.ledger();
    (ledger.given_m3
        - runoff.on_grid_m3()
        - runoff.in_soil_m3()
        - ledger.percolated_m3
        - ledger.evaporated_m3
        - ledger.spilled_m3)
        .abs()
        / ledger.given_m3.max(1.0)
}

/// One tick, the ledger closing over it.
fn tick(sim: &mut Sim) {
    sim.step(1);
    assert!(
        leak(sim) < 1e-9,
        "the ledger is out: {:?}",
        sim.runoff().ledger()
    );
}

/// One step of the layer (three ticks), the ledger closing over every tick of it.
fn step(sim: &mut Sim) {
    for _ in 0..RUNOFF_STEP_TICKS {
        tick(sim);
    }
}

/// How many steps of the layer a face between two cells of one ground takes to level, from
/// `from_m` between their water surfaces to `to_m`, while the mean of their depths is at
/// least `depth_m` (`run-water.md`, *The flow*): a step carries `cell_m * (CHEZY_PER_MANNING /
/// n) * h * sqrt(h * d / cell_m) * dt` cubic metres across, `h` the mean depth and `d` the
/// difference, uncapped, which lowers the difference by `K * sqrt(d)` with
/// `K = 2 * (CHEZY_PER_MANNING / n) * h * sqrt(h / cell_m) * dt / cell_m`; so the square
/// root of the difference falls by at least `K` a step (`sqrt(1 - u)` is at least `1 - u`),
/// and the half-that-levels cap only ends it sooner.
fn steps_to_level(from_m: f64, to_m: f64, depth_m: f64, cell_m: f64, manning_n: f64) -> u64 {
    let k =
        2.0 * CHEZY_PER_MANNING / manning_n * depth_m * (depth_m / cell_m).sqrt() * RUNOFF_STEP_DT
            / cell_m;
    ((from_m.sqrt() - to_m.sqrt()) / k).ceil() as u64
}

/// The ground of the plane tilted down east at `x`, `z`, metres: it drops `SLOPE` a metre
/// towards +x, 3.2 m at the high edge (x -32) to nothing at the low one (x 32), and a rim one
/// cell wide stands `RIM_M` over it along the high edge and the two side edges (z -32 and
/// z 32): the cells whose centres are at x -30, z -30 and z 30. The low edge's column of cells
/// (x 28 to 32) has no rim: the water runs off there and nowhere else.
fn plane(x: f64, z: f64) -> f64 {
    let rim = if x <= FIRST_M + CELL_M || z <= FIRST_M + CELL_M || z >= LAST_M - CELL_M {
        RIM_M
    } else {
        0.0
    };
    SLOPE * (32.0 - x) + rim
}

/// Which way a plane tilts down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Down {
    West,
    East,
    North,
    South,
}

/// The four ways: towards -x, +x, -z and +z.
const WAYS: [Down; 4] = [Down::West, Down::East, Down::North, Down::South];

impl Down {
    /// The ground of the plane tilted down this way at `x`, `z`, metres: [`plane`] where the
    /// point lies on the plane tilted down east, by how far down the slope and how far along
    /// it. Mirrored points of two planes read the same number to the bit: each height is the
    /// same sum of the same numbers.
    fn height(self, x: f64, z: f64) -> f64 {
        let (downhill, along) = match self {
            Down::West => (-x, z),
            Down::East => (x, z),
            Down::North => (-z, x),
            Down::South => (z, x),
        };
        plane(downhill, along)
    }

    /// Where the point `at` of the plane tilted down east lies on the plane tilted down this
    /// way: the point with the same ground, as far down the slope and as far from the side
    /// edges. The downhill coordinate of the east plane, `x`, becomes `-x`, `-z` or `z`; its
    /// lateral coordinate, `z`, becomes `x`.
    fn mirrored(self, at: [f64; 2]) -> [f64; 2] {
        let [x, z] = at;
        match self {
            Down::East => [x, z],
            Down::West => [-x, z],
            Down::North => [z, -x],
            Down::South => [z, x],
        }
    }
}

/// The centres of the layer's cells on the plane tilted down east: 16 by 16 of 4 m.
fn centres() -> Vec<[f64; 2]> {
    (0..16)
        .flat_map(|ix| {
            (0..16).map(move |iz| [FIRST_M + ix as f64 * CELL_M, FIRST_M + iz as f64 * CELL_M])
        })
        .collect()
}

/// The cells of the plane tilted down east inside its rim, beside the rim on its three rimmed
/// edges: the column x -26 beside the high edge's rim, and the rows z -26 and z 26 beside the
/// side rims, without their cells on the low edge. Water never comes there: it would have to
/// climb the rim to leave by them, and inside it the sheet has the low edge to run to.
fn other_edges() -> Vec<[f64; 2]> {
    let between: Vec<f64> = (1..15).map(|i| FIRST_M + i as f64 * CELL_M).collect();
    let mut cells: Vec<[f64; 2]> = (0..16)
        .map(|i| [FIRST_M + CELL_M, FIRST_M + i as f64 * CELL_M])
        .collect();
    cells.extend(between.iter().map(|x| [*x, FIRST_M + CELL_M]));
    cells.extend(between.iter().map(|x| [*x, LAST_M - CELL_M]));
    cells
}

/// What became of the pour at the high side of a plane: the step of the layer at which the
/// water first ran off the low edge, what had run off it and what stood on the ground
/// `HORIZON_STEPS` in, the most water that ever stood at once on the plane's three other
/// edges, and how deep the water stands at the end at every cell's centre of the plane tilted
/// down east, read at the point it mirrors to.
struct Arrival {
    way: Down,
    step: Option<u64>,
    spilled_m3: f64,
    on_grid_m3: f64,
    elsewhere_m: f64,
    depths: Vec<f64>,
}

/// Pours on the plane tilted down `way` and follows the water: every tick's ledger closed.
fn arrive(way: Down) -> Arrival {
    let at = way.mirrored(POUR_AT);
    let mut sim = Sim::new(site("plane", |x, z| way.height(x, z))).unwrap();
    // The ground is kept in 32-bit samples: 2.7 and 0.1 to within that, and the rim 8.1
    // over the high edge's cell (3.1 and 5).
    let high = ground(&sim, at[0], at[1]);
    assert!(
        (high - 2.7).abs() < 1e-6,
        "the cell poured on, of the plane tilted down {way:?}, stands at {high}"
    );
    let rim_at = way.mirrored([FIRST_M, -2.0]);
    let rim = ground(&sim, rim_at[0], rim_at[1]);
    assert!(
        (rim - 8.1).abs() < 1e-6,
        "the rim of the plane tilted down {way:?} stands at {rim}"
    );
    sim.pour_water(at, POUR_M3).unwrap();
    let stood = level(&sim, at[0], at[1]).unwrap();
    assert!(
        (stood - (high + POUR_M3 / (CELL_M * CELL_M))).abs() < 1e-9,
        "{stood}"
    );
    let low = way.mirrored([LAST_M, -2.0]);
    let low_ground = ground(&sim, low[0], low[1]);
    assert!(
        (low_ground - 0.1).abs() < 1e-6,
        "the low edge's cell of the plane tilted down {way:?} stands at {low_ground}"
    );
    let mut arrival = Arrival {
        way,
        step: None,
        spilled_m3: 0.0,
        on_grid_m3: 0.0,
        elsewhere_m: 0.0,
        depths: Vec::new(),
    };
    for step_no in 1..=HORIZON_STEPS {
        step(&mut sim);
        if arrival.step.is_none() && sim.runoff().ledger().spilled_m3 > 0.0 {
            arrival.step = Some(step_no);
        }
        let elsewhere: f64 = other_edges()
            .iter()
            .map(|c| {
                let own = way.mirrored(*c);
                depth(&sim, own[0], own[1])
            })
            .sum();
        arrival.elsewhere_m = arrival.elsewhere_m.max(elsewhere);
    }
    assert_eq!(sim.runoff().ledger().given_m3, POUR_M3);
    arrival.spilled_m3 = sim.runoff().ledger().spilled_m3;
    arrival.on_grid_m3 = sim.runoff().on_grid_m3();
    arrival.depths = centres()
        .iter()
        .map(|c| {
            let own = way.mirrored(*c);
            depth(&sim, own[0], own[1])
        })
        .collect();
    arrival
}

#[test]
fn a_pour_at_the_high_side_reaches_the_low_edge_whichever_way_the_plane_tilts() {
    let arrivals: Vec<Arrival> = WAYS.iter().map(|way| arrive(*way)).collect();
    for a in &arrivals {
        assert!(
            a.step.is_some_and(|s| s <= ARRIVAL_BOUND_STEPS),
            "the plane tilted down {:?}: the pour reached the low edge at step {:?} of the \
             layer, or never; the bound is {ARRIVAL_BOUND_STEPS}. What stands on the plane, \
             by cell of the plane tilted down east: {:?}",
            a.way,
            a.step,
            a.depths
        );
    }
    // One time: the arrival steps lie within a step of the layer of their mean.
    let steps: Vec<f64> = arrivals
        .iter()
        .map(|a| a.step.map_or(f64::NAN, |s| s as f64))
        .collect();
    let mean = steps.iter().sum::<f64>() / steps.len() as f64;
    for (a, s) in arrivals.iter().zip(&steps) {
        assert!(
            (s - mean).abs() <= ARRIVAL_TOLERANCE_STEPS,
            "the plane tilted down {:?} took {s} steps against a mean of {mean}",
            a.way
        );
    }
    // One volume at the low edge, and one left on the ground.
    fn spilled(a: &Arrival) -> f64 {
        a.spilled_m3
    }
    fn on_grid(a: &Arrival) -> f64 {
        a.on_grid_m3
    }
    for (what, of) in [
        ("that ran off the low edge", spilled as fn(&Arrival) -> f64),
        ("left on the ground", on_grid as fn(&Arrival) -> f64),
    ] {
        let volumes: Vec<f64> = arrivals.iter().map(of).collect();
        let mean = volumes.iter().sum::<f64>() / volumes.len() as f64;
        assert!(mean > 0.0, "{what}: {volumes:?}");
        for (a, v) in arrivals.iter().zip(&volumes) {
            assert!(
                (v - mean).abs() <= SAME_RELATIVE * mean,
                "the plane tilted down {:?}: {what} is {v} m3 against a mean of {mean}",
                a.way
            );
        }
    }
    // Over the low edge alone: no water ever stood on the plane's three other edges, so what
    // ran off ran off the low edge; and it is most of the pour.
    for a in &arrivals {
        assert_eq!(
            a.elsewhere_m, 0.0,
            "water stood on another edge of the plane tilted down {:?}",
            a.way
        );
        assert!(
            a.spilled_m3 > 0.5 * POUR_M3,
            "the plane tilted down {:?}: {} of {POUR_M3} m3 ran off the low edge",
            a.way,
            a.spilled_m3
        );
    }
    // One sheet of water: what stands on a cell of one plane stands on the cell it mirrors
    // to on every other, wherever one of them holds the film.
    let east = &arrivals[1];
    assert_eq!(east.way, Down::East);
    for (ours, a) in east.depths.iter().zip(&arrivals) {
        if a.way == Down::East {
            continue;
        }
        for (c, theirs) in centres().iter().zip(&a.depths) {
            if ours < &FILM_M && theirs < &FILM_M {
                continue;
            }
            assert!(
                (theirs - ours).abs() <= SAME_DEPTH_M,
                "the plane tilted down {:?} stands {theirs} m deep at {c:?} of the plane \
                 tilted down east, which stands {ours} m there",
                a.way
            );
        }
    }
}

/// The floor of the L-shaped pit: a metre down inside the L, whose cells are centred at
/// (-2, -2), (2, -2), (6, -2) and (6, -6); level ground everywhere else. The arm of the L
/// turns north: from the cell at (6, -2) the floor lies to its north, the way the flow never
/// looked while it went east and south only.
fn l_pit(x: f64, z: f64) -> f64 {
    let row = (-4.0..8.0).contains(&x) && (-4.0..0.0).contains(&z);
    let arm = (4.0..8.0).contains(&x) && (-8.0..-4.0).contains(&z);
    if row || arm { -PIT_M } else { 0.0 }
}

/// The centres of the L's four cells, from the west end round the corner to the north.
const L_CELLS: [[f64; 2]; 4] = [[-2.0, -2.0], [2.0, -2.0], [6.0, -2.0], [6.0, -6.0]];

/// The rim's cells round the L: west of its west end, east of its corner, south of its row,
/// north of its arm and west of its arm.
const L_RIM: [[f64; 2]; 5] = [
    [-6.0, -2.0],
    [10.0, -2.0],
    [2.0, 2.0],
    [6.0, -10.0],
    [2.0, -6.0],
];

/// The water surfaces of the L's four cells: `None` where a cell is dry.
fn surfaces(sim: &Sim) -> [Option<f64>; 4] {
    L_CELLS.map(|[x, z]| level(sim, x, z))
}

/// How far apart the water surfaces that stand are, metres.
fn spread(surfaces: [Option<f64>; 4]) -> f64 {
    let (low, high) = surfaces
        .iter()
        .flatten()
        .fold((f64::MAX, f64::MIN), |(a, b), l| (a.min(*l), b.max(*l)));
    high - low
}

#[test]
fn an_l_shaped_pit_filled_at_one_end_levels_to_one_surface_in_a_bounded_time() {
    let n = Surface::named("asphalt").unwrap().manning_n();
    let mut sim = Sim::new(site("l-pit", l_pit)).unwrap();
    for [x, z] in L_CELLS {
        assert_eq!(ground(&sim, x, z), -PIT_M, "the floor at {x}, {z}");
    }
    for [x, z] in L_RIM {
        assert_eq!(ground(&sim, x, z), 0.0, "the rim at {x}, {z}");
    }
    // 4 m3 on the west end's cell: 25 cm deep there; 6.25 cm over the four cells of the L
    // once it has levelled.
    sim.pour_water([-2.0, -2.0], 4.0).unwrap();
    assert_eq!(surfaces(&sim), [Some(-PIT_M + 0.25), None, None, None]);
    // The bound: the face round the corner levels from a difference of the whole pour on one
    // cell (25 cm) to a millimetre while the water on it is at least 5 cm deep on average
    // (6.25 cm once it has levelled, and the row goes on feeding the corner); four times
    // that, for the row levels as it feeds the corner.
    let bound = 4 * steps_to_level(0.25, FLAT_M, 0.05, CELL_M, n);
    let mut taken = 0;
    loop {
        let now = surfaces(&sim);
        if now.iter().all(Option::is_some) && spread(now) < FLAT_M {
            break;
        }
        assert!(
            taken < bound,
            "the L's cells stand at {now:?} after {taken} steps of the layer; the bound is \
             {bound}"
        );
        step(&mut sim);
        taken += 1;
    }
    // It stays one surface, to a millimetre; the L holds it, and no other ground does.
    for _ in 0..1800 {
        step(&mut sim);
    }
    let now = surfaces(&sim);
    assert!(now.iter().all(Option::is_some), "{now:?}");
    assert!(spread(now) < FLAT_M, "{now:?}");
    for [x, z] in L_CELLS {
        assert!(
            depth(&sim, x, z) > 0.05,
            "the cell at {x}, {z} holds {:.3} m",
            depth(&sim, x, z)
        );
    }
    let deep = sim
        .runoff()
        .read()
        .filter(|read| read.depth_m >= 0.05)
        .count();
    assert_eq!(deep, 4, "water over 5 cm deep nowhere but in the L");
    for [x, z] in L_RIM {
        assert_eq!(depth(&sim, x, z), 0.0, "the rim's cell at {x}, {z}");
    }
    assert!((sim.runoff().on_grid_m3() - 4.0).abs() < 1e-9);
    assert_eq!(sim.runoff().ledger().spilled_m3, 0.0);
}
