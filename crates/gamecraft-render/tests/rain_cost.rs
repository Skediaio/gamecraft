//! What rain costs the scene, by count (AGENTS.md rule 18).
//!
//! A shower on a yard of machines at rest and houses, 600 ticks of rain from dry and 600 of
//! drying after it, a sync and a frame's clock at every tick, as a window does: no build of
//! the scene or of the ground, nothing of the scene uploaded, and of the water on the ground
//! only the tiles in which something is drawn are read, a bounded part at a sync. A flood of
//! the layer's 32,768 cells that changes at every step is brought level a part at a sync and
//! is whole once it rests. By picture: wet, soaked and drying ground, written to
//! `out/rain-cost-*.png`, and the picture a renderer of live frames ends on is the picture of
//! the layer made at once, to the pixel. And a build leaves a frame's draws as they were.
//!
//! Before 2026-12-25 the water layer was one mesh a band, made again whole whenever the
//! simulation's layer moved, which under rain is every third tick: every cell the layer
//! holds was read, with the ground under it, to draw the few that show.
//!
//! On a GPU; the tests skip without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_project::streaming::{DEFAULT_BUDGET_BYTES, StreamingSettings};
use gamecraft_render::runoff::{
    LOOK_CELLS_PER_SYNC, REDRAW_CELLS_PER_SYNC, REDRAW_HEIGHTS_PER_SYNC, REDRAW_TILES_PER_SYNC,
    REDRAW_TRIANGLES_PER_SYNC, TILE_CELLS, tiles,
};
use gamecraft_render::{
    Camera, CameraView, Picture, PictureRequest, Quality, WorldRenderer, encode_png, headless_gpu,
};
use gamecraft_sim::{RunoffView, RunoffViewCell, Sim};
use gamecraft_world::{Terrain, TerrainSource, World};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());

fn gpu() -> Option<(MutexGuard<'static, ()>, wgpu::Device, wgpu::Queue)> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some((guard, device.clone(), queue.clone())),
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            None
        }
    }
}

/// Writes a picture to `out/` at the workspace root, or to `GAMECRAFT_OUT_DIR` when set.
fn save(name: &str, p: &Picture) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out"),
        std::path::PathBuf::from,
    );
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(name),
        encode_png(&p.rgba, p.width, p.height).unwrap(),
    )
    .unwrap();
}

/// The most levels of 255 a channel of a pixel may differ between water that was followed and
/// the layer made whole: what depths within the bound that does not show come to.
const FOLLOW_LEVELS: u8 = 8;

/// How many pixels of the 230,400 may differ by more than that: the renderer that followed
/// has drawn thousands of frames and the other none, and single pixels on the edges of the
/// houses and of their shadows come out otherwise for it (40 of them, the most by 42, when
/// this was written; none in the water or on the soaked ground).
const FOLLOW_STRAY: usize = 64;

/// How many ticks it rains, and how many the ground dries after it.
const TICKS: u32 = 600;

/// The most cells one sync of live frames may read of the water layer: the budget, and the
/// tile that took it past it (a tile and the ring of cells round it).
fn most_cells_a_sync() -> u64 {
    let side = TILE_CELLS as u64 + 2;
    REDRAW_CELLS_PER_SYNC as u64 + side * side
}

/// Two machines at rest (a dump truck and a dozer of a released example, as its document
/// had them) on a square of `ground`, with two rows of houses beside them. Asphalt takes no
/// water, so any rain stands on it; grass takes a shower until it is soaked. `wetting_s` and
/// `drying_s`: how long the ground takes from dry to soaked and back.
fn yard(ground: &str, wetting_s: f64, drying_s: f64) -> World {
    let mut doc: serde_json::Value = serde_json::from_str(include_str!(
        "../../gamecraft-sim/tests/fixtures/four_machines.gamecraft"
    ))
    .unwrap();
    let entities = doc["entities"].as_array().unwrap().clone();
    let kept: Vec<_> = entities
        .into_iter()
        .filter(|e| matches!(e["id"].as_u64(), Some(675..=688)))
        .collect();
    assert!(kept.len() >= 4, "the machines are in the document");
    doc["entities"] = serde_json::Value::Array(kept);
    doc["scripts"] = serde_json::json!([]);
    doc["objectives"] = serde_json::json!([]);
    doc["vars"] = serde_json::json!({});
    doc.as_object_mut().unwrap().remove("soil");
    doc.as_object_mut().unwrap().remove("soils");
    doc["terrain"] = serde_json::json!({
        "size_m": 400.0,
        "cell_m": 2.0,
        "source": { "kind": "flat", "height_m": 0.0 },
        "material": ground,
    });
    doc["materials"][ground] = serde_json::json!({ "resistance_mpa": 5.0 });
    doc["environment"]["rain"] = serde_json::json!(0.0);
    doc["environment"]["wetting_rate_per_s"] = serde_json::json!(1.0 / wetting_s);
    doc["environment"]["drying_rate_per_s"] = serde_json::json!(1.0 / drying_s);
    let mut world = World::from_json(&doc.to_string()).unwrap();
    for i in 0..24 {
        let house: gamecraft_world::Component = serde_json::from_value(serde_json::json!({
            "type": "shape", "kind": "box", "size": [6.0, 4.0, 8.0], "color": [0.6, 0.55, 0.5]
        }))
        .unwrap();
        world
            .add_entity(gamecraft_world::EntityDraft {
                name: format!("House {i}"),
                position: [
                    f64::from(i % 12) * 12.0 - 20.0,
                    0.0,
                    f64::from(i / 12) * 30.0 - 30.0,
                ],
                components: vec![house],
                ..Default::default()
            })
            .unwrap();
    }
    world.validate().unwrap();
    world
}

/// What the renderer has done so far: the scene's builds and uploads, the instances it was
/// given, and the water layer's tiles made, cells read and triangles uploaded.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Cost {
    scene_builds: u64,
    ground_builds: u64,
    chunks: u64,
    triangles: u64,
    lists: u64,
    writes: u64,
    water_tiles: u64,
    water_cells: u64,
    water_triangles: u64,
}

impl Cost {
    fn of(r: &WorldRenderer) -> Cost {
        Cost {
            scene_builds: r.rebuild_count(),
            ground_builds: r.ground_rebuild_count(),
            chunks: r.terrain_chunk_uploads(),
            triangles: r.scene_triangles_uploaded(),
            lists: r.instance_lists(),
            writes: r.instance_writes(),
            water_tiles: r.runoff_tiles_made(),
            water_cells: r.runoff_cells_read(),
            water_triangles: r.runoff_triangles_uploaded(),
        }
    }

    fn since(self, before: Cost) -> Cost {
        Cost {
            scene_builds: self.scene_builds - before.scene_builds,
            ground_builds: self.ground_builds - before.ground_builds,
            chunks: self.chunks - before.chunks,
            triangles: self.triangles - before.triangles,
            lists: self.lists - before.lists,
            writes: self.writes - before.writes,
            water_tiles: self.water_tiles - before.water_tiles,
            water_cells: self.water_cells - before.water_cells,
            water_triangles: self.water_triangles - before.water_triangles,
        }
    }
}

/// From nearby over the machines, both in the picture.
const CAMERA: Camera = Camera {
    position: [45.0, 12.0, 95.0],
    target: [45.0, 1.5, 40.0],
    fov_y_deg: 60.0,
};

