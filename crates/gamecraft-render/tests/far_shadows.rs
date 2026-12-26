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
                ..Shape::default()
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
// the two cameras below, on the numbers the renderer reports on this tree (llvmpipe): the
// sixteen boxes' own item is in the shadow pass four times from either camera (with the far
// level told to cast nowhere: 4 and 4), and the far level, told from which cascade it casts,
// adds four from the far camera and one from the short one, where every cascade ends under its
// take-over. Told nothing (into every cascade) it adds four from either: the short camera's
// frame had 8. Since the boxes' own item ends by the switch that shows the far level, its four
// are gone (they were 8 and 5), and the far level, now the only caster of its cell, is told by
// the depth its take-over has in a corner of the view: 194 m. From the short camera three of
// the cascades end beyond that (at 222, 263 and 310 m), and the first, at 186 m, does not. (On the tree the pin was cut from, these were 7, 0 and 20: its cameras take
// their near and far planes from the distance to what they look at, and since
// `fix/depth-precision` they come from what the camera is for.)
const SHADOW_FAR: u32 = 4;
const SHADOW_SHORT: u32 = 3;
/// Every pass's draws of a picture of the cell from the far camera: 21 while the boxes' own
/// item drew on past the take-over.
const PICTURE_FAR: u64 = 15;
/// The shadow pass's draws of a live frame from beyond the horizon once the block is merged,
/// from the sun's side: the block's merged meshes, which told nothing are in two shadow draws
/// more (4). With every far item told to cast nowhere the pass has no draw: the boxes' own
/// item, 2 400 m away, casts from there into none.
const SHADOW_BLOCK_AWAY: u32 = 2;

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
    // The same eye, looking 80 m ahead: shadows reach twice the near plane, 310 m, and the
    // first cascade ends before the far level can be in it.
    let short = along(sun, eye, 80.0);
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    // The boxes' own item, the cell's far level and the block's (the horizon level of 4 by 4
    // cells; without a part until a frame takes it over, `horizon_blocks`).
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
    // and casts into no cascade that ends before it can be there: the first cascade's map
    // does not hold it.
    assert_eq!(
        forward_draws(&passes),
        forward_draws(&short_passes),
        "the far level is drawn from both cameras"
    );
    assert_eq!(
        shadow_draws(&passes),
        SHADOW_FAR,
        "the far level casts into the cascades that end at or beyond its take-over"
    );
    assert_eq!(
        shadow_draws(&short_passes),
        SHADOW_SHORT,
        "the far level casts into the cascades that end beyond its take-over in a corner of the \
         view (told nothing: 4)"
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

/// A block of the horizon level is one item from the sync on, without a part, and is merged the
/// first frame it takes over (`horizon_blocks`): a new item with its parts, which is told where
/// it is made from which cascade it casts, like a cell's level, since the splits are told again
/// only when they move. From beyond the horizon (2 km) the block of the cell takes over from
/// the cell's level: 2 400 m from the cell's middle, its merged meshes are made in that frame,
/// and cast into the cascades that end at or beyond where the block takes over (2 181 m): two
/// shadow draws fewer than when the block is told nothing (it is in two cascades more).
#[test]
fn a_block_merged_in_a_frame_casts_into_no_cascade_that_ends_before_its_take_over() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut r = WorldRenderer::new(device.clone(), queue.clone());
    r.set_quality(Quality::High);
    r.resize(640, 360);
    let target = target(&device);
    let w = cell();
    let sun = w.environment.sun().direction;
    let len = (sun[0] * sun[0] + sun[2] * sun[2]).sqrt();
    let (hx, hz) = (sun[0] / len, sun[2] / len);
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    assert_eq!(r.item_count(), 3);
    assert_eq!(
        r.horizon_merged(),
        0,
        "nothing of the block is made at the sync"
    );
    // The two sides of the cell along the sun's azimuth: from the sun's side (looking away
    // from it), and from the other side (looking toward it, so the light's boxes of the near
    // cascades reach out toward what stands between them and the sun).
    let away = along(sun, [48.0 + hx * 2400.0, 1.5, 48.0 + hz * 2400.0], 4000.0);
    let toward = Camera {
        position: [48.0 - hx * 2400.0, 1.5, 48.0 - hz * 2400.0],
        target: [48.0 + hx * 1600.0, 1.5, 48.0 + hz * 1600.0],
        fov_y_deg: 60.0,
    };
    let (first, passes) = frame(&mut r, &device, &queue, &target, &away);
    println!("AWAY {:?} {:?}", first, passes);
    assert_eq!(r.horizon_merged(), 1, "the block took over and was merged");
    assert_eq!(
        shadow_draws(&passes),
        SHADOW_BLOCK_AWAY,
        "the block casts into the cascades that end at or beyond its take-over (told nothing: 4)"
    );
    let (_, toward_passes) = frame(&mut r, &device, &queue, &target, &toward);
    println!("TOWARD {:?}", toward_passes);
    let (_, again_passes) = frame(&mut r, &device, &queue, &target, &away);
    println!("AGAIN {:?}", again_passes);
}
