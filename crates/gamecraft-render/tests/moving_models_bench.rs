//! A measurement, not a gate: a town of 13,900 entities (houses with a model, walls of a plain
//! shape) and one vehicle that drives through it, without a window. For every frame the world
//! is synced and a live frame is drawn into a texture; printed are the COUNTS (scene builds,
//! items, instance lists given, walks of the world by a sync, triangles uploaded) and where
//! the main thread's time of a frame went (the sync, the part of it that built, the posing,
//! the recording). The counts prove; the times illustrate, on whatever shares the machine.
//!
//! `cargo test -p gamecraft-render --test moving_models_bench -- --ignored --nocapture`
//!
//! `GAMECRAFT_BENCH_ENTITIES` sets the number of entities (13,900 unless) and
//! `GAMECRAFT_BENCH_FRAMES` the frames (60 unless). Skips with one printed line when no GPU
//! adapter exists (a software one will do).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

#[allow(dead_code)]
#[path = "common/glb.rs"]
mod glb;
#[path = "common/moving.rs"]
mod moving;

use gamecraft_render::{Camera, WorldRenderer, headless_gpu};
use gamecraft_world::{Component, EntityDraft, Model, Shape, ShapeKind, World, entity_walks};
use std::collections::BTreeMap;
use std::time::Instant;

/// Metres between two entities of the town.
const SPACING_M: f64 = 14.0;

fn number(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

/// `n` entities on a square grid east and south of the yard: two in three a house with a
/// model, the third a wall of a plain shape.
fn town(world: &mut World, n: usize) {
    let side = (n as f64).sqrt().ceil() as usize;
    for i in 0..n {
        let position = [
            30.0 + (i % side) as f64 * SPACING_M,
            0.0,
            30.0 + (i / side) as f64 * SPACING_M,
        ];
        let component = if i % 3 == 2 {
            Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [5.0, 2.0, 0.4],
                color: [0.6, 0.58, 0.55],
                solid: true,
                ..Shape::default()
            })
        } else {
            Component::Model(Model::of(moving::HOUSE))
        };
        world
            .add_entity(EntityDraft {
                position,
                components: vec![component],
                ..EntityDraft::default()
            })
            .unwrap();
    }
}

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len().max(1) as f64
}

fn worst(values: &[f64]) -> f64 {
    values.iter().copied().fold(0.0, f64::max)
}

#[test]
#[ignore = "a measurement: run it with --ignored --nocapture"]
fn a_vehicle_drives_through_a_town_of_13_900_entities() {
    let (device, queue) = match headless_gpu() {
        Ok(gpu) => gpu,
        Err(e) => {
            println!("skipping the bench: {e}");
            return;
        }
    };
    let n = number("GAMECRAFT_BENCH_ENTITIES", 13_900);
    let frames = number("GAMECRAFT_BENCH_FRAMES", 60);
    let mut r = WorldRenderer::new(device.clone(), queue.clone());
    moving::provide(&mut r);
    // One vehicle, then ten, then ten with nobody in them (a driver is a character that
    // moves, and a character's lists are given whole): `GAMECRAFT_BENCH_VEHICLES` says
    // another number, alone, with its drivers.
    let runs = match number("GAMECRAFT_BENCH_VEHICLES", 0) {
        0 => vec![(1, true), (10, true), (10, false)],
        vehicles => vec![(vehicles, true)],
    };
    for (vehicles, drivers) in runs {
        r.release_world();
        drive(&device, &queue, &mut r, n, frames, (vehicles, drivers));
    }
}

