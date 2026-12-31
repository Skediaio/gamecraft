//! Pictures of the game master's placing, card 5 of `docs/design/game-master-ui.md` (§5):
//! the catalog as tiles with the pictures the window drew of each prefab alone, the ghost
//! turned a quarter with its bold front and its arrowhead, and a place the ghost cannot stand
//! with the reason at the cursor; the same refusal once in nl-BE. Drawn through the window's
//! frame path on whatever adapter there is (a software one in CI). Writes
//! `out/gm-placing-catalog.png`, `out/gm-placing-ghost.png`, `out/gm-placing-refused.png` and
//! `out/gm-placing-nl-BE.png` at the workspace root, to look at.
//!
//! The pictures show text and models, so the test checks them by numbers: the pixels a plate
//! changes where the screen laid something out, and none in the middle the screen keeps clear
//! while only the catalog is open (the window is paused).
//!
//! Skips with one printed line when no GPU adapter exists, and fails instead when
//! `GAMECRAFT_REQUIRE_GPU=1`. Only with the cargo feature `game-master`.

#![cfg(feature = "game-master")]
// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach them. Picture statistics are not part of the deterministic
// core, so the platform's powers are fine here.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft::game::Game;
use gamecraft::view::GameView;
use gamecraft_engine::controls::Input;
use gamecraft_engine::example_world;
use gamecraft_gm::{KEEP_CLEAR, State};
use gamecraft_math::DVec3;
use gamecraft_render::Tracer;
use gamecraft_render::inventory::Area;
use gamecraft_render::panel::PanelRowKind;
use gamecraft_render::{Quality, encode_png, headless_gpu};
use gamecraft_sim::DT;
use gamecraft_world::Component;
use serde_json::json;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

const WIDTH: u32 = 960;
const HEIGHT: u32 = 540;
const SIZE: [f64; 2] = [960.0, 540.0];
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// How many pixels the screen changes at least in a rectangle where a row appears, changes
/// or goes.
const MIN_CHANGED: usize = 24;
/// What a tile's picture changes at least: a square of 96 pixels, mostly not the panel's own
/// colour.
const MIN_TILE: usize = 2000;

/// One test at a time on the GPU, on one device ([`GPU`]), as the offscreen test does.
static SERIAL: Mutex<()> = Mutex::new(());
static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();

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

fn save(name: &str, rgba: &[u8]) -> PathBuf {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(rgba, WIDTH, HEIGHT).unwrap()).unwrap();
    println!("wrote {}", path.display());
    path
}

/// Pixels that differ clearly between two plates inside `area`.
fn changed_in(a: &[u8], b: &[u8], area: Area) -> usize {
    let (w, h) = (WIDTH as usize, HEIGHT as usize);
    let px = |v: f32, most: usize| (v.round().clamp(0.0, most as f32)) as usize;
    let (x0, x1) = (px(area.x, w), px(area.x + area.w, w));
    let (y0, y1) = (px(area.y, h), px(area.y + area.h, h));
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = (y * w + x) * 4;
            let apart: i32 = (0..3)
                .map(|c| (i32::from(a[i + c]) - i32::from(b[i + c])).abs())
                .sum();
            if apart > 60 {
                n += 1;
            }
        }
    }
    n
}

/// The middle of the picture the screen keeps clear, in pixels.
fn keep_clear() -> Area {
    let [x, y, w, h] = KEEP_CLEAR;
    Area {
        x: (x * SIZE[0]) as f32,
        y: (y * SIZE[1]) as f32,
        w: (w * SIZE[0]) as f32,
        h: (h * SIZE[1]) as f32,
    }
}

fn frames(game: &mut Game, count: u32) {
    for _ in 0..count {
        game.frame(DT);
    }
}

fn pixel(game: &Game, point: DVec3) -> [f64; 2] {
    gamecraft_gm::pixel(&game.camera(SIZE[0] / SIZE[1]), point, SIZE).expect("in view")
}

/// The ground point at (`x`, `z`).
fn ground(game: &Game, x: f64, z: f64) -> DVec3 {
    let y = game
        .session()
        .current_heights()
        .and_then(|h| h.height_at(x, z))
        .unwrap_or(0.0);
    DVec3::new(x, y, z)
}

fn press(game: &mut Game, input: Input) {
    game.input(input, true);
    game.input(input, false);
}

