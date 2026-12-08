//! A flashlight on a real GPU: a spot light a character carries (`light` with a `cone_deg`),
//! switched by the simulation's word ([`WorldRenderer::set_lamps`]), lights the wall it looks
//! at from its eye height, along its look ([`WorldRenderer::set_lamp_look`]); switched off, the
//! night is as without it; switched on, the eye adapts to the lamp (the exposure policy of the
//! real night, `design/clock.md`, *The night*: a lamp at the eye is metered and is the brightest
//! light), so the sky outside its cone goes dark. The pictures are written to
//! `out/render-flashlight-{on,off,left}.png` and their numbers (lit pixels, mean luminance) are
//! printed and checked. The GPU test skips without an adapter (and fails with
//! `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::{
    Character, Component, EntityDraft, Light, Shape, ShapeKind, Terrain, TerrainSource, World,
};
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;
/// The wall stands this far north of the character, metres.
const WALL_M: f64 = 6.0;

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

/// A flat ground at midnight, a character at the origin facing north with a flashlight that is
/// off, and a grey wall `WALL_M` north of it.
fn night() -> (
    World,
    gamecraft_world::HeightField,
    gamecraft_world::EntityId,
) {
    let mut world = World::new("night", 1);
    let terrain = Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    };
    let heights = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 0.0;
    world.environment.mist = 0.0;
    world.environment.cloud_cover = 0.0;
    let walker = world
        .add_entity(EntityDraft {
            name: "Walker".into(),
            position: [0.0, 0.0, 0.0],
            rotation_y_deg: 0.0,
            components: vec![
                Component::Character(Character::default()),
                Component::Light(Light {
                    color: [1.0, 0.95, 0.85],
                    intensity_cd: 400.0,
                    lumens: None,
                    range_m: 20.0,
                    on: false,
                    cone_deg: Some(40.0),
                    offset_m: None,
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    world
        .add_entity(EntityDraft {
            name: "Wall".into(),
            position: [0.0, 0.0, -WALL_M],
            components: vec![Component::Shape(Shape {
                kind: ShapeKind::Box,
                size: [8.0, 3.0, 0.3],
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, heights, walker)
}

fn camera() -> Camera {
    // Behind the character's eyes, looking at the wall; the character's own body is left out.
    Camera {
        position: [0.0, 1.6, 0.5],
        target: [0.0, 1.5, -WALL_M],
        fov_y_deg: 60.0,
    }
}

fn show(r: &mut WorldRenderer, on: bool, look: [f64; 3]) -> Picture {
    let (world, heights, walker) = night();
    r.set_hidden_character(Some(walker));
    r.set_followed_character(Some(walker));
    let mut lamps = BTreeMap::new();
    if on {
        lamps.insert(walker, true);
    }
    r.set_lamps(&lamps);
    r.set_lamp_look(Some((walker, look)));
    r.sync(&world, Some(&heights));
    r.render(&PictureRequest {
        width: WIDTH,
        height: HEIGHT,
        camera: camera(),
        time_s: 0.0,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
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

fn luminance(p: &Picture, x: u32, y: u32) -> f64 {
    let i = ((y * p.width + x) * 4) as usize;
    let [r, g, b] = [p.rgba[i], p.rgba[i + 1], p.rgba[i + 2]].map(|v| f64::from(v) / 255.0);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// The pixels of a rectangle over `threshold` in luminance, and the rectangle's mean.
fn stats(p: &Picture, rect: (u32, u32, u32, u32), threshold: f64) -> (u32, f64) {
    let (x0, y0, x1, y1) = rect;
    let mut count = 0;
    let mut sum = 0.0;
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let l = luminance(p, x, y);
            if l > threshold {
                count += 1;
            }
            sum += l;
            n += 1;
        }
    }
    (count, sum / f64::from(n))
}

/// The middle of the picture, where the wall is: a rectangle of half the width and height.
fn wall_rect() -> (u32, u32, u32, u32) {
    (WIDTH / 4, HEIGHT / 4, 3 * WIDTH / 4, 3 * HEIGHT / 4)
}

/// The wall rectangle's thirds of equal width, west, middle and east.
fn thirds() -> [(u32, u32, u32, u32); 3] {
    let (x0, y0, x1, y1) = wall_rect();
    let third = (x1 - x0) / 3;
    [0, 1, 2].map(|k| (x0 + third * k, y0, x0 + third * (k + 1), y1))
}

/// Luminance above which a pixel of the wall counts as lit by the lamp: the night alone
/// leaves the wall under 0.5 and the lamp takes most of its patch over 0.9.
const LIT_ABOVE: f64 = 0.5;

#[test]
fn a_flashlight_switched_by_the_simulation_lights_the_wall_along_the_look() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let north = [0.0, 0.0, -1.0];
    let off = show(&mut r, false, north);
    let on = show(&mut r, true, north);
    // Looking 25 degrees to the left (west): the lit patch moves left on the wall.
    let left = show(&mut r, true, [-0.4226, 0.0, -0.9063]);
    save("render-flashlight-off.png", &off);
    save("render-flashlight-on.png", &on);
    save("render-flashlight-left.png", &left);
    let sky = (0, 0, WIDTH, HEIGHT / 8);
    let (lit_off, mean_off) = stats(&off, wall_rect(), LIT_ABOVE);
    let (lit_on, mean_on) = stats(&on, wall_rect(), LIT_ABOVE);
    let by_third = thirds().map(|rect| stats(&on, rect, LIT_ABOVE));
    let (sky_off, sky_on) = (stats(&off, sky, 1.0).1, stats(&on, sky, 1.0).1);
    println!(
        "flashlight off: {lit_off} lit pixels, mean luminance {mean_off:.4}, sky {sky_off:.5}"
    );
    println!(
        "flashlight on:  {lit_on} lit pixels, mean luminance {mean_on:.4}, sky {sky_on:.5}; by third \
of the wall (lit pixels, mean): {by_third:?}"
    );
    assert_eq!(
        lit_off, 0,
        "the night alone lights no pixel of the wall this much"
    );
    assert!(
        lit_on > 3500,
        "the wall is lit with the lamp on: {lit_on} pixels over {LIT_ABOVE}"
    );
    // The patch reads, and is brighter than the wall beside it in the same picture: the middle
    // third well over half (11 lux on a wall of 50 % at 6 m, metered by its beam at 10 m), the
    // sides a third of it. The rectangle's mean need not rise over the lamp-off picture: the
    // eye has stopped down for the beam and the night outside the pool has gone dark (below).
    // Measured: the middle third 0.60, the sides 0.16 and 0.17, the rectangle 0.31 against
    // 0.35 with the lamp off. (Until 2026-12-02 the spot drew a thousand times too bright and
    // the patch was clipped white: `decisions.md`, 2026-12-02.)
    assert!(
        by_third[1].1 > 0.45,
        "the middle third with the lamp on: {}",
        by_third[1].1
    );
    assert!(
        by_third[1].1 > (by_third[0].1 + by_third[2].1) / 2.0 + 0.3,
        "the middle third against the sides with the lamp on: {by_third:?}"
    );
    println!(
        "the wall's mean luminance with the lamp on: {mean_on:.4} against {mean_off:.4} with it off"
    );
    // The exposure follows the lamp (the real night's policy, `design/clock.md`, *The night*):
    // a flashlight at the eye is metered by what its beam lights 10 m along it, and is the
    // scene's brightest light, so the eye stops down for it and the sky outside its cone goes
    // dark: measured 0.044 against 0.357 with the lamp off (three stops). How dark is an
    // estimate of the policy's: the test says a quarter of the sky's luminance at the most.
    assert!(sky_off > 0.004, "the night alone shows a sky: {sky_off}");
    assert!(
        sky_on < 0.25 * sky_off,
        "with the flashlight on the eye adapts to the lamp: the sky {sky_on} against {sky_off} with it off"
    );
    // The patch is where the look points: ahead it fills the middle third of the wall and
    // spills a little into the sides (only the disc's core is over the threshold: measured
    // 3737 in the middle and about 640 in each side); looking 25 degrees west it fills the
    // left third and has left the middle.
    let ahead = [by_third[0].0, by_third[1].0, by_third[2].0];
    let west = thirds().map(|rect| stats(&left, rect, LIT_ABOVE).0);
    println!("lit pixels by third of the wall (west, middle, east): on {ahead:?}, left {west:?}");
    assert!(
        ahead[1] > 3000 && ahead[0] > 400,
        "ahead: the middle {ahead:?}"
    );
    assert!(
        west[1] < ahead[1] / 2,
        "the patch left the middle: {west:?}"
    );
    assert!(
        west[0] > ahead[0] + 1000,
        "the patch arrived in the west: {west:?}"
    );
    assert_eq!(west[2], 0, "nothing lit in the east: {west:?}");
}
