//! Streaming cells near the viewer (`docs/design/streaming.md`) in the renderer: the picture
//! of a small project is the same with cells streamed and not; a picture keeps the cells round
//! its eye and leaves the rest out, exactly as a world holding only those entities draws; a
//! live frame brings cells in by its budget, along a camera path, with the resident set of the
//! closed form; a picture finds the cells round an eye that was not said before the sync; a
//! memory budget keeps what the resident cells hold on the GPU within it as the view moves,
//! and chooses the radius in force at every view.
//! The tests skip without a GPU adapter and fail with `GAMECRAFT_REQUIRE_GPU=1`. The stills
//! go to `GAMECRAFT_OUT_DIR/streaming/`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_project::Cell;
use gamecraft_project::streaming::DEFAULT_BUDGET_BYTES;
use gamecraft_render::{
    Camera, CameraView, Picture, PictureRequest, StreamingSettings, WorldRenderer, encode_png,
    headless_gpu,
};
use gamecraft_world::{
    Cable, Character, Component, EntityDraft, EntityId, HeightField, Light, Road, Shape, ShapeKind,
    Terrain, TerrainSource, World, entity_walks,
};
use std::collections::BTreeSet;

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;

fn renderer() -> Option<WorldRenderer> {
    match headless_gpu() {
        Ok((device, queue)) => {
            let mut renderer = WorldRenderer::new_for_stills(device, queue);
            renderer.resize(WIDTH, HEIGHT);
            Some(renderer)
        }
        Err(error) => {
            assert_ne!(
                std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref(),
                Ok("1"),
                "no GPU: {error}",
            );
            println!("skipping GPU test: {error}");
            None
        }
    }
}

/// A flat square world of `size_m` (the terrain is centred on the origin) with a 2 m cube of
/// its own colour every `spacing` metres over it, where `keeps` wants one.
fn yard(size_m: f64, spacing: usize, keeps: impl Fn(usize, usize) -> bool) -> (World, HeightField) {
    yard_of(size_m, spacing, 2.0, keeps)
}

/// As [`yard`], with cubes of `cube_m` metres.
fn yard_of(
    size_m: f64,
    spacing: usize,
    cube_m: f64,
    keeps: impl Fn(usize, usize) -> bool,
) -> (World, HeightField) {
    let mut world = World::new("streaming evidence", 7);
    let terrain = Terrain {
        size_m,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    };
    let heights = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 12.0;
    let count = (size_m / spacing as f64) as usize;
    for i in 0..count {
        for j in 0..count {
            if !keeps(i, j) {
                continue;
            }
            world
                .add_entity(EntityDraft {
                    name: format!("Cube {i} {j}"),
                    position: [
                        (i as f64 + 0.5) * spacing as f64 - size_m / 2.0,
                        0.0,
                        (j as f64 + 0.5) * spacing as f64 - size_m / 2.0,
                    ],
                    components: vec![Component::Shape(Shape {
                        visible: true,
                        kind: ShapeKind::Box,
                        size: [cube_m; 3],
                        color: [
                            0.2 + 0.6 * (i % 3) as f32 / 2.0,
                            0.2 + 0.6 * (j % 3) as f32 / 2.0,
                            0.45,
                        ],
                        solid: true,
                        ..Shape::default()
                    })],
                    ..EntityDraft::default()
                })
                .unwrap();
        }
    }
    (world, heights)
}

fn settings(radius_m: f64, band_m: f64, cell_m: f64, cells_per_frame: u32) -> StreamingSettings {
    StreamingSettings {
        radius_m,
        band_m,
        cells_per_frame,
        budget_bytes: DEFAULT_BUDGET_BYTES,
        cell_m,
        memory_bytes: None,
        frustum_far_m: None,
    }
}

fn camera(eye: [f64; 3], target: [f64; 3]) -> Camera {
    Camera {
        position: eye,
        target,
        fov_y_deg: 90.0,
    }
}

fn request(camera: Camera) -> PictureRequest {
    PictureRequest {
        width: WIDTH,
        height: HEIGHT,
        camera,
        time_s: 0.0,
        shadow_filter: None,
        exposure: None,
    }
}

fn still(name: &str, picture: &Picture) {
    let out = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out"),
        std::path::PathBuf::from,
    );
    let dir = out.join("streaming");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&picture.rgba, WIDTH, HEIGHT).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

/// A picture of `world` as the command line takes one: the eye said before the sync, the scene
/// built at it, and the height field handed to the picture.
fn take(
    renderer: &mut WorldRenderer,
    world: &World,
    heights: &HeightField,
    camera: Camera,
    name: &str,
) -> Picture {
    renderer.set_view_point(camera.position);
    let problems = renderer.sync(world, Some(heights));
    assert!(problems.is_empty(), "{name}: {problems:?}");
    let picture = renderer
        .render_view_over(&request(camera), &CameraView::from(camera), Some(heights))
        .unwrap();
    assert!(
        picture.problems.is_empty(),
        "{name}: {:?}",
        picture.problems
    );
    still(name, &picture);
    picture
}

/// Every cell of side `cell_m` whose nearest point is within `reach` of `(x, z)`, by the test's
/// own arithmetic: the closed form of a settled streamer's resident set.
fn within(reach: f64, cell_m: f64, x: f64, z: f64) -> BTreeSet<Cell> {
    let mut out = BTreeSet::new();
    let span = (reach / cell_m).ceil() as i32 + 2;
    let (x0, z0) = ((x / cell_m).floor() as i32, (z / cell_m).floor() as i32);
    for cx in x0 - span..=x0 + span {
        for cz in z0 - span..=z0 + span {
            let (lo_x, hi_x) = (f64::from(cx) * cell_m, f64::from(cx + 1) * cell_m);
            let (lo_z, hi_z) = (f64::from(cz) * cell_m, f64::from(cz + 1) * cell_m);
            let dx = (lo_x - x).max(x - hi_x).max(0.0);
            let dz = (lo_z - z).max(z - hi_z).max(0.0);
            if (dx * dx + dz * dz).sqrt() <= reach {
                out.insert(Cell { x: cx, z: cz });
            }
        }
    }
    out
}

/// The cube `(i, j)` of a yard of `size_m` and `spacing` metres stands in one of `cells`.
fn in_cells(
    cells: &BTreeSet<Cell>,
    cell_m: f64,
    size_m: f64,
    spacing: usize,
) -> impl Fn(usize, usize) -> bool {
    move |i, j| {
        cells.contains(&Cell::of(
            (i as f64 + 0.5) * spacing as f64 - size_m / 2.0,
            (j as f64 + 0.5) * spacing as f64 - size_m / 2.0,
            cell_m,
        ))
    }
}

