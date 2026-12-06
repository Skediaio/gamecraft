//! A measurement, not a gate: a generated town of about 300 000 static shapes, seen from a
//! fixed camera that looks over it. Prints how many items the renderer holds, what the far
//! levels drew, the draw calls of a frame per pass and the calls issued, and the CPU time of a
//! frame:
//! `WorldRenderer::draw` (the renderer's culling, planning and recording) and the finishing
//! and submission of the frame's command buffer. It also prints the memory the device's
//! allocator holds before the sync, after it and after the frames: everything, and the buffers
//! of meshes, which without a terrain are the far levels' merged meshes (a block's are made the
//! first frame it takes over, not at the sync). Last, the window's path again with the cooked
//! far levels of a folder the host keeps them in: cold (every level merged and kept), then warm
//! (every level loaded), with what became of them. Run it in release:
//!
//! `cargo test --release -p gamecraft-render --test far_cells_bench -- --ignored --nocapture`
//!
//! `GAMECRAFT_BENCH_SHAPES` sets the number of shapes (about 300 000 unless). Skips with one
//! printed line when no GPU adapter exists (a software one will do).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{
    Camera, FarLevelFiles, PictureRequest, Quality, WorldRenderer, headless_gpu,
};
use gamecraft_world::{Component, EntityDraft, Shape, ShapeKind, World};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Instant;

/// Shapes of the town unless `GAMECRAFT_BENCH_SHAPES` says: 548 by 548, 8 m apart, over 4.4 km.
const DEFAULT_SHAPES: usize = 548 * 548;
/// Metres between two shapes.
const SPACING_M: f64 = 8.0;
/// Frames timed after the warm-up.
const FRAMES: u32 = 20;
/// Live frames after a sync that draw nothing new, to time a frame with nothing to merge.
const QUIET_FRAMES: usize = 5;
/// The camera: over one corner, looking at the town's middle.
const CAMERA: Camera = Camera {
    position: [-200.0, 300.0, -200.0],
    target: [2200.0, 0.0, 2200.0],
    fov_y_deg: 60.0,
};

static SERIAL: Mutex<()> = Mutex::new(());

/// A folder of cooked far levels as a host keeps it: a file per level, by its name.
struct Folder(std::path::PathBuf);

impl FarLevelFiles for Folder {
    fn load(&mut self, name: &str) -> Option<Vec<u8>> {
        std::fs::read(self.0.join(name)).ok()
    }

    fn store(&mut self, name: &str, bytes: &[u8]) {
        std::fs::create_dir_all(&self.0).unwrap();
        std::fs::write(self.0.join(name), bytes).unwrap();
    }

    fn writable(&self) -> bool {
        true
    }
}

fn gpu() -> Option<(MutexGuard<'static, ()>, wgpu::Device, wgpu::Queue)> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some((guard, device.clone(), queue.clone())),
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping the bench: {e}");
            None
        }
    }
}

/// The memory the device's allocator holds: everything it allocated, and its buffers of
/// meshes (the renderer names them `vertices` and `indices`; without a terrain they are the
/// unit meshes and the far levels' merged meshes). `None` where the backend gives no report.
fn gpu_memory(device: &wgpu::Device) -> Option<(u64, u64)> {
    let report = device.generate_allocator_report()?;
    let meshes = report
        .allocations
        .iter()
        .filter(|a| a.name == "vertices" || a.name == "indices")
        .map(|a| a.size)
        .sum();
    Some((report.total_allocated_bytes, meshes))
}

