//! Plants in the far levels of a cell: a forest beside a house, merged at its farthest level
//! into the merged meshes of its cell (and of the block of the horizon level), drawn where the
//! cell takes over from the plants' own items. The forest is there from 3 km, by its own items
//! near, by both in the band between, by the level far; an edit of one plant rebuilds its cell
//! alone; the pictures are the same cold and warm; a plant the library does not know takes no
//! part and is said once. An ignored test writes the stills `hlod-plants-far.png` and
//! `hlod-plants-near.png` to `out/` and prints what each cost:
//!
//! `cargo test -p gamecraft-render --test hlod_plants stills -- --ignored --nocapture`
//!
//! The GPU tests skip without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_math::Rng;
use gamecraft_render::{
    Camera, FarCacheStats, FarLevelFiles, Picture, PictureRequest, WorldRenderer, encode_png,
    headless_gpu,
};
use gamecraft_world::{
    Component, EntityDraft, Plant, Shape, ShapeKind, Terrain, TerrainLayer, TerrainSource, World,
};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());

const FOREST: usize = 300;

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

fn renderer() -> Option<(MutexGuard<'static, ()>, WorldRenderer)> {
    let (guard, device, queue) = gpu()?;
    Some((guard, WorldRenderer::new(device, queue)))
}

/// A world of bare earth, 8 km square, at noon: the ground under the forest and the house.
fn earth() -> World {
    let mut world = World::new("hlod plants", 1);
    world.terrain = Some(Terrain {
        size_m: 8192.0,
        cell_m: 32.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        layers: vec![TerrainLayer {
            name: "earth".into(),
            color: [0.34, 0.26, 0.16],
            roughness: 0.9,
            material: None,
        }]
        .into(),
        ..Terrain::default()
    });
    world.environment.time_of_day_h = 12.0;
    world
}

fn plant(species: &str, seed: u64) -> Component {
    Component::Plant(Plant {
        species: species.to_string(),
        seed,
        growth: 1.0,
        leaf_density_per_m: None,
    })
}

fn add(
    world: &mut World,
    name: &str,
    position: [f64; 3],
    rotation_y_deg: f64,
    component: Component,
) {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position,
            rotation_y_deg,
            components: vec![component],
            ..EntityDraft::default()
        })
        .unwrap();
}

/// The same ground with the forest and the house, and nothing else.
fn scene() -> World {
    let mut world = earth();
    // A forest of oaks and birches over the cell (0, 0): a jittered 18 by 18 grid, five seeds
    // each (ten distinct plants), every one turned its own way.
    let side = 18;
    let step = 120.0 / side as f64;
    let mut rng = Rng::new(2026);
    for i in 0..FOREST {
        let (gx, gz) = ((i % side) as f64, (i / side) as f64);
        let (x, z) = (
            4.0 + gx * step + rng.range(0.5, step - 0.5),
            4.0 + gz * step + rng.range(0.5, step - 0.5),
        );
        let species = if i % 3 == 0 {
            "betula-pendula"
        } else {
            "quercus-robur"
        };
        add(
            &mut world,
            &format!("Tree {i}"),
            [x, 0.0, z],
            rng.range(0.0, 360.0),
            plant(species, rng.below(5)),
        );
    }
    // A house beside it, in the cell (0, 1): white walls and a red roof.
    add(
        &mut world,
        "House",
        [64.0, 0.0, 160.0],
        0.0,
        Component::Shape(Shape {
            visible: true,
            kind: ShapeKind::Box,
            size: [10.0, 6.0, 8.0],
            color: [0.85, 0.82, 0.74],
            solid: true,
            ..Shape::default()
        }),
    );
    add(
        &mut world,
        "Roof",
        [64.0, 6.0, 160.0],
        0.0,
        Component::Shape(Shape {
            visible: true,
            kind: ShapeKind::Box,
            size: [12.0, 1.5, 10.0],
            color: [0.5, 0.1, 0.07],
            solid: true,
            ..Shape::default()
        }),
    );
    world
}

/// From 3 km west of the forest, a little above it, through a 12 degree field: the forest and
/// the house beside it fill a tenth of the width. The field scales every distance (a lens
/// keeps detail as far as it magnifies), so the cell takes over from 1.7 km and the plants'
/// own items end at 2.7 km: at 3 km only the merged meshes draw.
const FAR: Camera = Camera {
    position: [-2936.0, 300.0, 64.0],
    target: [64.0, 8.0, 64.0],
    fov_y_deg: 12.0,
};

