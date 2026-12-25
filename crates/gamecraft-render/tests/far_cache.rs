//! The cooked far levels of a project: a host that has a folder keeps the merged meshes of a
//! cell (and of a block of the horizon level) as a file, and the renderer loads the file when
//! its key matches instead of merging the cell again. The pictures are the same without the
//! cache, cold (merged and kept) and warm (loaded), byte for byte; a stale or damaged file is
//! merged again and the picture still is; nothing of it reaches the world. The GPU tests skip
//! without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{
    Camera, FarCacheStats, FarLevelFiles, FrameStats, Picture, PictureRequest, Quality,
    WorldRenderer, headless_gpu, pipeline_share_stats,
};
use gamecraft_world::{Component, EntityDraft, Model, Shape, ShapeKind, World};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());

const CRATE: &[u8] = include_bytes!("../../../examples/assets-demo/assets/models/crate.glb");
const THREE_COLOURS: [[f32; 3]; 3] = [[0.6, 0.5, 0.4], [0.2, 0.7, 0.3], [0.8, 0.3, 0.2]];
/// A camera over a corner of the kilometre, looking across it: every cell is far enough for
/// its merged meshes to take over, and none of its blocks is beyond the horizon.
const FAR: Camera = Camera {
    position: [-300.0, 400.0, -300.0],
    target: [500.0, 0.0, 500.0],
    fov_y_deg: 60.0,
};
/// From over the middle of the kilometre, straight down: the four blocks of it are all at the
/// same distance, beyond the horizon, so their merged meshes draw instead of the cells'.
const OVER: Camera = Camera {
    position: [496.0, 2100.0, 496.0],
    target: [496.0, 0.0, 496.0],
    fov_y_deg: 60.0,
};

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