/// Low over the ground in front of the machines, where the bucket of water is poured.
const LOW: Camera = Camera {
    position: [45.0, 7.0, 66.0],
    target: [45.0, 0.0, 45.0],
    fov_y_deg: 55.0,
};

/// Sets the rain of the running world, as a game master's command does.
fn rain(sim: &mut Sim, rain: f64) {
    let mut world = sim.world().clone();
    world.environment.rain = rain;
    sim.replace_world(world).unwrap();
}

/// The yard's simulation with its machines asleep.
fn asleep(ground: &str, wetting_s: f64, drying_s: f64) -> Sim {
    let mut sim = Sim::new(yard(ground, wetting_s, drying_s)).unwrap();
    let mut ticks = 0;
    loop {
        sim.step(1);
        ticks += 1;
        let work = sim.tick_work();
        if work.physics.awake_bodies == 0 && work.poses_written == 0 {
            break;
        }
        assert!(ticks < 900, "the machines sleep within 900 ticks: {work:?}");
    }
    sim
}

/// What a phase of `TICKS` ticks cost. The times and the ticks that wrote a pose are for the
/// line the test prints.
#[derive(Debug)]
#[allow(dead_code)]
struct Phase {
    cost: Cost,
    /// How often the simulation handed another water layer than at the tick before, and how
    /// many cells those layers held in all: what making each of them whole reads.
    layers: u32,
    handed_cells: u64,
    /// The most cells of the water layer one sync read, and the syncs' time, ms.
    most_cells: u64,
    sync_ms: f64,
    most_sync_ms: f64,
    /// What making the meshes of each handed layer whole took, as every sync with another
    /// layer did before, without their upload: timed in turns with the syncs, ms.
    whole_ms: f64,
    most_whole_ms: f64,
    /// How many ticks wrote a pose: the machines the weather keeps awake.
    posed: u32,
    /// The layer at the phase's end: cells held, and cells drawn as water and as damp.
    held: usize,
    drawn: (usize, usize),
}

/// `TICKS` ticks: a step, the layer handed over, a sync and a frame's clock, as a window's
/// frame does.
fn play(sim: &mut Sim, r: &mut WorldRenderer, clock: &mut u32) -> Phase {
    let start = Cost::of(r);
    let mut revision = sim.runoff_view().map(|v| v.revision);
    let (mut layers, mut posed, mut handed_cells, mut most_cells) = (0, 0, 0, 0);
    let (mut sync_ms, mut most_sync_ms) = (0.0, 0.0_f64);
    let (mut whole_ms, mut most_whole_ms) = (0.0, 0.0_f64);
    let field = sim.world().terrain.as_ref().unwrap().build().unwrap();
    for _ in 0..TICKS {
        sim.step(1);
        *clock += 1;
        let view = sim.runoff_view();
        let now = view.as_ref().map(|v| v.revision);
        if now != revision {
            layers += 1;
            handed_cells += view.as_ref().map_or(0, |v| v.len() as u64);
            revision = now;
            if let Some(view) = view.as_deref() {
                let timer = std::time::Instant::now();
                let whole = gamecraft_render::runoff::meshes_over(view, &field, &[]);
                let ms = timer.elapsed().as_secs_f64() * 1000.0;
                assert!(whole.triangles() < usize::MAX);
                whole_ms += ms;
                most_whole_ms = most_whole_ms.max(ms);
            }
        }
        if sim.tick_work().poses_written > 0 {
            posed += 1;
        }
        r.set_runoff(view);
        r.set_view_point(CAMERA.position);
        let read = r.runoff_cells_read();
        let timer = std::time::Instant::now();
        assert_eq!(r.sync(sim.world(), None), Vec::<String>::new());
        let ms = timer.elapsed().as_secs_f64() * 1000.0;
        sync_ms += ms;
        most_sync_ms = most_sync_ms.max(ms);
        most_cells = most_cells.max(r.runoff_cells_read() - read);
        r.advance_view(&CameraView::from(CAMERA), f64::from(*clock) / 60.0)
            .unwrap();
    }
    Phase {
        cost: Cost::of(r).since(start),
        layers,
        handed_cells,
        most_cells,
        sync_ms,
        most_sync_ms,
        whole_ms,
        most_whole_ms,
        posed,
        held: sim.runoff_view().map_or(0, |v| v.len()),
        drawn: r.runoff_cells_drawn(),
    }
}

/// A renderer of live frames, 320 by 180.
fn live(device: wgpu::Device, queue: wgpu::Queue) -> WorldRenderer {
    let mut r = WorldRenderer::new(device, queue);
    r.set_quality(Quality::High);
    r.resize(320, 180);
    r
}

/// The yard on asphalt played through a shower by a renderer of live frames: asleep and dry,
/// `TICKS` of rain with a bucket of water poured in front of the machines, `TICKS` of
/// drying. With `streamed` the scene is in parts, as a window's is.
fn shower(streamed: bool) {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut r = live(device, queue);
    if streamed {
        r.set_streaming(StreamingSettings {
            radius_m: 120.0,
            band_m: 0.0,
            cells_per_frame: 4,
            budget_bytes: DEFAULT_BUDGET_BYTES,
            cell_m: 64.0,
            memory_bytes: None,
            frustum_far_m: None,
        })
        .unwrap();
        r.set_view_point(CAMERA.position);
    }
    let mut sim = asleep("asphalt", 60.0, 600.0);
    assert_eq!(r.sync(sim.world(), None), Vec::<String>::new());
    r.advance_view(&CameraView::from(CAMERA), 0.0).unwrap();
    let mut clock = 0;
    let dry = play(&mut sim, &mut r, &mut clock);
    rain(&mut sim, 1.0);
    sim.pour_water([45.0, 45.0], 3.0).unwrap();
    let raining = play(&mut sim, &mut r, &mut clock);
    rain(&mut sim, 0.0);
    let drying = play(&mut sim, &mut r, &mut clock);
    for (name, phase) in [("dry", &dry), ("rain", &raining), ("drying", &drying)] {
        println!("COUNT streamed {streamed}, {TICKS} ticks of {name}: {phase:?}");
    }

    // Dry and asleep: nothing at all (but the lists of the first frame).
    assert_eq!(
        Cost {
            lists: 0,
            ..dry.cost
        },
        Cost::default(),
        "a dry yard at rest costs nothing"
    );
    for (name, phase) in [("rain", &raining), ("drying", &drying)] {
        // The scene: no build, nothing uploaded. (Until 2026-12-24 every tick in which the
        // weather kept a machine awake built the scene whole.)
        assert_eq!(
            (
                phase.cost.scene_builds,
                phase.cost.ground_builds,
                phase.cost.chunks,
                phase.cost.triangles
            ),
            (0, 0, 0, 0),
            "{name}: builds of the scene, builds of the ground, chunks and triangles uploaded"
        );
        // The water: the puddle is drawn, so the test counts something.
        assert!(phase.drawn.0 > 0, "{name}: the puddle is drawn: {phase:?}");
        assert!(phase.cost.water_tiles > 0, "{name}: {phase:?}");
        // What a sync reads is bounded, whatever the layer holds.
        assert!(
            phase.most_cells <= most_cells_a_sync(),
            "{name}: one sync read {} cells of the water layer, more than a sync's part of \
             {}; the layer held {} cells at the end",
            phase.most_cells,
            most_cells_a_sync(),
            phase.held
        );
    }
    // Under rain the layer fills with films that draw nothing: ten thousand cells held, a
    // puddle of a few dozen drawn. Reading is in proportion to what is drawn: less than a
    // tenth of the cells handed.
    assert!(
        raining.held >= 5_000,
        "the rain's films are held: {raining:?}"
    );
    assert!(
        raining.cost.water_cells * 10 <= raining.handed_cells,
        "the rain: {} cells of the water layer read, of {} handed in {} layers",
        raining.cost.water_cells,
        raining.handed_cells,
        raining.layers
    );
}