/// A town of `n` boxes on a square grid, `SPACING_M` apart: 4 by 4 m, 3 to 18 m high and
/// one of seven colours, both from a fixed sequence (every cell of 128 m shows all seven).
fn town(n: usize) -> World {
    let mut world = World::new("bench town", 1);
    let colours: [[f32; 3]; 7] = [
        [0.78, 0.74, 0.68],
        [0.62, 0.58, 0.54],
        [0.55, 0.33, 0.26],
        [0.82, 0.80, 0.78],
        [0.48, 0.50, 0.52],
        [0.70, 0.62, 0.48],
        [0.40, 0.44, 0.50],
    ];
    let side = (n as f64).sqrt().round() as usize;
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    for i in 0..n {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let storeys = 1 + (seed >> 40) % 5;
        world
            .add_entity(EntityDraft {
                position: [
                    (i % side) as f64 * SPACING_M,
                    0.0,
                    (i / side) as f64 * SPACING_M,
                ],
                components: vec![Component::Shape(Shape {
                    visible: true,
                    kind: ShapeKind::Box,
                    size: [4.0, 3.2 * storeys as f64, 4.0],
                    color: colours[i % colours.len()],
                    solid: true,
                    ..Shape::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    world
}

#[test]
#[ignore = "a measurement: run it in release with --ignored --nocapture"]
fn a_town_of_300k_shapes_seen_from_a_corner() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let n = std::env::var("GAMECRAFT_BENCH_SHAPES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(DEFAULT_SHAPES);
    let world = town(n);
    let mut r = WorldRenderer::new(device.clone(), queue.clone());
    r.set_quality(Quality::High);
    r.resize(1280, 720);
    let target = device
        .create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 1280,
                height: 720,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&Default::default());
    let memory = |what: &str| match gpu_memory(&device) {
        Some((all, meshes)) => {
            println!("memory {what}: {all} bytes allocated, {meshes} of them meshes")
        }
        None => println!("memory {what}: this backend gives no allocator report"),
    };
    memory("before the sync");
    let t = Instant::now();
    let problems = r.sync(&world, None);
    let sync_ms = t.elapsed().as_secs_f64() * 1e3;
    println!(
        "sync of {n} shapes: {sync_ms:.0} ms, {} far levels built, {} items, {} problems",
        r.hlod_builds(),
        r.item_count(),
        problems.len()
    );
    memory("after the sync");
    let p = r
        .render(&PictureRequest {
            width: 320,
            height: 180,
            camera: CAMERA,
            time_s: 36000.0,
            exposure: None,
            shadow_filter: None,
        })
        .unwrap();
    println!(
        "picture from the corner: hlod {:?}, instances {}, draws {} in all passes, forward \
         triangles {}",
        p.stats.hlod, p.stats.instances, p.stats.draws, p.stats.forward_triangles
    );
    let frame = |r: &mut WorldRenderer| -> (f64, f64) {
        let mut encoder = device.create_command_encoder(&Default::default());
        let t = Instant::now();
        r.draw(&CAMERA, 0.0, &target, &mut encoder).unwrap();
        let draw_ms = t.elapsed().as_secs_f64() * 1e3;
        let t = Instant::now();
        let buffer = encoder.finish();
        queue.submit([buffer]);
        let submit_ms = t.elapsed().as_secs_f64() * 1e3;
        (draw_ms, submit_ms)
    };
    for _ in 0..3 {
        frame(&mut r);
    }
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let mut draw = 0.0;
    let mut submit = 0.0;
    let t = Instant::now();
    for _ in 0..FRAMES {
        let (d, s) = frame(&mut r);
        draw += d;
        submit += s;
    }
    let wall = t.elapsed().as_secs_f64() * 1e3 / f64::from(FRAMES);
    let live = r.frame_stats();
    println!(
        "live frame at high quality, 1280 by 720: draw {:.2} ms, finish and submit {:.2} ms, \
         wall {:.2} ms; instances {}, forward triangles {}; draws per pass {:?}; calls per \
         pass {:?}",
        draw / f64::from(FRAMES),
        submit / f64::from(FRAMES),
        wall,
        live.instances,
        live.forward_triangles,
        r.frame_pass_draws(),
        r.frame_pass_calls(),
    );
    memory("after the frames");
    println!(
        "BENCH {n} shapes: {} items, {} far levels, {} draws per frame ({:.2} ms CPU per \
         frame, high, 1280 by 720)",
        r.item_count(),
        r.hlod_builds(),
        r.frame_pass_draws().iter().map(|(_, n)| n).sum::<u32>(),
        (draw + submit) / f64::from(FRAMES),
    );
    // The first renderer goes before the second is measured: with its gigabyte still
    // allocated, llvmpipe's sync is half as fast again.
    drop(r);
    // The window's path after a load: no picture first, so the blocks beyond the horizon
    // are merged in live frames, a frame's worth of vertices at a time, their cells' merged
    // meshes drawing meanwhile. Drawn into 64 by 36, from over the corner and nearly straight
    // down (the blocks beyond 2 km take over by their distance from the eye, whatever the view
    // holds): the merging is in the CPU time of the draw, which does not depend on the view,
    // and a short reach keeps llvmpipe's shadows small.
    let overhead = Camera {
        position: [-200.0, 300.0, -200.0],
        target: [-200.0, 0.0, -150.0],
        fov_y_deg: 60.0,
    };
    let mut r = WorldRenderer::new(device.clone(), queue.clone());
    r.set_quality(Quality::High);
    r.resize(64, 36);
    let t = Instant::now();
    let problems = r.sync(&world, None);
    let sync_ms = t.elapsed().as_secs_f64() * 1e3;
    println!(
        "a second renderer's sync: {sync_ms:.0} ms, {} blocks merged, {} items, {} problems",
        r.horizon_merged(),
        r.item_count(),
        problems.len()
    );
    memory("after a sync, before any frame");
    let small = device
        .create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 64,
                height: 36,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&Default::default());
    let mut draws = Vec::new();
    let mut merged = Vec::new();
    let mut quiet = 0;
    while quiet < QUIET_FRAMES && draws.len() < 600 {
        let mut encoder = device.create_command_encoder(&Default::default());
        let t = Instant::now();
        r.draw(&overhead, 0.0, &small, &mut encoder).unwrap();
        draws.push(t.elapsed().as_secs_f64() * 1e3);
        queue.submit([encoder.finish()]);
        let now = r.horizon_merged();
        quiet = if merged.last() == Some(&now) {
            quiet + 1
        } else {
            0
        };
        merged.push(now);
    }
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let last = merged.len().saturating_sub(QUIET_FRAMES);
    let mut worst = (0.0_f64, 0_usize);
    for (i, &draw_ms) in draws.iter().enumerate() {
        if draw_ms > worst.0 {
            worst = (draw_ms, i + 1);
        }
    }
    let settled = &draws[last..];
    let settled_ms = settled.iter().sum::<f64>() / settled.len() as f64;
    println!(
        "live frames after that sync, from over the corner, 64 by 36: {last} blocks merged; the first frame merged \
         {} and drew in {:.1} ms, the slowest frame ({}) in {:.1} ms; a frame with nothing to \
         merge draws in {settled_ms:.1} ms",
        merged[0], draws[0], worst.1, worst.0
    );
    memory("after the live frames");
    drop(r);
    // The window's path with the cooked far levels of a folder: cold (every level merged and
    // kept there), then warm (every level loaded from it). Each is a new renderer and a new
    // sync, as the next open of the project is.
    let cache =
        std::env::temp_dir().join(format!("gamecraft-far-cells-bench-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache);
    for kept in ["cold", "warm"] {
        let mut r = WorldRenderer::new(device.clone(), queue.clone());
        r.set_quality(Quality::High);
        r.resize(64, 36);
        r.set_far_level_cache(Some(Box::new(Folder(cache.clone()))));
        let t = Instant::now();
        let problems = r.sync(&world, None);
        let sync_ms = t.elapsed().as_secs_f64() * 1e3;
        println!(
            "the cooked far levels, {kept}: the sync of {n} shapes took {sync_ms:.0} ms, {} problems, \
             {} ({:.1} MB on disk)",
            problems.len(),
            r.far_level_cache_stats().line(),
            bytes_of(&cache) as f64 / 1e6
        );
        let mut encoder = device.create_command_encoder(&Default::default());
        let t = Instant::now();
        r.draw(&overhead, 0.0, &small, &mut encoder).unwrap();
        let first_ms = t.elapsed().as_secs_f64() * 1e3;
        queue.submit([encoder.finish()]);
        let mut quiet = 0;
        let mut frames = 1;
        while quiet < QUIET_FRAMES && frames < 600 {
            let mut encoder = device.create_command_encoder(&Default::default());
            let t = Instant::now();
            r.draw(&overhead, 0.0, &small, &mut encoder).unwrap();
            let draw_ms = t.elapsed().as_secs_f64() * 1e3;
            queue.submit([encoder.finish()]);
            frames += 1;
            // A frame with nothing to merge or load draws like the one before it.
            quiet = if draw_ms < 30.0 { quiet + 1 } else { 0 };
        }
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        println!(
            "the cooked far levels, {kept}: the first frame drew in {first_ms:.1} ms; \
             {} blocks made; {frames} frames until five quick ones in a row; {}",
            r.horizon_merged(),
            r.far_level_cache_stats().line()
        );
        memory(&format!("after the {kept} frames"));
    }
    let _ = std::fs::remove_dir_all(&cache);
}

/// The bytes of the files of a folder, together.
fn bytes_of(dir: &std::path::Path) -> u64 {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|e| e.metadata().ok())
                .map(|m| m.len())
                .sum()
        })
        .unwrap_or(0)
}