/// Standing 68 m west of the forest, at eye height: the trees fill the view, and the cell's
/// merged meshes have no instance there.
const NEAR: Camera = Camera {
    position: [-64.0, 1.7, 64.0],
    target: [64.0, 10.0, 64.0],
    fov_y_deg: 60.0,
};

/// West of the forest, `distance` from its box, a sixth of the way up, 60 degrees.
fn from_west(distance: f64) -> Camera {
    Camera {
        position: [4.0 - distance, distance / 6.0, 64.0],
        target: [64.0, 10.0, 64.0],
        fov_y_deg: 60.0,
    }
}

/// Over the middle of the block, straight down from `height`: its box (the trees' tops) is
/// `height` less 25 m away.
fn from_above(height: f64) -> Camera {
    Camera {
        position: [96.0, height, 96.0],
        target: [96.0, 0.0, 96.0],
        fov_y_deg: 60.0,
    }
}

fn picture(r: &mut WorldRenderer, camera: Camera) -> Picture {
    r.render(&PictureRequest {
        width: 480,
        height: 270,
        camera,
        time_s: 36000.0,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
}

/// How many pixels of a picture show leaves: green clearly over both red and blue, and not
/// bright (the sky is blue, the earth red, bark and shadows grey or brown).
fn green(p: &Picture) -> usize {
    p.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|&&[r, g, b, _]| {
            i32::from(g) > i32::from(r) + 12 && i32::from(g) > i32::from(b) + 12 && g > 28
        })
        .count()
}

/// Pixels of two pictures of one size that differ in a channel.
fn differing(a: &Picture, b: &Picture) -> usize {
    assert_eq!((a.width, a.height), (b.width, b.height));
    a.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .filter(|(a, b)| a[..3] != b[..3])
        .count()
}

#[test]
fn a_forest_beside_a_house_is_there_from_three_kilometres() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    // The earth alone: the terrain, the apron and the sky, what the scene adds its own to.
    assert_eq!(r.sync(&earth(), None), Vec::<String>::new());
    let base = picture(&mut r, FAR).stats.forward_triangles;
    let w = scene();
    let scene_ms = r.sync(&w, None);
    assert_eq!(scene_ms, Vec::<String>::new(), "{scene_ms:?}");
    let p = picture(&mut r, FAR);
    let stats = p.stats.hlod;
    assert_eq!(
        (stats.cells, stats.drawn, stats.plants),
        (2, 2, FOREST),
        "{stats:?}"
    );
    assert!(
        stats.plant_triangles > 0 && stats.plant_triangles < stats.triangles,
        "the plants' triangles are among the level's, beside the house's: {stats:?}"
    );
    // Nothing near draws: the view pass is the earth's and the two merged meshes.
    assert_eq!(
        p.stats.forward_triangles,
        base + stats.triangles,
        "{:?}",
        p.stats
    );
    let count = green(&p);
    println!(
        "HLOD-PLANTS far 3 km: green {count}, hlod {stats:?}, draws {}, instances {}, view triangles {}",
        p.stats.draws, p.stats.instances, p.stats.forward_triangles
    );
    assert!(
        count >= 200,
        "the forest is there from 3 km: {count} green pixels"
    );
}

#[test]
fn the_forest_is_there_near_in_the_band_and_far() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let w = scene();
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    // Near: the plants' own items draw, the merged meshes have no instance.
    let near = picture(&mut r, from_west(200.0));
    assert_eq!(near.stats.hlod.drawn, 0, "{:?}", near.stats.hlod);
    let near_green = green(&near);
    println!(
        "HLOD-PLANTS 200 m: green {near_green}, instances {}",
        near.stats.instances
    );
    assert!(
        near_green >= 2000,
        "the forest fills the view: {near_green}"
    );
    // The band: the cell's merged meshes took over, and the plants' own items draw on to a
    // cell's diagonal past that. Both are in the picture.
    let band = picture(&mut r, from_west(400.0));
    let band_green = green(&band);
    println!(
        "HLOD-PLANTS 400 m: green {band_green}, hlod {:?}, instances {}",
        band.stats.hlod, band.stats.instances
    );
    assert_eq!(band.stats.hlod.plants, FOREST, "{:?}", band.stats.hlod);
    assert!(
        band.stats.instances > FOREST as u64,
        "the plants' own instances and the far levels': {:?}",
        band.stats
    );
    // Far: only the merged meshes.
    let far = picture(&mut r, from_west(700.0));
    let far_green = green(&far);
    println!(
        "HLOD-PLANTS 700 m: green {far_green}, hlod {:?}, instances {}",
        far.stats.hlod, far.stats.instances
    );
    assert_eq!((far.stats.hlod.drawn, far.stats.hlod.plants), (2, FOREST));
    // No hole: the forest's share of the picture shrinks with the square of the distance,
    // and the merged cards cover a share of it in turn. A forest that vanished at the
    // take-over would leave a tenth of these.
    let share = |count: usize, distance: f64| count as f64 * distance * distance;
    let near_share = share(near_green, 200.0);
    assert!(
        share(band_green, 400.0) >= near_share / 12.0,
        "the band keeps the forest: {near_green} at 200 m, {band_green} at 400 m"
    );
    assert!(
        share(far_green, 700.0) >= near_share / 20.0,
        "the far level keeps the forest: {near_green} at 200 m, {far_green} at 700 m"
    );
}

