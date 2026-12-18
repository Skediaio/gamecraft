//! Pictures of the game master's orders, card 3 of `docs/design/game-master-ui.md` (§3, §7):
//! the preview of an order (the places as discs, the ways as dashes), the order bar on a
//! held right button, a refused place in the warning role with its reason at the cursor,
//! numbered waypoints with their chevrons, and the bar in nl-BE once, drawn through the
//! window's frame path on whatever adapter there is (a software one in CI), every step given
//! with the mouse. Writes `out/gm-orders-preview.png`, `out/gm-orders-bar.png`,
//! `out/gm-orders-refused.png`, `out/gm-orders-waypoints.png`, `out/gm-orders-card.png` and
//! `out/gm-orders-bar-nl-BE.png` at the workspace root, to look at.
//!
//! The pictures show text and lines over the world, so the test checks them by numbers: the
//! pixels that change where the mode laid something out, between two plates of a world that
//! stands still (the window is paused), and none where nothing was drawn.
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
use gamecraft_gm::{ORDER_BAR_S, PREVIEW_REST_S, State};
use gamecraft_math::DVec3;
use gamecraft_render::inventory::Area;
use gamecraft_render::{Quality, encode_png, headless_gpu};
use gamecraft_sim::DT;
use gamecraft_world::{EntityId, Terrain, TerrainSource};
use serde_json::json;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

const WIDTH: u32 = 960;
const HEIGHT: u32 = 540;
const SIZE: [f64; 2] = [960.0, 540.0];
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// How many pixels a still changes at least in a rectangle where the mode drew something.
const MIN_CHANGED: usize = 24;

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

/// A crop of a plate, nearest-neighbour scaled `scale` times, written next to the stills:
/// what is thin on the ground (the preview's discs and dashes) at a size to read.
fn save_zoom(name: &str, rgba: &[u8], x0: u32, y0: u32, w: u32, h: u32, scale: u32) {
    let (x0, y0) = (x0.min(WIDTH), y0.min(HEIGHT));
    let w = w.min(WIDTH - x0);
    let h = h.min(HEIGHT - y0);
    let mut out = vec![0u8; (w * scale * h * scale * 4) as usize];
    for y in 0..h * scale {
        for x in 0..w * scale {
            let (sx, sy) = (x0 + x / scale, y0 + y / scale);
            let from = ((sy * WIDTH + sx) * 4) as usize;
            let to = ((y * w * scale + x) * 4) as usize;
            out[to..to + 4].copy_from_slice(&rgba[from..from + 4]);
        }
    }
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
    let path = dir.join(name);
    if std::fs::write(&path, encode_png(&out, w * scale, h * scale).unwrap()).is_ok() {
        println!("wrote {}", path.display());
    }
}

fn save(name: &str, rgba: &[u8]) -> PathBuf {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(rgba, WIDTH, HEIGHT).unwrap()).unwrap();
    println!("wrote {}", path.display());
    path
}

/// Pixels that differ clearly between two plates inside `area`: where the mode drew
/// something, the plate changes there and nowhere else while the world stands still.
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

