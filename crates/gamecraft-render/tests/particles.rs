//! The particles of effects (`docs/design/effects.md`) on a real GPU: the numbers, not "it
//! is drawn". A flat field, the camera 7 m from the origin where an emitter stands:
//!
//! - the smoke of an emitter that has been going a while is a column over where it stands:
//!   many pixels change, more above the emitter than beside it, and its lowest changed
//!   pixel is the ground there;
//! - sparks thrown by a burst a quarter of a second ago change the pixels around the burst
//!   and make them brighter (they are added to the picture);
//! - the same runs at the same clock give the same picture in a renderer that stepped there
//!   from the tick before and in one that starts cold at that tick: no pixel differs by more
//!   than 2 (a renderer's sky dithers by one from its first frames on; the stepper's own
//!   particles are compared exactly in its unit tests);
//! - a run whose last particle has died draws nothing, and no runs draw nothing;
//! - an emitter that moved leaves its smoke over the road it travelled: what changed is far
//!   wider than the column of one that stood still.
//!
//! - dust of a burst half a second ago on the ground lies over it: a cloud wider than tall
//!   with its foot on the ground's row.
//!
//! The stills are `out/particles-smoke.png`, `out/particles-sparks.png` (smoke and sparks),
//! `out/particles-dust.png` (the three) and `out/particles-trail.png`. The tests skip with one printed line when `headless_gpu()` finds
//! no adapter, and fail instead when `GAMECRAFT_REQUIRE_GPU=1`.

// Integration tests are compiled as their own crate, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them. Picture statistics are not part of the deterministic core.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_engine::effects::{EffectOrigin, EffectRun};
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::{HeightField, Terrain, TerrainSource, World, preset};
use std::sync::{Mutex, MutexGuard, OnceLock};

/// One test at a time on the GPU: renderers are large and stills share the device.
static SERIAL: Mutex<()> = Mutex::new(());

/// The device and its queue, found once.
fn gpu() -> Option<&'static (wgpu::Device, wgpu::Queue)> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok(pair) => Some(pair),
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            None
        }
    }
}

fn renderer() -> Option<(MutexGuard<'static, ()>, WorldRenderer)> {
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    gpu().map(|(device, queue)| {
        (
            guard,
            WorldRenderer::new_for_stills(device.clone(), queue.clone()),
        )
    })
}

const WIDTH: u32 = 960;
const HEIGHT: u32 = 540;
/// Where the emitter stands.
const AT: [f64; 3] = [0.0, 0.0, 0.0];
/// The identity rotation.
const UPRIGHT: [f64; 4] = [0.0, 0.0, 0.0, 1.0];
/// Still air.
const STILL: [f32; 3] = [0.0, 0.0, 0.0];

