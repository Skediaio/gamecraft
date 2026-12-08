//! The ground's bounce into the shade (`environment.ground_albedo`), on a real GPU. A long wall
//! stands on sand-coloured ground in the afternoon sun and its shadow falls towards the camera.
//! With no `ground_albedo` the shade gets the sky's blue and the bounce of whatever the
//! renderer picks (the endless ground's colour, else a 0.2 grey); with a warm sand albedo the
//! shadow turns warmer (its red over blue goes up). The numbers, not "it is drawn": the mean
//! sRGB of a patch inside the shadow, and of the wall's shaded face. An unset albedo draws the
//! picture it always did. A dusty air (`environment.turbidity`) pales the sky; an unset one is
//! a clear day, 2.5, bit for bit. The stills are `out/ground-bounce-default.png` and
//! `out/ground-bounce-sand.png`, and `out/turbidity-clear.png` and `out/turbidity-dusty.png`
//! (sand bounce, turbidity 2.5 and 8); the tests skip without an adapter and fail instead when
//! `GAMECRAFT_REQUIRE_GPU=1`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::{
    Component, EntityDraft, HeightField, Shape, ShapeKind, Terrain, TerrainLayer, TerrainSource,
    World,
};
use std::sync::{Mutex, MutexGuard, OnceLock};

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

/// Warm desert sand, linear.
const SAND: [f64; 3] = [0.45, 0.36, 0.25];
const WALL_HEIGHT_M: f64 = 6.0;
const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;

#[derive(Clone, Copy, PartialEq)]
enum Ground {
    /// No terrain: a sand-coloured floor slab alone (no endless ground, a 0.2 grey bounce).
    NoTerrain,
    /// Terrain without painted layers (the renderer's dark green ground colour) under the slab.
    Unpainted,
    /// Terrain whose one layer is sand.
    SandLayer,
}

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

fn world(ground: Ground) -> (World, Option<HeightField>) {
    let mut world = World::new("bounce", 1);
    let mut hf = None;
    if ground != Ground::NoTerrain {
        let mut terrain = Terrain {
            size_m: 128.0,
            cell_m: 1.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Default::default()
        };
        if ground == Ground::SandLayer {
            terrain.layers = vec![TerrainLayer {
                made_of: None,
                name: "sand".into(),
                color: SAND,
                roughness: 0.9,
                material: None,
            }]
            .into();
        }
        hf = Some(terrain.build().unwrap());
        world.terrain = Some(terrain);
    }
    let sand = SAND.map(|c| c as f32);
    if ground != Ground::SandLayer {
        add(&mut world, [0.0, -0.1, 0.0], [120.0, 0.1, 120.0], sand);
    }
    add(
        &mut world,
        [0.0, 0.0, 0.0],
        [40.0, WALL_HEIGHT_M, 0.5],
        [0.8, 0.8, 0.8],
    );
    world.environment.time_of_day_h = 14.0;
    world.environment.cloud_cover = 0.0;
    (world, hf)
}