/// A rectangle of `radius` pixels round a point of the picture, kept inside it.
fn around(at: [f64; 2], radius: f64) -> Area {
    Area {
        x: (at[0] - radius).max(0.0) as f32,
        y: (at[1] - radius).max(0.0) as f32,
        w: (radius * 2.0).min(SIZE[0]) as f32,
        h: (radius * 2.0).min(SIZE[1]) as f32,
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

/// A solid box of `size` with its base at y = 0, centred on (`x`, `z`).
fn wall(game: &mut Game, name: &str, x: f64, z: f64, size: [f64; 3]) {
    game.session_mut()
        .run(
            "entity.add",
            &json!({
                "name": name,
                "position": [x, 0.0, z],
                "components": [{"type": "shape", "kind": "box", "size": size, "solid": true}],
            }),
        )
        .unwrap();
}

fn press(game: &mut Game, input: Input) {
    game.input(input, true);
    game.input(input, false);
}

/// A click of `button` where the world point `point` is drawn.
fn click(game: &mut Game, button: Input, point: DVec3) {
    let at = pixel(game, point);
    game.cursor(at[0], at[1], SIZE[0], SIZE[1]);
    press(game, button);
}

/// The pixel of a character the mode's own pick gives to, where a click selects it.
fn seen_at(game: &Game, id: EntityId) -> Option<[f64; 2]> {
    let camera = game.camera(SIZE[0] / SIZE[1]);
    let feet = DVec3::from_array(game.session().current_world().entity(id).unwrap().position);
    (2..18)
        .map(|k| pixel(game, feet + DVec3::Y * (f64::from(k) * 0.1)))
        .find(|at| {
            gamecraft_gm::ray(&camera, *at, SIZE)
                .and_then(|ray| gamecraft_gm::pick(game.session().current_world(), &ray, 500.0))
                .is_some_and(|picked| picked.id == id)
        })
}

/// Selects the characters `ids`: a click on the first, Shift and a click on the others.
fn select(game: &mut Game, ids: &[EntityId]) {
    for (i, id) in ids.iter().enumerate() {
        let seen = seen_at(game, *id)
            .unwrap_or_else(|| panic!("entity {} is hidden from the camera", id.0));
        if i == 1 {
            game.input(Input::ShiftLeft, true);
        }
        game.cursor(seen[0], seen[1], SIZE[0], SIZE[1]);
        press(game, Input::MouseLeft);
    }
    game.input(Input::ShiftLeft, false);
    let selected = game.game_master().unwrap().selection().as_slice().to_vec();
    assert_eq!(selected, ids, "the clicks select them");
}

/// The screen's row of `id` as the window lays it out now.
fn row_area(game: &Game, id: &str) -> Area {
    game.gm_panels(WIDTH, HEIGHT)
        .expect("the screen")
        .row(id)
        .unwrap_or_else(|| panic!("no row {id}"))
        .area
}

/// The screen's row of `id`: its text, as the window lays it out now.
fn row_area_text(game: &Game, id: &str) -> String {
    game.gm_panels(WIDTH, HEIGHT)
        .expect("the screen")
        .row(id)
        .unwrap_or_else(|| panic!("no row {id}"))
        .text
        .clone()
}

/// The panel with `title`, as the window lays it out.
fn panel_area(game: &Game, title: &str) -> Area {
    game.gm_panels(WIDTH, HEIGHT)
        .expect("the screen")
        .panels
        .iter()
        .find(|p| p.title == title)
        .unwrap_or_else(|| panic!("no panel {title}"))
        .area
}

#[test]
fn the_preview_the_bar_a_refusal_the_waypoints_and_the_bar_in_dutch() {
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

    // The example world on flat ground (so a courtyard of walls closes every way), with the
    // game master on; two soldiers beside Scout to select and order.
    let mut world = example_world();
    world.terrain = Some(Terrain {
        size_m: 200.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world.view.game_master = true;
    let mut game = Game::new(world);
    let scout = game.player().unwrap();
    frames(&mut game, 3);
    let home = DVec3::new(
        game.session()
            .current_world()
            .entity(scout)
            .unwrap()
            .position[0],
        0.0,
        game.session()
            .current_world()
            .entity(scout)
            .unwrap()
            .position[2],
    );
    game.input(Input::F10, true);
    game.input(Input::F10, false);
    assert_eq!(game.game_master().unwrap().state(), State::Camera);
    let look = home + DVec3::new(0.0, 0.0, -10.0);
    game.place_free_camera(look + DVec3::new(2.0, 22.0, 26.0), look);
    frames(&mut game, 2);

    let mut soldiers = Vec::new();
    for (name, dx, dz, team) in [("Alpha 1", 4.0, 1.0, "blue"), ("Alpha 2", 7.0, 3.0, "blue")] {
        let added = game
            .session_mut()
            .run(
                "entity.add",
                &json!({"name": name, "at": [home.x + dx, home.z + dz], "components": [
                    {"type": "character"}, {"type": "health", "max": 100, "current": 100},
                    {"type": "behaviour", "mode": "idle", "team": team}]}),
            )
            .unwrap();
        let id = EntityId(added["id"].as_u64().unwrap());
        for step in 1..12 {
            if seen_at(&game, id).is_some() {
                break;
            }
            let south = dz + 1.5 * f64::from(step);
            game.session_mut()
                .run(
                    "entity.set",
                    &json!({"id": id.0, "at": [home.x + dx, home.z + south]}),
                )
                .unwrap();
        }
        assert!(
            seen_at(&game, id).is_some(),
            "{name} is hidden from the camera"
        );
        soldiers.push(id);
    }
    // A closed courtyard round a point farther on: no way reaches its middle.
    let yard = home + DVec3::new(-10.0, 0.0, -14.0);
    for (name, dx, dz, size) in [
        ("Wall N", 0.0, -6.0, [13.0, 3.0, 1.0]),
        ("Wall S", 0.0, 6.0, [13.0, 3.0, 1.0]),
        ("Wall W", -6.0, 0.0, [1.0, 3.0, 12.0]),
        ("Wall E", 6.0, 0.0, [1.0, 3.0, 12.0]),
    ] {
        wall(&mut game, name, yard.x + dx, yard.z + dz, size);
    }
    // The picture's size reaches the mode with a cursor event (one on open ground, far from
    // every character), and the world stands still while the plates are taken.
    game.cursor(5.0, 40.0, SIZE[0], SIZE[1]);
    frames(&mut game, 2);
    press(&mut game, Input::KeyP);
    frames(&mut game, 2);

    let draw = |game: &mut Game, view: &mut GameView| {
        let mut encoder = device.create_command_encoder(&Default::default());
        let problems = view.draw(game, &surface, &mut encoder).unwrap();
        for problem in &problems {
            println!("renderer: {problem}");
        }
        queue.submit([encoder.finish()]);
    };
    let plate = |game: &mut Game, view: &mut GameView, name: &str| {
        draw(game, view);
        let rgba = read_back(&device, &queue, &texture);
        save(name, &rgba);
        rgba
    };

    // Two selected, the cursor away from the ground: the screen alone.
    select(&mut game, &soldiers);
    frames(&mut game, 1);
    let bare = plate(&mut game, &mut view, "gm-orders-none.png");
    let text = game.hud_text();
    println!("--- two selected ---\n{text}");
    assert!(text.starts_with("Game master · 2 selected"), "{text}");

    // The preview: the cursor rests on open ground, and the places (discs) and the ways
    // (dashes) appear there; nothing changed elsewhere in the middle of the picture.
    let point = home + DVec3::new(-2.0, 0.0, -6.0);
    let at = pixel(&game, point);
    game.cursor(at[0], at[1], SIZE[0], SIZE[1]);
    frames(&mut game, 1);
    assert!(
        game.game_master().unwrap().preview().is_none(),
        "not rested yet"
    );
    let rest_frames = (PREVIEW_REST_S / DT).ceil() as u32 + 2;
    frames(&mut game, rest_frames);
    let gm = game.game_master().unwrap();
    assert!(gm.preview().is_some(), "asked once the cursor rests");
    assert_eq!(gm.preview_slots().len(), 2, "a place for each soldier");
    let preview = plate(&mut game, &mut view, "gm-orders-preview.png");
    let discs = around(at, 120.0);
    let changed = changed_in(&bare, &preview, discs);
    println!("pixels changed round the preview: {changed}");
    assert!(changed >= MIN_CHANGED, "the preview is drawn: {changed}");
    let away = around([SIZE[0] - 120.0, 300.0], 60.0);
    assert_eq!(changed_in(&bare, &preview, away), 0, "nothing far from it");
    save_zoom(
        "gm-orders-preview-zoom.png",
        &preview,
        (at[0] - 120.0).max(0.0) as u32,
        (at[1] - 40.0).max(0.0) as u32,
        300,
        200,
        3,
    );

    // The order bar: the right button held still on the point; the bar's panel is drawn
    // above it, with its leader, and the preview stays.
    game.cursor(at[0], at[1], SIZE[0], SIZE[1]);
    game.input(Input::MouseRight, true);
    // The hold is the controls' (the window hands it over): count its frames.
    let hold_s = game.game_master().unwrap().hold_s();
    assert!(hold_s >= ORDER_BAR_S, "{hold_s}");
    let bar_frames = (hold_s / DT).ceil() as u32 + 2;
    frames(&mut game, bar_frames);
    assert!(
        game.game_master().unwrap().order_bar_open(),
        "the bar springs"
    );
    let bar = panel_area(&game, "Order");
    println!("bar: {bar:?}");
    let with_bar = plate(&mut game, &mut view, "gm-orders-bar.png");
    let changed = changed_in(&preview, &with_bar, bar);
    println!("pixels changed in the bar: {changed}");
    assert!(changed >= MIN_CHANGED, "the bar is drawn: {changed}");
    assert!(row_area(&game, "bar:move").h > 0.0);
    game.input(Input::MouseRight, false);
    frames(&mut game, 1);
    assert!(!game.game_master().unwrap().order_bar_open());
    assert_eq!(game.game_master().unwrap().selection().as_slice(), soldiers);

    // A refusal: the cursor rests inside the courtyard; the place is crossed in the warning
    // role and the cursor card names the reason, in the `warning` role.
    let at = pixel(&game, yard);
    game.cursor(at[0], at[1], SIZE[0], SIZE[1]);
    frames(&mut game, rest_frames + 4);
    let refused = game
        .game_master()
        .unwrap()
        .preview_slots()
        .iter()
        .filter(|s| s.refused.is_some())
        .count();
    assert!(refused >= 1, "the courtyard refuses the way");
    let refused_plate = plate(&mut game, &mut view, "gm-orders-refused.png");
    let changed = changed_in(&with_bar, &refused_plate, around(at, 140.0));
    println!("pixels changed round the refusal and its card: {changed}");
    assert!(changed >= MIN_CHANGED, "the refusal is drawn: {changed}");
    let card = row_area(&game, "card:refused");
    let changed = changed_in(&with_bar, &refused_plate, card);
    println!("pixels changed in the card's refusal row: {changed}");
    assert!(
        changed >= MIN_CHANGED,
        "the cursor card is drawn: {changed}"
    );
    save_zoom(
        "gm-orders-refused-zoom.png",
        &refused_plate,
        (at[0] - 80.0).max(0.0) as u32,
        (at[1] - 40.0).max(0.0) as u32,
        400,
        160,
        2,
    );

    // Waypoints: a move, then four that wait; their numbers and chevrons are drawn.
    let a = home + DVec3::new(-2.0, 0.0, -6.0);
    click(&mut game, Input::MouseRight, a);
    game.input(Input::ShiftLeft, true);
    // West and south, over the open grass left of the crate.
    for (dx, dz) in [(-4.0, 1.0), (-8.0, 2.0), (-12.0, 0.5), (-16.0, 3.0)] {
        click(&mut game, Input::MouseRight, a + DVec3::new(dx, 0.0, dz));
    }
    game.input(Input::ShiftLeft, false);
    frames(&mut game, 2);
    let gm = game.game_master().unwrap();
    let stops: Vec<usize> = gm.waypoint_chains()[0]
        .stops
        .iter()
        .map(|s| s.order)
        .collect();
    assert_eq!(stops, [0, 1, 2, 3, 4]);
    // The cursor away, so the preview does not cover the picture.
    game.cursor(5.0, 40.0, SIZE[0], SIZE[1]);
    frames(&mut game, 1);
    let waypoints = plate(&mut game, &mut view, "gm-orders-waypoints.png");
    let first = pixel(&game, a + DVec3::new(-4.0, 0.0, 1.0));
    let changed = changed_in(&bare, &waypoints, around(first, 90.0));
    println!("pixels changed round the first waiting waypoint: {changed}");
    assert!(changed >= MIN_CHANGED, "the waypoints are drawn: {changed}");
    let last = pixel(&game, a + DVec3::new(-16.0, 0.0, 3.0));
    let changed = changed_in(&bare, &waypoints, around(last, 90.0));
    println!("pixels changed round the fourth waiting waypoint: {changed}");
    assert!(
        changed >= MIN_CHANGED,
        "the fourth waypoint is drawn: {changed}"
    );

    // The cursor card: the pointer rests on a soldier's badge, and the card at the pointer
    // names it (side, health, order and queue, group, stance).
    let overlay = game
        .gm_overlay(game.session().current_world(), WIDTH, HEIGHT)
        .expect("the overlay");
    let badge = overlay
        .badges
        .iter()
        .find(|b| match &b.subject {
            gamecraft_render::overlay::Subject::Character(id) => soldiers.contains(&EntityId(*id)),
            _ => false,
        })
        .expect("a soldier's badge")
        .area
        .centre();
    game.cursor(f64::from(badge[0]), f64::from(badge[1]), SIZE[0], SIZE[1]);
    frames(&mut game, 2);
    assert!(
        game.game_master().unwrap().hovered().is_some(),
        "over a badge"
    );
    let card = row_area(&game, "card:stance");
    let with_card = plate(&mut game, &mut view, "gm-orders-card.png");
    let changed = changed_in(&waypoints, &with_card, card);
    println!("pixels changed in the cursor card: {changed}");
    assert!(
        changed >= MIN_CHANGED,
        "the cursor card is drawn: {changed}"
    );

    // The bar in nl-BE.
    let before = game.hud_text();
    game.session_mut()
        .run(
            "ui.setting",
            &json!({"lang": "nl-BE", "ui_scale": 1.0, "palette": "default", "reduce_motion": false}),
        )
        .unwrap();
    frames(&mut game, 1);
    assert_ne!(game.hud_text(), before, "the language changed");
    let at = pixel(&game, a);
    game.cursor(at[0], at[1], SIZE[0], SIZE[1]);
    game.input(Input::MouseRight, true);
    frames(&mut game, bar_frames + rest_frames);
    assert!(game.game_master().unwrap().order_bar_open());
    let bar = panel_area(&game, "Bevel");
    // The row's id is the mode's; its word is the language's.
    assert_eq!(row_area_text(&game, "bar:orders"), "bevelen");
    let dutch = plate(&mut game, &mut view, "gm-orders-bar-nl-BE.png");
    let changed = changed_in(&with_card, &dutch, bar);
    println!("pixels changed in the Dutch bar: {changed}");
    assert!(changed >= MIN_CHANGED, "the Dutch bar is drawn: {changed}");
    game.input(Input::MouseRight, false);
    let text = game.hud_text();
    println!("--- nl-BE ---\n{text}");
    assert!(text.starts_with("Spelleider"), "{text}");
}
