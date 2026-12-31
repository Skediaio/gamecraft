//! Pictures of the game master's mode, drawn through the window's frame path on whatever
//! adapter there is (a software one in CI): the free camera over the example valley with two
//! characters selected (a ring of overlay lines round each), and the ghost of a prefab under
//! the cursor before it is placed. Each has the same frame without it as its before-plate.
//! A second test draws the catalog and the placing (`out/gm-catalog.png`, `out/gm-place-*.png`).
//! Writes `out/gm-camera-before.png`, `out/gm-camera-selected.png`, `out/gm-ghost-before.png`
//! and `out/gm-ghost.png` at the workspace root, to look at.
//!
//! The pictures show characters, so the test checks them by numbers: the warm pixels of the
//! overlay lines around what was selected, and around the ghost, are more with them than
//! without.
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
use gamecraft::input::Action;
use gamecraft::rig::ViewMode;
use gamecraft::view::GameView;
use gamecraft_engine::controls::Input;
use gamecraft_engine::example_world;
use gamecraft_gm::State;
use gamecraft_math::DVec3;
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
/// How many warm pixels the rings of a selection, or a ghost, add at least: a fraction of
/// what a whole ring of overlay lines paints, so a ring mostly buried in a slope still counts.
const MIN_WARM_ADDED: usize = 24;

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

/// Pixels of the warm colour of the overlay lines (the tracer's orange glow over whatever is
/// behind it) in the square of `radius` pixels round `at`.
fn warm_near(rgba: &[u8], at: [f64; 2], radius: usize) -> usize {
    let (w, h) = (WIDTH as usize, HEIGHT as usize);
    let px = |v: f64| (v.round() as isize).clamp(0, w as isize) as usize;
    let x0 = px(at[0]).saturating_sub(radius);
    let x1 = (px(at[0]) + radius).min(w);
    let py = |v: f64| (v.round() as isize).clamp(0, h as isize) as usize;
    let y0 = py(at[1]).saturating_sub(radius);
    let y1 = (py(at[1]) + radius).min(h);
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = (y * w + x) * 4;
            let (r, g, b) = (
                i32::from(rgba[i]),
                i32::from(rgba[i + 1]),
                i32::from(rgba[i + 2]),
            );
            if r > 100 && r > g && g > b && r - b > 60 {
                n += 1;
            }
        }
    }
    n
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