/// A picture of a small project is the same with cells streamed and not, bit for bit, and
/// stopping streaming gives the whole world again.
#[test]
fn a_small_projects_picture_is_the_same_with_cells_streamed_and_not() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let (world, heights) = yard(64.0, 16, |_, _| true);
    let camera = camera([-24.0, 18.0, -24.0], [0.0, 0.0, 0.0]);
    let whole = take(&mut renderer, &world, &heights, camera, "small-whole.png");
    assert!(!whole.stats.streaming.on);
    renderer
        .set_streaming(settings(100.0, 0.0, 16.0, 4))
        .unwrap();
    let streamed = take(
        &mut renderer,
        &world,
        &heights,
        camera,
        "small-streamed.png",
    );
    assert!(streamed.stats.streaming.on);
    assert_eq!(streamed.rgba, whole.rgba, "the same picture, bit for bit");
    let stats = streamed.stats.streaming;
    assert_eq!(
        (
            stats.entities,
            stats.entities_left_out,
            stats.chunks_left_out
        ),
        (16, 0, 0),
        "every cube and the whole terrain are within the radius"
    );
    assert!(stats.chunks >= 1);
    renderer.stop_streaming();
    let again = take(
        &mut renderer,
        &world,
        &heights,
        camera,
        "small-whole-again.png",
    );
    assert!(!again.stats.streaming.on);
    assert_eq!(again.rgba, whole.rgba, "the whole world again");
}

/// A world drawn in parts from its first sync, streaming on before anything was built, draws
/// the endless ground beyond its terrain as a whole build does.
#[test]
fn the_ground_beyond_the_terrain_is_drawn_when_cells_are_streamed_from_the_first_sync() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let (world, heights) = yard(64.0, 16, |_, _| true);
    // From the south-west, low over the terrain's corner: the ground runs on beyond it.
    let camera = camera([-50.0, 6.0, -50.0], [0.0, 2.0, 0.0]);
    renderer
        .set_streaming(settings(100.0, 0.0, 16.0, 4))
        .unwrap();
    let streamed = take(
        &mut renderer,
        &world,
        &heights,
        camera,
        "ground-streamed.png",
    );
    assert!(streamed.stats.streaming.on);
    renderer.stop_streaming();
    let whole = take(&mut renderer, &world, &heights, camera, "ground-whole.png");
    assert_eq!(streamed.rgba, whole.rgba, "the same picture, bit for bit");
}

/// A change of the terrain, with no entity changed, is drawn at once: the scene in parts is
/// built whole for it, as its chunks were made from other ground.
#[test]
fn a_change_of_the_terrain_rebuilds_a_streamed_scene_whole() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let (world, heights) = yard(64.0, 16, |_, _| true);
    let camera = camera([-24.0, 18.0, -24.0], [0.0, 0.0, 0.0]);
    renderer
        .set_streaming(settings(100.0, 0.0, 16.0, 4))
        .unwrap();
    let before = take(
        &mut renderer,
        &world,
        &heights,
        camera,
        "terrain-before.png",
    );
    assert!(before.stats.streaming.on);
    // The same world, a metre higher.
    let mut raised = world.clone();
    let terrain = raised.terrain.as_mut().unwrap();
    terrain.source = TerrainSource::Flat { height_m: 1.0 };
    let raised_heights = terrain.build().unwrap();
    let after = take(
        &mut renderer,
        &raised,
        &raised_heights,
        camera,
        "terrain-after.png",
    );
    assert!(after.stats.streaming.on);
    assert_ne!(after.rgba, before.rgba, "the terrain is a metre higher");
    renderer.stop_streaming();
    let whole = take(
        &mut renderer,
        &raised,
        &raised_heights,
        camera,
        "terrain-whole.png",
    );
    assert_eq!(
        after.rgba, whole.rgba,
        "the streamed picture of the changed terrain"
    );
}

/// A road stays drawn over changes of the resident cells: the road chunks a change keeps are
/// the parts' and are not freed with what the change built over the view. At every place the
/// picture is that of the world that holds only the cubes of the resident cells.
#[test]
fn a_road_stays_drawn_over_changes_of_the_cells() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let (mut world, heights) = yard(64.0, 16, |_, _| true);
    // A road along x, through the yard: its entity stands at the origin, in a cell that
    // stays resident at both places.
    world
        .add_entity(EntityDraft {
            name: "The road".to_string(),
            components: vec![Component::Road(Road::new(vec![[-32.0, 4.0], [32.0, 4.0]]))],
            ..EntityDraft::default()
        })
        .unwrap();
    let a = camera([-24.0, 18.0, -24.0], [0.0, 0.0, 0.0]);
    let b = camera([24.0, 18.0, 24.0], [0.0, 0.0, 0.0]);
    let (radius, band, cell) = (40.0, 0.0, 16.0);
    renderer
        .set_streaming(settings(radius, band, cell, 16))
        .unwrap();
    let resident = within(radius, cell, a.position[0], a.position[2]);
    assert_ne!(
        resident,
        within(radius, cell, b.position[0], b.position[2]),
        "other cells are resident at the other place"
    );
    let first = take(&mut renderer, &world, &heights, a, "road-a.png");
    let second = take(&mut renderer, &world, &heights, b, "road-b.png");
    let _ = second;
    let third = take(&mut renderer, &world, &heights, a, "road-c.png");
    renderer.stop_streaming();
    let (mut oracle, oracle_heights) = yard(64.0, 16, in_cells(&resident, cell, 64.0, 16));
    oracle
        .add_entity(EntityDraft {
            name: "The road".to_string(),
            components: vec![Component::Road(Road::new(vec![[-32.0, 4.0], [32.0, 4.0]]))],
            ..EntityDraft::default()
        })
        .unwrap();
    let whole = take(
        &mut renderer,
        &oracle,
        &oracle_heights,
        a,
        "road-oracle.png",
    );
    assert_eq!(
        first.rgba, whole.rgba,
        "the picture of the resident cells' world, road included"
    );
    assert_eq!(
        third.rgba, first.rgba,
        "back at the first place the road is drawn as it was"
    );
}

/// A picture keeps the cells round its eye and leaves the rest out: it is the picture of a
/// world that holds only the cubes of the resident cells, and differs from the whole yard.
#[test]
fn a_picture_keeps_the_cells_round_its_eye_and_leaves_the_rest_out() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let (size, spacing) = (256.0, 32);
    let (world, heights) = yard(size, spacing, |_, _| true);
    // From the south, high: the whole yard is in view. The radius round the eye keeps every
    // terrain chunk (128 m squares) and leaves out the cubes of the yard's far half.
    let camera = camera([0.0, 150.0, -70.0], [0.0, 0.0, 0.0]);
    let whole = take(&mut renderer, &world, &heights, camera, "yard-whole.png");
    let (radius, band, cell) = (80.0, 0.0, 32.0);
    renderer
        .set_streaming(settings(radius, band, cell, 16))
        .unwrap();
    let streamed = take(&mut renderer, &world, &heights, camera, "yard-streamed.png");
    assert_ne!(
        streamed.rgba, whole.rgba,
        "the cubes beyond the radius are not drawn"
    );
    // The oracle, by the test's own arithmetic: the same yard with only the cubes that stand
    // in the resident cells, drawn whole.
    let resident = within(radius, cell, camera.position[0], camera.position[2]);
    let (oracle_world, oracle_heights) =
        yard(size, spacing, in_cells(&resident, cell, size, spacing));
    let kept = oracle_world.entity_count();
    assert!(kept > 0 && kept < world.entity_count(), "{kept} cubes kept");
    let stats = streamed.stats.streaming;
    assert_eq!((stats.entities, stats.entities_left_out), (kept, 64 - kept));
    assert_eq!(
        (stats.chunks, stats.chunks_left_out),
        (4, 0),
        "the four terrain chunks are within the radius"
    );
    renderer.stop_streaming();
    let oracle = take(
        &mut renderer,
        &oracle_world,
        &oracle_heights,
        camera,
        "yard-oracle.png",
    );
    assert_eq!(
        streamed.rgba, oracle.rgba,
        "the picture of the resident cells' world"
    );
}

