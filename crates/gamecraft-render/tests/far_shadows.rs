//! Far levels stay out of the sun's near shadow cascades, on the numbers the renderer reports:
//! a far level casts only into the cascades that end at or beyond where it takes over from its
//! cell's own items, and is told again when the shadow distance changes with the camera. On a
//! GPU; the tests skip without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, FrameStats, PictureRequest, Quality, WorldRenderer, headless_gpu};
use gamecraft_world::{Component, EntityDraft, Shape, ShapeKind, World};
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

const ONE_COLOUR: [[f32; 3]; 1] = [[0.6, 0.5, 0.4]];

/// Sixteen solid boxes in the four by four around (48, 48), 32 m apart, 4 by 4 by 3 m: one
/// cell, whose merged meshes take over 300 m from the cell's box.
fn cell() -> World {
    let mut w = World::new("far shadows", 1);
    for i in 0..16 {
        let (x, z) = ((i % 4) as f64 * 32.0, (i / 4) as f64 * 32.0);
        w.add_entity(EntityDraft {
            name: format!("Box {i}"),
            position: [x, 0.0, z],
            components: vec![Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [4.0, 3.0, 4.0],
                color: ONE_COLOUR[0],
                solid: true,
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    }
    w
}

fn shadow_draws(passes: &[(&'static str, u32)]) -> u32 {
    passes
        .iter()
        .find(|(pass, _)| *pass == "shadow")
        .map_or(0, |(_, n)| *n)
}

fn forward_draws(passes: &[(&'static str, u32)]) -> u32 {
    passes
        .iter()
        .find(|(pass, _)| *pass == "forward")
        .map_or(0, |(_, n)| *n)
}

/// One live frame from `camera`, wide as a film; its counts and the passes' draws.
fn frame(
    r: &mut WorldRenderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    target: &wgpu::TextureView,
    camera: &Camera,
) -> (FrameStats, Vec<(&'static str, u32)>) {
    let mut encoder = device.create_command_encoder(&Default::default());
    r.draw(camera, 0.0, target, &mut encoder).unwrap();
    queue.submit([encoder.finish()]);
    (r.frame_stats(), r.frame_pass_draws())
}

fn target(device: &wgpu::Device) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: None,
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
        .create_view(&Default::default())
}

/// A camera at `position`, looking `ahead` metres along the sun's azimuth (away from the sun,
/// so the light's boxes of the cascades reach along the view), 60 degrees.
fn along(sun: [f64; 3], position: [f64; 3], ahead: f64) -> Camera {
    let len = (sun[0] * sun[0] + sun[2] * sun[2]).sqrt();
    let (hx, hz) = if len > 0.0 {
        (sun[0] / len, sun[2] / len)
    } else {
        (0.0, 1.0)
    };
    Camera {
        position,
        target: [
            position[0] - hx * ahead,
            position[1],
            position[2] - hz * ahead,
        ],
        fov_y_deg: 60.0,
    }
}

// The shadow pass's draws of a live frame at high quality (four cascades) of the cell, from
// the two cameras below: the sixteen boxes' own item in the cascades that hold it, the far
// level in the one that ends beyond its take-over (the fourth), and the block's in its own.
// Before the far level was kept out of the near cascades it was 8: one more draw, the far
// level's, in the first cascade (whose box of the light reaches 309 m along the view).
const SHADOW_FAR: u32 = 7;
const SHADOW_SHORT: u32 = 0;
/// Every pass's draws of a picture of the cell from the far camera: 21 before (the far level's
/// 192 triangles more in the first cascade's map).
const PICTURE_FAR: u64 = 20;

#[test]
fn a_far_level_casts_into_no_cascade_that_ends_before_its_take_over() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut r = WorldRenderer::new(device.clone(), queue.clone());
    r.set_quality(Quality::High);
    r.resize(640, 360);
    let target = target(&device);
    let w = cell();
    let sun = w.environment.sun().direction;
    // Over the middle of the cell's box (48 m each way from its centre, 3 m high), 380 m
    // toward the sun: the box is at least 309 m from the eye, so its merged meshes take over
    // (300 m), and the shadow distance is the largest (twice 4 380 m).
    let len = (sun[0] * sun[0] + sun[2] * sun[2]).sqrt();
    let eye = [
        48.0 + sun[0] / len * 380.0,
        1.5,
        48.0 + sun[2] / len * 380.0,
    ];
    let far = along(sun, eye, 4000.0);
    // The same eye, looking 80 m ahead: shadows reach 160 m, and every cascade ends under
    // the take-over distance, so the far level casts nowhere.
    let short = along(sun, eye, 80.0);
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    // The boxes' own item, the cell's far level and the block's (the horizon level of 4 by 4
    // cells).
    assert_eq!(r.item_count(), 3);

    let (first, passes) = frame(&mut r, &device, &queue, &target, &far);
    println!("FAR {:?} {:?}", first, passes);
    let (_, short_passes) = frame(&mut r, &device, &queue, &target, &short);
    println!("SHORT {:?}", short_passes);
    let (_, again_passes) = frame(&mut r, &device, &queue, &target, &far);
    println!("AGAIN {:?}", again_passes);
    let p = r
        .render(&PictureRequest {
            width: 640,
            height: 360,
            camera: far,
            time_s: 0.0,
            shadow_filter: None,
            exposure: None,
        })
        .unwrap();
    println!("PICTURE {:?}", p.stats);
    let (_, after_picture) = frame(&mut r, &device, &queue, &target, &far);

    // The far level is drawn in the view from both cameras (the forward pass is the same),
    // and casts into no cascade that ends under 300 m: the first cascade's map no longer
    // holds it.
    assert_eq!(
        forward_draws(&passes),
        forward_draws(&short_passes),
        "the far level is drawn from both cameras"
    );
    assert_eq!(
        shadow_draws(&passes),
        SHADOW_FAR,
        "the far level casts into the last cascade only"
    );
    assert_eq!(
        shadow_draws(&short_passes),
        SHADOW_SHORT,
        "every cascade ends under 300 m: the far level casts nowhere"
    );
    assert_eq!(
        shadow_draws(&again_passes),
        SHADOW_FAR,
        "told again when the shadow distance changed, and drawn again"
    );
    assert_eq!(p.stats.draws, PICTURE_FAR, "a picture from the far camera");
    assert_eq!(
        shadow_draws(&after_picture),
        SHADOW_FAR,
        "after the picture's own cascades"
    );
}
