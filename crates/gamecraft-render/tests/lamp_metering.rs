//! Lamps that read right on a dark night, on a real GPU: the numbers of three scenes of a
//! dark moonless night on flat ground (`design/clock.md`, *The night*), the eye next to the
//! lamp:
//!
//! - a weapon light: a spot of 65 lumens in a cone of 8 degrees at the eye, on a wall 10 m
//!   away: the hot spot reads at about street-light brightness (120 to 200/255) and is about a
//!   metre across (its width at half its peak, 0.8 to 1.4 m);
//! - a hand torch of the same class, carried by a character and aimed along its look: the same;
//! - a lantern of 60 cd a metre over the ground, a figure standing 2 m from it: the pool within
//!   3 m reads (its mean at least 40/255), its edge at three metres still does (the ground 2.5
//!   to 3.5 m from it at least 24/255), and the ground beyond 6 m is black (at least 80 % of it
//!   under 8/255).
//!
//! Each still's exposure (EV100) is printed with its numbers, the isolated black pixels in
//! its hot spot, and the lantern's ground by ring of distance. The stills are `out/lamp-*.png`.
//! The tests skip with one printed line without an adapter, and fail instead with
//! `GAMECRAFT_REQUIRE_GPU=1`.
//!
//! The hot spot and its width are read through a median: on the software adapter (llvmpipe),
//! with the eye at the lamp as in the first two scenes, the renderer drops about a fifth of
//! the lit pixels to black (`docs/decisions.md`, 2026-12-02); a real GPU drops none, and the
//! count is printed either way. A mean or a scan along one row would read that speckle as
//! darkness; a median reads the pool.

// Integration tests are compiled as their own crate, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them. Picture statistics are not part of the deterministic core.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_math::DVec3;
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::{
    Component, Date, EntityDraft, Light, Shape, ShapeKind, Terrain, TerrainSource, World,
};
use std::sync::{Mutex, MutexGuard, OnceLock};

/// One test at a time on the GPU: renderers are large and stills share the device.
static SERIAL: Mutex<()> = Mutex::new(());

const WIDTH: u32 = 960;
const HEIGHT: u32 = 540;
/// The wall of the weapon light's scene, metres north of the eye.
const WALL_M: f64 = 10.0;
/// A weapon light of the 6 V incandescent class: its flux, and the full angle of its hot spot.
const WEAPON_LIGHT_LM: f64 = 65.0;
const WEAPON_LIGHT_CONE_DEG: f64 = 8.0;
/// The lantern of the game's night: candela, range, and where it stands.
const LANTERN_CD: f64 = 60.0;
const LANTERN_RANGE_M: f64 = 8.0;
const LANTERN_HEIGHT_M: f64 = 1.0;
/// The figure stands this far from the lantern, metres: an upright cylinder, its radius and
/// height.
const FIGURE_M: f64 = 2.0;
const FIGURE_RADIUS_M: f64 = 0.225;
const FIGURE_HEIGHT_M: f64 = 1.8;
/// The field of view of the two stills that are not through a character's eyes.
const FOV_DEG: f64 = 60.0;
/// Near black: no channel above this of 255.
const NEAR_BLACK: u8 = 8;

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

/// Flat ground under a moonless dark night: 12 November 2004, the new moon, at midnight, a
/// clear sky. With a date the clock runs and the night is dark (`dark_night` unset).
fn night() -> World {
    let mut world = World::new("night", 1);
    let terrain = Terrain {
        size_m: 96.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    };
    world.terrain = Some(terrain);
    world.environment.date = Some(Date::parse("2004-11-12").unwrap());
    world.environment.time_of_day_h = 0.0;
    world.environment.longitude_deg = 0.0;
    world.environment.utc_offset_h = 0.0;
    world.environment.cloud_cover = 0.0;
    world.environment.mist = 0.0;
    world
}

fn heights(world: &World) -> gamecraft_world::HeightField {
    world.terrain.as_ref().unwrap().build().unwrap()
}

/// A weapon light of 65 lumens in a cone of 8 degrees: about 8500 cd along its beam.
fn weapon_light() -> Light {
    Light {
        color: [1.0, 0.95, 0.85],
        lumens: Some(WEAPON_LIGHT_LM),
        cone_deg: Some(WEAPON_LIGHT_CONE_DEG),
        range_m: 60.0,
        on: true,
        ..Light::default()
    }
}

