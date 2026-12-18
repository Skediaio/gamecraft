//! A joined window's picture, without a window: a window serves a world and a second one
//! joins it over a socket; the second walks its seat's character (the host keeps its own) and
//! draws what it sees through `GameView` into a texture as into a window's surface. The
//! serving window draws the same character from its own session, smaller once it walked away
//! from it. Writes `out/window-joined.png`, `out/window-serving.png` and
//! `out/window-serving-before.png` (the serving window before the walk) at the workspace
//! root to look at: the joined window shows its character where it walks, third person as a
//! window that plays alone, and the serving window shows it where its own simulation has it.
//!
//! The frames before the two drawn are run without drawing (`GameView::advance`). Skips with
//! one printed line when no GPU adapter exists, and fails instead when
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

use gamecraft::game::Game;
use gamecraft::input::Key;
use gamecraft::view::GameView;
use gamecraft_render::{Quality, encode_png, headless_gpu};
use gamecraft_sim::DT;
use gamecraft_world::{Character, Component, EntityDraft, EntityId, Terrain, TerrainSource, World};
use serde_json::json;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

const WIDTH: u32 = 960;
const HEIGHT: u32 = 540;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// One test at a time on the GPU, on one device, as `offscreen` takes it.
static SERIAL: Mutex<()> = Mutex::new(());
static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();

/// The GPU for this test, after taking it alone; `None` (one printed line) when there is no
/// adapter and `GAMECRAFT_REQUIRE_GPU` is not 1.
fn gpu() -> Option<(MutexGuard<'static, ()>, wgpu::Device, wgpu::Queue)> {
    let one_at_a_time = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some((one_at_a_time, device.clone(), queue.clone())),
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            None
        }
    }
}

/// Flat land and two players: the host's own, and the one its seat is given, twelve metres
/// ahead of it, where the host's third-person camera sees it walk.
fn world() -> World {
    let mut world = World::new("net", 9);
    world.terrain = Some(Terrain {
        size_m: 128.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    for (name, z) in [("ana", 60.0), ("ben", 48.0)] {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: [60.0, 0.0, z],
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .expect("an entity");
    }
    world
}

/// A frame of `game` drawn through `view` into a fresh texture, read back as RGBA.
fn picture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    view: &mut GameView,
    game: &mut Game,
) -> Vec<u8> {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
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
    });
    let surface = texture.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    let problems = view.draw(game, &surface, &mut encoder).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    queue.submit([encoder.finish()]);
    let row = WIDTH * 4;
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

fn save(name: &str, rgba: &[u8]) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(rgba, WIDTH, HEIGHT).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

/// The character's safety orange pixels in the picture rows `rows`: where they are on average
/// (x, y in pixels) and how many they are; `None` when there are fewer than 50.
fn orange_centre(rgba: &[u8], rows: std::ops::Range<usize>) -> Option<(f64, f64, u32)> {
    let w = WIDTH as usize;
    let (mut n, mut sx, mut sy) = (0_u32, 0_u64, 0_u64);
    for y in rows {
        for x in 0..w {
            let i = (y * w + x) * 4;
            let (r, g, b) = (
                i32::from(rgba[i]),
                i32::from(rgba[i + 1]),
                i32::from(rgba[i + 2]),
            );
            if r > 120 && r > g + 40 && g > b {
                n += 1;
                sx += x as u64;
                sy += y as u64;
            }
        }
    }
    (n >= 50).then(|| (sx as f64 / f64::from(n), sy as f64 / f64::from(n), n))
}

/// Where the simulation `game` shows has the character `id`.
fn shown(game: &Game, id: EntityId) -> [f64; 3] {
    game.session()
        .live()
        .and_then(|sim| sim.character_state(id))
        .expect("the character is simulated")
        .position
}

