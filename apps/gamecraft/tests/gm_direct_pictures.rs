//! Pictures of the game master steering, drawn through the window's frame path on whatever
//! adapter there is (a software one in CI), every step given with the mouse and the keys: two
//! groups made of the selection with their orders queued (the waypoints drawn as chains), the
//! inspector open on one character, the world panel open, and the groups as one mark each
//! from high up. Writes `out/gm-direct-before.png`, `out/gm-direct-waypoints.png`,
//! `out/gm-direct-inspector.png`, `out/gm-direct-world.png` and `out/gm-direct-groups.png` at
//! the workspace root, to look at.
//!
//! The pictures show characters, so the test checks them by numbers: the pixels the chains
//! change round a waypoint, the commands in the journal and the words of the panel.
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
/// How many pixels a waypoint's mark and its legs change at least in the square round it.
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

/// The ground point at (`x`, `z`), which the camera sees free: nothing a click could meet
/// stands between the camera and it. The example world's oak stands at (8, -10) and its crown
/// hides every mark behind it, so the picture would not change where the pixels are counted.
fn clear_ground(game: &Game, x: f64, z: f64) -> DVec3 {
    let point = ground(game, x, z);
    let camera = game.camera(SIZE[0] / SIZE[1]);
    let eye = DVec3::from_array(camera.position);
    let reach = (point - eye).length() - 1.0;
    let met = gamecraft_gm::ray(&camera, pixel(game, point), SIZE)
        .and_then(|ray| gamecraft_gm::pick(game.session().current_world(), &ray, reach));
    assert!(
        met.is_none(),
        "something stands between the camera and the ground at ({x}, {z}): {met:?}"
    );
    point
}

