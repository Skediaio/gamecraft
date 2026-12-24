//! Plants in the far levels of a cell: a forest beside a house, merged at its farthest level
//! into the merged meshes of its cell (and of the block of the horizon level), drawn where the
//! cell takes over from the plants' own items.
//!
//! Before the far levels took plants, a plant's own items never ended by distance: the forest
//! was drawn plant by plant from anywhere (300 instances of a 7000-triangle level), beside a
//! house that its cell drew merged. It was there from 3 km, and it is there now, as one merged
//! item beside the house's: by its own items near, by both in the band between (the items end a
//! cell's diagonal past the cell's take-over), by the level far. What the change is worth is in
//! the counts of the wide view: draws, instances and triangles (`docs/decisions.md`, 2026-12-07).
//! An edit of one plant rebuilds its cell alone; the pictures are the same cold and warm; a
//! plant the library does not know takes no part and is said once. An ignored test writes the
//! stills `hlod-plants-far.png` and `hlod-plants-near.png` to `out/` and prints what each cost:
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
            made_of: None,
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
        felled: None,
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
    forest(&mut world);
    house(&mut world);
    world
}

/// The same ground with the house alone: what the forest adds is measured against it.
fn house_alone() -> World {
    let mut world = earth();
    house(&mut world);
    world
}

/// A forest of 300 oaks and birches over the cell (0, 0).
fn forest(world: &mut World) {
    // A jittered 18 by 18 grid, five seeds each (ten distinct plants), every one turned its
    // own way.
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
            world,
            &format!("Tree {i}"),
            [x, 0.0, z],
            rng.range(0.0, 360.0),
            plant(species, rng.below(5)),
        );
    }
}

