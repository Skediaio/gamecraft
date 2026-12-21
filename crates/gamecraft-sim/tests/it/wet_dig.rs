//! Water follows the ground a dig moves (`docs/design/run-water.md`, *The ground moves*;
//! `docs/design/soil.md`): a puddle beside a pit a command digs runs into it within the steps
//! the flow law allows and settles flat; a dig under part of a puddle is found by the rest of
//! it; a put that fills a pond's hollow pushes its water out to the neighbours and buries
//! none; a bucket's cut and the ridge a blade pushes are read by the water in the tick they
//! land; the ground is read again under the cells that moved, and only those; and the ledger
//! closes at every step.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;

use gamecraft_sim::{RUNOFF_STEP_DT, RUNOFF_STEP_TICKS, Sim, TOOL_CUT_CLEARANCE_M};
use gamecraft_world::joint::{Joint, JointKind, LinearActuator, Prismatic};
use gamecraft_world::limits::RUNOFF_FILM_M as FILM_M;
use gamecraft_world::soil::{Amount, Footprint};
use gamecraft_world::{
    Body, CHEZY_PER_MANNING, Component, EntityDraft, EntityId, Material, Runoff, Shape, ShapeKind,
    Soil, Surface, Terrain, TerrainLayer, TerrainSource, Tool, World,
};

/// A cell of the layer's side, metres.
const CELL_M: f64 = 4.0;
/// The pit's depth, metres.
const PIT_M: f64 = 1.0;
/// The ground's cell in the tools' world, metres: a dig is as fine as the grid it is cut on.
const TOOL_CELL: f64 = 0.25;
/// The tray's cutting edge: a metre wide, at the front of its bottom.
const EDGE: [[f64; 3]; 2] = [[-0.5, 0.0, -0.25], [0.5, 0.0, -0.25]];
/// The tray's base: its bottom 5 cm under the ground.
const TRAY_AT: [f64; 3] = [0.0, -0.05, 0.0];
/// The tray: 1 x 0.3 x 0.5 m, 50 kg.
const TRAY_SIZE: [f64; 3] = [1.0, 0.3, 0.5];
const TRAY_KG: f64 = 50.0;
/// How fast the tray is driven, metres a second.
const SPEED: f64 = 0.2;
/// The sand's resistance over the edge at 5 cm, newtons: 2.5 MPa x 1 m x 0.05 m.
const SAND_AT_5_CM_N: f64 = Soil::SAND.cut_resistance_mpa * 1.0e6 * 1.0 * 0.05;
/// The tray's drive: four times what sand asks at 5 cm.
const STRONG_N: f64 = 4.0 * SAND_AT_5_CM_N;
/// How deep a tray moving over the sand is cut: its teeth's 5 cm and the clearance a moving
/// tool cuts under them.
const MOVING_M: f64 = 0.05 + TOOL_CUT_CLEARANCE_M;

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

