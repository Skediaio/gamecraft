//! The plants of a world are made ahead of a build and kept in the host's folder: a world of
//! many plants of few recipes generates each recipe once at each level (the middle one of the
//! plants' own items, the farthest one of the far levels), and a second open of the same
//! folder generates none: every level is read from its file. A file that is cut short, of
//! garbage or empty is generated again, said of and kept again; a file of another generator
//! is generated again without a word. The pictures are the same without a folder, cold, warm
//! and after the damage, to the pixel.
//!
//! Before, an open generated every recipe twice, one after another (the farthest level as
//! the plan of the far levels counted its cells, the middle one as the plants were drawn),
//! at every open: 19.8 s of Spoilbank's first frame for its 560 trees of 560 seeds.
//!
//! The GPU tests skip without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{
    Camera, FarLevelFiles, Picture, PictureRequest, PlantCacheStats, WorldRenderer, headless_gpu,
};
use gamecraft_world::{
    Component, EntityDraft, EntityId, Plant, Shape, ShapeKind, Terrain, TerrainLayer,
    TerrainSource, World,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());

/// The plants of the wood, and the recipes they are of: two birches and two patches of
/// strawberries, three plants of each.
const PLANTS: usize = 12;
const RECIPES: u64 = 4;
/// A level of each recipe at the middle and at the farthest.
const LEVELS: usize = 8;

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

/// A world of bare earth, 2 km square, at noon.
fn earth() -> World {
    let mut world = World::new("plant files", 1);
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
    world
}

fn add(world: &mut World, name: &str, position: [f64; 3], component: Component) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
            position,
            components: vec![component],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The wood: [`PLANTS`] plants of [`RECIPES`] recipes in rows, and a shed beside them.
fn wood() -> World {
    let mut world = earth();
    for i in 0..PLANTS {
        let recipe = i as u64 % RECIPES;
        let species = if recipe < 2 {
            "betula-pendula"
        } else {
            "fragaria-patch"
        };
        add(
            &mut world,
            &format!("Plant {i}"),
            [6.0 * (i % 6) as f64, 0.0, 7.0 * (i / 6) as f64],
            Component::Plant(Plant {
                species: species.to_string(),
                seed: 20 + recipe,
                growth: 1.0,
                leaf_density_per_m: None,
                felled: None,
            }),
        );
    }
    add(
        &mut world,
        "Shed",
        [4.0, 0.0, 16.0],
        Component::Shape(Shape {
            visible: true,
            kind: ShapeKind::Box,
            size: [6.0, 3.0, 5.0],
            color: [0.6, 0.6, 0.62],
            solid: true,
            ..Shape::default()
        }),
    );
    world
}

/// A folder of this machine's temporary directory, removed when it goes.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "gamecraft-plant-files-{tag}-{}-{}",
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

    /// The files of kept plants in the folder, by name, with their bytes.
    fn plants(&self) -> Vec<(String, Vec<u8>)> {
        let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".plant"))
            .map(|name| {
                let bytes = std::fs::read(self.0.join(&name)).unwrap();
                (name, bytes)
            })
            .collect();
        files.sort();
        files
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A host's folder: a file per name.
struct Folder {
    dir: PathBuf,
    writable: bool,
}

impl FarLevelFiles for Folder {
    fn load(&mut self, name: &str) -> Option<Vec<u8>> {
        std::fs::read(self.dir.join(name)).ok()
    }

    fn store(&mut self, name: &str, bytes: &[u8]) {
        std::fs::write(self.dir.join(name), bytes).unwrap();
    }

    fn writable(&self) -> bool {
        self.writable
    }
}

/// A new renderer that keeps its files in `dir` (`None`: nowhere), after its first build of
/// `world`: with the problems the build said.
fn opened(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    world: &World,
    dir: Option<(&TempDir, bool)>,
) -> (WorldRenderer, Vec<String>) {
    let mut r = WorldRenderer::new(device.clone(), queue.clone());
    if let Some((dir, writable)) = dir {
        r.set_far_level_cache(Some(Box::new(Folder {
            dir: dir.path().to_path_buf(),
            writable,
        })));
    }
    let problems = r.sync(world, None);
    (r, problems)
}

/// The plants generated at the middle level and at the farthest.
fn generated(r: &WorldRenderer) -> (u64, u64) {
    (r.plants_generated(), r.far_plants_generated())
}

fn view() -> Camera {
    Camera {
        position: [15.0, 9.0, 40.0],
        target: [15.0, 4.0, 4.0],
        fov_y_deg: 60.0,
    }
}

