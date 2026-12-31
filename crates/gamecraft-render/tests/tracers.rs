//! A round's tracer in flight, on a real GPU, by day and at night: the numbers, not "it is
//! drawn". A rifle round with a red tracer leaves a stand (a post with a launcher on top: no
//! body in the picture) and flies 40 m; the simulation says where its streak is
//! (`gamecraft_sim::Projectile::streak`: from where the tracer ignited to its head), and the
//! picture is compared with the same picture without it:
//!
//! - the streak burns at its head and dims towards its tail, in its colour, by day against the
//!   bright sky as well as at night over the dark land;
//! - the stretch before the ignition (the first metres from the muzzle) is the plain picture;
//! - a round without a tracer draws nothing, wherever it is, and one whose tracer burnt out
//!   draws nothing either;
//! - the night is a night: its mean luminance is less than half the day's.
//!
//! The stills are `out/tracer-round-day.png` and `out/tracer-round-night.png`. The tests skip
//! with one printed line when `headless_gpu()` finds no adapter, and fail instead when
//! `GAMECRAFT_REQUIRE_GPU=1`.

// Integration tests are compiled as their own crate, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them. Picture statistics are not part of the deterministic core.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{
    Camera, Effects, Picture, PictureRequest, Tracer, TracerLook, WorldRenderer, encode_png,
    headless_gpu,
};
use gamecraft_sim::Projectile;
use gamecraft_world::{
    Component, EntityDraft, HeightField, Shape, ShapeKind, Terrain, TerrainSource, World,
};
use std::sync::{Mutex, MutexGuard, OnceLock};

/// One test at a time on the GPU: renderers are large and stills share the device.
static SERIAL: Mutex<()> = Mutex::new(());