/// A folder of this machine's temporary directory, removed when it goes.
struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> TempDir {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "gamecraft-far-cache-{tag}-{}-{}",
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

/// What the test's folder was asked for.
#[derive(Default)]
struct Tally {
    reads: Cell<usize>,
    writes: Cell<usize>,
}

/// A folder of cooked far levels as a test host keeps it: a file per level, by its name.
struct Folder {
    dir: PathBuf,
    writable: bool,
    tally: Rc<Tally>,
}

impl Folder {
    fn make(dir: &Path, writable: bool) -> (Box<dyn FarLevelFiles>, Rc<Tally>) {
        let tally = Rc::new(Tally::default());
        (
            Box::new(Folder {
                dir: dir.to_path_buf(),
                writable,
                tally: Rc::clone(&tally),
            }),
            tally,
        )
    }
}

impl FarLevelFiles for Folder {
    fn load(&mut self, name: &str) -> Option<Vec<u8>> {
        self.tally.reads.set(self.tally.reads.get() + 1);
        std::fs::read(self.dir.join(name)).ok()
    }

    fn store(&mut self, name: &str, bytes: &[u8]) {
        self.tally.writes.set(self.tally.writes.get() + 1);
        std::fs::write(self.dir.join(name), bytes).unwrap();
    }

    fn writable(&self) -> bool {
        self.writable
    }
}

/// 1024 boxes over a kilometre in three colours (64 cells of 128 m, in four blocks), each
/// fourth cell with a crate at its coarsest level among them.
fn town() -> World {
    let mut w = World::new("cooked far levels", 1);
    let side = 32;
    for i in 0..1024_usize {
        w.add_entity(EntityDraft {
            name: format!("Box {i}"),
            position: [(i % side) as f64 * 32.0, 0.0, (i / side) as f64 * 32.0],
            components: vec![Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [4.0, 3.0, 4.0],
                color: THREE_COLOURS[i % THREE_COLOURS.len()],
                solid: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    }
    for cell in 0..64_usize {
        if cell % 4 != 0 {
            continue;
        }
        w.add_entity(EntityDraft {
            name: format!("Crate {cell}"),
            position: [
                (cell % 8) as f64 * 128.0 + 64.0,
                0.0,
                (cell / 8) as f64 * 128.0 + 64.0,
            ],
            components: vec![Component::Model(Model::of("models/crate.glb"))],
            ..EntityDraft::default()
        })
        .unwrap();
    }
    w
}

/// A renderer that knows the crate.
fn renderer(device: wgpu::Device, queue: wgpu::Queue) -> WorldRenderer {
    let mut r = WorldRenderer::new(device, queue);
    r.provide_asset("models/crate.glb", CRATE.to_vec());
    r
}

/// [`renderer`] for live frames at the highest quality, its pipelines made once for them
/// (`WorldRenderer::new_live`).
fn live_renderer(device: wgpu::Device, queue: wgpu::Queue) -> WorldRenderer {
    let mut r = WorldRenderer::new_live(device, queue, Quality::High, None);
    r.provide_asset("models/crate.glb", CRATE.to_vec());
    r
}

/// A renderer that knows the crate, with `world`'s scene built: the renderer and the sync's
/// problems.
fn synced(device: wgpu::Device, queue: wgpu::Queue, world: &World) -> (WorldRenderer, Vec<String>) {
    let mut r = renderer(device, queue);
    let problems = r.sync(world, None);
    (r, problems)
}

fn picture(r: &mut WorldRenderer, camera: Camera) -> Picture {
    r.render(&PictureRequest {
        width: 320,
        height: 240,
        camera,
        time_s: 0.0,
        exposure: None,
        shadow_filter: None,
    })
    .unwrap()
}

fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn the_pictures_are_the_same_without_the_cache_cold_and_warm() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let w = town();
    let text = w.to_json().unwrap();

    // Without a folder nothing is kept or loaded.
    let (mut plain, problems) = synced(device.clone(), queue.clone(), &w);
    assert_eq!(problems, Vec::<String>::new(), "{problems:?}");
    let plain_far = picture(&mut plain, FAR);
    let plain_over = picture(&mut plain, OVER);
    assert_eq!(plain.far_level_cache_stats(), FarCacheStats::default());
    let cells = plain_far.stats.hlod.cells;
    assert_eq!(cells, 64, "every cell has a far level");
    // Each renderer here is new, so nothing of the scene is kept from the one before, and
    // only one is alive at a time: the pictures and the counts are compared, not the
    // renderers, and on a software adapter a renderer's pipelines hold about 0.7 GB and a
    // picture's own set 0.9 GB more (`docs/decisions.md`, 2026-12-03).
    drop(plain);

    // Cold: every level is merged and kept, the cells' at the sync and the blocks' at the
    // first picture that looks from beyond the horizon.
    let dir = TempDir::new("cold-warm");
    let (folder, cold_tally) = Folder::make(dir.path(), true);
    let mut cold = renderer(device.clone(), queue.clone());
    cold.set_far_level_cache(Some(folder));
    assert_eq!(cold.sync(&w, None), Vec::<String>::new());
    let cold_far = picture(&mut cold, FAR);
    let cold_over = picture(&mut cold, OVER);
    assert_eq!(
        cold.far_level_cache_stats(),
        FarCacheStats {
            loaded: 0,
            merged: 64 + 4,
            written: 64 + 4,
            damaged: 0,
        },
        "cold: 64 cells and 4 blocks merged and kept"
    );
    assert_eq!(cold_tally.reads.get(), 68, "each was looked for first");
    let names = files(dir.path());
    assert_eq!(names.len(), 68, "{names:?}");
    assert!(names.iter().all(|n| n.ends_with(".bin")), "{names:?}");
    assert_eq!(names.iter().filter(|n| n.starts_with("cell_")).count(), 64);
    assert_eq!(names.iter().filter(|n| n.starts_with("block_")).count(), 4);
    drop(cold);

    // Warm: every level is loaded, none is merged or kept again.
    let (folder, warm_tally) = Folder::make(dir.path(), true);
    let mut warm = renderer(device.clone(), queue.clone());
    warm.set_far_level_cache(Some(folder));
    let problems = warm.sync(&w, None);
    assert_eq!(problems, Vec::<String>::new(), "{problems:?}");
    let warm_far = picture(&mut warm, FAR);
    let warm_over = picture(&mut warm, OVER);
    assert_eq!(
        warm.far_level_cache_stats(),
        FarCacheStats {
            loaded: 64 + 4,
            merged: 0,
            written: 0,
            damaged: 0,
        },
        "warm: 64 cells and 4 blocks loaded"
    );
    assert_eq!(warm_tally.writes.get(), 0, "nothing to keep again");

    // The pictures are the same, byte for byte: the counts, the problems and the pixels.
    for (name, plain, other) in [
        ("far, cold", &plain_far, &cold_far),
        ("over, cold", &plain_over, &cold_over),
        ("far, warm", &plain_far, &warm_far),
        ("over, warm", &plain_over, &warm_over),
    ] {
        assert_eq!(
            (plain.width, plain.height),
            (other.width, other.height),
            "{name}"
        );
        assert_eq!(plain.stats.hlod, other.stats.hlod, "{name}");
        assert_eq!(
            plain.stats.forward_triangles, other.stats.forward_triangles,
            "{name}"
        );
        assert_eq!(plain.problems, other.problems, "{name}");
        assert_eq!(plain.rgba, other.rgba, "{name}: the pixels");
    }
    // The crates are among what was merged (a model's part, not a shape's colour).
    assert!(
        plain_far.stats.hlod.triangles > 1024 * 12,
        "{:?}",
        plain_far.stats.hlod
    );
    // Nothing of it reaches the world.
    assert_eq!(w.to_json().unwrap(), text);
}

#[test]
fn a_stale_or_damaged_file_is_merged_again_and_the_picture_still_matches() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let w = town();
    let (mut plain, _) = synced(device.clone(), queue.clone(), &w);
    let plain_far = picture(&mut plain, FAR);
    let plain_over = picture(&mut plain, OVER);
    // Only the pictures are kept of a renderer (one alive at a time).
    drop(plain);

    let dir = TempDir::new("damaged");
    let (folder, _) = Folder::make(dir.path(), true);
    let mut cold = renderer(device.clone(), queue.clone());
    cold.set_far_level_cache(Some(folder));
    assert_eq!(cold.sync(&w, None), Vec::<String>::new());
    let _ = picture(&mut cold, FAR);
    let _ = picture(&mut cold, OVER);
    assert_eq!(cold.far_level_cache_stats().written, 68);
    drop(cold);

    // Three files go bad: one keeps another content's key (an edit: stale, no word), one is
    // cut short, and one block's holds other bytes than its lengths say.
    let path = |name: &str| dir.path().join(name);
    let stale = path("cell_0_0.bin");
    let mut bytes = std::fs::read(&stale).unwrap();
    let key_at = 8 + 4 + 1 + 16;
    bytes[key_at] ^= 0x01;
    std::fs::write(&stale, &bytes).unwrap();
    let cut = path("cell_1_0.bin");
    let bytes = std::fs::read(&cut).unwrap();
    std::fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
    let block = path("block_0_0.bin");
    let mut bytes = std::fs::read(&block).unwrap();
    // The first part's number of vertices (after the file's head and the part's colour).
    let vertices_at = 8 + 4 + 1 + 16 + 8 + 4 + 1 + 12;
    bytes[vertices_at..vertices_at + 4].copy_from_slice(&0xffff_fff0_u32.to_le_bytes());
    std::fs::write(&block, &bytes).unwrap();

    let (folder, tally) = Folder::make(dir.path(), true);
    let mut warm = renderer(device.clone(), queue.clone());
    warm.set_far_level_cache(Some(folder));
    let problems = warm.sync(&w, None);
    let warm_far = picture(&mut warm, FAR);
    let warm_over = picture(&mut warm, OVER);
    assert_eq!(
        warm.far_level_cache_stats(),
        FarCacheStats {
            loaded: 68 - 3,
            merged: 3,
            written: 3,
            damaged: 2,
        },
        "the three are merged again and kept again; the cut and the rewritten ones are damaged, \
         the other key is only stale"
    );
    assert_eq!(tally.writes.get(), 3);
    assert_eq!(warm_far.rgba, plain_far.rgba, "far: the pixels");
    assert_eq!(warm_over.rgba, plain_over.rgba, "over: the pixels");
    // The cut cell file is said of in the sync's problems (the block's is said with the
    // frame's statistics only: a frame has no problems of its own); a stale one is not a
    // problem (an edit makes it so).
    let said: Vec<&String> = problems
        .iter()
        .filter(|p| p.contains("cooked far level") && p.contains("merged again"))
        .collect();
    assert_eq!(said.len(), 1, "{problems:?}");
    assert!(said[0].contains("(1, 0)"), "{}", said[0]);
    assert!(
        !problems.iter().any(|p| p.contains("(0, 0)")),
        "{problems:?}"
    );
    drop(warm);
    // What was kept again reads: a second warm run loads all 68.
    let (folder, _) = Folder::make(dir.path(), true);
    let mut again = renderer(device, queue);
    again.set_far_level_cache(Some(folder));
    assert_eq!(again.sync(&w, None), Vec::<String>::new());
    // The same two pictures in the same order as above: a renderer's first picture and its
    // second differ in a pixel here and there (the renderer's own jitter from frame to frame).
    let _ = picture(&mut again, FAR);
    let again_over = picture(&mut again, OVER);
    assert_eq!(again.far_level_cache_stats().loaded, 68);
    assert_eq!(again.far_level_cache_stats().merged, 0);
    assert_eq!(again_over.rgba, plain_over.rgba);
}

#[test]
fn a_folder_that_may_not_be_written_is_only_read() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let w = town();
    let dir = TempDir::new("read-only");
    let (folder, tally) = Folder::make(dir.path(), false);
    let mut r = renderer(device, queue);
    r.set_far_level_cache(Some(folder));
    assert_eq!(r.sync(&w, None), Vec::<String>::new());
    assert_eq!(
        r.far_level_cache_stats(),
        FarCacheStats {
            loaded: 0,
            merged: 64,
            written: 0,
            damaged: 0,
        },
        "no file yet: merged, and nothing kept"
    );
    assert!(!dir.path().exists() || files(dir.path()).is_empty());
    assert_eq!(
        tally.writes.get(),
        0,
        "a host that may not write is not asked to"
    );
}

#[test]
fn a_new_renderer_compiles_its_pipelines_once() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let r = renderer(device, queue);
    assert_eq!(
        r.pipeline_families(),
        1,
        "made for the quality the renderer starts with, none for another shading kept beside \n         them: on a software adapter a set of pipelines holds close to 700 MB"
    );
}

