//! A compacted track can be seen (`docs/design/soil.md`, *In a running world*): the compaction
//! scene of `gamecraft-wasmcheck` (`vehicle-compaction`), driven through the engine: a metre of
//! loose earth over 24 × 80 m of a road and the default car over it ten times. Seen from above
//! at the heap's centre, the samples the wheels compacted are drawn a little darker than the
//! loose soil round them ([`gamecraft_render::tracks`]), and nothing else changed: the same
//! ground without the track (the layer as the run left it, its compacted parts unmarked) is the
//! same picture away from the track to two levels a colour, and on the track the picture is
//! darker than the loose soil beside it by more than the threshold named below. The track is drawn again by
//! a change of the ground alone. The GPU tests skip without an adapter (and fail with
//! `GAMECRAFT_REQUIRE_GPU=1`). The test writes its pictures under `out/compacted-track/` for a
//! person to look at.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_engine::Session;
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::{HeightField, World};
use serde_json::{Value, json};
use std::sync::{Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());

/// The adapter, held for the test's whole life: the tests of this file draw one at a time.
struct Adapter {
    device: wgpu::Device,
    queue: wgpu::Queue,
    _guard: MutexGuard<'static, ()>,
}

fn adapter() -> Option<Adapter> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some(Adapter {
            device: device.clone(),
            queue: queue.clone(),
            _guard: guard,
        }),
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            None
        }
    }
}

/// The seed of the compaction scene.
const SEED: u64 = 0x434f_4d50_4143_5431;
/// Where the car stands between two passes and where a pass ends, as the scene has them.
const START_Z: f64 = 20.0;
const END_Z: f64 = -100.0;
/// The passes of the scene.
const PASSES: usize = 10;

const W: u32 = 640;
const H: u32 = 480;

/// The camera: straight down over the heap's centre (`z` −6), 26 m up. A vertical view has
/// north up, so a column of the picture is a line of `x` and a row one of `z`.
const CAMERA_HEIGHT_M: f64 = 26.0;
const CAMERA_AT_Z: f64 = -6.0;
const FOV_DEG: f64 = 60.0;

/// The track: the wheels at `x` −0.8 and 0.8 compact the samples at `x` −2, 0 and 2, whose
/// quads run from `x` −3 to 3. A margin of a metre either side for what a picture spreads.
const TRACK_HALF_M: f64 = 3.0;
const TRACK_MARGIN_M: f64 = 1.0;
/// The loose soil beside the track that no wheel went over: from 4 m to 10 m out.
const BESIDE_M: [f64; 2] = [4.0, 10.0];

/// How much darker, in levels of 255 summed over red, green and blue, the track is than the
/// loose soil beside it, on average, at the least: four levels a colour, a track a player
/// sees without being shown. Named here: the picture is compared against it, not against a
/// picture kept.
const DARKER_BY: i32 = 12;

/// How many pixels away from the track may differ by more than two levels a colour between
/// two whole builds of the same ground, and by how much at the most: the renderer's noise,
/// single pixels on the heap's slopes (4 of 307,200 by 3 levels on 2026-12-21), never a
/// hundredth of the picture.
const NOISE_PIXELS: usize = 32;
const NOISE_LEVELS: u8 = 8;

fn run(s: &mut Session, command: &str, params: Value) -> Value {
    s.run(command, &params)
        .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
}

/// The compaction scene before the run: a flat road of asphalt 128 m across at 2 m cells, a
/// metre of loose earth over 24 × 80 m of it, and the car at its start.
fn scene() -> Session {
    let mut world = World::new("compaction", SEED);
    world.materials.insert(
        "asphalt".into(),
        gamecraft_world::Material {
            spall: None,
            effect: None,
            resistance_mpa: 2.0,
            hard: false,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 0.0,
            density_kg_m3: Some(2200.0),
            wear: None,
        },
    );
    world.environment.time_of_day_h = 12.0;
    let mut s = Session::new(world);
    run(
        &mut s,
        "terrain.set",
        json!({"kind": "flat", "size_m": 128, "cell_m": 2, "height_m": 0, "material": "asphalt"}),
    );
    run(
        &mut s,
        "soil.put",
        json!({"at": [0, -6], "box_m": [24, 80], "volume_m3": 2112, "soil": "earth"}),
    );
    let tyre = |x: f64, z: f64, field: &str| json!({"position": [x, 0.0, z], "radius_m": 0.35, "tyre_pressure_kpa": 220, field: true});
    run(
        &mut s,
        "entity.add",
        json!({"name": "Car", "at": [0, START_Z], "offset_m": 0.65, "components": [
            {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0]},
            {"type": "body", "mass_kg": 1200},
            {"type": "vehicle", "brake_force_n": 10000, "wheels": [
                tyre(-0.8, -1.3, "steer"), tyre(0.8, -1.3, "steer"),
                tyre(-0.8, 1.3, "drive"), tyre(0.8, 1.3, "drive")
            ]}
        ]}),
    );
    run(&mut s, "sim.start", json!({}));
    s
}

