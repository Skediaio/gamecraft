//! A whole build prepared in slices draws what a whole build at once draws, and the loading
//! screen is drawn as its file says (`docs/design/hud.md`, *Loading screens*).
//!
//! - A preparation gives the loop back within its budget while the machine's threads make
//!   the plants (more than one thread, where the machine has them), its count goes up while
//!   they do, its stages only move forward, and the sync after it generates no plant.
//! - What it generates it keeps in the host's folder, and the next one reads it from there.
//! - The sliced build and the whole build end with the same counts (plants generated, far
//!   levels generated, builds) and the same picture, byte for byte. With
//!   `GAMECRAFT_LOADING_OUT=<dir>` both pictures are written there, for their sha256.
//! - The loading screen's picture has its background, its bar filled to the fraction, and a
//!   failure's panel with the Back button where [`gamecraft_render::loading::back_button`]
//!   says.
//!
//! The GPU tests skip without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_project::loading::{Stage, Tracker, builtin};
use gamecraft_project::locale::Catalog as Langs;
use gamecraft_project::streaming::StreamingSettings;
use gamecraft_render::loading::{LoadingFrame, back_button};
use gamecraft_render::theme::Theme;
use gamecraft_render::{
    Camera, FarLevelFiles, Picture, PictureRequest, PrepareStage, Preparing, WorldRenderer,
    encode_png, headless_gpu,
};
use gamecraft_world::{Component, EntityDraft, Plant, Terrain, TerrainLayer, TerrainSource, World};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

static SERIAL: Mutex<()> = Mutex::new(());

/// Plants of three species, every one its own recipe.
const PLANTS: usize = 18;
/// Their species, the textures of each of which are made with them.
const SPECIES: usize = 3;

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