/// `frames` live frames of `vehicles` vehicles driving side by side through a town of `n`
/// entities, drawn by `r`: the counts and the times, printed.
fn drive(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    r: &mut WorldRenderer,
    n: usize,
    frames: usize,
    (vehicles, drivers): (usize, bool),
) {
    let mut world = moving::earth(2048.0, 16.0);
    // The yards stand 14 m apart across the way they drive.
    let base = |k: usize| [k as f64 * 10.0, k as f64 * -10.0];
    let yards: Vec<moving::Yard> = (0..vehicles)
        .map(|k| moving::yard(&mut world, base(k)))
        .collect();
    if !drivers {
        for yard in &yards {
            world.remove_entity(yard.driver).unwrap();
        }
    }
    let rest = n.saturating_sub(world.entity_count());
    town(&mut world, rest);
    let field = world.terrain.as_ref().unwrap().build().unwrap();
    let (width, height) = (640, 360);
    r.resize(width, height);
    let target = device
        .create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width,
                height,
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
    // Behind the car, as a player who follows it.
    let camera = |at: [f64; 2]| Camera {
        position: [at[0] - 6.0, 4.0, at[1] - 9.0],
        target: [at[0] + 20.0, 1.0, at[1] + 20.0],
        fov_y_deg: 60.0,
    };
    let t = Instant::now();
    let problems = r.sync(&world, Some(&field));
    println!(
        "BENCH first sync of {} entities: {:.0} ms, {} items, {} problems; build {}",
        world.entity_count(),
        t.elapsed().as_secs_f64() * 1e3,
        r.item_count(),
        problems.len(),
        r.last_build_timings().to_json(),
    );
    let frame = |r: &mut WorldRenderer, at: [f64; 2], time_s: f64| {
        let mut encoder = device.create_command_encoder(&Default::default());
        r.draw(&camera(at), time_s, &target, &mut encoder).unwrap();
        queue.submit([encoder.finish()]);
    };
    for _ in 0..3 {
        frame(r, [0.0, 0.0], 0.0);
    }
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();

    let start = (
        r.rebuild_count(),
        r.item_count(),
        r.instance_lists(),
        r.scene_triangles_uploaded(),
        r.model_moves(),
    );
    let (mut sync, mut build, mut pose, mut encode, mut whole) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut walks = 0;
    // The lists the syncs gave and the lists the frames gave; the shadow maps drawn again;
    // the parts of the pose, summed.
    let (mut lists_sync, mut lists_frame, mut maps) = (0, 0, 0);
    let (mut quiet, writes) = (0, r.instance_writes());
    let mut walks_frame = 0;
    let mut parts: BTreeMap<String, f64> = BTreeMap::new();
    for i in 1..=frames {
        // Along the diagonal into the town, 0.25 m a frame (15 m/s at 60 frames a second).
        let at = [i as f64 * 0.18, i as f64 * 0.18];
        let clock = Instant::now();
        let mut wheels = BTreeMap::new();
        for (k, yard) in yards.iter().enumerate() {
            let [x, z] = base(k);
            if drivers {
                moving::drive(&mut world, yard, [x + at[0], z + at[1]], -135.0, 0.0);
            } else {
                moving::drive_empty(&mut world, yard, [x + at[0], z + at[1]], -135.0, 0.0);
            }
            wheels.extend(moving::wheels(yard, i as f64 * 40.0, 0.0));
        }
        r.set_wheels(wheels);
        let walked = entity_walks();
        let builds = r.rebuild_count();
        let lists = r.instance_lists();
        let _ = r.sync(&world, Some(&field));
        walks += entity_walks() - walked;
        lists_sync += r.instance_lists() - lists;
        let before_frame = lists;
        let built = r.rebuild_count() > builds;
        let (lists, walked) = (r.instance_lists(), entity_walks());
        frame(r, at, i as f64 / 60.0);
        walks_frame += entity_walks() - walked;
        lists_frame += r.instance_lists() - lists;
        quiet += usize::from(r.instance_lists() == before_frame);
        maps += r.shadow_maps_drawn();
        if let serde_json::Value::Object(map) = r.last_pose_timings().to_json() {
            for (part, ms) in map {
                *parts.entry(part).or_default() += ms.as_f64().unwrap_or(0.0);
            }
        }
        whole.push(clock.elapsed().as_secs_f64() * 1e3);
        let timings = r.last_timings();
        sync.push(timings.sync_ms);
        // The renderer keeps its last build's time: it counts in the frames that built.
        build.push(if built { timings.build_ms } else { 0.0 });
        pose.push(timings.pose_ms);
        encode.push(timings.encode_ms);
    }
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    println!(
        "BENCH {vehicles} vehicles{}, {frames} frames: lists given by the syncs {:.1} a frame, by \
         the frames {:.1} a frame, frames that gave none {}; instances written in place {:.1} a \
         frame; walks of the world by the frames {:.1} a frame; shadow maps drawn again {:.1} a \
         frame; the pose in parts, ms a frame: {}",
        if drivers { "" } else { " with nobody in them" },
        lists_sync as f64 / frames as f64,
        lists_frame as f64 / frames as f64,
        quiet,
        (r.instance_writes() - writes) as f64 / frames as f64,
        walks_frame as f64 / frames as f64,
        maps as f64 / frames as f64,
        parts
            .iter()
            .map(|(part, ms)| format!("{part} {:.2}", ms / frames as f64))
            .collect::<Vec<_>>()
            .join(", "),
    );
    println!(
        "BENCH counts over {frames} frames of driving: scene builds {}, items {} -> {}, \
         instance lists given {} ({:.1} a frame), instances of models placed again {}, walks \
         of the world by the syncs {} ({:.1} a frame), triangles uploaded {}",
        r.rebuild_count() - start.0,
        start.1,
        r.item_count(),
        r.instance_lists() - start.2,
        (r.instance_lists() - start.2) as f64 / frames as f64,
        r.model_moves() - start.4,
        walks,
        walks as f64 / frames as f64,
        r.scene_triangles_uploaded() - start.3,
    );
    println!(
        "BENCH main thread per frame, ms, mean (worst): sync {:.2} ({:.2}), of it build {:.2} \
         ({:.2}); pose {:.2} ({:.2}); record {:.2} ({:.2}); sync and frame together {:.2} \
         ({:.2})",
        mean(&sync),
        worst(&sync),
        mean(&build),
        worst(&build),
        mean(&pose),
        worst(&pose),
        mean(&encode),
        worst(&encode),
        mean(&whole),
        worst(&whole),
    );
}