fn picture(r: &mut WorldRenderer) -> Picture {
    r.render(&PictureRequest {
        width: 320,
        height: 180,
        camera: view(),
        time_s: 36000.0,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
}

#[test]
fn many_plants_of_few_recipes_generate_each_once_a_level_and_none_from_a_warm_folder() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let w = wood();

    // Without a folder: each recipe once at each level, whatever the number of its plants.
    let (mut plain, problems) = opened(&device, &queue, &w, None);
    assert_eq!(problems, Vec::<String>::new());
    assert_eq!(generated(&plain), (RECIPES, RECIPES));
    assert_eq!(plain.plant_cache_stats().loaded, 0);
    assert_eq!(plain.plant_cache_stats().written, 0);
    let plain_picture = picture(&mut plain);
    drop(plain);

    // Cold: the same, and every level is handed to the host to keep.
    let dir = TempDir::new("cold-warm");
    let (mut cold, problems) = opened(&device, &queue, &w, Some((&dir, true)));
    assert_eq!(problems, Vec::<String>::new());
    assert_eq!(generated(&cold), (RECIPES, RECIPES));
    assert_eq!(
        cold.plant_cache_stats(),
        PlantCacheStats {
            loaded: 0,
            generated: LEVELS,
            written: LEVELS,
            damaged: 0,
        }
    );
    assert_eq!(dir.plants().len(), LEVELS);
    let cold_picture = picture(&mut cold);
    assert_eq!(cold_picture.rgba, plain_picture.rgba, "cold draws as plain");
    drop(cold);

    // Warm: nothing is generated at either level, every level is read, nothing kept again.
    let kept = dir.plants();
    let (mut warm, problems) = opened(&device, &queue, &w, Some((&dir, true)));
    assert_eq!(problems, Vec::<String>::new());
    assert_eq!(generated(&warm), (0, 0), "a warm folder generates no plant");
    assert_eq!(
        warm.plant_cache_stats(),
        PlantCacheStats {
            loaded: LEVELS,
            generated: 0,
            written: 0,
            damaged: 0,
        }
    );
    let warm_picture = picture(&mut warm);
    assert_eq!(warm_picture.rgba, plain_picture.rgba, "warm draws as plain");
    assert_eq!(warm_picture.stats.triangles, plain_picture.stats.triangles);
    assert_eq!(dir.plants(), kept, "the files are as they were");
    // A second whole build of the warm renderer reads and generates nothing more.
    let mut moved = w.clone();
    add(
        &mut moved,
        "Barrel",
        [0.0, 0.0, 20.0],
        Component::Shape(Shape {
            visible: true,
            kind: ShapeKind::Box,
            size: [1.0, 1.0, 1.0],
            color: [0.8, 0.3, 0.1],
            solid: true,
            ..Shape::default()
        }),
    );
    assert_eq!(warm.sync(&moved, None), Vec::<String>::new());
    assert_eq!(warm.rebuild_count(), 2);
    assert_eq!(generated(&warm), (0, 0));
    assert_eq!(warm.plant_cache_stats().loaded, LEVELS);
}

#[test]
fn a_corrupt_plant_file_is_generated_again_said_of_and_kept_again() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let w = wood();
    let dir = TempDir::new("corrupt");
    let (mut cold, problems) = opened(&device, &queue, &w, Some((&dir, true)));
    assert_eq!(problems, Vec::<String>::new());
    let sound_picture = picture(&mut cold);
    drop(cold);
    let sound = dir.plants();
    assert_eq!(sound.len(), LEVELS);

    // One file cut in half, one of garbage, one empty, one whose head names another
    // generator (stale, not damaged), and one that is a folder where a file should be.
    let path = |i: usize| dir.path().join(&sound[i].0);
    std::fs::write(path(0), &sound[0].1[..sound[0].1.len() / 2]).unwrap();
    std::fs::write(path(1), vec![0xA5_u8; 10_000]).unwrap();
    std::fs::write(path(2), []).unwrap();
    let mut stale = sound[3].1.clone();
    stale[12] ^= 0xFF;
    std::fs::write(path(3), stale).unwrap();
    std::fs::remove_file(path(4)).unwrap();
    std::fs::create_dir(path(4)).unwrap();

    // A read-only host first: the open is whole, the damaged files are said of and stay.
    let (mut read_only, problems) = opened(&device, &queue, &w, Some((&dir, false)));
    assert_eq!(problems.len(), 3, "{problems:?}");
    for (name, _) in sound.iter().take(3) {
        assert!(
            problems.iter().any(|p| p.contains(name.as_str())
                && p.contains("is damaged")
                && p.contains("generated again; delete it to stop this warning")),
            "{name}: {problems:?}"
        );
    }
    assert_eq!(
        read_only.plant_cache_stats(),
        PlantCacheStats {
            loaded: LEVELS - 5,
            generated: 5,
            written: 0,
            damaged: 3,
        }
    );
    let (middle, farthest) = generated(&read_only);
    assert_eq!(middle + farthest, 5, "only what no sound file gave");
    assert_eq!(picture(&mut read_only).rgba, sound_picture.rgba);
    drop(read_only);
    std::fs::remove_dir(path(4)).unwrap();

    // A host that may write: generated again, said of, and the files are sound again.
    let (mut repaired, problems) = opened(&device, &queue, &w, Some((&dir, true)));
    assert_eq!(problems.len(), 3, "{problems:?}");
    assert!(
        problems
            .iter()
            .all(|p| p.contains("generated again and is kept again")),
        "{problems:?}"
    );
    assert_eq!(
        repaired.plant_cache_stats(),
        PlantCacheStats {
            loaded: LEVELS - 5,
            generated: 5,
            written: 5,
            damaged: 3,
        }
    );
    assert_eq!(picture(&mut repaired).rgba, sound_picture.rgba);
    drop(repaired);
    assert_eq!(dir.plants(), sound, "every file is the sound one again");

    // And the open after that is warm, without a word.
    let (after, problems) = opened(&device, &queue, &w, Some((&dir, true)));
    assert_eq!(problems, Vec::<String>::new());
    assert_eq!(generated(&after), (0, 0));
    assert_eq!(after.plant_cache_stats().loaded, LEVELS);
}
