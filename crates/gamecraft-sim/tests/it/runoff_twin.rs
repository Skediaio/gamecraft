//! The step's arrays kept from one step to the next, against arrays made again at every
//! step (`docs/decisions.md`, 2026-12-27: *A layer of thin films is passed over once a step*).
//!
//! The step keeps its arrays (`Arrays`) and takes them as they are when `Arrays::kept` says
//! they are the layer's cells as the map of cells holds them. The danger is a path that
//! changes the cells, their ground or what they keep of their faces and forgets to let the
//! arrays go: the step would then work on cells as they were. So two layers of one world
//! get the same things done to them, from the same seed: in one the arrays are let go before
//! every step, in the other they are kept as the step keeps them. After every step the state
//! hash, the ledger and the revision are equal.
//!
//! What is done, a few thousand times in all, in the order a seeded generator picks: steps;
//! rain switched on and off; pours; sources that come, change their rate and go; ground dug
//! and filled; a water area that comes and goes; the cell size changed and changed back; a
//! snapshot taken and put back.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach its helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_math::Rng;
use gamecraft_sim::Sim;
use gamecraft_world::limits::{RUNOFF_CELLS_MAX, RUNOFF_DRAWN_M};
use gamecraft_world::soil::{Amount, Footprint};
use gamecraft_world::{
    Component, EntityDraft, EntityId, GridHeights, Material, RunoffCell, RunoffSource,
    TerrainSource, Water, World,
};

/// How many things are done to the two layers.
const OPERATIONS: u32 = 3000;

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

/// Ground that falls to the east and to the south with ridges across it, and hollows that
/// hold puddles: water runs, gathers and soaks in.
fn hills(x: f64, z: f64) -> f64 {
    let ridge = ((x * 0.11 + z * 0.07).rem_euclid(3.0) - 1.5).abs() * 0.4;
    2.0 - 0.02 * x - 0.01 * z + ridge
}

/// A world 128 m square in samples of 2 m, of the ground `height` gives and of asphalt,
/// with a layer of sand to dig in, at `cell_m` a cell of the water layer, under `rain`.
fn site(cell_m: f64, rain: f64) -> World {
    let (size, sample) = (128.0, 2.0);
    let n = (size / sample) as usize + 1;
    let mut heights = Vec::with_capacity(n * n);
    for row in 0..n {
        for col in 0..n {
            let x = -0.5 * size + col as f64 * sample;
            let z = -0.5 * size + row as f64 * sample;
            heights.push(hills(x, z));
        }
    }
    let mut world = World::new("twin", 11);
    world.terrain = Some(gamecraft_world::Terrain {
        size_m: size,
        cell_m: sample,
        source: TerrainSource::Grid {
            cols: n as u32,
            rows: n as u32,
            heights: GridHeights::from(heights),
        },
        layers: vec![gamecraft_world::TerrainLayer {
            name: "sand".into(),
            color: [0.8, 0.7, 0.5],
            roughness: 0.9,
            material: None,
            made_of: None,
        }]
        .into(),
        material: Some("asphalt".to_owned()),
        ..gamecraft_world::Terrain::default()
    });
    world.materials.insert("asphalt".to_owned(), material());
    // Rain ten times the engine's, so that a shower of seconds runs and ponds.
    world.runoff = Some(gamecraft_world::Runoff {
        cell_m: Some(cell_m),
        rain_m_per_s: Some(2.0e-4),
        ..gamecraft_world::Runoff::default()
    });
    world.environment.rain = rain;
    world.environment.wetting_rate_per_s = Some(0.2);
    world.environment.drying_rate_per_s = Some(0.05);
    world
}

/// The two layers: `kept` is as the step keeps its arrays, `afresh` lets them go before
/// every step.
struct Twin {
    kept: Sim,
    afresh: Sim,
    /// The sources there are, with their rates.
    sources: Vec<(EntityId, f64)>,
    /// The water areas there are: their entities.
    ponds: Vec<EntityId>,
    cell_m: f64,
    rain: f64,
}

impl Twin {
    fn new(cell_m: f64, rain: f64) -> Twin {
        Twin {
            kept: Sim::new(site(cell_m, rain)).unwrap(),
            afresh: Sim::new(site(cell_m, rain)).unwrap(),
            sources: Vec::new(),
            ponds: Vec::new(),
            cell_m,
            rain,
        }
    }

