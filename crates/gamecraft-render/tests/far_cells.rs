//! Far cells as the renderer draws them, on the numbers it reports: a far cell is one item
//! whatever colours it shows; a near cell draws no instance of its far level, in a picture and
//! in a live frame; a live frame shows a cell's merged meshes only where the cell's own items
//! have ended, and keeps the side of that threshold it came from for a metre, as the renderer
//! keeps a level. An ignored test renders a small town from three cameras, writes the pictures
//! and prints a hash of their pixels, to compare one version of the far levels with another:
//!
//! `cargo test -p gamecraft-render --test far_cells a_small_town -- --ignored --nocapture`
//!
//! The GPU tests skip without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{
    Camera, FrameStats, HlodStats, Picture, PictureRequest, Quality, WorldRenderer, encode_png,
    headless_gpu,
};
use gamecraft_world::{Component, EntityDraft, Shape, ShapeKind, Terrain, TerrainSource, World};
use std::sync::{Mutex, MutexGuard, OnceLock};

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

fn renderer() -> Option<(MutexGuard<'static, ()>, WorldRenderer)> {
    let (guard, device, queue) = gpu()?;
    Some((guard, WorldRenderer::new(device, queue)))
}

/// A world without terrain (the ground plane is not drawn: the counts are the shapes' own).
fn world() -> World {
    World::new("far cells", 1)
}

const ONE_COLOUR: [[f32; 3]; 1] = [[0.6, 0.5, 0.4]];
const THREE_COLOURS: [[f32; 3]; 3] = [[0.6, 0.5, 0.4], [0.2, 0.7, 0.3], [0.8, 0.3, 0.2]];

