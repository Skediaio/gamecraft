//! Pictures of the game master's screen, card 1 of `docs/design/game-master-ui.md` (§7):
//! the top strip, the chips, the journal line, the take-back chips and the left panels, drawn
//! through the window's frame path on whatever adapter there is (a software one in CI), every
//! step given with the mouse: nothing selected, a selection, after an order (the journal line
//! visible), the keys panel open, and the same screen in nl-BE once. Writes
//! `out/gm-frame-nothing.png`, `out/gm-frame-selection.png`, `out/gm-frame-order.png`,
//! `out/gm-frame-keys.png` and `out/gm-frame-nl-BE.png` at the workspace root, to look at.
//!
//! The pictures show text, so the test checks them by numbers: the pixels a plate changes
//! where the screen laid its rows out, and none at all in the middle the screen keeps clear
//! while the world stands still (the window is paused).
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
use gamecraft_render::inventory::Area;
use gamecraft_render::{Quality, encode_png, headless_gpu};
use gamecraft_sim::DT;
use gamecraft_world::EntityId;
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

/// One test at a time on the GPU, on one device ([`GPU`]), as the offscreen test does: several
/// devices in one process crashed the test binary on a software adapter.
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

fn save(name: &str, rgba: &[u8]) -> PathBuf {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(rgba, WIDTH, HEIGHT).unwrap()).unwrap();
    println!("wrote {}", path.display());
    path
}

/// Pixels that differ clearly between two plates inside `area`: where the screen laid a row
/// out, the plate changes there and nowhere else while the world stands still.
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

