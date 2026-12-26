//! No distance at which a thing that has a far level is drawn by nothing: a camera goes away
//! from a cell and back, and at every step each thing of the cell is drawn by its own item or by
//! the cell's merged mesh, and by both only while the one dissolves into the other. Counted on
//! what the live frames submit (`WorldRenderer::frame_stats`), at every quality of a window and
//! at two fields, since both shorten the distances and not the cell. A model that a distance in
//! metres ends before the take-over is the exception: it stays gone. The GPU tests skip without
//! an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_render::{Camera, Quality, WorldRenderer, headless_gpu};
use gamecraft_world::{Component, EntityDraft, Model, Shape, ShapeKind, World};
use serde_json::json;

#[allow(dead_code)]
#[path = "common/glb.rs"]
mod glb;

const NEAR_ASSET: &str = "models/near.glb";
const FAR_ASSET: &str = "models/far.glb";
/// Where a cell of things without far distances of their own takes over (`hlod::NEAR_MIN_M`).
const NEAR_M: f64 = 300.0;
/// The triangles of all that stands in the cell: 12 in the near corner, 36 in the far one.
const ALL: u64 = 48;
/// The camera's walk starts this far from the cell, metres, and goes in steps of this.
const FROM_M: usize = 20;
const STEP_M: usize = 8;
/// Frames after which every dissolve between two levels is over.
const SETTLE: u32 = 20;

/// A model of `cubes` unit cubes in a row, without levels and without distances.
fn model(cubes: usize) -> Vec<u8> {
    let bin: Vec<u8> = glb::cube_row(cubes)
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    let doc = json!({
        "asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": bin.len()}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": cubes * 36,
            "type": "VEC3", "min": [0, 0, 0], "max": [cubes, 1, 1]}],
    });
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// What stands in the cell.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Things {
    /// A box in the near corner (12 triangles) and three more in the far one.
    Shapes,
    /// Models that end at the take-over by a distance in metres.
    Models,
    /// The boxes, the near one a wall of 300 m that sticks out of the cell towards the camera.
    Wall,
    /// A box, and in the far corner a model that ends sooner than the take-over.
    Ended,
}

/// A cell of 128 m with one thing in the corner by the origin and what is 36 triangles in the
/// corner across.
fn world(things: Things) -> World {
    let mut w = World::new("far-band", 1);
    let mut add = |at: [f64; 2], component: Component| {
        w.add_entity(EntityDraft {
            position: [at[0], 1.0, at[1]],
            components: vec![component],
            ..EntityDraft::default()
        })
        .unwrap();
    };
    let shape = |size: [f64; 3]| {
        Component::Shape(Shape {
            kind: ShapeKind::Box,
            size,
            color: [0.6, 0.3, 0.2],
            ..Shape::default()
        })
    };
    let model = |asset: &str, draw_m: f64| {
        let mut m = Model::of(asset);
        m.draw_distance_m = Some(draw_m);
        Component::Model(m)
    };
    let near = if things == Things::Wall { 300.0 } else { 2.0 };
    match things {
        Things::Models => add([2.0, 2.0], model(NEAR_ASSET, NEAR_M)),
        _ => add([2.0, 2.0], shape([near, 2.0, 2.0])),
    }
    match things {
        Things::Models => add([123.0, 126.0], model(FAR_ASSET, NEAR_M)),
        Things::Ended => add([123.0, 126.0], model(FAR_ASSET, 120.0)),
        Things::Shapes | Things::Wall => {
            for x in [120.0, 123.0, 126.0] {
                add([x, 126.0], shape([2.0; 3]));
            }
        }
    }
    w
}

/// A camera `d` metres outside the cell, or outside the end of the wall.
fn camera(things: Things, d: f64, fov_y_deg: f64) -> Camera {
    let out = d / 2f64.sqrt();
    Camera {
        position: match things {
            Things::Wall => [-148.0 - d, 1.7, 2.0],
            _ => [-out, 1.7, -out],
        },
        target: [64.0, 1.7, 64.0],
        fov_y_deg,
    }
}

/// How many triangles a frame from `camera` drew. The renderer counts them as it records the
/// frame, so the commands are dropped and no GPU draws them: the test is of the count alone.
fn drawn(r: &mut WorldRenderer, view: &wgpu::TextureView, gpu: &Gpu, camera: &Camera) -> u64 {
    let mut encoder = gpu.0.create_command_encoder(&Default::default());
    r.draw(camera, 0.0, view, &mut encoder).unwrap();
    drop(encoder);
    // What the frame wrote to its buffers goes, so that it does not pile up.
    gpu.1.submit([]);
    gpu.0.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    r.frame_stats().forward_triangles
}

type Gpu = (wgpu::Device, wgpu::Queue);

