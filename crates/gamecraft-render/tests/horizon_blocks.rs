//! The horizon level is made when it is first needed. A sync makes the cells' merged meshes
//! and only keeps a block's entities placed: the block is one of the scene's items from the
//! sync on, without a part. The first frame that looks from beyond the horizon at a block
//! merges its meshes and gives its item its parts; until then the block's cells draw their
//! merged meshes, the same triangles, so the picture is the same. A picture merges every block
//! it needs, a live frame one frame's worth of vertices at a time. The GPU tests skip without
//! an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, FrameStats, Quality, WorldRenderer, headless_gpu};
use gamecraft_world::{Component, EntityDraft, Model, Shape, ShapeKind, World};
use std::sync::{Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());

const CRATE: &[u8] = include_bytes!("../../../examples/assets-demo/assets/models/crate.glb");
const THREE_COLOURS: [[f32; 3]; 3] = [[0.6, 0.5, 0.4], [0.2, 0.7, 0.3], [0.8, 0.3, 0.2]];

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

/// A world without terrain (no ground plane: only the shapes' items).
fn world() -> World {
    World::new("horizon blocks", 1)
}

/// `n` solid boxes `spacing` metres apart over a square, 4 by 4 by 3 m, coloured in turn.
fn boxes(n: usize, spacing: f64, colours: &[[f32; 3]]) -> World {
    let mut w = world();
    let side = (n as f64).sqrt().round() as usize;
    for i in 0..n {
        w.add_entity(EntityDraft {
            name: format!("Box {i}"),
            position: [
                (i % side) as f64 * spacing,
                0.0,
                (i / side) as f64 * spacing,
            ],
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

/// From `height` over the middle of a kilometre, straight down: the four blocks of the
/// kilometre are all at the same distance (a block's box is 3 m high, so from 2004.5 m they
/// are 2001.5 m away, beyond the horizon, and from 1900 m within it).
fn down(height: f64) -> Camera {
    view([496.0, height, 496.0], [496.0, 0.0, 496.0])
}

fn picture(r: &mut WorldRenderer, camera: Camera) -> gamecraft_render::Picture {
    r.render(&gamecraft_render::PictureRequest {
        width: 320,
        height: 240,
        camera,
        time_s: 0.0,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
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
fn a_block_merges_its_meshes_the_first_frame_it_takes_over() {
    let Some((_guard, mut r)) = gpu().map(|(g, d, q)| (g, WorldRenderer::new(d, q))) else {
        return;
    };
    // 64 cells over a kilometre, in four blocks of four by four cells, three colours in each.
    let w = boxes(1024, 32.0, &THREE_COLOURS);
    assert_eq!(r.sync(&world(), None), Vec::<String>::new());
    let base = picture(&mut r, down(2004.5)).stats.forward_triangles;
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    // At the sync a block is one of the scene's items, without a part: none of the four has
    // its merged meshes, and the cells' are the only ones made.
    assert_eq!(
        r.item_count(),
        3 + 64 + 4,
        "the boxes' three items, the cells' and the blocks': {}",
        r.item_count()
    );
    assert_eq!(
        r.horizon_merged(),
        0,
        "nothing of a block is made at the sync"
    );
    assert_eq!(r.hlod_builds(), 64, "the cells' meshes, and no block's");
    // From within the horizon no block takes over: none is merged, and its cells' merged
    // meshes draw, as they always did.
    let within = picture(&mut r, down(1900.0));
    assert_eq!(
        (within.stats.hlod.drawn, within.stats.instances),
        (64, 64 * 3),
        "{:?}",
        within.stats
    );
    assert_eq!(within.stats.forward_triangles, base + 1024 * 12);
    assert_eq!(r.horizon_merged(), 0, "no block took over: none is merged");
    // The first picture from beyond the horizon merges every block it needs, and the blocks'
    // twelve parts draw where the cells' hundred and ninety-two did: the same triangles.
    let beyond = picture(&mut r, down(2004.5));
    assert_eq!(
        (beyond.stats.hlod.drawn, beyond.stats.instances),
        (64, 4 * 3),
        "{:?}",
        beyond.stats
    );
    assert_eq!(beyond.stats.forward_triangles, base + 1024 * 12);
    assert_eq!(r.horizon_merged(), 4, "every block the picture needs");
    assert_eq!(
        r.hlod_builds(),
        64,
        "a block is not a cell: the count of far levels is the cells'"
    );
    assert_eq!(
        r.item_count(),
        3 + 64 + 4,
        "the parts took the place of the empty items: {}",
        r.item_count()
    );
    // Made once: the next frames find them there, from either side of the horizon.
    let again = picture(&mut r, down(2004.5));
    let back = picture(&mut r, down(1900.0));
    assert_eq!(
        (
            again.stats.hlod.drawn,
            again.stats.instances,
            back.stats.hlod.drawn,
            back.stats.instances
        ),
        (64, 12, 64, 192),
        "{:?} {:?}",
        again.stats,
        back.stats
    );
    assert_eq!(r.horizon_merged(), 4);
}

#[test]
fn a_waiting_block_keeps_its_one_item_over_a_rebuild() {
    let Some((_guard, mut r)) = gpu().map(|(g, d, q)| (g, WorldRenderer::new(d, q))) else {
        return;
    };
    // 64 cells in four blocks, none looked at from beyond the horizon.
    let mut w = boxes(1024, 32.0, &THREE_COLOURS);
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    assert_eq!(r.item_count(), 3 + 64 + 4, "{}", r.item_count());
    // A box moved into an empty cell two kilometres away: that cell, its old one and their two
    // blocks are planned again (a cell and a block more), and the other three blocks wait on
    // as they were, each with the one item it has.
    let moved = w.entities().next().unwrap().id;
    w.entity_mut(moved).unwrap().position = [2000.0, 0.0, 2000.0];
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    assert_eq!(
        r.item_count(),
        3 + 65 + 5,
        "three boxes' items, 65 cells' and five blocks': {}",
        r.item_count()
    );
    assert_eq!((r.horizon_merged(), r.hlod_builds()), (0, 66));
    // And back: as after the first sync.
    w.entity_mut(moved).unwrap().position = [0.0, 0.0, 0.0];
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    assert_eq!(
        r.item_count(),
        3 + 64 + 4,
        "nothing of a block left behind: {}",
        r.item_count()
    );
    assert_eq!(
        r.hlod_builds(),
        67,
        "the box's cell each time, and the far one once"
    );
}

#[test]
fn a_live_frame_merges_one_frames_worth_and_the_cells_draw_meanwhile() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut r = WorldRenderer::new(device.clone(), queue.clone());
    r.set_quality(Quality::High);
    r.resize(320, 240);
    let target = target(&device);
    // 128 by 128 boxes 8 m apart over the kilometre: 256 in each of the 64 cells, so each of
    // the four blocks holds 98 304 vertices (24 a box), more than one live frame makes at a
    // time (65 536): one block a frame.
    let w = boxes(16_384, 8.0, &THREE_COLOURS);
    assert_eq!(r.sync(&world(), None), Vec::<String>::new());
    let live_base = frame(&mut r, &device, &queue, &target, &down(5000.0)).forward_triangles;
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    assert_eq!(r.horizon_merged(), 0);
    // Every frame shows the whole town (a block's merged meshes are its cells' merged once
    // more): the same triangles while, frame by frame, one block after the other is merged
    // and its three parts replace the twelve cells' thirty-six instances.
    let mut merged = Vec::new();
    let mut instances = Vec::new();
    for _ in 0..6 {
        let stats = frame(&mut r, &device, &queue, &target, &down(2004.5));
        assert_eq!(
            stats.forward_triangles,
            live_base + 16_384 * 12,
            "the cells draw until their block is merged"
        );
        merged.push(r.horizon_merged());
        instances.push(stats.instances);
    }
    assert_eq!(merged, [1, 2, 3, 4, 4, 4], "one block a live frame");
    assert_eq!(
        instances,
        [3 + 48 * 3, 6 + 32 * 3, 9 + 16 * 3, 12, 12, 12],
        "the cells' parts until their block's are made"
    );
    assert_eq!(r.hlod_builds(), 64, "the count of far levels is the cells'");
}

#[test]
fn an_edit_elsewhere_leaves_a_merged_block_and_replans_the_one_it_touches() {
    let Some((_guard, mut r)) = gpu().map(|(g, d, q)| (g, WorldRenderer::new(d, q))) else {
        return;
    };
    let mut w = boxes(1024, 32.0, &THREE_COLOURS);
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    let _ = picture(&mut r, down(2004.5));
    assert_eq!(r.horizon_merged(), 4);
    // An unchanged world keeps the four.
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    assert_eq!(r.horizon_merged(), 4);
    // A box moved inside its cell: that cell and its block are planned again. The block waits
    // for its meshes as after a sync, and takes over by its cells' box until then.
    let moved = w.entities().next().unwrap().id;
    w.entity_mut(moved).unwrap().position[0] += 1.0;
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    assert_eq!(r.horizon_merged(), 3, "the other three stay as they were");
    assert_eq!(r.hlod_builds(), 65, "the cell of the box, and no other");
    let p = picture(&mut r, down(2004.5));
    assert_eq!(
        (p.stats.hlod.drawn, p.stats.instances),
        (64, 12),
        "{:?}",
        p.stats
    );
    assert_eq!(r.horizon_merged(), 4);
    assert!(p.problems.is_empty(), "{:?}", p.problems);
    // No boxes: nothing is left, merged or waiting.
    let ids: Vec<_> = w.entities().map(|e| e.id).collect();
    for id in ids {
        w.remove_entity(id);
    }
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    assert_eq!(r.horizon_merged(), 0);
    assert_eq!(r.item_count(), 0);
}

#[test]
fn a_block_of_models_merges_them_at_their_coarsest_level() {
    let Some((_guard, mut r)) = gpu().map(|(g, d, q)| (g, WorldRenderer::new(d, q))) else {
        return;
    };
    // Crates over one block: four cells of sixteen (four by four, 32 m apart), and nothing else.
    let mut w = world();
    for i in 0..64 {
        let (cell, ix, iz) = (i / 16, i % 4, (i / 4) % 4);
        w.add_entity(EntityDraft {
            name: format!("Crate {i}"),
            position: [
                16.0 + ix as f64 * 32.0,
                0.0,
                16.0 + cell as f64 * 128.0 + iz as f64 * 32.0,
            ],
            components: vec![Component::Model(Model::of("models/crate.glb"))],
            ..EntityDraft::default()
        })
        .unwrap();
    }
    r.provide_asset("models/crate.glb", CRATE.to_vec());
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    // The crates' own item, the four cells' items and the block's, without a part.
    assert_eq!((r.item_count(), r.horizon_merged()), (1 + 4 + 1, 0));
    // The first picture from beyond the horizon merges the block: one item, one part (the
    // crates' material), and none of the crates' own items draws.
    let p = picture(&mut r, down(2004.5));
    assert_eq!(
        (p.stats.hlod.cells, p.stats.hlod.drawn, p.stats.instances),
        (4, 4, 1),
        "{:?}",
        p.stats
    );
    assert!(
        p.stats.models.iter().all(|m| m.drawn == 0),
        "{:?}",
        p.stats.models
    );
    assert!(p.problems.is_empty(), "{:?}", p.problems);
    assert_eq!((r.item_count(), r.horizon_merged()), (1 + 4 + 1, 1));
}