fn position(game: &Game, id: EntityId) -> DVec3 {
    DVec3::from_array(game.session().current_world().entity(id).unwrap().position)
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

/// A click of `button` where the world point `point` is drawn.
fn click(game: &mut Game, button: Input, point: DVec3) {
    let at = pixel(game, point);
    game.cursor(at[0], at[1], SIZE[0], SIZE[1]);
    press(game, button);
}

/// A click of the left button on the centre of the screen's row of `id`, where the screen
/// laid it out.
fn click_row(game: &mut Game, id: &str) -> Area {
    let row = game
        .gm_panels(WIDTH, HEIGHT)
        .expect("the screen")
        .row(id)
        .expect(id)
        .area;
    let [x, y] = row.centre();
    game.cursor(f64::from(x), f64::from(y), SIZE[0], SIZE[1]);
    press(game, Input::MouseLeft);
    row
}

/// A pixel of the body of `id` that the mode's own pick gives to it, or `None` when
/// something stands in front of all of it.
fn seen_at(game: &Game, id: EntityId) -> Option<[f64; 2]> {
    let camera = game.camera(SIZE[0] / SIZE[1]);
    let feet = position(game, id);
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
        .expect(id)
        .area
}

/// The band of the chips across the picture: the keys chip's row, from edge to edge.
fn chip_band(game: &Game) -> Area {
    let row = row_area(game, "chip:gm_help");
    Area {
        x: 0.0,
        y: row.y,
        w: SIZE[0] as f32,
        h: row.h,
    }
}

/// The left panel (the one with a title), as the window lays it out.
fn left_panel(game: &Game) -> Area {
    game.gm_panels(WIDTH, HEIGHT)
        .expect("the screen")
        .panels
        .iter()
        .find(|p| !p.title.is_empty())
        .expect("a panel with a title")
        .area
}

#[test]
fn the_screen_nothing_selected_a_selection_an_order_the_keys_and_in_dutch() {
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

    // The example valley with the game master on: Scout, and two soldiers beside it to
    // select and order.
    let mut world = example_world();
    world.view.game_master = true;
    let mut game = Game::new(world);
    let scout = game.player().unwrap();
    frames(&mut game, 3);
    let home = position(&game, scout);
    game.input(Input::F10, true);
    game.input(Input::F10, false);
    assert_eq!(game.game_master().unwrap().state(), State::Camera);
    let look = home + DVec3::new(0.0, 0.0, -8.0);
    game.place_free_camera(look + DVec3::new(2.0, 24.0, 30.0), look);
    frames(&mut game, 2);

    let mut soldiers = Vec::new();
    for (name, dx, dz, team) in [("Alpha 1", 5.0, 2.0, "blue"), ("Alpha 2", 8.0, 4.0, "blue")] {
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
    // The picture's size reaches the mode with a cursor event (one on open ground, far from
    // every character): the badges are laid out before the plates are taken, so they change
    // nothing between two of them.
    game.cursor(5.0, 40.0, SIZE[0], SIZE[1]);
    frames(&mut game, 2);
    // The world stands still while the plates are taken: what changes between two of them is
    // the screen's.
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

    // Nothing selected: the strip, `place`, `play`, `keys`, and the take-back chips dim.
    frames(&mut game, 1);
    draw(&mut game, &mut view);
    let nothing = read_back(&device, &queue, &texture);
    save("gm-frame-nothing.png", &nothing);
    let text = game.hud_text();
    println!("--- nothing selected ---\n{text}");
    assert!(text.starts_with("Game master · free camera"), "{text}");
    assert!(text.contains("paused"), "the window is paused: {text}");

    // The keys chip opens the keys panel, in the left of the picture and nowhere else.
    let keys_chip = click_row(&mut game, "chip:gm_help");
    frames(&mut game, 1);
    assert!(
        game.game_master().unwrap().help_open(),
        "the chip is the keys key"
    );
    let panel = left_panel(&game);
    assert!(
        panel.x + panel.w <= KEEP_CLEAR[0] as f32 * SIZE[0] as f32,
        "{panel:?}"
    );
    draw(&mut game, &mut view);
    let keys = read_back(&device, &queue, &texture);
    save("gm-frame-keys.png", &keys);
    let changed = changed_in(&nothing, &keys, panel);
    println!("pixels changed in the keys panel: {changed}");
    assert!(
        changed >= MIN_CHANGED,
        "the keys panel is drawn: {changed} pixels"
    );
    let clear = changed_in(&nothing, &keys, keep_clear());
    println!("pixels changed in the middle of the picture: {clear}");
    assert_eq!(clear, 0, "no panel enters the middle of the picture");
    assert_eq!(
        changed_in(&nothing, &keys, keys_chip),
        0,
        "the chip itself is where it was"
    );
    // The keys chip again closes it.
    click_row(&mut game, "chip:gm_help");
    assert!(!game.game_master().unwrap().help_open());

    // A selection: the chips are the row of the sketch, from the left of the band.
    select(&mut game, &soldiers);
    frames(&mut game, 1);
    draw(&mut game, &mut view);
    let selection = read_back(&device, &queue, &texture);
    save("gm-frame-selection.png", &selection);
    let text = game.hud_text();
    println!("--- two selected ---\n{text}");
    assert!(text.starts_with("Game master · 2 selected"), "{text}");
    let band = chip_band(&game);
    let changed = changed_in(&nothing, &selection, band);
    println!("pixels changed in the band of the chips: {changed}");
    assert!(
        changed >= MIN_CHANGED,
        "the chips of a selection are drawn: {changed} pixels"
    );

    // An order: a right-click on open ground inside the middle of the picture; the journal
    // line says what was sent, at the bottom centre.
    let target = ground(&game, home.x + 1.0, home.z - 16.0);
    let at = pixel(&game, target);
    let middle = keep_clear();
    assert!(
        middle.contains([at[0] as f32, at[1] as f32]),
        "the order's point is drawn at {at:?}, inside the middle of the picture"
    );
    click(&mut game, Input::MouseRight, target);
    let line = game
        .game_master()
        .unwrap()
        .journal_line()
        .cloned()
        .expect("the journal line after an order");
    assert_eq!(line.command, "gm.order");
    assert!(
        line.text.starts_with("2 characters move to ("),
        "{}",
        line.text
    );
    frames(&mut game, 1);
    let journal = row_area(&game, "journal");
    let centre = journal.centre();
    // At the bottom centre: the band under the middle of the picture, horizontally centred.
    assert!(
        journal.y >= keep_clear().y + keep_clear().h
            && (centre[0] - SIZE[0] as f32 * 0.5).abs() < 60.0,
        "the journal line is at {journal:?}, not at the bottom centre"
    );
    draw(&mut game, &mut view);
    let order = read_back(&device, &queue, &texture);
    save("gm-frame-order.png", &order);
    let changed = changed_in(&selection, &order, journal);
    println!("pixels changed in the journal line: {changed}");
    assert!(
        changed >= MIN_CHANGED,
        "the journal line is drawn: {changed} pixels"
    );

    // In nl-BE once: the strip, the chips and the journal line in the language.
    game.session_mut()
        .run(
            "ui.setting",
            &json!({"lang": "nl-BE", "ui_scale": 1.0, "palette": "default", "reduce_motion": false}),
        )
        .unwrap();
    frames(&mut game, 1);
    assert!(game.game_master().unwrap().journal_line().is_some());
    press(&mut game, Input::KeyH);
    let line = game
        .game_master()
        .unwrap()
        .journal_line()
        .cloned()
        .expect("the journal line after a hold");
    assert!(line.text.contains("2 personages"), "{}", line.text);
    frames(&mut game, 1);
    draw(&mut game, &mut view);
    let dutch = read_back(&device, &queue, &texture);
    save("gm-frame-nl-BE.png", &dutch);
    let text = game.hud_text();
    println!("--- nl-BE ---\n{text}");
    assert!(text.starts_with("Spelleider · 2 geselecteerd"), "{text}");
    let strip = row_area(&game, "strip:mode");
    let changed = changed_in(&order, &dutch, strip);
    println!("pixels changed in the strip's first segment: {changed}");
    assert!(
        changed >= MIN_CHANGED,
        "the strip says it in Dutch: {changed} pixels"
    );
    for line in game.take_notices() {
        println!("told: {line}");
    }
}