/// The ids of the catalog's tiles, in its order.
fn tiles(game: &Game) -> Vec<String> {
    game.gm_panels(WIDTH, HEIGHT)
        .expect("the screen")
        .panels
        .iter()
        .flat_map(|p| p.rows.iter())
        .filter(|row| row.id.starts_with("prefab:"))
        .map(|row| row.id.trim_start_matches("prefab:").to_string())
        .collect()
}

/// Whether every tile shown names its picture.
fn all_pictured(game: &Game) -> bool {
    game.gm_panels(WIDTH, HEIGHT)
        .expect("the screen")
        .panels
        .iter()
        .flat_map(|p| p.rows.iter())
        .filter(|row| row.id.starts_with("prefab:"))
        .all(|row| matches!(&row.kind, PanelRowKind::Tile { image, .. } if !image.is_empty()))
}

/// A rectangle grown all round by `pad` pixels.
fn grown(area: Area, pad: f32) -> Area {
    Area {
        x: area.x - pad,
        y: area.y - pad,
        w: area.w + pad * 2.0,
        h: area.h + pad * 2.0,
    }
}

/// The ground beside `home` the ghost can stand on, nearest first.
fn free_ground(game: &mut Game, home: DVec3) -> Option<DVec3> {
    for (dx, dz) in [
        (-6.0, -8.0),
        (6.0, -8.0),
        (-10.0, -4.0),
        (10.0, -4.0),
        (-8.0, 8.0),
        (8.0, 8.0),
        (-14.0, -10.0),
        (14.0, -10.0),
    ] {
        let point = ground(game, home.x + dx, home.z + dz);
        let at = pixel(game, point);
        if !keep_clear().contains([at[0] as f32, at[1] as f32]) {
            continue;
        }
        game.cursor(at[0], at[1], SIZE[0], SIZE[1]);
        frames(game, 1);
        if game.game_master().unwrap().ghost_blocked().is_none() {
            return Some(point);
        }
    }
    None
}