/// Flat land of 400 m under a midday sun.
fn scene() -> (World, HeightField) {
    let mut world = World::new("field", 1);
    let terrain = Terrain {
        size_m: 400.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 12.0;
    world.environment.wind_speed_mps = 0.0;
    (world, hf)
}

/// From 7 m away, a little to the side and above, looking at a point over the emitter.
fn camera() -> Camera {
    Camera {
        position: [2.0, 2.4, 7.0],
        target: [0.0, 1.2, 0.0],
        fov_y_deg: 50.0,
    }
}

/// A preset's emitter, as a picture draws it.
fn preset_of(name: &str) -> gamecraft_world::Emitter {
    preset(name).unwrap_or_else(|| panic!("no preset {name}"))
}

/// A run that stood still from `start_s`, letting `emitter` out until `stop_s` (`None`:
/// for as long as it is listed).
fn standing(
    id: u64,
    emitter: gamecraft_world::Emitter,
    start_s: f64,
    stop_s: Option<f64>,
) -> EffectRun {
    EffectRun {
        id,
        emitter,
        start_s,
        stop_s,
        origins: vec![EffectOrigin {
            at_s: start_s,
            position: AT,
            rotation: UPRIGHT,
        }],
        capped: None,
    }
}

/// A burst at `point` at `at_s`.
fn burst(id: u64, emitter: gamecraft_world::Emitter, point: [f64; 3], at_s: f64) -> EffectRun {
    EffectRun {
        id,
        emitter,
        start_s: at_s,
        stop_s: Some(at_s),
        origins: vec![EffectOrigin {
            at_s,
            position: point,
            rotation: UPRIGHT,
        }],
        capped: None,
    }
}

fn picture(r: &mut WorldRenderer, runs: &[EffectRun], time_s: f64) -> Picture {
    r.set_particles(runs, time_s, STILL);
    r.render(&PictureRequest {
        width: WIDTH,
        height: HEIGHT,
        camera: camera(),
        time_s,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
}

fn pixel_at(p: &Picture, x: i64, y: i64) -> [f64; 3] {
    let i = ((y * i64::from(p.width) + x) * 4) as usize;
    [
        f64::from(p.rgba[i]),
        f64::from(p.rgba[i + 1]),
        f64::from(p.rgba[i + 2]),
    ]
}

fn luminance(rgb: [f64; 3]) -> f64 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

/// How many pixels differ from `b` by more than `threshold` in a channel, and their bounding
/// box (x0, y0, x1, y1); `None` when none.
fn difference(a: &Picture, b: &Picture, threshold: u8) -> Option<([i64; 4], usize)> {
    let w = a.width as usize;
    let mut bbox = [i64::MAX, i64::MAX, i64::MIN, i64::MIN];
    let mut count = 0;
    for (i, (pa, pb)) in a
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0.iter())
        .enumerate()
    {
        if (0..3).any(|k| pa[k].abs_diff(pb[k]) > threshold) {
            let (x, y) = (i % w, i / w);
            bbox = [
                bbox[0].min(x as i64),
                bbox[1].min(y as i64),
                bbox[2].max(x as i64),
                bbox[3].max(y as i64),
            ];
            count += 1;
        }
    }
    (count > 0).then_some((bbox, count))
}

fn count(a: &Picture, b: &Picture, threshold: u8) -> usize {
    difference(a, b, threshold).map_or(0, |(_, n)| n)
}

/// The most any pixel differs between two pictures, in a channel.
fn largest_difference(a: &Picture, b: &Picture) -> u8 {
    a.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0.iter())
        .map(|(pa, pb)| (0..3).map(|k| pa[k].abs_diff(pb[k])).max().unwrap_or(0))
        .max()
        .unwrap_or(0)
}

/// The distance from a pixel to a bounding box, 0 inside it.
fn distance_to(bbox: [i64; 4], (x, y): (i64, i64)) -> i64 {
    let dx = (bbox[0] - x).max(0).max(x - bbox[2]);
    let dy = (bbox[1] - y).max(0).max(y - bbox[3]);
    ((dx * dx + dy * dy) as f64).sqrt() as i64
}

/// The mean luminance of the pixels in a square of `half` pixels round a point.
fn square_mean_luminance(p: &Picture, (cx, cy): (i64, i64), half: i64) -> f64 {
    let mut sum = 0.0;
    let mut n = 0;
    for y in cy - half..=cy + half {
        for x in cx - half..=cx + half {
            if (0..i64::from(p.width)).contains(&x) && (0..i64::from(p.height)).contains(&y) {
                sum += luminance(pixel_at(p, x, y));
                n += 1;
            }
        }
    }
    sum / f64::from(n)
}

/// The pixel a point of the world is drawn at: from the camera, by the picture's field of view
/// (Y up, x to the right).
fn pixel_of(point: [f64; 3]) -> (i64, i64) {
    let cam = camera();
    let forward = {
        let f = [
            cam.target[0] - cam.position[0],
            cam.target[1] - cam.position[1],
            cam.target[2] - cam.position[2],
        ];
        let l = (f[0] * f[0] + f[1] * f[1] + f[2] * f[2]).sqrt();
        f.map(|c| c / l)
    };
    let right = [-forward[2], 0.0, forward[0]];
    let rl = (right[0] * right[0] + right[2] * right[2]).sqrt();
    let right = right.map(|c| c / rl);
    let up = [
        right[1] * forward[2] - right[2] * forward[1],
        right[2] * forward[0] - right[0] * forward[2],
        right[0] * forward[1] - right[1] * forward[0],
    ];
    let d = [
        point[0] - cam.position[0],
        point[1] - cam.position[1],
        point[2] - cam.position[2],
    ];
    let z = d[0] * forward[0] + d[1] * forward[1] + d[2] * forward[2];
    let x = d[0] * right[0] + d[1] * right[1] + d[2] * right[2];
    let y = d[0] * up[0] + d[1] * up[1] + d[2] * up[2];
    let half_h = (cam.fov_y_deg * std::f64::consts::PI / 360.0).tan() * z;
    let half_w = half_h * f64::from(WIDTH) / f64::from(HEIGHT);
    let px = (x / half_w * 0.5 + 0.5) * f64::from(WIDTH);
    let py = (0.5 - y / half_h * 0.5) * f64::from(HEIGHT);
    (px.round() as i64, py.round() as i64)
}

fn save(name: &str, p: &Picture) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out"),
        std::path::PathBuf::from,
    );
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