/// The side of the wall the shadow falls on (+1 towards +Z) and the camera that looks at it
/// from that side.
fn view(world: &World) -> (f64, Camera) {
    let to_sun = world.environment.sun().direction;
    let side = if to_sun[2] > 0.0 { -1.0 } else { 1.0 };
    (
        side,
        Camera {
            position: [0.0, 7.0, side * 14.0],
            target: [0.0, 1.0, side * 1.0],
            fov_y_deg: 60.0,
        },
    )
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

/// The mean sRGB of the 9 x 9 pixels round `at`.
fn mean(p: &Picture, at: (f64, f64)) -> [f64; 3] {
    let (cx, cy) = (at.0.round() as i64, at.1.round() as i64);
    let mut sum = [0.0; 3];
    let mut n = 0.0;
    for y in cy - 4..=cy + 4 {
        for x in cx - 4..=cx + 4 {
            if x < 0 || y < 0 || x >= i64::from(p.width) || y >= i64::from(p.height) {
                continue;
            }
            let i = (y as usize * p.width as usize + x as usize) * 4;
            for c in 0..3 {
                sum[c] += f64::from(p.rgba[i + c]);
            }
            n += 1.0;
        }
    }
    sum.map(|s| s / n)
}

struct Shot {
    picture: Picture,
    /// The ground in the wall's shadow.
    shadow: [f64; 3],
    /// The wall's shaded face.
    face: [f64; 3],
    /// The sky over the wall, at the top of the picture.
    sky: [f64; 3],
}

fn shoot(r: &mut WorldRenderer, ground: Ground, albedo: Option<[f64; 3]>) -> Shot {
    shoot_in(r, ground, albedo, None)
}

fn shoot_in(
    r: &mut WorldRenderer,
    ground: Ground,
    albedo: Option<[f64; 3]>,
    turbidity: Option<f64>,
) -> Shot {
    let (mut world, hf) = world(ground);
    world.environment.ground_albedo = albedo;
    world.environment.turbidity = turbidity;
    let problems = r.sync(&world, hf.as_ref());
    assert!(problems.is_empty(), "{problems:?}");
    let (side, camera) = view(&world);
    let picture = picture(r, camera);
    let shadow = mean(&picture, project(&camera, [0.0, 0.0, side * 1.6]));
    let face = mean(&picture, project(&camera, [0.0, 2.5, side * 0.26]));
    let sky = mean(&picture, (f64::from(WIDTH) * 0.5, 8.0));
    Shot {
        picture,
        shadow,
        face,
        sky,
    }
}

/// How coloured a patch is: 0 for a grey, 1 for a pure colour.
fn saturation(c: [f64; 3]) -> f64 {
    let max = c[0].max(c[1]).max(c[2]);
    let min = c[0].min(c[1]).min(c[2]);
    (max - min) / max.max(1.0)
}

fn warmth(c: [f64; 3]) -> f64 {
    c[0] / c[2].max(1.0)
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

#[test]
fn a_warm_ground_albedo_warms_the_shadow() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    for (name, ground) in [
        ("no terrain", Ground::NoTerrain),
        ("unpainted terrain", Ground::Unpainted),
        ("sand layer", Ground::SandLayer),
    ] {
        let plain = shoot(&mut r, ground, None);
        let sand = shoot(&mut r, ground, Some(SAND));
        println!(
            "{name}: shadow default {:?} (R/B {:.3}), sand {:?} (R/B {:.3}); face default {:?} (R/B {:.3}), sand {:?} (R/B {:.3})",
            plain.shadow.map(|c| c.round()),
            warmth(plain.shadow),
            sand.shadow.map(|c| c.round()),
            warmth(sand.shadow),
            plain.face.map(|c| c.round()),
            warmth(plain.face),
            sand.face.map(|c| c.round()),
            warmth(sand.face),
        );
        if ground == Ground::NoTerrain {
            save("ground-bounce-default.png", &plain.picture);
            save("ground-bounce-sand.png", &sand.picture);
        }
        if ground != Ground::SandLayer {
            // Without the sand layer the default bounce is a grey or a dark green: the wall's
            // shaded face, which looks down on the ground, takes the warmth of the sand.
            assert!(
                warmth(sand.face) > warmth(plain.face) + 0.03,
                "{name}: the shaded face is not warmer with a sand bounce"
            );
        }
        // Light facing up gets little from below, but never loses warmth to it.
        assert!(
            warmth(sand.shadow) >= warmth(plain.shadow) - 0.005,
            "{name}: the shadow got colder with a sand bounce"
        );
    }
}

#[test]
fn an_unset_ground_albedo_draws_the_picture_it_always_did() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let before = shoot(&mut r, Ground::NoTerrain, None);
    let warm = shoot(&mut r, Ground::NoTerrain, Some(SAND));
    assert_ne!(before.picture.rgba, warm.picture.rgba);
    let after = shoot(&mut r, Ground::NoTerrain, None);
    assert_eq!(
        before.picture.rgba, after.picture.rgba,
        "clearing the albedo does not bring the old picture back"
    );
}

#[test]
fn a_dusty_air_pales_the_sky_and_an_unset_one_is_a_clear_day() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let unset = shoot_in(&mut r, Ground::NoTerrain, Some(SAND), None);
    let clear = shoot_in(&mut r, Ground::NoTerrain, Some(SAND), Some(2.5));
    assert_eq!(
        unset.picture.rgba, clear.picture.rgba,
        "an unset turbidity is not the clear day of 2.5"
    );
    let dusty = shoot_in(&mut r, Ground::NoTerrain, Some(SAND), Some(8.0));
    println!(
        "sky clear {:?} (saturation {:.3}), dusty {:?} (saturation {:.3}); shadow clear {:?} (R/B {:.3}), dusty {:?} (R/B {:.3})",
        clear.sky.map(|c| c.round()),
        saturation(clear.sky),
        dusty.sky.map(|c| c.round()),
        saturation(dusty.sky),
        clear.shadow.map(|c| c.round()),
        warmth(clear.shadow),
        dusty.shadow.map(|c| c.round()),
        warmth(dusty.shadow),
    );
    save("turbidity-clear.png", &clear.picture);
    save("turbidity-dusty.png", &dusty.picture);
    // Measured on 2026-12-03 (VisionCraft v0.2.6): the low sky over the wall went from a
    // saturation of 0.199 to 0.175 and the shadow from R/B 0.83 to 0.93. The low sky is pale
    // already on a clear day, so the shade, lit by the whole sky, shows the haze most.
    assert!(
        saturation(dusty.sky) < saturation(clear.sky) - 0.01,
        "a dusty air does not pale the sky"
    );
    assert!(
        warmth(dusty.shadow) > warmth(clear.shadow) + 0.03,
        "the shadow does not lose the clear sky's blue under a dusty sky"
    );
    // Clearing it brings the old picture back.
    let again = shoot_in(&mut r, Ground::NoTerrain, Some(SAND), None);
    assert_eq!(unset.picture.rgba, again.picture.rgba);
}