fn car_z(s: &Session) -> f64 {
    s.current_world()
        .entities()
        .find(|e| e.name == "Car")
        .map(|e| e.position[2])
        .unwrap_or(f64::NAN)
}

/// The passes of the scene: the car stands a second, then drives over the heap ten times,
/// each pass from the same start to past the heap, set down again at the start in between.
fn passes(s: &mut Session) {
    run(s, "sim.step", json!({"ticks": 60}));
    for pass in 1..=PASSES {
        run(
            s,
            "sim.input",
            json!({"entity": "Car", "throttle": 1.0, "brake": 0.0}),
        );
        let mut ticks = 0;
        while ticks < 3600 && car_z(s) >= END_Z {
            run(s, "sim.step", json!({"ticks": 30}));
            ticks += 30;
        }
        assert!(
            car_z(s) < END_Z,
            "pass {pass}: the car did not cross the heap, it is at z {}",
            car_z(s)
        );
        if pass < PASSES {
            run(
                s,
                "sim.input",
                json!({"entity": "Car", "throttle": 0.0, "brake": 1.0}),
            );
            run(
                s,
                "entity.set",
                json!({"id": "Car", "at": [0, START_Z], "offset_m": 0.65,
                        "rotation_y_deg": 0, "pitch_deg": 0, "roll_deg": 0}),
            );
            run(s, "sim.step", json!({"ticks": 30}));
        }
    }
}

fn camera() -> Camera {
    Camera {
        position: [0.0, CAMERA_HEIGHT_M, CAMERA_AT_Z],
        target: [0.0, 0.0, CAMERA_AT_Z],
        fov_y_deg: FOV_DEG,
    }
}