#[test]
fn a_shower_builds_nothing_and_reads_the_water_it_draws() {
    shower(false);
}

#[test]
fn a_shower_over_streamed_cells_builds_nothing_and_reads_the_water_it_draws() {
    shower(true);
}

/// A town's plain, 8 km to a side, on which no ground takes the rain, with one who walks.
fn wide() -> (World, gamecraft_world::EntityId) {
    let mut world = World::new("wide", 1);
    world.terrain = Some(Terrain {
        size_m: 8192.0,
        cell_m: 8.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world.environment.time_of_day_h = 12.0;
    let walker = world
        .add_entity(gamecraft_world::EntityDraft {
            name: "Walker".into(),
            position: [40.0, 0.0, 40.0],
            components: vec![gamecraft_world::Component::Character(
                gamecraft_world::Character::default(),
            )],
            ..Default::default()
        })
        .unwrap();
    let mut doc: serde_json::Value = serde_json::from_str(&world.to_json().unwrap()).unwrap();
    doc["terrain"]["material"] = serde_json::json!("asphalt");
    doc["materials"]["asphalt"] = serde_json::json!({ "resistance_mpa": 5.0 });
    let world = World::from_json(&doc.to_string()).unwrap();
    world.validate().unwrap();
    (world, walker)
}

/// A world of [`wide`] whose document keeps a full layer: 32,768 films spread over the map
/// (the first of every 2,482 cells by a stride of golden means, 2 to 15 mm deep), as a kept
/// run leaves them. Under rain the layer holds them all and the sheet holds the rain's own
/// water beside them, and the simulation changes both at every step.
fn wide_with_kept_films() -> (World, gamecraft_world::EntityId) {
    let (mut world, walker) = wide();
    // The same spread as the simulation's tests (`tests/common`): the cells a full layer of
    // a 2048 by 2048 map of 4 m holds, at most `RUNOFF_CELLS_MAX` of them.
    let cells = 2048_u64 * 2048;
    let stride = ((cells as f64 * 0.618) as u64).max(1) | 1;
    let mut films = Vec::new();
    for n in 1.. {
        if films.len() == gamecraft_world::limits::RUNOFF_CELLS_MAX {
            break;
        }
        let i = (n * stride) % cells;
        let depth_m = if n % 256 == 0 {
            0.005 + 0.01 * ((n / 256 % 11) as f64 / 10.0)
        } else {
            0.002 + 0.0029 * ((n % 16) as f64 / 15.0)
        };
        films.push(gamecraft_world::RunoffCell {
            cell: [-1024 + (i % 2048) as i64, -1024 + (i / 2048) as i64],
            depth_m,
            wetness: 0.0,
        });
    }
    films.sort_unstable_by_key(|cell| cell.cell);
    world.runoff = Some(gamecraft_world::Runoff {
        cells: films,
        ..gamecraft_world::Runoff::default()
    });
    (world, walker)
}

/// The count gate of a full layer (AGENTS.md rule 18): a world 8 km wide whose document keeps
/// a full layer of 32,768 films spread over the whole map, under rain that changes it and the
/// sheet beside it at every step. A frame then looks at a bounded part of the layer and makes
/// a bounded number of tiles, whatever the layer holds; and once the layer stands still, what
/// is drawn is the whole layer, as a renderer that makes it at once draws it. (Before the
/// sheet, full rain alone filled the layer within seconds; now the rain stands on the sheet,
/// and the sheet has the same gate of its own in `tests/rain_sheet.rs`.)
#[test]
fn a_full_layer_under_rain_is_followed_a_bounded_part_at_a_frame() {
    let Some((_gpu, device, queue)) = gpu() else {
        return;
    };
    let (world, walker) = wide_with_kept_films();
    let mut sim = Sim::new(world).unwrap();
    let mut r = live(device.clone(), queue.clone());
    let _ = r.sync(sim.world(), None);
    r.advance_view(&CameraView::from(CAMERA), 0.0).unwrap();
    rain(&mut sim, 1.0);
    sim.set_input(
        walker,
        serde_json::from_value(serde_json::json!({"forward": 1.0, "yaw_deg": 90.0})).unwrap(),
    )
    .unwrap();
    let (mut most_looked, mut most_tiles, mut most_read) = (0u64, 0u64, 0u64);
    let mut most_heights = gamecraft_render::runoff::HeightAsks::default();
    let (mut layers, mut revision) = (0u32, 0u64);
    for tick in 1..=TICKS {
        sim.step(1);
        if sim.runoff().revision() != revision {
            revision = sim.runoff().revision();
            layers += 1;
        }
        let before = (
            r.runoff_cells_looked(),
            r.runoff_tiles_made(),
            r.runoff_cells_read(),
        );
        let before_heights = r.runoff_heights_asked();
        r.follow_runoff(Some(sim.runoff()));
        let _ = r.sync(sim.world(), None);
        r.advance_view(&CameraView::from(CAMERA), f64::from(tick) / 60.0)
            .unwrap();
        most_looked = most_looked.max(r.runoff_cells_looked() - before.0);
        most_tiles = most_tiles.max(r.runoff_tiles_made() - before.1);
        most_read = most_read.max(r.runoff_cells_read() - before.2);
        let now = r.runoff_heights_asked();
        most_heights.terrain = most_heights
            .terrain
            .max(now.terrain.saturating_sub(before_heights.terrain));
        most_heights.roads = most_heights
            .roads
            .max(now.roads.saturating_sub(before_heights.roads));
    }
    let held = sim.runoff().len();
    // The layer's cells lie level, and a level cell asks its ground at its centre, at its
    // four corners and at the terrain's samples inside it (7 a cell of 4 m, measured 7.06),
    // and a road only where the terrain was: ten a cell read is the bound.
    println!(
        "COUNT full layer: a frame asked at most {} heights of the terrain and {} of the roads \
         from at most {most_read} cells",
        most_heights.terrain, most_heights.roads
    );
    assert!(
        most_heights.terrain <= 10 * most_read.max(1),
        "a frame asks more heights of the terrain than 10 a cell read: {} over {}",
        most_heights.terrain,
        most_read
    );
    assert!(
        most_heights.roads <= most_heights.terrain,
        "a frame asks more heights of the roads than of the terrain: {} over {}",
        most_heights.roads,
        most_heights.terrain
    );
    println!(
        "COUNT full layer: {TICKS} frames, {layers} layers of at last {held} cells; a frame \
         looked at at most {most_looked} cells, made at most {most_tiles} tiles from at most \
         {most_read} cells; in all looked at {}, made {} tiles",
        r.runoff_cells_looked(),
        r.runoff_tiles_made()
    );
    assert_eq!(held, gamecraft_sim::Runoff::cap(), "the layer is full");
    assert!(
        layers >= TICKS / 3,
        "the layer changes at every step: {layers}"
    );
    let tile_reads = ((TILE_CELLS + 2) * (TILE_CELLS + 2)) as u64;
    assert!(
        most_looked <= LOOK_CELLS_PER_SYNC as u64 + tile_reads,
        "a frame looks at a bounded part of the layer, not at its {held} cells: {most_looked}"
    );
    assert!(
        most_tiles <= REDRAW_TILES_PER_SYNC as u64,
        "a frame makes a bounded number of tiles: {most_tiles}"
    );
    // The layer stands still: the frames bring what is drawn level with all of it.
    let mut frames = 0;
    while r.runoff_tiles_waiting() > 0 {
        r.follow_runoff(Some(sim.runoff()));
        let _ = r.sync(sim.world(), None);
        frames += 1;
        assert!(
            frames < 20_000,
            "the tiles come level: {}",
            r.runoff_tiles_waiting()
        );
    }
    let mut whole = WorldRenderer::new_for_stills(device, queue);
    whole.set_runoff(sim.runoff_view());
    let _ = whole.sync(sim.world(), None);
    println!(
        "COUNT full layer: level {frames} frames after the last step; drawn (water, damp) \
         {:?}, made at once {:?}",
        r.runoff_cells_drawn(),
        whole.runoff_cells_drawn()
    );
    assert!(whole.runoff_cells_drawn().0 > 0, "water is drawn");
    assert_eq!(r.runoff_cells_drawn(), whole.runoff_cells_drawn());
    assert_eq!(r.runoff_items(), whole.runoff_items());
}

/// A still brings every tile of a spread layer level in ONE sync (AGENTS.md rule 18): a
/// document's layer of 32,768 films of 12 mm, every 2,482nd cell of a 2048 by 2048 map of
/// 4 m (16,354 tiles of its own: more tiles than the sheet's square has, on a map of 8 km
/// where the rain stands on the sheet too), drawn by a renderer for stills in one sync, draws
/// every cell the renderer that makes the layer at once draws: 32,768 in 16,435 tiles, 81 of
/// them the sheet's. A still walks no tiles (`plan_runoff` cuts the whole view at once); the
/// walk's own bound on its asks, for a renderer that follows a running world, counts the
/// layer's tiles and the sheet's, so it can never stop a frame short of them.
#[test]
fn a_still_brings_a_spread_layer_level_in_one_sync() {
    let Some((_gpu, device, queue)) = gpu() else {
        return;
    };
    let (mut world, _walker) = wide();
    // The films deep enough to be drawn, 12 mm each, spread over the whole map: every cell
    // in a tile of its own at the most.
    let cells = 2048_u64 * 2048;
    let stride = ((cells as f64 * 0.618) as u64).max(1) | 1;
    let mut films = Vec::new();
    for n in 1.. {
        if films.len() == gamecraft_world::limits::RUNOFF_CELLS_MAX {
            break;
        }
        let i = (n * stride) % cells;
        films.push(gamecraft_world::RunoffCell {
            cell: [-1024 + (i % 2048) as i64, -1024 + (i / 2048) as i64],
            depth_m: 0.012,
            wetness: 0.0,
        });
    }
    films.sort_unstable_by_key(|cell| cell.cell);
    world.runoff = Some(gamecraft_world::Runoff {
        cells: films,
        ..gamecraft_world::Runoff::default()
    });
    let mut sim = Sim::new(world).unwrap();
    rain(&mut sim, 1.0);
    for _ in 0..120 {
        sim.step(1);
    }
    let mut still = WorldRenderer::new_for_stills(device.clone(), queue.clone());
    still.set_runoff(sim.runoff_view());
    let _ = still.sync(sim.world(), None);
    let mut whole = WorldRenderer::new_for_stills(device, queue);
    whole.set_runoff(sim.runoff_view());
    let _ = whole.sync(sim.world(), None);
    println!(
        "COUNT spread layer in one sync: drawn (water, damp) {:?}, items {}; made at once \
         {:?}, items {}; the layer {} cells in {} tiles, the sheet {} cells",
        still.runoff_cells_drawn(),
        still.runoff_items(),
        whole.runoff_cells_drawn(),
        whole.runoff_items(),
        sim.runoff().len(),
        still.runoff_tiles_drawn().iter().filter(|t| !t.0).count(),
        sim.runoff().sheet_len()
    );
    let layer_tiles = still.runoff_tiles_drawn().iter().filter(|t| !t.0).count();
    assert!(
        layer_tiles > 10_000,
        "the layer's cells lie spread over more tiles than the sheet has: {layer_tiles}"
    );
    assert_eq!(
        still.runoff_cells_drawn().0,
        gamecraft_world::limits::RUNOFF_CELLS_MAX,
        "every film is drawn"
    );
    assert_eq!(still.runoff_cells_drawn(), whole.runoff_cells_drawn());
    assert_eq!(still.runoff_items(), whole.runoff_items());
}

/// A flat field 2400 m square, and a world of it at noon.
fn plain() -> World {
    let mut world = World::new("plain", 1);
    world.terrain = Some(Terrain {
        size_m: 2400.0,
        cell_m: 8.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world.environment.time_of_day_h = 12.0;
    world
}

/// The plain with a puddle the document keeps, two cells of the layer at `cell`.
fn puddled(cell: [i64; 2]) -> World {
    let mut world = plain();
    world.runoff = Some(gamecraft_world::Runoff {
        cells: [0, 1]
            .map(|dx| gamecraft_world::RunoffCell {
                cell: [cell[0] + dx, cell[1]],
                depth_m: 0.1,
                wetness: 0.8,
            })
            .to_vec(),
        ..gamecraft_world::Runoff::default()
    });
    world
}

/// A game begun again, another world opened or a save loaded is another simulation, whose
/// layer may stand at the very revision the renderer saw last with other water in it. The
/// host hands the layer each frame as a window does ([`WorldRenderer::follow_runoff`]): the
/// renderer draws the water of the simulation it is handed, and a simulation put back (a
/// copy taken earlier) is another layer too.
#[test]
fn another_simulation_at_the_same_revision_has_its_own_water_drawn() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let first = Sim::new(puddled([0, 0])).unwrap();
    let second = Sim::new(puddled([10, 6])).unwrap();
    // The case: two layers, other cells, one number.
    assert!(!first.runoff().is_empty() && !second.runoff().is_empty());
    assert_eq!(first.runoff().revision(), second.runoff().revision());
    let cell_m = second.runoff_view().unwrap().cell_m;
    let camera = Camera {
        position: [10.5 * cell_m, 14.0, 6.5 * cell_m + 16.0],
        target: [10.5 * cell_m, 0.0, 6.5 * cell_m],
        fov_y_deg: 55.0,
    };

    // A renderer that saw only the second simulation.
    let mut alone = live(device.clone(), queue.clone());
    alone.follow_runoff(Some(second.runoff()));
    assert_eq!(alone.sync(second.world(), None), Vec::<String>::new());
    let own = picture(&mut alone, camera);

    // A renderer that drew the first, and is then handed the second with no frame between
    // in which nothing ran.
    let mut r = live(device, queue);
    r.follow_runoff(Some(first.runoff()));
    assert_eq!(r.sync(first.world(), None), Vec::<String>::new());
    assert_eq!(r.runoff_cells_drawn().0, 2);
    let of_the_first = picture(&mut r, camera);
    assert!(
        differing(&of_the_first, &own) > 300,
        "the camera sees the second's puddle, which the first has not"
    );
    let made = r.runoff_tiles_made();
    r.follow_runoff(Some(second.runoff()));
    assert_eq!(r.sync(second.world(), None), Vec::<String>::new());
    assert!(r.runoff_tiles_made() > made, "the second's tiles are made");
    assert_eq!(r.runoff_tiles_waiting(), 0);
    assert_eq!(
        differing(&picture(&mut r, camera), &own),
        0,
        "the second simulation's own water is drawn"
    );

    // The same layer once more is neither looked at nor read again.
    let (read, looked) = (r.runoff_cells_read(), r.runoff_cells_looked());
    r.follow_runoff(Some(second.runoff()));
    assert_eq!(r.sync(second.world(), None), Vec::<String>::new());
    assert_eq!(r.runoff_cells_read(), read);
    assert_eq!(r.runoff_cells_looked(), looked);

    // A copy of the simulation, as one put back is: looked at again (its tiles are signed
    // by their cells, so those that hold the same water are not made again).
    let back = second.clone();
    let (made, looked) = (r.runoff_tiles_made(), r.runoff_cells_looked());
    r.follow_runoff(Some(back.runoff()));
    assert!(
        r.runoff_cells_looked() > looked,
        "the copy is another layer: it is walked"
    );
    assert_eq!(r.sync(back.world(), None), Vec::<String>::new());
    assert_eq!(r.runoff_tiles_waiting(), 0);
    assert_eq!(r.runoff_tiles_made(), made);
    assert_eq!(differing(&picture(&mut r, camera), &own), 0);

    // Nothing runs: the water of the run is gone.
    r.follow_runoff(None);
    assert_eq!(r.sync(&plain(), None), Vec::<String>::new());
    assert_eq!(r.runoff_cells_drawn(), (0, 0));
}

/// A flood as a long shower on a town leaves it: 32,761 puddles of 4 m, every third cell
/// each way over 2.2 km (the rain's sweep scatters them), each `depth_m` deep.
fn flood(revision: u64, depth_m: f64) -> Arc<RunoffView> {
    let cells: Vec<RunoffViewCell> = (-90..=90)
        .flat_map(|x| {
            (-90..=90).map(move |z| RunoffViewCell {
                cell: [3 * x, 3 * z],
                level_m: depth_m,
                depth_m,
                wetness: 0.0,
                relief_m: 0.0,
            })
        })
        .collect();
    Arc::new(RunoffView {
        cell_m: 4.0,
        origin: Default::default(),
        revision,
        cells: cells.into_boxed_slice(),
        sheet: None,
    })
}

#[test]
fn a_flood_that_rises_is_brought_level_a_part_at_a_sync() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let world = plain();
    let field = world.terrain.as_ref().unwrap().build().unwrap();
    let mut r = live(device, queue);
    let camera = CameraView::from(Camera {
        position: [0.0, 30.0, 60.0],
        target: [0.0, 0.0, 0.0],
        fov_y_deg: 60.0,
    });
    assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
    r.advance_view(&camera, 0.0).unwrap();
    let held = flood(0, 0.02).len();
    assert_eq!(held, 32_761);
    let cut = std::time::Instant::now();
    let in_tiles: usize = tiles(&flood(0, 0.02)).values().map(|t| t.cells.len()).sum();
    let cut_ms = cut.elapsed().as_secs_f64() * 1000.0;

    // The flood rises a micrometre at every sync, as under rain.
    let mut most = 0;
    let (mut ms, mut most_ms) = (0.0, 0.0_f64);
    let (mut whole_ms, mut most_whole_ms) = (0.0, 0.0_f64);
    let start = Cost::of(&r);
    for i in 0..40_u32 {
        let layer = flood(u64::from(i) + 1, 0.02 + f64::from(i) * 1.0e-6);
        // In turns with the sync: the meshes of the layer made whole, as every sync made
        // them before (without their upload).
        if i % 4 == 0 {
            let timer = std::time::Instant::now();
            let whole = gamecraft_render::runoff::meshes_over(&layer, &field, &[]);
            let took = timer.elapsed().as_secs_f64() * 1000.0;
            assert!(whole.triangles() > 0);
            whole_ms += took;
            most_whole_ms = most_whole_ms.max(took);
        }
        r.set_runoff(Some(layer));
        let read = r.runoff_cells_read();
        let timer = std::time::Instant::now();
        assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
        let took = timer.elapsed().as_secs_f64() * 1000.0;
        ms += took;
        most_ms = most_ms.max(took);
        most = most.max(r.runoff_cells_read() - read);
        r.advance_view(&camera, f64::from(i + 1) / 60.0).unwrap();
    }
    let rising = Cost::of(&r).since(start);
    println!(
        "COUNT a flood of {held} cells ({in_tiles} with the tiles' rings) rising over 40 \
         syncs: {rising:?}; the most cells one sync read {most}; syncs {ms:.1} ms in all, the \
         longest {most_ms:.1} ms; cutting the layer into its tiles once {cut_ms:.1} ms; its \
         meshes made whole, 10 times in turns with the syncs, {whole_ms:.1} ms in all, the \
         longest {most_whole_ms:.1} ms"
    );
    // What looking at a layer costs when nearly all of it are films: a town under a shower.
    let mut films: Vec<RunoffViewCell> = flood(0, 0.001).cells.to_vec();
    for cell in films
        .iter_mut()
        .filter(|c| c.cell[0].abs() <= 3 && c.cell[1].abs() <= 3)
    {
        cell.depth_m = 0.03;
    }
    let films = RunoffView {
        cell_m: 4.0,
        origin: Default::default(),
        revision: 0,
        cells: films.into_boxed_slice(),
        sheet: None,
    };
    let cut = std::time::Instant::now();
    let listed = tiles(&films).len();
    println!(
        "COUNT cutting {} films with 9 puddles among them: {listed} tiles listed, {:.2} ms",
        films.len(),
        cut.elapsed().as_secs_f64() * 1000.0
    );
    assert!(listed <= 4, "{listed} tiles for nine puddles side by side");
    assert!(
        most <= most_cells_a_sync(),
        "one sync read {most} cells of the flood, more than a sync's part of {}",
        most_cells_a_sync()
    );
    assert!(rising.water_tiles > 0, "and it is being drawn: {rising:?}");
    assert_eq!((rising.scene_builds, rising.ground_builds), (0, 0));

    // It rests: the tiles that waited are made, the layer is looked at once more and the
    // tiles made from an older layer are made again: level within twice the syncs its cells
    // take, and then nothing is read.
    let enough = 2 * (in_tiles / REDRAW_CELLS_PER_SYNC + 2);
    let mut syncs = 0;
    while r.runoff_tiles_waiting() > 0 {
        assert!(
            syncs <= enough,
            "the flood is level within {enough} syncs: {} tiles still wait",
            r.runoff_tiles_waiting()
        );
        assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
        syncs += 1;
    }
    println!("COUNT the flood at rest is level after {syncs} syncs");
    assert_eq!(r.runoff_cells_drawn(), (held, 0), "every puddle is drawn");
    let level = Cost::of(&r);
    for _ in 0..10 {
        assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
    }
    assert_eq!(Cost::of(&r), level, "a flood at rest costs nothing");
    // The same water under another revision: looked at, not made again.
    r.set_runoff(Some(flood(1_000, 0.02 + 39.0e-6)));
    assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
    assert_eq!(Cost::of(&r), level, "the same water is not made again");
    // Films alone draw nothing and read nothing.
    r.set_runoff(Some(flood(1_001, 0.001)));
    assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
    assert_eq!(r.runoff_cells_drawn(), (0, 0));
    assert_eq!(r.runoff_items(), 0);
    assert_eq!(Cost::of(&r), level, "films draw nothing");
}

fn picture(r: &mut WorldRenderer, camera: Camera) -> Picture {
    r.render(&PictureRequest {
        width: 640,
        height: 360,
        camera,
        time_s: 0.0,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
}

/// Pixels of two pictures of one size that differ in a channel.
fn differing(a: &Picture, b: &Picture) -> usize {
    assert_eq!((a.width, a.height), (b.width, b.height));
    a.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .filter(|(a, b)| a[..3] != b[..3])
        .count()
}

#[test]
fn wet_soaked_and_drying_ground_look_the_same_made_at_once_and_a_part_at_a_sync() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    // Grass: it takes the shower until it is soaked, then the rain stands on it.
    let mut sim = asleep("grass", 60.0, 600.0);
    // One renderer makes pictures only, and so the whole layer at each sync; the other has
    // run a live frame, and brings its tiles level a part at a sync.
    let mut whole = WorldRenderer::new_for_stills(device.clone(), queue.clone());
    let mut parts = WorldRenderer::new_for_stills(device, queue);
    assert_eq!(parts.sync(sim.world(), None), Vec::<String>::new());
    parts.advance_view(&CameraView::from(LOW), 0.0).unwrap();
    let bare = {
        assert_eq!(whole.sync(sim.world(), None), Vec::<String>::new());
        picture(&mut whole, LOW)
    };
    save("rain-cost-dry.png", &bare);

    let mut look = |sim: &Sim, name: &str| -> Picture {
        whole.set_runoff(sim.runoff_view());
        assert_eq!(whole.sync(sim.world(), None), Vec::<String>::new());
        assert_eq!(whole.runoff_tiles_waiting(), 0, "{name}: made at once");
        let at_once = picture(&mut whole, LOW);
        save(&format!("rain-cost-{name}.png"), &at_once);
        save(
            &format!("rain-cost-{name}-wide.png"),
            &picture(&mut whole, CAMERA),
        );
        parts.set_runoff(sim.runoff_view());
        let mut syncs = 0;
        loop {
            assert_eq!(parts.sync(sim.world(), None), Vec::<String>::new());
            syncs += 1;
            if parts.runoff_tiles_waiting() == 0 {
                break;
            }
            assert!(syncs < 400, "{name}: the tiles are level within 400 syncs");
        }
        let by_parts = picture(&mut parts, LOW);
        println!(
            "COUNT {name}: {} cells held, drawn (water, damp) {:?} in {} items; a part at a \
             sync level after {syncs} syncs; pixels that differ from made at once: {}",
            sim.runoff_view().map_or(0, |v| v.len()),
            whole.runoff_cells_drawn(),
            whole.runoff_items(),
            differing(&at_once, &by_parts)
        );
        assert_eq!(
            whole.runoff_cells_drawn(),
            parts.runoff_cells_drawn(),
            "{name}"
        );
        assert_eq!(
            differing(&at_once, &by_parts),
            0,
            "{name}: a part at a sync ends on the picture of the layer made at once"
        );
        at_once
    };

    // Wet: ten seconds into the shower, a bucket of water poured in front of the machines.
    rain(&mut sim, 1.0);
    sim.pour_water([45.0, 45.0], 3.0).unwrap();
    sim.step(TICKS);
    let wet = look(&sim, "wet");
    assert!(
        differing(&bare, &wet) > 2_000,
        "the rain and the puddle show"
    );
    // Soaked: two minutes of it, the ground has taken what it can and the rain stands.
    sim.step(6_600);
    let soaked = look(&sim, "soaked");
    assert!(differing(&wet, &soaked) > 2_000, "the soaked ground shows");
    // Drying: the shower over for a minute.
    rain(&mut sim, 0.0);
    sim.step(3_600);
    let drying = look(&sim, "drying");
    assert!(differing(&soaked, &drying) > 2_000, "the drying shows");
}

/// The most a channel of a pixel differs between two pictures of one size, and how many
/// pixels differ by more than `over` in a channel.
fn apart(a: &Picture, b: &Picture, over: u8) -> (u8, usize) {
    assert_eq!((a.width, a.height), (b.width, b.height));
    let mut most = 0u8;
    let mut many = 0usize;
    for (a, b) in a
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
    {
        let d = (0..3).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0);
        most = most.max(d);
        many += usize::from(d > over);
    }
    (most, many)
}

/// A layer that was followed through a shower, tick after tick, looks as the layer made
/// whole once it has caught up: the same cells are drawn, and the depths they are drawn
/// with are within what does not show ([`gamecraft_render::runoff::REDRAW_DEPTH_M`]), so
/// the pictures are the same to the eye. Wet, soaked and drying, on grass.
#[test]
fn water_that_was_followed_looks_as_the_layer_made_whole_once_it_caught_up() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut sim = asleep("grass", 60.0, 600.0);
    let mut whole = WorldRenderer::new_for_stills(device.clone(), queue.clone());
    let mut followed = WorldRenderer::new_for_stills(device, queue);
    assert_eq!(followed.sync(sim.world(), None), Vec::<String>::new());
    followed.advance_view(&CameraView::from(LOW), 0.0).unwrap();
    let mut clock = 0u32;
    let mut play = |sim: &mut Sim, followed: &mut WorldRenderer, ticks: u32| -> (u64, u64) {
        let before = (followed.runoff_tiles_made(), followed.runoff_cells_looked());
        for _ in 0..ticks {
            sim.step(1);
            clock += 1;
            followed.follow_runoff(Some(sim.runoff()));
            assert_eq!(followed.sync(sim.world(), None), Vec::<String>::new());
            followed
                .advance_view(&CameraView::from(LOW), f64::from(clock) / 60.0)
                .unwrap();
        }
        (
            followed.runoff_tiles_made() - before.0,
            followed.runoff_cells_looked() - before.1,
        )
    };
    let mut look = |sim: &Sim, followed: &mut WorldRenderer, name: &str, cost: (u64, u64)| {
        // The simulation stands: the frames bring what is drawn level with the layer.
        let mut frames = 0;
        while followed.runoff_tiles_waiting() > 0 {
            followed.follow_runoff(Some(sim.runoff()));
            assert_eq!(followed.sync(sim.world(), None), Vec::<String>::new());
            frames += 1;
            assert!(frames < 2_000, "{name}: level within 2,000 frames");
        }
        whole.set_runoff(sim.runoff_view());
        assert_eq!(whole.sync(sim.world(), None), Vec::<String>::new());
        let at_once = picture(&mut whole, LOW);
        let by_following = picture(followed, LOW);
        save(&format!("rain-follow-{name}-whole.png"), &at_once);
        save(&format!("rain-follow-{name}-followed.png"), &by_following);
        let (most, many) = apart(&at_once, &by_following, FOLLOW_LEVELS);
        println!(
            "COUNT followed, {name}: {} cells held, drawn (water, damp) {:?}; while it was \
             followed {} tiles were made and {} cells looked at; level {frames} frames after \
             the last tick; against the layer made whole {} pixels differ, the most by {most} \
             of 255, {many} by more than {FOLLOW_LEVELS}",
            sim.runoff().len(),
            whole.runoff_cells_drawn(),
            cost.0,
            cost.1,
            differing(&at_once, &by_following),
        );
        assert_eq!(
            whole.runoff_cells_drawn(),
            followed.runoff_cells_drawn(),
            "{name}: the same cells are drawn"
        );
        assert!(
            many <= FOLLOW_STRAY,
            "{name}: the same picture to the eye: {many} pixels differ by more than \
             {FOLLOW_LEVELS}"
        );
    };
    rain(&mut sim, 1.0);
    sim.pour_water([45.0, 45.0], 3.0).unwrap();
    let cost = play(&mut sim, &mut followed, TICKS);
    look(&sim, &mut followed, "wet", cost);
    let cost = play(&mut sim, &mut followed, 6_600);
    look(&sim, &mut followed, "soaked", cost);
    rain(&mut sim, 0.0);
    let cost = play(&mut sim, &mut followed, 3_600);
    look(&sim, &mut followed, "drying", cost);
}

fn target(device: &wgpu::Device) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 320,
                height: 180,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

#[test]
fn builds_of_the_scene_leave_a_frame_s_draws_as_they_were() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut world = yard("asphalt", 60.0, 600.0);
    world.environment.rain = 1.0;
    let house = world
        .entities()
        .find(|e| e.name == "House 3")
        .map(|e| e.id)
        .unwrap();
    let mut r = live(device.clone(), queue.clone());
    let view = target(&device);
    let frames = |r: &mut WorldRenderer, world: &World, from: u32| {
        let mut encode = f64::INFINITY;
        for i in 0..4 {
            assert_eq!(r.sync(world, None), Vec::<String>::new());
            let mut encoder = device.create_command_encoder(&Default::default());
            r.draw(&CAMERA, f64::from(from + i) / 60.0, &view, &mut encoder)
                .unwrap();
            queue.submit([encoder.finish()]);
            encode = encode.min(r.last_timings().encode_ms);
        }
        (r.frame_pass_draws(), r.item_count(), encode)
    };
    let before = frames(&mut r, &world, 0);
    // Forty builds of the scene: a house moved a hand's width at each.
    let builds = r.rebuild_count();
    for i in 0..40 {
        world.entity_mut(house).unwrap().position[0] += 0.1;
        assert_eq!(r.sync(&world, None), Vec::<String>::new());
        r.advance_view(&CameraView::from(CAMERA), f64::from(4 + i) / 60.0)
            .unwrap();
    }
    assert_eq!(r.rebuild_count() - builds, 40, "each move built the scene");
    // Back where it stood: the same scene as before the builds.
    world.entity_mut(house).unwrap().position[0] -= 4.0;
    let after = frames(&mut r, &world, 44);
    println!("COUNT a frame before 41 builds {before:?}, and after {after:?}");
    assert_eq!(
        (&after.0, after.1),
        (&before.0, before.1),
        "the draws of a frame per pass and the items held, after 41 builds as before"
    );
}