fn apart(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Runs a frame of each window, without drawing.
fn both(host: &mut Game, guest: &mut Game, host_view: &mut GameView, guest_view: &mut GameView) {
    host.frame(DT);
    guest.frame(DT);
    let problems = host_view.advance(host).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    let problems = guest_view.advance(guest).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    // The reader threads hand over what was written.
    std::thread::yield_now();
    std::thread::sleep(Duration::from_millis(1));
}

#[test]
fn a_joined_window_shows_its_character_where_the_serving_window_has_it() {
    let Some((_one_at_a_time, device, queue)) = gpu() else {
        return;
    };
    let view = || {
        GameView::new(
            device.clone(),
            queue.clone(),
            Quality::Medium,
            None,
            (WIDTH, HEIGHT),
        )
    };
    let (mut host_view, mut guest_view) = (view(), view());
    let mut host = Game::new(world());
    let url = host.serve(0).expect("the window serves its world");
    let mut guest = Game::new(world());
    guest.join(&url).expect("the window joins the server");
    let mut own = None;
    for _ in 0..400 {
        both(&mut host, &mut guest, &mut host_view, &mut guest_view);
        if let Some(id) = guest.joined_character() {
            own = Some(id);
            break;
        }
    }
    let own = own.expect("the server gives the window a seat within 400 frames");
    assert_eq!(
        guest.player(),
        Some(own),
        "the entity in the window's document: {:?}; state {:?}",
        guest
            .session()
            .current_world()
            .entity(own)
            .map(|e| (e.name.clone(), e.character().is_some())),
        guest.host_mut().execute("net.state", &json!({}))
    );
    // The host keeps its own character: the seat's is the other one.
    assert_ne!(host.player(), Some(own), "the host plays its own character");
    let start = shown(&host, own);
    let ahead = picture(&device, &queue, &mut host_view, &mut host);
    save("window-serving-before.png", &ahead);
    // W held: the guest's character walks on, away from the host's, in the host's world.
    guest.key(Key::Forward, true);
    for _ in 0..90 {
        both(&mut host, &mut guest, &mut host_view, &mut guest_view);
    }
    guest.key(Key::Forward, false);
    for _ in 0..30 {
        both(&mut host, &mut guest, &mut host_view, &mut guest_view);
    }
    let (served_at, joined_at) = (shown(&host, own), shown(&guest, own));
    println!("walked from {start:?}: the host has {served_at:?}, the guest shows {joined_at:?}");
    assert!(apart(start, served_at) > 1.0, "the character walked");
    assert!(
        apart(served_at, joined_at) < 1.0,
        "the guest shows it where the host has it"
    );

    let serving = picture(&device, &queue, &mut host_view, &mut host);
    save("window-serving.png", &serving);
    let joined = picture(&device, &queue, &mut guest_view, &mut guest);
    save("window-joined.png", &joined);
    // Of the serving window: the seat's character between the horizon and the host's own,
    // ahead of the camera, and fewer orange pixels once it walked away.
    let rows = 150..252;
    let (before, served) = (
        orange_centre(&ahead, rows.clone()).expect("ahead of the host before the walk"),
        orange_centre(&serving, rows.clone()).expect("ahead of the host after the walk"),
    );
    println!(
        "in the serving window's picture the seat's character is at ({:.0}, {:.0}) in {} pixels \
         before the walk and at ({:.0}, {:.0}) in {} after",
        before.0, before.1, before.2, served.0, served.1, served.2
    );
    assert!(
        (served.0 - 480.0).abs() < 25.0,
        "ahead of the host's own character, where it walked"
    );
    assert!(
        f64::from(served.2) < f64::from(before.2) * 0.92,
        "smaller once it walked away from the host's camera"
    );
    // Of the joined window: its own character in the middle of its picture, as a window
    // that plays alone shows it.
    let seen = orange_centre(&joined, 0..HEIGHT as usize).expect("the joined window's own");
    println!(
        "in the joined window's picture its own character is at ({:.0}, {:.0}) in {} pixels",
        seen.0, seen.1, seen.2
    );
    assert!(
        (seen.0 - 480.0).abs() < 15.0 && (290.0..390.0).contains(&seen.1),
        "third person, in the middle of the picture"
    );
    for line in guest.take_notices() {
        println!("told: {line}");
    }
}
