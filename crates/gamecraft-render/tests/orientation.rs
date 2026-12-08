//! A tilted box is drawn turned. A red plank 1 m wide, half a metre thick and 6 m long
//! (north to south) hangs at eye height over flat ground; the camera looks at it from the
//! front (the south) and from the side (the east), and the red pixels fill the picture the way
//! the plank is turned: a small end upright, a tall bar once it is pitched onto its end, a
//! thin long bar once it is rolled onto its side. Writes `out/render-orientation-*.png` for a
//! person (or agent) to look at.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions. Picture statistics are not part of the
// deterministic core, so the platform's powers are fine.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_world::{
    Component, EntityDraft, HeightField, Shape, ShapeKind, Terrain, TerrainSource, World,
};

const FRONT: &str = "front";
const SIDE: &str = "side";

fn renderer() -> Option<WorldRenderer> {
    match headless_gpu() {
        Ok((device, queue)) => Some(WorldRenderer::new_for_stills(device, queue)),
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            None
        }
    }
}

/// Flat ground at noon with the red plank on (0, 3, 0), turned by the tilt.
fn plank(pitch_deg: f64, roll_deg: f64) -> (World, HeightField) {
    let mut world = World::new("plank", 1);
    let terrain = Terrain {
        size_m: 128.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let heights = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 12.0;
    world
        .add_entity(EntityDraft {
            name: "Plank".into(),
            position: [0.0, 3.0, 0.0],
            pitch_deg,
            roll_deg,
            components: vec![Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [1.0, 0.5, 6.0],
                color: [1.0, 0.05, 0.05],
                solid: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, heights)
}

fn camera(view: &str) -> Camera {
    let (position, target) = match view {
        // The front: from the south, level with the plank.
        FRONT => ([0.0, 3.25, 14.0], [0.0, 3.25, 0.0]),
        // The side: from the east.
        _ => ([14.0, 3.25, 0.0], [0.0, 3.25, 0.0]),
    };
    Camera {
        position,
        target,
        fov_y_deg: 50.0,
    }
}

fn picture(r: &mut WorldRenderer, world: &World, heights: &HeightField, view: &str) -> Picture {
    let problems = r.sync(world, Some(heights));
    assert!(problems.is_empty(), "{problems:?}");
    let p = r
        .render(&PictureRequest {
            width: 320,
            height: 180,
            camera: camera(view),
            time_s: 1.0,
            shadow_filter: None,
            exposure: None,
        })
        .unwrap();
    assert!(p.problems.is_empty(), "{:?}", p.problems);
    p
}

/// The smallest and largest column and row of the plank's red pixels, and how many there are:
/// `(x0, y0, x1, y1, count)`; `None` when nothing is red.
fn red_bounds(p: &Picture) -> Option<(u32, u32, u32, u32, usize)> {
    let (mut x0, mut y0, mut x1, mut y1) = (p.width, p.height, 0, 0);
    let mut count = 0;
    for (i, px) in p.rgba.as_chunks::<4>().0.iter().enumerate() {
        let (r, g, b) = (f64::from(px[0]), f64::from(px[1]), f64::from(px[2]));
        if r > 110.0 && r > g * 2.0 && r > b * 2.0 {
            let (x, y) = ((i % p.width as usize) as u32, (i / p.width as usize) as u32);
            x0 = x0.min(x);
            x1 = x1.max(x);
            y0 = y0.min(y);
            y1 = y1.max(y);
            count += 1;
        }
    }
    (count > 0).then_some((x0, y0, x1, y1, count))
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

/// Width over height of the red pixels of the plank seen from `view`.
fn shape_of(r: &mut WorldRenderer, pitch: f64, roll: f64, view: &str, name: &str) -> f64 {
    let (world, heights) = plank(pitch, roll);
    let p = picture(r, &world, &heights, view);
    save(name, &p);
    let (x0, y0, x1, y1, count) =
        red_bounds(&p).unwrap_or_else(|| panic!("nothing red in {name}: the plank is not drawn"));
    let (w, h) = (f64::from(x1 - x0 + 1), f64::from(y1 - y0 + 1));
    println!("{name}: {w} x {h} px, {count} red");
    w / h
}

#[test]
fn a_pitched_box_is_drawn_turned() {
    let Some(mut r) = renderer() else {
        return;
    };
    // From the front the upright plank is its end: a metre wide, half a metre high.
    let ratio = shape_of(
        &mut r,
        0.0,
        0.0,
        FRONT,
        "render-orientation-front-upright.png",
    );
    assert!(ratio > 1.0 && ratio < 4.0, "{ratio}");
    // Pitched 90 degrees it stands on its end: six metres tall.
    let ratio = shape_of(
        &mut r,
        90.0,
        0.0,
        FRONT,
        "render-orientation-front-pitched.png",
    );
    assert!(ratio < 0.4, "{ratio}");
    // Rolled 90 degrees it is on its side: half a metre wide, a metre high.
    let ratio = shape_of(
        &mut r,
        0.0,
        90.0,
        FRONT,
        "render-orientation-front-rolled.png",
    );
    assert!(ratio < 0.9, "{ratio}");
    // From the side the upright plank is a long, thin bar ...
    let ratio = shape_of(
        &mut r,
        0.0,
        0.0,
        SIDE,
        "render-orientation-side-upright.png",
    );
    assert!(ratio > 8.0, "{ratio}");
    // ... pitched onto its end it is the tall bar ...
    let ratio = shape_of(
        &mut r,
        90.0,
        0.0,
        SIDE,
        "render-orientation-side-pitched.png",
    );
    assert!(ratio < 0.4, "{ratio}");
    // ... and rolled onto its side it is the bar twice as thick.
    let ratio = shape_of(
        &mut r,
        0.0,
        90.0,
        SIDE,
        "render-orientation-side-rolled.png",
    );
    assert!(ratio > 3.5 && ratio < 9.0, "{ratio}");
}
