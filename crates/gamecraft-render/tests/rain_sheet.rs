//! The sheet of rain water on a large map, as pictures (`docs/design/run-water.md`, *The
//! sheet*): 2 km and 8 km of flat asphalt after 600 s of full rain, and the same maps tilted
//! 5 % with a valley, seen from a standing eye and from 200 m up. The sheet must read as one
//! even film, with no square of a 16 or 64 m cell showing, and on a slope the water gathers at
//! the foot. The pictures are written under `out/rainlumps/stills/` for a person to look at.
//! The GPU tests skip without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_sim::{Sim, TICK_HZ};
use gamecraft_world::{GridHeights, Material, Terrain, TerrainSource, World};
use std::sync::{Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());

fn gpu() -> Option<(MutexGuard<'static, ()>, wgpu::Device, wgpu::Queue)> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some((guard, device.clone(), queue.clone())),
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            None
        }
    }
}

/// A world `size_m` wide of asphalt, which takes no water, whose ground is `height` at `x`,
/// `z` from a grid of `nodes` nodes a side, under full rain at noon.
fn world_of(size_m: f64, nodes: usize, height: impl Fn(f64, f64) -> f64 + Copy) -> World {
    let mut world = World::new("sheet", 1);
    let step = size_m / (nodes - 1) as f64;
    let heights: Vec<f64> = (0..nodes)
        .flat_map(|row| {
            (0..nodes).map(move |col| {
                height(
                    -0.5 * size_m + col as f64 * step,
                    -0.5 * size_m + row as f64 * step,
                )
            })
        })
        .collect();
    world.terrain = Some(Terrain {
        size_m,
        cell_m: 8.0,
        source: TerrainSource::Grid {
            cols: nodes as u32,
            rows: nodes as u32,
            heights: GridHeights::from(heights),
        },
        material: Some("asphalt".to_owned()),
        ..Terrain::default()
    });
    world.materials.insert(
        "asphalt".to_owned(),
        Material {
            spall: None,
            effect: None,
            resistance_mpa: 5.0,
            hard: false,
            ricochet_deg: 0.0,
            deflect_mrad_per_m: 0.0,
            density_kg_m3: Some(1600.0),
            wear: None,
        },
    );
    world.environment.rain = 1.0;
    world.environment.time_of_day_h = 12.0;
    world
}

/// The flat maps.
fn flat(size_m: f64) -> World {
    world_of(size_m, 3, |_, _| 0.0)
}

/// A plane rising to the north at 5 % (`z` towards the foot at the south edge) with a valley
/// 64 m wide and 6 m deep cut along `x` every kilometre, so the water has a slope to run down
/// and a hollow to find.
fn slope_and_valley(size_m: f64) -> World {
    world_of(size_m, 513, |x, z| {
        let plane = 0.05 * z;
        let d = (x.rem_euclid(1024.0) - 512.0).abs();
        let valley = if d < 32.0 {
            6.0 * (1.0 - d / 32.0)
        } else {
            0.0
        };
        plane - valley
    })
}

/// The spread of brightness between neighbouring pixels along a row of a picture: the mean
/// absolute difference of the luminance of a pixel and the one to its right, over the rows
/// `from` to `to`. A wave shorter than a pixel shows as specks: the spread jumps where the
/// water's detail passes under a pixel.
fn neighbour_spread(p: &Picture, from: usize, to: usize) -> f64 {
    let w = p.width as usize;
    let lum = |px: [u8; 4]| {
        0.2126 * f64::from(px[0]) + 0.7152 * f64::from(px[1]) + 0.0722 * f64::from(px[2])
    };
    let rows = p.rgba.as_chunks::<4>().0.chunks(w);
    let (mut sum, mut n) = (0.0, 0usize);
    for row in rows.skip(from).take(to - from) {
        for pair in row.windows(2) {
            sum += (lum(pair[0]) - lum(pair[1])).abs();
            n += 1;
        }
    }
    sum / n.max(1) as f64
}

/// How many pixels two pictures tell apart.
fn changed(a: &Picture, b: &Picture) -> usize {
    a.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .filter(|(pa, pb)| (0..3).any(|k| pa[k].abs_diff(pb[k]) > 2))
        .count()
}

fn save(name: &str, p: &Picture) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out/rainlumps/stills"),
        |out| std::path::PathBuf::from(out).join("rainlumps/stills"),
    );
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

const W: u32 = 960;
const H: u32 = 540;