/// A town in the rain, after the map of a game built on this engine: 640 m of ground with a
/// sample every 4 m that slopes with bumps and hollows into a river, 120 streets in a net of ten by ten
/// lines, each 107 m long and winding, a node every 4 m, and the river. The rain soaks the ground first (the
/// engine's own rates) and stands on it from about 40 s on, on nearly every cell of the map.
fn town() -> World {
    let mut world = World::new("town", 1);
    let height = |x: f64, z: f64| {
        0.02 * (x - 150.0).abs() + 0.8 * (x / 17.0).sin() * (z / 23.0).cos() + 0.004 * z
    };
    let nodes = 161;
    let heights: Vec<f64> = (0..nodes)
        .flat_map(|row| {
            (0..nodes).map(move |col| {
                height(-320.0 + f64::from(col) * 4.0, -320.0 + f64::from(row) * 4.0)
            })
        })
        .collect();
    world.terrain = Some(Terrain {
        size_m: 640.0,
        cell_m: 4.0,
        source: TerrainSource::Grid {
            cols: 161,
            rows: 161,
            heights: gamecraft_world::GridHeights::from(heights),
        },
        ..Default::default()
    });
    world.environment.time_of_day_h = 12.0;
    let mut add = |component| {
        world
            .add_entity(gamecraft_world::EntityDraft {
                components: vec![component],
                ..Default::default()
            })
            .unwrap()
    };
    let mut river = gamecraft_world::River::new(
        vec![[150.0, 310.0], [146.0, 0.0], [150.0, -310.0]],
        vec![0.4, -0.6, -1.6],
    );
    river.width_m = 24.0;
    river.bed = Some(gamecraft_world::RiverBed::new(2.0));
    add(gamecraft_world::Component::Water(
        gamecraft_world::Water::with_river(river),
    ));
    for line in 0..10_i32 {
        let across = -285.0 + 60.0 * f64::from(line);
        for piece in 0..6_i32 {
            let from = -320.0 + 640.0 / 6.0 * f64::from(piece);
            let along = |i: i32| from + 640.0 / 150.0 * f64::from(i);
            let bend = |i: i32| across + 1.5 * (along(i) / 20.0).sin();
            for turned in [false, true] {
                let points = (0..=25)
                    .map(|i| {
                        if turned {
                            [along(i), bend(i)]
                        } else {
                            [bend(i), along(i)]
                        }
                    })
                    .collect();
                let mut road = gamecraft_world::Road::new(points);
                road.width_m = if line % 3 == 0 { 8.0 } else { 5.0 };
                road.lift_m = 0.02;
                road.tier = u32::from(turned);
                add(gamecraft_world::Component::Road(road));
            }
        }
    }
    world.validate().unwrap();
    world
}