#[test]
fn smoke_stands_over_its_emitter_and_sparks_fly_from_a_burst() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (world, hf) = scene();
    r.sync(&world, Some(&hf));
    let plain = picture(&mut r, &[], 4.0);
    assert_eq!(r.particles_alive(), 0);

    // Smoke that has been going since before anything it lets out lives.
    let smoke = standing(1, preset_of("smoke"), -4.0, None);
    let smoky = picture(&mut r, std::slice::from_ref(&smoke), 4.0);
    let alive = r.particles_alive();
    let (bbox, smoke_px) = difference(&smoky, &plain, 12).expect("smoke is drawn");
    println!("smoke: {alive} alive, {smoke_px} px, bbox {bbox:?}");
    save("particles-smoke.png", &smoky);
    let (ex, ey) = pixel_of(AT);
    println!("emitter at pixel {ex},{ey}");
    assert!(
        alive >= 60,
        "{alive} particles: 18 a second, 3 to 6 s of life"
    );
    assert!(smoke_px >= 400, "{smoke_px} px");
    // A column: its foot is the emitter (the first particles rise from there, and the
    // ground under it is shaded), and it reaches over the emitter's height several times.
    assert!(
        ey - bbox[3] <= 24 && bbox[3] - ey <= 40,
        "foot {bbox:?} at the emitter's row {ey}"
    );
    assert!(
        ey - bbox[1] >= 120,
        "{bbox:?}: at least 120 px of column above {ey}"
    );
    // Narrower than tall, and over the emitter: the wind is still.
    let (w, h) = (bbox[2] - bbox[0], bbox[3] - bbox[1]);
    assert!(h > w, "{w} wide, {h} tall");
    assert!(
        bbox[0] <= ex + 30 && bbox[2] >= ex - 30,
        "{bbox:?} round x {ex}"
    );

    // Sparks of a burst a quarter of a second ago, thrown sideways and up: drawn over the
    // field, added to it.
    let point = [1.2, 1.0, -0.5];
    let sparks = burst(2, preset_of("sparks"), point, 3.75);
    let both = picture(&mut r, &[smoke.clone(), sparks.clone()], 4.0);
    save("particles-sparks.png", &both);
    let around = difference(&both, &smoky, 24).expect("sparks are drawn");
    println!("sparks: {} px, bbox {:?}", around.1, around.0);
    let (sx, sy) = pixel_of(point);
    println!("burst at pixel {sx},{sy}");
    assert!(around.1 >= 40, "{} px", around.1);
    // Thrown from where it burst: they have left the point itself, but not far.
    assert!(
        distance_to(around.0, (sx, sy)) <= 24,
        "{:?} is not round the burst's pixel {sx},{sy}",
        around.0
    );
    let bright =
        square_mean_luminance(&both, (sx, sy), 12) - square_mean_luminance(&smoky, (sx, sy), 12);
    println!("sparks make their square {bright} brighter");
    assert!(bright > 0.0, "{bright}");

    // Dust of a burst half a second ago on the ground: a cloud that spreads more than it
    // rises, lying over the grass.
    let ground = [-1.6, 0.05, 0.6];
    let dust = burst(4, preset_of("dust"), ground, 3.5);
    let all = picture(&mut r, &[smoke, sparks, dust], 4.0);
    save("particles-dust.png", &all);
    let cloud = difference(&all, &both, 10).expect("dust is drawn");
    let (gx, gy) = pixel_of(ground);
    println!("dust: {} px, bbox {:?}, over {gx},{gy}", cloud.1, cloud.0);
    assert!(cloud.1 >= 300, "{} px", cloud.1);
    assert!(
        distance_to(cloud.0, (gx, gy)) <= 24,
        "{:?} round {gx},{gy}",
        cloud.0
    );
    let (w, h) = (cloud.0[2] - cloud.0[0], cloud.0[3] - cloud.0[1]);
    assert!(w > h, "{w} wide, {h} tall: it settles");
    assert!(
        (cloud.0[3] - gy).abs() <= 40,
        "{:?}: its foot is on the ground at row {gy}",
        cloud.0
    );
}

