//! A model hanging in the air puts its shadow on the ground below, where the sun sends it: a
//! small, flat, dark copy of the model on the ground, some way from under it. That is the sun's
//! shadow and not a second item of the model (reported otherwise on 2026-11-27: an attachment
//! drawn alone, 1.2 m up, "puts a small flat copy of itself on the ground under the stand"). The
//! pictures say so: the dark patch is where the sun sends the model's shadow, it is gone when
//! the model is hidden, it sits against the model when that stands on the ground, and it moves
//! to the other side with the sun; and the model is one item with one instance. The GPU test
//! skips without an adapter (and fails with `GAMECRAFT_REQUIRE_GPU=1`); its pictures are
//! written to `out/render-shadow-in-the-air-*.png`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::{Component, EntityDraft, HeightField, Model, Terrain, TerrainSource, World};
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

/// The 36 corners of a box about the origin, 1 m on each side: two triangles per side,
/// counter-clockwise from outside, as a triangle list.
fn cube() -> Vec<[f32; 3]> {
    let mut out = Vec::new();
    for (axis, sign) in [
        (0, -1.0),
        (0, 1.0),
        (1, -1.0),
        (1, 1.0),
        (2, -1.0),
        (2, 1.0),
    ] {
        let (a, b) = match axis {
            0 => (1, 2),
            1 => (2, 0),
            _ => (0, 1),
        };
        let corner = |u: f32, v: f32| {
            let mut p = [0.0; 3];
            p[axis] = sign;
            p[a] = u;
            p[b] = v;
            p
        };
        let (c00, c10, c11, c01) = (
            corner(-1.0, -1.0),
            corner(1.0, -1.0),
            corner(1.0, 1.0),
            corner(-1.0, 1.0),
        );
        let quad = if sign == 1.0 {
            [c00, c10, c11, c00, c11, c01]
        } else {
            [c00, c11, c10, c00, c01, c11]
        };
        out.extend(quad);
    }
    out
}

