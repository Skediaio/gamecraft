//! Water on the ground on a real GPU (`docs/design/run-water.md`): a puddle with a soaked
//! rim, and beside it a film too thin to draw by itself that lies under the puddle's surface
//! and is covered by it, are drawn on flat ground as a translucent sheet at the water's
//! surface over a darkened rim; they stay through a rebuild of the scene; they go when the layer is emptied; a
//! layer of the same revision is not made again. The GPU tests skip without an adapter (and
//! fail with `GAMECRAFT_REQUIRE_GPU=1`). The test writes `out/render-runoff.png` for a person
//! to look at.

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
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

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

const W: u32 = 480;
const H: u32 = 360;

/// A flat world of 64 m at noon, and its height field.
fn flat() -> (World, HeightField) {
    let mut world = World::new("field", 1);
    let terrain = Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 12.0;
    (world, hf)
}

fn cell(ix: i64, iz: i64, depth_m: f64, wetness: f64) -> RunoffViewCell {
    RunoffViewCell {
        cell: [ix, iz],
        level_m: depth_m,
        depth_m,
        wetness,
        relief_m: 0.0,
    }
}

/// The layer, cells of 4 m: a puddle of twelve cells (8 and 12 cm deep), the ring of ground
/// around it soaked (0.6, and 0.3 farther out), one cell with a film of 2 mm (damp, and the
/// puddle's edge: its ground lies under the puddle's surface), and one cell off the 64 m
/// field, which runs from -32 to 32 (not drawn).
fn layer(revision: u64) -> Arc<RunoffView> {
    let mut cells = Vec::new();
    for ix in -2..1 {
        for iz in -1..2 {
            let depth = if [-2, 0].contains(&ix) { 0.08 } else { 0.12 };
            cells.push(cell(ix, iz, depth, 1.0));
        }
    }
    for (ix, iz) in [
        (-3, -1),
        (-3, 0),
        (-3, 1),
        (1, -1),
        (1, 0),
        (1, 1),
        (-2, 2),
        (-1, 2),
        (0, 2),
        (-2, -2),
        (-1, -2),
        (0, -2),
    ] {
        cells.push(cell(ix, iz, 0.0, 0.6));
    }
    for (ix, iz) in [(2, 0), (2, 1), (-4, 0), (-1, 3), (-1, -3)] {
        cells.push(cell(ix, iz, 0.0, 0.3));
    }
    cells.push(cell(2, -1, 0.002, 0.4));
    cells.push(cell(200, 0, 0.05, 0.5));
    cells.sort_by_key(|c| c.cell);
    Arc::new(RunoffView {
        cell_m: 4.0,
        origin: Default::default(),
        revision,
        cells: cells.into_boxed_slice(),
        sheet: None,
    })
}

