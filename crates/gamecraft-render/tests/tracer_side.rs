//! A round's tracer crossing the view from the side, on a real GPU: the numbers, not "it is
//! drawn" (`docs/design/ballistics.md`, *How a tracer looks*). A plain; rounds at 850 m/s fly
//! 1.5 m over the ground from left to right, crossing the view, and one flies straight away;
//! each leaves the streak the simulation gives a tracer at the engine's defaults (a card that
//! says no length, width or brightness; and a shot that names no round, the warm one).
//!
//! **The gate runs** `a_tracer_crossing_at_fifty_metres_is_a_line_to_the_eye_by_day`: what the
//! eye sees of a tracer crossing 50 m off by day, as the eye sums the frames of a tenth of a
//! second (each frame draws the streak where the round is, and the next a frame's flight on),
//! in a window of 60 and of 144 frames a second against the simulation's 60 ticks, from one
//! eye, 12 m up and 12 degrees down, at 720p, in the default look and in a colour: the streak
//! stands out over three quarters of its burning head by 12 of 255 and over half of it by 24.
//! The same measure on the streak of one tick's flight, the default until 2026-12-27, fails
//! it: that is the proof of the cause, kept. And `a_thicker_tracer_is_a_thicker_line`: one
//! still pair of a card's `min_width_px`.
//!
//! **Ignored, for a survey** (each with how to run it): the stills of every eye, size and hour
//! that found the cause, and the eye's sum from every eye and at 1440p.
//!
//! The stills are `out/tracer-side-*.png`. The tests skip with one printed line when
//! `headless_gpu()` finds no adapter, and fail instead when `GAMECRAFT_REQUIRE_GPU=1`.

// Integration tests are compiled as their own crate, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them. Picture statistics are not part of the deterministic core.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation
)]

use gamecraft_render::{
    Camera, Effects, Picture, PictureRequest, Tracer, TracerLook, WorldRenderer, encode_png,
    headless_gpu,
};
use gamecraft_sim::Projectile;
use gamecraft_world::{HeightField, Terrain, TerrainSource, Tracer as Card, World};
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

/// The least difference of a channel, of 255, for a pixel to stand out from the picture
/// without the tracer.
const SEEN: u8 = 12;
/// The room a case is measured in round its streak, pixels of a picture 720 high: the glow of
/// a head at night is 20.
const ROOM_PX: i64 = 24;
/// The share of a streak, from its head, that burns (`gamecraft_render::FIRE_HEAD_SHARE`).
const HEAD_SHARE: f64 = 0.25;
/// What a viewer calls a line by day: the burning head of a streak stands out by this much,
/// of 255, in what the eye sums.
const A_LINE: u8 = 24;
/// About how long the eye sums what it is shown, seconds (Burr, *Motion smear*, 1980).
const EYE_S: f64 = 0.1;

/// The speed of the rounds, metres a second.
const SPEED_MPS: f64 = 850.0;
/// How high they fly over the ground, metres.
const FLIGHT_M: f64 = 1.5;
/// How far the head of a case's round is from its muzzle: it is long alight.
const FLOWN_M: f64 = 100.0;
/// The colour of the tracer that has one: red, linear RGB.
const RED: [f64; 3] = [0.9, 0.02, 0.02];

/// A round in flight: where its head is and which way it flies.
struct Case {
    name: &'static str,
    head: [f64; 3],
    way: [f64; 3],
}

fn cases() -> Vec<Case> {
    let across = |name: &'static str, x: f64, z: f64| Case {
        name,
        head: [x, FLIGHT_M, z],
        way: [1.0, 0.0, 0.0],
    };
    vec![
        across("cross-20", 7.0, -20.0),
        across("cross-50", 7.0, -50.0),
        across("cross-150", 7.0, -150.0),
        across("cross-400", 100.0, -400.0),
        Case {
            name: "away-300",
            head: [0.0, FLIGHT_M, -300.0],
            way: [0.0, 0.0, -1.0],
        },
    ]
}