/// A flat world of asphalt, 128 m square in samples of 2 m, whose standing water never dries:
/// nothing soaks and nothing evaporates, so only the flow is seen. A cell of the layer (4 m)
/// has its centre on a sample, so a dig at a cell's centre moves that cell's ground and no
/// other's.
fn site() -> World {
    let mut world = World::new("wet-dig", 7);
    world.terrain = Some(Terrain {
        size_m: 128.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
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

/// The tools' world (`tools.rs`), of asphalt: flat, 32 m square in cells of 25 cm, wearing
/// the layer `sand` (the soil a tool cuts), and cells of the layer a metre wide.
fn tool_site() -> World {
    let mut world = World::new("wet-tool", 7);
    world.terrain = Some(Terrain {
        size_m: 32.0,
        cell_m: TOOL_CELL,
        source: TerrainSource::Flat { height_m: 0.0 },
        layers: vec![TerrainLayer {
            name: "sand".into(),
            color: [0.8, 0.7, 0.5],
            roughness: 0.9,
            material: None,
            made_of: None,
        }]
        .into(),
        material: Some("asphalt".to_owned()),
        ..Terrain::default()
    });
    world.materials.insert("asphalt".to_owned(), asphalt());
    world.runoff = Some(Runoff {
        cell_m: Some(1.0),
        evaporation_mps: Some(f64::MIN_POSITIVE),
        ..Runoff::default()
    });
    world
}

/// The tray's shape and body.
fn tray_body() -> Vec<Component> {
    vec![
        Component::Shape(Shape {
            kind: ShapeKind::Box,
            size: TRAY_SIZE,
            ..Shape::default()
        }),
        Component::Body(Body::of_mass(TRAY_KG)),
    ]
}

/// A tray: a box whose base is at `at`, on a slider to the world toward its front, carrying
/// the `tool`.
fn tray(world: &mut World, name: &str, at: [f64; 3], tool: Tool, force_n: f64) -> EntityId {
    let mut components = tray_body();
    components.push(Component::Joint(Joint::to_world(JointKind::Prismatic(
        Prismatic {
            axis: [0.0, 0.0, -1.0],
            limits_m: None,
            actuator: Some(LinearActuator {
                speed_mps: SPEED,
                max_force_n: force_n,
                accel_mps2: None,
            }),
        },
    ))));
    components.push(Component::Tool(tool));
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: at,
            components,
            ..EntityDraft::default()
        })
        .unwrap()
}

/// Digs a pit `depth_m` deep at the sample nearest `at`, as `soil.take` does while the world
/// plays: the running world is taken over between two ticks.
fn dig(sim: &mut Sim, at: [f64; 2], depth_m: f64) {
    let mut next = sim.world().clone();
    let firm = next.build_ground().unwrap().unwrap().firm;
    let taken = next
        .soil_take(
            &Footprint::Disc {
                center: at,
                radius_m: 0.1,
                falloff: 0.0,
            },
            Amount::Depth(depth_m),
            firm.as_deref(),
        )
        .unwrap();
    assert_eq!(taken.volume_m3, 4.0 * depth_m, "one sample of 2 m cells");
    sim.replace_world(next).unwrap();
}

/// Sets `volume_m3` of sand down over the box `size_m` round `center`, as `soil.put` does
/// while the world plays.
fn fill(sim: &mut Sim, center: [f64; 2], size_m: [f64; 2], volume_m3: f64) {
    let mut next = sim.world().clone();
    next.soil_put(
        &Footprint::Box {
            center,
            size_m,
            rotation_deg: 0.0,
            falloff: 0.0,
        },
        volume_m3,
        "sand",
    )
    .unwrap();
    sim.replace_world(next).unwrap();
}

/// The ground at the point, metres.
fn ground(sim: &Sim, x: f64, z: f64) -> f64 {
    sim.heights().unwrap().height_at(x, z).unwrap()
}

/// The water surface at the point, metres: `None` where the layer holds no cell.
fn level(sim: &Sim, x: f64, z: f64) -> Option<f64> {
    sim.runoff().read_at(x, z).map(|read| read.level_m)
}

/// How deep the water stands at the point, metres.
fn depth(sim: &Sim, x: f64, z: f64) -> f64 {
    sim.runoff_depth_at(x, z)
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

/// One step of the layer (three ticks), the ledger closing over it.
fn step(sim: &mut Sim) {
    sim.step(RUNOFF_STEP_TICKS as u32);
    assert!(
        leak(sim) < 1e-9,
        "the ledger is out: {:?}",
        sim.runoff().ledger()
    );
}

fn step_n(sim: &mut Sim, steps: u64) {
    for _ in 0..steps {
        step(sim);
    }
}

/// How many steps of the layer a cell `cell_m` to a side takes to thin to the film at the
/// slowest pace the flow law allows, when its water stands `depth_m` deep over a neighbour
/// whose water surface is `drop_m` lower and stays at least that far down (`run-water.md`,
/// *The flow*): a step moves `cell_m * (CHEZY_PER_MANNING / n) * h * sqrt(h * drop_m /
/// cell_m) * dt` cubic metres at least, with `h` half the cell's depth, and none of the
/// law's caps binds below that while the cell is less than a metre deep; so the inverse
/// square root of the depth grows by `CHEZY_PER_MANNING * sqrt(drop_m * cell_m) * dt /
/// (2 * sqrt(8) * area)` a step. One edge: a cell that gives to two lower neighbours is
/// done in fewer.
fn steps_to_the_film(depth_m: f64, drop_m: f64, cell_m: f64, manning_n: f64) -> u64 {
    let area = cell_m * cell_m;
    let per_step = CHEZY_PER_MANNING / manning_n * (drop_m * cell_m).sqrt() * RUNOFF_STEP_DT
        / (2.0 * 8.0f64.sqrt() * area);
    ((FILM_M.recip().sqrt() - depth_m.recip().sqrt()) / per_step).ceil() as u64
}

/// The cells where the water stands deeper than `deep_m`, with their levels: all at one
/// level, to a millimetre. (Water a puddle gives onto level ground spreads there as a sheet
/// that thins to the film; it is no pit, and is told from the pit by its depth.)
fn deep_and_flat(sim: &Sim, deep_m: f64, what: &str) -> Vec<([i64; 2], f64)> {
    let wet: Vec<([i64; 2], f64)> = sim
        .runoff()
        .read()
        .filter(|read| read.depth_m >= deep_m)
        .map(|read| (read.cell, read.level_m))
        .collect();
    let (low, high) = wet.iter().fold((f64::MAX, f64::MIN), |(a, b), (_, l)| {
        (a.min(*l), b.max(*l))
    });
    assert!(
        high - low < 1e-3,
        "{what}: not one level, {low} to {high}: {wet:?}"
    );
    wet
}

#[test]
fn a_puddle_runs_into_the_pit_a_dig_cuts_beside_it_and_the_level_settles_flat() {
    let n = Surface::named("asphalt").unwrap().manning_n();
    let mut sim = Sim::new(site()).unwrap();
    // The puddle: 12 m3 on the cell x 0 to 4, z 0 to 4, 75 cm deep, on level ground.
    sim.pour_water([2.0, 2.0], 12.0).unwrap();
    assert_eq!(level(&sim, 2.0, 2.0), Some(0.75));
    // The pit: a row of three cells east of the puddle, the sample under each cut a metre
    // deep, between two ticks.
    for x in [6.0, 10.0, 14.0] {
        dig(&mut sim, [x, 2.0], PIT_M);
    }
    for x in [6.0, 10.0, 14.0] {
        assert_eq!(ground(&sim, x, 2.0), -PIT_M);
    }
    for (x, z) in [(18.0, 2.0), (14.0, -2.0), (2.0, -2.0)] {
        assert_eq!(ground(&sim, x, z), 0.0, "the ground beside the pit is firm");
    }
    // In the tick the dig lands nothing has run: the puddle stands as it stood and the pit
    // is dry.
    assert_eq!(level(&sim, 2.0, 2.0), Some(0.75));
    for x in [6.0, 10.0, 14.0] {
        assert_eq!(depth(&sim, x, 2.0), 0.0);
    }
    // The bound: the puddle is 75 cm deep over a pit whose surface, once all twelve cubic
    // metres are in it, is still 75 cm below the puddle's ground. (Water the puddle gives
    // south onto the level ground spreads there as a film; the pit is what runs.)
    let bound = steps_to_the_film(0.75, PIT_M - 12.0 / (3.0 * CELL_M * CELL_M), CELL_M, n);
    let mut taken = 0;
    while depth(&sim, 2.0, 2.0) >= FILM_M {
        assert!(
            taken < bound,
            "the puddle still stands {:.4} m deep after {taken} steps of the layer; the flow \
             law allows {bound}",
            depth(&sim, 2.0, 2.0)
        );
        step(&mut sim);
        taken += 1;
    }
    // It settles: in the pit one level, to a millimetre, and deeper than 5 cm nowhere else.
    step_n(&mut sim, 1800);
    assert!(
        depth(&sim, 2.0, 2.0) < FILM_M,
        "the puddle's cell keeps a film at most"
    );
    let wet = deep_and_flat(&sim, 0.05, "the pit");
    let cells: Vec<[i64; 2]> = wet.iter().map(|(cell, _)| *cell).collect();
    assert_eq!(cells, vec![[1, 0], [2, 0], [3, 0]], "{wet:?}");
    for x in [6.0, 10.0, 14.0] {
        assert!(depth(&sim, x, 2.0) > 0.1, "the pit holds water at {x}");
    }
    assert!(
        depth(&sim, 18.0, 2.0) == 0.0,
        "the cell east of the pit is dry"
    );
    assert!(
        depth(&sim, 14.0, -2.0) == 0.0,
        "the cell north of the pit is dry"
    );
    assert!((sim.runoff().on_grid_m3() - 12.0).abs() < 1e-9);
    assert_eq!(sim.runoff().ledger().spilled_m3, 0.0);
}

#[test]
fn a_dig_under_part_of_a_puddle_is_found_by_the_rest_of_it() {
    let n = Surface::named("asphalt").unwrap().manning_n();
    let mut sim = Sim::new(site()).unwrap();
    // The puddle: 6 m3 on the cell x 0 to 4 and 6 m3 on the cell east of it, 37.5 cm deep.
    sim.pour_water([2.0, 2.0], 6.0).unwrap();
    sim.pour_water([6.0, 2.0], 6.0).unwrap();
    assert_eq!(level(&sim, 6.0, 2.0), Some(0.375));
    // The pit: under the puddle's east cell and under the two cells east of it.
    for x in [6.0, 10.0, 14.0] {
        dig(&mut sim, [x, 2.0], PIT_M);
    }
    assert_eq!(ground(&sim, 6.0, 2.0), -PIT_M);
    // In the tick the dig lands, the water over the dug cell stands on the new floor: a metre
    // lower, as deep as it was; nothing of it is spilt or buried.
    assert_eq!(level(&sim, 6.0, 2.0), Some(-PIT_M + 0.375));
    assert_eq!(depth(&sim, 6.0, 2.0), 0.375);
    assert_eq!(
        level(&sim, 2.0, 2.0),
        Some(0.375),
        "the cell that was not dug"
    );
    assert!((sim.runoff().on_grid_m3() - 12.0).abs() < 1e-9);
    assert_eq!(sim.runoff().ledger().spilled_m3, 0.0);
    // The cell that was not dug runs into the dug ones within the bound: 37.5 cm deep over
    // water whose surface is at least 75 cm below its ground.
    let bound = steps_to_the_film(0.375, PIT_M - 12.0 / (3.0 * CELL_M * CELL_M), CELL_M, n);
    let mut taken = 0;
    while depth(&sim, 2.0, 2.0) >= FILM_M {
        assert!(
            taken < bound,
            "the undug cell still stands {:.4} m deep after {taken} steps; the bound is {bound}",
            depth(&sim, 2.0, 2.0)
        );
        step(&mut sim);
        taken += 1;
    }
    step_n(&mut sim, 1800);
    let wet = deep_and_flat(&sim, 0.05, "the pit under the puddle");
    let cells: Vec<[i64; 2]> = wet.iter().map(|(cell, _)| *cell).collect();
    assert_eq!(cells, vec![[1, 0], [2, 0], [3, 0]], "{wet:?}");
    assert!((sim.runoff().on_grid_m3() - 12.0).abs() < 1e-9);
    assert_eq!(sim.runoff().ledger().spilled_m3, 0.0);
}

#[test]
fn a_put_that_fills_a_pond_s_hollow_pushes_its_water_out_and_buries_none() {
    let mut sim = Sim::new(site()).unwrap();
    // The hollow: two cells cut a metre deep; the pond: 16 m3 in them, half a metre deep.
    for x in [6.0, 10.0] {
        dig(&mut sim, [x, 2.0], PIT_M);
    }
    sim.pour_water([6.0, 2.0], 8.0).unwrap();
    sim.pour_water([10.0, 2.0], 8.0).unwrap();
    step_n(&mut sim, 120);
    assert_eq!(level(&sim, 6.0, 2.0), Some(-0.5));
    assert_eq!(level(&sim, 10.0, 2.0), Some(-0.5));
    assert_eq!(sim.runoff().len(), 2, "the pond stays in its hollow");
    // Filled: a metre of sand over the three samples of a box through the hollow, level with
    // the ground on every side.
    fill(&mut sim, [8.0, 2.0], [4.2, 0.2], 12.0);
    assert_eq!(ground(&sim, 6.0, 2.0), 0.0);
    assert_eq!(ground(&sim, 10.0, 2.0), 0.0);
    // In the tick the fill lands the pond rides up on it: the same water, a metre higher.
    // Nothing of it is buried with the hollow or spilt.
    assert_eq!(depth(&sim, 6.0, 2.0), 0.5);
    assert_eq!(level(&sim, 6.0, 2.0), Some(0.5));
    assert_eq!(level(&sim, 10.0, 2.0), Some(0.5));
    assert!((sim.runoff().on_grid_m3() - 16.0).abs() < 1e-9);
    assert_eq!(sim.runoff().ledger().spilled_m3, 0.0);
    // Standing above the ground it runs off to the neighbours, and the ledger closes over
    // every step of it.
    step_n(&mut sim, 600);
    assert!(
        depth(&sim, 6.0, 2.0) < 0.4,
        "the filled cell still holds {:.3} m of water",
        depth(&sim, 6.0, 2.0)
    );
    assert!(
        depth(&sim, 10.0, 2.0) < 0.4,
        "the filled cell still holds {:.3} m of water",
        depth(&sim, 10.0, 2.0)
    );
    for (x, z) in [(6.0, 6.0), (10.0, 6.0), (14.0, 2.0), (14.0, 6.0)] {
        assert!(
            depth(&sim, x, z) > FILM_M,
            "no water ran to the cell at {x}, {z}"
        );
    }
    let still = CELL_M * CELL_M * (depth(&sim, 6.0, 2.0) + depth(&sim, 10.0, 2.0));
    let outside = 16.0 - still;
    assert!(outside > 3.0, "{outside} m3 ran off the filled hollow");
    assert!((sim.runoff().on_grid_m3() - 16.0).abs() < 1e-9);
    assert_eq!(sim.runoff().ledger().spilled_m3, 0.0);
}

#[test]
fn a_dig_reads_the_ground_again_under_the_cells_it_moved_only() {
    let mut sim = Sim::new(site()).unwrap();
    // Sixteen puddles: one on each cell of the square x 0 to 16, z 0 to 16.
    for ix in 0..4 {
        for iz in 0..4 {
            sim.pour_water([4.0 * f64::from(ix) + 2.0, 4.0 * f64::from(iz) + 2.0], 1.0)
                .unwrap();
        }
    }
    assert_eq!(sim.runoff().len(), 16);
    assert_eq!(
        sim.runoff().ground_rereads(),
        0,
        "nothing moved the ground yet"
    );
    // The sample under one puddle is cut: the ground is read again under that cell, and
    // under none of the other fifteen.
    dig(&mut sim, [10.0, 10.0], PIT_M);
    assert_eq!(ground(&sim, 10.0, 10.0), -PIT_M);
    assert_eq!(
        ground(&sim, 6.0, 10.0),
        0.0,
        "the sample west of it is firm"
    );
    assert_eq!(sim.runoff().ground_rereads(), 1, "one cell's ground moved");
    assert_eq!(level(&sim, 10.0, 10.0), Some(-PIT_M + 1.0 / 16.0));
    assert_eq!(level(&sim, 6.0, 10.0), Some(1.0 / 16.0));
    // A dig under ground that holds no water reads nothing again.
    dig(&mut sim, [30.0, 30.0], PIT_M);
    assert_eq!(ground(&sim, 30.0, 30.0), -PIT_M);
    assert_eq!(
        sim.runoff().ground_rereads(),
        1,
        "no water there: nothing to read"
    );
}

#[test]
fn a_bucket_s_cut_is_read_by_the_water_over_it_in_the_tick_it_lands() {
    let n = Surface::named("asphalt").unwrap().manning_n();
    // The cell x -1 to 0, z -1 to 0 is under the tray where it stands: its ground is cut as
    // soon as the tray does. The cell west of it is firm ground.
    let p = [-0.5, -0.5];
    let q = [-1.5, -0.5];
    let mut world = tool_site();
    let bucket = tray(&mut world, "Bucket", TRAY_AT, Tool::bucket(EDGE), STRONG_N);
    let mut sim = Sim::new(world).unwrap();
    // Two puddles 5 cm deep: one where the bucket will cut, one beside it.
    sim.pour_water(p, 0.05).unwrap();
    sim.pour_water(q, 0.05).unwrap();
    assert_eq!(level(&sim, p[0], p[1]), Some(0.05));
    assert_eq!(level(&sim, q[0], q[1]), Some(0.05));
    sim.set_actuator_axes(bucket, BTreeMap::from([(bucket, 1.0)]))
        .unwrap();
    let mut landed = 0;
    for tick in 1..=120 {
        sim.step(1);
        if ground(&sim, p[0], p[1]) < -0.01 {
            landed = tick;
            break;
        }
    }
    assert!(
        landed > 0,
        "the bucket cut nothing under the puddle in two seconds: {:?}",
        sim.tool(bucket)
    );
    // In the tick the cut lands, before the layer's next step, the water over it stands on
    // the ground the bucket made: its surface is the new ground plus its depth.
    let fresh = ground(&sim, p[0], p[1]);
    let read = sim.runoff().read_at(p[0], p[1]).unwrap();
    assert!(
        (read.level_m - (fresh + read.depth_m)).abs() < 1e-12,
        "tick {landed}: the ground under the puddle was cut to {fresh} and the water over it \
         is said to stand at level {} ({} deep): the layer kept the ground of before the cut",
        read.level_m,
        read.depth_m
    );
    assert!((-MOVING_M..=-0.04).contains(&fresh), "{fresh}");
    // Then the water beside it runs downhill into the cut, within the bound for a 5 cm
    // puddle over ground at least 2 cm lower, four times over (the cut fills as it drains).
    let bound = 4 * steps_to_the_film(0.05, 0.02, 1.0, n);
    let mut taken = 0;
    while depth(&sim, q[0], q[1]) >= FILM_M {
        assert!(
            taken < bound,
            "the puddle beside the cut still stands {:.4} m deep after {taken} steps of the \
             layer; the bound is {bound}",
            depth(&sim, q[0], q[1])
        );
        step(&mut sim);
        taken += 1;
        assert!((sim.runoff().on_grid_m3() - 0.1).abs() < 1e-9);
    }
    // The cut is the low ground: it holds water still, and what spread from it east and
    // south lies over the cut or beside it, to the last drop.
    assert!(
        depth(&sim, p[0], p[1]) > 0.02,
        "the cut holds {:.3} m of water",
        depth(&sim, p[0], p[1])
    );
    assert!((sim.runoff().on_grid_m3() - 0.1).abs() < 1e-9);
    assert_eq!(sim.runoff().ledger().spilled_m3, 0.0);
}

#[test]
fn a_ridge_a_blade_pushes_under_a_puddle_carries_its_water_up_and_off_it() {
    // The cell x -1 to 0, z -3 to -2 is on the blade's way, two metres and more ahead of it.
    let r = [-0.5, -2.5];
    let mut world = tool_site();
    let blade = tray(&mut world, "Blade", TRAY_AT, Tool::blade(EDGE), STRONG_N);
    let mut sim = Sim::new(world).unwrap();
    sim.set_actuator_axes(blade, BTreeMap::from([(blade, 1.0)]))
        .unwrap();
    // The ridge the blade pushes comes under the cell: its ground begins to move.
    let mut last = 0.0;
    let mut came = false;
    for _ in 0..1500 {
        sim.step(1);
        last = ground(&sim, r[0], r[1]);
        if last > 0.0 {
            came = true;
            break;
        }
    }
    assert!(
        came,
        "the ridge never came under the cell: the ground there is {last}"
    );
    // A puddle 5 cm deep on the cell, on the ground as it is then.
    sim.pour_water(r, 0.05).unwrap();
    assert_eq!(level(&sim, r[0], r[1]), Some(last + 0.05));
    // The ridge rises under it (the blade goes on). Every tick the ground under the puddle
    // moves, the water stands on the new ground in that tick, and it is carried up with it:
    // never deeper than it was poured, none of it gone, and its surface higher than the
    // ground it was poured on.
    let poured_on = last;
    let mut high = f64::MIN;
    let mut changes = 0;
    for _ in 0..900 {
        sim.step(1);
        let fresh = ground(&sim, r[0], r[1]);
        if fresh != last {
            let read = sim.runoff().read_at(r[0], r[1]).unwrap();
            assert!(
                (read.level_m - (fresh + read.depth_m)).abs() < 1e-12,
                "the ground under the puddle moved to {fresh} and the water over it is said to \
                 stand at level {} ({} deep): the layer kept a ground of before",
                read.level_m,
                read.depth_m
            );
            assert!(
                read.depth_m <= 0.05 + 1e-12,
                "the puddle grew to {} deep",
                read.depth_m
            );
            changes += 1;
            last = fresh;
        }
        high = high.max(level(&sim, r[0], r[1]).unwrap_or(f64::MIN));
        assert!((sim.runoff().on_grid_m3() - 0.05).abs() < 1e-9);
        if last >= poured_on + 0.02 {
            break;
        }
    }
    assert!(
        changes >= 1 && last >= poured_on + 0.02,
        "the ridge rose only to {last} under the puddle, poured on {poured_on}"
    );
    assert!(
        high > poured_on + 0.05,
        "the water's surface rose only to {high}: it was not carried up with the ridge"
    );
    // The blade stops where it is: the ridge stays under the puddle, and the water runs off
    // it to the lower ground beside, in the ticks the ground is read.
    sim.set_actuator_axes(blade, BTreeMap::new()).unwrap();
    let mut ran = false;
    for _ in 0..900 {
        sim.step(1);
        let fresh = ground(&sim, r[0], r[1]);
        if fresh != last {
            let read = sim.runoff().read_at(r[0], r[1]).unwrap();
            assert!(
                (read.level_m - (fresh + read.depth_m)).abs() < 1e-12,
                "the ground under the puddle moved to {fresh} and the water over it is said to \
                 stand at level {} ({} deep)",
                read.level_m,
                read.depth_m
            );
            last = fresh;
        }
        if depth(&sim, r[0], r[1]) < 0.04 {
            ran = true;
            break;
        }
    }
    assert!(
        ran,
        "the water still stands {:.3} m deep on the ridge {} high",
        depth(&sim, r[0], r[1]),
        last
    );
    assert!(
        depth(&sim, 1.5, -2.5) + depth(&sim, -0.5, -1.5) > FILM_M,
        "no water ran off the ridge to the ground east or south of it"
    );
    assert!((sim.runoff().on_grid_m3() - 0.05).abs() < 1e-9);
    assert_eq!(sim.runoff().ledger().spilled_m3, 0.0);
}