fn camera() -> Camera {
    Camera {
        position: [9.0, 13.0, 24.0],
        target: [-2.0, 0.0, 1.5],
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

fn changed(a: &Picture, b: &Picture, threshold: u8) -> usize {
    a.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0.iter())
        .filter(|(pa, pb)| (0..3).any(|k| pa[k].abs_diff(pb[k]) > threshold))
        .count()
}

/// How many pixels of `a` and `b` differ, and the sum of their blue over their red: water and
/// a darkening both change the ground, water makes it bluer.
fn blue_over_red(p: &Picture) -> i64 {
    p.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|px| i64::from(px[2]) - i64::from(px[0]))
        .sum()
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

#[test]
fn water_and_soaked_ground_are_drawn_and_stay_through_a_rebuild() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = flat();
    let _ = picture(&mut r);
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    let bare = picture(&mut r);
    assert_eq!(r.runoff_cells_drawn(), (0, 0));
    assert_eq!(r.runoff_items(), 0);

    // The layer comes after the scene was built: nothing of the world changed, so nothing is
    // rebuilt; the water is made at the sync.
    r.set_runoff(Some(layer(1)));
    let problems = r.sync(&world, Some(&hf));
    assert!(
        !problems.iter().any(|p| p.contains("could not be uploaded")),
        "{problems:?}"
    );
    assert_eq!(r.runoff_cells_drawn(), (9, 27));
    assert_eq!(
        r.runoff_items(),
        3,
        "the water and two bands of soaked ground"
    );
    let with = picture(&mut r);
    save("render-runoff.png", &with);
    assert!(changed(&bare, &with, 2) > 600, "the water changed nothing");
    // The ground under the water and the soaked rim is darker, and the puddle is bluer than
    // the grass around it.
    let (mut darker, mut lighter) = (0usize, 0usize);
    for (a, b) in bare
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(with.rgba.as_chunks::<4>().0)
    {
        let sum = |p: &[u8]| i32::from(p[0]) + i32::from(p[1]) + i32::from(p[2]);
        let (was, is) = (sum(a), sum(b));
        if is + 36 < was {
            darker += 1;
        } else if is > was + 36 {
            lighter += 1;
        }
    }
    println!("{darker} darker, {lighter} lighter");
    assert!(darker > 400, "{darker} darker, {lighter} lighter");
    assert!(
        blue_over_red(&with) > blue_over_red(&bare) + 2_000,
        "the puddle is not bluer than the ground"
    );

    // The same revision again: nothing is made again.
    r.set_runoff(Some(layer(1)));
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.runoff_items(), 3);
    let again = picture(&mut r);
    assert_eq!(changed(&with, &again, 2), 0, "the water moved on its own");

    // Another revision with the same water is made again and draws the same picture.
    r.set_runoff(Some(layer(2)));
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.runoff_items(), 3);
    let remade = picture(&mut r);
    assert_eq!(
        changed(&with, &remade, 2),
        0,
        "the water changed with its revision"
    );

    // A rebuild of the scene (the terrain's mesh is made again) makes the water again, and
    // frees the one before.
    if let Some(terrain) = world.terrain.as_mut() {
        terrain.cell_m = 0.5;
    }
    let rebuilds = r.rebuild_count();
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    assert!(r.rebuild_count() > rebuilds);
    assert_eq!(r.runoff_cells_drawn(), (9, 27));
    assert_eq!(r.runoff_items(), 3);
    let rebuilt = picture(&mut r);
    assert_eq!(changed(&with, &rebuilt, 2), 0, "the water after a rebuild");

    // The layer gone: the water goes, and the ground is the bare one again.
    r.set_runoff(None);
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.runoff_cells_drawn(), (0, 0));
    assert_eq!(r.runoff_items(), 0);
    let emptied = picture(&mut r);
    assert_eq!(
        changed(&bare, &emptied, 2),
        0,
        "the water left something behind"
    );

    // The document's water (a pour where nobody played, a run a session kept) is drawn where
    // the host hands no layer of a running world, and made again when the document's changes.
    world.runoff = Some(gamecraft_world::Runoff {
        cells: vec![
            gamecraft_world::RunoffCell {
                cell: [-1, 0],
                depth_m: 0.1,
                wetness: 0.8,
            },
            gamecraft_world::RunoffCell {
                cell: [0, 0],
                depth_m: 0.06,
                wetness: 0.2,
            },
        ],
        ..gamecraft_world::Runoff::default()
    });
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.runoff_cells_drawn(), (2, 2));
    assert_eq!(r.runoff_items(), 3);
    let poured = picture(&mut r);
    assert!(
        changed(&emptied, &poured, 2) > 300,
        "the document's water is not drawn"
    );
    save("render-runoff-document.png", &poured);
    // A running world's layer takes its place while it plays, the document's comes back after.
    r.set_runoff(Some(layer(7)));
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.runoff_cells_drawn(), (9, 27));
    assert_eq!(changed(&with, &picture(&mut r), 2), 0);
    r.set_runoff(None);
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.runoff_cells_drawn(), (2, 2));
    assert_eq!(changed(&poured, &picture(&mut r), 2), 0);
    // The document keeps no cell: nothing is drawn.
    world.runoff = None;
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.runoff_cells_drawn(), (0, 0));
    assert_eq!(r.runoff_items(), 0);
    assert_eq!(changed(&emptied, &picture(&mut r), 2), 0);

    // An empty layer draws nothing and is not out of date.
    r.set_runoff(Some(Arc::new(RunoffView {
        cell_m: 4.0,
        origin: Default::default(),
        revision: 3,
        cells: Vec::new().into_boxed_slice(),
        sheet: None,
    })));
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.runoff_items(), 0);
}
