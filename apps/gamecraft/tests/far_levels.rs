//! The cooked far levels of a project as the window keeps them: a project opened with
//! `Game::from_project` (what `gamecraft PROJECT` does) hands its cache folder to the view,
//! the first frame merges every far level and keeps it in the project's folder, and the next
//! open loads each one: the same frame, byte for byte. A world that is no project keeps
//! nothing. Skips with one printed line when no GPU adapter exists, and fails instead when
//! `GAMECRAFT_REQUIRE_GPU=1`.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them. Picture statistics are not part of the deterministic
// core, so the platform's powers are fine.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft::game::{Game, Start};
use gamecraft::view::GameView;
use gamecraft_engine::example_world;
use gamecraft_render::{FarCacheStats, Quality, headless_gpu};
use gamecraft_sim::DT;
use std::path::{Path, PathBuf};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// A temporary folder, removed when it goes.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Temp {
        let path =
            std::env::temp_dir().join(format!("gamecraft-window-far-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Temp(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A celled project of 1024 boxes, 30 m apart over 960 m, in one layer: 64 cells of 128 m.
fn boxes_project(dir: &Path) -> PathBuf {
    let project = dir.join("town");
    let layers = project.join("worlds/main/layers/main");
    std::fs::create_dir_all(&layers).unwrap();
    std::fs::write(
        project.join("pack.json"),
        r#"{"gamecraft_pack": 1, "id": "town", "name": "Town", "version": "0.1.0", "worlds": ["main"]}"#,
    )
    .unwrap();
    std::fs::write(
        project.join("worlds/main/world.json"),
        r#"{"gamecraft_world": 1, "name": "Centre", "seed": 5, "default_layer": "main",
            "layers": ["main"], "cell_size_m": 512.0}"#,
    )
    .unwrap();
    let mut text = String::from("{\"gamecraft_layer\": 1, \"entities\": [\n");
    for i in 0..1024 {
        let (x, z) = ((i % 32) as f64 * 30.0, (i / 32) as f64 * 30.0);
        let color = [[0.8, 0.7, 0.6], [0.5, 0.3, 0.2], [0.4, 0.45, 0.5]][i % 3];
        text.push_str(&format!(
            r#"    {{"id":"box-{i}","name":"Box {i}","position":[{x},0.0,{z}],"rotation_y_deg":0.0,"scale":1.0,"components":[{{"type":"shape","kind":"box","size":[10.0,6.0,10.0],"color":[{},{},{}]}}]}}{}"#,
            color[0], color[1], color[2], if i == 1023 { "\n" } else { ",\n" }
        ));
    }
    text.push_str("]}\n");
    std::fs::write(layers.join("0_0.json"), text).unwrap();
    project
}

fn target(device: &wgpu::Device) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("window stand-in"),
        size: wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

fn read_back(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture) -> Vec<u8> {
    let row = WIDTH * 4;
    assert_eq!(row % wgpu::COPY_BYTES_PER_ROW_ALIGNMENT, 0);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: u64::from(row * HEIGHT),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |_| ());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    buffer.slice(..).get_mapped_range().unwrap().to_vec()
}

/// The first frame of a game, as a window shows it: one tick and a draw.
fn first_frame(
    game: &mut Game,
    view: &mut GameView,
    surface: &wgpu::TextureView,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
) {
    game.frame(DT);
    let mut encoder = device.create_command_encoder(&Default::default());
    let problems = view.draw(game, surface, &mut encoder).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    queue.submit([encoder.finish()]);
}

#[test]
fn a_project_the_window_opened_keeps_its_far_levels_and_loads_them_at_the_next_open() {
    let (device, queue) = match headless_gpu() {
        Ok(gpu) => gpu,
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            return;
        }
    };
    let dir = Temp::new("project");
    let project = boxes_project(dir.path());
    let texture = target(&device);
    let surface = texture.create_view(&Default::default());
    let cache = project.join("worlds/main/far-levels/cache");

    // The first open: the window owns the folder, and the first frame merges every far level
    // and keeps it there.
    let mut game = Game::from_project(
        &project,
        &Start {
            menu: false,
            ..Start::default()
        },
    )
    .unwrap();
    assert_eq!(
        game.far_level_cache(),
        Some((cache.clone(), true)),
        "the window opened the project: it may keep the far levels in it"
    );
    let mut cold = GameView::new(
        device.clone(),
        queue.clone(),
        Quality::Medium,
        None,
        (WIDTH, HEIGHT),
    );
    first_frame(&mut game, &mut cold, &surface, &device, &queue);
    // The scene's 64 cells, and the blocks of the horizon level the frame looks at from
    // beyond 2 km (the whole world framed): each merged and kept.
    let stats = cold.far_level_cache_stats();
    assert_eq!((stats.loaded, stats.damaged), (0, 0), "{}", stats.line());
    assert!(
        (64..=68).contains(&stats.merged) && stats.merged == stats.written,
        "64 cells and at most 4 blocks merged and kept: {}",
        stats.line()
    );
    let blocks = stats.merged - 64;
    let files: Vec<String> = std::fs::read_dir(&cache)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        files.len(),
        65 + blocks,
        "the levels and the .gitignore: {files:?}"
    );
    assert!(files.iter().any(|f| f == ".gitignore"), "{files:?}");
    let first = read_back(&device, &queue, &texture);
    drop(cold);
    drop(game);

    // The next open: every far level is loaded, none is merged, and the frame is the same.
    let mut game = Game::from_project(
        &project,
        &Start {
            menu: false,
            ..Start::default()
        },
    )
    .unwrap();
    let mut warm = GameView::new(
        device.clone(),
        queue.clone(),
        Quality::Medium,
        None,
        (WIDTH, HEIGHT),
    );
    first_frame(&mut game, &mut warm, &surface, &device, &queue);
    assert_eq!(
        warm.far_level_cache_stats(),
        FarCacheStats {
            loaded: 64 + blocks,
            merged: 0,
            written: 0,
            damaged: 0,
        },
        "warm: {}",
        warm.far_level_cache_stats().line()
    );
    let second = read_back(&device, &queue, &texture);
    assert_eq!(first, second, "the same frame, byte for byte");
    drop(warm);
    drop(game);

    // A world that is no project has no folder: nothing is kept.
    let game = Game::new(example_world());
    assert_eq!(game.far_level_cache(), None);
}
