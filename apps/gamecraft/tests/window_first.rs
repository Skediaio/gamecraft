//! A window whose game is still being read (`docs/design/hud.md`, *The window opens first*):
//! its loading screen is drawn before a file of the project is there, takes the pack's look
//! when that is known, and says why a game cannot be opened, with a button that closes.
//!
//! Skips without an adapter (and fails with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft::args::Args;
use gamecraft::game::{Game, Start};
use gamecraft::loading::{LONG_SLICE_MS, LoadStep, SLICE_MS};
use gamecraft::opening::{Ask, News, Opening};
use gamecraft::view::GameView;
use gamecraft_render::{Quality, headless_gpu};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;

struct Canvas {
    device: wgpu::Device,
    queue: wgpu::Queue,
    texture: wgpu::Texture,
}

impl Canvas {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Canvas {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("canvas"),
            size: wgpu::Extent3d {
                width: WIDTH,
                height: HEIGHT,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        Canvas {
            device: device.clone(),
            queue: queue.clone(),
            texture,
        }
    }

    /// The loading screen of `game` in `view`, read back and written to `out/<name>.png`.
    fn screen(&self, view: &mut GameView, game: &mut Game, name: &str) -> Vec<u8> {
        let target = self.texture.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        view.provide_assets(game.poll_assets());
        view.draw_loading(game, &target, &mut encoder).unwrap();
        let row = WIDTH * 4;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: u64::from(row * HEIGHT),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
            },
            self.texture.size(),
        );
        self.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| ());
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        let rgba = buffer.slice(..).get_mapped_range().unwrap().to_vec();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
        std::fs::create_dir_all(&dir).unwrap();
        let png = gamecraft_render::image::encode_png(&rgba, WIDTH, HEIGHT).unwrap();
        std::fs::write(dir.join(format!("window-first-{name}.png")), png).unwrap();
        rgba
    }
}

/// A project of one pack in a folder of its own, removed at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str, layer: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("gc-first-{name}-{}", std::process::id()));
        for (path, text) in [
            (
                "pack.json",
                r#"{"gamecraft_pack": 1, "id": "tiny", "name": "Tiny", "version": "1.0.0",
                    "worlds": ["main"]}"#,
            ),
            (
                "worlds/main/world.json",
                r#"{"name": "Tiny Isle", "seed": 3}"#,
            ),
            ("worlds/main/layers/base.json", layer),
            (
                "loading/default.json",
                r#"{"gamecraft_loading": 1, "id": "default",
                    "background": {"color": [0.25, 0.02, 0.02, 1]},
                    "widgets": [
                      {"kind": "text", "anchor": "center", "offset": [0, -0.1], "size": 0.08,
                       "bind": "loading.title", "color": [1, 0.9, 0.6, 1]},
                      {"kind": "bar", "anchor": "center", "offset": [0, 0], "size": 0.03,
                       "length": 1.0, "range": [0, 1], "bind": "loading.fraction",
                       "color": [1, 0.75, 0.2, 1], "back_color": [0, 0, 0, 0.5]}
                    ]}"#,
            ),
        ] {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        Folder(dir)
    }

    fn open(&self) -> Opening {
        let args = Args {
            world: Some(self.0.clone()),
            ..Args::default()
        };
        Opening::begin(Ask::of(&args).unwrap()).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn next(opening: &mut Opening) -> News {
    let clock = Instant::now();
    loop {
        match opening.news() {
            News::Nothing if clock.elapsed() < Duration::from_secs(60) => {
                std::thread::sleep(Duration::from_millis(1));
            }
            news => return news,
        }
    }
}

#[test]
fn the_screen_is_there_before_the_game_and_says_why_there_is_none() {
    let (device, queue) = match headless_gpu() {
        Ok(gpu) => gpu,
        Err(e) if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") => {
            panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}")
        }
        Err(e) => {
            println!("skipping GPU test: {e}");
            return;
        }
    };
    let canvas = Canvas::new(&device, &queue);
    let window = || {
        let size = (WIDTH, HEIGHT);
        GameView::new(device.clone(), queue.clone(), Quality::Low, None, size)
    };

    let good = Folder::new("good", r#"{"gamecraft_layer": 1, "entities": []}"#);
    let mut opening = good.open();
    let mut view = window();
    // Nothing is heard of the reading yet: the engine's own screen.
    let progress = opening.progress();
    assert_eq!(view.open_step(progress, None), LoadStep::Screen);
    let state = view.loading_state(opening.shown());
    assert_eq!(
        (&state["stage"], &state["cause"]),
        (&"project".into(), &"open".into())
    );
    let plain = canvas.screen(&mut view, opening.shown(), "1-plain");
    // The pack's look, with nothing of the project but its small files.
    assert!(matches!(next(&mut opening), News::Cover));
    view.open_step((1, 4), None);
    let covered = canvas.screen(&mut view, opening.shown(), "2-pack");
    assert_ne!(plain, covered);
    let bar = view.loading_state(opening.shown())["fraction"].clone();
    let News::Game(mut game) = next(&mut opening) else {
        panic!("the game is read");
    };
    // The game's own loading goes on with the same screen and the same bar.
    let step = view.load_step(&game, None, (0, 1));
    assert_eq!(step, LoadStep::Screen);
    let state = view.loading_state(&game);
    assert_eq!(state["stage"], "files");
    assert!(state["fraction"].as_f64().unwrap() >= bar.as_f64().unwrap());
    canvas.screen(&mut view, &mut game, "3-game");

    // A game that plays as it opens: its start goes on from there too.
    let start = Start {
        slices: true,
        menu: false,
        ..Start::default()
    };
    let playing = Game::from_project(&good.0, &start).unwrap();
    let mut view = window();
    view.open_step((3, 4), None);
    let bar = view.loading_state(&playing)["fraction"].as_f64().unwrap();
    assert!(bar > 0.0);
    view.load_step(&playing, None, (0, 1));
    let state = view.loading_state(&playing);
    assert_eq!(state["stage"], "start");
    assert!(state["fraction"].as_f64().unwrap() >= bar, "{state}");

    // A slice grows with what a picture costs, within bounds, and only under the screen.
    assert_eq!(view.slice_ms(), SLICE_MS);
    view.screen_took(3.0);
    assert!((view.slice_ms() - 57.0).abs() < 1e-9, "{}", view.slice_ms());
    view.screen_took(40.0);
    assert_eq!(view.slice_ms(), LONG_SLICE_MS);
    assert_eq!(window().slice_ms(), SLICE_MS);

    // What is wrong with a file is told on the pack's own screen, with a button to close.
    let broken = Folder::new("broken", "{ not json");
    let mut opening = broken.open();
    let mut view = window();
    assert!(matches!(next(&mut opening), News::Cover));
    view.open_step((0, 0), None);
    assert!(!view.loading_failed());
    let News::Refused(why) = next(&mut opening) else {
        panic!("the layer is refused");
    };
    assert!(why.contains("base.json"), "{why}");
    view.open_step(opening.progress(), opening.why());
    assert!(view.loading_failed());
    let frame = view.loading_frame(opening.shown()).unwrap();
    assert_eq!(frame.error.as_deref(), opening.why());
    assert_eq!(frame.back, "Close");
    let refused = canvas.screen(&mut view, opening.shown(), "4-refused");
    assert_ne!(refused, covered);
}