/// A house beside the forest, in the cell (0, 1): white walls and a red roof.
fn house(world: &mut World) {
    add(
        world,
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
        world,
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
}

/// From 3 km west of the forest, a little above it, through a 12 degree field: the forest and
/// the house beside it fill a tenth of the width. The field scales every distance (a lens
/// keeps detail as far as it magnifies: 5.5 times here), so the cell takes over from 1.7 km
/// and the plants' own items end at 2.7 km: at 3 km only the merged meshes draw.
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

/// The mean colour of a rectangle of a picture, in shares of its width and height.
fn mean(p: &Picture, x0: f64, y0: f64, x1: f64, y1: f64) -> [f64; 3] {
    let (w, h) = (p.width as usize, p.height as usize);
    let x0 = (x0 * w as f64) as usize;
    let x1 = (x1 * w as f64) as usize;
    let y0 = (y0 * h as f64) as usize;
    let y1 = (y1 * h as f64) as usize;
    let mut sum = [0_u64; 3];
    let mut n = 0;
    for row in 0..h {
        if row < y0 || row >= y1 {
            continue;
        }
        for col in x0..x1 {
            let px = &p.rgba[(row * w + col) * 4..(row * w + col) * 4 + 3];
            for c in 0..3 {
                sum[c] += u64::from(px[c]);
            }
            n += 1;
        }
    }
    assert!(n > 0, "an empty rectangle");
    sum.map(|s| s as f64 / n as f64)
}

/// Whether a picture of the far view shows the forest where [`FAR`] looks, at the centre: its
/// band is greener than red and clearly darker than the earth beside it (measured on the code
/// before the far levels took plants: (118, 137, 132) against (173, 164, 156); the merged
/// level's cards cover more of it than the near level's leaf clusters do).
fn shows_the_forest(p: &Picture) -> Result<[f64; 3], String> {
    // The forest's band: the camera looks at the middle of it; 120 m wide at 3 km through a
    // 21.2 degree horizontal field is a share of 0.108 of the width, and about 25 m tall.
    let forest = mean(p, 0.446, 0.468, 0.554, 0.514);
    let earth = [
        mean(p, 0.30, 0.468, 0.408, 0.514),
        mean(p, 0.592, 0.468, 0.70, 0.514),
    ];
    let earth: [f64; 3] = std::array::from_fn(|c| (earth[0][c] + earth[1][c]) / 2.0);
    let dark = earth.iter().sum::<f64>() - forest.iter().sum::<f64>();
    if forest[1] < forest[0] + 6.0 {
        return Err(format!(
            "the band at the centre is not green: {forest:?}, the earth beside it {earth:?}"
        ));
    }
    if dark < 60.0 {
        return Err(format!(
            "the band at the centre is not darker than the earth: {forest:?} against              {earth:?} ({dark:.0})"
        ));
    }
    Ok(forest)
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
fn a_forest_beside_a_house_is_there_from_three_kilometres_by_one_merged_item() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    // The house alone, in the far view: what the forest adds is measured against it.
    let mut w = house_alone();
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    let alone = picture(&mut r, FAR).stats;
    assert_eq!(
        (alone.hlod.cells, alone.hlod.plants),
        (1, 0),
        "{:?}",
        alone.hlod
    );
    // The house and the forest.
    w = scene();
    let problems = r.sync(&w, None);
    assert_eq!(problems, Vec::<String>::new(), "{problems:?}");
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
    // The forest adds its cell's merged mesh and nothing else: the plants' own items ended
    // a cell's diagonal past the cell's take-over (2.7 km through this field), so no plant's
    // instance draws. What the view pass submits is the house's view and the plants' triangles.
    assert_eq!(
        p.stats.forward_triangles,
        alone.forward_triangles + stats.plant_triangles,
        "the house alone {:?}, with the forest {:?}",
        alone,
        p.stats
    );
    // The forest is there: a green band, darker than the earth, where the camera looks.
    let band = shows_the_forest(&p).unwrap_or_else(|e| panic!("{e}"));
    let count = green(&p);
    println!(
        "HLOD-PLANTS far 3 km: green {count}, band {band:?}, hlod {stats:?}; draws {} against \
         the house alone {}, instances {} against {}, view triangles {} against {}, far parts \
         {:?}",
        p.stats.draws,
        alone.draws,
        p.stats.instances,
        alone.instances,
        p.stats.forward_triangles,
        alone.forward_triangles,
        r.far_parts(),
    );
    // Before the far levels took plants this view drew 300 instances of the plants' own items
    // (2172166 view triangles, 625 instances, 119 draws on the same machine); now the forest is
    // one instance: its cell's.
    // One instance per part of the forest's cell (its four: bark and leaves of two species),
    // and its draws in the view and the cascades it casts into: 4 instances and 12 draws
    // where the plants' own items were 300 instances and 63 draws.
    assert!(
        p.stats.instances < alone.instances + 20,
        "no plant's own instance draws: {:?} against the house alone {:?}",
        p.stats,
        alone
    );
    assert!(
        p.stats.draws > alone.draws && p.stats.draws < alone.draws + 20,
        "the forest's cell costs its parts' draws, not its plants': {:?} against the house \
         alone {:?}",
        p.stats,
        alone
    );
    assert!(
        count >= 10,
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
    println!(
        "HLOD-PLANTS above 1900 m: green {}, draws {}, instances {}, view triangles {}, hlod {:?}",
        green(&cells),
        cells.stats.draws,
        cells.stats.instances,
        cells.stats.forward_triangles,
        cells.stats.hlod
    );
    assert_eq!(
        (cells.stats.hlod.drawn, cells.stats.hlod.plants),
        (2, FOREST)
    );
    // Beyond it: the block's, made in that picture; the same plants and triangles.
    let block = picture(&mut r, from_above(2100.0));
    println!(
        "HLOD-PLANTS above 2100 m: green {}, draws {}, instances {}, view triangles {}, hlod {:?}",
        green(&block),
        block.stats.draws,
        block.stats.instances,
        block.stats.forward_triangles,
        block.stats.hlod
    );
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
/// `reads` counts the far levels looked for; the plants kept beside them are not counted.
struct Folder {
    dir: PathBuf,
    reads: Rc<Cell<usize>>,
}

impl FarLevelFiles for Folder {
    fn load(&mut self, name: &str) -> Option<Vec<u8>> {
        if !name.ends_with(".plant") {
            self.reads.set(self.reads.get() + 1);
        }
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
    assert_eq!(reads.get(), 3, "each far level was looked for once");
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