impl Case {
    /// The round `ahead_s` seconds after the moment its head is where the case says.
    fn round(&self, card: Option<&Card>, ahead_s: f64) -> Projectile {
        let [wx, wy, wz] = self.way;
        let velocity = [wx * SPEED_MPS, wy * SPEED_MPS, wz * SPEED_MPS];
        let age_s = FLOWN_M / SPEED_MPS;
        Projectile {
            id: 1,
            shooter: gamecraft_world::EntityId(1),
            number: 0,
            position: [
                self.head[0] + velocity[0] * ahead_s,
                self.head[1] + velocity[1] * ahead_s,
                self.head[2] + velocity[2] * ahead_s,
            ],
            velocity,
            age_s: age_s + ahead_s,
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
            // A shot that names no round keeps the warm streak; one with a card has its own.
            round: card.is_some().then(|| "tracer".to_owned()),
            muzzle: [
                self.head[0] - velocity[0] * age_s,
                self.head[1] - velocity[1] * age_s,
                self.head[2] - velocity[2] * age_s,
            ],
            tracer: card.cloned(),
            penetration: None,
            burst: None,
            within: None,
            bursts: None,
        }
    }

    /// The streak the simulation draws of the round with `card` (the look `look_of` makes of
    /// the simulation's streak), `ahead_s` after the case's moment; `None` when nothing shows.
    fn streak(
        &self,
        card: Option<&Card>,
        look_of: &impl Fn(&gamecraft_sim::Streak) -> TracerLook,
        ahead_s: f64,
    ) -> Option<Tracer> {
        self.round(card, ahead_s).streak(0.0).map(|s| Tracer {
            from: s.from,
            to: s.to,
            age_s: s.age_s,
            look: look_of(&s),
        })
    }
}

/// A round's card at the engine's defaults: alight from the muzzle, red when `color` is some.
fn card(color: Option<[f64; 3]>) -> Card {
    Card {
        color: color.unwrap_or([1.0, 1.0, 1.0]),
        ignite_m: 0.0,
        burnout_m: 2000.0,
        length_m: None,
        width_m: None,
        brightness_cd: None,
        min_width_px: None,
    }
}

/// How a look is made of the streak the simulation draws.
type LookOf = fn(&gamecraft_sim::Streak) -> TracerLook;

/// A look: its name, the card its rounds fly with (none: a shot that names no round, warm)
/// and the look the simulation's streak is drawn in.
struct Look {
    name: &'static str,
    card: Option<Card>,
    of: LookOf,
}

/// The looks: the default one (the engine's defaults, warm) and a red one.
fn looks() -> Vec<Look> {
    fn of(streak: &gamecraft_sim::Streak) -> TracerLook {
        TracerLook::of_round(
            streak.color,
            streak.width_m,
            streak.brightness_cd,
            streak.min_width_px,
        )
    }
    vec![
        Look {
            name: "default",
            card: None,
            of,
        },
        Look {
            name: "red",
            card: Some(card(Some(RED))),
            of,
        },
    ]
}

/// The eyes that look: by name, where each stands (level, looking along -Z). The window's
/// field of view.
fn cameras() -> Vec<(&'static str, Camera)> {
    let level = |height: f64| Camera {
        position: [0.0, height, 0.0],
        target: [0.0, height, -20.0],
        fov_y_deg: 70.0,
    };
    vec![
        (
            "raised",
            Camera {
                position: [0.0, 12.0, 0.0],
                target: [0.0, 12.0 - 20.0 * 12.0_f64.to_radians().tan(), -20.0],
                fov_y_deg: 70.0,
            },
        ),
        ("eye", level(1.6)),
        ("lying", level(0.3)),
    ]
}

