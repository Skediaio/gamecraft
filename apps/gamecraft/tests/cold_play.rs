//! What comes into a game after a cold start: a soldier, a vehicle with glass, smoke, a flash
//! and rain, none of which stood in the world when it was opened. The list of pipelines the
//! loading screen compiled ([`gamecraft_render::WorldRenderer::pipelines_ahead`]) has them all,
//! so no frame of the game comes late for one, and each is in the picture of the very frame it
//! comes in. One test to a process, so that no other compiled a pipeline of the device before.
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
use gamecraft::view::GameView;
use gamecraft_render::{Quality, headless_gpu};
use gamecraft_world::{Prefab, Terrain, TerrainSource, World};
use serde_json::{Value, json};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;
const SOLDIER: &str = "characters/mannequin.glb";
const SOLDIER_FILE: &[u8] = include_bytes!("../../../examples/characters/mannequin.glb");
const CAR: &str = "models/car.gltf";

/// A yard with nobody in it, whose prefabs are a soldier and a car.
fn yard() -> World {
    let mut world = World::new("Yard", 7);
    world.terrain = Some(Terrain {
        size_m: 128.0,
        cell_m: 8.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    let prefab = |id: &str, components: Value| -> Prefab {
        serde_json::from_value(json!({"id": id, "components": components})).unwrap()
    };
    world.prefabs = vec![
        prefab(
            "soldier",
            json!([{"type": "character"}, {"type": "model", "asset": SOLDIER}]),
        ),
        prefab("car", json!([{"type": "model", "asset": CAR}])),
    ]
    .into();
    world
}

/// A panel of paint with one of glass above it, each two metres wide.
fn car() -> Vec<u8> {
    let quad = |y: f32| {
        [
            [-1.0, y, 0.0],
            [1.0, y, 0.0],
            [1.0, y + 1.0, 0.0],
            [-1.0, y + 1.0, 0.0],
        ]
    };
    let mut bytes = Vec::new();
    for corner in quad(0.0).into_iter().chain(quad(1.0)) {
        bytes.extend(corner.into_iter().flat_map(f32::to_le_bytes));
    }
    for i in [0u16, 1, 2, 0, 2, 3, 0, 2, 1, 0, 3, 2] {
        bytes.extend(i.to_le_bytes());
    }
    let part = |at: usize, material: usize| json!({"attributes": {"POSITION": at}, "indices": 2, "material": material});
    let positions = |view: usize, y: f32| {
        json!({"bufferView": view, "componentType": 5126, "count": 4, "type": "VEC3",
            "min": [-1.0, y, 0.0], "max": [1.0, y + 1.0, 0.0]})
    };
    json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [part(0, 0), part(1, 1)]}],
        "materials": [
            {"name": "paint", "pbrMetallicRoughness": {"baseColorFactor": [0.8, 0.1, 0.1, 1.0]}},
            {"name": "glass", "alphaMode": "BLEND",
                "pbrMetallicRoughness": {"baseColorFactor": [0.2, 0.4, 0.5, 0.4]}},
        ],
        "accessors": [positions(0, 0.0), positions(1, 1.0),
            {"bufferView": 2, "componentType": 5123, "count": 12, "type": "SCALAR"}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 48},
            {"buffer": 0, "byteOffset": 48, "byteLength": 48},
            {"buffer": 0, "byteOffset": 96, "byteLength": 24},
        ],
        "buffers": [{"byteLength": bytes.len(), "uri": format!(
            "data:application/octet-stream;base64,{}", base64(&bytes))}],
    })
    .to_string()
    .into_bytes()
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    assert_eq!(bytes.len() % 3, 0, "no padding is written");
    bytes
        .chunks(3)
        .flat_map(|b| {
            let n = u32::from_be_bytes([0, b[0], b[1], b[2]]);
            [18, 12, 6, 0].map(|shift| DIGITS[(n >> shift) as usize & 63] as char)
        })
        .collect()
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

#[test]
fn what_comes_after_a_cold_start_is_drawn_at_once_and_no_frame_is_late() {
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
    let mut game = Game::new(yard());
    game.provide_assets(vec![
        (SOLDIER.to_string(), SOLDIER_FILE.to_vec()),
        (CAR.to_string(), car()),
    ]);
    let mut view = GameView::new(
        device.clone(),
        queue.clone(),
        Quality::Low,
        None,
        (WIDTH, HEIGHT),
    );
    view.compile_beside(gamecraft::pipelines::threads(), queue);
    let mut frame = |game: &mut Game| {
        game.frame(1.0 / 60.0);
        view.provide_assets(game.take_assets());
        let step = view.load_step(game, None, (0, 0));
        let picture = canvas.drawn(|target, encoder| {
            if step == LoadStep::Screen {
                view.draw_loading(game, target, encoder).unwrap();
            } else {
                view.draw(game, target, encoder).unwrap();
            }
        });
        let late = view.stats()["pipelines"]["late"].as_u64().unwrap();
        (picture, view.loading(), late)
    };
    let clock = std::time::Instant::now();
    while frame(&mut game).1 {
        assert!(clock.elapsed().as_secs() < 900, "loading does not end");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    for _ in 0..3 {
        assert_eq!(frame(&mut game).2, 0, "the empty yard");
    }
    let camera = game.camera(f64::from(WIDTH) / f64::from(HEIGHT));
    let [x, _, z] = camera.target;
    for (what, command, params) in [
        (
            "soldier",
            "prefab.spawn",
            json!({"prefab": "soldier", "at": [x - 2.0, z]}),
        ),
        (
            "car",
            "prefab.spawn",
            json!({"prefab": "car", "at": [x + 2.0, z]}),
        ),
        (
            "smoke",
            "effect.burst",
            json!({"emitter": {"preset": "smoke", "count": 30}, "at": [x, 0.5, z]}),
        ),
        (
            "flash",
            "effect.burst",
            json!({"emitter": {"preset": "sparks", "count": 30}, "at": [x, 0.5, z]}),
        ),
        ("rain", "environment.set", json!({"rain": 0.8})),
    ] {
        let before = frame(&mut game).0;
        game.session_mut().run(command, &params).unwrap();
        for at in 0..10 {
            let (picture, loading, late) = frame(&mut game);
            assert_eq!(late, 0, "{what}: frame {at} came late for a pipeline");
            assert!(
                !loading,
                "{what}: the loading screen came back at frame {at}"
            );
            if at == 1 {
                assert!(picture != before, "{what} is not in the picture");
            }
        }
    }
}