/// A live frame brings the cells in by its budget, nearest first, and a frame costs at most one
/// build; settled at each place of a camera path, the resident set is the closed form and the
/// report counts the cubes of its cells.
#[test]
fn a_live_frame_brings_the_cells_in_by_its_budget_along_a_path() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let (size, spacing) = (512.0, 32);
    let (world, heights) = yard(size, spacing, |_, _| true);
    let cubes = world.entity_count();
    let (radius, band, cell, budget) = (128.0, 32.0, 32.0, 8_u32);
    renderer
        .set_streaming(StreamingSettings {
            memory_bytes: None,
            frustum_far_m: None,
            radius_m: radius,
            band_m: band,
            cells_per_frame: budget,
            budget_bytes: DEFAULT_BUDGET_BYTES,
            cell_m: cell,
        })
        .unwrap();
    let mut time_s = 0.0;
    for step in 0..4 {
        let eye = [
            40.0 + 72.0 * f64::from(step),
            60.0,
            48.0 + 40.0 * f64::from(step),
        ];
        let camera = camera(eye, [eye[0] + 30.0, 0.0, eye[2] + 60.0]);
        let view = CameraView::from(camera);
        let (mut frames, builds_before) = (0_u32, renderer.rebuild_count());
        // What was resident where the step began stays while it is within the band.
        let before = renderer
            .streaming()
            .map_or(0, |report| report.resident.len());
        loop {
            let problems = renderer.sync(&world, Some(&heights));
            assert!(problems.is_empty(), "{problems:?}");
            renderer.advance_view(&view, time_s).unwrap();
            time_s += 0.05;
            frames += 1;
            let report = renderer.streaming().unwrap();
            assert!(
                report.resident.len() <= before + budget as usize * frames as usize,
                "step {step}, frame {frames}: {} resident, {} at the most",
                report.resident.len(),
                before + budget as usize * frames as usize
            );
            assert!(
                report.pending.is_empty() || frames < 400,
                "step {step}: it never settled"
            );
            if report.pending.is_empty() {
                break;
            }
        }
        // The sync of the next frame builds the scene for the cells there are now.
        renderer.sync(&world, Some(&heights));
        assert!(
            renderer.rebuild_count() - builds_before <= u64::from(frames) + 1,
            "a frame costs at most one build"
        );
        let report = renderer.streaming().unwrap();
        assert_eq!(report.point, Some(eye));
        let near = within(radius, cell, eye[0], eye[2]);
        let far = within(radius + band, cell, eye[0], eye[2]);
        for cell in &near {
            assert!(
                report.resident.contains(cell),
                "step {step}: {cell:?} is within the radius"
            );
        }
        assert!(
            report.resident.iter().all(|cell| far.contains(cell)),
            "step {step}: nothing beyond the band is resident"
        );
        let resident: BTreeSet<Cell> = report.resident.iter().copied().collect();
        let (kept_world, _) = yard(size, spacing, in_cells(&resident, cell, size, spacing));
        assert_eq!(
            (report.entities, report.entities_left_out),
            (kept_world.entity_count(), cubes - kept_world.entity_count()),
            "step {step}: the report counts the cubes of the resident cells"
        );
    }
}

/// Brings every cell within the radius in by live frames at `camera`, from a scene that was
/// not built for that place, and says what each change cost, in order.
fn changes_by_frames(
    renderer: &mut WorldRenderer,
    world: &World,
    heights: &HeightField,
    camera: Camera,
) -> Vec<gamecraft_project::streaming::StreamCost> {
    let view = CameraView::from(camera);
    let mut time_s = 0.0;
    let mut changes = Vec::new();
    loop {
        let problems = renderer.sync(world, Some(heights));
        assert!(problems.is_empty(), "{problems:?}");
        renderer.advance_view(&view, time_s).unwrap();
        time_s += 0.05;
        let report = renderer.streaming().unwrap();
        if let Some(cost) = report.last_change {
            changes.push(cost);
        }
        assert!(
            changes.len() < 400,
            "it never settled: {} resident, {} pending",
            report.resident.len(),
            report.pending.len()
        );
        if report.pending.is_empty() && report.point == Some(camera.position) {
            // The cells the last frame brought in are built by the sync of the next frame.
            let problems = renderer.sync(world, Some(heights));
            assert!(problems.is_empty(), "{problems:?}");
            let report = renderer.streaming().unwrap();
            assert!(report.pending.is_empty());
            if let Some(cost) = report.last_change {
                changes.push(cost);
            }
            return changes;
        }
    }
}

/// What a cube of the yards below uploads as it comes in: one instance of a unit mesh.
const CUBE_BYTES: u64 = 64;

/// What a terrain chunk of the yards below (128 m squares, 64 cells of 2 m) uploads as: its
/// mesh with its layers' weights, and the instance of its item.
fn chunk_upload() -> u64 {
    gamecraft_render::mesh::chunk_bytes(64, 64) + CUBE_BYTES
}

/// What the apron under the yards below uploads as: its mesh and the instance of its item.
fn apron_upload(heights: &HeightField) -> u64 {
    let apron = gamecraft_render::mesh::terrain_apron(heights, 0.0);
    gamecraft_render::mesh::terrain_chunk_bytes(&apron) + CUBE_BYTES
}

/// What a change of the yards below uploaded, from what it says: the chunks its cells were
/// the first of, and whether it brought the apron (the whole field became resident).
fn what_a_change_uploaded(
    cost: &gamecraft_project::streaming::StreamCost,
    heights: &HeightField,
) -> (u64, bool) {
    let over = cost
        .cells_bytes
        .saturating_sub(CUBE_BYTES * cost.cells_added as u64);
    let (chunk, apron) = (chunk_upload(), apron_upload(heights));
    for chunks in 0..=2 {
        for with_apron in [false, true] {
            if chunk * chunks + u64::from(with_apron) * apron == over {
                return (chunks, with_apron);
            }
        }
    }
    panic!("nothing but cubes' instances, chunks and the apron: {cost:?} ({over} bytes over)");
}