/// The device, serialised, and a small target; `None` skips.
fn target() -> Option<(Gpu, wgpu::TextureView)> {
    let gpu = match headless_gpu() {
        Ok(gpu) => gpu,
        Err(e) => {
            assert!(
                std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() != Ok("1"),
                "GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}"
            );
            println!("skipping GPU test: {e}");
            return None;
        }
    };
    let texture = gpu.0.create_texture(&wgpu::TextureDescriptor {
        label: Some("window"),
        size: wgpu::Extent3d {
            width: 64,
            height: 36,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    Some((gpu, view))
}

/// A renderer of a window at `quality` that shows `things`, and the triangles of its sky.
fn window(
    gpu: &Gpu,
    view: &wgpu::TextureView,
    quality: Quality,
    things: Things,
) -> (WorldRenderer, u64) {
    let mut r = WorldRenderer::new(gpu.0.clone(), gpu.1.clone());
    r.set_quality(quality);
    r.resize(64, 36);
    r.provide_asset(NEAR_ASSET, model(1));
    r.provide_asset(FAR_ASSET, model(3));
    r.sync(&World::new("sky", 1), None);
    let sky = drawn(&mut r, view, gpu, &camera(things, 50.0, 60.0));
    assert_eq!(r.sync(&world(things), None), Vec::<String>::new());
    (r, sky)
}

/// What a quality and a field leave of a distance (`design/projects.md`): the share of the
/// preset, times tan 30 over the tangent of half the field.
#[allow(clippy::disallowed_methods)]
fn scale(quality: Quality, fov_y_deg: f64) -> f64 {
    let share = match quality {
        Quality::Low => 0.4,
        Quality::Medium => 0.5,
        Quality::High => 1.0,
    };
    share * 30f64.to_radians().tan() / (fov_y_deg / 2.0).to_radians().tan()
}

#[test]
fn what_has_a_far_level_is_drawn_at_every_distance() {
    let Some((gpu, view)) = target() else { return };
    let mut wrong = Vec::new();
    for things in [Things::Shapes, Things::Models, Things::Wall] {
        for quality in Quality::ALL {
            let (mut r, sky) = window(&gpu, &view, quality, things);
            for fov in [60.0, 90.0] {
                // The wall is about where the cell reaches, not about the field.
                if things == Things::Wall && fov > 60.0 {
                    continue;
                }
                let near = NEAR_M * scale(quality, fov);
                let what = format!("{things:?}, {}, {fov} degrees", quality.name());
                // To where the merged mesh has surely taken over.
                let out: Vec<f64> = (FROM_M..=(near + 12.0) as usize)
                    .step_by(STEP_M)
                    .map(|d| d as f64)
                    .collect();
                let back: Vec<f64> = out.iter().rev().copied().collect();
                for (way, metres) in [("away", out), ("back", back)] {
                    if way == "away" {
                        for _ in 0..SETTLE {
                            drawn(&mut r, &view, &gpu, &camera(things, metres[0], fov));
                        }
                    }
                    let counts: Vec<(f64, u64)> = metres
                        .iter()
                        .map(|&d| (d, drawn(&mut r, &view, &gpu, &camera(things, d, fov)) - sky))
                        .collect();
                    let off: Vec<_> = counts
                        .iter()
                        .filter(|(_, n)| !(ALL..=2 * ALL).contains(n))
                        .collect();
                    if !off.is_empty() {
                        wrong.push(format!(
                            "{what}, {way}: not all drawn: {off:?} (m, triangles)"
                        ));
                    }
                }
                // Once nothing dissolves, by one of the two alone: on both sides of the
                // take-over, and far beyond it.
                for d in [near - 12.0, near + 12.0, near + 150.0] {
                    for _ in 0..SETTLE {
                        drawn(&mut r, &view, &gpu, &camera(things, d, fov));
                    }
                    let got = drawn(&mut r, &view, &gpu, &camera(things, d, fov)) - sky;
                    if got != ALL {
                        wrong.push(format!("{what}, {d:.0} m: {got} triangles, not {ALL}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[test]
fn a_model_that_ends_in_metres_before_the_take_over_stays_gone() {
    let Some((gpu, view)) = target() else { return };
    for quality in [Quality::High, Quality::Low] {
        let (mut r, sky) = window(&gpu, &view, quality, Things::Ended);
        let near = NEAR_M * scale(quality, 60.0);
        // Beside it; then, 176 m farther from it than the camera is from the corner, the box
        // alone, by its own item and by the merged mesh.

        for (d, want) in [
            (-1.0, 36 + 12),
            (20.0, 12),
            (near - 10.0, 12),
            (near + 20.0, 12),
            (near + 250.0, 12),
        ] {
            let mut at = camera(Things::Ended, d, 60.0);
            if d < 0.0 {
                at.position = [123.0, 1.7, 146.0];
                at.target = [100.0, 1.7, 100.0];
            }
            for _ in 0..SETTLE {
                drawn(&mut r, &view, &gpu, &at);
            }
            let got = drawn(&mut r, &view, &gpu, &at) - sky;
            assert_eq!(got, want, "{}, {d} m", quality.name());
        }
    }
}