    /// The same ticks on both; `afresh` forgets the arrays before each of them. After every
    /// tick the two agree, or the test says at which and where they stopped doing so.
    fn step(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.afresh.runoff_mut().forget_the_arrays();
            self.kept.step(1);
            self.afresh.step(1);
            self.agree();
        }
    }

    /// Whether the two are the same layer: the state hash, the ledger and the revision.
    fn agree(&self) {
        let (a, b) = (self.kept.runoff(), self.afresh.runoff());
        let (la, lb) = (a.ledger(), b.ledger());
        assert_eq!(
            self.kept.state_hash(),
            self.afresh.state_hash(),
            "the state hash at tick {}",
            self.kept.tick()
        );
        for (what, x, y) in [
            ("given", la.given_m3, lb.given_m3),
            ("soaked", la.soaked_m3, lb.soaked_m3),
            ("percolated", la.percolated_m3, lb.percolated_m3),
            ("evaporated", la.evaporated_m3, lb.evaporated_m3),
            ("spilled", la.spilled_m3, lb.spilled_m3),
            ("refused", la.refused_m3, lb.refused_m3),
        ] {
            assert_eq!(
                x.to_bits(),
                y.to_bits(),
                "the ledger's {what} at tick {}",
                self.kept.tick()
            );
        }
        assert_eq!(
            a.revision(),
            b.revision(),
            "the revision at tick {}",
            self.kept.tick()
        );
        for sim in [&self.kept, &self.afresh] {
            assert!(
                sim.runoff().len() <= RUNOFF_CELLS_MAX,
                "the layer stays under its cap at tick {}",
                sim.tick()
            );
        }
        // Every held cell's ground is the terrain's height at its middle: a cell that was
        // written back into another's place would carry another's ground.
        for sim in [&self.kept, &self.afresh] {
            let Some(heights) = sim.heights() else {
                continue;
            };
            let cell_m = sim.runoff().cell_m();
            for read in sim.runoff().read() {
                let x = (read.cell[0] as f64 + 0.5) * cell_m;
                let z = (read.cell[1] as f64 + 0.5) * cell_m;
                let Some(ground) = sim.runoff().ground_of(read.cell) else {
                    continue;
                };
                let Some(height) = heights.height_at(x, z) else {
                    continue;
                };
                assert!(
                    (ground - height).abs() < 1e-9,
                    "the ground of cell {:?} is {} and the terrain's height at its middle is \
                     {} at tick {}",
                    read.cell,
                    ground,
                    height,
                    sim.tick()
                );
            }
        }
    }
}

/// Changes the rain of both worlds.
fn rain(twin: &mut Twin, rain: f64) {
    for sim in [&mut twin.kept, &mut twin.afresh] {
        let mut world = sim.world().clone();
        world.environment.rain = rain;
        sim.replace_world(world).unwrap();
    }
    twin.rain = rain;
}

/// Pours on both.
fn pour(twin: &mut Twin, at: [f64; 2], volume_m3: f64) {
    let a = twin.kept.pour_water(at, volume_m3);
    let b = twin.afresh.pour_water(at, volume_m3);
    assert_eq!(a, b, "both pour, or both refuse");
}

/// Adds a source on both, and names it.
fn source_comes(twin: &mut Twin, at: [f64; 2], rate_m3_per_s: f64) {
    let mut id = None;
    for sim in [&mut twin.kept, &mut twin.afresh] {
        let mut world = sim.world().clone();
        id = Some(
            world
                .add_entity(EntityDraft {
                    name: "Source".into(),
                    position: [at[0], 2.0, at[1]],
                    components: vec![Component::RunoffSource(RunoffSource { rate_m3_per_s })],
                    ..EntityDraft::default()
                })
                .unwrap(),
        );
        sim.replace_world(world).unwrap();
    }
    twin.sources
        .push((id.expect("the source was added"), rate_m3_per_s));
}

/// Changes the rate of a source on both.
fn source_changes(twin: &mut Twin, which: usize, rate_m3_per_s: f64) {
    let Some((id, known)) = twin.sources.get_mut(which) else {
        return;
    };
    for sim in [&mut twin.kept, &mut twin.afresh] {
        let mut world = sim.world().clone();
        world
            .entity_mut(*id)
            .unwrap()
            .set_component(Component::RunoffSource(RunoffSource { rate_m3_per_s }));
        sim.replace_world(world).unwrap();
    }
    *known = rate_m3_per_s;
}