#[test]
fn an_edit_of_one_plant_rebuilds_its_cell_alone() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let mut w = scene();
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    assert_eq!(r.hlod_builds(), 2, "the forest's cell and the house's");
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    assert_eq!(r.hlod_builds(), 2, "an unchanged world builds nothing");
    let tree = w.entities().find(|e| e.name == "Tree 0").unwrap().id;
    w.entity_mut(tree).unwrap().position[0] += 1.0;
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    assert_eq!(r.hlod_builds(), 3, "a moved plant: its cell alone");
    w.entity_mut(tree)
        .unwrap()
        .set_component(plant("quercus-robur", 9));
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    assert_eq!(r.hlod_builds(), 4, "another seed: its cell alone");
    let house = w.entities().find(|e| e.name == "House").unwrap().id;
    w.entity_mut(house).unwrap().position[2] += 2.0;
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    assert_eq!(r.hlod_builds(), 5, "the house's cell alone");
    w.remove_entity(tree);
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    assert_eq!(r.hlod_builds(), 6, "a removed plant: its cell alone");
    let p = picture(&mut r, FAR);
    assert_eq!(p.stats.hlod.plants, FOREST - 1, "{:?}", p.stats.hlod);
}

#[test]
fn the_block_of_the_horizon_level_merges_the_forest_too() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let w = scene();
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    assert_eq!(r.horizon_merged(), 0);
    // Under the horizon: the two cells' merged meshes.
    let cells = picture(&mut r, from_above(1900.0));
    assert_eq!(
        (cells.stats.hlod.drawn, cells.stats.hlod.plants),
        (2, FOREST)
    );
    // Beyond it: the block's, made in that picture; the same plants and triangles.
    let block = picture(&mut r, from_above(2100.0));
    assert_eq!(r.horizon_merged(), 1);
    assert_eq!(
        (block.stats.hlod.drawn, block.stats.hlod.plants),
        (2, FOREST),
        "a block counts its cells: {:?}",
        block.stats.hlod
    );
    assert_eq!(
        block.stats.hlod.plant_triangles, cells.stats.hlod.plant_triangles,
        "the same plants merged once more"
    );
    assert!(green(&block) >= 20, "the forest from 2.1 km straight down");
}

#[test]
fn a_plant_the_library_does_not_know_takes_no_part_and_is_said_once() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let mut w = scene();
    add(
        &mut w,
        "Odd",
        [300.0, 0.0, 300.0],
        0.0,
        plant("quercus-robr", 1),
    );
    let problems = r.sync(&w, None);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("quercus-robr"), "{}", problems[0]);
    let p = picture(&mut r, FAR);
    assert_eq!(
        (p.stats.hlod.cells, p.stats.hlod.plants),
        (2, FOREST),
        "{:?}",
        p.stats.hlod
    );
    assert_eq!(p.problems, problems);
}

// ------------------------------------------------------------------ the cooked cache

/// A folder of this machine's temporary directory, removed when it goes.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "gamecraft-hlod-plants-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        TempDir(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A folder of cooked far levels as a test host keeps it: a file per level, by its name.
struct Folder {
    dir: PathBuf,
    reads: Rc<Cell<usize>>,
}

impl FarLevelFiles for Folder {
    fn load(&mut self, name: &str) -> Option<Vec<u8>> {
        self.reads.set(self.reads.get() + 1);
        std::fs::read(self.dir.join(name)).ok()
    }