/// A cell a frame: a change uploads that cell's own bytes, counted before anything is, never
/// the scene's: a cube's instance, a terrain chunk where the cell is the first of its chunk,
/// and the apron where the last chunk came in. Every cube, every chunk and the apron are
/// uploaded once over the walk.
#[test]
fn a_change_of_one_cell_uploads_that_cells_bytes_and_the_report_says_so() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let (size, spacing) = (256.0, 32);
    let (world, heights) = yard(size, spacing, |_, _| true);
    renderer
        .set_streaming(StreamingSettings {
            memory_bytes: None,
            frustum_far_m: None,
            radius_m: 100.0,
            band_m: 0.0,
            cells_per_frame: 1,
            budget_bytes: DEFAULT_BUDGET_BYTES,
            cell_m: 32.0,
        })
        .unwrap();
    let camera = camera([0.0, 60.0, 0.0], [30.0, 0.0, 60.0]);
    let changes = changes_by_frames(&mut renderer, &world, &heights, camera);
    let chunks = gamecraft_render::mesh::terrain_chunk_count(&heights) as u64;
    assert_eq!(
        changes.len(),
        within(100.0, 32.0, 0.0, 0.0).len(),
        "a change for every cell within the radius"
    );
    let (mut brought, mut aprons) = (0, 0);
    for cost in &changes {
        assert_eq!((cost.cells_added, cost.cells_dropped), (1, 0));
        assert!(cost.budgeted, "a live frame's change: {cost:?}");
        assert!(cost.scene_bytes > 0, "the far levels were built: {cost:?}");
        let (chunks_here, apron_here) = what_a_change_uploaded(cost, &heights);
        brought += chunks_here;
        aprons += usize::from(apron_here);
    }
    assert_eq!(
        (brought, aprons),
        (chunks, 1),
        "every chunk came in once, and the apron with the last: {changes:?}"
    );
}

/// With a small budget in bytes a frame brings cells in until the first that would pass it,
/// nearest first: a frame that brings no chunk uploads as many cubes as fit the budget, and
/// one whose first cell brings a chunk uploads that chunk and as many cubes more. A frame
/// brings one cell in at the least, whatever it weighs.
#[test]
fn a_frame_keeps_within_its_budget_in_bytes_except_for_its_first_cell() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let (size, spacing) = (256.0, 32);
    let (world, heights) = yard(size, spacing, |_, _| true);
    let budget = 300_u64;
    renderer
        .set_streaming(StreamingSettings {
            memory_bytes: None,
            frustum_far_m: None,
            radius_m: 100.0,
            band_m: 0.0,
            cells_per_frame: 16,
            budget_bytes: budget,
            cell_m: 32.0,
        })
        .unwrap();
    let camera = camera([0.0, 60.0, 0.0], [30.0, 0.0, 60.0]);
    let changes = changes_by_frames(&mut renderer, &world, &heights, camera);
    let chunks = gamecraft_render::mesh::terrain_chunk_count(&heights) as u64;
    assert!(changes.len() >= 4, "{} frames", changes.len());
    let fits = budget / CUBE_BYTES;
    let mut many = 0;
    let mut chunk_frames = 0;
    let mut brought = 0;
    for (i, cost) in changes.iter().enumerate() {
        assert!(
            cost.budgeted,
            "the cells came in by a live frame's budgets: {cost:?}"
        );
        assert!(
            cost.cells_added >= 1,
            "a frame brings one cell in at the least"
        );
        let (chunks_here, _) = what_a_change_uploaded(cost, &heights);
        assert!(chunks_here <= 2, "{cost:?}");
        brought += chunks_here;
        if cost.cells_added > 1 {
            many += 1;
        }
        if chunks_here > 0 {
            chunk_frames += 1;
            continue;
        }
        // Cubes only: as many as fit the budget, and more while cells were waiting.
        assert!(
            cost.cells_added as u64 <= fits,
            "within the budget: {cost:?}"
        );
        if i + 1 < changes.len() {
            assert_eq!(
                cost.cells_added as u64, fits,
                "the next cube would have passed the budget: {cost:?}"
            );
        }
    }
    assert_eq!(brought, chunks, "every chunk brought once");
    assert!(chunk_frames >= 1, "the first frame brings a chunk");
    assert!(many >= 2, "frames bring several cells in: {changes:?}");
    assert!(
        changes.iter().all(|cost| cost.cells_dropped == 0),
        "nothing leaves at a place that stands"
    );
}

/// A picture is built for its eye when the sync did not know it: the host hands the height
/// field. Without it the picture is drawn as the scene is and says so in its problems.
#[test]
fn a_picture_finds_the_cells_round_an_eye_that_was_not_said_before_the_sync() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let (size, spacing) = (256.0, 32);
    let (world, heights) = yard(size, spacing, |_, _| true);
    // Two places in the yard, each with every terrain chunk within the radius and other
    // cubes than the other.
    let (radius, band, cell) = (150.0, 0.0, 32.0);
    let a = camera([-70.0, 150.0, -70.0], [0.0, 0.0, 0.0]);
    let b = camera([70.0, 150.0, 70.0], [0.0, 0.0, 0.0]);
    // The oracle for the second place: only the cubes of its resident cells, drawn whole,
    // after a picture of the first as the streamed one is.
    let resident = within(radius, cell, b.position[0], b.position[2]);
    let (oracle_world, oracle_heights) =
        yard(size, spacing, in_cells(&resident, cell, size, spacing));
    let _ = take(
        &mut renderer,
        &oracle_world,
        &oracle_heights,
        a,
        "unsaid-oracle-a.png",
    );
    let oracle = take(
        &mut renderer,
        &oracle_world,
        &oracle_heights,
        b,
        "unsaid-oracle.png",
    );
    renderer
        .set_streaming(settings(radius, band, cell, 16))
        .unwrap();
    let _ = take(&mut renderer, &world, &heights, a, "unsaid-corner-a.png");
    // The eye of `b` is not said before the sync; the picture finds it with the field handed.
    renderer.sync(&world, Some(&heights));
    let found = renderer
        .render_view_over(&request(b), &CameraView::from(b), Some(&heights))
        .unwrap();
    assert!(found.problems.is_empty(), "{:?}", found.problems);
    still("unsaid-corner-b.png", &found);
    assert_eq!(
        found.rgba, oracle.rgba,
        "built for the cells round its own eye"
    );
    assert_eq!(renderer.streaming().unwrap().point, Some(b.position));
    assert_eq!(
        found.stats.streaming.chunks_left_out, 0,
        "every terrain chunk is within the radius of `b`"
    );
    // A third eye, and no field: the scene is the place `b`'s and the picture says so.
    let c = camera([70.0, 150.0, -70.0], [0.0, 0.0, 0.0]);
    renderer.sync(&world, Some(&heights));
    let stale = renderer
        .render_view_over(&request(c), &CameraView::from(c), None)
        .unwrap();
    assert!(
        stale
            .problems
            .iter()
            .any(|problem| problem.starts_with("streaming:")),
        "{:?}",
        stale.problems
    );
    assert_eq!(renderer.streaming().unwrap().point, Some(c.position));
}