/// Takes a source away on both.
fn source_goes(twin: &mut Twin, which: usize) {
    if which >= twin.sources.len() {
        return;
    }
    let (id, _) = twin.sources.remove(which);
    for sim in [&mut twin.kept, &mut twin.afresh] {
        let mut world = sim.world().clone();
        world.remove_entity(id);
        sim.replace_world(world).unwrap();
    }
}

/// A water area comes on both.
fn pond_comes(twin: &mut Twin, at: [f64; 3]) {
    let mut id = None;
    for sim in [&mut twin.kept, &mut twin.afresh] {
        let mut world = sim.world().clone();
        id = Some(world.add_entity(pond(at)).unwrap());
        sim.replace_world(world).unwrap();
    }
    twin.ponds.push(id.expect("the pond was added"));
}

fn pond(at: [f64; 3]) -> EntityDraft {
    EntityDraft {
        name: "Pond".into(),
        position: at,
        components: vec![Component::Water(Water {
            level_m: 2.2,
            outline: vec![[-9.0, -9.0], [9.0, -9.0], [9.0, 9.0], [-9.0, 9.0]],
            ..Water::default()
        })],
        ..EntityDraft::default()
    }
}

/// Takes a water area away on both.
fn pond_goes(twin: &mut Twin, which: usize) {
    if which >= twin.ponds.len() {
        return;
    }
    let id = twin.ponds.remove(which);
    for sim in [&mut twin.kept, &mut twin.afresh] {
        let mut world = sim.world().clone();
        world.remove_entity(id);
        sim.replace_world(world).unwrap();
    }
}

/// Takes `depth_m` of the ground at the sample nearest `at` on both, as `soil.take` does
/// while a world plays (a disc holds only the samples that lie in it).
fn dig(twin: &mut Twin, at: [f64; 2], depth_m: f64) {
    // The terrain's samples lie 2 m apart from -64: the nearest one to `at`.
    let at = [
        ((at[0] + 64.0) / 2.0).round() * 2.0 - 64.0,
        ((at[1] + 64.0) / 2.0).round() * 2.0 - 64.0,
    ];
    for sim in [&mut twin.kept, &mut twin.afresh] {
        let mut next = sim.world().clone();
        let firm = next.build_ground().unwrap().unwrap().firm;
        next.soil_take(
            &Footprint::Disc {
                center: at,
                radius_m: 0.5,
                falloff: 0.0,
            },
            Amount::Depth(depth_m),
            firm.as_deref(),
        )
        .unwrap();
        sim.replace_world(next).unwrap();
    }
}

