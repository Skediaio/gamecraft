//! A pond in a bowl ends where its water meets the ground (`docs/design/run-water.md`, *The
//! picture*): a bowl filled to a known level is drawn from above, and the pixels its water
//! changed are measured against the circle of the bowl's waterline. The sheet follows the
//! waterline (nothing beyond it, no hole in the disc, the same reach in every direction), so it
//! does not follow the squared grid of the layer's cells. The GPU test skips without an adapter
//! (and fails with `GAMECRAFT_REQUIRE_GPU=1`). It writes `out/shoreline-bowl.png` and
//! `out/shoreline-outline.png` (the water found, over the bare ground, with the waterline) for a
//! person to look at.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_sim::{RunoffView, RunoffViewCell};
use gamecraft_world::{HeightField, Terrain, TerrainSource, World};

const W: u32 = 400;
const H: u32 = 400;

/// The bowl: a paraboloid of this depth at the rim, over this radius, in a meadow at the rim's
/// height. Its ground is `RIM_M * (r / BOWL_R_M)^2` up to the rim.
const RIM_M: f64 = 2.0;
const BOWL_R_M: f64 = 24.0;
/// The waterline: 20 m from the centre, so it crosses the cells of the layer (4 m) every way
/// a cell can be crossed.
const WATERLINE_M: f64 = 20.0;
/// The level the bowl is filled to: the ground at the waterline.
const LEVEL_M: f64 = RIM_M * (WATERLINE_M / BOWL_R_M) * (WATERLINE_M / BOWL_R_M);

fn ground(x: f64, z: f64) -> f64 {
    let r = (x * x + z * z).sqrt();
    let share = (r / BOWL_R_M).min(1.0);
    RIM_M * share * share
}

/// A meadow of 64 m with the bowl in the middle, sampled every metre, at noon.
fn world() -> (World, HeightField) {
    let mut world = World::new("bowl", 1);
    let heights: Vec<f64> = (-32..=32)
        .flat_map(|row| (-32..=32).map(move |col| ground(f64::from(col), f64::from(row))))
        .collect();
    let terrain = Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Grid {
            cols: 65,
            rows: 65,
            heights: heights.into(),
        },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 12.0;
    (world, hf)
}

/// The layer as the bowl holds it at rest: every cell of 4 m whose centre lies under the
/// level holds water up to the level, and nothing is soaked (so only the water changes the
/// picture).
fn layer() -> RunoffView {
    let mut cells = Vec::new();
    for ix in -8i32..8 {
        for iz in -8i32..8 {
            let under = ground(4.0 * f64::from(ix) + 2.0, 4.0 * f64::from(iz) + 2.0);
            if under < LEVEL_M {
                cells.push(RunoffViewCell {
                    cell: [i64::from(ix), i64::from(iz)],
                    level_m: LEVEL_M,
                    depth_m: LEVEL_M - under,
                    wetness: 0.0,
                    relief_m: 0.0,
                });
            }
        }
    }
    cells.sort_by_key(|c| c.cell);
    RunoffView {
        cell_m: 4.0,
        origin: Default::default(),
        revision: 1,
        cells: cells.into_boxed_slice(),
        sheet: None,
    }
}