#[test]
fn a_renderer_made_for_live_frames_compiles_its_pipelines_once() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let eye = Camera {
        position: [0.0, 20.0, 40.0],
        target: [0.0, 0.0, 0.0],
        fov_y_deg: 60.0,
    };
    for quality in [Quality::Medium, Quality::High] {
        let mut r = WorldRenderer::new_live(device.clone(), queue.clone(), quality, None);
        r.resize(64, 36);
        assert_eq!(r.sync(&World::new("empty", 1), None), Vec::<String>::new());
        let target = target(&device);
        let mut encoder = device.create_command_encoder(&Default::default());
        r.draw(&eye, 0.0, &target, &mut encoder).unwrap();
        queue.submit([encoder.finish()]);
        assert_eq!(
            r.pipeline_families(),
            1,
            "{quality:?}: the pipelines are made for the shaders a live frame is drawn with, \
             and a frame makes no second set"
        );
        // One renderer alive at a time.
        drop(r);
    }
    // A renderer made with `new` and told its quality after has two sets: the fast shaders'
    // pipelines of `new`, and the full shaders' of every live quality beside them.
}

/// The pipelines belong to the device, not to a renderer: the second renderer on it compiles
/// none, live or for pictures, while the first lives and after it is gone.
#[test]
fn a_second_renderer_on_the_device_compiles_no_pipelines() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let picture_of = |r: &mut WorldRenderer| {
        assert_eq!(r.sync(&World::new("empty", 1), None), Vec::<String>::new());
        picture(r, FAR)
    };
    let live = || WorldRenderer::new_live(device.clone(), queue.clone(), Quality::Medium, None);
    let stills = || WorldRenderer::new_for_stills(device.clone(), queue.clone());
    // Whatever the tests before this one left: the first of each kind makes sure of its own.
    let first_live = live();
    let mut first_stills = stills();
    let first_picture = picture_of(&mut first_stills);
    let compiled = pipeline_share_stats(&device).compiled;
    assert!(compiled >= 2, "a scene set and a sampled one at least");

    let second_live = live();
    let mut second_stills = stills();
    let second_picture = picture_of(&mut second_stills);
    assert_eq!(
        (
            second_live.pipeline_builds(),
            second_stills.pipeline_builds()
        ),
        (0, 0),
        "found what the first ones compiled"
    );
    assert_eq!(second_live.pipeline_families(), 1, "and holds one family");
    assert_eq!(second_picture.rgba, first_picture.rgba, "the same picture");
    drop((first_live, first_stills, second_live, second_stills));
    let mut third_stills = stills();
    let third_picture = picture_of(&mut third_stills);
    assert_eq!(live().pipeline_builds(), 0, "kept for the next renderer");
    assert_eq!(third_picture.rgba, first_picture.rgba);
    assert_eq!(
        pipeline_share_stats(&device).compiled,
        compiled,
        "no set was compiled after the first renderers"
    );
}

