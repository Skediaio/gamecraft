//! Streaming cells near the viewer (`docs/design/streaming.md`) in the renderer: the picture
//! of a small project is the same with cells streamed and not; a picture keeps the cells round
//! its eye and leaves the rest out, exactly as a world holding only those entities draws; a
//! live frame brings cells in by its budget, along a camera path, with the resident set of the
//! closed form; and a picture finds the cells round an eye that was not said before the sync.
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
use gamecraft_render::{
    Camera, CameraView, Picture, PictureRequest, StreamingSettings, WorldRenderer, encode_png,
    headless_gpu,
};
use gamecraft_world::{
    Character, Component, EntityDraft, HeightField, Light, Shape, ShapeKind, Terrain,
    TerrainSource, World, entity_walks,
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
                        size: [2.0; 3],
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
        cell_m,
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
            radius_m: radius,
            band_m: band,
            cells_per_frame: budget,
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