/// Almost straight down over the bowl: the waterline is a circle round the picture's centre.
fn camera() -> Camera {
    Camera {
        position: [0.4, 60.0, 0.3],
        target: [0.0, 0.0, 0.0],
        fov_y_deg: 60.0,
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

fn out_dir() -> std::path::PathBuf {
    std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out"),
        std::path::PathBuf::from,
    )
}

fn save(name: &str, rgba: &[u8]) {
    let dir = out_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(rgba, W, H).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

/// Where the ray through pixel `x`, `y` meets the plane of the water, as `[x, z]`; `None` for
/// a ray that never comes down to the plane.
fn meets_water(camera: &Camera, x: u32, y: u32) -> Option<[f64; 2]> {
    let ndc = [
        (f64::from(x) + 0.5) / f64::from(W) * 2.0 - 1.0,
        1.0 - (f64::from(y) + 0.5) / f64::from(H) * 2.0,
    ];
    let dir = camera.direction(ndc, f64::from(W) / f64::from(H))?;
    let along = (LEVEL_M - camera.position[1]) / dir.y;
    if !(along.is_finite() && along > 0.0) {
        return None;
    }
    Some([
        camera.position[0] + along * dir.x,
        camera.position[2] + along * dir.z,
    ])
}

#[test]
fn a_pond_in_a_bowl_ends_at_its_waterline() {
    let Ok((device, queue)) = headless_gpu() else {
        if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
            panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU");
        }
        println!("skipping GPU test: no adapter");
        return;
    };
    let mut r = WorldRenderer::new_for_stills(device, queue);
    let (world, hf) = world();
    let _ = picture(&mut r);
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    let bare = picture(&mut r);
    assert_eq!(r.runoff_cells_drawn(), (0, 0));

    // The layer at rest: every cell under the level holds water up to it.
    let cells = layer().len();
    r.set_runoff(Some(std::sync::Arc::new(layer())));
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.runoff_cells_drawn(), (cells, 0));
    assert_eq!(r.runoff_items(), 1);
    let with = picture(&mut r);
    save("shoreline-bowl.png", &with.rgba);

    // The water, as the pixels it changed: each one's distance from the bowl's centre.
    const SECTORS: usize = 24;
    let mut reach = [0.0f64; SECTORS];
    let (mut water, mut beyond, mut holes) = (0usize, 0usize, 0usize);
    let (mut sum_x, mut sum_z) = (0.0f64, 0.0f64);
    let cam = camera();
    let mut outline = bare.rgba.clone();
    for y in 0..H {
        for x in 0..W {
            let at = ((y * W + x) * 4) as usize;
            let (a, b) = (&bare.rgba[at..at + 4], &with.rgba[at..at + 4]);
            let Some([wx, wz]) = meets_water(&cam, x, y) else {
                continue;
            };
            let radius = (wx * wx + wz * wz).sqrt();
            // The waterline itself, for a person to see against the water found.
            if (radius - WATERLINE_M).abs() < 0.08 {
                for k in 0..3 {
                    outline[at + k] = outline[at + k].saturating_add(90);
                }
            }
            if !(0..3).any(|k| a[k].abs_diff(b[k]) > 3) {
                if radius < WATERLINE_M - 1.0 {
                    holes += 1;
                }
                continue;
            }
            water += 1;
            sum_x += wx;
            sum_z += wz;
            if radius > WATERLINE_M + 0.3 {
                beyond += 1;
            }
            let angle = wz.atan2(wx).rem_euclid(std::f64::consts::TAU);
            let sector = (angle / std::f64::consts::TAU * SECTORS as f64) as usize % SECTORS;
            reach[sector] = reach[sector].max(radius);
            outline[at..at + 4].copy_from_slice(&[255, 0, 255, 255]);
        }
    }
    save("shoreline-outline.png", &outline);
    let (least, most) = reach
        .iter()
        .copied()
        .fold((f64::INFINITY, 0.0f64), |(lo, hi), v| {
            (lo.min(v), hi.max(v))
        });
    println!(
        "{cells} cells; {water} water pixels; beyond the waterline + 0.3 m: {beyond}; \
         holes inside the waterline - 1 m: {holes}; reach per sector {least:.2} to {most:.2} m"
    );
    println!("reach per sector: {reach:?}");
    assert!(
        water > 30_000,
        "{water} water pixels: the bowl is not in view"
    );
    // Nothing beyond the waterline: the sheet does not run up the bank to the cells' corners.
    assert_eq!(beyond, 0, "water beyond the bowl's waterline");
    // A disc: no hole inside, and the same reach in every direction (the water fades out
    // where it is about 2 cm deep: 8 cm inside the waterline at the bowl's slope).
    assert_eq!(holes, 0, "dry pixels inside the waterline");
    // The same reach in every direction: the water fades out where it is a few centimetres
    // deep, so the picture ends a little inside the waterline (about half a metre at the
    // bowl's slope), and never beyond it.
    for (sector, r) in reach.iter().enumerate() {
        assert!(
            (WATERLINE_M - 0.7..=WATERLINE_M + 0.3).contains(r),
            "sector {sector} reaches {r:.2} m"
        );
    }
    let (mean_x, mean_z) = (sum_x / water as f64, sum_z / water as f64);
    assert!(
        (mean_x * mean_x + mean_z * mean_z).sqrt() < 0.3,
        "the water's centre of mass is at ({mean_x:.2}, {mean_z:.2}): the disc is not round"
    );
}