/// A texture a live frame can be drawn into, 64 by 36.
fn target(device: &wgpu::Device) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: 64,
                height: 36,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Bgra8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

#[test]
fn a_live_frame_loads_a_cached_block_instead_of_merging_it() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let w = town();
    // The window's path: a sync, then live frames from beyond the horizon, which make the
    // blocks they first look at. Without a folder each is merged in its frame.
    let eye = Camera {
        position: [496.0, 2100.0, 496.0],
        target: [496.0, 0.0, 496.0],
        fov_y_deg: 60.0,
    };
    let frames = |r: &mut WorldRenderer| -> Vec<FrameStats> {
        let target = target(&device);
        (0..6)
            .map(|_| {
                let mut encoder = device.create_command_encoder(&Default::default());
                r.draw(&eye, 0.0, &target, &mut encoder).unwrap();
                queue.submit([encoder.finish()]);
                r.frame_stats()
            })
            .collect()
    };
    let mut r_plain = live_renderer(device.clone(), queue.clone());
    r_plain.resize(64, 36);
    assert_eq!(r_plain.sync(&w, None), Vec::<String>::new());
    let plain: Vec<FrameStats> = frames(&mut r_plain);
    // The frames' statistics are compared, not the renderers: one alive at a time.
    drop(r_plain);

    // Cold: the cells at the sync, the four blocks in the first frames.
    let dir = TempDir::new("live");
    let (folder, _) = Folder::make(dir.path(), true);
    let mut r_cold = live_renderer(device.clone(), queue.clone());
    r_cold.resize(64, 36);
    r_cold.set_far_level_cache(Some(folder));
    assert_eq!(r_cold.sync(&w, None), Vec::<String>::new());
    let cold: Vec<FrameStats> = frames(&mut r_cold);
    assert_eq!(
        r_cold.far_level_cache_stats(),
        FarCacheStats {
            loaded: 0,
            merged: 68,
            written: 68,
            damaged: 0,
        }
    );
    drop(r_cold);

    // Warm: the cells at the sync, the four blocks loaded in the frames that first take them
    // over: the same triangles in every frame.
    let (folder, _) = Folder::make(dir.path(), true);
    let mut r_warm = live_renderer(device.clone(), queue.clone());
    r_warm.resize(64, 36);
    r_warm.set_far_level_cache(Some(folder));
    assert_eq!(r_warm.sync(&w, None), Vec::<String>::new());
    assert_eq!(
        r_warm.far_level_cache_stats().loaded,
        64,
        "the cells at the sync"
    );
    let warm: Vec<FrameStats> = frames(&mut r_warm);
    assert_eq!(
        r_warm.far_level_cache_stats(),
        FarCacheStats {
            loaded: 68,
            merged: 0,
            written: 0,
            damaged: 0,
        }
    );
    let triangles: Vec<u64> = plain.iter().map(|f| f.forward_triangles).collect();
    for (name, run) in [("cold", &cold), ("warm", &warm)] {
        let got: Vec<u64> = run.iter().map(|f| f.forward_triangles).collect();
        assert_eq!(got, triangles, "{name}: the same triangles in every frame");
    }
}
