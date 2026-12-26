//! Machines at rest cost the renderer nothing of their own: once the simulation lets
//! Spoilbank's resting machines sleep, a frame is given no instance list and builds nothing,
//! so nothing drops a shadow map the renderer keeps; and when a machine is woken and moves the
//! lists are given again. The shadow pass itself still draws: the renderer draws its near
//! cascades at every frame whatever stands in them, and keeps only the far one. This is the
//! renderer's half of the sleeping bodies' oracle; the simulation's half is
//! `Sim::tick_work()` reporting no poses written (`gamecraft-sim`, `body_sleep`). On a GPU;
//! the tests skip without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, Quality, WorldRenderer, headless_gpu};
use gamecraft_sim::{Sim, VehicleInput};
use gamecraft_world::{EntityId, World};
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

/// Spoilbank's Dumper HD (675 to 681) and Dozer (682 to 688), as they were on 2026-12-22 (the
/// site of the simulation's `body_sleep`), on flat bare earth: the two stand on ground at
/// height 0 already, and the rest of the site (the pit's machines, the soil) is left out to
/// keep a software adapter quick.
fn machines() -> World {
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
    let layers = doc["terrain"]["layers"].clone();
    doc["entities"] = serde_json::Value::Array(kept);
    doc["scripts"] = serde_json::json!([]);
    doc["objectives"] = serde_json::json!([]);
    doc["vars"] = serde_json::json!({});
    doc.as_object_mut().unwrap().remove("soil");
    doc["terrain"] = serde_json::json!({
        "size_m": 400.0,
        "cell_m": 2.0,
        "source": { "kind": "flat", "height_m": 0.0 },
        "layers": layers,
    });
    World::from_json(&doc.to_string()).unwrap()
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

fn shadow_draws(passes: &[(&'static str, u32)]) -> u32 {
    passes
        .iter()
        .find(|(pass, _)| *pass == "shadow")
        .map_or(0, |(_, n)| *n)
}

/// What one frame took: the instance lists given (whole, or as a move) and the instances
/// written in their place at its sync and its frame, and its shadow draws.
#[derive(Clone, Copy, Debug)]
struct Frame {
    lists: u64,
    writes: u64,
    shadow: u32,
}

/// One tick, a sync of the running world and one live frame from the same camera at the same
/// time; what the frame was given and drew.
fn tick_and_draw(
    sim: &mut Sim,
    r: &mut WorldRenderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    view: &wgpu::TextureView,
    camera: &Camera,
) -> Frame {
    sim.step(1);
    let (lists, writes) = (
        r.instance_lists() + r.instance_list_moves(),
        r.instance_writes(),
    );
    assert_eq!(r.sync(sim.world(), None), Vec::<String>::new());
    let mut encoder = device.create_command_encoder(&Default::default());
    r.draw(camera, 0.0, view, &mut encoder).unwrap();
    queue.submit([encoder.finish()]);
    Frame {
        lists: r.instance_lists() + r.instance_list_moves() - lists,
        writes: r.instance_writes() - writes,
        shadow: shadow_draws(&r.frame_pass_draws()),
    }
}

/// How many frames of each kind are drawn: moving, asleep and woken.
const FRAMES: u32 = 8;

#[test]
fn machines_at_rest_give_the_renderer_no_instance_lists_and_build_nothing() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut r = WorldRenderer::new(device.clone(), queue.clone());
    r.set_quality(Quality::High);
    r.resize(320, 180);
    let view = target(&device);
    // From nearby over the Dumper HD (31, 61) and the Dozer (60, 20), both in the picture.
    let camera = Camera {
        position: [45.0, 12.0, 95.0],
        target: [45.0, 1.5, 40.0],
        fov_y_deg: 60.0,
    };
    let mut sim = Sim::new(machines()).unwrap();
    assert_eq!(r.sync(sim.world(), None), Vec::<String>::new());

    // Before they sleep: the machines settle on their wheels and tracks, their poses change,
    // and the renderer is given them again at every frame: written where they are in their
    // lists, or a list whole when one left its ground cell (since 2026-12-24). This shows the
    // counters see a machine that moves.
    let before: Vec<Frame> = (0..FRAMES)
        .map(|_| tick_and_draw(&mut sim, &mut r, &device, &queue, &view, &camera))
        .collect();
    println!("BEFORE per frame: {before:?}");
    assert!(
        before.iter().all(|f| f.lists + f.writes > 0),
        "machines that move are given to the renderer at every frame: {before:?}"
    );
    let shadows_moving = before.iter().map(|f| f.shadow).max().unwrap_or(0);
    assert!(shadows_moving > 0, "and cast shadows: {before:?}");

    // Settle until every body sleeps and no pose is written (no frame drawn meanwhile: a
    // frame on a software adapter takes seconds).
    let mut ticks = FRAMES;
    loop {
        sim.step(1);
        ticks += 1;
        let work = sim.tick_work();
        if work.physics.awake_bodies == 0 && work.poses_written == 0 {
            break;
        }
        assert!(ticks < 600, "the machines sleep within 600 ticks: {work:?}");
    }
    println!("ASLEEP at tick {ticks}");
    // The frame that brings the renderer level with where they sleep.
    let level = tick_and_draw(&mut sim, &mut r, &device, &queue, &view, &camera);
    println!("LEVEL {level:?}");

    // Asleep: no list is given and nothing is built again, so nothing drops a shadow map the
    // renderer keeps. The renderer draws its near cascades at every frame whatever stands in
    // them (the cascade it keeps is the far one), so the shadow pass still draws: never more
    // than while the machines moved.
    let rebuilds = r.rebuild_count();
    let ground = r.ground_rebuild_count();
    let rest: Vec<Frame> = (0..FRAMES)
        .map(|_| {
            let frame = tick_and_draw(&mut sim, &mut r, &device, &queue, &view, &camera);
            assert_eq!(sim.tick_work().poses_written, 0);
            frame
        })
        .collect();
    println!("ASLEEP per frame: {rest:?}");
    for (i, f) in rest.iter().enumerate() {
        assert_eq!(
            (f.lists, f.writes),
            (0, 0),
            "frame {i} of the rest is given no list and no instance: {rest:?}"
        );
        assert!(
            f.shadow <= shadows_moving,
            "frame {i} of the rest draws no more shadows than a moving one: {rest:?}"
        );
    }
    assert_eq!(r.rebuild_count(), rebuilds, "no whole build while asleep");
    assert_eq!(
        r.ground_rebuild_count(),
        ground,
        "no ground build while asleep"
    );

    // Wake the Dumper HD: its poses change again, and the lists come back.
    sim.set_vehicle_input(
        EntityId(675),
        VehicleInput {
            throttle: 1.0,
            ..VehicleInput::default()
        },
    )
    .unwrap();
    let awake: Vec<Frame> = (0..FRAMES)
        .map(|_| tick_and_draw(&mut sim, &mut r, &device, &queue, &view, &camera))
        .collect();
    println!("AWAKE per frame: {awake:?}");
    assert!(
        awake.iter().any(|f| f.lists + f.writes > 0),
        "a machine that moves is given to the renderer again: {awake:?}"
    );
}
