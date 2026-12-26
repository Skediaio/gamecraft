//! The ruts of the run on a real GPU (`docs/design/vehicle-dynamics.md`, *Step 4*): a trail
//! of rut cells and one deep cell are drawn on flat ground as dark bands lying on it, one
//! item per depth band; they stay through a rebuild of the scene; they go when the layer is
//! emptied; a cell off the terrain is not drawn and nothing is a crash. The GPU tests skip
//! without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`). The test writes
//! `out/render-ruts.png` for a person to look at.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_sim::Ruts;
use gamecraft_world::{HeightField, Terrain, TerrainSource, World};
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

/// The layer: two wheel tracks a car left going east along x, twelve cells each (3 cm and
/// 9 cm deep), and one cell pressed 20 cm deep beside them.
fn layer() -> Ruts {
    let mut ruts = Ruts::empty();
    for i in 0..12 {
        ruts.press([i, -1], 0.03, 120_000.0, 0.0005, 0);
        ruts.press([i, 4], 0.09, 120_000.0, 0.0005, 0);
    }
    ruts.press([6, 1], 0.2, 150_000.0, 0.0005, 0);
    // Off the 64 m field, which runs from -32 to 32: not drawn.
    ruts.press([200, 0], 0.05, 120_000.0, 0.0005, 0);
    ruts
}

fn camera() -> Camera {
    Camera {
        position: [1.5, 2.6, 3.0],
        target: [1.5, 0.0, 0.4],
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
fn ruts_are_drawn_on_the_ground_by_depth_band_and_stay_through_a_rebuild() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (mut world, hf) = flat();
    let _ = picture(&mut r);
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    let bare = picture(&mut r);
    assert_eq!(r.rut_cells_drawn(), 0);
    assert_eq!(r.rut_items(), 0);

    // The layer comes after the scene was built: nothing of the world changed, so nothing is
    // rebuilt; the ruts are made at the sync.
    let ruts = layer();
    r.set_ruts(Some((&ruts, 0)));
    let problems = r.sync(&world, Some(&hf));
    assert!(!problems.iter().any(|p| p.contains("rut")), "{problems:?}");
    assert_eq!(
        r.rut_cells_drawn(),
        25,
        "the cell off the field is not drawn"
    );
    assert_eq!(r.rut_items(), 3, "a band each for 3 cm, 9 cm and 20 cm");
    let with = picture(&mut r);
    save("render-ruts.png", &with);
    // The ruts changed a good few hundred pixels, and far more of them grew darker than
    // lighter: a dark trough in the ground, lit as the ground is.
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
    assert!(
        darker + lighter > 300,
        "{darker} darker and {lighter} lighter pixels"
    );
    assert!(darker > 3 * lighter, "{darker} darker, {lighter} lighter");

    // The same layer again: nothing is made again.
    r.set_ruts(Some((&ruts, 0)));
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.rut_items(), 3);
    let again = picture(&mut r);
    assert_eq!(changed(&with, &again, 2), 0, "the ruts moved on their own");

    // A rebuild of the scene (the terrain's mesh is made again) makes the ruts again, and
    // frees the ones before.
    if let Some(terrain) = world.terrain.as_mut() {
        terrain.cell_m = 0.5;
    }
    let rebuilds = r.rebuild_count();
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    assert!(r.rebuild_count() > rebuilds);
    assert_eq!(r.rut_cells_drawn(), 25);
    assert_eq!(r.rut_items(), 3);
    let rebuilt = picture(&mut r);
    assert_eq!(changed(&with, &rebuilt, 2), 0, "the ruts after a rebuild");

    // The layer emptied: the ruts go, and the ground is the bare one again.
    r.set_ruts(None);
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.rut_cells_drawn(), 0);
    assert_eq!(r.rut_items(), 0);
    let emptied = picture(&mut r);
    assert_eq!(
        changed(&bare, &emptied, 2),
        0,
        "the ruts left something behind"
    );

    // A layer that springs back leaves the same way.
    r.set_ruts(Some((&layer(), 0)));
    let empty = Ruts::empty();
    r.set_ruts(Some((&empty, 0)));
    let problems = r.sync(&world, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(r.rut_items(), 0);
}

/// The layer a document keeps of one rut, `cells` long from `from` east: every such layer
/// stands at the same revision.
fn kept(from: i64, cells: i64) -> Ruts {
    Ruts::from_document(Some(&gamecraft_world::Deformation {
        cells: (0..cells)
            .map(|i| gamecraft_world::RutCell {
                cell: [from + i, 0],
                depth_m: 0.09,
                pressure_pa: 120_000.0,
                recovery_mps: None,
            })
            .collect(),
    }))
}

/// A game begun again, another world opened or a save loaded is another simulation, whose
/// ruts may stand at the very revision the renderer saw last, in other cells: its own are
/// drawn. A copy of a layer, as a simulation put back holds, is another layer too.
#[test]
fn another_layer_at_the_same_revision_has_its_own_ruts_drawn() {
    let Some((_gpu, mut r)) = renderer() else {
        return;
    };
    let (world, hf) = flat();
    let (first, second) = (kept(-6, 2), kept(2, 5));
    assert_eq!(first.revision(), second.revision(), "the case: one number");
    r.set_ruts(Some((&first, 0)));
    assert!(r.sync(&world, Some(&hf)).is_empty());
    assert_eq!(r.rut_cells_drawn(), 2);
    // The second with no frame between in which nothing ran.
    r.set_ruts(Some((&second, 0)));
    assert!(r.sync(&world, Some(&hf)).is_empty());
    assert_eq!(r.rut_cells_drawn(), 5, "the second layer's own ruts");
    // A copy is another layer: read again, and what it holds is drawn.
    let copy = second.clone();
    assert!(!copy.origin().is(second.origin()));
    r.set_ruts(Some((&copy, 0)));
    assert!(r.sync(&world, Some(&hf)).is_empty());
    assert_eq!(r.rut_cells_drawn(), 5);
}