#[test]
fn the_free_camera_with_a_selection_and_the_ghost_of_a_prefab() {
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

    // The example valley, with the game master on and a second character beside Scout.
    let mut world = example_world();
    world.view.game_master = true;
    let mut game = Game::new(world);
    let scout = game.player().unwrap();
    let added = game
        .session_mut()
        .run(
            "entity.add",
            &json!({"name": "Sentry", "at": [4.0, 3.0], "components": [{"type": "character"}]}),
        )
        .unwrap();
    let sentry = EntityId(added["id"].as_u64().unwrap());
    frames(&mut game, 3);
    assert_eq!(game.view(), ViewMode::ThirdPerson);

    // F10: the free camera, put over the two of them, from the south and above.
    assert_eq!(game.input(Input::F10, true), Some(Action::Release));
    game.input(Input::F10, false);
    assert_eq!(game.game_master().unwrap().state(), State::Camera);
    let (a, b) = (position(&game, scout), position(&game, sentry));
    let mid = (a + b) * 0.5 + DVec3::Y * 0.9;
    game.place_free_camera(mid + DVec3::new(3.0, 7.0, 13.0), mid);
    frames(&mut game, 2);

    let draw = |game: &mut Game, view: &mut GameView| {
        let mut encoder = device.create_command_encoder(&Default::default());
        let problems = view.draw(game, &surface, &mut encoder).unwrap();
        for problem in &problems {
            println!("renderer: {problem}");
        }
        queue.submit([encoder.finish()]);
    };

    // Before: the two characters, nothing drawn round them.
    draw(&mut game, &mut view);
    let before = read_back(&device, &queue, &texture);
    save("gm-camera-before.png", &before);
    let feet = [pixel(&game, a), pixel(&game, b)];
    let warm_before: Vec<usize> = feet.iter().map(|p| warm_near(&before, *p, 40)).collect();

    // Select both: a click on each, Shift for the second. After: a ring round each.
    // 20 pixels above the feet: the body.
    game.cursor(feet[0][0], feet[0][1] - 20.0, SIZE[0], SIZE[1]);
    game.input(Input::MouseLeft, true);
    game.input(Input::MouseLeft, false);
    game.input(Input::ShiftLeft, true);
    game.cursor(feet[1][0], feet[1][1] - 20.0, SIZE[0], SIZE[1]);
    game.input(Input::MouseLeft, true);
    game.input(Input::MouseLeft, false);
    game.input(Input::ShiftLeft, false);
    assert_eq!(
        game.game_master().unwrap().selection().len(),
        2,
        "both are selected"
    );
    // No frame between the plates: the simulation's clock, and so the wind and the clouds,
    // are those of the plate before, and the overlay lines are all that differs.
    draw(&mut game, &mut view);
    let selected = read_back(&device, &queue, &texture);
    save("gm-camera-selected.png", &selected);
    let warm_selected: Vec<usize> = feet.iter().map(|p| warm_near(&selected, *p, 40)).collect();
    println!("warm pixels round the feet, before {warm_before:?}, selected {warm_selected:?}");
    for k in 0..2 {
        assert!(
            warm_selected[k] >= warm_before[k] + MIN_WARM_ADDED,
            "character {k}: the ring of overlay lines paints warm pixels round it: before \
             {}, selected {}",
            warm_before[k],
            warm_selected[k]
        );
    }

    // The ghost: the list (Tab), the first prefab chosen (Enter), the cursor over the ground
    // beside them. Before it, the same frame with the selection's rings only.
    let ghost_at = mid + DVec3::new(-3.0, -0.9, -2.0);
    let at = pixel(&game, ghost_at);
    game.cursor(at[0], at[1], SIZE[0], SIZE[1]);
    draw(&mut game, &mut view);
    let ghost_before = read_back(&device, &queue, &texture);
    save("gm-ghost-before.png", &ghost_before);
    // The ghost is green where it can stand (since 2026-12-16), so green is counted.
    let warm_ghost_before = count_near(&ghost_before, at, 60, green);
    game.input(Input::Tab, true);
    game.input(Input::Tab, false);
    game.input(Input::Enter, true);
    game.input(Input::Enter, false);
    assert!(game.hud_text().contains("placing"), "{}", game.hud_text());
    game.cursor(at[0] + 1.0, at[1], SIZE[0], SIZE[1]);
    // Two rings of a selection (16 lines each) and the ghost of the first prefab, since
    // 2026-12-18 with a bold front and an arrowhead instead of a post: a ring with them
    // (16 + 8 * 3 + 5 * 3 lines) when a click picks a capsule, or the rectangle of a box
    // (3 + 3 + 5 * 3).
    let markers = game.gm_markers(game.session().current_world()).len();
    assert!(
        markers == 2 * 16 + 16 + 8 * 3 + 5 * 3 || markers == 2 * 16 + 3 + 3 + 5 * 3,
        "{markers} lines: two rings and a ghost"
    );
    draw(&mut game, &mut view);
    let ghost = read_back(&device, &queue, &texture);
    save("gm-ghost.png", &ghost);
    let warm_ghost = count_near(&ghost, at, 60, green);
    println!("green pixels round the ghost, before {warm_ghost_before}, ghost {warm_ghost}");
    assert!(
        warm_ghost >= warm_ghost_before + MIN_WARM_ADDED,
        "the ghost's ring paints green pixels: before {warm_ghost_before}, ghost {warm_ghost}"
    );
    for line in game.take_notices() {
        println!("told: {line}");
    }
}

/// Pixels round `at` that `is` says are of a colour.
fn count_near(
    rgba: &[u8],
    at: [f64; 2],
    radius: usize,
    is: impl Fn(i32, i32, i32) -> bool,
) -> usize {
    let (w, h) = (WIDTH as usize, HEIGHT as usize);
    let px = |v: f64, most: usize| (v.round() as isize).clamp(0, most as isize) as usize;
    let (cx, cy) = (px(at[0], w), px(at[1], h));
    let mut n = 0;
    for y in cy.saturating_sub(radius)..(cy + radius).min(h) {
        for x in cx.saturating_sub(radius)..(cx + radius).min(w) {
            let i = (y * w + x) * 4;
            if is(
                i32::from(rgba[i]),
                i32::from(rgba[i + 1]),
                i32::from(rgba[i + 2]),
            ) {
                n += 1;
            }
        }
    }
    n
}

/// The green of a ghost that can stand, and the red of one that cannot.
fn green(r: i32, g: i32, b: i32) -> bool {
    g > 140 && g > r + 50 && g > b + 50
}
fn red(r: i32, g: i32, b: i32) -> bool {
    r > 150 && r > g + 70 && r > b + 70
}