/// The wall the beam falls on: a mid-grey box `WALL_M` north of the eye, its face at the
/// distance, 12 m wide and 4 m high.
fn wall() -> EntityDraft {
    EntityDraft {
        name: "Wall".into(),
        position: [0.0, 0.0, -WALL_M - 0.15],
        components: vec![Component::Shape(Shape {
            kind: ShapeKind::Box,
            size: [12.0, 4.0, 0.3],
            color: [0.5; 3],
            ..Shape::default()
        })],
        ..EntityDraft::default()
    }
}

/// Scene (a): the weapon light on a post at the eye, the wall 10 m north. The camera is the
/// eye: at the light, looking level at the wall.
fn weapon_scene() -> World {
    let mut world = night();
    // A light over an entity without a shape sits a metre over its base: at the eye's height.
    world
        .add_entity(EntityDraft {
            name: "Light".into(),
            position: [0.0, 1.65 - LANTERN_HEIGHT_M, 0.0],
            components: vec![Component::Light(weapon_light())],
            ..EntityDraft::default()
        })
        .unwrap();
    world.add_entity(wall()).unwrap();
    world
}

/// Scene (b): the hand torch on a character at the origin, facing north: a spot on a character
/// sits at its eye height and points along its facing.
fn torch_scene() -> (World, gamecraft_world::Entity) {
    let mut world = night();
    let walker = world
        .add_entity(EntityDraft {
            name: "Walker".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![
                Component::Character(Default::default()),
                Component::Light(weapon_light()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    world.add_entity(wall()).unwrap();
    let walker = world.entity(walker).unwrap().clone();
    (world, walker)
}

/// Scene (c): the lantern a metre over the ground at the origin, and a figure (a plain
/// cylinder, no body model) 2 m east of it.
fn lantern_scene() -> World {
    let mut world = night();
    world
        .add_entity(EntityDraft {
            name: "Lantern".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![Component::Light(Light {
                color: [1.0, 0.8, 0.5],
                intensity_cd: LANTERN_CD,
                range_m: LANTERN_RANGE_M,
                on: true,
                ..Light::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    world
        .add_entity(EntityDraft {
            name: "Figure".into(),
            position: [FIGURE_M, 0.0, 0.0],
            components: vec![Component::Shape(Shape {
                kind: ShapeKind::Cylinder,
                size: [
                    2.0 * FIGURE_RADIUS_M,
                    FIGURE_HEIGHT_M,
                    2.0 * FIGURE_RADIUS_M,
                ],
                color: [0.5; 3],
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    world
}

/// The eye of the lantern's scene: less than 2 m from the lantern, looking at the pool and
/// the lit side of the figure.
fn lantern_camera() -> Camera {
    Camera {
        position: [-1.2, 1.65, 1.0],
        target: [0.7, 0.5, 0.0],
        fov_y_deg: FOV_DEG,
    }
}

fn request(camera: Camera, stops: Option<f64>) -> PictureRequest {
    PictureRequest {
        width: WIDTH,
        height: HEIGHT,
        camera,
        time_s: 1.0,
        shadow_filter: None,
        exposure: stops,
    }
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

fn luminance(p: &Picture, x: u32, y: u32) -> f64 {
    let i = ((y * p.width + x) * 4) as usize;
    let [r, g, b] = [p.rgba[i], p.rgba[i + 1], p.rgba[i + 2]].map(|v| f64::from(v) / 255.0);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// The luminance (0 to 255) of (`x`, `y`) through a 5 x 5 median: that of the middle pixel of
/// the window's luminances, so isolated pixels of a different brightness (the software
/// adapter's black speckle) do not count. Zero outside the picture.
fn smoothed(p: &Picture, x: i64, y: i64) -> f64 {
    let mut window = Vec::with_capacity(25);
    for wy in y - 2..=y + 2 {
        for wx in x - 2..=x + 2 {
            let inside =
                (0..i64::from(p.width)).contains(&wx) && (0..i64::from(p.height)).contains(&wy);
            window.push(if inside {
                255.0 * luminance(p, wx as u32, wy as u32)
            } else {
                0.0
            });
        }
    }
    window.sort_by(f64::total_cmp);
    window[12]
}

/// The median luminance (0 to 255) of the disc of `radius` pixels around (`cx`, `cy`), and how
/// many pixels in it are isolated black ones: under half the median while the pixels 3 away on
/// each side are over it.
fn disc_median(p: &Picture, cx: i64, cy: i64, radius: i64) -> (f64, usize) {
    let mut values = Vec::new();
    for y in cy - radius..=cy + radius {
        for x in cx - radius..=cx + radius {
            if (x - cx) * (x - cx) + (y - cy) * (y - cy) > radius * radius {
                continue;
            }
            assert!(
                (0..i64::from(p.width)).contains(&x) && (0..i64::from(p.height)).contains(&y),
                "({x}, {y}) is inside the picture"
            );
            values.push(255.0 * luminance(p, x as u32, y as u32));
        }
    }
    values.sort_by(f64::total_cmp);
    let median = values[values.len() / 2];
    let mut black = 0;
    for y in cy - radius..=cy + radius {
        for x in cx - radius..=cx + radius {
            if (x - cx) * (x - cx) + (y - cy) * (y - cy) > radius * radius {
                continue;
            }
            let at = |x: i64, y: i64| 255.0 * luminance(p, x as u32, y as u32);
            let neighbours = [at(x - 3, y), at(x + 3, y), at(x, y - 3), at(x, y + 3)];
            if at(x, y) < median / 2.0 && neighbours.iter().all(|n| *n > median / 2.0) {
                black += 1;
            }
        }
    }
    (median, black)
}

/// Mean luminance (0 to 255) of every pixel of `p`.
fn mean_luminance(p: &Picture) -> f64 {
    let mut sum = 0.0;
    for px in p.rgba.as_chunks::<4>().0.iter() {
        sum += 0.2126 * f64::from(px[0]) + 0.7152 * f64::from(px[1]) + 0.0722 * f64::from(px[2]);
    }
    sum / (f64::from(p.width) * f64::from(p.height))
}

/// Mean luminance (0 to 255) of the disc of `radius` pixels round (`cx`, `cy`).
fn disc_mean(p: &Picture, cx: i64, cy: i64, radius: i64) -> f64 {
    let mut sum = 0.0;
    let mut n = 0u64;
    for y in cy - radius..=cy + radius {
        for x in cx - radius..=cx + radius {
            if (x - cx) * (x - cx) + (y - cy) * (y - cy) > radius * radius {
                continue;
            }
            assert!(
                (0..i64::from(p.width)).contains(&x) && (0..i64::from(p.height)).contains(&y),
                "({x}, {y}) is inside the picture"
            );
            sum += 255.0 * luminance(p, x as u32, y as u32);
            n += 1;
        }
    }
    sum / n as f64
}

/// Where `point` is in the picture, in pixels.
fn pixel_of(p: &Picture, camera: &Camera, point: [f64; 3]) -> (i64, i64) {
    let aspect = f64::from(p.width) / f64::from(p.height);
    let [x, y] = camera.project(point, aspect).expect("the point is in view");
    (
        ((x * 0.5 + 0.5) * f64::from(p.width)) as i64,
        ((0.5 - y * 0.5) * f64::from(p.height)) as i64,
    )
}

/// The width, in metres along the wall, of the lit patch of row `cy` at half the luminance of
/// its peak at `cx`: where the luminance (through the median) falls under half the peak on
/// each side, between the pixels.
fn width_at_half_peak(p: &Picture, cx: i64, cy: i64, peak: f64, px_per_m: f64) -> f64 {
    let half = peak / 2.0;
    let at = |x: i64| smoothed(p, x, cy);
    // The first pixel under half the peak on each side, and the one before it.
    let under = |step: i64| -> f64 {
        let mut x = cx;
        let edge = i64::from(p.width / 2 - 1);
        while (cx - x).abs() < edge && at(x) >= half {
            x += step;
        }
        let (before, first) = (x - step, x);
        let (hi, lo) = (at(before), at(first));
        // Where the line between the two crosses half the peak, in pixels from `cx`.
        let share = if (hi - lo).abs() > 1e-9 {
            ((hi - half) / (hi - lo)).clamp(0.0, 1.0)
        } else {
            0.5
        };
        before as f64 + share * step as f64 - cx as f64
    };
    let (left, right) = (under(-1), under(1));
    (right - left) / px_per_m
}

/// Whether the ray from `eye` along the unit `dir` meets the figure before the ground: the
/// upright cylinder at `[FIGURE_M, 0, 0]`.
fn meets_figure(eye: DVec3, dir: DVec3) -> bool {
    let (ox, oz) = (eye.x - FIGURE_M, eye.z);
    let a = dir.x * dir.x + dir.z * dir.z;
    let b = 2.0 * (ox * dir.x + oz * dir.z);
    let c = ox * ox + oz * oz - FIGURE_RADIUS_M * FIGURE_RADIUS_M;
    let discriminant = b * b - 4.0 * a * c;
    if !(discriminant >= 0.0 && a > 0.0) {
        return false;
    }
    let root = discriminant.sqrt();
    [(-b - root) / (2.0 * a), (-b + root) / (2.0 * a)]
        .iter()
        .any(|t| {
            let y = eye.y + t * dir.y;
            *t > 0.0 && (0.0..=FIGURE_HEIGHT_M).contains(&y)
        })
}

/// For every pixel of a still from `camera`, the distance in metres from the lantern's foot
/// (`[0, 0, 0]`) to where its ray meets the ground (`y = 0`); `None` for the sky, for the
/// figure, and for what is beyond the ground.
fn ground_distances(p: &Picture, camera: &Camera) -> Vec<Option<f64>> {
    let aspect = f64::from(p.width) / f64::from(p.height);
    let eye = DVec3::from_array(camera.position);
    let half = 48.0;
    let mut out = Vec::with_capacity((p.width * p.height) as usize);
    for y in 0..p.height {
        for x in 0..p.width {
            let ndc = [
                2.0 * (f64::from(x) + 0.5) / f64::from(p.width) - 1.0,
                1.0 - 2.0 * (f64::from(y) + 0.5) / f64::from(p.height),
            ];
            let hit = camera
                .direction(ndc, aspect)
                .filter(|d| d.y < -1e-9 && !meets_figure(eye, *d))
                .map(|d| eye + d * (-eye.y / d.y))
                .filter(|q| q.x.abs() <= half && q.z.abs() <= half)
                .map(|q| (q.x * q.x + q.z * q.z).sqrt());
            out.push(hit);
        }
    }
    out
}

/// The mean luminance (0 to 255) of the ground of a still whose pixels' distances from the
/// lantern ([`ground_distances`]) are from `from` up to `to` metres.
fn ground_mean(p: &Picture, distances: &[Option<f64>], from: f64, to: f64) -> f64 {
    let mut sum = 0.0;
    let mut n = 0u64;
    for (px, r) in p.rgba.as_chunks::<4>().0.iter().zip(distances.iter()) {
        if r.is_some_and(|r| r >= from && r < to) {
            sum +=
                0.2126 * f64::from(px[0]) + 0.7152 * f64::from(px[1]) + 0.0722 * f64::from(px[2]);
            n += 1;
        }
    }
    assert!(
        n > 200,
        "{n} pixels of the ground {from} to {to} m from the lantern"
    );
    sum / n as f64
}

/// The share of the ground beyond `beyond_m` from the lantern that is near black.
fn near_black_beyond(p: &Picture, distances: &[Option<f64>], beyond_m: f64) -> f64 {
    let mut beyond = 0u64;
    let mut black = 0u64;
    for (px, r) in p.rgba.as_chunks::<4>().0.iter().zip(distances.iter()) {
        if r.is_some_and(|r| r > beyond_m) {
            beyond += 1;
            if px[0..3].iter().all(|c| *c < NEAR_BLACK) {
                black += 1;
            }
        }
    }
    assert!(beyond > 1000, "{beyond} pixels beyond {beyond_m} m");
    black as f64 / beyond as f64
}

/// The rings of the record: a metre wide out to 6 m, then 6 to 8 (the lantern's range).
const RINGS: [(f64, f64); 7] = [
    (0.0, 1.0),
    (1.0, 2.0),
    (2.0, 3.0),
    (3.0, 4.0),
    (4.0, 5.0),
    (5.0, 6.0),
    (6.0, 8.0),
];

/// The lantern's ground by ring of distance from it: the mean luminance of each of `rings`
/// (from, to in metres).
fn rings(p: &Picture, distances: &[Option<f64>], rings: &[(f64, f64)]) -> Vec<f64> {
    rings
        .iter()
        .map(|(from, to)| ground_mean(p, distances, *from, *to))
        .collect()
}

fn rings_text(means: &[f64]) -> String {
    means
        .iter()
        .map(|m| format!("{m:.1}"))
        .collect::<Vec<_>>()
        .join(", ")
}

#[test]
fn a_weapon_light_a_torch_and_a_lantern_read_on_a_dark_night() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };

    // ---- (a) the weapon light on the wall 10 m away ----
    let world = weapon_scene();
    let hf = heights(&world);
    assert!(world.environment.night_is_dark(), "a dated world");
    assert!(!world.environment.moon().above_horizon, "the new moon");
    assert!(r.sync(&world, Some(&hf)).is_empty());
    let camera = Camera {
        position: [0.0, 1.65, 0.0],
        target: [0.0, 1.65, -WALL_M],
        fov_y_deg: FOV_DEG,
    };
    let ev_weapon = r.picture_exposure(camera.position, None);
    let weapon = r.render(&request(camera, None)).unwrap();
    assert!(weapon.problems.is_empty(), "{:?}", weapon.problems);
    save("lamp-weapon-light.png", &weapon);
    let (weapon_hot, weapon_width, weapon_black, weapon_mean) = hot_spot(&weapon, &camera);

    // ---- (b) the torch carried by a character, along its look ----
    let (world, walker) = torch_scene();
    let hf = heights(&world);
    r.set_hidden_character(Some(walker.id));
    r.set_followed_character(Some(walker.id));
    assert!(r.sync(&world, Some(&hf)).is_empty());
    let camera = Camera::first_person(&walker).unwrap();
    let ev_torch = r.picture_exposure(camera.position, None);
    let torch = r.render(&request(camera, None)).unwrap();
    assert!(torch.problems.is_empty(), "{:?}", torch.problems);
    save("lamp-torch.png", &torch);
    let (torch_hot, torch_width, torch_black, torch_mean) = hot_spot(&torch, &camera);

    // ---- (c) the lantern and the figure ----
    let world = lantern_scene();
    let hf = heights(&world);
    assert!(r.sync(&world, Some(&hf)).is_empty());
    let camera = lantern_camera();
    let ev_lantern = r.picture_exposure(camera.position, None);
    let lantern = r.render(&request(camera, None)).unwrap();
    assert!(lantern.problems.is_empty(), "{:?}", lantern.problems);
    save("lamp-lantern.png", &lantern);
    let distances = ground_distances(&lantern, &camera);
    let pool_3 = ground_mean(&lantern, &distances, 0.0, 3.0);
    let at_3 = ground_mean(&lantern, &distances, 2.5, 3.5);
    let black_5 = near_black_beyond(&lantern, &distances, 5.0);
    let black_6 = near_black_beyond(&lantern, &distances, 6.0);
    let ring_means = rings(&lantern, &distances, &RINGS);
    let (figure_px, figure_py) = pixel_of(&lantern, &camera, [FIGURE_M - 0.2, 1.3, 0.0]);
    let figure = disc_mean(&lantern, figure_px, figure_py, 4);

    println!(
        "weapon light, {} lm in a {} degree cone, on the wall at {WALL_M} m: exposure EV \
         {ev_weapon:.2}, hot spot {weapon_hot:.1}/255 (median), {weapon_width:.2} m across at \
         half its peak, {weapon_black} isolated black pixels in it, the still's mean \
         {weapon_mean:.2}",
        WEAPON_LIGHT_LM, WEAPON_LIGHT_CONE_DEG
    );
    println!(
        "torch, the same light carried at a character's eyes: exposure EV {ev_torch:.2}, hot \
         spot {torch_hot:.1}/255 (median), {torch_width:.2} m across at half its peak, \
         {torch_black} isolated black pixels in it, the still's mean {torch_mean:.2}"
    );
    println!(
        "lantern, {LANTERN_CD} cd {LANTERN_HEIGHT_M} m over the ground, the eye 1.7 m away: \
         exposure EV {ev_lantern:.2}, the pool within 3 m {pool_3:.2}/255 (mean), the ground at \
         3 m {at_3:.2}/255, beyond 5 m {} % near black, beyond 6 m {} %, the figure 2 m from \
         it {figure:.1}/255 on its lit side, the still's mean {:.2}; the ground by ring of \
         distance (0-1, 1-2, 2-3, 3-4, 4-5, 5-6, 6-8 m) {}",
        (100.0 * black_5).round(),
        (100.0 * black_6).round(),
        mean_luminance(&lantern),
        rings_text(&ring_means)
    );

    // (a), (b): the hot spot reads at about street-light brightness (not clipped white: the
    // wall's texture stays) and is about a metre across.
    for (what, hot, width) in [
        ("the weapon light", weapon_hot, weapon_width),
        ("the torch", torch_hot, torch_width),
    ] {
        assert!(
            (120.0..=200.0).contains(&hot),
            "{what}: the hot spot at {WALL_M} m is {hot:.1}/255, not 120 to 200"
        );
        assert!(
            (0.8..=1.4).contains(&width),
            "{what}: the hot spot is {width:.2} m across at half its peak, not 0.8 to 1.4"
        );
    }
    // (c): the pool reads within 3 m and its edge at three metres still does (a pool of three
    // to four metres' radius), and the ground beyond 6 m is black.
    assert!(
        pool_3 >= 40.0,
        "the lantern's pool within 3 m is {pool_3:.2}/255, under 40"
    );
    assert!(
        at_3 >= 24.0,
        "the ground at 3 m from the lantern is {at_3:.2}/255, under 24: the pool is smaller \
         than three metres' radius"
    );
    assert!(
        black_6 >= 0.8,
        "the ground beyond 6 m is {} % near black, under 80 %",
        (100.0 * black_6).round()
    );
    assert!(
        figure >= 100.0,
        "the figure 2 m from the lantern: {figure:.1}/255"
    );
}

/// The hot spot of a still from `camera`: its luminance at the centre of the wall (the median
/// of a small disc), its width at half its peak in metres, the isolated black pixels in a disc
/// of 22 pixels around the centre, and the still's mean luminance.
fn hot_spot(p: &Picture, camera: &Camera) -> (f64, f64, usize, f64) {
    let (cx, cy) = pixel_of(p, camera, [0.0, 1.65, -WALL_M]);
    let (hot, _) = disc_median(p, cx, cy, 5);
    let black = disc_median(p, cx, cy, 22).1;
    let aspect = f64::from(p.width) / f64::from(p.height);
    let px_per_m =
        f64::from(p.width) / 2.0 / (WALL_M * (camera.fov_y_deg / 2.0).to_radians().tan() * aspect);
    let width = width_at_half_peak(p, cx, cy, hot, px_per_m);
    (hot, width, black, mean_luminance(p))
}

/// The lantern's pool at other exposures, for the record (run with `--ignored`): the automatic
/// exposure, and one to four stops more open.
#[test]
#[ignore = "a sweep of stills for the report, not a gate"]
fn the_lantern_pool_by_exposure() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let world = lantern_scene();
    let hf = heights(&world);
    assert!(r.sync(&world, Some(&hf)).is_empty());
    let camera = lantern_camera();
    for stops in [0.0, 1.0, 2.0, 3.0, 4.0] {
        let p = r.render(&request(camera, Some(stops))).unwrap();
        let distances = ground_distances(&p, &camera);
        let pool = ground_mean(&p, &distances, 0.0, 3.0);
        let at_3 = ground_mean(&p, &distances, 2.5, 3.5);
        let black_5 = near_black_beyond(&p, &distances, 5.0);
        let black_6 = near_black_beyond(&p, &distances, 6.0);
        let ring_means = rings(&p, &distances, &RINGS);
        let ev = r.picture_exposure(camera.position, Some(stops));
        save(&format!("lamp-lantern-stops-{stops}.png"), &p);
        println!(
            "lantern, stops +{stops}: exposure EV {ev:.2}, the pool within 3 m {pool:.2}/255, \
             the ground at 3 m {at_3:.2}, beyond 5 m {} % near black, beyond 6 m {} %, the \
             still's mean {:.2}; by ring {}",
            (100.0 * black_5).round(),
            (100.0 * black_6).round(),
            mean_luminance(&p),
            rings_text(&ring_means)
        );
    }
}