/// A plain of a kilometre, nothing on it.
fn land(time_of_day_h: f64) -> (World, HeightField) {
    let mut world = World::new("plain", 1);
    let terrain = Terrain {
        size_m: 1000.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = time_of_day_h;
    (world, hf)
}

fn request(size: (u32, u32), camera: &Camera) -> PictureRequest {
    PictureRequest {
        width: size.0,
        height: size.1,
        camera: *camera,
        time_s: 1.0,
        shadow_filter: None,
        exposure: None,
    }
}

/// Where `point` falls in the picture, in pixels (x right, y down).
fn pixel_of(size: (u32, u32), camera: &Camera, point: [f64; 3]) -> (f64, f64) {
    let aspect = f64::from(size.0) / f64::from(size.1);
    let [x, y] = camera.project(point, aspect).unwrap();
    (
        (x * 0.5 + 0.5) * f64::from(size.0),
        (0.5 - y * 0.5) * f64::from(size.1),
    )
}

fn at(p: &Picture, x: i64, y: i64) -> [u8; 4] {
    let x = x.clamp(0, i64::from(p.width) - 1);
    let y = y.clamp(0, i64::from(p.height) - 1);
    let i = ((y * i64::from(p.width) + x) * 4) as usize;
    [p.rgba[i], p.rgba[i + 1], p.rgba[i + 2], p.rgba[i + 3]]
}

/// How far two pixels are apart: the greatest difference of a channel, 0 to 255.
fn contrast(a: [u8; 4], b: [u8; 4]) -> u8 {
    (0..3).map(|k| a[k].abs_diff(b[k])).fold(0, u8::max)
}

fn rgb(c: [u8; 4]) -> [f64; 3] {
    [f64::from(c[0]), f64::from(c[1]), f64::from(c[2])]
}

/// What one streak's picture says, against a contrast of `seen` and more.
#[derive(Debug)]
struct Seen {
    /// The streak's length in pixels.
    length_px: f64,
    /// From the head on, over how many pixels it stands out by `seen`.
    line_px: f64,
    /// The pixels round it that stand out by `seen`, and the most and the mean they differ.
    pixels: usize,
    peak: u8,
    mean: f64,
    /// What is behind the middle of the streak, without and with the tracer.
    behind: ([f64; 3], [f64; 3]),
    /// The box the pixels were counted in.
    box_px: [i64; 4],
}

/// What the streak from `tail` to `head` (world metres) does in `with` against `plain`, where
/// a pixel stands out by `seen`.
fn measure(
    plain: &Picture,
    with: &Picture,
    size: (u32, u32),
    camera: &Camera,
    tail: [f64; 3],
    head: [f64; 3],
    seen: u8,
) -> Seen {
    let scale = f64::from(size.1) / 720.0;
    let (hx, hy) = pixel_of(size, camera, head);
    let (tx, ty) = pixel_of(size, camera, tail);
    let length_px = (tx - hx).hypot(ty - hy);
    // Along the streak from the head, a pixel a step: the most that stands out in the 3 pixels
    // round the line (a streak is two wide, and does not centre on a pixel).
    let steps = length_px.ceil().max(1.0) as usize;
    let mut line_px = 0.0;
    for k in 0..steps {
        let t = k as f64 / steps as f64;
        let x = (hx + (tx - hx) * t).round() as i64;
        let y = (hy + (ty - hy) * t).round() as i64;
        let most = (-1..=1)
            .flat_map(|dy| (-1..=1).map(move |dx| (dx, dy)))
            .map(|(dx, dy)| contrast(at(with, x + dx, y + dy), at(plain, x + dx, y + dy)))
            .fold(0, u8::max);
        if most < seen {
            break;
        }
        line_px += 1.0;
    }
    let room = (ROOM_PX as f64 * scale).round() as i64;
    let box_px = [
        (hx.min(tx).floor() as i64 - room).max(0),
        (hy.min(ty).floor() as i64 - room).max(0),
        (hx.max(tx).ceil() as i64 + room).min(i64::from(size.0) - 1),
        (hy.max(ty).ceil() as i64 + room).min(i64::from(size.1) - 1),
    ];
    let (mut pixels, mut peak, mut sum) = (0usize, 0u8, 0u64);
    for y in box_px[1]..=box_px[3] {
        for x in box_px[0]..=box_px[2] {
            let c = contrast(at(with, x, y), at(plain, x, y));
            if c >= seen {
                pixels += 1;
                peak = peak.max(c);
                sum += u64::from(c);
            }
        }
    }
    let (mx, my) = (
        ((hx + tx) * 0.5).round() as i64,
        ((hy + ty) * 0.5).round() as i64,
    );
    Seen {
        length_px,
        line_px,
        pixels,
        peak,
        mean: if pixels == 0 {
            0.0
        } else {
            sum as f64 / pixels as f64
        },
        behind: (rgb(at(plain, mx, my)), rgb(at(with, mx, my))),
        box_px,
    }
}

/// What a measurement says, in a line.
fn said(seen: &Seen) -> String {
    let (plain, lit) = &seen.behind;
    format!(
        "{} px long, {} of them stand out from the head on; {} px in all, the most by {}, the \
         mean by {:.0}; behind the middle of the streak {plain:?} without it, {lit:?} with",
        seen.length_px, seen.line_px, seen.pixels, seen.peak, seen.mean
    )
}

/// Saves a still to `out/` at the workspace root, or to `GAMECRAFT_OUT_DIR` when set.
fn save(name: &str, rgba: &[u8], width: u32, height: u32) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out"),
        std::path::PathBuf::from,
    );
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(rgba, width, height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

/// The part of `p` in `box_px` (x0, y0, x1, y1), nearest pixels, grown `zoom` times.
fn crop(p: &Picture, box_px: [i64; 4], zoom: u32) -> (u32, u32, Vec<u8>) {
    let (x0, y0, x1, y1) = (
        box_px[0].clamp(0, i64::from(p.width) - 1),
        box_px[1].clamp(0, i64::from(p.height) - 1),
        box_px[2].clamp(0, i64::from(p.width) - 1),
        box_px[3].clamp(0, i64::from(p.height) - 1),
    );
    let (w, h) = ((x1 - x0 + 1) as u32, (y1 - y0 + 1) as u32);
    let (zw, zh) = (w * zoom, h * zoom);
    let mut out = vec![0u8; (zw * zh * 4) as usize];
    for y in 0..zh {
        for x in 0..zw {
            let from = ((y0 + i64::from(y / zoom)) * i64::from(p.width) + x0 + i64::from(x / zoom))
                as usize
                * 4;
            let to = ((y * zw + x) * 4) as usize;
            out[to..to + 4].copy_from_slice(&p.rgba[from..from + 4]);
        }
    }
    (zw, zh, out)
}

/// The strips of the plain picture over the two with a tracer, a grey gap between them.
fn strip(rows: Vec<(u32, u32, Vec<u8>)>) -> (u32, u32, Vec<u8>) {
    let w = rows[0].0;
    let gap = 2;
    let h = rows.iter().map(|r| r.1).sum::<u32>() + gap * (rows.len() as u32 - 1);
    let mut out = vec![0u8; (w * h * 4) as usize];
    let mut y0 = 0u32;
    for (index, (rw, rh, rgba)) in rows.iter().enumerate() {
        let (rw, rh) = (*rw, *rh);
        for y in 0..rh {
            let from = ((y * rw) * 4) as usize;
            let to = (((y0 + y) * w) * 4) as usize;
            out[to..to + (rw * 4) as usize].copy_from_slice(&rgba[from..from + (rw * 4) as usize]);
        }
        y0 += rh;
        if index + 1 < rows.len() {
            for pixel in out[(y0 * w * 4) as usize..((y0 + gap) * w * 4) as usize]
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
            {
                pixel.copy_from_slice(&[128, 128, 128, 255]);
            }
            y0 += gap;
        }
    }
    (w, h, out)
}

/// The window round a streak for its strip: at least 240 by 120 pixels of a picture 720 high,
/// round the box its pixels were counted in.
fn window(seen: &Seen, size: (u32, u32)) -> [i64; 4] {
    let scale = f64::from(size.1) / 720.0;
    let (half_w, half_h) = (
        (120.0 * scale).round() as i64,
        (60.0 * scale).round() as i64,
    );
    let mid_x = (seen.box_px[0] + seen.box_px[2]) / 2;
    let mid_y = (seen.box_px[1] + seen.box_px[3]) / 2;
    [
        (mid_x - half_w).max(0),
        (mid_y - half_h).max(0),
        (mid_x + half_w).min(i64::from(size.0) - 1),
        (mid_y + half_h).min(i64::from(size.1) - 1),
    ]
}

fn zoom_of(box_px: [i64; 4]) -> u32 {
    let width = box_px[2] - box_px[0];
    if width < 400 {
        3
    } else if width < 640 {
        2
    } else {
        1
    }
}

/// A tracer crossing the view from the side is a line in a still, by day and at night, at 720p
/// and at 1440p, in the default look and in a colour, from wherever the eye stands: from its
/// head on it stands out from what is behind it over its burning head at least (a quarter of
/// the streak), at 20, 50, 150 and 400 m; one flying away stays a point that stands out.
///
/// A survey: it found that a still shows the default tracer as a line everywhere, so the cause
/// of "no line" was elsewhere (the eye's sum: the gate's test). It draws 134 stills and takes
/// minutes; run it with
/// `cargo test -p gamecraft-render --test tracer_side -- --ignored a_survey --nocapture`.
#[test]
#[ignore = "a survey of every eye, size and hour: run with `cargo test -p gamecraft-render --test tracer_side -- --ignored a_survey --nocapture`"]
fn a_survey_of_a_tracer_crossing_the_view_in_a_still_by_day_and_at_night() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let mut wrong = Vec::new();
    for (eye, camera) in cameras() {
        for (size_name, size) in [("720p", (1280, 720)), ("1440p", (2560, 1440))] {
            for (day, hour) in [("day", 14.0), ("night", 0.0)] {
                let (world, hf) = land(hour);
                r.sync(&world, Some(&hf));
                r.set_effects(&Effects::default());
                let plain = r.render(&request(size, &camera)).unwrap();
                let ev = r.picture_exposure(camera.position, None);
                save(
                    &format!("tracer-side-{eye}-{size_name}-{day}-plain.png"),
                    &plain.rgba,
                    plain.width,
                    plain.height,
                );
                println!("{eye} {size_name} {day}: exposure EV {ev:.1}");
                let mut with = Vec::new();
                for look in &looks() {
                    let tracers = cases()
                        .iter()
                        .filter_map(|c| c.streak(look.card.as_ref(), &look.of, 0.0))
                        .collect();
                    r.set_effects(&Effects {
                        tracers,
                        ..Effects::default()
                    });
                    let picture = r.render(&request(size, &camera)).unwrap();
                    save(
                        &format!("tracer-side-{eye}-{size_name}-{day}-{}.png", look.name),
                        &picture.rgba,
                        picture.width,
                        picture.height,
                    );
                    with.push((look.name, look.card.clone(), picture));
                }
                for case in &cases() {
                    let mut box_px = None;
                    for (look_name, card, picture) in &with {
                        let streak = case
                            .streak(card.as_ref(), &|_| TracerLook::DEFAULT, 0.0)
                            .expect("a streak at the defaults");
                        let seen =
                            measure(&plain, picture, size, &camera, streak.from, streak.to, SEEN);
                        println!(
                            "{eye} {size_name} {day} {} {look_name}: {}",
                            case.name,
                            said(&seen)
                        );
                        let scale = f64::from(size.1) / 720.0;
                        let head = HEAD_SHARE * seen.length_px;
                        let least = match case.name {
                            "away-300" => 3.0 * scale * scale,
                            _ => head.max(2.0 * scale),
                        };
                        let stands = match case.name {
                            "away-300" => seen.pixels as f64,
                            _ => seen.line_px,
                        };
                        if stands < least {
                            wrong.push(format!(
                                "{eye} {size_name} {day} {} {look_name}: {stands:.0} px stand \
                                 out, less than {least:.1}",
                                case.name
                            ));
                        }
                        if box_px.is_none() {
                            box_px = Some(window(&seen, size));
                        }
                    }
                    let box_px = box_px.unwrap_or([0, 0, 1, 1]);
                    let zoom = zoom_of(box_px);
                    let mut rows = vec![crop(&plain, box_px, zoom)];
                    for (_, _, picture) in &with {
                        rows.push(crop(picture, box_px, zoom));
                    }
                    let (w, h, rgba) = strip(rows);
                    save(
                        &format!("tracer-side-{eye}-{size_name}-{day}-{}.png", case.name),
                        &rgba,
                        w,
                        h,
                    );
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A byte of the picture's curve to light, 0 to 1 (IEC 61966-2-1).
fn to_light(byte: u8) -> f64 {
    let v = f64::from(byte) / 255.0;
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// Light, 0 to 1, to a byte of the picture's curve.
fn to_byte(light: f64) -> u8 {
    let v = if light <= 0.003_130_8 {
        12.92 * light
    } else {
        1.055 * light.powf(1.0 / 2.4) - 0.055
    };
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// What the eye is shown of `case`'s round over [`EYE_S`] in a window of `fps` frames a second,
/// the simulation ticking 60 times a second as the window draws it: the head where the window
/// puts it between the ticks, a streak behind it; the frames summed in light. The streak the
/// middle frame draws is answered with it, to measure along.
fn summed(
    r: &mut WorldRenderer,
    size: (u32, u32),
    camera: &Camera,
    case: &Case,
    card: Option<&Card>,
    look_of: &impl Fn(&gamecraft_sim::Streak) -> TracerLook,
    fps: f64,
) -> (Picture, Tracer) {
    let frames = (EYE_S * fps).round() as usize;
    let mut light = vec![0.0; (size.0 as usize * size.1 as usize * 3).max(1)];
    let mut middle = None;
    for frame in 0..frames {
        let at_s = frame as f64 / fps;
        let streak = case.streak(card, look_of, at_s).expect("a streak");
        r.set_effects(&Effects {
            tracers: vec![streak],
            ..Effects::default()
        });
        let picture = r.render(&request(size, camera)).unwrap();
        if frame == frames / 2 {
            middle = Some(streak);
        }
        for (pixel, bytes) in light
            .as_chunks_mut::<3>()
            .0
            .iter_mut()
            .zip(picture.rgba.as_chunks::<4>().0)
        {
            for k in 0..3 {
                pixel[k] += to_light(bytes[k]) / frames as f64;
            }
        }
    }
    let mut rgba = Vec::with_capacity(light.len() / 3 * 4);
    for pixel in light.as_chunks::<3>().0 {
        rgba.extend_from_slice(&[to_byte(pixel[0]), to_byte(pixel[1]), to_byte(pixel[2]), 255]);
    }
    // The plain picture's size and statistics, with the summed light.
    r.set_effects(&Effects::default());
    let mut plain = r.render(&request(size, camera)).unwrap();
    plain.rgba = rgba;
    (plain, middle.expect("a middle frame"))
}

/// What the eye sums of `case`'s round over [`EYE_S`] at `fps` frames a second, and the streak
/// its middle frame draws, with the plain picture beside: measured, and said.
fn eye_sums(
    r: &mut WorldRenderer,
    size: (u32, u32),
    camera: &Camera,
    case: &Case,
    look: &Look,
    fps: f64,
    name: &str,
) -> (Seen, Seen) {
    let (world, hf) = land(14.0);
    r.sync(&world, Some(&hf));
    r.set_effects(&Effects::default());
    let plain = r.render(&request(size, camera)).unwrap();
    let (sum, streak) = summed(r, size, camera, case, look.card.as_ref(), &look.of, fps);
    let faint = measure(&plain, &sum, size, camera, streak.from, streak.to, SEEN);
    let seen = measure(&plain, &sum, size, camera, streak.from, streak.to, A_LINE);
    println!(
        "{name}, by {SEEN}: {}; by {A_LINE}: {}",
        said(&faint),
        said(&seen)
    );
    let window = window(&seen, size);
    let zoom = zoom_of(window);
    let (w, h, rgba) = strip(vec![crop(&plain, window, zoom), crop(&sum, window, zoom)]);
    save(name, &rgba, w, h);
    (faint, seen)
}

/// Whether the head of a streak stands out in what the eye sums: over three quarters of the
/// burning head ([`HEAD_SHARE`] of the streak) by [`SEEN`], and over half of it by [`A_LINE`];
/// what fell short, for the message.
fn head_stands_out(length_px: f64, faint: &Seen, seen: &Seen) -> Vec<String> {
    let head = HEAD_SHARE * length_px;
    [(SEEN, faint.line_px, 0.75), (A_LINE, seen.line_px, 0.5)]
        .into_iter()
        .filter_map(|(name, line, share)| {
            let least = share * head;
            (line < least).then(|| {
                format!(
                    "{line:.0} of {head:.0} px of the head stand out by {name}, less than {least:.0}"
                )
            })
        })
        .collect()
}

/// A tracer crossing at 50 m by day is a line to the eye: in the tenth of a second the eye
/// sums, in a window of 60 and of 144 frames a second against the simulation's 60 ticks, its
/// burning head stands out from what is behind it over three quarters of its length by
/// [`SEEN`] and over half of it by [`A_LINE`], from an eye 12 m up, at 720p, in the default look
/// and in a colour. The same measure on the streak of one tick's flight, the default until
/// 2026-12-27 (what a card's `length_m` of a tick's flight still draws), fails it: a point of
/// the picture was lit for a sixtieth of the eye's tenth. The stills are
/// `out/tracer-side-summed-<fps>fps-day-<default|red>.png` and `-one-tick.png`.
#[test]
fn a_tracer_crossing_at_fifty_metres_is_a_line_to_the_eye_by_day() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let case = cases().into_iter().find(|c| c.name == "cross-50").unwrap();
    let cameras = cameras();
    let camera = &cameras
        .iter()
        .find(|(name, _)| *name == "raised")
        .unwrap()
        .1;
    let size = (1280, 720);
    let mut wrong = Vec::new();
    let mut one_tick_wrong = Vec::new();
    for fps in [60.0, 144.0] {
        for look in &looks() {
            let (faint, seen) = eye_sums(
                &mut r,
                size,
                camera,
                &case,
                look,
                fps,
                &format!("tracer-side-summed-{fps}fps-day-{}.png", look.name),
            );
            wrong.extend(
                head_stands_out(seen.length_px, &faint, &seen)
                    .into_iter()
                    .map(|w| format!("{fps} fps {}: {w}", look.name)),
            );
        }
        // Red, kept: the streak of one tick's flight fails the same measure.
        let short = Look {
            name: "one-tick",
            card: Some(Card {
                length_m: Some(SPEED_MPS * gamecraft_sim::DT),
                ..card(Some(RED))
            }),
            of: looks()[1].of,
        };
        let (faint, seen) = eye_sums(
            &mut r,
            size,
            camera,
            &case,
            &short,
            fps,
            &format!("tracer-side-summed-{fps}fps-day-one-tick.png"),
        );
        one_tick_wrong.extend(head_stands_out(seen.length_px, &faint, &seen));
    }
    assert!(
        !one_tick_wrong.is_empty(),
        "the streak of one tick stands out as a line: the measure proves nothing: {one_tick_wrong:?}"
    );
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The eye's sum from every eye and at 1440p too: a survey round the gate's test, run with
/// `cargo test -p gamecraft-render --test tracer_side -- --ignored every_eye --nocapture`.
/// A standing eye and 1440p hold the gate's measure. The lying eye, whose streaks cross the
/// pale sky of a day's exposure, holds it by 12 of 255 only: by 24 the head stands out over
/// 3 of 146 pixels (0 in red). Against the sky a tracer of 500 cd has the less contrast (in a
/// still too: 87 over 134 over grass), and the eye's sum halves it again. Left as measured:
/// a thicker line there is `min_width_px`'s or `brightness_cd`'s to give, not the length's.
#[test]
#[ignore = "the eye's sum from every eye and at 1440p: run with `cargo test -p gamecraft-render --test tracer_side -- --ignored every_eye --nocapture`"]
fn a_tracer_crossing_at_fifty_metres_is_a_line_to_the_eye_from_every_eye() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let case = cases().into_iter().find(|c| c.name == "cross-50").unwrap();
    let cameras = cameras();
    let mut wrong = Vec::new();
    for (fps, eye, size_name, size) in [
        (60.0, "eye", "720p", (1280, 720)),
        (144.0, "eye", "720p", (1280, 720)),
        (60.0, "raised", "1440p", (2560, 1440)),
        (60.0, "lying", "720p", (1280, 720)),
    ] {
        let camera = &cameras.iter().find(|(name, _)| *name == eye).unwrap().1;
        for look in &looks() {
            let (faint, seen) = eye_sums(
                &mut r,
                size,
                camera,
                &case,
                look,
                fps,
                &format!(
                    "tracer-side-summed-{fps}fps-{eye}-{size_name}-day-{}.png",
                    look.name
                ),
            );
            let faults = if eye == "lying" {
                let least = 0.5 * HEAD_SHARE * seen.length_px;
                (faint.line_px < least)
                    .then(|| {
                        format!(
                            "{:.0} of {least:.0} px of the head stand out by {SEEN}",
                            faint.line_px
                        )
                    })
                    .into_iter()
                    .collect()
            } else {
                head_stands_out(seen.length_px, &faint, &seen)
            };
            wrong.extend(
                faults
                    .into_iter()
                    .map(|w| format!("{fps} fps {eye} {size_name} {}: {w}", look.name)),
            );
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A card's `min_width_px` is a thicker line: one still pair, a card that asks 6 pixels of a
/// picture 720 high against the engine's least of 2, 400 m off, where a metre of `width_m` is
/// under a pixel. The core stands out from the plain picture over the streak, and the thick one
/// over more pixels than the thin. The stills are `out/tracer-side-min-width-<2|6>.png`.
#[test]
fn a_thicker_tracer_is_a_thicker_line() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let case = cases().into_iter().find(|c| c.name == "cross-400").unwrap();
    let cameras = cameras();
    let camera = &cameras
        .iter()
        .find(|(name, _)| *name == "raised")
        .unwrap()
        .1;
    let size = (1280, 720);
    let (world, hf) = land(14.0);
    r.sync(&world, Some(&hf));
    r.set_effects(&Effects::default());
    let plain = r.render(&request(size, camera)).unwrap();
    let mut pixels = Vec::new();
    for px in [2.0, 6.0] {
        let card = Card {
            min_width_px: Some(px),
            ..card(Some(RED))
        };
        let streak = case
            .streak(Some(&card), &looks()[1].of, 0.0)
            .expect("a streak");
        r.set_effects(&Effects {
            tracers: vec![streak],
            ..Effects::default()
        });
        let with = r.render(&request(size, camera)).unwrap();
        let seen = measure(&plain, &with, size, camera, streak.from, streak.to, SEEN);
        println!("min_width_px {px}: {}", said(&seen));
        let window = window(&seen, size);
        let zoom = zoom_of(window);
        let (w, h, rgba) = strip(vec![crop(&plain, window, zoom), crop(&with, window, zoom)]);
        save(&format!("tracer-side-min-width-{px}.png"), &rgba, w, h);
        assert!(
            seen.line_px >= HEAD_SHARE * seen.length_px,
            "{px}: {}",
            said(&seen)
        );
        pixels.push(seen.pixels);
    }
    assert!(
        pixels[1] > pixels[0] * 2,
        "6 px covers {pixels:?}: more than twice the pixels of 2"
    );
}

#[test]
fn the_engine_s_least_width_is_the_tracer_s() {
    assert_eq!(
        gamecraft_world::TRACER_MIN_WIDTH_PX[0],
        gamecraft_render::effects::FIRE_CORE_PX[0]
    );
}