fn renderer() -> Option<(MutexGuard<'static, ()>, WorldRenderer)> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some((
            guard,
            WorldRenderer::new_for_stills(device.clone(), queue.clone()),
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

const WIDTH: u32 = 960;
const HEIGHT: u32 = 540;

/// Where the launcher stands and where its muzzle is.
const MUZZLE: [f64; 3] = [0.0, 4.0, -0.2];
/// The tracer of the round: red, alight 5 m from the muzzle, burnt out at 300 m, 32 m long.
const RED: gamecraft_world::Tracer = gamecraft_world::Tracer {
    color: [0.9, 0.02, 0.02],
    ignite_m: 5.0,
    burnout_m: 300.0,
    length_m: Some(32.0),
    width_m: None,
    brightness_cd: None,
    min_width_px: None,
};

/// Flat land of 400 m and a stand: a post 4 m tall with a launcher's body on top, the muzzle
/// 20 cm in front of it. Nothing else.
fn stand(time_of_day_h: f64) -> (World, HeightField) {
    let mut world = World::new("stand", 1);
    let terrain = Terrain {
        size_m: 400.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = time_of_day_h;
    fn part(world: &mut World, position: [f64; 3], size: [f64; 3], color: [f32; 3]) {
        world
            .add_entity(EntityDraft {
                position,
                components: vec![Component::Shape(Shape {
                    visible: true,
                    kind: ShapeKind::Box,
                    size,
                    color,
                    solid: true,
                    ..Shape::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    part(
        &mut world,
        [0.0, 2.0, 0.0],
        [0.15, 4.0, 0.15],
        [0.25, 0.25, 0.27],
    );
    part(
        &mut world,
        [0.0, 4.0, 0.3],
        [0.05, 0.08, 1.0],
        [0.1, 0.1, 0.11],
    );
    (world, hf)
}

/// The round `flown_m` metres downrange: it left the muzzle at 800 m/s, a hair below the
/// line of flight by now (gravity), with `RED` as its tracer when `tracer`.
fn round(flown_m: f64, tracer: Option<gamecraft_world::Tracer>) -> Projectile {
    let speed = 800.0;
    let age_s = flown_m / speed;
    Projectile {
        id: 1,
        shooter: gamecraft_world::EntityId(1),
        number: 0,
        position: [
            MUZZLE[0],
            MUZZLE[1] - 0.5 * 9.81 * age_s * age_s,
            MUZZLE[2] - flown_m,
        ],
        velocity: [0.0, -9.81 * age_s, -speed],
        age_s,
        mass_kg: 0.004,
        ballistic_coefficient: 0.2,
        damage_per_joule: 1.0,
        max_flight_s: 10.0,
        diameter_mm: Some(5.56),
        penetrator: 1.0,
        tissue_depth_m: None,
        tissue_left_m: None,
        fragmentation: None,
        fragmented: false,
        turns: 0,
        round: Some("tracer".into()),
        muzzle: MUZZLE,
        tracer,
        penetration: None,
        burst: None,
        within: None,
        bursts: None,
    }
}

fn request(camera: Camera) -> PictureRequest {
    PictureRequest {
        width: WIDTH,
        height: HEIGHT,
        camera,
        time_s: 1.0,
        shadow_filter: None,
        exposure: None,
    }
}

/// The camera: 45 m to the side of the line of flight, looking up at where the round is, so
/// that the streak is drawn over the sky and the stand stands under it.
fn camera() -> Camera {
    Camera {
        position: [45.0, 1.6, -20.0],
        target: [0.0, MUZZLE[1], -22.0],
        fov_y_deg: 50.0,
    }
}

/// Where `point` falls in the picture, in pixels.
fn pixel(camera: &Camera, point: [f64; 3]) -> (i64, i64) {
    let aspect = f64::from(WIDTH) / f64::from(HEIGHT);
    let [x, y] = camera.project(point, aspect).unwrap();
    (
        ((x * 0.5 + 0.5) * f64::from(WIDTH)).round() as i64,
        ((0.5 - y * 0.5) * f64::from(HEIGHT)).round() as i64,
    )
}

/// The pixel `half` around (x, y): the mean of the channels over that square, 0 to 255 each.
fn rgb_round(p: &Picture, x: i64, y: i64, half: i64) -> [f64; 3] {
    let mut sum = [0.0; 3];
    let mut n = 0.0;
    for yy in y - half..=y + half {
        for xx in x - half..=x + half {
            let xx = xx.clamp(0, i64::from(p.width) - 1);
            let yy = yy.clamp(0, i64::from(p.height) - 1);
            let i = ((yy * i64::from(p.width) + xx) * 4) as usize;
            for k in 0..3 {
                sum[k] += f64::from(p.rgba[i + k]);
            }
            n += 1.0;
        }
    }
    sum.map(|s| s / n)
}

fn luminance(rgb: [f64; 3]) -> f64 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

/// How far apart two colours are: the greatest difference of a channel, 0 to 255.
fn color_distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|k| (a[k] - b[k]).abs()).fold(0.0, f64::max)
}

/// How red a pixel is over its other channels, 0 to 255.
fn redness(rgb: [f64; 3]) -> f64 {
    rgb[0] - 0.5 * (rgb[1] + rgb[2])
}

fn mean_luminance(p: &Picture) -> f64 {
    let mut sum = 0.0;
    for px in p.rgba.as_chunks::<4>().0.iter() {
        sum += luminance([f64::from(px[0]), f64::from(px[1]), f64::from(px[2])]);
    }
    sum / (f64::from(p.width) * f64::from(p.height))
}

/// The bounding box (x0, y0, x1, y1) of the pixels whose channels differ by more than
/// `threshold`, and how many they are; `None` when there is none.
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

/// Saves a still to `out/` at the workspace root, or to `GAMECRAFT_OUT_DIR` when set.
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

/// What one still says of the streak: printed, and asserted.
#[derive(Debug)]
struct Numbers {
    /// The plain picture's mean luminance.
    plain_luminance: f64,
    /// The differing pixels and their bounding box.
    changed: ([i64; 4], usize),
    /// Along the streak, tail to head, the colour distance to the plain picture.
    along: Vec<f64>,
    /// Along the streak, the redness in the plain picture and with the streak.
    redness: (Vec<f64>, Vec<f64>),
    /// The colour distance at the head, and the two colours there.
    head: (f64, [f64; 3], [f64; 3]),
    /// The colour distance 2 m from the muzzle (before the ignition).
    before_ignition: f64,
}

fn look_at(
    r: &mut WorldRenderer,
    world: &World,
    hf: &HeightField,
    p: Option<&Projectile>,
) -> Picture {
    r.sync(world, Some(hf));
    let req = request(camera());
    r.set_effects(&Effects::default());
    let plain = r.render(&req).unwrap();
    let Some(streak) = p.and_then(|p| p.streak(0.0)) else {
        return plain;
    };
    r.set_effects(&Effects {
        tracers: vec![Tracer {
            from: streak.from,
            to: streak.to,
            age_s: streak.age_s,
            look: TracerLook::of_round(
                streak.color,
                streak.width_m,
                streak.brightness_cd,
                streak.min_width_px,
            ),
        }],
        ..Effects::default()
    });
    r.render(&req).unwrap()
}

fn numbers(plain: &Picture, with: &Picture, p: &Projectile) -> Numbers {
    let cam = camera();
    let streak = p.streak(0.0).unwrap();
    let along = (0..=8)
        .map(|k| {
            let t = f64::from(k) / 8.0;
            let point = [
                streak.from[0] + (streak.to[0] - streak.from[0]) * t,
                streak.from[1] + (streak.to[1] - streak.from[1]) * t,
                streak.from[2] + (streak.to[2] - streak.from[2]) * t,
            ];
            let (x, y) = pixel(&cam, point);
            color_distance(rgb_round(with, x, y, 1), rgb_round(plain, x, y, 1))
        })
        .collect::<Vec<_>>();
    let redness = (
        (0..=8)
            .map(|k| {
                let (x, y) = pixel(&cam, mix(streak.from, streak.to, f64::from(k) / 8.0));
                redness(rgb_round(plain, x, y, 1))
            })
            .collect(),
        (0..=8)
            .map(|k| {
                let (x, y) = pixel(&cam, mix(streak.from, streak.to, f64::from(k) / 8.0));
                redness(rgb_round(with, x, y, 1))
            })
            .collect::<Vec<_>>(),
    );
    let (hx, hy) = pixel(&cam, streak.to);
    let head_plain = rgb_round(plain, hx, hy, 1);
    let head_with = rgb_round(with, hx, hy, 1);
    let (bx, by) = pixel(&cam, [MUZZLE[0], MUZZLE[1], MUZZLE[2] - 2.0]);
    Numbers {
        plain_luminance: mean_luminance(plain),
        changed: difference(plain, with, 12).expect("the streak changes the picture"),
        along,
        redness,
        head: (color_distance(head_with, head_plain), head_plain, head_with),
        before_ignition: color_distance(rgb_round(with, bx, by, 1), rgb_round(plain, bx, by, 1)),
    }
}

fn mix(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[test]
fn a_round_s_tracer_burns_in_its_color_by_day_and_at_night() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let cam = camera();
    let mut nights = Vec::new();
    for (name, hour) in [("day", 14.0), ("night", 0.0)] {
        let (world, hf) = stand(hour);
        let p = round(40.0, Some(RED));
        let plain = look_at(&mut r, &world, &hf, None);
        let with = look_at(&mut r, &world, &hf, Some(&p));
        save(&format!("tracer-round-{name}-plain.png"), &plain);
        save(&format!("tracer-round-{name}.png"), &with);
        let n = numbers(&plain, &with, &p);
        println!("{name}: {n:#?}");
        nights.push(n.plain_luminance);

        // The streak is where the simulation says: from the ignition to the head.
        let streak = p.streak(0.0).unwrap();
        // A streak's length behind the head (32 m), so from 8 m out: the ignition (5 m) is
        // nearer the muzzle than that.
        // (Its length is along the path, which falls a hair: micrometres along z.)
        assert!(
            (streak.from[2] - (MUZZLE[2] - 8.0)).abs() < 1e-4,
            "a streak behind the head"
        );
        assert!(
            (streak.to[2] - p.position[2]).abs() < 1e-9,
            "up to the head"
        );
        let (fx, fy) = pixel(&cam, streak.from);
        let (tx, ty) = pixel(&cam, streak.to);
        let [x0, y0, x1, y1] = n.changed.0;
        let slack = 8;
        let (left, right) = (fx.min(tx), fx.max(tx));
        assert!(
            x0 >= left - slack
                && x1 <= right + slack
                && (y0 - fy.min(ty)).abs() <= slack
                && (y1 - fy.max(ty)).abs() <= slack,
            "{name}: the changed pixels {x0}..{x1} and {y0}..{y1} are on the streak \
             ({fx},{fy})..({tx},{ty})"
        );
        // From the head over most of its length: the tail's end has faded to nothing.
        let head_gap = if tx > fx { x1 - tx } else { x0 - tx };
        assert!(
            head_gap.abs() <= slack,
            "{name}: up to the head: {x0}..{x1}"
        );
        assert!(
            (x1 - x0) * 10 >= (right - left) * 6,
            "{name}: over most of its length: {x0}..{x1} of {left}..{right}"
        );
        // It burns at its head, in its colour, and dims from there to the tail.
        let dims = [8, 5, 3, 0].map(|k| n.along[k]);
        assert!(
            dims.windows(2).all(|w| w[0] > w[1]) && dims[1] >= 15.0,
            "{name}: from the head to the tail: {:?}",
            n.along
        );
        let redder = (4..=8)
            .filter(|k| n.redness.1[*k] >= n.redness.0[*k] + 15.0)
            .count();
        assert_eq!(redder, 5, "{name}: the streak is red: {:?}", n.redness);
        assert!(n.head.0 >= 40.0, "{name}: the head differs: {:?}", n.head);
        assert!(
            n.before_ignition < 12.0,
            "{name}: nothing shows before the ignition: {}",
            n.before_ignition
        );
        assert!(n.changed.1 >= 150, "{name}: {} pixels", n.changed.1);

        // A round without a tracer shows nothing, wherever it is; a tracer that burnt out
        // shows nothing either. The picture is the plain one, pixel for pixel.
        // (340 m: 320 is less than a streak past the burnout, where the tail is still alight.)
        for silent in [round(40.0, None), round(340.0, Some(RED))] {
            assert_eq!(silent.streak(0.0), None);
        }
        let none = look_at(&mut r, &world, &hf, Some(&round(40.0, None)));
        let burnt = look_at(&mut r, &world, &hf, Some(&round(340.0, Some(RED))));
        assert_eq!(difference(&plain, &none, 2), None);
        assert_eq!(difference(&plain, &burnt, 2), None);
    }
    // The night is a night.
    println!("day mean luminance {}, night {}", nights[0], nights[1]);
    assert!(nights[1] < 0.5 * nights[0], "{nights:?}");
}

/// A shot of a launcher that names no round keeps the warm streak of before: in the default
/// look (`color: None`), reaching back from the head by what the round flies in
/// `TRACER_STREAK_S` (the default of a tracer that says none), and only what has flown while
/// it is younger than that; half a tick after its last tick it is drawn half a tick ahead.
#[test]
fn a_launcher_s_own_shot_keeps_its_streak() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (world, hf) = stand(14.0);
    let own = |flown_m: f64| {
        let mut p = round(flown_m, None);
        p.round = None;
        p
    };
    let p = own(60.0);
    let streak = p.streak(0.0).unwrap();
    assert_eq!(streak.color, None);
    // The default streak behind the head, up to the head.
    let back = 800.0 * gamecraft_world::TRACER_STREAK_S;
    assert!((streak.from[2] - (p.position[2] + back)).abs() < 1e-9);
    assert!((streak.to[2] - p.position[2]).abs() < 1e-9);
    let ahead = p.streak(0.5 * gamecraft_sim::DT).unwrap();
    assert!(ahead.to[2] < streak.to[2] && ahead.age_s > streak.age_s);
    // A young round shows only what has flown: from the muzzle to its head.
    let young = own(1.0).streak(0.0).unwrap();
    assert!((young.from[2] - MUZZLE[2]).abs() < 1e-9, "from the muzzle");
    assert!(
        (young.to[2] - (MUZZLE[2] - 1.0)).abs() < 1e-9,
        "to the head"
    );
    let plain = look_at(&mut r, &world, &hf, None);
    let with = look_at(&mut r, &world, &hf, Some(&p));
    save("tracer-own-shot.png", &with);
    let changed = difference(&plain, &with, 12).expect("the own streak changes the picture");
    println!("own streak: {changed:?}");
    assert!(changed.1 >= 150);
}