#[test]
fn the_catalog_as_tiles_the_ghost_turned_and_a_refusal_at_the_cursor() {
    let Some((_one_at_a_time, device, queue)) = gpu() else {
        return;
    };
    let texture = target(&device);
    let surface = texture.create_view(&Default::default());
    let mut view = GameView::new(
        device.clone(),
        queue.clone(),
        Quality::Medium,
        None,
        (WIDTH, HEIGHT),
    );

    // The example valley with the game master on, the free camera up over Scout.
    let mut world = example_world();
    world.view.game_master = true;
    // The marker made solid: as the example has it, it has no collider and may stand anywhere,
    // on Scout too.
    let mut marker = world.prefab("marker").unwrap().clone();
    for component in &mut marker.components {
        if let Component::Shape(shape) = component {
            shape.solid = true;
        }
    }
    world.put_prefab(marker).unwrap();
    let mut game = Game::new(world);
    let scout = game.player().unwrap();
    frames(&mut game, 3);
    let home = DVec3::from_array(
        game.session()
            .current_world()
            .entity(scout)
            .unwrap()
            .position,
    );
    press(&mut game, Input::F10);
    assert_eq!(game.game_master().unwrap().state(), State::Camera);
    let look = home + DVec3::new(0.0, 0.0, -8.0);
    game.place_free_camera(look + DVec3::new(2.0, 24.0, 30.0), look);
    // The world stands still while the plates are taken: what changes between two of them is
    // the screen's.
    press(&mut game, Input::KeyP);
    frames(&mut game, 2);
    assert_eq!(
        game.gm_tiles_drawn(),
        0,
        "nothing is drawn before the catalog opens"
    );

    let draw = |game: &mut Game, view: &mut GameView| {
        let mut encoder = device.create_command_encoder(&Default::default());
        let problems = view.draw(game, &surface, &mut encoder).unwrap();
        for problem in &problems {
            println!("renderer: {problem}");
        }
        queue.submit([encoder.finish()]);
    };

    frames(&mut game, 1);
    draw(&mut game, &mut view);
    let before = read_back(&device, &queue, &texture);

    // The catalog: tiles, their glyphs until the pictures are drawn.
    press(&mut game, Input::Tab);
    frames(&mut game, 1);
    let shown = tiles(&game);
    println!("catalog: {shown:?}");
    assert!(
        !shown.is_empty(),
        "the example world's prefabs are its catalog: {shown:?}"
    );
    assert!(
        !all_pictured(&game),
        "no picture is drawn before a frame drew one"
    );
    let mut drawn = 0;
    for frame in 0..(shown.len() + 3) {
        draw(&mut game, &mut view);
        let now = game.gm_tiles_drawn();
        println!("frame {frame}: {now} pictures drawn");
        assert!(now <= drawn + 1, "one picture a frame: {now} after {drawn}");
        drawn = now;
    }
    assert_eq!(drawn, shown.len(), "every tile shown has its picture");
    assert!(all_pictured(&game), "every tile names its picture");
    frames(&mut game, 1);
    draw(&mut game, &mut view);
    let catalog = read_back(&device, &queue, &texture);
    save("gm-placing-catalog.png", &catalog);
    let panel = game
        .gm_panels(WIDTH, HEIGHT)
        .expect("the screen")
        .panels
        .iter()
        .find(|p| p.title == "Place")
        .expect("the catalog")
        .area;
    let changed = changed_in(&before, &catalog, panel);
    println!("pixels changed in the catalog: {changed}");
    assert!(
        changed >= MIN_TILE,
        "the tiles show their pictures: {changed} pixels"
    );
    let clear = changed_in(&before, &catalog, keep_clear());
    println!("pixels changed in the middle of the picture: {clear}");
    assert_eq!(
        clear, 0,
        "the catalog enters no more of the picture than before"
    );
    let text = game.hud_text();
    println!("--- the catalog ---\n{text}");

    // A click on the last tile takes its prefab: its ghost follows the cursor, the catalog
    // stays beside it.
    let chosen = shown.last().cloned().expect("a tile");
    let tile = game
        .gm_panels(WIDTH, HEIGHT)
        .expect("the screen")
        .row(&format!("prefab:{chosen}"))
        .expect("the tile")
        .area;
    let [x, y] = tile.centre();
    game.cursor(f64::from(x), f64::from(y), SIZE[0], SIZE[1]);
    press(&mut game, Input::MouseLeft);
    frames(&mut game, 1);
    assert!(
        game.hud_text().contains(&format!("placing {chosen}")),
        "{}",
        game.hud_text()
    );
    // Closer, over free ground, so the ghost's heading reads from the side; turned a
    // quarter: a green ghost whose bold front faces west.
    let near = ground(&game, home.x - 6.0, home.z - 8.0);
    game.place_free_camera(near + DVec3::new(3.0, 4.0, 7.0), near);
    frames(&mut game, 2);
    let free = free_ground(&mut game, home).unwrap_or_else(|| {
        panic!("no free ground round {home:?} inside the middle of the picture")
    });
    for _ in 0..6 {
        game.wheel(true);
    }
    // The cursor back on that ground: the wheel went to the ghost, the cursor stays.
    let at = pixel(&game, free);
    game.cursor(at[0], at[1], SIZE[0], SIZE[1]);
    frames(&mut game, 1);
    let gm = game.game_master().unwrap();
    assert!(gm.ghost_blocked().is_none(), "{:?}", gm.ghost_blocked());
    let markers = game.gm_markers(game.session().current_world());
    let bold = markers
        .iter()
        .filter(|t| t.look == gamecraft_render::TracerLook::of_color([0.15, 1.0, 0.25]))
        .collect::<Vec<&Tracer>>();
    let thin = markers
        .iter()
        .filter(|t| t.look != gamecraft_render::TracerLook::of_color([0.15, 1.0, 0.25]))
        .collect::<Vec<&Tracer>>();
    // A ring: its front third in three lines each and its arrowhead (39 bold, 16 thin); a
    // box: its front edge in three lines and its arrowhead (18 bold, 3 thin).
    assert!(
        (bold.len(), thin.len()) == (39, 16) || (bold.len(), thin.len()) == (18, 3),
        "{} bold and {} thin lines: the front and the arrowhead",
        bold.len(),
        thin.len()
    );
    let centre = thin
        .iter()
        .map(|t| 0.5 * (DVec3::from_array(t.from) + DVec3::from_array(t.to)))
        .sum::<DVec3>()
        / thin.len() as f64;
    assert!(
        bold.iter().all(|t| {
            let mid = 0.5 * (DVec3::from_array(t.from) + DVec3::from_array(t.to));
            (mid - centre).x < -0.1
        }),
        "the bold front faces west after a quarter turn"
    );
    let frame = game
        .gm_panels(WIDTH, HEIGHT)
        .expect("the screen")
        .row("cursor")
        .expect("the cursor card")
        .clone();
    assert!(frame.detail.ends_with("90°"), "{}", frame.detail);
    let cursor_row = frame.area;
    draw(&mut game, &mut view);
    let ghost = read_back(&device, &queue, &texture);
    save("gm-placing-ghost.png", &ghost);
    let changed = changed_in(&catalog, &ghost, keep_clear());
    println!("pixels changed in the middle of the picture by the ghost and its card: {changed}");
    assert!(
        changed >= MIN_CHANGED,
        "the ghost is drawn: {changed} pixels"
    );
    let changed = changed_in(&catalog, &ghost, grown(cursor_row, 40.0));
    println!("pixels changed round the cursor card: {changed}");
    assert!(changed >= MIN_CHANGED, "the cursor card is drawn");

    // Back over Scout, so the one that stands in the way is in view; a plate before the
    // cursor comes onto it.
    let look = home + DVec3::new(0.0, 0.0, -8.0);
    game.place_free_camera(look + DVec3::new(2.0, 24.0, 30.0), look);
    frames(&mut game, 2);
    draw(&mut game, &mut view);
    let before_refused = read_back(&device, &queue, &texture);
    // On Scout it cannot stand: red at once, before any click, and the cursor card
    // says why in the warning role, beside the pointer.
    let on_scout = pixel(&game, home + DVec3::Y * 0.5);
    game.cursor(on_scout[0], on_scout[1], SIZE[0], SIZE[1]);
    frames(&mut game, 1);
    assert!(
        game.game_master().unwrap().ghost_blocked().is_some(),
        "Scout stands in the way"
    );
    let refused_row = game
        .gm_panels(WIDTH, HEIGHT)
        .expect("the screen")
        .row("cursor:why")
        .expect("the reason")
        .clone();
    assert_eq!(refused_row.kind, PanelRowKind::Warning);
    assert_eq!(
        refused_row.text,
        "Cannot stand here: `Scout` stands in the way"
    );
    assert!(
        keep_clear().contains(refused_row.area.centre()),
        "the reason is at the cursor, in the middle of the picture: {:?}",
        refused_row.area
    );
    let refused_area = refused_row.area;
    draw(&mut game, &mut view);
    let refused = read_back(&device, &queue, &texture);
    save("gm-placing-refused.png", &refused);
    let changed = changed_in(&before_refused, &refused, grown(refused_area, 6.0));
    println!("pixels changed where the reason is: {changed}");
    assert!(changed >= MIN_CHANGED, "the reason is drawn at the cursor");
    for line in game.take_notices() {
        println!("told: {line}");
    }

    // In nl-BE once: the reason and the strip in the language.
    game.session_mut()
        .run(
            "ui.setting",
            &json!({"lang": "nl-BE", "ui_scale": 1.0, "palette": "default", "reduce_motion": false}),
        )
        .unwrap();
    frames(&mut game, 1);
    let dutch_row = game
        .gm_panels(WIDTH, HEIGHT)
        .expect("the screen")
        .row("cursor:why")
        .expect("the reason")
        .clone();
    assert_eq!(
        dutch_row.text,
        "Kan hier niet staan: `Scout` staat in de weg"
    );
    let dutch_area = dutch_row.area;
    let strip = game
        .gm_panels(WIDTH, HEIGHT)
        .expect("the screen")
        .row("strip:mode")
        .expect("the strip")
        .area;
    draw(&mut game, &mut view);
    let dutch = read_back(&device, &queue, &texture);
    save("gm-placing-nl-BE.png", &dutch);
    let text = game.hud_text();
    println!("--- nl-BE ---\n{text}");
    assert!(text.starts_with("Spelleider"), "{text}");
    let changed = changed_in(&refused, &dutch, grown(dutch_area, 6.0));
    println!("pixels changed where the reason is, in Dutch: {changed}");
    assert!(changed >= MIN_CHANGED, "the reason is said in Dutch");
    let changed = changed_in(&refused, &dutch, strip);
    println!("pixels changed in the strip's first segment: {changed}");
    assert!(changed >= MIN_CHANGED, "the strip says it in Dutch");
    let catalog_title = game
        .gm_panels(WIDTH, HEIGHT)
        .expect("the screen")
        .panels
        .iter()
        .find(|p| p.title == "Plaatsen")
        .expect("the catalog in Dutch")
        .area;
    let changed = changed_in(&refused, &dutch, catalog_title);
    println!("pixels changed in the catalog: {changed}");
    assert!(changed >= MIN_CHANGED, "the catalog says it in Dutch");
}