/// The processor's time this thread has had, ms: what a busy machine does not blur as it does
/// a clock's. The clock's where the system does not say.
fn thread_ms(clock: std::time::Instant) -> f64 {
    std::fs::read_to_string("/proc/thread-self/schedstat")
        .ok()
        .and_then(|line| line.split(' ').next()?.parse::<f64>().ok())
        .map_or_else(|| clock.elapsed().as_secs_f64() * 1e3, |ns| ns / 1e6)
}

/// The middle of a hollow of the town, with a street through its rim.
const HOLLOW: [f64; 2] = [-27.0, 0.0];

/// From an eye 6 m over the town, over a street to the hollow behind it.
fn street(sim: &Sim) -> Camera {
    let ground = sim.world().build_ground().unwrap().unwrap().field;
    let at = ground.height_at(-20.0, 40.0).unwrap();
    Camera {
        position: [-20.0, at + 6.0, 40.0],
        target: [HOLLOW[0], at - 1.0, HOLLOW[1]],
        fov_y_deg: 65.0,
    }
}

/// How many seconds of the shower soak the town, dry to full.
const SOAKING_S: u32 = 115;

/// A shower on a town, 115 s of rain that soaks the whole map and then 35 s with a pond in a
/// hollow by the eye that spreads and rises, followed by a renderer of live frames: what a
/// sync does for the water is bounded in heights asked of the ground and in triangles, which are what it costs;
/// the streets are asked only where they lie; the soak makes a tile again only where it
/// changes the picture; and once it rests the picture is that of the layer made whole.
///
/// Until 2026-12-31 a height near a road laid out every road near it anew, nearly all the time
/// of a sync, and the soak made every tile again some fifty times over with the same meshes.
#[test]
fn a_shower_on_a_town_costs_a_sync_a_bounded_work() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let clock = std::time::Instant::now();
    let mut sim = Sim::new(town()).unwrap();
    let camera = street(&sim);
    let mut r = live(device.clone(), queue.clone());
    r.set_view_point(camera.position);
    assert_eq!(r.sync(sim.world(), None), Vec::<String>::new());
    r.advance_view(&CameraView::from(camera), 0.0).unwrap();
    rain(&mut sim, 1.0);
    let made = r.runoff_tiles_made();
    let (mut most_heights, mut most_uploaded, mut made_soaking) = (0, 0, 0);
    for part in 0..30_u32 {
        if part * 5 == SOAKING_S {
            made_soaking = r.runoff_tiles_made() - made;
            sim.pour_water(HOLLOW, 60.0).unwrap();
        }
        let (mut sync, mut most_sync, mut follow, mut most_follow) = (0.0, 0.0_f64, 0.0, 0.0_f64);
        let (mut most_terrain, mut most_roads, mut most_triangles) = (0, 0, 0);
        let mut waiting = 0;
        let start = (Cost::of(&r), r.runoff_heights_asked());
        for _ in 0..300 {
            sim.step(1);
            let before = (r.runoff_heights_asked(), r.runoff_triangles_uploaded());
            let t0 = thread_ms(clock);
            r.follow_runoff(Some(sim.runoff()));
            let t1 = thread_ms(clock);
            let _ = r.sync(sim.world(), None);
            let t2 = thread_ms(clock);
            follow += t1 - t0;
            most_follow = most_follow.max(t1 - t0);
            sync += t2 - t1;
            most_sync = most_sync.max(t2 - t1);
            let asks = r.runoff_heights_asked();
            most_terrain = most_terrain.max(asks.terrain - before.0.terrain);
            most_roads = most_roads.max(asks.roads - before.0.roads);
            most_heights =
                most_heights.max(asks.terrain - before.0.terrain + asks.roads - before.0.roads);
            most_triangles = most_triangles.max(r.runoff_triangles_uploaded() - before.1);
            waiting += r.runoff_tiles_waiting();
        }
        most_uploaded = most_uploaded.max(most_triangles);
        r.advance_view(&CameraView::from(camera), f64::from(part + 1) * 5.0)
            .unwrap();
        let cost = Cost::of(&r).since(start.0);
        let asks = r.runoff_heights_asked();
        let stands: f64 = sim
            .runoff()
            .read_between([i64::MIN; 2], [i64::MAX; 2])
            .map(|c| c.depth_m * 16.0)
            .sum();
        println!(
            "TOWN {:>3} s: {} cells, {stands:.1} m3; a sync: tiles {:.2}, cells {:.0}, terrain \
             asks {:.0} (most {most_terrain}), road asks {:.0} (most {most_roads}), triangles \
             {:.0} (most {most_triangles}), waiting {:.1}; sync {:.2} ms (most {most_sync:.2}), \
             follow {:.2} ms (most {most_follow:.2}); drawn {:?}; builds {}",
            (part + 1) * 5,
            sim.runoff().len(),
            cost.water_tiles as f64 / 300.0,
            cost.water_cells as f64 / 300.0,
            (asks.terrain - start.1.terrain) as f64 / 300.0,
            (asks.roads - start.1.roads) as f64 / 300.0,
            cost.water_triangles as f64 / 300.0,
            waiting as f64 / 300.0,
            sync / 300.0,
            follow / 300.0,
            r.runoff_cells_drawn(),
            cost.scene_builds,
        );
    }
    // Where the time of a tile goes: the same tiles made with the roads and without.
    let view = sim.runoff_view().unwrap();
    let field = sim.world().build_ground().unwrap().unwrap().field;
    let roads: Vec<_> = sim
        .world()
        .entities()
        .filter_map(|e| Some((e, e.road()?)))
        .collect();
    let cut = tiles(&view);
    for (what, roads) in [
        ("with its roads", roads.as_slice()),
        ("without a road", &[]),
    ] {
        let _ = gamecraft_render::runoff::take_height_asks();
        let (mut ms, mut most, mut triangles) = (0.0, 0.0_f64, 0);
        for (key, cells) in &cut {
            let t0 = thread_ms(clock);
            let meshes = gamecraft_render::runoff::tile_meshes(key.at, cells, &field, roads);
            let took = thread_ms(clock) - t0;
            triangles += meshes.triangles();
            ms += took;
            most = most.max(took);
        }
        println!(
            "TOWN the meshes of {} tiles {what}: {ms:.1} ms, the longest {most:.2} ms, \
             {triangles} triangles, {:?}",
            cut.len(),
            gamecraft_render::runoff::take_height_asks()
        );
    }
    let mut frames = 0;
    while r.runoff_tiles_waiting() > 0 {
        r.follow_runoff(Some(sim.runoff()));
        let _ = r.sync(sim.world(), None);
        frames += 1;
        assert!(frames < 20_000, "the tiles come level");
    }
    println!("TOWN level {frames} syncs after the last step");
    // The water as it stands under a clear sky, so that a person sees it.
    let mut clear = sim.world().clone();
    clear.environment.rain = 0.0;
    clear.environment.cloud_cover = 0.0;
    clear.environment.mist = 0.0;
    clear.environment.time_of_day_h = 15.0;
    let mut whole = WorldRenderer::new_for_stills(device, queue);
    whole.set_quality(Quality::High);
    whole.set_runoff(sim.runoff_view());
    let _ = whole.sync(&clear, None);
    let _ = r.sync(&clear, None);
    let (followed, still) = (picture(&mut r, camera), picture(&mut whole, camera));
    save("rain-cost-town.png", &still);
    save("rain-cost-town-followed.png", &followed);
    let (_, stray) = apart(&still, &followed, FOLLOW_LEVELS);
    let asks = r.runoff_heights_asked();
    println!(
        "TOWN a sync asked at most {most_heights} heights; {made_soaking} tiles made while {} \
         soaked; in all {asks:?}; {stray} pixels stray; drawn {:?}, made whole {:?}",
        cut.len(),
        r.runoff_cells_drawn(),
        whole.runoff_cells_drawn()
    );
    assert!(r.runoff_cells_drawn().0 > 30, "the pond is drawn");
    assert_eq!(r.runoff_cells_drawn(), whole.runoff_cells_drawn());
    assert_eq!(r.runoff_items(), whole.runoff_items());
    assert!(stray <= FOLLOW_STRAY, "{stray} pixels differ");
    // The budget and the tile that took it past it: a tile and its ring at four a cell, and
    // one tile of a band's end in every cell.
    let side = TILE_CELLS as u64 + 2;
    let bound = REDRAW_HEIGHTS_PER_SYNC + 4 * side * side;
    assert!(
        most_heights <= bound,
        "a sync asked {most_heights} heights, more than {bound}"
    );
    let bound = REDRAW_TRIANGLES_PER_SYNC as u64 + 16 * side * side;
    assert!(
        most_uploaded <= bound,
        "a sync uploaded {most_uploaded} triangles, more than {bound}"
    );
    assert!(
        asks.roads * 2 <= asks.terrain,
        "the streets are asked where they lie, a fifth of the map: {asks:?}"
    );
    assert!(
        made_soaking <= 20 * cut.len() as u64,
        "the soak made {made_soaking} tiles of the {} there are",
        cut.len()
    );
}