/// Sets `volume_m3` of sand down round `center` on both, as `soil.put` does.
fn fill(twin: &mut Twin, center: [f64; 2], volume_m3: f64) {
    for sim in [&mut twin.kept, &mut twin.afresh] {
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
}

/// Changes the cell size of the layer on both: the cells are put on the new grid.
fn regrid(twin: &mut Twin, cell_m: f64) {
    for sim in [&mut twin.kept, &mut twin.afresh] {
        let mut world = sim.world().clone();
        world.runoff.as_mut().unwrap().cell_m = Some(cell_m);
        sim.replace_world(world).unwrap();
    }
    twin.cell_m = cell_m;
}

/// Puts a world with `cells` on both from a snapshot taken before: the cells are given to
/// the layer at the take-over.
fn document_cells(twin: &mut Twin, cells: Vec<RunoffCell>) {
    for sim in [&mut twin.kept, &mut twin.afresh] {
        let mut world = sim.world().clone();
        world.runoff.as_mut().unwrap().cells = cells.clone();
        sim.replace_world(world).unwrap();
    }
}

/// The same things done to both layers, from the seed.
fn play(seed: u64) {
    let mut twin = Twin::new(4.0, 0.6);
    let mut rng = Rng::new(seed);
    let mut stepped = 0u32;
    let (mut pours, mut digs, mut fills, mut regrids, mut snapshots, mut sources, mut ponds) =
        (0, 0, 0, 0, 0, 0, 0);
    for _ in 0..OPERATIONS {
        // Well inside the terrain: a shape of 6 m must not reach past its samples.
        let x = rng.range(-55.0, 55.0);
        let z = rng.range(-55.0, 55.0);
        match rng.below(16) {
            // Steps, most of all: the rain ponds and runs between the other things.
            0..=6 => {
                let ticks = rng.range(1.0, 12.0) as u32;
                twin.step(ticks);
                stepped += ticks;
            }
            7 => {
                let to = if twin.rain > 0.0 {
                    0.0
                } else {
                    rng.range(0.2, 1.0)
                };
                rain(&mut twin, to);
            }
            8 | 9 => {
                pour(&mut twin, [x, z], rng.range(0.5, 20.0));
                pours += 1;
            }
            10 => match rng.below(3) {
                0 => {
                    source_comes(&mut twin, [x, z], rng.range(0.01, 2.0));
                    sources += 1;
                }
                1 if !twin.sources.is_empty() => {
                    let which = rng.below(twin.sources.len() as u64) as usize;
                    let rate = rng.range(0.01, 2.0);
                    source_changes(&mut twin, which, rate);
                    sources += 1;
                }
                _ => {
                    let which = rng.below(twin.sources.len().max(1) as u64) as usize;
                    source_goes(&mut twin, which);
                    sources += 1;
                }
            },
            11 => match rng.below(4) {
                0 => {
                    dig(&mut twin, [x, z], rng.range(0.1, 1.5));
                    digs += 1;
                }
                1 => {
                    fill(&mut twin, [x, z], rng.range(1.0, 40.0));
                    fills += 1;
                }
                2 => {
                    pond_comes(&mut twin, [x, 2.0, z]);
                    ponds += 1;
                }
                _ => {
                    let which = rng.below(twin.ponds.len().max(1) as u64) as usize;
                    pond_goes(&mut twin, which);
                    ponds += 1;
                }
            },
            12 => {
                let to = if twin.cell_m == 4.0 { 8.0 } else { 4.0 };
                regrid(&mut twin, to);
                regrids += 1;
            }
            13 => {
                // A snapshot taken, played on apart for a while, and put back: both then go
                // the way of the copy put back.
                twin.step(rng.range(1.0, 6.0) as u32);
                let kept = twin.kept.clone();
                let afresh = twin.afresh.clone();
                twin.step(rng.range(1.0, 12.0) as u32);
                twin.kept = kept;
                twin.afresh = afresh;
                snapshots += 1;
            }
            14 => {
                // The document's cells are taken over: what stood is the document's now. A
                // cell may hold more than a document's cell may name, so it is clipped.
                let cells: Vec<RunoffCell> = twin
                    .kept
                    .runoff()
                    .read()
                    .take(64)
                    .map(|read| RunoffCell {
                        cell: read.cell,
                        depth_m: read
                            .depth_m
                            .min(gamecraft_world::limits::RUNOFF_DEPTH_MAX_M),
                        wetness: read.wetness,
                    })
                    .collect();
                document_cells(&mut twin, cells);
            }
            _ => {
                twin.step(rng.range(1.0, 3.0) as u32);
                stepped += 2;
            }
        }
    }
    twin.step(60);
    stepped += 60;
    println!(
        "TWIN seed {seed}: {OPERATIONS} things done, {stepped} ticks; {pours} pours, {sources} \
         sources' doings, {digs} digs, {fills} fills, {ponds} water areas' comings and goings, \
         {regrids} regrids, {snapshots} snapshots; the layer holds {} cells",
        twin.kept.runoff().len()
    );
}

#[test]
fn kept_arrays_and_arrays_made_again_agree_after_every_tick() {
    for seed in [1u64, 2, 3] {
        play(seed);
    }
}

/// A world 192 m square in cells of 1 m, flat asphalt: 36,864 terrain cells, so a layer of
/// 32,768 can be full, with films, deep cells and dry ground beside each other.
fn full_site() -> World {
    let mut world = World::new("full", 5);
    // Ground that rises to the east and falls to the south with a gentle bend in it: every
    // cell's ground differs from its neighbours', so a cell written back into another's
    // place is seen.
    let (size, sample) = (192.0, 2.0);
    let n = (size / sample) as usize + 1;
    let mut heights = Vec::with_capacity(n * n);
    for row in 0..n {
        for col in 0..n {
            let x = -0.5 * size + col as f64 * sample;
            let z = -0.5 * size + row as f64 * sample;
            heights.push(0.01 * x - 0.008 * z + 0.0002 * x * z);
        }
    }
    world.terrain = Some(gamecraft_world::Terrain {
        size_m: size,
        cell_m: sample,
        source: gamecraft_world::TerrainSource::Grid {
            cols: n as u32,
            rows: n as u32,
            heights: GridHeights::from(heights),
        },
        material: Some("asphalt".to_owned()),
        ..gamecraft_world::Terrain::default()
    });
    world.materials.insert("asphalt".to_owned(), material());
    world.runoff = Some(gamecraft_world::Runoff {
        cell_m: Some(1.0),
        ..gamecraft_world::Runoff::default()
    });
    world.environment.rain = 0.0;
    world
}

/// The layer full from the document, in the order of its index: every cell of the
/// terrain's square (192 m at 1 m: 36,864 cells) but the north-east 64 x 64, so 32,768
/// films of 1 mm exactly, with a block of 20 x 20 cells of 2 cm at (12..32, 32..52), whose
/// east side is the dry block: the films it spreads into give way, and the new cells it
/// makes receive the drawn depth or more. Wetness 0 everywhere.
fn full_document() -> Vec<gamecraft_world::RunoffCell> {
    let mut cells: Vec<gamecraft_world::RunoffCell> = Vec::with_capacity(RUNOFF_CELLS_MAX);
    for ix in -96..96 {
        for iz in -96..96 {
            if ix >= 32 && iz >= 32 {
                continue;
            }
            let deep = (12..32).contains(&ix) && (32..52).contains(&iz);
            cells.push(gamecraft_world::RunoffCell {
                cell: [ix, iz],
                depth_m: if deep { 0.02 } else { 0.001 },
                wetness: 0.0,
            });
        }
    }
    assert_eq!(cells.len(), RUNOFF_CELLS_MAX);
    cells
}

#[test]
fn a_full_layer_where_the_flow_makes_room_agrees_tick_by_tick_and_keeps_its_grounds() {
    for seed in [11u64, 12] {
        let mut world = full_site();
        world.runoff = Some(gamecraft_world::Runoff {
            cells: full_document(),
            cell_m: Some(1.0),
            ..gamecraft_world::Runoff::default()
        });
        let mut twin = Twin {
            kept: Sim::new(world.clone()).unwrap(),
            afresh: Sim::new(world).unwrap(),
            sources: Vec::new(),
            ponds: Vec::new(),
            cell_m: 1.0,
            rain: 0.0,
        };
        assert_eq!(
            twin.kept.runoff().len(),
            RUNOFF_CELLS_MAX,
            "the layer is full"
        );
        let deep = twin
            .kept
            .runoff()
            .read()
            .filter(|read| read.depth_m >= RUNOFF_DRAWN_M)
            .count();
        println!("TWIN full seed {seed}: {deep} cells hold the drawn depth; the layer is full");

        // Pours, springs, rain on the films, and the flow spreading the deep block east:
        // films give way, in both layers alike.
        let mut rng = Rng::new(seed);
        let mut gave = 0usize;
        for _ in 0..400 {
            let x = rng.range(-94.0, 94.0);
            let z = rng.range(-94.0, 94.0);
            match rng.below(8) {
                0..=3 => twin.step(rng.range(1.0, 8.0) as u32),
                4 => {
                    pour(&mut twin, [x, z], rng.range(0.5, 5.0));
                }
                5 => {
                    if twin.sources.len() < 12 {
                        source_comes(&mut twin, [x, z], rng.range(0.01, 0.2));
                    }
                }
                6 if !twin.sources.is_empty() => {
                    let which = rng.below(twin.sources.len() as u64) as usize;
                    source_goes(&mut twin, which);
                }
                _ => {
                    let to = if twin.rain > 0.0 { 0.0 } else { 0.3 };
                    rain(&mut twin, to);
                }
            }
            gave = gave.max(twin.kept.runoff().work().gave_way);
        }
        twin.step(120);
        println!(
            "TWIN full seed {seed}: the most films that gave way in a step {gave}; the layer \
             holds {} cells, {} of them over the drawn depth",
            twin.kept.runoff().len(),
            twin.kept
                .runoff()
                .read()
                .filter(|read| read.depth_m >= RUNOFF_DRAWN_M)
                .count()
        );
        assert!(
            gave > 0,
            "the flow made films give way: the test reaches the rule"
        );
    }
}