/// Pixels that differ clearly between two plates in the square of `radius` pixels round `at`.
fn changed_near(a: &[u8], b: &[u8], at: [f64; 2], radius: usize) -> usize {
    let (w, h) = (WIDTH as usize, HEIGHT as usize);
    let px = |v: f64, most: usize| (v.round() as isize).clamp(0, most as isize) as usize;
    let (x0, x1) = (
        px(at[0], w).saturating_sub(radius),
        (px(at[0], w) + radius).min(w),
    );
    let (y0, y1) = (
        px(at[1], h).saturating_sub(radius),
        (px(at[1], h) + radius).min(h),
    );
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
        // The valley's plants may stand between the camera and a soldier: the click goes to
        // a pixel of the body that the mode's own pick gives to that soldier.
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

fn journal(game: &Game, command: &str) -> Vec<serde_json::Value> {
    game.session()
        .journal()
        .unwrap()
        .entries
        .iter()
        .filter(|e| e.command == command)
        .map(|e| e.params.clone())
        .collect()
}

#[test]
fn two_groups_with_queued_waypoints_the_inspector_and_the_world_panel() {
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

    // The example valley with the game master on: Scout, and four soldiers round it, an
    // objective and a timer for the world panel.
    let mut world = example_world();
    world.view.game_master = true;
    let mut game = Game::new(world);
    let scout = game.player().unwrap();
    frames(&mut game, 3);
    let home = position(&game, scout);
    // F10: the free camera, south of them and above, looking north over where they will go.
    game.input(Input::F10, true);
    game.input(Input::F10, false);
    assert_eq!(game.game_master().unwrap().state(), State::Camera);
    let look = home + DVec3::new(0.0, 0.0, -8.0);
    game.place_free_camera(look + DVec3::new(2.0, 24.0, 30.0), look);
    frames(&mut game, 2);

    let mut soldiers = Vec::new();
    for (name, dx, dz, team) in [
        ("Alpha 1", 5.0, 2.0, "blue"),
        ("Alpha 2", 8.0, 4.0, "blue"),
        ("Bravo 1", -6.0, 2.0, "red"),
        ("Bravo 2", -9.0, 4.0, "red"),
    ] {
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
        // A soldier behind a plant of the valley steps south until the camera sees it.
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
        soldiers.push(id);
    }
    let run = |game: &mut Game, command: &str, params: serde_json::Value| {
        game.session_mut().run(command, &params).unwrap();
    };
    run(
        &mut game,
        "objective.add",
        json!({"id": "ridge", "title": "Hold the ridge"}),
    );
    run(
        &mut game,
        "timer.add",
        json!({"id": "relief", "duration_s": 90}),
    );
    frames(&mut game, 2);

    let draw = |game: &mut Game, view: &mut GameView| {
        let mut encoder = device.create_command_encoder(&Default::default());
        let problems = view.draw(game, &surface, &mut encoder).unwrap();
        for problem in &problems {
            println!("renderer: {problem}");
        }
        queue.submit([encoder.finish()]);
    };
    draw(&mut game, &mut view);
    let before = read_back(&device, &queue, &texture);
    save("gm-direct-before.png", &before);

    let (alpha, bravo) = (soldiers[..2].to_vec(), soldiers[2..].to_vec());
    let at = |game: &Game, dx: f64, dz: f64| clear_ground(game, home.x + dx, home.z + dz);
    // Group alpha: selected, C, a move and two more that wait (Shift). The route runs east of
    // the soldiers, away from the oak: each of its marks is on ground the camera sees free.
    select(&mut game, &alpha);
    press(&mut game, Input::KeyC);
    let first = at(&game, 20.0, 2.0);
    click(&mut game, Input::MouseRight, first);
    game.input(Input::ShiftLeft, true);
    let second = at(&game, 26.0, -8.0);
    click(&mut game, Input::MouseRight, second);
    let third = at(&game, 30.0, -18.0);
    click(&mut game, Input::MouseRight, third);
    game.input(Input::ShiftLeft, false);
    // Group bravo: a move, then a patrol round three points that waits behind it.
    select(&mut game, &bravo);
    press(&mut game, Input::KeyC);
    let west = at(&game, -10.0, -6.0);
    click(&mut game, Input::MouseRight, west);
    press(&mut game, Input::KeyT);
    for (dx, dz) in [(-16.0, -12.0), (-8.0, -20.0), (-18.0, -22.0)] {
        let corner = at(&game, dx, dz);
        click(&mut game, Input::MouseLeft, corner);
    }
    game.input(Input::ShiftLeft, true);
    press(&mut game, Input::Enter);
    game.input(Input::ShiftLeft, false);
    assert_eq!(
        journal(&game, "gm.group"),
        [
            json!({"entity": [alpha[0].0, alpha[1].0], "group": "group-1"}),
            json!({"entity": [bravo[0].0, bravo[1].0], "group": "group-2"}),
        ]
    );
    let orders = journal(&game, "gm.order");
    assert_eq!(orders.len(), 5, "{orders:?}");
    let queued: Vec<bool> = orders.iter().map(|o| o["queue"] == true).collect();
    assert_eq!(queued, [false, true, true, false, true]);
    assert_eq!(orders[4]["order"], "patrol");

    // All four selected: both chains are drawn.
    let all: Vec<EntityId> = soldiers.clone();
    select(&mut game, &all);
    frames(&mut game, 1);
    {
        let chains = game.game_master().unwrap().waypoint_chains();
        assert_eq!(chains.len(), 2);
        let stops: Vec<usize> = chains.iter().map(|c| c.stops.len()).collect();
        assert_eq!(
            stops,
            [3, 4],
            "three moves, and a move with a loop of three"
        );
        assert_eq!(chains[0].group, "group-1");
    }
    draw(&mut game, &mut view);
    let waypoints = read_back(&device, &queue, &texture);
    save("gm-direct-waypoints.png", &waypoints);
    let text = game.hud_text();
    println!("--- the four selected ---\n{text}");
    assert!(
        text.matches("· order move ·").count() == 4 && !text.contains("order patrol"),
        "every row says the order its soldiers follow, a move, as the inspector says it: {text}"
    );
    for (name, point) in [("second", second), ("third", third), ("west", west)] {
        let changed = changed_near(&before, &waypoints, pixel(&game, point), 30);
        println!("pixels changed round the {name} waypoint: {changed}");
        assert!(
            changed >= MIN_CHANGED,
            "the {name} waypoint's mark and legs are drawn: {changed} pixels changed"
        );
    }

    // The inspector on one soldier: I, down to its health (under the name, a field since
    // card 4), two steps less.
    select(&mut game, &alpha[..1]);
    press(&mut game, Input::KeyI);
    press(&mut game, Input::ArrowDown);
    press(&mut game, Input::ArrowDown);
    press(&mut game, Input::ArrowLeft);
    press(&mut game, Input::ArrowLeft);
    frames(&mut game, 1);
    let text = game.hud_text();
    println!("--- the inspector ---\n{text}");
    assert!(text.contains("Inspector ("), "{text}");
    assert!(text.contains("> Health: 80 of 100"), "{text}");
    assert!(
        text.contains("Side: blue") && text.contains("Group: group-1"),
        "{text}"
    );
    assert!(
        text.contains("Alpha 1 · team blue · hp 80 · order move · #group:group-1"),
        "the row and the inspector say the same order: {text}"
    );
    draw(&mut game, &mut view);
    let inspector = read_back(&device, &queue, &texture);
    save("gm-direct-inspector.png", &inspector);

    // The world panel: I again; the time an hour on, the rain up, the timer started.
    press(&mut game, Input::KeyI);
    frames(&mut game, 1);
    press(&mut game, Input::ArrowRight);
    press(&mut game, Input::ArrowRight);
    press(&mut game, Input::ArrowDown);
    for _ in 0..4 {
        press(&mut game, Input::ArrowRight);
    }
    let rows = {
        let gm = game.game_master().unwrap();
        gm.panel_rows(game.session().current_world())
    };
    let timer = rows
        .iter()
        .position(|r| r.label == "Timer `relief`")
        .unwrap();
    for _ in 1..timer {
        press(&mut game, Input::ArrowDown);
    }
    press(&mut game, Input::Enter);
    frames(&mut game, 1);
    let text = game.hud_text();
    println!("--- the world panel ---\n{text}");
    assert!(text.contains("World ("), "{text}");
    assert!(text.contains("Rain: 40 %"), "{text}");
    assert!(text.contains("Objective `Hold the ridge`: open"), "{text}");
    assert!(text.contains("> Timer `relief`: running"), "{text}");
    assert_eq!(journal(&game, "timer.start"), [json!({"id": "relief"})]);
    draw(&mut game, &mut view);
    let world_panel = read_back(&device, &queue, &texture);
    save("gm-direct-world.png", &world_panel);

    // From high up: one badge a group, with a box on the ground round its members (the
    // badges of the mode, `gm_badges_pictures`), and no line of the mode's for it. The panel
    // closed, and a click on the open ground south of the soldiers, inside the first
    // camera's picture, selects nothing.
    press(&mut game, Input::KeyI);
    let nowhere = at(&game, 6.0, 8.0);
    click(&mut game, Input::MouseLeft, nowhere);
    assert!(game.game_master().unwrap().selection().is_empty());
    game.place_free_camera(look + DVec3::new(0.0, 110.0, 40.0), look);
    frames(&mut game, 62);
    let text = game.hud_text();
    assert!(
        text.contains("Groups: `group-1` (2), `group-2` (2)"),
        "{text}"
    );
    assert!(
        game.gm_markers(game.session().current_world()).is_empty(),
        "a group is a badge and a box of the overlay, no tracer line"
    );
    let overlay = game
        .gm_overlay(game.session().current_world(), WIDTH, HEIGHT)
        .expect("badges from high up");
    for group in ["group-1", "group-2"] {
        let badge = overlay
            .badge(&gamecraft_render::overlay::Subject::Group(group.into()))
            .unwrap_or_else(|| panic!("a badge for {group}"));
        assert!(
            badge
                .name
                .as_ref()
                .is_some_and(|n| n.text.starts_with(group)),
            "{:?}",
            badge.name
        );
    }
    let boxes = overlay
        .ground
        .iter()
        .filter(|line| matches!(line.ink, gamecraft_render::overlay::Ink::Hue(_)))
        .count();
    assert_eq!(
        boxes,
        2 * 4,
        "a box of four lines round each group's members"
    );
    draw(&mut game, &mut view);
    let groups = read_back(&device, &queue, &texture);
    save("gm-direct-groups.png", &groups);
    for line in game.take_notices() {
        println!("told: {line}");
    }
}