    fn store(&mut self, name: &str, bytes: &[u8]) {
        std::fs::write(self.dir.join(name), bytes).unwrap();
    }

    fn writable(&self) -> bool {
        true
    }
}

fn folder(dir: &Path) -> (Box<dyn FarLevelFiles>, Rc<Cell<usize>>) {
    let reads = Rc::new(Cell::new(0));
    (
        Box::new(Folder {
            dir: dir.to_path_buf(),
            reads: Rc::clone(&reads),
        }),
        reads,
    )
}

#[test]
fn the_pictures_are_the_same_without_the_cache_cold_and_warm() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let w = scene();
    let views = [FAR, from_above(2100.0)];

    // Without a folder nothing is kept or loaded.
    let mut plain = WorldRenderer::new(device.clone(), queue.clone());
    assert_eq!(plain.sync(&w, None), Vec::<String>::new());
    let plain_pictures: Vec<Picture> = views.iter().map(|&c| picture(&mut plain, c)).collect();
    assert_eq!(plain.far_level_cache_stats(), FarCacheStats::default());
    drop(plain);

    // Cold: the cells' levels at the sync and the block's at the picture from beyond the
    // horizon, merged and kept.
    let dir = TempDir::new("cold-warm");
    let (files, _) = folder(dir.path());
    let mut cold = WorldRenderer::new(device.clone(), queue.clone());
    cold.set_far_level_cache(Some(files));
    assert_eq!(cold.sync(&w, None), Vec::<String>::new());
    let cold_pictures: Vec<Picture> = views.iter().map(|&c| picture(&mut cold, c)).collect();
    assert_eq!(
        cold.far_level_cache_stats(),
        FarCacheStats {
            loaded: 0,
            merged: 3,
            written: 3,
            damaged: 0,
        },
        "cold: two cells and the block merged and kept"
    );
    drop(cold);

    // Warm: every level loaded, none merged or kept again; the same pictures.
    let (files, reads) = folder(dir.path());
    let mut warm = WorldRenderer::new(device.clone(), queue.clone());
    warm.set_far_level_cache(Some(files));
    assert_eq!(warm.sync(&w, None), Vec::<String>::new());
    let warm_pictures: Vec<Picture> = views.iter().map(|&c| picture(&mut warm, c)).collect();
    assert_eq!(
        warm.far_level_cache_stats(),
        FarCacheStats {
            loaded: 3,
            merged: 0,
            written: 0,
            damaged: 0,
        }
    );
    assert_eq!(reads.get(), 3, "each was looked for once");
    for (name, (a, b)) in [
        ("3 km", (&plain_pictures[0], &warm_pictures[0])),
        ("above", (&plain_pictures[1], &warm_pictures[1])),
    ] {
        assert_eq!(differing(a, b), 0, "{name}: warm as without the cache");
        assert_eq!(a.stats.hlod, b.stats.hlod, "{name}");
    }
    for (name, (a, b)) in [
        ("3 km", (&cold_pictures[0], &warm_pictures[0])),
        ("above", (&cold_pictures[1], &warm_pictures[1])),
    ] {
        assert_eq!(differing(a, b), 0, "{name}: warm as cold");
    }
}

// ------------------------------------------------------------------ the stills

/// Writes a picture to `out/` at the workspace root, or to `GAMECRAFT_OUT_DIR` when set.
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
#[ignore = "the stills of the report and what they cost: run with --ignored --nocapture"]
fn stills() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let w = scene();
    let start = std::time::Instant::now();
    let problems = r.sync(&w, None);
    let sync_ms = start.elapsed().as_millis();
    for (name, camera) in [("far", FAR), ("near", NEAR)] {
        let start = std::time::Instant::now();
        let p = r
            .render(&PictureRequest {
                width: 1280,
                height: 720,
                camera,
                time_s: 36000.0,
                exposure: None,
                shadow_filter: None,
            })
            .unwrap();
        let picture_ms = start.elapsed().as_millis();
        let count = green(&p);
        println!(
            "HLOD-PLANTS {name}: green {count} of {} pixels, draws {}, instances {}, triangles {}, \
             view triangles {}, hlod {:?}, sync {sync_ms} ms, picture {picture_ms} ms, problems {:?}",
            p.rgba.len() / 4,
            p.stats.draws,
            p.stats.instances,
            p.stats.triangles,
            p.stats.forward_triangles,
            p.stats.hlod,
            problems
        );
        save(&format!("hlod-plants-{name}.png"), &p);
    }
}
