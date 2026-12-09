//! Pictures of what a round leaves where it meets the world, drawn through the window's frame
//! path on whatever adapter there is (a software one in CI): the splash where a shot goes into
//! a pond, and the short burst where a round glances off a steel sheet. Each has the frame two
//! ticks before it as its before-plate: four small pictures. Writes
//! `out/effects-splash-before.png`, `out/effects-splash.png`,
//! `out/effects-ricochet-before.png` and `out/effects-ricochet.png` at the workspace root, to
//! look at.
//!
//! The pictures are checked by numbers: more pixels changed round the point where the run
//! stands (known from `query.particles`, projected with the free camera) than in a patch of the
//! same size elsewhere (on the water, on the ground before the sheet), and at least a handful
//! at all. The window's own emissive puff draws none of these hits any more: the engine's
//! burst does.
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
use gamecraft_engine::controls::Input;
use gamecraft_math::DVec3;
use gamecraft_render::{Quality, encode_png, headless_gpu};
use gamecraft_sim::DT;
use gamecraft_world::{
    Component, EntityDraft, Launcher, MadeOf, Material, Shape, ShapeKind, Terrain, TerrainSource,
    Water, World,
};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;
const SIZE: [f64; 2] = [640.0, 360.0];
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// The radius, in pixels, of the patch round a run and of the patch it is compared with.
const PATCH: usize = 34;
/// How many pixels a run's particles change at least in its patch.
const MIN_CHANGED: usize = 8;
/// How many times more pixels change in the run's patch than in the patch elsewhere.
const MIN_RATIO: usize = 4;
/// A changed pixel: one of its colour channels moved by this much.
const CHANGED: i32 = 40;

/// One test at a time on the GPU, on one device, as the game master's pictures do.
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

/// How many pixels changed by more than [`CHANGED`] in the square of [`PATCH`] pixels round
/// `at`, between two pictures.
fn changed_near(before: &[u8], after: &[u8], at: [f64; 2]) -> usize {
    let (w, h) = (WIDTH as usize, HEIGHT as usize);
    let px = |v: f64| (v.round() as isize).clamp(0, w as isize) as usize;
    let py = |v: f64| (v.round() as isize).clamp(0, h as isize) as usize;
    let (x0, x1) = (px(at[0]).saturating_sub(PATCH), (px(at[0]) + PATCH).min(w));
    let (y0, y1) = (py(at[1]).saturating_sub(PATCH), (py(at[1]) + PATCH).min(h));
    let mut n = 0;
    for y in y0..y1 {
        for x in x0..x1 {
            let i = (y * w + x) * 4;
            for c in 0..3 {
                if (i32::from(after[i + c]) - i32::from(before[i + c])).abs() > CHANGED {
                    n += 1;
                    break;
                }
            }
        }
    }
    n
}

/// An M855 without spread, as the window's own tests fire.
fn rifle() -> Launcher {
    Launcher {
        muzzle_velocity_mps: 922.0,
        mass_kg: 0.00402,
        ballistic_coefficient: 135.0,
        dispersion_mrad: 0.0,
        rate_s: 0.1,
        magazine: 30,
        reload_s: 2.5,
        damage_per_joule: 0.05,
        muzzle_height_m: 1.5,
        diameter_mm: Some(5.7),
        penetrator: 0.6,
        ..Launcher::default()
    }
}

