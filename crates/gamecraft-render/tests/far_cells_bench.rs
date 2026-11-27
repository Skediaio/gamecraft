//! A measurement, not a gate: a generated town of about 300 000 static shapes, seen from a
//! fixed camera that looks over it. Prints how many items the renderer holds, what the far
//! levels drew, the draw calls of a frame per pass and the calls issued, and the CPU time of a
//! frame:
//! `WorldRenderer::draw` (the renderer's culling, planning and recording) and the finishing
//! and submission of the frame's command buffer. Run it in release:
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

use gamecraft_render::{Camera, PictureRequest, Quality, WorldRenderer, headless_gpu};
use gamecraft_world::{Component, EntityDraft, Shape, ShapeKind, World};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Instant;

/// Shapes of the town unless `GAMECRAFT_BENCH_SHAPES` says: 548 by 548, 8 m apart, over 4.4 km.
const DEFAULT_SHAPES: usize = 548 * 548;
/// Metres between two shapes.
const SPACING_M: f64 = 8.0;
/// Frames timed after the warm-up.
const FRAMES: u32 = 20;
/// The camera: over one corner, looking at the town's middle.
const CAMERA: Camera = Camera {
    position: [-200.0, 300.0, -200.0],
    target: [2200.0, 0.0, 2200.0],
    fov_y_deg: 60.0,
};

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
            println!("skipping the bench: {e}");
            None
        }
    }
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
    let t = Instant::now();
    let problems = r.sync(&world, None);
    let sync_ms = t.elapsed().as_secs_f64() * 1e3;
    println!(
        "sync of {n} shapes: {sync_ms:.0} ms, {} far levels built, {} items, {} problems",
        r.hlod_builds(),
        r.item_count(),
        problems.len()
    );
    let p = r
        .render(&PictureRequest {
            width: 320,
            height: 180,
            camera: CAMERA,
            time_s: 36000.0,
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
    println!(
        "BENCH {n} shapes: {} items, {} far levels, {} draws per frame ({:.2} ms CPU per \
         frame, high, 1280 by 720)",
        r.item_count(),
        r.hlod_builds(),
        r.frame_pass_draws().iter().map(|(_, n)| n).sum::<u32>(),
        (draw + submit) / f64::from(FRAMES),
    );
}