/// A character that walks costs a streamed sync what it costs an unstreamed one: no walk of
/// the world and no build (AGENTS.md rule 18). The resident cells are the same, so the view is
/// brought level by the change list; a cell crossed makes the view again and builds once.
#[test]
fn a_walking_character_costs_a_streamed_sync_no_walk_of_the_world() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let (size, spacing) = (1024.0, 32);
    let (mut world, heights) = yard(size, spacing, |_, _| true);
    let walker = world
        .add_entity(EntityDraft {
            name: "Walker".into(),
            position: [12.0, 0.0, 12.0],
            components: vec![
                Component::Character(Character::default()),
                Component::Light(Light::default()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let (radius, band, cell) = (500.0, 200.0, 128.0);
    renderer
        .set_streaming(settings(radius, band, cell, 16))
        .unwrap();
    let foot = camera([10.0, 1.7, 10.0], [70.0, 1.7, -190.0]);
    let first = take(&mut renderer, &world, &heights, foot, "walk-start.png");
    assert!(first.stats.streaming.entities_left_out > 0);
    let builds = renderer.rebuild_count();
    for step in 1..=5 {
        world.entity_mut(walker).unwrap().position = [12.0 + f64::from(step), 0.0, 12.5];
        let walks = entity_walks();
        let problems = renderer.sync(&world, Some(&heights));
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(
            entity_walks() - walks,
            0,
            "step {step}: the world was walked for a character that moved"
        );
        assert_eq!(renderer.rebuild_count(), builds, "step {step}: built again");
    }
    // A cell crossed: the view is made again, walking the world once, and the scene is built.
    renderer.set_view_point([400.0, 1.7, 10.0]);
    let walks = entity_walks();
    let problems = renderer.sync(&world, Some(&heights));
    assert!(problems.is_empty(), "{problems:?}");
    assert!(entity_walks() > walks, "the view was not made again");
    assert_eq!(renderer.rebuild_count(), builds + 1);
}

/// An entity that stood in a cell and comes to walk (a character now, without its shape)
/// leaves the cell's part: the scene is built whole for it, and nothing of what it was stays
/// behind where it stood.
#[test]
fn an_entity_that_comes_to_walk_leaves_its_cells_part() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let (mut world, heights) = yard(64.0, 16, |_, _| false);
    let id = world
        .add_entity(EntityDraft {
            name: "Later a walker".into(),
            components: vec![Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [1.0; 3],
                color: [0.9, 0.1, 0.1],
                solid: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let camera = camera([-6.0, 3.0, -6.0], [0.0, 1.0, 0.0]);
    renderer
        .set_streaming(settings(100.0, 0.0, 16.0, 4))
        .unwrap();
    let shape = take(&mut renderer, &world, &heights, camera, "walker-shape.png");
    assert_eq!(shape.stats.streaming.entities, 1);
    // It comes to walk: a character now, without its shape, a few metres on.
    let later = world.entity_mut(id).unwrap();
    later.components = vec![Component::Character(Character::default())];
    later.position = [3.0, 0.0, 3.0];
    let streamed = take(&mut renderer, &world, &heights, camera, "walker-after.png");
    renderer.stop_streaming();
    let whole = take(&mut renderer, &world, &heights, camera, "walker-whole.png");
    assert_eq!(
        streamed.rgba, whole.rgba,
        "the walker as a whole build draws it: its shape stayed behind"
    );
}

/// A cable hangs between two posts, one beyond the radius: the cable is left out whole, with
/// the far post, and the renderer does not say it is a line an end is missing from (it would
/// without the rule: the scene would hold the cable and not the post it ends at). Within the
/// radius the cable is drawn.
#[test]
fn a_cable_whose_end_is_beyond_the_radius_is_left_out_and_nothing_says_it_is_broken() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let (world, heights) = line_of_posts();
    let camera = camera([-14.0, 9.0, 34.0], [40.0, 5.0, 0.0]);
    renderer
        .set_streaming(settings(128.0, 0.0, 32.0, 16))
        .unwrap();
    renderer.set_view_point(camera.position);
    let problems = renderer.sync(&world, Some(&heights));
    assert!(
        problems
            .iter()
            .all(|problem| !problem.contains("not drawn")),
        "the cable is not a broken line: {problems:?}"
    );
    let far = renderer
        .render_view_over(&request(camera), &CameraView::from(camera), Some(&heights))
        .unwrap();
    assert!(far.problems.is_empty(), "{:?}", far.problems);
    still("cable-far.png", &far);
    let streaming = far.stats.streaming;
    assert_eq!(
        (streaming.entities, streaming.entities_left_out),
        (2, 3),
        "the pole and the crossbar within the radius, kept; the far pole, its crossbar and \
         the cable left out"
    );
    // The oracle: the same world without the far post, its pole and the cable.
    let (near, near_heights) = line_of_posts_without_the_far_end();
    let oracle = take(
        &mut renderer,
        &near,
        &near_heights,
        camera,
        "cable-oracle.png",
    );
    assert_eq!(far.rgba, oracle.rgba, "the cable is not drawn at all");

    // Every post within the radius: the cable is drawn.
    renderer
        .set_streaming(settings(400.0, 0.0, 32.0, 16))
        .unwrap();
    let near_all = take(&mut renderer, &world, &heights, camera, "cable-near.png");
    assert_eq!(near_all.stats.streaming.entities_left_out, 0);
    assert!(
        near_all.rgba != oracle.rgba,
        "the cable is in the picture now"
    );
}

/// A flat field with two posts 300 m apart (a pole of 6 m and a crossbar each) and a red
/// cable hanging from the one's crossbar to the other's.
fn line_of_posts() -> (World, HeightField) {
    let mut world = World::new("line of posts", 11);
    let terrain = Terrain {
        size_m: 1024.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    };
    let heights = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 12.0;
    let (a, b) = (
        post(&mut world, "Post A", 0.0),
        post(&mut world, "Post B", 300.0),
    );
    world
        .add_entity(EntityDraft {
            name: "Line".into(),
            position: [0.0, 6.0, 0.0],
            components: vec![Component::Cable(Cable {
                from_entity: Some(a),
                from: [0.0, 5.8, 0.0],
                to_entity: Some(b),
                to: [0.0, 5.8, 0.0],
                sag_m: 1.2,
                radius_m: 0.06,
                color: [0.8, 0.05, 0.05],
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, heights)
}

/// [`line_of_posts`] with the first post only: what the streamed scene holds.
fn line_of_posts_without_the_far_end() -> (World, HeightField) {
    let (mut world, heights) = line_of_posts();
    for entity in world
        .entities()
        .filter(|e| e.name != "Post A" && e.name != "Pole of Post A")
        .map(|e| e.id)
        .collect::<Vec<_>>()
    {
        let _ = world.remove_entity(entity);
    }
    (world, heights)
}

/// A post at `x`: its pole and a crossbar, both entities; says the pole's id, which the
/// cable starts from or ends at.
fn post(world: &mut World, name: &str, x: f64) -> EntityId {
    let pole = world
        .add_entity(EntityDraft {
            name: format!("Pole of {name}"),
            position: [x, 0.0, 0.0],
            components: vec![Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [0.3, 6.0, 0.3],
                color: [0.35, 0.3, 0.25],
                solid: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position: [x, 5.8, 0.0],
            components: vec![Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [2.0, 0.25, 0.25],
                color: [0.35, 0.3, 0.25],
                solid: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    pole
}

/// What the resident cells hold on the GPU, by the report, against a memory budget: at most
/// the budget and the largest a cell was told to hold, for the frame's own cell that comes in
/// whatever it holds. Nothing of it is timed.
fn within_memory(report: &gamecraft_project::streaming::StreamingReport, memory: u64) -> bool {
    let largest = report
        .memory
        .as_ref()
        .map_or(0, |memory| memory.largest_cell_bytes);
    report.resident_bytes <= memory.saturating_add(largest)
}

/// A memory budget keeps what the resident cells hold on the GPU within it, counted at every
/// frame of a walk: a cell's part and the chunks it was the first to touch. A frame that
/// moves brings its own cell in whatever it holds and nothing more until cells leave, so the
/// resident set passes the budget by at most the largest a cell was told to hold; the radius
/// in force is chosen again at every view, and grows with the budget.
#[test]
fn a_memory_budget_keeps_the_resident_bytes_within_it_as_the_view_moves() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let (size, spacing) = (512.0, 8);
    let (world, heights) = yard(size, spacing, |_, _| true);
    let (cap, band, cell) = (256.0, 32.0, 32.0);
    let mut widest = Vec::new();
    for memory in [1_u64 << 20, 16_u64 << 20, 1_u64 << 30] {
        renderer
            .set_streaming(StreamingSettings {
                memory_bytes: Some(memory),
                frustum_far_m: None,
                radius_m: cap,
                band_m: band,
                cells_per_frame: 256,
                budget_bytes: DEFAULT_BUDGET_BYTES,
                cell_m: cell,
            })
            .unwrap();
        let mut time_s = 0.0;
        let (mut frames, mut over, mut radius) = (0_usize, 0_usize, 0.0_f64);
        for step in 0..6 {
            let eye = [
                -200.0 + 80.0 * f64::from(step),
                60.0,
                -120.0 + 48.0 * f64::from(step),
            ];
            let camera = camera(eye, [eye[0] + 30.0, 0.0, eye[2] + 60.0]);
            let view = CameraView::from(camera);
            // As the window does: the streamer stands at the first eye before the first sync,
            // so the whole world is never built in parts.
            if step == 0 {
                renderer.set_view_point(eye);
            }
            for frame in 0..8 {
                let problems = renderer.sync(&world, Some(&heights));
                assert!(problems.is_empty(), "{problems:?}");
                let report = renderer.streaming().unwrap();
                assert!(
                    within_memory(&report, memory),
                    "memory {memory}, step {step}, frame {frame}: {} resident cells hold \
                     {} bytes, the largest a cell was told to hold {}",
                    report.resident.len(),
                    report.resident_bytes,
                    report.memory.as_ref().map_or(0, |m| m.largest_cell_bytes),
                );
                assert!(
                    (cell..=cap).contains(&report.radius_m),
                    "memory {memory}: the radius in force is {}",
                    report.radius_m
                );
                assert_eq!(
                    report.memory.as_ref().map(|m| m.fits),
                    Some(
                        report
                            .memory
                            .as_ref()
                            .is_some_and(|m| m.round_bytes <= memory)
                    )
                );
                over += usize::from(report.resident_bytes > memory);
                radius = radius.max(report.radius_m);
                renderer.advance_view(&view, time_s).unwrap();
                time_s += 0.05;
                frames += 1;
            }
        }
        println!(
            "memory {memory} bytes: radius up to {radius} m, over the budget in {over} of \
             {frames} frames"
        );
        assert!(
            over * 4 <= frames,
            "memory {memory}: over the budget in {over} of {frames} frames"
        );
        widest.push(radius);
    }
    assert_eq!(
        widest[0], cell,
        "a budget of one chunk's round keeps one cell"
    );
    assert!(
        widest[0] < widest[1] && widest[1] < widest[2] && widest[2] == cap,
        "the radius grows with the budget and never passes the cap: {widest:?}"
    );
}

/// The radius in force is chosen from the budget at the view. A budget that holds no round
/// leaves one cell in force, and within it the view's own cell, which comes in whatever it
/// holds, with as many more as fit; a budget that holds every round makes the cap in force,
/// every cell resident and nothing left out, as without a budget.
#[test]
fn the_radius_in_force_is_one_cell_or_the_cap_as_the_budget_has_room() {
    let (size, spacing) = (512.0, 8);
    let (world, heights) = yard(size, spacing, |_, _| true);
    // The cap reaches past the terrain's far corner from the eye.
    let (cap, band, cell) = (512.0, 32.0, 32.0);
    let eye = [-8.0, 60.0, 12.0];
    let camera = camera(eye, [eye[0] + 30.0, 0.0, eye[2] + 60.0]);
    let view = CameraView::from(camera);
    let own = Cell::of(eye[0], eye[2], cell);
    let mut held = Vec::new();
    for memory in [1_u64, 1 << 20, 1_u64 << 30] {
        let Some(mut renderer) = renderer() else {
            return;
        };
        renderer
            .set_streaming(StreamingSettings {
                memory_bytes: Some(memory),
                frustum_far_m: None,
                radius_m: cap,
                band_m: band,
                cells_per_frame: 4_096,
                budget_bytes: gamecraft_project::streaming::MAX_BUDGET_BYTES,
                cell_m: cell,
            })
            .unwrap();
        renderer.set_view_point(eye);
        let mut time_s = 0.0;
        for _ in 0..3 {
            let problems = renderer.sync(&world, Some(&heights));
            assert!(problems.is_empty(), "{problems:?}");
            renderer.advance_view(&view, time_s).unwrap();
            time_s += 0.05;
        }
        let problems = renderer.sync(&world, Some(&heights));
        assert!(problems.is_empty(), "{problems:?}");
        let report = renderer.streaming().unwrap();
        let memory_report = report.memory.unwrap();
        println!(
            "memory {memory}: radius {}, {} resident cells, {} bytes on the GPU, a round of \
             {} cells and {} bytes, the largest a cell was told to hold {}",
            report.radius_m,
            report.resident.len(),
            report.resident_bytes,
            memory_report.round_cells,
            memory_report.round_bytes,
            memory_report.largest_cell_bytes,
        );
        assert!(within_memory(&report, memory));
        assert_eq!(memory_report.bytes, memory);
        assert!(memory_report.known_cells >= report.resident.len());
        assert!(report.resident.contains(&own), "the view's own cell");
        held.push((
            report.radius_m,
            report.resident_bytes,
            report.resident.len(),
        ));
        if memory == 1 << 30 {
            assert!(memory_report.fits, "{memory_report:?}");
            assert_eq!(report.radius_m, cap, "the cap is in force");
            assert_eq!(
                report.resident.len(),
                within(cap, cell, eye[0], eye[2]).len(),
                "every cell within the cap is resident"
            );
            assert_eq!(
                (report.entities, report.entities_left_out),
                (world.entity_count(), 0),
                "nothing is left out"
            );
            assert!(report.pending.is_empty());
        } else {
            // A cell is told to hold a third of a megabyte (its cubes and the chunk it was
            // the first to touch): no round of even one cell fits, the radius in force is one
            // cell, and within it the own cell and as many more as fit come in.
            assert_eq!(report.radius_m, cell, "no round fits: one cell");
            assert!(!memory_report.fits, "{memory_report:?}");
            assert!(memory_report.round_bytes > memory);
            assert!(report.resident.len() < within(cell, cell, eye[0], eye[2]).len());
            if memory == 1 {
                assert_eq!(
                    report.resident,
                    vec![own],
                    "only the view's own cell, whatever it holds"
                );
                assert!(
                    report.resident_bytes > memory,
                    "the own cell comes in over the budget"
                );
            } else {
                assert!(report.resident.len() > 1, "room for more than the own cell");
                assert!(report.resident_bytes <= memory);
                assert!(
                    report.resident_bytes + memory_report.largest_cell_bytes > memory,
                    "the next cell would not fit: {} + {}",
                    report.resident_bytes,
                    memory_report.largest_cell_bytes
                );
            }
            assert!(report.entities < world.entity_count());
        }
    }
    assert!(
        held[0].0 == cell
            && held[0].0 == held[1].0
            && held[1].0 < held[2].0
            && held[0].1 < held[1].1
            && held[1].1 < held[2].1,
        "the radius and what it holds grow with the budget: {held:?}"
    );
}

/// With `frustum_far_m` the renderer says where its camera looks by itself, and a picture
/// holds the cells its frustum meets beyond the radius, ahead of the camera and not behind
/// it: more of the yard is drawn than the round alone holds, the cubes far ahead with it.
#[test]
fn a_picture_holds_the_cells_its_cameras_frustum_meets() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let (world, heights) = yard(512.0, 16, |_, _| true);
    // Low over the west of the yard, looking east along +x.
    let camera = camera([-180.0, 6.0, 8.0], [0.0, 2.0, 8.0]);
    renderer
        .set_streaming(settings(48.0, 0.0, 32.0, 4))
        .unwrap();
    let round = take(&mut renderer, &world, &heights, camera, "frustum-round.png");
    let round_cells: BTreeSet<Cell> = renderer.streaming().unwrap().resident.into_iter().collect();
    assert_eq!(round_cells, within(48.0, 32.0, -180.0, 8.0));
    assert_eq!(renderer.streaming().unwrap().frustum, None);

    renderer
        .set_streaming(StreamingSettings {
            frustum_far_m: Some(400.0),
            ..settings(48.0, 0.0, 32.0, 4)
        })
        .unwrap();
    let ahead = take(&mut renderer, &world, &heights, camera, "frustum-ahead.png");
    let report = renderer.streaming().unwrap();
    let frustum = report.frustum.unwrap();
    let heading = frustum.heading.unwrap();
    assert!(
        (heading[0] - 1.0).abs() < 1e-9 && heading[1].abs() < 1e-9,
        "{heading:?}"
    );
    // 90 degrees up and down in a picture of 16 by 9: 2 atan(16 / 9) = 121 degrees across,
    // a little wider on the ground for the camera's pitch.
    let half = frustum.half_deg.unwrap();
    assert!((60.6..62.0).contains(&half), "{half}");
    let resident: BTreeSet<Cell> = report.resident.iter().copied().collect();
    assert!(
        round_cells.iter().all(|c| resident.contains(c)),
        "the round is the floor"
    );
    assert_eq!(frustum.resident_beyond, resident.len() - round_cells.len());
    assert!(frustum.resident_beyond > 0);
    // 180 m ahead: resident; the cell 108 m behind: not.
    assert!(resident.contains(&Cell::of(0.0, 8.0, 32.0)));
    assert!(resident.contains(&Cell::of(200.0, 8.0, 32.0)));
    assert!(!resident.contains(&Cell::of(-300.0, 8.0, 32.0)));
    // Nothing resident lies wholly behind the eye beyond the round, nor beyond the far
    // distance.
    for cell in &resident {
        let behind = f64::from(cell.x + 1) * 32.0 <= -180.0;
        assert!(!behind || round_cells.contains(cell), "{cell}");
        assert!(f64::from(cell.x) * 32.0 - -180.0 <= 400.0, "{cell}");
    }
    assert!(
        ahead.stats.streaming.entities > round.stats.streaming.entities,
        "{} cubes with the frustum, {} in the round",
        ahead.stats.streaming.entities,
        round.stats.streaming.entities
    );
    assert!(ahead.stats.streaming.entities_left_out > 0, "those behind");
    assert_ne!(ahead.rgba, round.rgba, "the cubes ahead are in the picture");

    // About face: what was ahead leaves and what is ahead now comes.
    let back = camera_back();
    take(
        &mut renderer,
        &world,
        &heights,
        back,
        "frustum-about-face.png",
    );
    let resident: BTreeSet<Cell> = renderer.streaming().unwrap().resident.into_iter().collect();
    assert!(!resident.contains(&Cell::of(0.0, 8.0, 32.0)));
    assert!(resident.contains(&Cell::of(-300.0, 8.0, 32.0)));
}

/// The camera of the frustum's picture, turned round.
fn camera_back() -> Camera {
    camera([-180.0, 6.0, 8.0], [-360.0, 2.0, 8.0])
}

/// How many pixels of two pictures differ by more than two levels in a channel.
fn differing(a: &Picture, b: &Picture) -> usize {
    a.rgba
        .iter()
        .zip(&b.rgba)
        .filter(|(a, b)| a.abs_diff(**b) > 2)
        .count()
}

/// The camera of a picture from `height` above `(x, z)`, pitched `deg` down towards +x, with
/// 60 degrees up its picture.
fn steep_camera(x: f64, height: f64, z: f64, deg: f64) -> Camera {
    let along = height * deg.to_radians().cos() / deg.to_radians().sin();
    Camera {
        position: [x, height, z],
        target: [x + along, 0.0, z],
        fov_y_deg: 60.0,
    }
}

/// A picture from high above, of a camera pitched 75 degrees down: the picture lands on the
/// ground round, behind and ahead of the point under the camera, and with `frustum_far_m` the
/// cells that footprint covers are resident, so the cubes across the picture are drawn. The
/// round of 48 m alone holds the cubes near the point under the camera, and most of the
/// picture is bare ground; with the footprint the picture is the whole build's, save for the
/// tops of the cubes that stand just beyond the footprint's far edge. A camera straight down,
/// which had no wedge, holds a rectangle round the point under it. The report says the form
/// and the footprint's corners.
#[test]
fn a_picture_from_high_above_holds_the_cells_its_picture_lands_on() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let (world, heights) = yard_of(512.0, 24, 6.0, |_, _| true);
    let steep = steep_camera(-180.0, 150.0, 8.0, 75.0);
    renderer
        .set_streaming(settings(48.0, 0.0, 32.0, 4))
        .unwrap();
    let round = take(
        &mut renderer,
        &world,
        &heights,
        steep,
        "frustum-down-round.png",
    );
    let round_cells: BTreeSet<Cell> = renderer.streaming().unwrap().resident.into_iter().collect();
    assert_eq!(round_cells, within(48.0, 32.0, -180.0, 8.0));
    assert_eq!(renderer.streaming().unwrap().frustum, None);

    renderer
        .set_streaming(StreamingSettings {
            frustum_far_m: Some(400.0),
            ..settings(48.0, 0.0, 32.0, 4)
        })
        .unwrap();
    let down = take(
        &mut renderer,
        &world,
        &heights,
        steep,
        "frustum-down-footprint.png",
    );
    let report = renderer.streaming().unwrap();
    let frustum = report.frustum.unwrap();
    assert_eq!(frustum.form, Some("footprint"));
    assert_eq!(frustum.half_deg, None);
    // 150 m up, 75 degrees down, 60 up and about 92 across the picture: the top row lands
    // 150 m ahead of the point under the camera, the bottom row 40 m behind it.
    let footprint = frustum.footprint.unwrap();
    assert!(footprint.len() >= 4, "{footprint:?}");
    assert!(
        footprint.iter().any(|c| (c[0] - -30.0).abs() < 1.0),
        "a corner 150 m ahead: {footprint:?}"
    );
    assert!(
        footprint.iter().any(|c| (c[0] - -220.0).abs() < 1.0),
        "a corner 40 m behind: {footprint:?}"
    );
    let resident: BTreeSet<Cell> = report.resident.iter().copied().collect();
    assert!(
        round_cells.iter().all(|c| resident.contains(c)),
        "the round is the floor"
    );
    assert_eq!(frustum.resident_beyond, resident.len() - round_cells.len());
    assert!(frustum.resident_beyond > 20);
    // Ahead of the point under the camera and to its sides, where the picture lands:
    // resident. Far ahead, far to the sides and far behind: not.
    for at in [
        [-60.0, 8.0],
        [-120.0, 150.0],
        [-120.0, -130.0],
        [-200.0, 60.0],
        [-40.0, 8.0],
    ] {
        assert!(
            resident.contains(&Cell::of(at[0], at[1], 32.0)),
            "{at:?} in the picture's ground"
        );
    }
    for not in [
        [60.0, 8.0],
        [-180.0, 300.0],
        [-180.0, -300.0],
        [-300.0, 8.0],
        [150.0, 150.0],
    ] {
        assert!(
            !resident.contains(&Cell::of(not[0], not[1], 32.0)),
            "{not:?}"
        );
    }
    for cell in &resident {
        let dx = (f64::from(cell.x) * 32.0 - -180.0)
            .max(-180.0 - f64::from(cell.x + 1) * 32.0)
            .max(0.0);
        let dz = (f64::from(cell.z) * 32.0 - 8.0)
            .max(8.0 - f64::from(cell.z + 1) * 32.0)
            .max(0.0);
        assert!(
            (dx * dx + dz * dz).sqrt() <= 400.0,
            "{cell}: within the far distance"
        );
    }
    assert!(
        down.stats.streaming.entities > round.stats.streaming.entities,
        "{} cubes with the footprint, {} in the round",
        down.stats.streaming.entities,
        round.stats.streaming.entities
    );
    assert!(down.stats.streaming.entities_left_out > 0, "those beyond");

    // Against the whole build: the round alone leaves most of the cubes of the picture out,
    // the footprint leaves only the tops out that stand just beyond its far edge.
    renderer.stop_streaming();
    let whole = take(
        &mut renderer,
        &world,
        &heights,
        steep,
        "frustum-down-whole.png",
    );
    let bare = differing(&round, &whole);
    let edge = differing(&down, &whole);
    assert!(
        bare > 500,
        "{bare} pixels differ between the round alone and the whole build"
    );
    assert!(
        edge * 10 < bare,
        "{edge} pixels differ with the footprint, {bare} with the round alone"
    );

    // Straight down from 300 m over the yard's centre, 90 up the picture: a look that had no
    // wedge holds the rectangle of its picture, 535 m to each side and 300 m before and behind
    // the point under the camera, cut at the far distance of 400 m on the ground.
    let camera = camera([0.0, 300.0, 0.0], [0.0, 0.0, 0.001]);
    renderer
        .set_streaming(StreamingSettings {
            frustum_far_m: Some(400.0),
            ..settings(48.0, 0.0, 32.0, 4)
        })
        .unwrap();
    take(
        &mut renderer,
        &world,
        &heights,
        camera,
        "frustum-straight-down.png",
    );
    let report = renderer.streaming().unwrap();
    let frustum = report.frustum.unwrap();
    assert_eq!(frustum.form, Some("footprint"));
    assert_eq!(frustum.heading, None);
    assert!(frustum.footprint.unwrap().len() >= 4);
    let resident: BTreeSet<Cell> = report.resident.iter().copied().collect();
    for at in [
        [200.0, 0.0],
        [0.0, 200.0],
        [-200.0, -200.0],
        [0.0, 0.0],
        [380.0, 0.0],
    ] {
        assert!(resident.contains(&Cell::of(at[0], at[1], 32.0)), "{at:?}");
    }
    for not in [
        [600.0, 0.0],
        [0.0, 600.0],
        [500.0, 500.0],
        [480.0, 0.0],
        [0.0, 400.0],
    ] {
        assert!(
            !resident.contains(&Cell::of(not[0], not[1], 32.0)),
            "{not:?}"
        );
    }
}

/// What the last build kept and left out, as a picture and the report say it: the entities
/// of the view, and the rest.
fn kept_counts(picture: &Picture, renderer: &WorldRenderer) -> [usize; 4] {
    let stats = picture.stats.streaming;
    let report = renderer.streaming().unwrap();
    [
        stats.entities,
        stats.entities_left_out,
        report.entities,
        report.entities_left_out,
    ]
}

/// A whole build of the parts says what the view keeps, as the build before did. The parts
/// are built whole when the rule is set again and when a standing entity changed; the count
/// is the view's, which the parts do not change.
///
/// Regression test (2026-12-16): the count read 0 after every whole build of the parts, until
/// the cells changed. Free the parts cleared all the counts, the entities' with the chunks',
/// and nothing counted the entities again: only a change of cells does.
#[test]
fn a_whole_build_of_the_parts_keeps_saying_what_the_view_keeps() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let (size, spacing) = (256.0, 16);
    let (mut world, heights) = yard(size, spacing, |_, _| true);
    // From the south-west, high: the yard's far half is beyond the radius.
    let camera = camera([-120.0, 18.0, -70.0], [0.0, 0.0, 0.0]);
    let (radius, cell) = (64.0, 32.0);
    let rule = settings(radius, 0.0, cell, 4);
    renderer.set_streaming(rule).unwrap();
    let first = take(&mut renderer, &world, &heights, camera, "count-first.png");
    // The oracle, by the test's own arithmetic: the cubes that stand in the resident cells.
    let resident = within(radius, cell, camera.position[0], camera.position[2]);
    let keeps = in_cells(&resident, cell, size, spacing);
    let count = (size / spacing as f64) as usize;
    let kept = (0..count)
        .flat_map(|i| (0..count).map(move |j| (i, j)))
        .filter(|(i, j)| keeps(*i, *j))
        .count();
    let total = world.entity_count();
    assert!(kept > 0 && kept < total, "{kept} of {total} cubes kept");
    let counts = [kept, total - kept, kept, total - kept];
    assert_eq!(kept_counts(&first, &renderer), counts);

    // The same rule again: the parts are built whole, and the count says the same.
    renderer.set_streaming(rule).unwrap();
    let again = take(&mut renderer, &world, &heights, camera, "count-again.png");
    assert_eq!(
        kept_counts(&again, &renderer),
        counts,
        "the rule set again: the parts were built whole"
    );
    assert_eq!(again.rgba, first.rgba, "the same picture");

    // A standing entity changed: the parts are built whole again. The cubes take a colour of
    // their own, so the picture says the edit was drawn.
    let cubes: Vec<EntityId> = world
        .entities()
        .filter(|e| e.shape().is_some())
        .map(|e| e.id)
        .collect();
    for id in cubes {
        world.entity_mut(id).unwrap().shape_mut().unwrap().color = [1.0, 0.0, 1.0];
    }
    let edited = take(&mut renderer, &world, &heights, camera, "count-edited.png");
    assert_eq!(
        kept_counts(&edited, &renderer),
        counts,
        "a standing entity changed: the parts were built whole"
    );
    assert_ne!(edited.rgba, again.rgba, "the cubes' new colour is drawn");
}