#[test]
fn the_same_runs_at_the_same_clock_are_the_same_picture() {
    let Some((_guard, mut warm)) = renderer() else {
        return;
    };
    let (world, hf) = scene();
    warm.sync(&world, Some(&hf));
    let runs = vec![
        standing(1, preset_of("smoke"), -4.0, None),
        burst(2, preset_of("sparks"), [1.2, 1.0, -0.5], 3.75),
    ];
    // One renderer walks the clock; another starts cold at the tick drawn.
    let _ = picture(&mut warm, &runs, 3.0);
    let _ = picture(&mut warm, &runs, 3.5);
    let stepped = picture(&mut warm, &runs, 4.0);
    let (device, queue) = gpu().expect("the adapter was found before");
    let mut cold = WorldRenderer::new_for_stills(device.clone(), queue.clone());
    cold.sync(&world, Some(&hf));
    let cold_picture = picture(&mut cold, &runs, 4.0);
    println!(
        "stepped against cold: {} px differ, the most by {}",
        count(&stepped, &cold_picture, 2),
        largest_difference(&stepped, &cold_picture)
    );
    assert_eq!(
        count(&stepped, &cold_picture, 2),
        0,
        "a window that stepped along and a cold offscreen picture of one tick"
    );
    // And the same again.
    let again = picture(&mut cold, &runs, 4.0);
    assert_eq!(again.rgba, cold_picture.rgba);
}

#[test]
fn a_dead_burst_and_no_runs_draw_nothing() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (world, hf) = scene();
    r.sync(&world, Some(&hf));
    let plain = picture(&mut r, &[], 100.0);
    let dead = picture(
        &mut r,
        &[burst(1, preset_of("dust"), AT, 100.0 - 1000.0)],
        100.0,
    );
    assert_eq!(r.particles_alive(), 0);
    assert_eq!(count(&dead, &plain, 0), 0, "a burst whose particles died");
    let none = picture(&mut r, &[], 100.0);
    assert_eq!(none.rgba, plain.rgba);
}

#[test]
fn a_moving_emitter_leaves_its_smoke_over_the_road() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (world, hf) = scene();
    r.sync(&world, Some(&hf));
    let plain = picture(&mut r, &[], 4.0);
    let still = standing(1, preset_of("smoke"), -4.0, None);
    let smoky = picture(&mut r, std::slice::from_ref(&still), 4.0);
    let (narrow, _) = difference(&smoky, &plain, 12).expect("smoke is drawn");

    // Another run: the same smoke on a cart that came from 4.5 m to the west over the last
    // second and a half (3 m a second) and stopped: where it stood every tenth of a second.
    // (Its smoke of four seconds ago would be 11 m up by now: out of the picture.)
    let mut moving = standing(3, preset_of("smoke"), 2.5, None);
    moving.origins = (0..=15)
        .map(|k| {
            let t = 2.5 + 0.1 * f64::from(k);
            EffectOrigin {
                at_s: t,
                position: [AT[0] - 4.5 + 3.0 * (t - 2.5), AT[1], AT[2]],
                rotation: UPRIGHT,
            }
        })
        .collect();
    let trail = picture(&mut r, std::slice::from_ref(&moving), 4.0);
    save("particles-trail.png", &trail);
    let xs: Vec<f32> = r.particle_positions().iter().map(|p| p[0]).collect();
    let (lo, hi) = xs
        .iter()
        .fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(*x), b.max(*x)));
    println!("trail: {} particles, x {lo} to {hi}", xs.len());
    assert!(
        lo < -3.5 && hi > -0.5,
        "the smoke hangs over the road: x {lo} to {hi}"
    );
    let (wide, wide_px) = difference(&trail, &plain, 12).expect("the trail is drawn");
    println!("still: {narrow:?}; moving: {wide:?}, {wide_px} px");
    assert!(
        wide[2] - wide[0] > 2 * (narrow[2] - narrow[0]),
        "the moving smoke ({wide:?}) is far wider than the still ({narrow:?})"
    );
    // Young smoke, left over the last second and a half: it ends well under the top of the
    // picture, where the column of a fire that has burnt for hours goes out of it.
    assert!(wide[1] > 100, "{wide:?}");
    assert!(wide_px >= 2000, "{wide_px} px");
}