/// Bare earth at noon with a grove of plants.
fn grove() -> World {
    let mut world = World::new("grove", 1);
    world.terrain = Some(Terrain {
        size_m: 2048.0,
        cell_m: 32.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        layers: vec![TerrainLayer {
            name: "earth".into(),
            color: [0.34, 0.26, 0.16],
            roughness: 0.9,
            material: None,
            made_of: None,
        }]
        .into(),
        ..Terrain::default()
    });
    world.environment.time_of_day_h = 12.0;
    let species = ["betula-pendula", "quercus-robur", "pinus-sylvestris"];
    for i in 0..PLANTS {
        world
            .add_entity(EntityDraft {
                name: format!("Plant {i}"),
                position: [6.0 * (i % 6) as f64, 0.0, 7.0 * (i / 6) as f64],
                components: vec![Component::Plant(Plant {
                    species: species[i % species.len()].to_string(),
                    seed: 100 + i as u64,
                    growth: 0.6 + 0.02 * i as f64,
                    leaf_density_per_m: None,
                    felled: None,
                })],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    world
}

fn picture(r: &mut WorldRenderer) -> Picture {
    r.render(&PictureRequest {
        width: 320,
        height: 180,
        camera: Camera {
            position: [15.0, 8.0, 40.0],
            target: [15.0, 4.0, 7.0],
            fov_y_deg: 60.0,
        },
        time_s: 36000.0,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
}

fn write(name: &str, p: &Picture) {
    if let Ok(dir) = std::env::var("GAMECRAFT_LOADING_OUT") {
        let png = encode_png(&p.rgba, p.width, p.height).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(std::path::Path::new(&dir).join(name), png).unwrap();
    }
}

/// Runs the preparation of `r` that was just `begun` to its end, in calls of a few
/// milliseconds: the different counts of plants made that its calls said, in order.
fn prepared(r: &mut WorldRenderer, begun: Preparing) -> Vec<u64> {
    let began = Instant::now();
    let mut last = begun;
    let mut counts = vec![begun.done];
    while last.stage != PrepareStage::Ready {
        let clock = Instant::now();
        let now = r.prepare_some(&mut || clock.elapsed() < Duration::from_millis(4));
        assert!(now.stage >= last.stage, "{now:?} after {last:?}");
        if now.stage == last.stage {
            assert!(now.done >= last.done, "{now:?} after {last:?}");
            if now.done > last.done {
                counts.push(now.done);
            }
        }
        last = now;
        assert!(
            began.elapsed() < Duration::from_secs(600),
            "the preparation does not end: {now:?}"
        );
    }
    counts
}

/// A host's folder in memory, shared with the test.
struct Shelf(Rc<RefCell<BTreeMap<String, Vec<u8>>>>);

impl FarLevelFiles for Shelf {
    fn load(&mut self, name: &str) -> Option<Vec<u8>> {
        self.0.borrow().get(name).cloned()
    }

    fn store(&mut self, name: &str, bytes: &[u8]) {
        self.0.borrow_mut().insert(name.to_string(), bytes.to_vec());
    }

    fn writable(&self) -> bool {
        true
    }
}

#[test]
fn a_preparation_keeps_its_plants_and_the_next_reads_them() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let world = grove();
    let files = Rc::new(RefCell::new(BTreeMap::new()));
    let levels = 2 * PLANTS;
    for (loaded, generated) in [(0, levels), (levels, 0)] {
        let mut r = WorldRenderer::new(device.clone(), queue.clone());
        r.set_far_level_cache(Some(Box::new(Shelf(files.clone()))));
        let begun = r.begin_preparation(&world);
        assert_eq!(begun.plants_total, (PLANTS + SPECIES) as u64);
        prepared(&mut r, begun);
        let stats = r.plant_cache_stats();
        assert_eq!((stats.loaded, stats.generated), (loaded, generated));
        assert_eq!((stats.written, stats.damaged), (generated, 0));
        // The textures of the species with them: drawn once, then read.
        let drawn = if generated == 0 { 0 } else { SPECIES };
        let textures = r.plant_texture_stats();
        assert_eq!((textures.loaded, textures.drawn), (SPECIES - drawn, drawn));
        assert_eq!(r.preparation_threads() == 0, generated == 0 || one_core());
        // Everything is held now: nothing to prepare.
        assert_eq!(r.begin_preparation(&world).stage, PrepareStage::Ready);
    }
    // The far level of the grove's one cell is made ahead too, and kept in a file of its own.
    let files = files.borrow();
    let plants = files.keys().filter(|name| name.ends_with(".plant"));
    assert_eq!(plants.count(), levels + SPECIES);
    assert_eq!(files.len(), levels + SPECIES + 1);
}

/// Whether the machine generates without threads.
fn one_core() -> bool {
    std::thread::available_parallelism().map_or(1, |n| n.get()) == 1
}

#[test]
fn a_build_prepared_in_slices_draws_what_a_whole_build_draws() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let world = grove();

    // At once.
    let mut whole = WorldRenderer::new(device.clone(), queue.clone());
    let problems = whole.sync(&world, None);
    let whole_picture = picture(&mut whole);

    // Between frames: the threads make the plants, the count goes up, the stages move
    // forward only. Every plant stands, so each is made at both levels in its own stage.
    let mut sliced = WorldRenderer::new(device, queue);
    let begun = sliced.begin_preparation(&world);
    assert_eq!(begun.stage, PrepareStage::Plants);
    assert_eq!(
        (begun.plan_total, begun.plants_total),
        (0, (PLANTS + SPECIES) as u64)
    );
    let counts = prepared(&mut sliced, begun);
    assert!(
        counts.iter().filter(|done| **done < PLANTS as u64).count() > 2,
        "the bar moved while the plants were made: {counts:?}"
    );
    assert_eq!(sliced.preparation(), None);
    let threads = sliced.preparation_threads();
    assert!(
        threads > 1 || one_core(),
        "{threads} thread made the plants"
    );

    // The far levels are on the GPU, and none of them is in the scene yet.
    assert!(sliced.far_levels_ahead() > 0);

    // The build after it generates nothing: it is short.
    let generated = (sliced.plants_generated(), sliced.far_plants_generated());
    assert_eq!(sliced.sync(&world, None), problems);
    assert_eq!(
        (sliced.plants_generated(), sliced.far_plants_generated()),
        generated,
        "the build after the preparation generated plants"
    );

    // Every level made ahead is the build's.
    assert_eq!(sliced.far_levels_ahead(), 0);

    // The same counts and the same picture.
    assert_eq!(sliced.plants_generated(), whole.plants_generated());
    assert_eq!(sliced.far_plants_generated(), whole.far_plants_generated());
    assert_eq!(sliced.rebuild_count(), whole.rebuild_count());
    let sliced_picture = picture(&mut sliced);
    write("whole.png", &whole_picture);
    write("sliced.png", &sliced_picture);
    assert_eq!(sliced_picture.stats, whole_picture.stats);
    assert!(
        sliced_picture.rgba == whole_picture.rgba,
        "the sliced build draws another picture"
    );

    // A preparation of a world whose plants are all held is ready at once.
    let again = sliced.begin_preparation(&world);
    assert_eq!(again.stage, PrepareStage::Ready);
}

/// A world without a plant: its models and images are uploaded one a step, with a count, and the
/// build uploads none of them and draws what a build at once draws.
#[test]
fn the_models_and_images_of_a_world_without_plants_are_uploaded_before_its_build() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let assets = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/assets-demo/assets/"
    );
    let mut world = grove();
    let plants: Vec<_> = world.entities().map(|e| e.id).collect();
    for id in plants {
        world.remove_entity(id);
    }
    for (i, asset) in ["models/crate.glb", "models/fence.glb"].iter().enumerate() {
        world
            .add_entity(EntityDraft {
                name: format!("Model {i}"),
                position: [12.0 + 5.0 * i as f64, 0.0, 20.0],
                components: vec![Component::Model(gamecraft_world::Model::of(*asset))],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    let renderer = || {
        let mut r = WorldRenderer::new(device.clone(), queue.clone());
        for asset in ["models/crate.glb", "models/fence.glb"] {
            r.provide_asset(asset, std::fs::read(format!("{assets}{asset}")).unwrap());
        }
        r
    };
    let mut whole = renderer();
    let problems = whole.sync(&world, None);
    let mut sliced = renderer();
    let mut p = sliced.begin_preparation(&world);
    assert_eq!((p.stage, p.total), (PrepareStage::Uploads, 0));
    let mut done = Vec::new();
    while p.stage != PrepareStage::Ready {
        p = sliced.prepare_some(&mut || false);
        done.push((p.done, p.total));
    }
    // Two models, read and then uploaded, one thing a call.
    assert!(
        done.starts_with(&[(0, 4), (1, 4), (2, 4), (3, 4), (4, 4)]),
        "{done:?}"
    );
    let made = (sliced.model_uploads(), sliced.model_reads());
    assert_eq!(made.0, 2);
    assert_eq!(sliced.sync(&world, None), problems);
    assert_eq!((sliced.model_uploads(), sliced.model_reads()), made);
    assert!(picture(&mut sliced).rgba == picture(&mut whole).rgba);
    // Nothing is left to upload, and in play nothing would have been waited for.
    assert_eq!(sliced.begin_preparation(&world).stage, PrepareStage::Ready);
    let mut played = renderer();
    let begun = played.begin_preparation_in_play(&world);
    assert_eq!(begun.stage, PrepareStage::Ready);
}

/// While cells are streamed the preparation is for the cells round the view: their plants are
/// made, those that stand far away are not, and the build generates none.
#[test]
fn a_streamed_preparation_makes_the_plants_of_the_cells_round_the_view() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut world = grove();
    for i in 0..4 {
        world
            .add_entity(EntityDraft {
                name: format!("Far plant {i}"),
                position: [900.0 + 6.0 * f64::from(i), 0.0, 900.0],
                components: vec![Component::Plant(Plant {
                    species: "quercus-robur".into(),
                    seed: 500 + i as u64,
                    growth: 0.5,
                    leaf_density_per_m: None,
                    felled: None,
                })],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    let streamed = || {
        let mut r = WorldRenderer::new(device.clone(), queue.clone());
        r.set_streaming(StreamingSettings {
            radius_m: 200.0,
            band_m: 20.0,
            cell_m: 100.0,
            ..StreamingSettings::default()
        })
        .unwrap();
        r.set_view_point([15.0, 8.0, 40.0]);
        r
    };
    let mut whole = streamed();
    let problems = whole.sync(&world, None);
    let mut sliced = streamed();
    let begun = sliced.begin_preparation(&world);
    assert_eq!(
        (begun.plan_total, begun.plants_total),
        (0, (PLANTS + SPECIES) as u64)
    );
    prepared(&mut sliced, begun);
    assert!(sliced.far_levels_ahead() > 0);
    let generated = (sliced.plants_generated(), sliced.far_plants_generated());
    assert_eq!(sliced.sync(&world, None), problems);
    assert_eq!(sliced.far_levels_ahead(), 0);
    // A build in parts says where its time went, as a whole build does.
    let took = sliced.last_build_timings();
    for part in [took.plants_ms, took.far_ms, took.ground_ms, took.plan_ms] {
        assert!(part > 0.0, "{took:?}");
    }
    assert_eq!(
        (sliced.plants_generated(), sliced.far_plants_generated()),
        generated,
        "the build after the preparation generated plants"
    );
    assert!(
        picture(&mut sliced).rgba == picture(&mut whole).rgba,
        "the sliced build draws another picture"
    );
}

/// The pixel at `x`, `y`.
fn at(p: &Picture, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * p.width + x) * 4) as usize;
    [p.rgba[i], p.rgba[i + 1], p.rgba[i + 2]]
}

#[test]
fn the_loading_screen_draws_its_background_bar_and_failure() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut r = WorldRenderer::new(device, queue);
    let langs = Langs::engine();
    let texts = (&langs, "en".to_string());
    let screen = builtin();
    let mut t = Tracker::new(&[Stage::Plan, Stage::Plants, Stage::Scene]);
    t.report(Stage::Plants, 280, 560, 4000.0);
    r.set_loading(Some(LoadingFrame::of(
        screen.clone(),
        t.progress(),
        "Grove",
        &texts,
    )));
    let (w, h) = (640_u32, 360_u32);
    let p = r.loading_still(w, h).unwrap();
    write("screen.png", &p);
    assert!(p.problems.is_empty(), "{:?}", p.problems);
    // The corner is the background.
    let bg = screen.background.color;
    let want = bg.map(|c| (c * 255.0).round() as i32);
    let corner = at(&p, 2, 2);
    for k in 0..3 {
        assert!(
            (i32::from(corner[k]) - want[k]).abs() <= 2,
            "{corner:?} vs {want:?}"
        );
    }
    // The bar, across the middle at its offset: filled to the fraction on the left, the
    // rest dimmer on the right.
    let fraction = t.progress().fraction;
    assert!(fraction > 0.3 && fraction < 0.9, "{fraction}");
    let row = h / 2;
    let left = at(&p, w / 2 - (h as f32 * 0.45) as u32, row);
    let right = at(&p, w / 2 + (h as f32 * 0.45) as u32, row);
    let sum = |c: [u8; 3]| c.iter().map(|v| u32::from(*v)).sum::<u32>();
    assert!(sum(left) > sum(right) + 60, "fill {left:?}, rest {right:?}");
    assert!(sum(right) > sum(corner), "the rest of the bar is drawn too");

    // A failure: the panel and the Back button where the window hit-tests it.
    t.fail("The session closed while the world was received.", 5000.0);
    r.set_loading(Some(LoadingFrame::of(
        screen,
        t.progress(),
        "Grove",
        &texts,
    )));
    let failed = r.loading_still(w, h).unwrap();
    write("failed.png", &failed);
    let [x0, y0, x1, y1] = back_button([w as f32, h as f32], &Theme::default());
    let inside = at(
        &failed,
        ((x0 + x1) / 2.0) as u32 - 20,
        ((y0 + y1) / 2.0) as u32,
    );
    assert!(
        sum(inside) > sum(corner) + 60,
        "the Back button is drawn: {inside:?}"
    );
    // The bar is gone while it failed.
    let left_failed = at(&failed, w / 2 - (h as f32 * 0.45) as u32, row);
    assert_ne!(left_failed, left);
}