fn picture(r: &mut WorldRenderer) -> Picture {
    r.render(&PictureRequest {
        width: W,
        height: H,
        camera: camera(),
        time_s: 0.0,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
}

/// The column of the picture the line `x` of the ground's centre (a metre above the road,
/// where the heap lies) is seen at, from above.
fn column(x: f64) -> i32 {
    let distance = CAMERA_HEIGHT_M - 1.0;
    let half_width = distance * (FOV_DEG / 2.0).to_radians().tan() * f64::from(W) / f64::from(H);
    (f64::from(W) / 2.0 + x / half_width * f64::from(W) / 2.0).round() as i32
}

fn save(name: &str, p: &Picture) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out/compacted-track"),
        |out| std::path::PathBuf::from(out).join("compacted-track"),
    );
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

/// The sum of the three colours of a pixel.
fn sum(p: &[u8]) -> i32 {
    i32::from(p[0]) + i32::from(p[1]) + i32::from(p[2])
}

/// The pixels of a picture, four bytes each.
fn pixels(p: &Picture) -> &[[u8; 4]] {
    p.rgba.as_chunks::<4>().0
}

/// The sum of the colours of a pixel, on average, over the pixels whose columns are in one
/// of `columns`.
fn mean_over(p: &Picture, columns: &[std::ops::Range<i32>]) -> i32 {
    let (total, n) = pixels(p)
        .iter()
        .enumerate()
        .fold((0i64, 0i64), |(total, n), (i, px)| {
            let col = (i % W as usize) as i32;
            if columns.iter().any(|c| c.contains(&col)) {
                (total + i64::from(sum(px)), n + 1)
            } else {
                (total, n)
            }
        });
    i32::try_from(total / n.max(1)).unwrap()
}

/// How much darker the pixels of the track are than those beside it, in levels of 255 summed
/// over the colours, on average.
fn darker_by(p: &Picture) -> i32 {
    let beside = [
        column(BESIDE_M[0])..column(BESIDE_M[1]),
        column(-BESIDE_M[1])..column(-BESIDE_M[0]),
    ];
    mean_over(p, &beside) - mean_over(p, std::slice::from_ref(&(column(-1.0)..column(1.0))))
}

/// The columns a pixel of the track may be in, margin included.
fn inside(i: usize) -> bool {
    let col = (i % W as usize) as i32;
    (column(-TRACK_HALF_M - TRACK_MARGIN_M)..column(TRACK_HALF_M + TRACK_MARGIN_M)).contains(&col)
}

/// How many pixels differ between two pictures by more than `threshold` in a colour, how
/// many of those lie outside the track's columns, and by how many levels the worst of those
/// differs.
fn changed(a: &Picture, b: &Picture, threshold: u8) -> (usize, usize, u8) {
    pixels(a)
        .iter()
        .zip(pixels(b))
        .enumerate()
        .filter_map(|(i, (pa, pb))| {
            let delta = (0..3).map(|k| pa[k].abs_diff(pb[k])).max()?;
            (delta > threshold).then_some((i, delta))
        })
        .fold((0, 0, 0), |(all, out, worst), (i, delta)| {
            if inside(i) {
                (all + 1, out, worst)
            } else {
                (all + 1, out + 1, worst.max(delta))
            }
        })
}

#[test]
fn a_compacted_track_is_drawn_a_little_darker_and_nothing_else_changes() {
    let Some(adapter) = adapter() else {
        return;
    };
    let mut r = WorldRenderer::new_for_stills(adapter.device.clone(), adapter.queue.clone());
    let mut s = scene();
    passes(&mut s);
    // The run left its track in the document: the scene's readings, roughly. The heap was set
    // down 0.99 m deep over its box; ten passes pack the rut's depth (the car sinks about
    // 3.5 cm into a metre of loose earth) and settle the ground by a quarter of that.
    let read = run(&mut s, "query.soil", json!({"x": 0.0, "z": CAMERA_AT_Z}));
    let (packed_m, fill_m) = (
        read["packed_m"].as_f64().unwrap(),
        read["fill_m"].as_f64().unwrap(),
    );
    assert!(packed_m > 0.03 && packed_m < 0.05, "{read}");
    assert!(fill_m < 0.99 && fill_m > 0.96, "{read}");

    // The picture with the track.
    let world = s.current_world().clone();
    let heights: HeightField = s.current_heights().unwrap().clone();
    let problems = r.sync(&world, Some(&heights));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.track_items(), 1, "the layer has compacted samples");
    assert!(
        r.track_samples_drawn() > 100,
        "{} samples",
        r.track_samples_drawn()
    );
    let with = picture(&mut r);
    save("track.png", &with);
    assert!(
        !with.rgba.iter().all(|&b| b == with.rgba[0]),
        "the picture is one colour"
    );
    // The track is darker than the loose soil beside it by more than the threshold.
    let darker = darker_by(&with);
    assert!(
        darker > DARKER_BY,
        "the track is {darker} levels darker than the soil beside it"
    );

    // The same ground without the track: the layer as the run left it, its compacted parts
    // unmarked, built whole. Away from the track the picture is the same to the pixel.
    let mut bare = world.clone();
    for sample in bare.soil.as_mut().unwrap().samples.iter_mut() {
        sample.packed_m = 0.0;
        sample.covered_m = 0.0;
    }
    r.release_world();
    let problems = r.sync(&bare, Some(&heights));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.track_items(), 0);
    let without = picture(&mut r);
    save("no-track.png", &without);
    let (all, outside, worst) = changed(&with, &without, 2);
    let strip_px = (column(TRACK_HALF_M) - column(-TRACK_HALF_M)) as usize * H as usize;
    assert!(
        all > strip_px / 2,
        "{all} pixels changed, the track is {strip_px} wide"
    );
    assert!(
        outside <= NOISE_PIXELS && worst <= NOISE_LEVELS,
        "{outside} pixels away from the track changed, the worst by {worst} levels"
    );
    // The loose soil beside the track is the same picture, and the road beyond the heap too.
    assert!(
        darker_by(&without).abs() < 4,
        "without the track both sides are alike: {}",
        darker_by(&without)
    );

    // A change of the moved ground alone (the track written again) draws the track again,
    // where it stands, and the picture is the first one's.
    let rebuilds = r.rebuild_count();
    let problems = r.sync(&world, Some(&heights));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.rebuild_count(), rebuilds, "the scene was built whole");
    assert_eq!(r.track_items(), 1);
    let again = picture(&mut r);
    let (moved, _, worst) = changed(&with, &again, 2);
    assert!(
        moved <= NOISE_PIXELS && worst <= NOISE_LEVELS,
        "the track moved on its own: {moved} pixels differ, the worst by {worst} levels"
    );

    // For a person to look at: the car set down on the track it made, seen from beside the
    // heap late in the afternoon, where the pressed soil's sheen shows. Nothing is asserted
    // of it.
    run(
        &mut s,
        "entity.set",
        json!({"id": "Car", "at": [0, -14], "offset_m": 0.65,
                "rotation_y_deg": 0, "pitch_deg": 0, "roll_deg": 0}),
    );
    let mut evening = s.current_world().clone();
    evening.environment.time_of_day_h = 17.0;
    let problems = r.sync(&evening, Some(&heights));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.track_items(), 1);
    let picture = r.render(&PictureRequest {
        width: W,
        height: H,
        camera: Camera {
            position: [16.0, 7.0, 22.0],
            target: [0.0, 1.0, -14.0],
            fov_y_deg: 50.0,
        },
        time_s: 0.0,
        exposure: None,
        shadow_filter: None,
    });
    match picture {
        Ok(p) => save("track-afternoon.png", &p),
        Err(e) => panic!("the afternoon picture: {e}"),
    }
}