/// The leaf of a rear sight: a red slab 0.2 m long, 1 cm thick and 3 cm deep, about its own
/// origin (its node stands at the pivot the leaf turns about).
fn leaf() -> Vec<u8> {
    let corners = cube();
    let mut bin: Vec<u8> = Vec::new();
    for p in &corners {
        for v in p {
            bin.extend_from_slice(&v.to_le_bytes());
        }
    }
    let doc = serde_json::json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "rear_sight_leaf_LOD0", "mesh": 0, "scale": [0.2, 0.01, 0.03]}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}, "material": 0}]}],
        "materials": [{
            "name": "steel",
            "pbrMetallicRoughness": {"baseColorFactor": [0.8, 0.05, 0.05, 1.0],
                                     "metallicFactor": 0.0, "roughnessFactor": 0.9},
        }],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": bin.len()}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": corners.len(),
                       "type": "VEC3", "min": [-1.0, -1.0, -1.0], "max": [1.0, 1.0, 1.0]}],
    });
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// Flat ground and the leaf at `at`: the sun at `time`, and the model drawn or not (`visible`).
fn world(time: f64, at: [f64; 3], visible: bool) -> (World, HeightField) {
    let mut world = World::new("range", 1);
    let terrain = Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = time;
    world
        .add_entity(EntityDraft {
            name: "Leaf".into(),
            position: at,
            components: vec![Component::Model(Model {
                visible,
                ..Model::of("models/leaf.glb")
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, hf)
}

const CAMERA: Camera = Camera {
    position: [0.0, 3.2, -2.6],
    target: [0.0, 0.5, 0.3],
    fov_y_deg: 60.0,
};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;

fn picture(r: &mut WorldRenderer) -> Picture {
    r.render(&PictureRequest {
        width: WIDTH,
        height: HEIGHT,
        camera: CAMERA,
        time_s: 0.0,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
}

fn save(p: &Picture, name: &str) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(format!("render-shadow-in-the-air-{name}.png")),
        encode_png(&p.rgba, p.width, p.height).unwrap(),
    )
    .unwrap();
}

/// Where `point` lands in a picture of [`CAMERA`], in pixels: a pinhole's projection (`None`
/// behind the eye).
fn project(point: [f64; 3]) -> Option<(f64, f64)> {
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
    let f = unit(sub(CAMERA.target, CAMERA.position));
    let right = unit(cross(f, [0.0, 1.0, 0.0]));
    let up = cross(right, f);
    let d = sub(point, CAMERA.position);
    let (x, y, z) = (dot(d, right), dot(d, up), dot(d, f));
    if z <= 0.0 {
        return None;
    }
    let half = (CAMERA.fov_y_deg * std::f64::consts::PI / 360.0).tan();
    let aspect = f64::from(WIDTH) / f64::from(HEIGHT);
    Some((
        (x / z / (half * aspect) + 1.0) * 0.5 * f64::from(WIDTH),
        (1.0 - y / z / half) * 0.5 * f64::from(HEIGHT),
    ))
}

/// Where the sun (`to_sun`: a unit vector towards it) sends the shadow of `point` on flat
/// ground at y = 0.
fn shadow_of(point: [f64; 3], to_sun: [f64; 3]) -> [f64; 3] {
    let reach = point[1] / to_sun[1];
    [
        point[0] - reach * to_sun[0],
        0.0,
        point[2] - reach * to_sun[2],
    ]
}

fn rgb(p: &Picture, x: usize, y: usize) -> [i32; 3] {
    let i = (y * p.width as usize + x) * 4;
    [p.rgba[i].into(), p.rgba[i + 1].into(), p.rgba[i + 2].into()]
}

/// The leaf's red, shaded or sunlit (its top face reads a tan): well redder than the grass
/// (111, 128, 72) and than anything in the shade of it.
fn is_leaf(c: [i32; 3]) -> bool {
    c[0] > c[1] + 25 && c[0] > c[2] + 25
}

/// A pixel of the ground in the shade: darker than the same pixel of `lit` in every channel.
fn in_shade(c: [i32; 3], lit: [i32; 3]) -> bool {
    (0..3).all(|k| c[k] + 12 < lit[k])
}

/// The pixels of `p` where `of` holds, compared pixel for pixel with `against`.
fn pixels(
    p: &Picture,
    against: &Picture,
    of: impl Fn([i32; 3], [i32; 3]) -> bool,
) -> Vec<(usize, usize)> {
    let (w, h) = (p.width as usize, p.height as usize);
    let mut out = Vec::new();
    for y in 0..h {
        for x in 0..w {
            if of(rgb(p, x, y), rgb(against, x, y)) {
                out.push((x, y));
            }
        }
    }
    out
}

fn centroid(pixels: &[(usize, usize)]) -> (f64, f64) {
    let n = pixels.len() as f64;
    (
        pixels.iter().map(|p| p.0 as f64).sum::<f64>() / n,
        pixels.iter().map(|p| p.1 as f64).sum::<f64>() / n,
    )
}

fn distance(a: (f64, f64), b: (f64, f64)) -> f64 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

#[test]
fn a_model_hanging_in_the_air_puts_its_shadow_on_the_ground_and_nothing_else() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    r.provide_asset("models/leaf.glb", leaf());
    const UP: [f64; 3] = [0.0, 1.2, 0.0];
    // The same view with the leaf hidden (the lit ground), hanging 1.2 m up in the morning and
    // in the evening, and standing on the ground.
    let mut shot = |tag: &str, time: f64, at: [f64; 3], visible: bool| -> (Picture, [f64; 3]) {
        let (world, hf) = world(time, at, visible);
        assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
        let p = picture(&mut r);
        save(&p, tag);
        (p, world.environment.sun().direction)
    };
    let (ground, _) = shot("ground", 9.0, UP, false);
    assert!(
        pixels(&ground, &ground, |a, _| is_leaf(a)).is_empty(),
        "nothing red in the lit ground"
    );
    let (morning, sun) = shot("morning", 9.0, UP, true);
    let (evening, sun_evening) = shot("evening", 17.0, UP, true);
    let (standing, _) = shot("standing", 9.0, [0.0, 0.005, 0.0], true);
    // Where the pinhole says the leaf and its shadow are, in the picture.
    let leaf_at = project(UP).expect("the leaf is in front of the camera");
    let shadow_at = project(shadow_of(UP, sun)).expect("the shadow is in front of the camera");
    assert!(
        shadow_at.0 > 20.0
            && shadow_at.0 < f64::from(WIDTH - 20)
            && shadow_at.1 > 20.0
            && shadow_at.1 < f64::from(HEIGHT - 20),
        "the morning shadow lands at {shadow_at:?} in a picture of {WIDTH} x {HEIGHT}"
    );
    // One item, one instance: the leaf is drawn once and nothing else is (no copy of it).
    for p in [&morning, &evening, &standing] {
        assert_eq!(p.stats.models.len(), 1, "{:?}", p.stats.models);
        let row = &p.stats.models[0];
        assert_eq!(
            (row.asset.as_str(), row.instances, row.drawn),
            ("models/leaf.glb", 1, 1)
        );
        assert!(p.problems.is_empty(), "{:?}", p.problems);
    }
    // The leaf: where the pinhole puts it.
    let red = pixels(&morning, &ground, |a, _| is_leaf(a));
    assert!(red.len() > 40, "the leaf is drawn: {red:?}");
    let red_at = centroid(&red);
    assert!(
        distance(red_at, leaf_at) < 4.0,
        "the leaf is drawn at {red_at:?}, the pinhole says {leaf_at:?}"
    );
    // The dark patch on the ground: where the sun sends the leaf's shadow.
    let shade = pixels(&morning, &ground, |a, b| !is_leaf(a) && in_shade(a, b));
    assert!(shade.len() > 40, "the shadow covers {} pixels", shade.len());
    let shade_at = centroid(&shade);
    assert!(
        distance(shade_at, shadow_at) < 6.0,
        "the shadow is at {shade_at:?}, the sun sends it to {shadow_at:?}"
    );
    // Every pixel that differs from the lit ground is the leaf, its shadow or an edge of
    // either (within four pixels of one): nothing else is drawn of it.
    let near_leaf_or_shade = |q: (f64, f64)| {
        red.iter()
            .chain(&shade)
            .map(|&(x, y)| distance(q, (x as f64, y as f64)))
            .fold(f64::INFINITY, f64::min)
    };
    for (x, y) in pixels(&morning, &ground, |a, b| {
        (0..3).any(|k| (a[k] - b[k]).abs() > 12)
    }) {
        assert!(
            near_leaf_or_shade((x as f64, y as f64)) <= 4.0,
            "the pixel at ({x}, {y}) differs from the lit ground away from the leaf and its \
             shadow"
        );
    }
    // In the evening the sun is on the other side: the shadow too.
    let shade_evening = pixels(&evening, &ground, |a, b| !is_leaf(a) && in_shade(a, b));
    assert!(
        shade_evening.len() > 40,
        "the evening shadow covers {} pixels",
        shade_evening.len()
    );
    let shade_evening_at = centroid(&shade_evening);
    assert!(
        (shade_at.0 - leaf_at.0) * (shade_evening_at.0 - leaf_at.0) < 0.0,
        "the morning shadow is at {shade_at:?} and the evening shadow at {shade_evening_at:?}, \
         the leaf at {leaf_at:?} (suns {sun:?} and {sun_evening:?})"
    );
    // Standing on the ground, the leaf's shadow sits against it: every shaded pixel is within
    // three pixels of the leaf, where in the air they are a good way off.
    let red_standing = pixels(&standing, &ground, |a, _| is_leaf(a));
    let shade_standing = pixels(&standing, &ground, |a, b| !is_leaf(a) && in_shade(a, b));
    assert!(!red_standing.is_empty() && !shade_standing.is_empty());
    let nearest = |q: (f64, f64)| {
        red_standing
            .iter()
            .map(|&(x, y)| distance(q, (x as f64, y as f64)))
            .fold(f64::INFINITY, f64::min)
    };
    for &(x, y) in &shade_standing {
        assert!(
            nearest((x as f64, y as f64)) <= 3.0,
            "a shaded pixel at ({x}, {y}) is away from the leaf"
        );
    }
    assert!(
        distance(shade_at, leaf_at) > 20.0,
        "in the air the shadow is a good way from the leaf: {shade_at:?} vs {leaf_at:?}"
    );
}
