//! A building on a slope, with its bottom on the terrain (`shape.base` `terrain`), on a real
//! GPU. Two white blocks 6 by 6 m and 4 m high stand on a slope of 12 degrees rising along x,
//! their base at the ground of their centre: the left one on its base, the right one on the
//! terrain. The left one floats 0.64 m over the ground at its low wall, the right one's walls
//! go down to the ground there. The numbers, not "it is drawn": the patch of the picture where
//! the left block's low wall meets the ground shows the slope behind the gap, and the same
//! patch of the right block shows its wall; over the gap both show the same wall. The still is
//! `out/prism-slope.png` (or `GAMECRAFT_OUT_DIR`). The test skips without an adapter and fails
//! instead when `GAMECRAFT_REQUIRE_GPU=1`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::{
    Component, EntityDraft, GridHeights, HeightField, Shape, ShapeKind, Terrain, TerrainSource,
    World, prism::Base,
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

/// The tangent of 12 degrees, to the last bit: the ground at x is `x * tan 12`.
const K: f64 = 0.21255656167002213;
const WIDTH: u32 = 640;
const HEIGHT: u32 = 400;
/// Where each block stands: its centre's z. The slope rises along x, so both have the same
/// ground under them.
const Z: [f64; 2] = [-8.0, 8.0];

fn ground(x: f64) -> f64 {
    x * K
}

/// A world on the slope with the two blocks, the first on its base, the second on the terrain.
fn world() -> (World, HeightField) {
    let mut world = World::new("prism-slope", 1);
    world.terrain = Some(Terrain {
        size_m: 128.0,
        cell_m: 2.0,
        source: TerrainSource::Grid {
            cols: 2,
            rows: 2,
            heights: GridHeights::from(vec![
                ground(-64.0),
                ground(64.0),
                ground(-64.0),
                ground(64.0),
            ]),
        },
        ..Default::default()
    });
    for (z, base) in [(Z[0], Base::Flat), (Z[1], Base::Terrain)] {
        world
            .add_entity(EntityDraft {
                name: format!("block at z {z}"),
                position: [0.0, ground(0.0), z],
                components: vec![Component::Shape(Shape {
                    kind: ShapeKind::Prism,
                    outline: vec![[-3.0, -3.0], [3.0, -3.0], [3.0, 3.0], [-3.0, 3.0]],
                    height_m: Some(4.0),
                    base,
                    color: [0.9, 0.9, 0.85],
                    solid: true,
                    visible: true,
                    ..Shape::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    world.environment.time_of_day_h = 14.0;
    world.environment.cloud_cover = 0.0;
    let field = world.terrain.clone().unwrap().build().unwrap();
    (world, field)
}

/// The camera: west of the blocks (down the slope), a little above their roofs, looking at
/// them along the slope.
fn camera() -> Camera {
    Camera {
        position: [-30.0, ground(-30.0) + 9.0, 0.0],
        target: [0.0, 2.0, 0.0],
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
    let half = (camera.fov_y_deg * std::f64::consts::PI / 360.0).tan();
    let aspect = f64::from(WIDTH) / f64::from(HEIGHT);
    (
        (x / z / (half * aspect) + 1.0) * 0.5 * f64::from(WIDTH),
        (1.0 - y / z / half) * 0.5 * f64::from(HEIGHT),
    )
}

/// The mean sRGB of the 5 x 5 pixels round `at`.
fn mean(p: &Picture, at: (f64, f64)) -> [f64; 3] {
    let (cx, cy) = (at.0.round() as i64, at.1.round() as i64);
    let mut sum = [0.0; 3];
    let mut n = 0.0;
    for y in cy - 2..=cy + 2 {
        for x in cx - 2..=cx + 2 {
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

fn luminance(rgb: [f64; 3]) -> f64 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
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

#[test]
fn a_block_on_the_terrain_meets_the_ground_and_one_on_its_base_floats() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (world, field) = world();
    let problems = r.sync(&world, Some(&field));
    assert!(problems.is_empty(), "{problems:?}");
    let camera = camera();
    let picture = r
        .render(&PictureRequest {
            width: WIDTH,
            height: HEIGHT,
            camera,
            time_s: 0.0,
            shadow_filter: None,
            exposure: None,
        })
        .unwrap();
    save("prism-slope.png", &picture);
    // The low wall of each block is at x = -3, where the ground is 0.64 m under the base: the
    // patch two thirds up that gap (5 x 5 pixels, a third of a metre there), and one higher,
    // on the wall of both.
    let gap = |z: f64| mean(&picture, project(&camera, [-3.02, ground(-3.0) + 0.42, z]));
    let wall = |z: f64| mean(&picture, project(&camera, [-3.02, 1.2, z]));
    let (floating, grounded) = (gap(Z[0]), gap(Z[1]));
    let (floating_wall, grounded_wall) = (wall(Z[0]), wall(Z[1]));
    println!(
        "gap under the block on its base {floating:?} (wall {:?}); gap of the block on the \
         terrain {grounded:?} (wall {:?})",
        floating_wall.map(|c| c.round()),
        grounded_wall.map(|c| c.round()),
    );
    // Over the gap both are the same white wall, as far as the light differs from left to right.
    assert!(
        (luminance(floating_wall) - luminance(grounded_wall)).abs() < 35.0,
        "the two walls do not look alike: {floating_wall:?} against {grounded_wall:?}"
    );
    let alike = 35.0;
    assert!(
        (luminance(grounded) - luminance(grounded_wall)).abs() < alike,
        "the gap of the block on the terrain is not its wall: {grounded:?} against {grounded_wall:?}"
    );
    assert!(
        (luminance(floating) - luminance(floating_wall)).abs() > alike,
        "the gap under the block on its base does not show the slope behind: {floating:?} against {floating_wall:?}"
    );
}