/// A flat field of 128 m at noon, still air, with the game master's mode on and a character
/// with a rifle at `at`.
fn field(at: [f64; 3]) -> World {
    let mut world = World::new("field", 1);
    world.terrain = Some(Terrain {
        size_m: 128.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world.environment.time_of_day_h = 12.0;
    world.environment.wind_speed_mps = 0.0;
    world.view.game_master = true;
    world
        .add_entity(EntityDraft {
            name: "Shooter".into(),
            position: at,
            components: vec![
                Component::Character(Default::default()),
                Component::Launcher(rifle()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    world
}

fn frames(game: &mut Game, count: u32) {
    for _ in 0..count {
        game.frame(DT);
    }
}

/// Where a run of `query.particles` stands.
fn where_of(run: &Value) -> DVec3 {
    let at: Vec<f64> = run["at"]
        .as_array()
        .unwrap()
        .iter()
        .map(Value::as_f64)
        .map(|c| c.unwrap())
        .collect();
    DVec3::new(at[0], at[1], at[2])
}

/// A shot of the player's weapon, aimed at `yaw` degrees and `pitch`, given to the session as
/// an agent gives it (`sim.input`, `sim.fire`, a tick at a time): with the game master's
/// camera up the window parks its own character's input, so its trigger never reaches the
/// weapon. Answers where the run with this `source` stands, right after the tick that raised
/// it (a burst is over in under a second).
fn shoot(game: &mut Game, yaw: f64, pitch: f64, source: &str) -> Option<DVec3> {
    let shooter = game.player().unwrap().0;
    let session = game.session_mut();
    for (command, params) in [
        (
            "sim.input",
            json!({"entity": shooter, "yaw_deg": yaw, "pitch_deg": pitch}),
        ),
        ("sim.step", json!({"ticks": 2})),
        ("sim.fire", json!({"entity": shooter})),
    ] {
        session.run(command, &params).unwrap();
    }
    (0..120).find_map(|_| {
        session.run("sim.step", &json!({"ticks": 1})).unwrap();
        let runs = session.run("query.particles", &json!({})).unwrap()["runs"]
            .as_array()
            .unwrap()
            .clone();
        runs.iter().find(|r| r["source"] == source).map(where_of)
    })
}

/// Puts the free camera `back` from `target`, above and to the side.
fn free_camera(game: &mut Game, target: DVec3, back: DVec3) {
    assert_eq!(game.input(Input::F10, true), Some(Action::Release));
    game.input(Input::F10, false);
    game.place_free_camera(target + back, target);
    frames(game, 2);
}

#[test]
fn a_splash_and_a_glancing_round_are_drawn_where_they_happen() {
    let Some((_one_at_a_time, device, queue)) = gpu() else {
        return;
    };
    let texture = target(&device);
    let surface = texture.create_view(&Default::default());
    let mut view = gamecraft::view::GameView::new(
        device.clone(),
        queue.clone(),
        Quality::Medium,
        None,
        (WIDTH, HEIGHT),
    );

    // The pond: 1 m deep from x = 2 to 12, in front of the shooter at the origin.
    let mut world = field([0.0, 0.0, 0.0]);
    world
        .add_entity(EntityDraft {
            name: "Pond".into(),
            position: [7.0, 1.0, 0.0],
            components: vec![Component::Water(Water::new(
                0.0,
                vec![[-5.0, -20.0], [5.0, -20.0], [5.0, 20.0], [-5.0, 20.0]],
            ))],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut game = Game::new(world);
    frames(&mut game, 3);
    // Over the water, from the south and above, round the point the round meets the surface:
    // a metre and a half up, 10 degrees down, is 2.8 m on; from the eye, 3.7.
    let aim = DVec3::new(3.3, 1.0, 0.0);
    free_camera(&mut game, aim, DVec3::new(-0.8, 1.0, 2.4));
    let draw = |game: &mut Game, view: &mut gamecraft::view::GameView| {
        let mut encoder = device.create_command_encoder(&Default::default());
        for problem in view.draw(game, &surface, &mut encoder).unwrap() {
            println!("renderer: {problem}");
        }
        queue.submit([encoder.finish()]);
    };
    draw(&mut game, &mut view);
    let before = read_back(&device, &queue, &texture);
    save("effects-splash-before.png", &before);
    // East and 10 degrees down.
    let splash = shoot(&mut game, -90.0, -10.0, "splash").expect("the round met the surface");
    // Six frames on, a tenth of a second: the droplets have risen from the surface. The
    // window's notices are taken first, so none is drawn over the water.
    frames(&mut game, 6);
    for line in game.take_notices() {
        println!("told: {line}");
    }
    assert!(
        splash.x > 2.2 && splash.x < 4.5 && (splash.y - 1.0).abs() < 1e-9 && splash.z.abs() < 0.3,
        "{splash:?}"
    );
    draw(&mut game, &mut view);
    let after = read_back(&device, &queue, &texture);
    save("effects-splash.png", &after);
    let pixel = gamecraft_gm::pixel(&game.camera(SIZE[0] / SIZE[1]), splash, SIZE).unwrap();
    let elsewhere = [pixel[0] + 175.0, pixel[1]];
    let (near, far) = (
        changed_near(&before, &after, pixel),
        changed_near(&before, &after, elsewhere),
    );
    println!("changed round the splash {near}, elsewhere on the water {far}");
    assert!(
        near >= MIN_CHANGED && near >= MIN_RATIO * far.max(1),
        "the splash draws where the round met the surface: near {near}, far {far}"
    );
    // The window's own puff stays out of it.
    assert!(
        game.effects().impacts.is_empty(),
        "{:?}",
        game.effects().impacts
    );

    // A sheet of hard steel that bounces a round below 20 degrees, and the shooter a metre in
    // front of it, firing east and a little into it: the round glances off.
    let mut world = field([-9.0, 0.0, -9.0]);
    let sheet = Material {
        spall: None,
        effect: None,
        resistance_mpa: 5400.0,
        hard: true,
        ricochet_deg: 20.0,
        deflect_mrad_per_m: 100.0,
        density_kg_m3: None,
        wear: None,
    };
    world.materials.insert("sheet".into(), sheet);
    world
        .add_entity(EntityDraft {
            name: "Sheet".into(),
            position: [0.0, 0.0, -10.006],
            components: vec![
                Component::Shape(Shape {
                    visible: true,
                    kind: ShapeKind::Box,
                    size: [20.0, 3.0, 0.012],
                    color: [0.35, 0.36, 0.38],
                    solid: true,
                    ..Shape::default()
                }),
                Component::Material(MadeOf {
                    material: "sheet".into(),
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut game = Game::new(world);
    frames(&mut game, 3);
    // Close: a spark is 3.5 cm, a few pixels from a metre and a half.
    let aim = DVec3::new(2.4, 1.65, -10.0);
    free_camera(&mut game, aim, DVec3::new(0.3, 0.5, 1.2));
    draw(&mut game, &mut view);
    let before = read_back(&device, &queue, &texture);
    save("effects-ricochet-before.png", &before);
    // East and 5 degrees into the sheet, level: it meets the sheet at x some 2.4 m on.
    let glancing = shoot(&mut game, -85.0, 0.0, "ricochet").expect("the round glanced off");
    // Four frames on: the round is 60 m along its new way, out of the picture, and the
    // sparks have spread (they live from 0.18 to 0.66 s).
    frames(&mut game, 4);
    let runs = game
        .session_mut()
        .run("query.particles", &json!({}))
        .unwrap();
    let sparks = runs["runs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["source"] == "ricochet")
        .expect("the short burst still plays");
    assert!(sparks["particles"].as_u64().unwrap() > 0, "{sparks}");
    println!("the glancing burst: {}", sparks["particles"]);
    for line in game.take_notices() {
        println!("told: {line}");
    }
    assert!(
        (glancing.z + 10.0).abs() < 0.02 && glancing.x > -8.0,
        "{glancing:?}"
    );
    draw(&mut game, &mut view);
    let after = read_back(&device, &queue, &texture);
    save("effects-ricochet.png", &after);
    let pixel = gamecraft_gm::pixel(&game.camera(SIZE[0] / SIZE[1]), glancing, SIZE).unwrap();
    // Below the sheet: the ground before it, off the round's way (the streak of the round that
    // flies on is drawn through both pictures' difference where the round went).
    let elsewhere = [pixel[0], pixel[1] + 100.0];
    let (near, far) = (
        changed_near(&before, &after, pixel),
        changed_near(&before, &after, elsewhere),
    );
    println!("changed round the glancing point {near}, on the ground before the sheet {far}");
    assert!(
        near >= MIN_CHANGED && near >= MIN_RATIO * far.max(1),
        "the glancing burst draws where the round glanced off: near {near}, far {far}"
    );
    assert!(
        game.effects().impacts.is_empty(),
        "{:?}",
        game.effects().impacts
    );
}
