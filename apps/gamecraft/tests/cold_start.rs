//! The first start on a machine whose graphics driver has none of the world's shaders in its
//! cache (`docs/design/hud.md`, *Loading screens*): the loading screen is drawn before any
//! pipeline of the scene is compiled, a stage of it counts them, and the world is drawn once,
//! whole, when the last one is there. Counted, not timed: how long a pipeline takes is the
//! driver's. One test to a process, so that no other compiled a pipeline of the device before.
//!
//! Skips without an adapter (and fails with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft::game::Game;
use gamecraft::loading::LoadStep;
use gamecraft::pipelines::Compiler;
use gamecraft::view::GameView;
use gamecraft_render::image::encode_png;
use gamecraft_render::{LiveTuning, PipelineJob, Quality, WorldRenderer, headless_gpu};
use gamecraft_world::{Component, EntityDraft, Shape, Terrain, TerrainSource, World};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;

fn yard() -> World {
    let mut world = World::new("Yard", 7);
    world.terrain = Some(Terrain {
        size_m: 128.0,
        cell_m: 8.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    for x in [-3.0, 0.0, 3.0] {
        world
            .add_entity(EntityDraft {
                name: format!("Box {x}"),
                position: [x, 0.0, 6.0],
                components: vec![Component::Shape(Shape::default())],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    world
}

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

    /// What `draw` records, read back.
    fn drawn(&self, draw: impl FnOnce(&wgpu::TextureView, &mut wgpu::CommandEncoder)) -> Vec<u8> {
        let target = self.texture.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        draw(&target, &mut encoder);
        let row = WIDTH * 4;
        assert_eq!(row % wgpu::COPY_BYTES_PER_ROW_ALIGNMENT, 0);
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
        buffer.slice(..).get_mapped_range().unwrap().to_vec()
    }
}

/// The picture written to `out/<name>.png`, for a person to look at.
fn keep(name: &str, rgba: &[u8]) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(format!("{name}.png")),
        encode_png(rgba, WIDTH, HEIGHT).unwrap(),
    )
    .unwrap();
}

fn colours(rgba: &[u8]) -> usize {
    rgba.chunks(4)
        .collect::<std::collections::BTreeSet<_>>()
        .len()
}

#[test]
fn a_cold_start_shows_its_screen_first_and_counts_the_pipelines() {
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

    // The screen alone needs none of the pipelines of a frame of the world.
    let mut alone = WorldRenderer::new_live(device.clone(), queue.clone(), Quality::Low, None);
    alone.resize(WIDTH, HEIGHT);
    let every_frame = alone.pipelines_ahead(None);
    assert!(every_frame.len() > 10, "{every_frame:?}");
    let game = Game::new(yard());
    let progress = Default::default();
    alone.set_loading(Some(gamecraft::loading::frame_of(&game, &progress)));
    let screen = canvas.drawn(|target, encoder| alone.draw_loading(target, encoder).unwrap());
    assert!(colours(&screen) > 3, "the screen has words and a bar");
    assert!(
        every_frame.iter().all(|job| !job.is_compiled()),
        "the first picture compiled a pipeline of the scene: {every_frame:?}"
    );

    // The window's frames, which compile in slices here: on threads the count is a race.
    let mut game = game;
    let mut view = GameView::new(
        device.clone(),
        queue.clone(),
        Quality::Low,
        None,
        (WIDTH, HEIGHT),
    );
    view.compile_beside(0, queue.clone());
    let world = until_shown(&canvas, &mut game, &mut view, "open", "cold-start");

    // Nothing was left out of the world's first picture, nor compiled behind it.
    let stats = view.stats();
    let pipelines = &stats["pipelines"];
    assert_eq!(pipelines["late"], 0, "{pipelines}");
    assert_eq!(pipelines["compiled"], pipelines["listed"], "{pipelines}");

    // And it is the picture of a view that compiles as it draws.
    let mut other = Game::new(yard());
    let mut plain = GameView::new(
        device.clone(),
        queue.clone(),
        Quality::Low,
        None,
        (WIDTH, HEIGHT),
    );
    let expected = canvas.drawn(|target, encoder| {
        assert_eq!(plain.load_step(&other, None, (0, 0)), LoadStep::Idle);
        plain.draw(&mut other, target, encoder).unwrap();
    });
    assert!(colours(&expected) > 50, "the world is drawn");
    assert!(world == expected, "the finished picture is another one");

    // Another quality draws with other pipelines: the same stage counts them, no frame of the
    // world comes between, and a change back finds the first ones there.
    view.set_live(Quality::High, LiveTuning::default());
    let high = until_shown(&canvas, &mut game, &mut view, "rebuild", "quality-change");
    assert!(high != world, "the quality changed the picture");
    let pipelines = view.stats()["pipelines"].clone();
    assert_eq!(pipelines["late"], 0, "{pipelines}");
    view.set_live(Quality::Low, LiveTuning::default());
    assert_eq!(view.load_step(&game, None, (0, 0)), LoadStep::Idle);
    canvas.drawn(|target, encoder| {
        view.draw(&mut game, target, encoder).unwrap();
    });
    assert!(!view.loading(), "nothing to compile for a change back");

    // What a played world still turns out to lack is compiled on a thread and counted, once.
    let mut fresh = WorldRenderer::new_live(device, queue.clone(), Quality::Low, None);
    let mut lacking = fresh.pipelines_ahead(None);
    let lacking = lacking.split_off(lacking.len() - 3);
    let mut compiler = Compiler::new(2, queue);
    compiler.play();
    compiler.ask_late(lacking.clone());
    compiler.ask_late(lacking.clone());
    assert_eq!((compiler.late(), compiler.progress().1), (3, 3));
    let clock = std::time::Instant::now();
    while !compiler.is_done() {
        assert!(clock.elapsed().as_secs() < 300, "{:?}", compiler.progress());
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(lacking.iter().all(PipelineJob::is_compiled));
    assert_eq!(compiler.progress(), (3, 3));
}

/// Frames of the window until one is of the world, which is the picture given back: the
/// loading for `cause` came to the pipelines, and its count of them only went up.
fn until_shown(
    canvas: &Canvas,
    game: &mut Game,
    view: &mut GameView,
    cause: &str,
    name: &str,
) -> Vec<u8> {
    let mut counts: Vec<(u64, u64)> = Vec::new();
    let mut screens = 0;
    let world = loop {
        let step = view.load_step(game, None, (0, 0));
        let picture = canvas.drawn(|target, encoder| {
            if step == LoadStep::Screen {
                view.draw_loading(game, target, encoder).unwrap();
            } else {
                view.draw(game, target, encoder).unwrap();
            }
        });
        if !view.loading() {
            break picture;
        }
        let state = view.loading_state(game);
        screens += 1;
        if state["stage"] == "pipelines" {
            let count = |key: &str| state[key].as_u64().unwrap();
            counts.push((count("done"), count("total")));
            let fraction = state["fraction"].as_f64().unwrap();
            let done = count("done") as f64 / count("total") as f64;
            assert!(
                (fraction - done).abs() < 0.02,
                "the bar is the count: {state}"
            );
            assert_eq!(state["cause"], cause);
        }
        if screens == 1 {
            keep(&format!("{name}-1-first-picture"), &picture);
        }
        if counts.len() == 1 || screens % 20 == 0 {
            keep(&format!("{name}-2-pipelines"), &picture);
        }
        assert!(screens < 10_000, "loading does not end: {state}");
    };
    keep(&format!("{name}-3-world"), &world);
    println!("{name}: {screens} screens, the count: {counts:?}");
    assert!(counts.len() > 2, "the stage was seen: {counts:?}");
    assert!(
        counts.windows(2).all(|two| two[0].0 <= two[1].0),
        "the count goes up: {counts:?}"
    );
    let (first, last) = (counts[0], counts[counts.len() - 1]);
    assert!(first.0 < first.1 && last.0 > first.0, "{counts:?}");
    world
}
