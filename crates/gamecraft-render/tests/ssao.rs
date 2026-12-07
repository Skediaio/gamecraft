//! Ambient occlusion in a picture, on a real GPU: the sky's light is darker where the ground
//! meets a wall, a box, a gate's pier and a car, and nowhere else. A wall stands on sand-coloured
//! ground in the afternoon sun; on its shaded side a box leans against it, a gate stands over
//! the ground and a car-like slab is parked with its sunlit side towards the wall; the sunlit
//! side of the wall has the bare crease of its base. A picture of a world that says nothing and
//! of one that says `environment.ambient_occlusion: false` are compared in fixed windows (the
//! mean linear luma of 5 x 5 pixels round a projected point): the ground 10 cm from the wall,
//! from the box and from a pier's inner face, all in the shade where the sky is the only light,
//! is a fifth darker with the occlusion than without; beside the car and at the wall's base in
//! the sun, where the sky is a small share of the light, a fiftieth; the open ground and the
//! ground 1.5 m from the wall (beyond the renderer's 0.6 m radius) are as light as without
//! (no halo). The cost is counted in draws of a live frame: three more with the occlusion (the
//! pass and its two blurs), the quality otherwise the same. The pictures are
//! `out/ssao-before.png` and `out/ssao-after.png`. The tests skip without an adapter and fail
//! instead when `GAMECRAFT_REQUIRE_GPU=1`. `ssao_cost` (ignored: a measurement for a person,
//! not a gate) prints what the pass costs in a live frame of 1280x720.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{
    Camera, Picture, PictureRequest, Quality, WorldRenderer, encode_png, headless_gpu,
};
use gamecraft_world::{Component, EntityDraft, Shape, ShapeKind, World};
use std::sync::{Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());

/// The lock every test of this file holds while it has a renderer (one device at a time),
/// the device and its queue, and the renderer.
type Parts = (
    MutexGuard<'static, ()>,
    wgpu::Device,
    wgpu::Queue,
    WorldRenderer,
);

fn renderer() -> Option<Parts> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some((
            guard,
            device.clone(),
            queue.clone(),
            WorldRenderer::new(device.clone(), queue.clone()),
        )),
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            None
        }
    }
}

/// Warm desert sand, linear.
const SAND: [f64; 3] = [0.45, 0.36, 0.25];
const WALL: [f32; 3] = [0.8, 0.8, 0.8];
const BOX: [f32; 3] = [0.55, 0.5, 0.45];
const GATE: [f32; 3] = [0.35, 0.33, 0.3];
const CAR: [f32; 3] = [0.12, 0.14, 0.2];
const WIDTH: u32 = 960;
const HEIGHT: u32 = 540;

/// The wall: 16 m long, 4 m high, 0.4 m thick, centred on the origin, its long side along x.
const WALL_HALF_THICKNESS_M: f64 = 0.2;
/// The box: a 1 m cube leaning on the wall at x = 1.
const BOX_X_M: f64 = 1.0;
/// The gate: two piers 0.5 m wide, 2.6 m high, 2 m apart (inner faces), a lintel over them, at
/// x = -3 and `GATE_Z_M` from the wall.
const GATE_X_M: f64 = -3.0;
const GATE_Z_M: f64 = 3.0;
const PIER_M: f64 = 0.5;
const GATE_GAP_M: f64 = 2.0;
/// The car: 1.8 m wide, 1.4 m high, 4.2 m long, its side `CAR_X_M` from the origin, its middle
/// `GATE_Z_M` from the wall.
const CAR_X_M: f64 = 4.6;
/// Where the ground is read, metres from what it meets.
const NEAR_M: f64 = 0.10;
/// Beyond the renderer's radius of ambient occlusion (0.6 m at VisionCraft v0.2.6).
const FAR_M: f64 = 1.5;
/// Where along the wall its base is read: clear of the box (1.1 m) and of the car's corner.
const CREASE_X_M: f64 = 2.6;
/// Open ground in the middle of the view: more than 2 m from the gate, the car and the box.
const OPEN_XZ: [f64; 2] = [0.5, 5.5];