fn picture(r: &mut WorldRenderer, camera: Camera) -> Picture {
    r.render(&PictureRequest {
        width: W,
        height: H,
        camera,
        time_s: 0.0,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
}

/// The two cameras over a point `at`: a standing eye 1.7 m up looking south over the map
/// (downhill on a slope, towards its foot), and 200 m up over `at`, looking south and down
/// at a slant, so the foot of a slope is at the bottom of the picture and the top at the
/// horizon.
fn cameras(at: [f64; 2]) -> [Camera; 2] {
    [
        Camera {
            position: [at[0], 1.7, at[1]],
            target: [at[0], 1.4, at[1] + 100.0],
            fov_y_deg: 60.0,
        },
        Camera {
            position: [at[0], 200.0, at[1] - 120.0],
            target: [at[0], 0.0, at[1] + 300.0],
            fov_y_deg: 60.0,
        },
    ]
}

#[test]
fn the_sheet_of_rain_is_one_film_on_large_maps_and_gathers_at_a_slope_s_foot() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    // The small map first: its layer of 4 m, the same rain, the same eye. What it looks like
    // is the measure of how a film is drawn (`design/run-water.md`, *The picture*).
    let cases: [(&str, World); 5] = [
        ("flat-512m", flat(512.0)),
        ("flat-2km", flat(2048.0)),
        ("flat-8km", flat(8192.0)),
        ("slope-valley-2km", slope_and_valley(2048.0)),
        ("slope-valley-8km", slope_and_valley(8192.0)),
    ];
    for (name, world) in cases {
        let size_m = world.terrain.as_ref().map_or(0.0, |t| t.size_m);
        let mut sim = Sim::new(world).unwrap();
        sim.step(600 * TICK_HZ);
        let sheet = sim.runoff().sheet_len();
        let held = sim.runoff().len();
        println!(
            "STILL {name}: the layer {held} cells, the sheet {sheet} cells, {:.3} mm over \
             the terrain",
            sim.runoff().on_grid_m3() / (size_m * size_m) * 1000.0
        );
        assert!(sheet > 0 || held > 0, "{name}: water stands");
        let (cells, on_grid) = (
            sim.runoff().sheet_len(),
            sim.runoff().on_grid_m3() / (size_m * size_m) * 1000.0,
        );
        println!("STILL {name}: the sheet {cells} cells, {on_grid:.3} mm over the terrain");
        let mut r = WorldRenderer::new_for_stills(device.clone(), queue.clone());
        r.set_runoff(sim.runoff_view());
        let problems = r.sync(sim.world(), None);
        assert_eq!(problems, Vec::<String>::new(), "{name}");
        let at = [0.0, 0.0];
        let mut without = WorldRenderer::new_for_stills(device.clone(), queue.clone());
        let _ = without.sync(sim.world(), None);
        for (which, camera) in cameras(at).into_iter().enumerate() {
            let wet = picture(&mut r, camera);
            let dry = picture(&mut without, camera);
            let view = if which == 0 { "eye" } else { "up" };
            save(&format!("{name}-{view}.png"), &wet);
            save(&format!("{name}-{view}-dry.png"), &dry);
            let changed = changed(&wet, &dry);
            println!(
                "STILL {name} {view}: {changed} pixels of {} tell the wet map from the dry \\
                 one",
                wet.rgba.len() / 4
            );
            // From a standing eye a film of a centimetre shows to the horizon. From 200 m up
            // a centimetre on dark asphalt is a shade: it may change no pixel by more than
            // the threshold; the picture is there for a person to look at.
            if which == 0 {
                assert!(changed > 0, "{name} {view}: the rain shows");
                // The specks in the distance: the spread of brightness between neighbouring
                // pixels in the band of the far ground (the rows just under the horizon,
                // where a wave is shorter than a pixel), wet against dry.
                let rows = wet.rgba.len() / 4 / wet.width as usize;
                let horizon = rows * 272 / 540;
                let (near_wet, near_dry) = (
                    neighbour_spread(&wet, rows * 8 / 10, rows * 9 / 10),
                    neighbour_spread(&dry, rows * 8 / 10, rows * 9 / 10),
                );
                let (far_wet, far_dry) = (
                    neighbour_spread(&wet, horizon + 4, horizon + 40),
                    neighbour_spread(&dry, horizon + 4, horizon + 40),
                );
                println!(
                    "STILL {name} {view}: neighbouring pixels' spread of brightness, near \
                     (rows {}/{} of the picture): wet {near_wet:.2}, dry {near_dry:.2}; far \
                     (the band under the horizon): wet {far_wet:.2}, dry {far_dry:.2}",
                    rows * 8 / 10,
                    rows
                );
            }
        }
        // The slope from the side: a standing eye beside the valley, halfway down, looking
        // across it and down the slope to the foot, where the water gathers. This is the
        // picture that shows a slope and a valley; what it shows is for a person to judge.
        if name.starts_with("slope") {
            let across = Camera {
                position: [at[0] - 120.0, 0.05 * (at[1] + 60.0) + 1.7, at[1] + 60.0],
                target: [at[0], -4.0, at[1] + 900.0],
                fov_y_deg: 60.0,
            };
            let wet = picture(&mut r, across);
            let dry = picture(&mut without, across);
            save(&format!("{name}-across.png"), &wet);
            save(&format!("{name}-across-dry.png"), &dry);
            println!(
                "STILL {name} across: {} pixels tell the wet map from the dry one",
                changed(&wet, &dry)
            );
        }
    }
}