/// The catalog's panel in the window, a ghost where it can stand (green) and where it cannot
/// (red, crossed), and a row placed with Shift and a click. Writes `out/gm-catalog.png`,
/// `out/gm-place-free.png`, `out/gm-place-blocked.png` and `out/gm-place-row.png`.
#[test]
fn the_catalog_a_ghost_free_and_blocked_and_a_row_of_placed_prefabs() {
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
    let mut world = example_world();
    world.view.game_master = true;
    let mut game = Game::new(world);
    let scout = game.player().unwrap();
    for prefab in [
        json!({"id": "barrier", "name": "Barrier", "components": [
            {"type": "shape", "kind": "box", "size": [3.0, 1.0, 0.5]}]}),
        json!({"id": "supply-crate", "name": "Supply crate", "components": [
            {"type": "shape", "kind": "box", "size": [1.2, 1.0, 1.2]}]}),
        json!({"id": "rifleman", "name": "Rifleman", "components": [
            {"type": "character"}, {"type": "tags", "tags": ["infantry"]}]}),
        json!({"id": "gate-zone", "name": "Gate zone", "components": [
            {"type": "zone", "shape": "circle", "radius_m": 4, "height_m": 4}]}),
    ] {
        game.session_mut().run("prefab.add", &prefab).unwrap();
    }
    frames(&mut game, 3);
    assert_eq!(game.input(Input::F10, true), Some(Action::Release));
    game.input(Input::F10, false);
    let a = position(&game, scout);
    let mid = a + DVec3::Y * 0.9;
    game.place_free_camera(mid + DVec3::new(2.0, 9.0, 15.0), mid);
    frames(&mut game, 2);
    let draw = |game: &mut Game, view: &mut GameView| {
        let mut encoder = device.create_command_encoder(&Default::default());
        let problems = view.draw(game, &surface, &mut encoder).unwrap();
        for problem in &problems {
            println!("renderer: {problem}");
        }
        queue.submit([encoder.finish()]);
        read_back(&device, &queue, &texture)
    };
    let press = |game: &mut Game, input: Input| {
        game.input(input, true);
        game.input(input, false);
    };
    let before = draw(&mut game, &mut view);

    // Tab: the catalog, grouped, at the left of the picture.
    press(&mut game, Input::Tab);
    let panel = game.gm_panels(WIDTH, HEIGHT).expect("the catalog");
    for id in [
        "kind:Characters",
        "prefab:rifleman",
        "kind:Objects",
        "prefab:barrier",
        "prefab:supply-crate",
        "kind:Zones",
        "prefab:gate-zone",
    ] {
        assert!(panel.row(id).is_some(), "the catalog lists {id}");
    }
    let catalog = draw(&mut game, &mut view);
    save("gm-catalog.png", &catalog);
    let area = panel.panels[0].area;
    let (mut changed, mut all) = (0usize, 0usize);
    for y in (area.y as usize)..((area.y + area.h) as usize).min(HEIGHT as usize) {
        for x in (area.x as usize)..((area.x + area.w) as usize).min(WIDTH as usize) {
            let i = (y * WIDTH as usize + x) * 4;
            all += 1;
            if (0..3).any(|c| (i32::from(catalog[i + c]) - i32::from(before[i + c])).abs() > 12) {
                changed += 1;
            }
        }
    }
    println!("the panel changed {changed} of {all} pixels");
    assert!(changed * 2 > all, "the panel is drawn: {changed} of {all}");

    // A click on the barrier's row: its ghost. Over free ground it is green.
    let row = panel.row("prefab:barrier").unwrap().area.centre();
    game.cursor(f64::from(row[0]), f64::from(row[1]), SIZE[0], SIZE[1]);
    press(&mut game, Input::MouseLeft);
    assert!(
        game.hud_text().contains("placing barrier"),
        "{}",
        game.hud_text()
    );
    let free = pixel(&game, a + DVec3::new(5.0, 0.0, 3.0));
    game.cursor(free[0], free[1], SIZE[0], SIZE[1]);
    frames(&mut game, 1);
    assert_eq!(game.game_master().unwrap().ghost_blocked(), None);
    let plate = count_near(&catalog, free, 70, green);
    let picture = draw(&mut game, &mut view);
    save("gm-place-free.png", &picture);
    let greens = count_near(&picture, free, 70, green);
    println!("green pixels round the free ghost: before {plate}, with it {greens}");
    assert!(greens >= plate + MIN_WARM_ADDED);

    // On the character it cannot stand: red.
    let on = pixel(&game, a);
    game.cursor(on[0], on[1], SIZE[0], SIZE[1]);
    frames(&mut game, 1);
    assert!(
        game.game_master().unwrap().ghost_blocked().is_some(),
        "the Scout stands there"
    );
    let plate = count_near(&picture, on, 70, red);
    let picture = draw(&mut game, &mut view);
    save("gm-place-blocked.png", &picture);
    let reds = count_near(&picture, on, 70, red);
    println!("red pixels round the blocked ghost: before {plate}, with it {reds}");
    assert!(reds >= plate + MIN_WARM_ADDED);

    // Shift and a click, four times along a line: a row of barriers, the ghost still there.
    game.input(Input::ShiftLeft, true);
    for k in 0..4 {
        let at = pixel(&game, a + DVec3::new(-3.0 + 3.3 * f64::from(k), 0.0, 4.0));
        game.cursor(at[0], at[1], SIZE[0], SIZE[1]);
        press(&mut game, Input::MouseLeft);
    }
    game.input(Input::ShiftLeft, false);
    let placed = game.session().current_world().prefab_instances("barrier");
    for line in game.take_notices() {
        println!("told: {line}");
    }
    assert!(placed.len() >= 3, "a row was placed: {}", placed.len());
    frames(&mut game, 2);
    let picture = draw(&mut game, &mut view);
    save("gm-place-row.png", &picture);
}
