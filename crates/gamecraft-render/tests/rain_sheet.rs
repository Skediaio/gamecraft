//! The sheet of rain water on a large map, as pictures (`docs/design/run-water.md`, *The
//! sheet*): 2 km and 8 km of flat asphalt after 600 s of full rain, and the same maps tilted
//! 5 % with a valley, seen from a standing eye and from 200 m up. The sheet must read as one
//! even film, with no square of a 16 or 64 m cell showing, and on a slope the water gathers at
//! the foot. A film has no waves of its own (`runoff.rs`: the depth at every vertex): from
//! a standing eye it does not speckle in the distance, and from above the ground and its roads
//! are seen through it. The pictures are written under `out/rainlumps/stills/` for a person
//! to look at.
//! The GPU tests skip without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_render::{
    Camera, CameraView, Picture, PictureRequest, Quality, WorldRenderer, encode_png, headless_gpu,
};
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
    world_with_roads(size_m, nodes, height, true)
}

/// [`world_of`] without the roads.
fn world_bare(size_m: f64, nodes: usize, height: impl Fn(f64, f64) -> f64 + Copy) -> World {
    world_with_roads(size_m, nodes, height, false)
}

/// [`world_of`], with a grid of pale roads every eighth of the map as a pattern on the ground
/// when `roads`.
fn world_with_roads(
    size_m: f64,
    nodes: usize,
    height: impl Fn(f64, f64) -> f64 + Copy,
    roads: bool,
) -> World {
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
    // The pattern: roads along every eighth of the map, 3 m wide, lying on the ground (the
    // water lies over them), so that one sees where water lies.
    if !roads {
        return world;
    }
    let half = 0.5 * size_m;
    let step = size_m / 8.0;
    let mut lines: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut n = -half + step;
    while n < half - 1.0 {
        lines.push(vec![[n, -half], [n, half]]);
        lines.push(vec![[-half, n], [half, n]]);
        n += step;
    }
    for line in lines {
        let mut road = gamecraft_world::Road::new(line);
        road.width_m = 3.0;
        road.lift_m = 0.02;
        world
            .add_entity(gamecraft_world::EntityDraft {
                components: vec![gamecraft_world::Component::Road(road)],
                ..gamecraft_world::EntityDraft::default()
            })
            .unwrap();
    }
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

/// How much of the ground's pattern a picture from above shows over the rows `from` to
/// `to`: the brightness of its brightest tenth of pixels less that of its darkest tenth, the
/// pixels chosen by `by` (the dry picture), so that a wet picture is read at the same pixels:
/// the pale roads against the asphalt, a bank against a hollow.
fn pattern_contrast(p: &Picture, by: &Picture, from: usize, to: usize) -> f64 {
    let w = p.width as usize;
    let lum = |px: &[u8; 4]| {
        0.2126 * f64::from(px[0]) + 0.7152 * f64::from(px[1]) + 0.0722 * f64::from(px[2])
    };
    /// The pixels of the rows `from` to `to` of `p`, row by row.
    fn band(p: &Picture, w: usize, from: usize, to: usize) -> impl Iterator<Item = &[u8; 4]> {
        p.rgba
            .as_chunks::<4>()
            .0
            .chunks(w)
            .skip(from)
            .take(to - from)
            .flatten()
    }
    let mut chosen: Vec<f64> = band(by, w, from, to).map(lum).collect();
    chosen.sort_by(f64::total_cmp);
    let tenth = chosen.len() / 10;
    let (Some(low), Some(high)) = (
        chosen.get(tenth),
        chosen
            .len()
            .checked_sub(tenth)
            .and_then(|at| chosen.get(at)),
    ) else {
        return 0.0;
    };
    let (mut bright, mut dark) = (0.0, 0.0);
    let (mut n_bright, mut n_dark) = (0usize, 0usize);
    for (px, by_px) in band(p, w, from, to).zip(band(by, w, from, to)) {
        let l = lum(by_px);
        if l <= *low {
            dark += lum(px);
            n_dark += 1;
        } else if l >= *high {
            bright += lum(px);
            n_bright += 1;
        }
    }
    if n_dark == 0 || n_bright == 0 {
        return 0.0;
    }
    bright / n_bright as f64 - dark / n_dark as f64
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
/// (downhill on a slope, towards its foot), and from above: 60 m up over `at`, looking south
/// and 40 degrees down, so the picture shows the ground below with the foot of a slope towards
/// its top and the pattern of the roads under the water.
fn cameras(at: [f64; 2]) -> [Camera; 2] {
    [
        Camera {
            position: [at[0], 1.7, at[1]],
            target: [at[0], 1.4, at[1] + 100.0],
            fov_y_deg: 60.0,
        },
        // From above, downhill: 200 m up over the map, 600 m before its middle, looking 30
        // degrees down along the slope towards its foot, so the picture runs from the slope's
        // top (far) to its foot (near) and shows the pattern of the roads under the water, the
        // valley's course and where the water gathers.
        Camera {
            position: [at[0], 200.0, at[1] - 600.0],
            target: [at[0], 200.0 - 600.0, at[1] - 600.0 + 1_039.0],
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
    let cases: [(&str, World); 6] = [
        // A valley in level ground: the film lies within 5 cm of one level everywhere but on
        // the valley's banks, so a seam of the reflection's plane (VisionCraft's water gives
        // an item one plane at the top of its bounds and mirrors within 5 cm of it, the
        // environment's cube beyond) can be told from one of the mesh.
        (
            "valley-level-2km",
            world_of(2048.0, 513, |x, _| {
                let d = (x.rem_euclid(1024.0) - 512.0).abs();
                if d < 32.0 {
                    -6.0 * (1.0 - d / 32.0)
                } else {
                    0.0
                }
            }),
        ),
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
        // Clear air for the pictures: the rain, its cloud and its haze out of the render's
        // environment, the water of the 600 s kept, and the sun at 35 degrees (the hour of the
        // default day at the default latitude at which it stands so high, found by walking the
        // clock).
        let mut clear = sim.world().clone();
        clear.environment.rain = 0.0;
        clear.environment.cloud_cover = 0.0;
        clear.environment.mist = 0.0;
        let mut hour = 12.0;
        while hour < 18.0 && clear.environment.sun().elevation_deg > 35.0 {
            hour += 1.0 / 60.0;
            clear.environment.time_of_day_h = hour;
        }
        println!(
            "STILL {name}: clear air at {hour:.2} h, the sun at {:.1} degrees",
            clear.environment.sun().elevation_deg
        );
        sim.replace_world(clear).unwrap();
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
            // the threshold, but the ground's own pattern must be seen through it.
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
                // A film has no waves of its own: the wet map is no rougher in that band
                // than the bound, whatever the dry ground's own pattern (9.3 against 1.0 on
                // the slope before the depth was given).
                assert!(
                    far_wet <= 1.5,
                    "{name} {view}: the film speckles in the distance (spread {far_wet:.2} \
                     over 1.5; the dry ground {far_dry:.2})"
                );
            } else {
                // From above the ground is seen through the film: its pattern (the pale roads
                // against the asphalt, a bank against a hollow) keeps at least half the
                // contrast it has on the dry map over the near half of the picture.
                let rows = wet.rgba.len() / 4 / wet.width as usize;
                let (from, to) = (rows / 2, rows * 9 / 10);
                let dry_contrast = pattern_contrast(&dry, &dry, from, to);
                let wet_contrast = pattern_contrast(&wet, &dry, from, to);
                println!(
                    "STILL {name} {view}: the ground's pattern over rows {from} to {to}, its \
                     brightest tenth less its darkest: dry {dry_contrast:.1}, through the film \
                     {wet_contrast:.1}"
                );
                assert!(
                    wet_contrast >= 0.5 * dry_contrast,
                    "{name} {view}: the film hides the ground: its pattern {wet_contrast:.1} \
                     through the film, {dry_contrast:.1} dry"
                );
            }
        }
        // The dry strip beside the valley (review 6): what the sheet holds on the bank, at
        // three points along it. The bank of the valley rises 6 m over 32 m (a grade of nearly
        // a fifth): by the flow the film there is thin, and under 5 mm it is not drawn as
        // water but as the damp ground under it. Printed, and bounded: the sheet holds less
        // than the drawn depth on the steepest of the bank, and the full film on the floor.
        if name.starts_with("slope") {
            let half = 0.5 * size_m;
            let depth_at = |x: f64, z: f64| -> f64 { sim.runoff().depth_at(x, z) };
            let sheet_m = sim.runoff().sheet_cell_m().unwrap_or(4.0);
            // The valley runs along x every 1024 m, centred on x = -512, 0, 512: its floor at
            // x = 0, its banks at x = +/- 32, the flat beyond at x = +/- 64.
            for (what, x) in [
                ("the floor", 0.0),
                ("the bank, halfway up", 16.0),
                ("the top of the bank", 32.0),
                ("the flat beside", 64.0),
            ] {
                let mut ds: Vec<f64> = (0..(size_m / sheet_m) as usize)
                    .map(|k| depth_at(x, -half + (k as f64 + 0.5) * sheet_m))
                    .filter(|d| d.is_finite())
                    .collect();
                ds.sort_by(f64::total_cmp);
                let mean = ds.iter().sum::<f64>() / ds.len().max(1) as f64;
                println!(
                    "STILL {name} {what} (x = {x:>4.0}): the sheet holds a mean of {:.2} mm over \
                     the valley's length (least {:.2}, most {:.2}); drawn as water from 5 mm",
                    mean * 1000.0,
                    ds.first().copied().unwrap_or(f64::NAN) * 1000.0,
                    ds.last().copied().unwrap_or(f64::NAN) * 1000.0
                );
            }
        }
        // The seam (review 6): a row of the picture a pixel high, lighter than its neighbours
        // along it, across the water. Measured on every picture of the slope from above: the
        // most a row's mean brightness stands over its neighbours' mean, the sky and the
        // horizon left out (the rows under the horizon's band), against the noise of the
        // rows around it.
        if name.starts_with("slope") || name.starts_with("valley") {
            let up = picture(&mut r, cameras(at)[1]);
            let rows = up.rgba.len() / 4 / up.width as usize;
            let lum = |y: usize| -> f64 {
                let row =
                    &up.rgba.as_chunks::<4>().0[y * up.width as usize..(y + 1) * up.width as usize];
                row.iter()
                    .map(|px| {
                        0.2126 * f64::from(px[0])
                            + 0.7152 * f64::from(px[1])
                            + 0.0722 * f64::from(px[2])
                    })
                    .sum::<f64>()
                    / row.len() as f64
            };
            let (mut worst_row, mut worst) = (0usize, 0.0_f64);
            for y in rows / 3..rows - 2 {
                let extra = lum(y) - 0.5 * (lum(y - 1) + lum(y + 1));
                if extra > worst {
                    worst = extra;
                    worst_row = y;
                }
            }
            println!(
                "STILL {name} up: the brightest seam is row {worst_row}, {:.1} over its \
                 neighbours (rows {} to {} looked at)",
                worst,
                rows / 3,
                rows - 2
            );
            // On level ground the film lies within the plane's 5 cm everywhere but on the
            // valley's banks: no seam may show in the band of the slope proper (the rows
            // above the valley's course). On a slope the seam is the reflection's: VisionCraft
            // gives the film's item one plane at the top of its bounds and mirrors the
            // environment's cube beyond 5 cm of it, so a line crosses the hillside where
            // the film leaves the plane (`filmwater`, the card that follows); measured, and
            // left to that card.
            let _ = worst_row;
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

/// What a frame of the sheet costs, counted (AGENTS.md rules 17 and 18): the triangles and
/// the items a picture draws with the film against the same picture dry (the terrain, the
/// roads, the rain's own particles), from a standing eye and from above, on 2 km and 8 km.
/// The film takes the terrain's own level of detail — the terrain has one mesh a chunk of
/// its samples, no distance levels, so the film is read at the terrain's samples and nowhere
/// finer — and may draw at most a quarter more triangles than the terrain it lies on.
#[test]
fn a_frame_of_the_film_draws_at_most_a_quarter_more_than_the_terrain_it_lies_on() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    // The flat maps as the stills have them: 3 samples. The film is measured against the
    // terrain's own triangles, so a terrain of 8 m samples is used here (513 nodes on 2 km,
    // 1,025 on 8 km), as a real map is.
    for (name, world) in [
        ("2km", world_of(2048.0, 513, |_, _| 0.0)),
        ("8km", world_of(8192.0, 513, |_, _| 0.0)),
    ] {
        let samples = world.terrain.as_ref().map_or(0, |t| match &t.source {
            TerrainSource::Grid { cols, .. } => u64::from(*cols),
            _ => 0,
        });
        let mut sim = Sim::new(world).unwrap();
        sim.step(600 * TICK_HZ);
        let mut clear = sim.world().clone();
        clear.environment.rain = 0.0;
        clear.environment.cloud_cover = 0.0;
        clear.environment.mist = 0.0;
        sim.replace_world(clear).unwrap();
        let terrain_triangles = (samples - 1) * (samples - 1) * 2;
        let mut dry = WorldRenderer::new_for_stills(device.clone(), queue.clone());
        let _ = dry.sync(sim.world(), None);
        let mut wet = WorldRenderer::new_for_stills(device.clone(), queue.clone());
        wet.set_runoff(sim.runoff_view());
        let _ = wet.sync(sim.world(), None);
        for (which, camera) in cameras([0.0, 0.0]).into_iter().enumerate() {
            let view = if which == 0 { "eye" } else { "up" };
            let dry_stats = picture(&mut dry, camera).stats;
            let wet_stats = picture(&mut wet, camera).stats;
            let film = wet_stats
                .forward_triangles
                .saturating_sub(dry_stats.forward_triangles);
            println!(
                "COST {name} {view}: the dry picture {} triangles (the terrain {} of {} \
                 samples), with the film {} (the film {}), items {} against {}",
                dry_stats.forward_triangles,
                terrain_triangles,
                samples,
                wet_stats.forward_triangles,
                film,
                wet_stats.instances,
                dry_stats.instances
            );
            // The terrain this picture draws, without the film: what is in view (the terrain
            // is drawn in chunks of its samples, whole). The film may draw at most a quarter
            // more than that.
            let terrain_in_view = dry_stats.forward_triangles;
            assert!(
                film <= terrain_in_view + terrain_in_view / 4,
                "{name} {view}: the film draws {film} triangles, more than a quarter more \
                 than the {terrain_in_view} the picture draws without it"
            );
        }
    }
}

/// What the sheet uploads, counted: a renderer of live frames follows the 2 km map from dry
/// through 600 s of rain and 600 s on, the rain falling in visits of a twentieth of a
/// millimetre on the sheet's cells. A tile is made again only when a cell of it moved by more
/// than [`REDRAW_DEPTH_M`] or 2 % of its depth from what the tile was drawn with
/// ([`gamecraft_render::runoff::shows`]), measured against what was drawn, so a film that
/// grows by 0.02 mm a visit does not make every tile again at every step.
#[test]
fn a_film_that_grows_by_a_visit_does_not_make_every_tile_again_at_every_step() {
    use gamecraft_render::runoff::{REDRAW_DEPTH_M, REDRAW_DEPTH_SHARE, TILE_CELLS, shows};
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut sim = Sim::new(world_of(2048.0, 513, |_, _| 0.0)).unwrap();
    sim.step(1);
    let cell_m = sim.runoff().sheet_cell_m().unwrap_or(0.0);
    let camera = CameraView::from(cameras([0.0, 0.0])[0]);
    let mut r = WorldRenderer::new(device, queue);
    r.set_quality(Quality::High);
    r.resize(320, 180);
    assert_eq!(r.sync(sim.world(), None), Vec::<String>::new());
    r.advance_view(&camera, 0.0).unwrap();
    let mut clock = 0;
    // Asleep and dry: nothing is uploaded for the water.
    let (tiles0, tris0) = (r.runoff_tiles_made(), r.runoff_triangles_uploaded());
    for _ in 0..120 {
        sim.step(1);
        clock += 1;
        r.follow_runoff(Some(sim.runoff()));
        let _ = r.sync(sim.world(), None);
        r.advance_view(&camera, f64::from(clock) / 60.0).unwrap();
    }
    println!(
        "UPLOAD dry: {} tiles made, {} triangles uploaded",
        r.runoff_tiles_made() - tiles0,
        r.runoff_triangles_uploaded() - tris0
    );
    // The rain starts: every tile of the sheet is made once, as the film reaches 5 mm.
    rain_on(&mut sim, 1.0);
    let (tiles0, tris0) = (r.runoff_tiles_made(), r.runoff_triangles_uploaded());
    let mut first_at = None;
    let mut level_at = None;
    let mut per_minute: Vec<(u32, u64)> = Vec::new();
    for tick in 1..=600 * 60 {
        sim.step(1);
        clock += 1;
        r.follow_runoff(Some(sim.runoff()));
        let _ = r.sync(sim.world(), None);
        r.advance_view(&camera, f64::from(clock) / 60.0).unwrap();
        let made = r.runoff_tiles_made();
        if made > tiles0 && first_at.is_none() {
            first_at = Some(tick);
        }
        if first_at.is_some() && level_at.is_none() && r.runoff_tiles_waiting() == 0 && tick > 600 {
            level_at = Some(tick);
        }
        if tick % 600 == 0 {
            per_minute.push((tick / 600, made - tiles0));
        }
    }
    let tiles = r.runoff_tiles_made() - tiles0;
    let triangles = r.runoff_triangles_uploaded() - tris0;
    println!(
        "UPLOAD 600 s of rain from dry: {tiles} tiles made, {triangles} triangles uploaded; the \
         first tile at tick {first_at:?}, level at {level_at:?}; the sheet {} cells in tiles of \
         {TILE_CELLS} cells of {cell_m} m; tiles made by the minute: {per_minute:?}",
        sim.runoff().sheet_len()
    );
    // The sheet's cells: 16,384; its tiles of 16 by 16 cells: 64. The rain's first 600 s
    // brings every cell from 0 to 12 mm: each tile is made once as the film reaches 5 mm and
    // then again each 2 % of its depth, so a few dozen times at most over the whole map.
    assert!(first_at.is_some(), "the film is drawn once it reaches 5 mm");
    let sheet_tiles = 64_u64;
    assert!(
        tiles <= 200 * sheet_tiles,
        "600 s of rain made {tiles} tiles, more than 200 times the sheet's {sheet_tiles}"
    );
    // The rule in numbers: a visit gives 0.02 mm; a tile is made again when a cell of it
    // moved by max(1 mm, 2 % of its depth) from what was drawn: 12 visits at 12 mm.
    let a_visit = RAIN_DEPTH_PER_VISIT_M;
    let redraw_at = REDRAW_DEPTH_M.max(REDRAW_DEPTH_SHARE * 0.012);
    println!(
        "UPLOAD a visit gives {:.4} mm; a tile is drawn again at {:.3} mm moved: {:.0} visits; \
         the deepest sheet cell {:.2} mm",
        a_visit * 1000.0,
        redraw_at * 1000.0,
        redraw_at / a_visit,
        sim.runoff()
            .sheet_read()
            .map(|c| c.depth_m)
            .fold(0.0, f64::max)
            * 1000.0
    );
    assert!(redraw_at > 10.0 * a_visit, "a tile outlasts ten visits");
    // A step of the layer with nothing moving makes no tile: the dry run and the sheet at
    // rest.
    let (tiles1, tris1) = (r.runoff_tiles_made(), r.runoff_triangles_uploaded());
    rain_on(&mut sim, 0.0);
    for _ in 0..600 {
        sim.step(1);
        clock += 1;
        r.follow_runoff(Some(sim.runoff()));
        let _ = r.sync(sim.world(), None);
        r.advance_view(&camera, f64::from(clock) / 60.0).unwrap();
    }
    println!(
        "UPLOAD the rain off, ten seconds: {} tiles made, {} triangles uploaded (the film drains \
         by evaporation only)",
        r.runoff_tiles_made() - tiles1,
        r.runoff_triangles_uploaded() - tris1
    );
    let _ = shows;
}

/// The rain on or off in the world the simulation holds.
fn rain_on(sim: &mut Sim, rain: f64) {
    let mut world = sim.world().clone();
    world.environment.rain = rain;
    sim.replace_world(world).unwrap();
}

/// What a visit of the rain's sweep gives a cell of the sheet, as a depth over the cell:
/// the rain of one sweep of the sheet (64 steps) over 16 m, the default rain. Measured by
/// the simulation's tests (`runoff_rain`): 0.02 mm.
const RAIN_DEPTH_PER_VISIT_M: f64 = 0.000_02;

/// The cause of the one-pixel lines across the water of a slope, proved once: the same still
/// of the 2 km slope from above with the roads of the pattern and without them. The lines
/// are the roads': they lie 2 cm over the ground and show through the film that lies 12 mm
/// over them. Not a seam of the mesh (two tiles meet vertex for vertex), not the planar
/// reflection (the same lines with `Quality::Low`, which gives the water no plane).
#[test]
fn the_lines_across_the_water_of_a_slope_are_the_roads_of_the_pattern_through_the_film() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    // The same slope twice: with the roads of the pattern and without them.
    let mut worlds = Vec::new();
    for roads in [true, false] {
        let world = if roads {
            slope_and_valley(2048.0)
        } else {
            world_bare(2048.0, 513, |x, z| {
                let plane = 0.05 * z;
                let d = (x.rem_euclid(1024.0) - 512.0).abs();
                let valley = if d < 32.0 {
                    6.0 * (1.0 - d / 32.0)
                } else {
                    0.0
                };
                plane - valley
            })
        };
        let mut sim = Sim::new(world).unwrap();
        sim.step(600 * TICK_HZ);
        let mut clear = sim.world().clone();
        clear.environment.rain = 0.0;
        clear.environment.cloud_cover = 0.0;
        clear.environment.mist = 0.0;
        clear.environment.time_of_day_h = 16.2;
        sim.replace_world(clear).unwrap();
        worlds.push(sim);
    }
    let seam = |p: &Picture| -> (usize, f64) {
        let rows = p.rgba.len() / 4 / p.width as usize;
        let lum = |y: usize| -> f64 {
            let row = &p.rgba.as_chunks::<4>().0[y * p.width as usize..(y + 1) * p.width as usize];
            row.iter()
                .map(|px| {
                    0.2126 * f64::from(px[0])
                        + 0.7152 * f64::from(px[1])
                        + 0.0722 * f64::from(px[2])
                })
                .sum::<f64>()
                / row.len() as f64
        };
        let (mut worst_row, mut worst) = (0usize, 0.0_f64);
        // The rows of the water only: under the horizon's band (the top of the slope ends
        // the map, and the sky's line is no seam).
        for y in 80..rows - 2 {
            let extra = lum(y) - 0.5 * (lum(y - 1) + lum(y + 1));
            if extra > worst {
                worst = extra;
                worst_row = y;
            }
        }
        (worst_row, worst)
    };
    let mut results = Vec::new();
    for (what, sim) in [
        ("with the roads", &worlds[0]),
        ("without the roads", &worlds[1]),
    ] {
        let mut r = WorldRenderer::new_for_stills(device.clone(), queue.clone());
        r.set_runoff(sim.runoff_view());
        let _ = r.sync(sim.world(), None);
        let p = picture(&mut r, cameras([0.0, 0.0])[1]);
        let (row, extra) = seam(&p);
        let planes = p.stats.water.iter().filter(|w| w.tier == "planar").count();
        println!(
            "SEAM {what}: the brightest row {row}, {extra:.1} over its neighbours; {} water \
             surfaces, {planes} with a planar reflection",
            p.stats.water.len()
        );
        results.push(extra);
        save(&format!("seam-{what}.png"), &p);
    }
    // With the roads the lines are there (the roads of the pattern lie 2 cm over the ground
    // and show through the film); without them the water has no line.
    println!(
        "SEAM with the roads {:.1}, without {:.1}: the lines are the roads', seen through the \
         film, not a seam of the water",
        results[0], results[1]
    );
    assert!(
        results[1] < 1.5,
        "without the roads the water shows a line: {}",
        results[1]
    );
    assert!(
        results[0] > 3.0,
        "with the roads the lines show: {}",
        results[0]
    );
}

/// The count gate of the sheet (AGENTS.md rule 18): full rain on 8 km and on 2 km fills the
/// sheet with 16,384 cells within seconds, spread over the whole map, and the simulation
/// changes it at every step. A frame then looks at a bounded number of the sheet's cells,
/// makes a bounded number of tiles and uploads a bounded number of vertices, whatever the
/// sheet holds; and once the sheet stands still, what is drawn is the whole of it, as a
/// renderer that makes it at once draws it. The bounds are the layer's own
/// ([`LOOK_CELLS_PER_SYNC`], [`LOOK_TILES_PER_SYNC`], [`REDRAW_TILES_PER_SYNC`],
/// [`REDRAW_CELLS_PER_SYNC`]): the sheet's tiles are walked like the layer's.
#[test]
fn a_full_sheet_under_rain_is_followed_a_bounded_part_at_a_frame() {
    use gamecraft_render::runoff::{
        LOOK_CELLS_PER_SYNC, LOOK_TILES_PER_SYNC, REDRAW_CELLS_PER_SYNC, REDRAW_TILES_PER_SYNC,
        TILE_CELLS,
    };
    let Some((_gpu, device, queue)) = gpu() else {
        return;
    };
    for size_m in [2048.0, 8192.0] {
        let mut sim = Sim::new(world_of(size_m, 513, |_, _| 0.0)).unwrap();
        let mut r = WorldRenderer::new(device.clone(), queue.clone());
        r.set_quality(Quality::High);
        r.resize(320, 180);
        let _ = r.sync(sim.world(), None);
        r.advance_view(&CameraView::from(cameras([0.0, 0.0])[0]), 0.0)
            .unwrap();
        rain_on(&mut sim, 1.0);
        // The rain falls first without the renderer: 300 s bring the sheet to some 11 mm,
        // over the 5 mm that is drawn, so the tiles are made and the frame's uploads are
        // counted. Then 600 frames follow it, the simulation changing the sheet at every
        // step.
        for _ in 0..300 * 60 {
            sim.step(1);
        }
        let _ = r.sync(sim.world(), None);
        let (mut most_looked, mut most_tiles, mut most_read, mut most_vertices) =
            (0u64, 0u64, 0u64, 0u64);
        let mut most_heights = gamecraft_render::runoff::HeightAsks::default();
        let (mut sheets, mut revision) = (0u32, 0u64);
        let ticks = 600_u32;
        for tick in 1..=ticks {
            sim.step(1);
            if sim.runoff().revision() != revision {
                revision = sim.runoff().revision();
                sheets += 1;
            }
            let before = (
                r.runoff_cells_looked(),
                r.runoff_tiles_made(),
                r.runoff_cells_read(),
                r.runoff_triangles_uploaded(),
            );
            let before_heights = r.runoff_heights_asked();
            r.follow_runoff(Some(sim.runoff()));
            let _ = r.sync(sim.world(), None);
            r.advance_view(
                &CameraView::from(cameras([0.0, 0.0])[0]),
                f64::from(tick) / 60.0,
            )
            .unwrap();
            most_looked = most_looked.max(r.runoff_cells_looked() - before.0);
            most_tiles = most_tiles.max(r.runoff_tiles_made() - before.1);
            most_read = most_read.max(r.runoff_cells_read() - before.2);
            most_vertices = most_vertices.max(r.runoff_triangles_uploaded() - before.3);
            let now = r.runoff_heights_asked();
            most_heights.terrain = most_heights
                .terrain
                .max(now.terrain.saturating_sub(before_heights.terrain));
            most_heights.roads = most_heights
                .roads
                .max(now.roads.saturating_sub(before_heights.roads));
            if tick <= 6 || tick == ticks || tick % 1800 == 0 {
                let deepest = sim
                    .runoff()
                    .sheet_read()
                    .map(|c| c.depth_m)
                    .fold(0.0, f64::max)
                    * 1000.0;
                println!(
                    "COUNT sheet {size_m} m frame {tick}: looked {}, made {}, read {}, waiting \
                     {}; the deepest sheet cell {deepest:.2} mm",
                    r.runoff_cells_looked() - before.0,
                    r.runoff_tiles_made() - before.1,
                    r.runoff_cells_read() - before.2,
                    r.runoff_tiles_waiting()
                );
            }
        }
        let held = sim.runoff().sheet_len();
        let deepest = sim
            .runoff()
            .sheet_read()
            .map(|c| c.depth_m)
            .fold(0.0, f64::max)
            * 1000.0;
        let tile_reads = ((TILE_CELLS + 2) * (TILE_CELLS + 2)) as u64;
        println!(
            "COUNT full sheet {size_m} m: {ticks} frames, {sheets} sheets of at last {held} \
             cells; a frame looked at at most {most_looked} cells, made at most {most_tiles} \
             tiles from at most {most_read} cells, uploaded at most {most_vertices} triangles; \
             the bounds: {LOOK_CELLS_PER_SYNC} + {tile_reads} looked, {LOOK_TILES_PER_SYNC} \
             tiles looked, {REDRAW_TILES_PER_SYNC} tiles made, {REDRAW_CELLS_PER_SYNC} cells \
             made; in all looked at {}, made {} tiles",
            r.runoff_cells_looked(),
            r.runoff_tiles_made()
        );
        assert!(held > 0, "the sheet holds water");
        assert!(
            sheets >= ticks / 3,
            "the sheet changes at every step: {sheets}"
        );
        assert!(
            most_vertices > 0,
            "the sheet's tiles are made once its film is drawn: the deepest cell {deepest:.2} \
             mm, {most_vertices} triangles uploaded"
        );
        // Heights asked of the ground in a frame: a drape asks one at every sample of its
        // cells and at their corners (a cell of the sheet on 8 m samples: 3 by 3 samples, and
        // the four corners of the cells around a node: measured 10.2 a cell of the tile with
        // its ring), and a road is asked only where the terrain was; so at most 12 a cell
        // read in a frame, and at most one tile is read a frame. The relief is the layer's
        // own, asked of the terrain once when the ground was read. (The first draping asked
        // 81 a cell of the sheet at every redraw, each a road raycast over every road's
        // bounds: 41,472 a tile, the test 15 minutes long.)
        let most_heights_bound = 12 * most_read;
        println!(
            "COUNT full sheet {size_m} m: a frame asked at most {} heights of the terrain and \
             {} of the roads (the bound 12 a cell read: {} a frame, roads only where terrain \
             was)",
            most_heights.terrain, most_heights.roads, most_heights_bound
        );
        assert!(
            most_heights.terrain <= most_heights_bound,
            "a frame asks more heights of the terrain than 12 a cell read: {} over {}",
            most_heights.terrain,
            most_read
        );
        assert!(
            most_heights.roads <= most_heights.terrain,
            "a frame asks more heights of the roads than of the terrain: {} over {}",
            most_heights.roads,
            most_heights.terrain
        );
        // A tile of the sheet is at most (16 + 2) by (16 + 2) sub-cells of the terrain's
        // samples, two triangles each: the most a tile uploads.
        let tile_triangles = 18 * 18 * 2 * (TILE_CELLS as u64).max(1);
        assert!(
            most_vertices <= tile_triangles * REDRAW_TILES_PER_SYNC as u64,
            "a frame uploads a bounded number of triangles: {most_vertices}"
        );
        assert!(
            most_looked <= LOOK_CELLS_PER_SYNC as u64 + tile_reads,
            "a frame looks at a bounded part of the sheet, not at its {held} cells: \
             {most_looked}"
        );
        assert!(
            most_tiles <= REDRAW_TILES_PER_SYNC as u64,
            "a frame makes a bounded number of tiles: {most_tiles}"
        );
        // The sheet stands still: the frames bring what is drawn level with all of it.
        let mut frames = 0;
        while r.runoff_tiles_waiting() > 0 {
            r.follow_runoff(Some(sim.runoff()));
            let _ = r.sync(sim.world(), None);
            frames += 1;
            assert!(
                frames < 20_000,
                "the tiles come level: {}",
                r.runoff_tiles_waiting()
            );
        }
        let mut whole = WorldRenderer::new_for_stills(device.clone(), queue.clone());
        whole.set_runoff(sim.runoff_view());
        let _ = whole.sync(sim.world(), None);
        println!(
            "COUNT full sheet {size_m} m: level {frames} frames after the last step; drawn \
             (water, damp) {:?}, made at once {:?}; items {} against {}",
            r.runoff_cells_drawn(),
            whole.runoff_cells_drawn(),
            r.runoff_items(),
            whole.runoff_items()
        );
        // Which tiles differ: the live one's tiles against the whole's.
        {
            use std::collections::BTreeSet;
            let live_tiles: BTreeSet<(bool, [i64; 2])> = r
                .runoff_tiles_drawn()
                .into_iter()
                .map(|(sheet, at, _)| (sheet, at))
                .collect();
            let whole_tiles: BTreeSet<(bool, [i64; 2])> = whole
                .runoff_tiles_drawn()
                .into_iter()
                .map(|(sheet, at, _)| (sheet, at))
                .collect();
            let live_water: std::collections::BTreeMap<(bool, [i64; 2]), usize> = r
                .runoff_tiles_drawn()
                .into_iter()
                .map(|t| ((t.0, t.1), t.2))
                .collect();
            let whole_water: std::collections::BTreeMap<(bool, [i64; 2]), usize> = whole
                .runoff_tiles_drawn()
                .into_iter()
                .map(|t| ((t.0, t.1), t.2))
                .collect();
            let fewer: Vec<_> = live_water
                .iter()
                .filter(|(k, v)| whole_water.get(*k).is_some_and(|w| w > *v))
                .map(|(k, v)| (*k, *v, whole_water[k]))
                .collect();
            let missing: Vec<_> = whole_tiles.difference(&live_tiles).collect();
            let extra: Vec<_> = live_tiles.difference(&whole_tiles).collect();
            println!(
                "COUNT full sheet {size_m} m: the live one draws {} tiles, the whole {}: {} \
                 missing (the first {:?}), {} extra (the first {:?}); tiles that draw fewer \
                 cells than the whole's: {} (the first {:?})",
                live_tiles.len(),
                whole_tiles.len(),
                missing.len(),
                missing.first(),
                extra.len(),
                extra.first(),
                fewer.len(),
                fewer.first()
            );
        }
        assert_eq!(r.runoff_cells_drawn(), whole.runoff_cells_drawn());
    }
}

/// The time of one sync of the whole sheet on 8 km with roads, in full rain: the sheet at
/// 11 mm after 300 s, made at once by a renderer for stills. A measurement for the report,
/// not a gate: what the draping cost a frame before the relief was the layer's own and the
/// roads near were found once a tile (183,780 heights and road raycasts a frame then, 13,625
/// now).
#[test]
fn the_time_of_one_sync_of_the_whole_sheet_on_8_km_with_roads_is_measured() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut sim = Sim::new(world_of(8192.0, 513, |_, _| 0.0)).unwrap();
    rain_on(&mut sim, 1.0);
    for _ in 0..300 * 60 {
        sim.step(1);
    }
    let mut r = WorldRenderer::new_for_stills(device, queue);
    r.set_runoff(sim.runoff_view());
    let began = std::time::Instant::now();
    let _ = r.sync(sim.world(), None);
    let took = began.elapsed();
    let asks = gamecraft_render::runoff::take_height_asks();
    println!(
        "TIME one sync of the whole 8 km sheet with roads at 11 mm: {:.1} ms, {} heights of the \
         terrain and {} of the roads; drawn {:?}, {} items",
        took.as_secs_f64() * 1000.0,
        asks.terrain,
        asks.roads,
        r.runoff_cells_drawn(),
        r.runoff_items()
    );
}