/// `n` solid boxes `spacing` metres apart over a square, 4 by 4 by 3 m, coloured from
/// `colours` in turn. With a spacing of 32 m a cell of 128 m holds 16 of them: four rows of
/// four, so with three colours every cell shows all three.
fn boxes(n: usize, spacing: f64, colours: &[[f32; 3]]) -> World {
    let mut w = world();
    let side = (n as f64).sqrt().round() as usize;
    for i in 0..n {
        let (x, z) = ((i % side) as f64 * spacing, (i / side) as f64 * spacing);
        w.add_entity(EntityDraft {
            name: format!("Box {i}"),
            position: [x, 0.0, z],
            components: vec![Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [4.0, 3.0, 4.0],
                color: colours[i % colours.len()],
                solid: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    }
    w
}

/// A camera at `position` looking at `target`, 60 degrees.
fn view(position: [f64; 3], target: [f64; 3]) -> Camera {
    Camera {
        position,
        target,
        fov_y_deg: 60.0,
    }
}

fn picture(r: &mut WorldRenderer, camera: Camera) -> Picture {
    r.render(&PictureRequest {
        width: 320,
        height: 240,
        camera,
        time_s: 0.0,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
}

/// Triangles the view pass submits with nothing but the sky: the base every shape adds to.
fn baseline(r: &mut WorldRenderer, camera: Camera) -> u64 {
    r.sync(&world(), None);
    picture(r, camera).stats.forward_triangles
}

/// One live frame from `camera`; its counts.
fn frame(
    r: &mut WorldRenderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    target: &wgpu::TextureView,
    camera: &Camera,
) -> FrameStats {
    let mut encoder = device.create_command_encoder(&Default::default());
    r.draw(camera, 0.0, target, &mut encoder).unwrap();
    queue.submit([encoder.finish()]);
    r.frame_stats()
}

/// A texture a live frame can be drawn into, 320 by 240.
fn target(device: &wgpu::Device) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 320,
                height: 240,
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
fn a_far_cell_is_one_item_however_many_colours_it_shows() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    // 64 cells of 128 m over a kilometre, 16 boxes in each and all three colours in every cell.
    let w = boxes(1024, 32.0, &THREE_COLOURS);
    let camera = view([500.0, 500.0, 2500.0], [500.0, 0.0, 500.0]);
    let base = baseline(&mut r, camera);
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    let p = picture(&mut r, camera);
    // Every cell is far: all of its boxes are in its merged meshes, as they are for one colour.
    assert_eq!(
        p.stats.hlod,
        HlodStats {
            cells: 64,
            drawn: 64,
            triangles: 1024 * 12,
            ..HlodStats::default()
        },
        "{:?}",
        p.stats.hlod
    );
    assert_eq!(p.stats.forward_triangles, base + 1024 * 12, "{:?}", p.stats);
    // Three items for the boxes' own colours while they are near, one item per far cell, and
    // the puff's own, which the count leaves out.
    // ... and the four blocks of the horizon level (four by four cells).
    assert_eq!(r.item_count(), 3 + 64 + 4, "one item per far cell");
}

#[test]
fn a_near_cell_draws_no_instance_of_its_far_level() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let w = boxes(1024, 32.0, &ONE_COLOUR);
    // Sixty metres over the middle of a cell, looking straight down: the nine boxes around the
    // foot of the camera are in view, and every cell in view is near (the view ends inside the
    // cell), so the boxes draw themselves.
    let camera = view([64.0, 60.0, 64.0], [64.0, 0.0, 64.0]);
    assert_eq!(r.sync(&world(), None), Vec::<String>::new());
    let base = picture(&mut r, camera).stats;
    assert_eq!(base.instances, 0, "nothing but the sky: {base:?}");
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    let p = picture(&mut r, camera);
    assert_eq!(
        p.stats.hlod.drawn, 0,
        "every cell in view is near: {:?}",
        p.stats.hlod
    );
    assert_eq!(
        p.stats.instances, 9,
        "the nine boxes below the camera, and no far level: {:?}",
        p.stats
    );
    assert_eq!(
        p.stats.forward_triangles,
        base.forward_triangles + 9 * 12,
        "{:?}",
        p.stats
    );
}

#[test]
fn a_live_frame_shows_a_far_cell_only_where_its_own_items_have_ended() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut r = WorldRenderer::new(device.clone(), queue.clone());
    r.set_quality(Quality::High);
    r.resize(320, 240);
    let target = target(&device);
    // One cell: sixteen boxes in the four by four around (64, 64).
    let w = boxes(16, 32.0, &ONE_COLOUR);
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    // Looking straight down from above the cell: its merged meshes take over 300 m from the
    // cell's box, whose top is 3 m up, so 303 m is just beyond the take-over and 302.5 m just
    // inside it.
    let down = |height: f64| view([64.0, height, 64.0], [64.0, 0.0, 64.0]);
    let far = frame(&mut r, &device, &queue, &target, &down(310.0));
    let kept_far = frame(&mut r, &device, &queue, &target, &down(302.5));
    let near = frame(&mut r, &device, &queue, &target, &down(298.0));
    let kept_near = frame(&mut r, &device, &queue, &target, &down(302.5));
    let again = frame(&mut r, &device, &queue, &target, &down(304.5));
    // The sixteen boxes draw themselves in every one of these frames (their own item ends 481 m
    // from each): 192 triangles, and 192 more where the cell's merged meshes show.
    let merged = far.forward_triangles - near.forward_triangles;
    assert_eq!(merged, 16 * 12, "{far:?} {near:?}");
    assert_eq!(
        kept_far.forward_triangles, far.forward_triangles,
        "shown the frame before, and within a metre of the take-over: {kept_far:?}"
    );
    assert_eq!(
        kept_near.forward_triangles, near.forward_triangles,
        "hidden the frame before, and within a metre of the take-over: {kept_near:?}"
    );
    assert_eq!(
        again.forward_triangles, far.forward_triangles,
        "past the metre: {again:?}"
    );
    // Instances: the sixteen boxes, and the far level's one only while it shows.
    assert_eq!(
        (
            far.instances,
            kept_far.instances,
            near.instances,
            kept_near.instances,
            again.instances
        ),
        (17, 17, 16, 16, 17),
        "a near cell's far level has no instance"
    );
}

#[test]
fn beyond_the_horizon_a_block_of_cells_takes_over_from_them() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut r = WorldRenderer::new(device.clone(), queue.clone());
    r.set_quality(Quality::High);
    r.resize(320, 240);
    let target = target(&device);
    // 64 cells: four blocks of four by four cells, seen from above the middle of the town:
    // the foot of the camera is 14 m from the boxes of each of the four blocks, so all four
    // are at the same distance.
    let w = boxes(1024, 32.0, &THREE_COLOURS);
    let down = |height: f64| view([496.0, height, 496.0], [496.0, 0.0, 496.0]);
    assert_eq!(r.sync(&world(), None), Vec::<String>::new());
    let base = picture(&mut r, down(5000.0)).stats.forward_triangles;
    let live_base = frame(&mut r, &device, &queue, &target, &down(5000.0)).forward_triangles;
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    // A block's box is 3 m high: 1897 m from it, every cell's merged meshes draw, one item
    // of three parts (three colours) each; the same triangles a block's would. (The
    // statistics count an instance per part.)
    let cells = picture(&mut r, down(1900.0));
    assert_eq!(
        (cells.stats.hlod.drawn, cells.stats.instances),
        (64, 64 * 3),
        "{:?}",
        cells.stats
    );
    assert_eq!(cells.stats.forward_triangles, base + 1024 * 12);
    // A picture is settled: by the distance of the block alone, on either side of 2 km.
    for (height, instances) in [(2000.5, 192), (2002.5, 192), (2004.5, 12)] {
        let p = picture(&mut r, down(height));
        assert_eq!(
            (p.stats.hlod.drawn, p.stats.instances),
            (64, instances),
            "from {height} m: {:?}",
            p.stats
        );
        assert_eq!(p.stats.forward_triangles, base + 1024 * 12);
    }
    // A live frame keeps the side of the horizon it came from for a metre: the blocks' twelve
    // parts stay at 1999.5 m, the cells' 192 come back under 1999 m and stay to 2001 m.
    let mut live = Vec::new();
    for height in [2004.5, 2002.5, 2000.5, 2002.5, 2004.5] {
        let stats = frame(&mut r, &device, &queue, &target, &down(height));
        assert_eq!(
            stats.forward_triangles,
            live_base + 1024 * 12,
            "from {height} m"
        );
        live.push(stats.instances);
    }
    assert_eq!(live, [12, 12, 192, 192, 12], "the horizon's hysteresis");
}

// ------------------------------------------------------------------ a small town, to look at

/// A small town on flat ground: 28 by 28 blocks of nine buildings, 120 m from block to block,
/// the heights and colours from a fixed sequence, and a garden on every fifth block. About 26
/// by 26 cells.
fn town() -> World {
    let mut world = World::new("town", 1);
    world.terrain = Some(Terrain {
        size_m: 4096.0,
        cell_m: 8.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    let walls: [[f32; 3]; 6] = [
        [0.78, 0.74, 0.68],
        [0.62, 0.58, 0.54],
        [0.55, 0.33, 0.26],
        [0.82, 0.80, 0.78],
        [0.48, 0.50, 0.52],
        [0.70, 0.62, 0.48],
    ];
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = |modulus: u64| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) % modulus
    };
    let add = |world: &mut World, name: String, at: [f64; 3], size: [f64; 3], color: [f32; 3]| {
        world
            .add_entity(EntityDraft {
                name,
                position: at,
                components: vec![Component::Shape(Shape {
                    visible: true,
                    kind: ShapeKind::Box,
                    size,
                    color,
                    solid: true,
                    ..Shape::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap();
    };
    for bx in 0..28 {
        for bz in 0..28 {
            let (x0, z0) = (bx as f64 * 120.0, bz as f64 * 120.0);
            if (bx + bz) % 5 == 0 {
                add(
                    &mut world,
                    format!("Garden {bx}_{bz}"),
                    [x0 + 48.0, 0.0, z0 + 48.0],
                    [96.0, 0.3, 96.0],
                    [0.24, 0.42, 0.18],
                );
                continue;
            }
            for ix in 0..3 {
                for iz in 0..3 {
                    let storeys = 2 + next(11);
                    add(
                        &mut world,
                        format!("Building {bx}_{bz}_{ix}_{iz}"),
                        [
                            x0 + 12.0 + ix as f64 * 36.0,
                            0.0,
                            z0 + 12.0 + iz as f64 * 36.0,
                        ],
                        [24.0, storeys as f64 * 3.2, 24.0],
                        walls[next(6) as usize],
                    );
                }
            }
        }
    }
    world
}

/// FNV-1a over the pixels of a picture: what identifies it between two runs.
fn picture_hash(rgba: &[u8]) -> u64 {
    rgba.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[test]
#[ignore = "a picture to look at and a hash to compare: run with --ignored --nocapture"]
fn a_small_town_from_three_cameras() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let w = town();
    let cameras = [
        (
            "far",
            view([-1500.0, 700.0, -1500.0], [1680.0, 0.0, 1680.0]),
        ),
        ("over", view([600.0, 160.0, 600.0], [3000.0, 0.0, 2200.0])),
        ("street", view([108.0, 1.7, 12.0], [108.0, 3.0, 2000.0])),
    ];
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
    std::fs::create_dir_all(&dir).unwrap();
    for (name, camera) in cameras {
        let p = r
            .render(&PictureRequest {
                width: 640,
                height: 360,
                camera,
                time_s: 36000.0,
                exposure: None,
                shadow_filter: None,
            })
            .unwrap();
        let path = dir.join(format!("town-{name}.png"));
        std::fs::write(&path, encode_png(&p.rgba, 640, 360).unwrap()).unwrap();
        println!(
            "TOWN {name}: hash {:016x}, hlod {:?}, instances {}, draws {}, forward triangles {}, \
             problems {:?}",
            picture_hash(&p.rgba),
            p.stats.hlod,
            p.stats.instances,
            p.stats.draws,
            p.stats.forward_triangles,
            p.problems
        );
        println!("wrote {}", path.display());
    }
}