fn add(world: &mut World, position: [f64; 3], size: [f64; 3], color: [f32; 3]) {
    world
        .add_entity(EntityDraft {
            position,
            components: vec![Component::Shape(Shape {
                kind: ShapeKind::Box,
                size,
                color,
                solid: true,
                visible: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
}

/// The scene, with the ground's `ambient_occlusion` as `word` says (`None`: the quality's).
fn world(word: Option<bool>) -> World {
    let mut world = World::new("corners", 1);
    add(
        &mut world,
        [0.0, -0.1, 0.0],
        [120.0, 0.1, 120.0],
        SAND.map(|c| c as f32),
    );
    add(
        &mut world,
        [0.0, 0.0, 0.0],
        [16.0, 4.0, 2.0 * WALL_HALF_THICKNESS_M],
        WALL,
    );
    let side = shaded_side(&world);
    add(
        &mut world,
        [BOX_X_M, 0.0, side * (WALL_HALF_THICKNESS_M + 0.5)],
        [1.0, 1.0, 1.0],
        BOX,
    );
    for sign in [-1.0, 1.0] {
        add(
            &mut world,
            [
                GATE_X_M + sign * (GATE_GAP_M + PIER_M) / 2.0,
                0.0,
                side * GATE_Z_M,
            ],
            [PIER_M, 2.6, PIER_M],
            GATE,
        );
    }
    add(
        &mut world,
        [GATE_X_M, 2.6, side * GATE_Z_M],
        [GATE_GAP_M + 2.0 * PIER_M, 0.4, PIER_M],
        GATE,
    );
    add(
        &mut world,
        [CAR_X_M, 0.0, side * GATE_Z_M],
        [1.8, 1.4, 4.2],
        CAR,
    );
    world.environment.time_of_day_h = 14.0;
    world.environment.cloud_cover = 0.0;
    world.environment.ambient_occlusion = word;
    world
}

/// The side of the wall its shadow falls on (+1 towards +Z, -1 towards -Z): away from the sun.
fn shaded_side(world: &World) -> f64 {
    if world.environment.sun().direction[2] > 0.0 {
        -1.0
    } else {
        1.0
    }
}

/// The camera on `side` of the wall, 11 m from it at eye height, looking at the wall's base
/// between the gate and the car.
fn camera(side: f64) -> Camera {
    Camera {
        position: [0.8, 1.9, side * 11.0],
        target: [0.8, 0.8, side * 1.5],
        fov_y_deg: 60.0,
    }
}

/// Where `point` lands in a picture from `camera`, in pixels.
fn project(camera: &Camera, point: [f64; 3]) -> (f64, f64) {
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let unit = |v: [f64; 3]| {
        let len = dot(v, v).sqrt();
        v.map(|c| c / len)
    };
    let f = unit(sub(camera.target, camera.position));
    let right = unit(cross(f, [0.0, 1.0, 0.0]));
    let up = cross(right, f);
    let d = sub(point, camera.position);
    let (x, y, z) = (dot(d, right), dot(d, up), dot(d, f));
    assert!(
        z > 0.0,
        "{point:?} is behind the camera at {:?}",
        camera.position
    );
    let half = (camera.fov_y_deg * std::f64::consts::PI / 360.0).tan();
    let aspect = f64::from(WIDTH) / f64::from(HEIGHT);
    (
        (x / z / (half * aspect) + 1.0) * 0.5 * f64::from(WIDTH),
        (1.0 - y / z / half) * 0.5 * f64::from(HEIGHT),
    )
}

fn picture(r: &mut WorldRenderer, camera: Camera) -> Picture {
    r.render(&PictureRequest {
        width: WIDTH,
        height: HEIGHT,
        camera,
        time_s: 0.0,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
}

/// The mean linear luma (Rec. 709) of the 5 x 5 pixels round `at`.
fn luma(p: &Picture, at: (f64, f64)) -> f64 {
    let (cx, cy) = (at.0.round() as i64, at.1.round() as i64);
    let mut sum = 0.0;
    let mut n = 0;
    for y in cy - 2..=cy + 2 {
        for x in cx - 2..=cx + 2 {
            if x < 0 || y < 0 || x >= i64::from(p.width) || y >= i64::from(p.height) {
                continue;
            }
            let i = (y as usize * p.width as usize + x as usize) * 4;
            let linear = |c: u8| {
                let s = f64::from(c) / 255.0;
                if s <= 0.04045 {
                    s / 12.92
                } else {
                    ((s + 0.055) / 1.055).powf(2.4)
                }
            };
            sum += 0.2126 * linear(p.rgba[i])
                + 0.7152 * linear(p.rgba[i + 1])
                + 0.0722 * linear(p.rgba[i + 2]);
            n += 1;
        }
    }
    assert_eq!(
        n, 25,
        "the window {at:?} leaves a {} x {} picture",
        p.width, p.height
    );
    sum / n as f64
}

/// The ground of the shaded side: where it meets the wall, the box and a pier (in the shade),
/// beside the car (in the sun), and where nothing is near it.
#[derive(Debug)]
struct Shade {
    wall: f64,
    class: f64,
    gate: f64,
    car: f64,
    far: f64,
    open: f64,
}

/// The ground of the sunlit side: the crease of the wall's base, and the open ground.
#[derive(Debug)]
struct Sun {
    wall: f64,
    open: f64,
}

struct Shot {
    picture: Picture,
    shade: Shade,
    sun: Sun,
}

fn shoot(r: &mut WorldRenderer, word: Option<bool>) -> Shot {
    let world = world(word);
    let side = shaded_side(&world);
    let problems = r.sync(&world, None);
    assert!(problems.is_empty(), "{problems:?}");
    let shade_camera = camera(side);
    let shade_picture = picture(r, shade_camera);
    let at = |p: &Picture, point: [f64; 3]| luma(p, project(&shade_camera, point));
    let shade = Shade {
        wall: at(
            &shade_picture,
            [CREASE_X_M, 0.0, side * (WALL_HALF_THICKNESS_M + NEAR_M)],
        ),
        class: at(
            &shade_picture,
            [
                BOX_X_M + 0.5 + NEAR_M,
                0.0,
                side * (WALL_HALF_THICKNESS_M + 0.5),
            ],
        ),
        car: at(
            &shade_picture,
            [CAR_X_M - 0.9 - NEAR_M, 0.0, side * GATE_Z_M],
        ),
        gate: at(
            &shade_picture,
            [GATE_X_M + GATE_GAP_M / 2.0 + NEAR_M, 0.0, side * GATE_Z_M],
        ),
        far: at(
            &shade_picture,
            [CREASE_X_M, 0.0, side * (WALL_HALF_THICKNESS_M + FAR_M)],
        ),
        open: at(&shade_picture, [OPEN_XZ[0], 0.0, side * OPEN_XZ[1]]),
    };
    let sun_camera = camera(-side);
    let sun = picture(r, sun_camera);
    let sun = Sun {
        wall: luma(
            &sun,
            project(
                &sun_camera,
                [3.0, 0.0, -side * (WALL_HALF_THICKNESS_M + NEAR_M)],
            ),
        ),
        open: luma(
            &sun,
            project(&sun_camera, [OPEN_XZ[0], 0.0, -side * OPEN_XZ[1]]),
        ),
    };
    Shot {
        picture: shade_picture,
        shade,
        sun,
    }
}

/// How much darker `on` is than `off`, as a share of `off` (0.1: a tenth darker).
fn darker(off: f64, on: f64) -> f64 {
    (off - on) / off
}

fn save(name: &str, p: &Picture) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(name),
        encode_png(&p.rgba, p.width, p.height).unwrap(),
    )
    .unwrap();
}

/// The share of its luma the ground in the shade loses at least, read 11 m away: measured at
/// 0.170 (the wall's base, a long crease under a 4 m wall), 0.194 (the pier's inner face) and
/// 0.062 (the side of a 1 m box, which hides less of the sky) on an Intel integrated GPU
/// (2026-12-06, VisionCraft v0.2.6). The margin is for a software adapter and another driver.
const SHADE_MIN_DARKER: f64 = 0.03;
/// The same in the sun, where the sky is a small share of the light on the ground: measured at
/// 0.020 (the wall's base of the sunlit side) and 0.010 (the car's side).
const SUN_MIN_DARKER: f64 = 0.004;
/// How much the ground with nothing near it may differ between the two pictures: no halo. The
/// two go different ways through the renderer (a still, and a photo's single sample);
/// measured at 0.001 at most.
const HALO_MAX: f64 = 0.01;

#[test]
fn the_ground_where_it_meets_a_wall_a_box_and_a_gate_is_darker() {
    let Some((_guard, _device, _queue, mut r)) = renderer() else {
        return;
    };
    let off = shoot(&mut r, Some(false));
    let on = shoot(&mut r, None);
    let row = |what: &str, off: f64, on: f64| {
        println!(
            "{what}: off {off:.4} on {on:.4} ({:.3} darker)",
            darker(off, on)
        );
    };
    println!("the shaded side:");
    row("the wall's base", off.shade.wall, on.shade.wall);
    row("the box's side", off.shade.class, on.shade.class);
    row("the pier's inner face", off.shade.gate, on.shade.gate);
    row("the car's side, in the sun", off.shade.car, on.shade.car);
    row("1.5 m from the wall", off.shade.far, on.shade.far);
    row("the open ground", off.shade.open, on.shade.open);
    println!("the sunlit side:");
    row("the wall's base", off.sun.wall, on.sun.wall);
    row("the open ground", off.sun.open, on.sun.open);
    println!(
        "draws of the picture: without the occlusion {} (a photo's single sample), with it {} \
         (a still at the highest quality)",
        off.picture.stats.draws, on.picture.stats.draws
    );
    save("ssao-before.png", &off.picture);
    save("ssao-after.png", &on.picture);
    for (what, off, on) in [
        ("the wall's base", off.shade.wall, on.shade.wall),
        ("the box's side", off.shade.class, on.shade.class),
        ("the pier's inner face", off.shade.gate, on.shade.gate),
    ] {
        assert!(
            darker(off, on) >= SHADE_MIN_DARKER,
            "{what} in the shade is not darker with the occlusion: off {off}, on {on}"
        );
    }
    for (what, off, on) in [
        ("the car's side", off.shade.car, on.shade.car),
        (
            "the wall's base of the sunlit side",
            off.sun.wall,
            on.sun.wall,
        ),
    ] {
        assert!(
            darker(off, on) >= SUN_MIN_DARKER,
            "{what} in the sun is not darker with the occlusion: off {off}, on {on}"
        );
    }
}

/// The cost, counted where it can be isolated: a live frame at one quality with the world's
/// word turned, so that only the occlusion differs. The pass and its two blurs are three draw
/// calls more ([`WorldRenderer::frame_pass_calls`]; the draws per pass leave fullscreen passes
/// out).
#[test]
fn the_occlusion_is_three_draw_calls_in_a_live_frame() {
    let Some((_guard, device, _queue, mut r)) = renderer() else {
        return;
    };
    let side = shaded_side(&world(None));
    r.set_quality(Quality::Medium);
    r.resize(640, 360);
    let target = device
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
        .create_view(&Default::default());
    let frame = |r: &mut WorldRenderer, word: Option<bool>| -> Vec<(&'static str, u32)> {
        let scene = world(word);
        assert!(r.sync(&scene, None).is_empty());
        let mut encoder = device.create_command_encoder(&Default::default());
        r.draw(&camera(side), 0.0, &target, &mut encoder).unwrap();
        r.frame_pass_calls()
    };
    let on = frame(&mut r, None);
    let off = frame(&mut r, Some(false));
    let sum = |calls: &[(&'static str, u32)]| calls.iter().map(|c| c.1).sum::<u32>();
    println!("calls per pass with the occlusion {on:?}, without {off:?}");
    assert_eq!(sum(&on), sum(&off) + 3, "the occlusion is three draw calls");
    // The three are one group's: the pass and its blurs follow the depth pass, where the
    // renderer's counters end the depth group and start the clouds'. Nothing else moves.
    let moved: Vec<(&'static str, u32, u32)> = on
        .iter()
        .zip(&off)
        .filter(|((_, a), (_, b))| a != b)
        .map(|((pass, a), (_, b))| (*pass, *a, *b))
        .collect();
    let [(pass, with, without)] = moved[..] else {
        panic!("one pass group carries the three calls: with {on:?}, without {off:?}");
    };
    assert_eq!(with, without + 3, "{pass}: with {on:?}, without {off:?}");
    // The word taken back brings the first frame's count back.
    assert_eq!(frame(&mut r, None), on);
}

#[test]
fn the_open_ground_is_as_light_with_the_occlusion_as_without() {
    let Some((_guard, _device, _queue, mut r)) = renderer() else {
        return;
    };
    let off = shoot(&mut r, Some(false));
    let on = shoot(&mut r, None);
    for (what, off, on) in [
        (
            "the open ground in the shade",
            off.shade.open,
            on.shade.open,
        ),
        (
            "the ground 1.5 m from the wall",
            off.shade.far,
            on.shade.far,
        ),
        ("the open ground in the sun", off.sun.open, on.sun.open),
    ] {
        assert!(
            darker(off, on).abs() <= HALO_MAX,
            "{what} moved without anything near it: off {off}, on {on}"
        );
    }
}

#[test]
fn a_world_that_says_nothing_draws_what_one_that_says_true_draws() {
    let Some((_guard, _device, _queue, mut r)) = renderer() else {
        return;
    };
    let unsaid = shoot(&mut r, None).picture;
    let said = shoot(&mut r, Some(true)).picture;
    assert_eq!(
        unsaid.rgba, said.rgba,
        "a picture is drawn at the highest quality"
    );
    let off = shoot(&mut r, Some(false)).picture;
    assert_ne!(unsaid.rgba, off.rgba, "the word turns the occlusion off");
    // The word taken back brings the first picture back.
    let again = shoot(&mut r, None).picture;
    assert_eq!(unsaid.rgba, again.rgba);
}

/// What the occlusion costs in live frames of 1280x720: the calls per pass and, when the device
/// times passes, the GPU milliseconds of the `ssao` label (the pass and its two blurs) at each
/// quality with the world's word turned. The timings lag a few frames, so every setting draws
/// enough frames for the ring to be read back. A measurement, not a gate:
/// `cargo test -p gamecraft-render --test ssao ssao_cost -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement for a person: GPU times of a live frame"]
fn ssao_cost() {
    let Some((_guard, device, queue, mut r)) = renderer() else {
        return;
    };
    let scene = world(None);
    let side = shaded_side(&scene);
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
    let view = gamecraft_render::CameraView::from(camera(side));
    let mut wall_clock = Vec::new();
    for (quality, word) in [
        (Quality::Low, None),
        (Quality::Low, Some(true)),
        (Quality::Medium, None),
        (Quality::Medium, Some(false)),
        (Quality::High, None),
        (Quality::High, Some(false)),
    ] {
        r.set_quality(quality);
        let mut w = scene.clone();
        w.environment.ambient_occlusion = word;
        r.sync(&w, None);
        wall_clock.clear();
        for _ in 0..40 {
            let mut encoder = device.create_command_encoder(&Default::default());
            let t = std::time::Instant::now();
            r.draw_view(&view, 0.0, &target, &mut encoder).unwrap();
            wall_clock.push(t.elapsed().as_secs_f64() * 1e3);
            queue.submit([encoder.finish()]);
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        }
        wall_clock.sort_by(|a, b| a.total_cmp(b));
        println!(
            "{quality:?} word {:?}: calls per pass {:?}; cpu encode median {:.2} ms; gpu ms per \
             pass {:?}; render size {:?}",
            word,
            r.frame_pass_calls(),
            wall_clock[wall_clock.len() / 2],
            r.frame_gpu_passes(),
            r.size(),
        );
    }
}
