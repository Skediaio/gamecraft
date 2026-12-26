//! A measurement, not a test: whole live frames of 60 soldiers walking, each with the example
//! weapon in its right hand and a rigid helmet, to compare two builds of the renderer in turn
//! (`docs/decisions.md`, 2026-12-25). Its one test is ignored; run it with
//! `--ignored --nocapture`. It uses nothing that the renderer did not have on 2026-12-23, so
//! the same file measures a build from before the walkers were written in place.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]
mod common;

use common::soldier::*;
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::{Camera, WorldRenderer};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, HeightField, Model, Terrain, TerrainSource,
    Weapons, World,
};
use std::time::Instant;

/// The renderer's ground cell, metres: the walkers start at the middle of one each.
const CELL_M: f64 = 8.0;

/// How far a walker goes in a frame, metres: 1.2 m/s at 60 frames a second.
const STEP_M: f64 = 0.02;

/// Where walker `k` starts: the middle of a ground cell, ten cells a row.
fn start(k: usize) -> [f64; 2] {
    let (column, row) = ((k % 10) as f64, (k / 10) as f64);
    [
        (column - 5.0) * CELL_M + CELL_M / 2.0,
        (row - 3.0) * CELL_M + CELL_M / 2.0,
    ]
}

/// `n` soldiers of the mannequin on flat ground, each with the example weapon in its right
/// hand and a rigid helmet on its head.
fn crowd(n: usize) -> (World, HeightField, Vec<EntityId>) {
    let mut world = World::new("walkers", 1);
    let terrain = Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let field = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 14.0;
    world.environment.wind_speed_mps = 0.0;
    world.environment.cloud_cover = 0.35;
    world.set_model_sockets(sockets_of(&[
        (BODY, &read("examples/characters/mannequin.glb")),
        (WEAPON, &read("examples/models/example-weapon.glb")),
        (HELMET, &helmet()),
    ]));
    let ids = (0..n)
        .map(|k| {
            let [x, z] = start(k);
            let mut model = Model::of(BODY);
            model.wears = vec![helmet_item()];
            world
                .add_entity(EntityDraft {
                    name: format!("Walker {k}"),
                    position: [x, 0.0, z],
                    components: vec![
                        Component::Character(Character::default()),
                        Component::Model(model),
                        Component::Weapons(Weapons {
                            slots: vec![slot("hand_r")],
                            active: 0,
                        }),
                    ],
                    ..EntityDraft::default()
                })
                .unwrap()
        })
        .collect();
    (world, field, ids)
}

/// Every walker `steps` steps east of its start.
fn walked(world: &mut World, ids: &[EntityId], steps: f64) {
    for (k, id) in ids.iter().enumerate() {
        let [x, z] = start(k);
        world
            .place_entity(*id, [x + STEP_M * steps, 0.0, z], 0.0)
            .unwrap();
    }
}

/// Whole live frames (sync, pose, draw, submit, wait) of 60 walkers at 640x360: the medians
/// of `GAMECRAFT_BENCH_FRAMES` frames (40) after ten to settle, the processor's part (sync,
/// encode) apart from the whole, with the lists given whole and the shadow draws a frame.
/// The drawing is the software driver's where there is no graphics card.
#[test]
#[ignore = "a measurement: run it alone, with --ignored --nocapture"]
fn sixty_walkers_bench() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let frames: usize = std::env::var("GAMECRAFT_BENCH_FRAMES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(40);
    let mut r = WorldRenderer::new(adapter.device.clone(), adapter.queue.clone());
    r.provide_asset(BODY, read("examples/characters/mannequin.glb"));
    r.provide_asset(WEAPON, read("examples/models/example-weapon.glb"));
    r.provide_asset(HELMET, helmet());
    r.set_quality(gamecraft_render::Quality::High);
    r.resize(640, 360);
    let target = adapter
        .device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("bench"),
            size: wgpu::Extent3d {
                width: 640,
                height: 360,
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
    // The whole crowd in view, from the south and above.
    let camera = Camera {
        position: [0.0, 14.0, 44.0],
        target: [0.0, 1.0, 0.0],
        fov_y_deg: 60.0,
    };
    let (mut world, field, ids) = crowd(60);
    r.set_bodies(
        ids.iter()
            .map(|id| {
                (
                    *id,
                    BodyMotion {
                        velocity: [1.2, 0.0, 0.0],
                        ..body(1.0, false, 0.0)
                    },
                )
            })
            .collect(),
    );
    assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
    let (mut whole, mut sync, mut encode) = (Vec::new(), Vec::new(), Vec::new());
    let (mut lists, mut shadow) = (Vec::new(), Vec::new());
    for frame in 1..=frames + 10 {
        walked(&mut world, &ids, frame as f64);
        let given = r.instance_lists();
        let clock = Instant::now();
        assert_eq!(r.sync(&world, Some(&field)), Vec::<String>::new());
        let synced = clock.elapsed().as_secs_f64() * 1000.0;
        let mut encoder = adapter.device.create_command_encoder(&Default::default());
        r.draw(&camera, frame as f64 / 60.0, &target, &mut encoder)
            .unwrap();
        let encoded = clock.elapsed().as_secs_f64() * 1000.0 - synced;
        adapter.queue.submit([encoder.finish()]);
        adapter
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        if frame > 10 {
            whole.push(clock.elapsed().as_secs_f64() * 1000.0);
            sync.push(synced);
            encode.push(encoded);
            lists.push(r.instance_lists() - given);
            shadow.push(
                r.frame_pass_draws()
                    .iter()
                    .find(|(pass, _)| *pass == "shadow")
                    .map_or(0, |(_, n)| *n),
            );
        }
    }
    let median = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    // The processor's part is the sync and the encoding (the pose is in it); the rest of the
    // whole frame is the driver drawing.
    println!(
        "BENCH 60 walkers, {frames} live frames of 640x360: sync median {:.2} ms, encode \
         median {:.2} ms, whole frame median {:.1} ms, lists given whole a frame {:.1}, shadow \
         draws a frame {:.1}",
        median(&mut sync),
        median(&mut encode),
        median(&mut whole),
        lists.iter().sum::<u64>() as f64 / frames as f64,
        shadow.iter().sum::<u32>() as f64 / frames as f64,
    );
}
