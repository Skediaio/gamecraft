//! The window's frame path without a window: the example world played for 120 frames with W
//! held, drawn through `GameView` into a texture as into a window's surface. Writes
//! `out/window-third.png` and `out/window-first.png`, a night walk with a lantern
//! `out/window-night.png` (and `out/window-night-{off,on}.png` with the flashlight switched),
//! a shot in the first person `out/window-fire.png`, and the first
//! person from the hip, focused by a held aim button and aimed by a click
//! `out/window-first-hip.png`, `out/window-first-focus.png`, `out/window-first-aim.png`, the
//! third person at 70, 30 and 120 degrees `out/window-fov-70.png`, `out/window-fov-30.png`,
//! `out/window-fov-120.png`, at the workspace root to look at.
//!
//! Of the frames a test plays it draws the ones it looks at: the frames before them are run
//! without drawing (`GameView::advance`), which leaves the frame drawn after them the one the
//! drawn ones would have (checked below). On a software adapter a frame of 960x540 costs
//! seconds, and this file drew some 300 of them to look at 20 (2026-12-07).
//!
//! Skips with one printed line when no GPU adapter exists, and fails instead when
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

use gamecraft::control::{Control, LatestFrame, Window};
use gamecraft::game::Game;
use gamecraft::input::Key;
use gamecraft::loading::LoadStep;
use gamecraft::rig::ViewMode;
use gamecraft::view::GameView;
use gamecraft_automation::{Pictures, RenderRequest, Rendered};
use gamecraft_engine::controls::Input;
use gamecraft_engine::example_world;
use gamecraft_render::locomotion::LocomotionReport;
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::{Camera, Quality, WorldRenderer, encode_png, headless_gpu};
use gamecraft_sim::DT;
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, HeightField, Light, Model, Terrain, TerrainSource,
    World,
};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Mutex, MutexGuard, OnceLock};

const WIDTH: u32 = 960;
const HEIGHT: u32 = 540;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// The mannequin (`examples/characters/mannequin.glb`): a character's model skinned on the
/// canonical skeleton with locomotion clips, posed by the frame path as the window does.
const BODY: &[u8] = include_bytes!("../../../examples/characters/mannequin.glb");
const BODY_ASSET: &str = "characters/mannequin.glb";

/// One test at a time on the GPU, on one device ([`GPU`]). The three tests of this file each
/// made their own device in their own thread, and on GitHub's runner, whose only adapter is
/// lavapipe, that crashed the test binary (a SIGSEGV two seconds in; `docs/development.md`).
/// The render tests take the GPU the same way (`gamecraft-render/tests/gpu.rs`).
static SERIAL: Mutex<()> = Mutex::new(());

/// The device and queue of this file's tests, made by the first test that needs them.
static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();

/// The GPU for one test, after taking it for that test alone; `None` (one printed line) when
/// there is no adapter and `GAMECRAFT_REQUIRE_GPU` is not 1.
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

fn save(name: &str, rgba: &[u8]) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(rgba, WIDTH, HEIGHT).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

/// Mean luminance (0 to 255) and its standard deviation over the picture.
fn luminance_stats(rgba: &[u8]) -> (f64, f64) {
    let lum: Vec<f64> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| 0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2]))
        .collect();
    let mean = lum.iter().sum::<f64>() / lum.len() as f64;
    let var = lum.iter().map(|l| (l - mean).powi(2)).sum::<f64>() / lum.len() as f64;
    (mean, var.sqrt())
}

/// Pixels of the character's safety orange in the rows and columns `from` to `to` thirds of
/// the picture (0 to 3).
fn orange(rgba: &[u8], from: usize, to: usize) -> usize {
    let (w, h) = (WIDTH as usize, HEIGHT as usize);
    let mut n = 0;
    for y in from * h / 3..to * h / 3 {
        for x in from * w / 3..to * w / 3 {
            let i = (y * w + x) * 4;
            let (r, g, b) = (
                i32::from(rgba[i]),
                i32::from(rgba[i + 1]),
                i32::from(rgba[i + 2]),
            );
            if r > 120 && r > g + 40 && g > b {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn a_walk_through_the_example_valley_in_both_views() {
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
    let mut game = Game::new(example_world());
    let scout = game.player().unwrap();
    let start = game
        .session()
        .current_world()
        .entity(scout)
        .unwrap()
        .position;
    assert_eq!(game.view(), ViewMode::ThirdPerson);

    let draw = |game: &mut Game, view: &mut GameView| {
        let mut encoder = device.create_command_encoder(&Default::default());
        let problems = view.draw(game, &surface, &mut encoder).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        queue.submit([encoder.finish()]);
    };

    game.key(Key::Forward, true);
    let started = std::time::Instant::now();
    let mut ticks = 0;
    // The walk is played a frame at a time as the window plays it; only the last frame of it
    // is drawn (the 120th, below): the 119 before are run without drawing.
    for _ in 0..119 {
        ticks += game.frame(DT);
        let problems = view.advance(&mut game).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
    }
    let advanced_in = started.elapsed();
    ticks += game.frame(DT);
    draw(&mut game, &mut view);
    let elapsed = started.elapsed();
    let end = game
        .session()
        .current_world()
        .entity(scout)
        .unwrap()
        .position;
    let walked = start[2] - end[2];
    println!(
        "120 frames: {ticks} ticks, walked {walked:.2} m north, {:.1} ms per frame not drawn, \
         the frame drawn {:.0} ms, {} rebuilds",
        advanced_in.as_secs_f64() * 1000.0 / 119.0,
        (elapsed - advanced_in).as_secs_f64() * 1000.0,
        view.rebuild_count()
    );
    assert!((118..=122).contains(&ticks), "{ticks}");
    assert!(walked > 2.5, "Scout walked about 3.2 m north: {walked}");
    assert_eq!(
        view.rebuild_count(),
        1,
        "a walk moves the character, it does not rebuild the scene"
    );
    assert_eq!(
        view.pipeline_families(),
        1,
        "the view's pipelines are made once, for the shaders its frames are drawn with"
    );
    for line in game.take_notices() {
        println!("told: {line}");
    }

    let third = read_back(&device, &queue, &texture);
    save("window-third.png", &third);
    let (mean, sd) = luminance_stats(&third);
    println!("third person: mean {mean:.1}, sd {sd:.1}");
    assert!(mean > 30.0 && sd > 10.0, "a lit, varied picture");
    let middle = orange(&third, 1, 2);
    println!("third person: {middle} orange pixels in the middle");
    assert!(
        middle > 200,
        "the character is in the middle of the picture"
    );

    game.key(Key::ToggleView, true);
    game.key(Key::ToggleView, false);
    assert_eq!(game.view(), ViewMode::FirstPerson);
    for _ in 0..9 {
        game.frame(DT);
        let problems = view.advance(&mut game).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
    }
    game.frame(DT);
    draw(&mut game, &mut view);
    let first = read_back(&device, &queue, &texture);
    save("window-first.png", &first);
    let (mean, sd) = luminance_stats(&first);
    println!("first person: mean {mean:.1}, sd {sd:.1}");
    assert!(mean > 30.0 && sd > 10.0, "a lit, varied picture");
    let anywhere = orange(&first, 0, 3);
    println!("first person: {anywhere} orange pixels");
    assert!(anywhere < 50, "the character's own body is not in its view");
}

/// A frame run without drawing (`GameView::advance`) leaves the frame drawn after it the one
/// the drawn frames would have: the same walk, played with every frame drawn and with all but
/// the last run undrawn, ends on the same picture (to within a thousandth of the pixels) and
/// the frames played the same locomotion, state for state.
/// The stages of a frame are parts of it, one after the other: together they take no longer
/// than the frame from its first stage to its last. The stage of what the frame asks of the
/// game ran on while the scene was posed and its commands recorded, so those two were in it
/// and counted twice: the shares of a frame's stages said more than the whole.
#[test]
fn the_stages_of_a_frame_take_no_longer_than_the_frame() {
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
    let mut game = Game::new(example_world());
    view.provide_assets(game.take_assets());
    game.key(Key::Forward, true);
    for drawn in [true, true, false, true] {
        let started = std::time::Instant::now();
        let ticks = game.frame(DT);
        view.ticked(ticks, started.elapsed().as_secs_f64() * 1e3);
        if drawn {
            let mut encoder = device.create_command_encoder(&Default::default());
            view.draw(&mut game, &surface, &mut encoder).unwrap();
            let whole = started.elapsed().as_secs_f64() * 1e3;
            queue.submit([encoder.finish()]);
            view.frame_over(0.0, whole);
        } else {
            view.advance(&mut game).unwrap();
            view.frame_over(0.0, started.elapsed().as_secs_f64() * 1e3);
        }
        let whole = started.elapsed().as_secs_f64() * 1e3;
        let s = view.profile().last();
        let stages = s.tick + s.world + s.sync + s.frame + s.pose + s.encode;
        assert!(
            stages <= whole,
            "drawn {drawn}: the stages take {stages:.3} ms of a frame of {whole:.3} ms: {s:?}"
        );
        assert!(s.frame >= 0.0 && s.world >= 0.0, "{s:?}");
        // What the sync built is a part of the sync: nothing in a frame that built nothing.
        assert!(
            s.build <= s.sync && s.plants <= s.sync,
            "drawn {drawn}: {s:?}"
        );
    }
}

/// A frame in which nothing changed looks at no entity it has no reason to: the game's
/// frame, the hand-over of assets and all the view asks of the game and hands its renderer
/// walk over the entities of the world not once, with armed characters standing in a town
/// and nobody at the keys. The places that walk are named (`entity_walk_places`).
#[test]
fn a_frame_in_which_nothing_changed_walks_no_entity() {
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
    for i in 0..300 {
        world
            .add_entity(EntityDraft {
                name: format!("Box {i}"),
                position: [40.0 + f64::from(i % 20) * 3.0, 0.0, f64::from(i / 20) * 3.0],
                components: vec![Component::Shape(gamecraft_world::Shape::default())],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    for i in 0..6 {
        world
            .add_entity(EntityDraft {
                name: format!("Soldier {i}"),
                position: [f64::from(i) * 2.0, 0.0, 12.0],
                components: vec![
                    Component::Character(Character::default()),
                    Component::Launcher(gamecraft_world::Launcher::default()),
                    Component::Model(Model::of(BODY_ASSET)),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    let mut game = Game::new(world);
    game.provide_assets(vec![(BODY_ASSET.to_string(), BODY.to_vec())]);
    view.provide_assets(game.take_assets());
    let frame = |game: &mut Game, view: &mut GameView| {
        let ticks = game.frame(DT);
        view.provide_assets(game.take_assets());
        view.ticked(ticks, 0.0);
        // The window's frame asks first whether a scene is due (`GameView::load_step`).
        let step = view.load_step(game, None, (0, 0));
        let mut encoder = device.create_command_encoder(&Default::default());
        let problems = view.draw(game, &surface, &mut encoder).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        queue.submit([encoder.finish()]);
        view.frame_over(0.0, 0.0);
        step
    };
    // The world is loaded, then the first frames build the scene and settle the hand-over
    // of assets.
    let began = std::time::Instant::now();
    while view.load_step(&game, None, (0, 0)) != LoadStep::Idle {
        assert!(began.elapsed().as_secs() < 600, "loading does not end");
    }
    for _ in 0..4 {
        frame(&mut game, &mut view);
    }
    let before = gamecraft_world::entity_walk_places();
    const FRAMES: u64 = 60;
    for _ in 0..FRAMES {
        assert_eq!(frame(&mut game, &mut view), LoadStep::Idle);
    }
    let walked = gamecraft_world::entity_walk_places_since(&before);
    assert!(
        walked.is_empty(),
        "{FRAMES} frames in which nothing changed walked the entities, by place: {walked:#?}"
    );
}

/// A menu over its scene, with nothing running, finds the ground under its characters' feet
/// through the index of the document's queries: a ray looks at what stands near the foot,
/// not at every entity of the world, and the world is not walked for those that have feet.
/// Until 2026-12-25 the window had an index only while a world played.
#[test]
fn a_menu_over_its_scene_casts_the_rays_of_the_feet_through_the_index() {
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
    const BOXES: u32 = 300;
    const SOLDIERS: u32 = 6;
    let mut world = example_world();
    for i in 0..BOXES {
        world
            .add_entity(EntityDraft {
                name: format!("Box {i}"),
                position: [40.0 + f64::from(i % 20) * 3.0, 0.0, f64::from(i / 20) * 3.0],
                components: vec![Component::Shape(gamecraft_world::Shape {
                    solid: true,
                    ..gamecraft_world::Shape::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    for i in 0..SOLDIERS {
        world
            .add_entity(EntityDraft {
                name: format!("Soldier {i}"),
                position: [f64::from(i) * 2.0, 0.0, 12.0],
                components: vec![
                    Component::Character(Character::default()),
                    Component::Model(Model::of(BODY_ASSET)),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    let mut game = Game::open(world, &gamecraft::game::Start::default()).unwrap();
    assert!(game.at_start_menu(), "the start menu is shown");
    assert!(!game.session().is_playing(), "nothing runs under it");
    game.provide_assets(vec![(BODY_ASSET.to_string(), BODY.to_vec())]);
    view.provide_assets(game.take_assets());
    let frame = |game: &mut Game, view: &mut GameView| {
        let ticks = game.frame(DT);
        view.provide_assets(game.take_assets());
        view.ticked(ticks, 0.0);
        let _ = view.load_step(game, None, (0, 0));
        let mut encoder = device.create_command_encoder(&Default::default());
        view.draw(game, &surface, &mut encoder).unwrap();
        queue.submit([encoder.finish()]);
        view.frame_over(0.0, 0.0);
    };
    let began = std::time::Instant::now();
    while view.load_step(&game, None, (0, 0)) != LoadStep::Idle {
        assert!(began.elapsed().as_secs() < 600, "loading does not end");
    }
    for _ in 0..4 {
        frame(&mut game, &mut view);
    }
    const FRAMES: u64 = 30;
    let walks = gamecraft_world::entity_walk_places();
    let (rays, looked_at) = gamecraft::game::foot_rays();
    for _ in 0..FRAMES {
        frame(&mut game, &mut view);
    }
    let (rays, looked_at) = {
        let (r, l) = gamecraft::game::foot_rays();
        (r - rays, l - looked_at)
    };
    let walked = gamecraft_world::entity_walk_places_since(&walks);
    println!(
        "{FRAMES} frames of a menu over {BOXES} boxes and {SOLDIERS} soldiers: {rays} rays \
         under feet looked at {looked_at} entities; walks by place: {walked:#?}"
    );
    assert!(
        rays >= FRAMES * u64::from(SOLDIERS),
        "the feet of the soldiers are asked for: {rays} rays"
    );
    // A ray looks at the characters (found everywhere) and at what stands in the cells
    // under the foot: far fewer than the boxes.
    assert!(
        looked_at <= rays * u64::from(SOLDIERS + 16),
        "{rays} rays looked at {looked_at} entities: more than those near a foot"
    );
    let feet: Vec<_> = walked
        .iter()
        .filter(|(place, _)| place.contains("apps/gamecraft/src/game.rs"))
        .collect();
    assert!(feet.is_empty(), "the game walked the world: {feet:#?}");
}

#[test]
fn frames_run_without_drawing_leave_the_next_frame_as_drawn_ones_would() {
    let Some((_one_at_a_time, device, queue)) = gpu() else {
        return;
    };
    const FRAMES: usize = 40;
    // The walk with W held for `FRAMES` frames; with `undrawn`, all but the last are run
    // without drawing. The last frame's pixels, what the frames played, and the time taken.
    let play = |undrawn: bool| {
        let texture = target(&device);
        let surface = texture.create_view(&Default::default());
        let mut view = GameView::new(
            device.clone(),
            queue.clone(),
            Quality::Medium,
            None,
            (WIDTH, HEIGHT),
        );
        // The example valley, and beside its Scout a walker in the mannequin, posed by a
        // locomotion graph: what the frames played is read for it (the Scout's own model has
        // no graph, so the valley alone plays nothing the renderer reports).
        let mut world = example_world();
        let walker = world
            .add_entity(EntityDraft {
                name: "Walker".into(),
                components: vec![
                    Component::Character(Character::default()),
                    Component::Model(Model::of(BODY_ASSET)),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        let mut game = Game::new(world);
        game.provide_assets(vec![(BODY_ASSET.to_string(), BODY.to_vec())]);
        view.provide_assets(game.take_assets());
        game.key(Key::Forward, true);
        let started = std::time::Instant::now();
        for k in 0..FRAMES {
            game.frame(DT);
            if undrawn && k + 1 < FRAMES {
                let problems = view.advance(&mut game).unwrap();
                assert!(problems.is_empty(), "{problems:?}");
                continue;
            }
            let mut encoder = device.create_command_encoder(&Default::default());
            let problems = view.draw(&mut game, &surface, &mut encoder).unwrap();
            assert!(problems.is_empty(), "{problems:?}");
            queue.submit([encoder.finish()]);
        }
        let played = view.played();
        (
            read_back(&device, &queue, &texture),
            played,
            started.elapsed(),
            walker,
        )
    };
    let (drawn, played_drawn, drawn_in, walker) = play(false);
    let (mixed, played_mixed, mixed_in, _) = play(true);
    let differ = changed(&drawn, &mixed);
    println!(
        "{FRAMES} frames: every one drawn {:.1} s, {} not drawn and the last drawn {:.1} s; \
         {differ} of {} pixels differ in the last frame",
        drawn_in.as_secs_f64(),
        FRAMES - 1,
        mixed_in.as_secs_f64(),
        WIDTH * HEIGHT
    );
    assert_eq!(played_drawn.len(), played_mixed.len());
    assert!(
        played_drawn.contains_key(&walker),
        "the walker was posed by its graph: {played_drawn:?}"
    );
    for (id, a) in &played_drawn {
        assert_eq!(
            Some(a),
            played_mixed.get(id),
            "what the frames played differs"
        );
    }
    assert!(
        differ * 1000 <= (WIDTH * HEIGHT) as usize,
        "{differ} pixels of the last frame differ from the one after drawn frames"
    );
}

/// Pixels of the character's safety orange in the rows from `from` to `to` thousandths of
/// the picture's height, over its whole width.
fn orange_band(rgba: &[u8], from: usize, to: usize) -> usize {
    let (w, h) = (WIDTH as usize, HEIGHT as usize);
    let mut n = 0;
    for y in from * h / 1000..to * h / 1000 {
        for x in 0..w {
            let i = (y * w + x) * 4;
            let (r, g, b) = (
                i32::from(rgba[i]),
                i32::from(rgba[i + 1]),
                i32::from(rgba[i + 2]),
            );
            if r > 120 && r > g + 40 && g > b {
                n += 1;
            }
        }
    }
    n
}

/// The third person at rest, drawn once: the picture and the orange pixels of the character's
/// head in a band of rows about the middle, where the boom's camera looks (the eyes), at the
/// field of view the world's rule names, and the player's own `own` over it. `None`, with one
/// printed line, when there is no GPU adapter.
fn third_person_at(world_fov_deg: f64, own: Option<f64>, name: &str) -> Option<(Vec<u8>, usize)> {
    let (_one_at_a_time, device, queue) = gpu()?;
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
    world.view.fov_y_deg = world_fov_deg;
    let mut game = Game::open(
        world,
        &gamecraft::game::Start {
            fov: own,
            menu: false,
            ..gamecraft::game::Start::default()
        },
    )
    .unwrap();
    assert_eq!(game.view(), ViewMode::ThirdPerson);
    assert_eq!(game.fov_y_deg(), own.unwrap_or(world_fov_deg));
    let mut encoder = device.create_command_encoder(&Default::default());
    let problems = view.draw(&mut game, &surface, &mut encoder).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    queue.submit([encoder.finish()]);
    let rgba = read_back(&device, &queue, &texture);
    save(name, &rgba);
    let band = orange_band(&rgba, 470, 530);
    println!("{name}: {band} orange pixels in the band about the middle");
    Some((rgba, band))
}

#[test]
fn the_worlds_field_of_view_is_how_wide_the_window_sees() {
    // Without a GPU the helper printed its line and skipped; nothing to compare then.
    let Some((_, narrow)) = third_person_at(70.0, None, "window-fov-70.png") else {
        return;
    };
    // The same head, seen through 30 degrees: about `tan(35) / tan(15)` = 2.4 times as wide.
    let (_, tele) = third_person_at(30.0, None, "window-fov-30.png").unwrap();
    // And through 120: `tan(35) / tan(60)` = 0.58 times as wide.
    let (_, wide) = third_person_at(120.0, None, "window-fov-120.png").unwrap();
    println!("orange about the middle: 70 degrees {narrow}, 30 degrees {tele}, 120 {wide}");
    assert!(
        narrow >= 20,
        "the default shows the character's head: {narrow}"
    );
    assert!(
        tele > narrow * 2,
        "30 degrees: {tele} against {narrow} at 70"
    );
    assert!(
        wide >= 1 && wide * 2 < narrow,
        "120 degrees: {wide} against {narrow} at 70"
    );
    // The player's own field of view over a world's: the same picture as the world's own key,
    // pixel for pixel.
    let (worlds, _) = third_person_at(120.0, None, "window-fov-120.png").unwrap();
    let (own, _) = third_person_at(70.0, Some(120.0), "window-fov-own-120.png").unwrap();
    assert_eq!(
        own, worlds,
        "`--fov 120` over a world of 70 draws what a world of 120 draws"
    );
}

#[test]
fn a_lantern_carried_at_night_lights_the_way() {
    let Some((_one_at_a_time, device, queue)) = gpu() else {
        return;
    };
    let mut world = example_world();
    world.environment.time_of_day_h = 0.0;
    let scout = world
        .entities()
        .find(|e| e.character().is_some())
        .unwrap()
        .id;
    world
        .entity_mut(scout)
        .unwrap()
        .set_component(Component::Light(Light {
            color: [1.0, 0.8, 0.55],
            intensity_cd: 60.0,
            range_m: 10.0,
            on: true,
            ..Light::default()
        }));
    let texture = target(&device);
    let surface = texture.create_view(&Default::default());
    let mut view = GameView::new(
        device.clone(),
        queue.clone(),
        Quality::Medium,
        None,
        (WIDTH, HEIGHT),
    );
    let mut game = Game::new(world);
    game.key(Key::Forward, true);
    let frame = |game: &mut Game, view: &mut GameView| {
        let mut encoder = device.create_command_encoder(&Default::default());
        view.draw(game, &surface, &mut encoder).unwrap();
        queue.submit([encoder.finish()]);
    };
    for _ in 0..59 {
        game.frame(DT);
        view.advance(&mut game).unwrap();
    }
    game.frame(DT);
    frame(&mut game, &mut view);
    assert_eq!(
        view.rebuild_count(),
        1,
        "the lantern moves without a rebuild"
    );
    let night = read_back(&device, &queue, &texture);
    save("window-night.png", &night);
    // The lit ground round the character against the dark ground far off (the top of the
    // land, just under the horizon, at the left edge).
    let mean_in = |x0: usize, y0: usize, x1: usize, y1: usize| {
        let mut sum = 0.0;
        let mut n = 0.0;
        for y in y0..y1 {
            for x in x0..x1 {
                let i = (y * WIDTH as usize + x) * 4;
                sum += 0.2126 * f64::from(night[i])
                    + 0.7152 * f64::from(night[i + 1])
                    + 0.0722 * f64::from(night[i + 2]);
                n += 1.0;
            }
        }
        sum / n
    };
    let (w, h) = (WIDTH as usize, HEIGHT as usize);
    let near = mean_in(w / 3, 3 * h / 4, 2 * w / 3, h);
    let far = mean_in(0, h / 3, w / 8, h / 2);
    println!("night: near the lantern {near:.1}, far off {far:.1}");
    assert!(
        near > 2.0 * far + 10.0,
        "the lantern lights the ground round it"
    );
    // The flashlight button (L by default) switches the light the character carries, through
    // the window's own frame path: the simulation's word, handed to the renderer with the
    // lamps before the next picture. Off: the ground round the character is as dark as far
    // off; on again: lit as before.
    // `count` frames, the last of them drawn.
    let frames = |game: &mut Game, view: &mut GameView, count: usize| {
        for _ in 0..count.saturating_sub(1) {
            game.frame(DT);
            view.advance(game).unwrap();
        }
        game.frame(DT);
        frame(game, view);
    };
    // Pressed again before the frame after its release: still a new press.
    game.input(Input::KeyL, true);
    frames(&mut game, &mut view, 3);
    game.input(Input::KeyL, false);
    let (lamps, _) = game.lamps();
    assert_eq!(lamps.get(&scout), Some(&false), "switched off");
    let dark = read_back(&device, &queue, &texture);
    save("window-night-off.png", &dark);
    let mean_of = |rgba: &[u8], x0: usize, y0: usize, x1: usize, y1: usize| {
        let mut sum = 0.0;
        let mut n = 0.0;
        for y in y0..y1 {
            for x in x0..x1 {
                let i = (y * WIDTH as usize + x) * 4;
                sum += 0.2126 * f64::from(rgba[i])
                    + 0.7152 * f64::from(rgba[i + 1])
                    + 0.0722 * f64::from(rgba[i + 2]);
                n += 1.0;
            }
        }
        sum / n
    };
    let near_off = mean_of(&dark, w / 3, 3 * h / 4, 2 * w / 3, h);
    println!("night, the lamp switched off: near {near_off:.1}");
    assert!(
        near_off < far + 10.0,
        "the lantern is out: {near_off:.1} against {far:.1} far off"
    );
    game.input(Input::KeyL, true);
    frames(&mut game, &mut view, 3);
    game.input(Input::KeyL, false);
    // Back on: the document's word again, so the simulation keeps nothing of it.
    let (lamps, _) = game.lamps();
    let lamp_on = game
        .session_mut()
        .run("sim.state", &json!({"hash": false}))
        .unwrap()["characters"]
        .as_array()
        .and_then(|list| {
            list.iter()
                .find(|c| c["id"] == json!(scout.0))
                .map(|c| c["lamp_on"].clone())
        });
    println!("on again: lamps {lamps:?}, lamp_on {lamp_on:?}");
    // Back on: the document's word again, so the simulation keeps nothing of it.
    assert!(
        !lamps.contains_key(&scout) && lamp_on == Some(json!(true)),
        "on again: the document's word"
    );
    let lit = read_back(&device, &queue, &texture);
    save("window-night-on.png", &lit);
    let near_on = mean_of(&lit, w / 3, 3 * h / 4, 2 * w / 3, h);
    println!("night, the lamp switched on again: near {near_on:.1}");
    assert!(
        near_on > 2.0 * far + 10.0,
        "the lantern lights the ground round it again: {near_on:.1}"
    );
}

#[test]
fn firing_in_first_person_shows_a_crosshair_and_tracers() {
    let Some((_one_at_a_time, device, queue)) = gpu() else {
        return;
    };
    // The project, so the village's crates come from its pack as the window hands them over.
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/skirmish/project");
    let texture = target(&device);
    let surface = texture.create_view(&Default::default());
    let mut view = GameView::new(
        device.clone(),
        queue.clone(),
        Quality::Medium,
        None,
        (WIDTH, HEIGHT),
    );
    let mut game = Game::from_project(
        &path,
        &gamecraft::game::Start {
            menu: false,
            ..gamecraft::game::Start::default()
        },
    )
    .unwrap();
    game.key(Key::ToggleView, true);
    game.key(Key::ToggleView, false);
    assert_eq!(game.view(), ViewMode::FirstPerson);
    game.fire(true);
    let mut flying = 0;
    // Four frames, the last drawn: the crosshair and the tracers of the shot are in it.
    for k in 0..4 {
        game.frame(DT);
        let effects = game.effects();
        flying = flying.max(effects.tracers.len() + effects.own_tracers.len());
        view.provide_assets(game.take_assets());
        if k < 3 {
            let problems = view.advance(&mut game).unwrap();
            assert!(problems.is_empty(), "{problems:?}");
            continue;
        }
        let mut encoder = device.create_command_encoder(&Default::default());
        let problems = view.draw(&mut game, &surface, &mut encoder).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        queue.submit([encoder.finish()]);
    }
    assert!(flying >= 1, "the first shot is in the air");
    let picture = read_back(&device, &queue, &texture);
    save("window-fire.png", &picture);
    let (cx, cy) = (WIDTH as usize / 2, HEIGHT as usize / 2);
    for (dx, dy) in [(9, 0), (-9, 0), (0, 9), (0, -9)] {
        let (x, y) = ((cx as i64 + dx) as usize, (cy as i64 + dy) as usize);
        let i = (y * WIDTH as usize + x) * 4;
        let [r, g, b] = [picture[i], picture[i + 1], picture[i + 2]];
        assert!(
            r.min(g).min(b) >= 225,
            "an arm of the crosshair at ({dx}, {dy}) from the centre: {r} {g} {b}"
        );
    }
}

#[test]
fn live_window_draws_the_switched_slot_and_an_unmodelled_slot() {
    use gamecraft::game::Start;
    use gamecraft_world::{
        Character, EntityDraft, Launcher, Model, Terrain, TerrainSource, WeaponSlot, Weapons, World,
    };
    use std::collections::BTreeMap;

    let Some((_one_at_a_time, device, queue)) = gpu() else {
        return;
    };
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let body =
        std::fs::read(root.join("examples/skirmish/project/assets/models/crate.glb")).unwrap();
    let weapon = std::fs::read(root.join("examples/models/example-weapon.glb")).unwrap();
    let summary = gamecraft_project::inspect(&weapon, &|_: &str| None).unwrap();
    let mut world = World::new("slots", 1);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world.set_model_sockets(BTreeMap::from([("weapon.glb".into(), summary.sockets)]));
    world.set_model_holds(BTreeMap::from([("weapon.glb".into(), summary.held)]));
    world
        .add_entity(EntityDraft {
            name: "Carrier".into(),
            components: vec![
                Component::Character(Character::default()),
                Component::Model(Model::of("box.glb")),
                Component::Weapons(Weapons {
                    active: 0,
                    slots: vec![
                        WeaponSlot {
                            name: "model".into(),
                            launcher: Launcher::default(),
                            model: Some("weapon.glb".into()),
                            held_socket: None,
                            stowed_socket: None,
                            attachments: Vec::new(),
                            switch_s: 0.8,
                        },
                        WeaponSlot {
                            name: "empty".into(),
                            launcher: Launcher::default(),
                            model: None,
                            held_socket: None,
                            stowed_socket: None,
                            attachments: Vec::new(),
                            switch_s: 0.8,
                        },
                    ],
                }),
            ],
            ..Default::default()
        })
        .unwrap();
    let mut game = Game::open(
        world,
        &Start {
            view: Some(ViewMode::FirstPerson),
            menu: false,
            ..Default::default()
        },
    )
    .unwrap();
    let texture = target(&device);
    let surface = texture.create_view(&Default::default());
    let mut view = GameView::new(
        device.clone(),
        queue.clone(),
        Quality::Medium,
        None,
        (WIDTH, HEIGHT),
    );
    view.provide_assets(vec![
        ("box.glb".into(), body),
        ("weapon.glb".into(), weapon),
    ]);
    let draw = |game: &mut Game, view: &mut GameView| {
        let mut encoder = device.create_command_encoder(&Default::default());
        let problems = view.draw(game, &surface, &mut encoder).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        queue.submit([encoder.finish()]);
        read_back(&device, &queue, &texture)
    };
    let before = draw(&mut game, &mut view);
    game.session_mut()
        .run("sim.input", &json!({"entity": "Carrier", "weapon": "next"}))
        .unwrap();
    game.session_mut()
        .run("sim.step", &json!({"ticks": 13}))
        .unwrap();
    let during = draw(&mut game, &mut view);
    game.session_mut()
        .run("sim.step", &json!({"ticks": 48}))
        .unwrap();
    let after = draw(&mut game, &mut view);
    let lowering = changed(&before, &during);
    let removed = changed(&before, &after);
    println!("window switch: lowered {lowering} pixels, unmodelled {removed} pixels");
    assert!(lowering > 50);
    assert!(removed > 50);
}

/// Pixels of two pictures of one size that differ by more than 8 on a channel.
fn changed(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len());
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .filter(|(p, q)| (0..3).any(|c| p[c].abs_diff(q[c]) > 8))
        .count()
}

/// The aim button held past a click focuses the first-person view, through the window's own
/// frame path: from the hip the field of view eases from 70 to 46.9 degrees (the default
/// `focus_zoom`; the character carries nothing) and the picture with it, and it comes back
/// when the button is let go; the simulation never hears the aim. A click of the same button
/// toggles the aim without focusing: the view narrows by the aim's share alone, to 61.6
/// degrees. Writes `out/window-first-hip.png` (before), `out/window-first-focus.png` (after)
/// and `out/window-first-aim.png`.
#[test]
fn holding_the_aim_button_focuses_the_first_person_view() {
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
    let mut game = Game::new(example_world());
    game.key(Key::ToggleView, true);
    game.key(Key::ToggleView, false);
    assert_eq!(game.view(), ViewMode::FirstPerson);
    let draw = |game: &mut Game, view: &mut GameView| {
        let mut encoder = device.create_command_encoder(&Default::default());
        let problems = view.draw(game, &surface, &mut encoder).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        queue.submit([encoder.finish()]);
    };
    // `count` frames, the last of them drawn.
    let frames = |game: &mut Game, view: &mut GameView, count: usize| {
        for _ in 0..count.saturating_sub(1) {
            game.frame(DT);
            let problems = view.advance(game).unwrap();
            assert!(problems.is_empty(), "{problems:?}");
        }
        game.frame(DT);
        draw(game, view);
    };
    let aiming = |game: &mut Game| {
        game.session_mut().run("sim.state", &json!({})).unwrap()["inputs"][0]["aiming"]
            == json!(true)
    };
    let aspect = f64::from(WIDTH) / f64::from(HEIGHT);
    let fov = |game: &Game| game.camera(aspect).fov_y_deg;
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6;

    frames(&mut game, &mut view, 10);
    assert!(near(fov(&game), 70.0), "{}", fov(&game));
    let before = read_back(&device, &queue, &texture);
    save("window-first-hip.png", &before);
    // Held for half a second: the hold begins at 200 ms and the ease takes 200 ms.
    game.aim(true);
    frames(&mut game, &mut view, 30);
    assert!(game.focusing(), "held past the click's time");
    assert!(!aiming(&mut game), "a hold never toggles the aim");
    assert!(near(game.focus(), 1.0), "{}", game.focus());
    let focused = fov(&game);
    println!("focused: {focused} degrees");
    assert!(near(focused, 70.0 * 0.67), "{focused}");
    let after = read_back(&device, &queue, &texture);
    save("window-first-focus.png", &after);
    let different = changed(&before, &after);
    println!("focus: {different} of {} pixels differ", WIDTH * HEIGHT);
    assert!(
        different > (WIDTH * HEIGHT / 10) as usize,
        "the picture is not the same with a narrower view: {different}"
    );
    // Let go: back over the same time.
    game.aim(false);
    frames(&mut game, &mut view, 30);
    assert!(!game.focusing());
    assert!(near(fov(&game), 70.0), "{}", fov(&game));
    assert!(!aiming(&mut game), "the release of a hold is no click");
    // A click toggles the aim: the weapon's share of the view (the character carries nothing,
    // but the view narrows as it does), and no focus.
    game.aim(true);
    game.aim(false);
    frames(&mut game, &mut view, 30);
    assert!(aiming(&mut game), "a click toggles the aim on its release");
    assert!(!game.focusing(), "a click is no hold");
    let aimed = fov(&game);
    assert!(near(aimed, 70.0 * 0.88), "{aimed}");
    let plate = read_back(&device, &queue, &texture);
    save("window-first-aim.png", &plate);
    assert!(changed(&before, &plate) > (WIDTH * HEIGHT / 20) as usize);
}

/// The offscreen window for the control, asked only what its latest frame played: it takes no
/// picture.
struct Played<'a>(&'a GameView);

impl Window for Played<'_> {
    fn picture(&mut self, _game: &mut Game) -> Result<gamecraft_automation::Rendered, String> {
        Err("the offscreen stand-in takes no picture".to_string())
    }

    fn played(&self) -> BTreeMap<EntityId, LocomotionReport> {
        self.0.played()
    }
}

/// The pictures as the command line poses them (`apps/gamecraft-cli/src/gpu.rs`), with only
/// what a body's locomotion reads: the scene, the bodies of the request with how fast each
/// facing turned since the picture before, and the clock run to the request's time with the
/// bodies posed as a picture poses them (`WorldRenderer::advance`): nothing is drawn. Not the
/// ground under the feet: it moves a foot, never a clock. Until 2026-12-07 a picture of
/// 64 x 64 was drawn for the clock alone at every step, sixty in the test below, and on a
/// software adapter the smallest picture costs what the largest does (its fixed passes): more
/// than every live frame of this file together. One renderer, which the host it is attached
/// to poses and which the test asks what it played.
#[derive(Clone)]
struct SharedPictures(Rc<RefCell<Pictured>>);

struct Pictured {
    renderer: WorldRenderer,
    /// The `view_revision` the scene was last synced to.
    synced: Option<u64>,
}

/// The side of the pictures the stand-in takes; a picture is 16 pixels at the least.
const PICTURE_PX: u32 = 64;

impl SharedPictures {
    fn new(device: wgpu::Device, queue: wgpu::Queue, asset: &str, bytes: &[u8]) -> SharedPictures {
        let mut renderer = WorldRenderer::new(device, queue);
        renderer.set_quality(Quality::Low);
        renderer.provide_asset(asset, bytes.to_vec());
        SharedPictures(Rc::new(RefCell::new(Pictured {
            renderer,
            synced: None,
        })))
    }

    /// What the pictures played for a character: `graph.state`'s JSON, as a host without a
    /// window answers it from them (`Pictures::locomotion_state`).
    fn locomotion_state(&self, entity: EntityId) -> Value {
        self.0
            .borrow()
            .renderer
            .locomotion_of(entity)
            .map(|report| report.to_json(entity))
            .expect("the pictures posed the character")
    }
}

impl Pictures for SharedPictures {
    fn render(
        &mut self,
        world: &World,
        heights: Option<&HeightField>,
        view_revision: u64,
        request: &RenderRequest,
    ) -> Result<Rendered, String> {
        // The camera of a `view.render` that gives none in this world: the whole world framed.
        if !matches!(request.camera, gamecraft_automation::CameraRequest::Framing) {
            return Err("the stand-in pictures frame the whole world only".to_string());
        }
        let aspect = f64::from(request.width) / f64::from(request.height);
        let camera = Camera::framing(world, heights, aspect);
        let mut p = self.0.borrow_mut();
        let motions: BTreeMap<EntityId, BodyMotion> = request
            .bodies
            .iter()
            .filter_map(|(id, state)| {
                let e = world.entity(*id)?;
                Some((
                    *id,
                    BodyMotion {
                        upright: state.upright as f32,
                        lean: state.lean as f32,
                        head_yaw_deg: state.head_yaw_deg as f32,
                        head_pitch_deg: state.head_pitch_deg as f32,
                        reach_m: state.reach_m as f32,
                        velocity: state.velocity_mps,
                        // From the ticks handed over below.
                        turn_rate_deg: 0.0,
                        grounded: state.grounded,
                        run: state.run,
                        aiming: state.aiming,
                        swimming: state.swimming,
                        under_water: state.under_water,
                        seat: gamecraft_render::seated::Seat::None,
                        life: gamecraft_render::downpose::Life::of(
                            state.down_alive,
                            e.is_down(),
                            state.up_since_tick,
                        ),
                        carry: state.carry,
                        drag: state.drag,
                        dragged: state.dragged,
                        dragged_normal: state.dragged_normal,
                        place: state.place,
                        fall: state.fall.as_ref().map(|fallen| {
                            gamecraft_render::collapse_pose::Fall::of(fallen, e.rotation_y_deg)
                        }),
                    },
                ))
            })
            .collect();
        p.renderer.set_bodies(motions);
        p.renderer
            .set_gaits(Some((request.tick as f64 * DT, request.gaits.clone())));
        if p.synced != Some(view_revision) {
            p.renderer.sync(world, heights);
            p.synced = Some(view_revision);
        }
        // The clock of a picture at this instant, run as the command line's pictures run it
        // for `attachment.posed`: the bodies, their hands and what they hold are where the
        // picture would show them, and nothing is drawn.
        p.renderer
            .advance(camera, request.time_s)
            .map_err(|e| e.to_string())?;
        let black = vec![0u8; (PICTURE_PX * PICTURE_PX * 4) as usize];
        Ok(Rendered {
            png: encode_png(&black, PICTURE_PX, PICTURE_PX).map_err(|e| e.to_string())?,
            info: json!({"renderer": "stand-in, posed without a picture"}),
        })
    }

    fn locomotion_state(&mut self, entity: EntityId) -> Option<Value> {
        self.0
            .borrow()
            .renderer
            .locomotion_of(entity)
            .map(|report| report.to_json(entity))
    }
}

/// The state playing now: the last layer of a `graph.state` answer.
fn now_playing(state: &Value) -> &Value {
    state["layers"].as_array().unwrap().last().unwrap()
}

/// The tolerance of the graph tests (`crates/gamecraft-render/tests/graphs.rs`).
fn near(a: &Value, b: &Value, what: &str) {
    let (a, b) = (a.as_f64().unwrap(), b.as_f64().unwrap());
    assert!((a - b).abs() < 1e-5, "{what}: {a} against {b}");
}

/// What the window's frame played and what the pictures played agree: the machine, the layers
/// in order with their ids, names, clips, shares and clocks, the parameters, the rate, the
/// fading and the problems.
fn agree(frame: &Value, pictures: &Value) {
    assert_eq!(
        frame["machine"], pictures["machine"],
        "{frame:#?}\n{pictures:#?}"
    );
    let (a, b) = (
        frame["layers"].as_array().unwrap(),
        pictures["layers"].as_array().unwrap(),
    );
    assert_eq!(a.len(), b.len(), "{frame:#?}\n{pictures:#?}");
    for (a, b) in a.iter().zip(b) {
        assert_eq!(a["id"], b["id"], "{frame:#?}\n{pictures:#?}");
        assert_eq!(a["name"], b["name"], "{frame:#?}\n{pictures:#?}");
        assert_eq!(a["clip"], b["clip"], "{frame:#?}\n{pictures:#?}");
        near(&a["share"], &b["share"], "share");
        near(&a["time_s"], &b["time_s"], "time_s");
        near(&a["since_s"], &b["since_s"], "since_s");
    }
    let (pa, pb) = (
        frame["parameters"].as_object().unwrap(),
        pictures["parameters"].as_object().unwrap(),
    );
    assert_eq!(pa.len(), pb.len(), "{frame:#?}\n{pictures:#?}");
    for (name, a) in pa {
        match (a.as_f64(), pb[name].as_f64()) {
            (Some(_), Some(_)) => near(a, &pb[name], name),
            _ => assert_eq!(a, &pb[name], "`{name}`: {frame:#?}\n{pictures:#?}"),
        }
    }
    near(&frame["rate"], &pictures["rate"], "rate");
    match (frame["fading"].as_f64(), pictures["fading"].as_f64()) {
        (Some(_), Some(_)) => near(&frame["fading"], &pictures["fading"], "fading"),
        _ => assert_eq!(
            frame["fading"], pictures["fading"],
            "{frame:#?}\n{pictures:#?}"
        ),
    }
    assert_eq!(
        frame["problems"], pictures["problems"],
        "{frame:#?}\n{pictures:#?}"
    );
}

/// The host's pictures posed at the window's clock, as `view.render` poses them without a
/// camera (the stand-in draws nothing); the reply says it went well.
fn picture(game: &mut Game, id: u64) -> Value {
    let time_s = game.time_s();
    let reply = game
        .control(
            &json!({
                "id": id, "method": "engine.execute",
                "params": {"command": "view.render",
                           "params": {"width": PICTURE_PX, "height": PICTURE_PX, "time_s": time_s}}
            })
            .to_string(),
        )
        .unwrap();
    let reply: Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(reply["ok"], true, "{reply}");
    reply
}

/// `graph.state` is answered from the window's own frames: a character in the mannequin walks,
/// the frame path poses it, and a control line that runs the command gets what the latest frame
/// played, as the renderer has it. Before a frame it says why it cannot. Walking on, the state
/// is the walk with a share and a clock that advances, and it is what the host's pictures
/// answer for the same world and time (`Pictures::locomotion_state`); where the window drew on
/// and the pictures did not, the frame says and the pictures' stale answer does not.
#[test]
fn graph_state_is_answered_from_the_window_s_own_frame() {
    let Some((_one_at_a_time, device, queue)) = gpu() else {
        return;
    };
    let texture = target(&device);
    let surface = texture.create_view(&Default::default());
    let mut view = GameView::new(
        device.clone(),
        queue.clone(),
        Quality::Low,
        None,
        (WIDTH, HEIGHT),
    );
    let mut world = World::new("graph", 1);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    let walker = world
        .add_entity(EntityDraft {
            name: "Walker".into(),
            components: vec![
                Component::Character(Character::default()),
                Component::Model(Model::of(BODY_ASSET)),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut game = Game::new(world);
    game.provide_assets(vec![(BODY_ASSET.to_string(), BODY.to_vec())]);
    // As the app does before a frame: the model files that arrived go to the view first.
    view.provide_assets(game.take_assets());
    let frame = LatestFrame::new();
    game.set_frame(Box::new(frame.clone()));
    // The host draws pictures too, as a host with both would: the frame is asked first.
    let pictures = SharedPictures::new(device.clone(), queue.clone(), BODY_ASSET, BODY);
    game.host_mut().set_pictures(Box::new(pictures.clone()));
    let (send, lines) = channel::<Result<String, String>>();
    let mut control = Control::new(frame).with_stdin(lines);

    // One line over stdin's channel, answered as the window answers it between two frames.
    fn ask(
        control: &mut Control,
        game: &mut Game,
        window: &mut dyn Window,
        send: &Sender<Result<String, String>>,
        id: u64,
    ) -> Value {
        send.send(Ok(json!({
            "id": id, "method": "engine.execute",
            "params": {"command": "graph.state", "params": {"entity": "Walker"}}
        })
        .to_string()))
            .unwrap();
        let mut out = Vec::new();
        control.serve(game, window, &mut out);
        let out = String::from_utf8(out).unwrap();
        let mut lines = out.lines();
        let reply = lines.next().expect("one line in, one reply out");
        assert_eq!(lines.next(), None, "{out}");
        serde_json::from_str(reply).unwrap()
    }

    // Frames of the window, each a tick's time on; with `a_picture`, the host's pictures
    // posed at the same clock after each (a `view.render` to the stand-in, which draws
    // nothing), as the pictures pose the same world and time.
    let frames = |game: &mut Game, view: &mut GameView, count: u32, a_picture: bool| {
        for _ in 0..count {
            game.frame(DT);
            let mut encoder = device.create_command_encoder(&Default::default());
            let problems = view.draw(game, &surface, &mut encoder).unwrap();
            assert!(problems.is_empty(), "{problems:?}");
            queue.submit([encoder.finish()]);
            if a_picture {
                picture(game, 0);
            }
        }
    };

    // Before any frame the window played nothing, and the command says so.
    let none = ask(&mut control, &mut game, &mut Played(&view), &send, 1);
    assert_eq!(none["ok"], false, "{none}");
    assert!(
        none["error"]
            .as_str()
            .unwrap()
            .contains("the window's latest frame has not posed `Walker`"),
        "{none}"
    );

    game.key(Key::Forward, true);
    frames(&mut game, &mut view, 30, true);
    let walking = ask(&mut control, &mut game, &mut Played(&view), &send, 2);
    assert_eq!(walking["ok"], true, "{walking}");
    let state = &walking["result"];
    assert_eq!(state["entity"], walker.0, "{state}");
    assert_eq!(state["machine"], "locomotion", "{state}");
    let now = now_playing(state);
    assert_eq!(now["id"], "walk", "walking with W held: {state:#?}");
    assert_eq!(
        now["name"],
        format!("stand {}", now["id"].as_str().unwrap()),
        "a built-in state is said by its band and its id"
    );
    assert!(now["clip"].is_string(), "{now}");
    assert!(
        now["share"].as_f64().unwrap() > 0.0,
        "the walk has a share of the picture: {state:#?}"
    );
    assert!(
        state["parameters"]["speed_mps"].as_f64().unwrap() > 0.5,
        "{state}"
    );
    println!("walking: {state}");

    // Five frames on: the walk still, its clip's clock further.
    frames(&mut game, &mut view, 5, true);
    let further = ask(&mut control, &mut game, &mut Played(&view), &send, 3);
    assert_eq!(further["ok"], true, "{further}");
    let gone = &further["result"];
    let gone_now = now_playing(gone);
    assert_eq!(gone_now["id"], "walk", "{gone:#?}");
    assert!(
        gone_now["time_s"].as_f64().unwrap() > now["time_s"].as_f64().unwrap(),
        "the walk's clock runs on: {gone_now:#?}"
    );
    // Twenty-five frames on: the walk still, and its clock since it was entered advanced by
    // the thirty frames; the clip's own clock loops with the clip (the mannequin's walk is
    // under a second), so it is back near its start.
    frames(&mut game, &mut view, 25, true);
    let further = ask(&mut control, &mut game, &mut Played(&view), &send, 4);
    assert_eq!(further["ok"], true, "{further}");
    let gone = &further["result"];
    let gone_now = now_playing(gone);
    assert_eq!(gone_now["id"], "walk", "{gone:#?}");
    let by = gone_now["since_s"].as_f64().unwrap() - now["since_s"].as_f64().unwrap();
    assert!(
        (by - f64::from(30) * DT).abs() < 1e-6,
        "the walk's clock advanced by thirty frames: {by}"
    );
    assert!(
        gone_now["time_s"].as_f64().unwrap() < gone_now["since_s"].as_f64().unwrap(),
        "the clip loops: {gone_now:#?}"
    );
    // What the pictures answer for the same world and time: the same, within the graph tests'
    // tolerance.
    let said = pictures.locomotion_state(walker);
    println!("pictures: {said}");
    agree(gone, &said);

    // The window draws on and the pictures do not: the frame says the idle, the pictures'
    // last picture still the walk. The host answers from the frame.
    game.key(Key::Forward, false);
    frames(&mut game, &mut view, 150, false);
    let standing = ask(&mut control, &mut game, &mut Played(&view), &send, 5);
    assert_eq!(standing["ok"], true, "{standing}");
    let state = &standing["result"];
    assert_eq!(now_playing(state)["id"], "idle", "{state:#?}");
    assert_eq!(
        now_playing(&pictures.locomotion_state(walker))["id"],
        "walk",
        "no picture was taken since the walk"
    );
    println!("standing: {state}");
    drop(send);
    assert_eq!(
        control.serve(&mut game, &mut Played(&view), &mut Vec::new()),
        0
    );
}

/// The page's streamer, started with a memory budget and placed nowhere, stands where the
/// first frame's camera does before the scene is built: the first sync builds the cells round
/// it and not the whole world, the report says where it stands and what those cells hold, and
/// the frames after keep it where the camera goes. With a budget of one byte only the view's
/// own cell is resident, whatever it holds (`docs/design/streaming.md`, *The browser*).
#[test]
fn a_streamer_nobody_placed_stands_at_the_first_frame_s_camera() {
    let Some((_one_at_a_time, device, queue)) = gpu() else {
        return;
    };
    let texture = target(&device);
    let surface = texture.create_view(&Default::default());
    let mut view = GameView::new(
        device.clone(),
        queue.clone(),
        Quality::Low,
        None,
        (WIDTH, HEIGHT),
    );
    view.stream_within_memory(1).unwrap();
    let before = view.streaming_report().unwrap();
    assert_eq!(before.point, None, "placed nowhere yet");
    assert_eq!(
        before.resident.len(),
        0,
        "before the first view nothing is placed"
    );
    // The example valley is one cell wide: a valley of 2 km has cells beyond the first
    // frame's, 256 chunks of ground where the own cell touches a few.
    let mut world = example_world();
    world
        .terrain
        .as_mut()
        .expect("the example valley has a terrain")
        .size_m = 2_048.0;
    let mut game = Game::new(world);
    let eye = game.camera(f64::from(WIDTH) / f64::from(HEIGHT)).position;
    let own = gamecraft_project::Cell::of(eye[0], eye[2], before.settings.cell_m);

    let draw = |game: &mut Game, view: &mut GameView| {
        let mut encoder = device.create_command_encoder(&Default::default());
        let problems = view.draw(game, &surface, &mut encoder).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
        queue.submit([encoder.finish()]);
    };
    draw(&mut game, &mut view);
    let report = view.streaming_report().unwrap();
    assert_eq!(
        report.point,
        Some(eye),
        "the first frame's camera placed it"
    );
    assert_eq!(
        report.resident,
        vec![own],
        "the view's own cell, whatever it holds"
    );
    assert!(report.resident_bytes > 1, "over the budget of one byte");
    assert_eq!(
        report.radius_m, before.settings.cell_m,
        "one cell is in force"
    );
    assert!(!report.memory.as_ref().unwrap().fits);
    assert!(
        report.pending.len() > 1,
        "the cells within one cell wait: {:?}",
        report.pending
    );
    assert!(
        report.memory.as_ref().unwrap().known_cells >= 1,
        "the cell built was told what it holds"
    );
    // The first sync built the own cell only: not a chunk of the ground beyond it. A 2 km
    // field is 16 by 16 chunks of 128 m; the own cell of 512 m touches at most 5 by 5.
    let chunks = view.terrain_chunk_uploads();
    println!(
        "the first frame built {} terrain chunks for the own cell, {} bytes on the GPU",
        chunks, report.resident_bytes
    );
    assert!((1..=30).contains(&chunks), "{chunks} chunks");
    assert_eq!(
        view.pipeline_families(),
        1,
        "at the lowest quality too the pipelines are made once"
    );

    // Frames of a walk keep the streamer where the camera goes.
    game.key(Key::Forward, true);
    for _ in 0..12 {
        game.frame(DT);
        let problems = view.advance(&mut game).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
    }
    let after = view.streaming_report().unwrap();
    assert_ne!(after.point, Some(eye), "the streamer followed the camera");
    assert_eq!(
        after.resident,
        vec![gamecraft_project::Cell::of(
            after.point.unwrap()[0],
            after.point.unwrap()[2],
            after.settings.cell_m
        )]
    );
    assert!(
        after.resident_bytes
            <= 1_u64.saturating_add(after.memory.as_ref().unwrap().largest_cell_bytes)
    );
}

/// Copies a folder, recursively.
fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_dir(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

/// Reading off the frame (`docs/design/streaming.md`): a window whose frames take the files
/// the reader's threads read, and the models they read ahead, draws in the end what a window
/// that waits for every file and reads every model on its frames draws, pixel for pixel;
/// its frames read no file, and its builds read no model. A fence comes into the world on
/// the way. Writes `out/window-read-ahead.png`.
#[test]
fn frames_that_take_what_the_reader_read_draw_as_frames_that_read_themselves() {
    let Some((_one_at_a_time, device, queue)) = gpu() else {
        return;
    };
    let tmp = std::env::temp_dir().join(format!("gamecraft-read-ahead-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let demo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/assets-demo");
    copy_dir(&demo, &tmp.join("demo"));
    let mut world = World::new("Yard", 3);
    world.terrain = Some(Terrain {
        size_m: 64.0,
        cell_m: 1.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world
        .add_entity(EntityDraft {
            name: "Box".into(),
            components: vec![Component::Model(Model::of("models/crate.glb"))],
            ..EntityDraft::default()
        })
        .unwrap();
    world
        .add_entity(EntityDraft {
            name: "Walker".into(),
            position: [0.0, 0.0, 6.0],
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    let file = tmp.join("demo/yard.gamecraft");
    std::fs::write(&file, world.to_json().unwrap()).unwrap();
    let fence = json!({"id": 1, "method": "engine.execute", "params": {
        "command": "entity.add",
        "params": {"name": "Fence", "position": [3, 0, 0],
                   "components": [{"type": "model", "asset": "models/fence.glb"}]}}})
    .to_string();
    const FRAMES: usize = 24;
    // `threaded`: the frames poll and take the models read ahead; else every frame waits for
    // the files and the builds read the models, as a window did before.
    let play = |threaded: bool| {
        let texture = target(&device);
        let surface = texture.create_view(&Default::default());
        let mut view = GameView::new(
            device.clone(),
            queue.clone(),
            Quality::Medium,
            None,
            (WIDTH, HEIGHT),
        );
        let start = gamecraft::game::Start {
            menu: false,
            ..Default::default()
        };
        let mut game = Game::from_world_file(&file, None, &start).unwrap();
        for k in 0..FRAMES {
            if k == FRAMES / 2 {
                let reply: Value = serde_json::from_str(&game.control(&fence).unwrap()).unwrap();
                assert_eq!(reply["ok"], json!(true), "{reply}");
            }
            game.frame(DT);
            if threaded && k + 1 < FRAMES {
                view.provide_assets(game.poll_assets());
                view.provide_models_ahead(game.take_models_ahead());
            } else if threaded {
                // The last frame is compared: it waits, as a picture on demand does.
                view.provide_assets(game.take_assets());
                view.provide_models_ahead(game.take_models_ahead());
            } else {
                view.provide_assets(game.take_assets());
                let _ = game.take_models_ahead();
            }
            let mut encoder = device.create_command_encoder(&Default::default());
            let _ = view.draw(&mut game, &surface, &mut encoder).unwrap();
            queue.submit([encoder.finish()]);
        }
        assert_eq!(game.frames_that_read_files(), 0, "no frame read a file");
        assert_eq!(game.assets_on_their_way(), 0);
        (read_back(&device, &queue, &texture), view.model_reads())
    };
    let (waited, reads_waited) = play(false);
    let (threaded, reads_threaded) = play(true);
    save("window-read-ahead.png", &threaded);
    assert!(waited == threaded, "the same picture, byte for byte");
    println!(
        "model reads (taken from a read ahead, made by a build): waiting {reads_waited:?}, \
         threaded {reads_threaded:?}"
    );
    assert_eq!(reads_waited.0, 0);
    assert!(
        reads_waited.1 >= 4,
        "the crate and the fence: {reads_waited:?}"
    );
    assert_eq!(reads_threaded.1, 0, "no build read a model");
    assert_eq!(reads_threaded.0, reads_waited.1);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Runs `game` for `count` frames and gives the last one drawn.
fn last_of(
    game: &mut Game,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    count: usize,
    name: &str,
) -> Vec<u8> {
    last_of_with(game, device, queue, count, name, &[])
}

/// [`last_of`] with the files `assets` handed to the view first.
fn last_of_with(
    game: &mut Game,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    count: usize,
    name: &str,
    assets: &[(String, Vec<u8>)],
) -> Vec<u8> {
    let texture = target(device);
    let surface = texture.create_view(&Default::default());
    let mut view = GameView::new(
        device.clone(),
        queue.clone(),
        Quality::Medium,
        None,
        (WIDTH, HEIGHT),
    );
    view.provide_assets(assets.to_vec());
    for _ in 1..count {
        game.frame(DT);
        view.advance(game).unwrap();
    }
    game.frame(DT);
    let mut encoder = device.create_command_encoder(&Default::default());
    view.draw(game, &surface, &mut encoder).unwrap();
    queue.submit([encoder.finish()]);
    let picture = read_back(device, queue, &texture);
    save(name, &picture);
    picture
}

/// What the window draws while a round strikes its player from 100 m: the land and the sky, and
/// no ball of the hit before the eye.
#[test]
fn the_view_is_free_while_the_player_is_struck() {
    let Some((_one_at_a_time, device, queue)) = gpu() else {
        return;
    };
    let mut session = gamecraft_engine::Session::new(World::new("fire", 9));
    let mut run = |command: &str, params: Value| session.run(command, &params).unwrap();
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 512, "cell_m": 4}),
    );
    run(
        "entity.add",
        json!({"name": "Player", "at": [0, 0], "components": [
            {"type": "character"}, {"type": "health", "max": 1000000, "current": 1000000}]}),
    );
    run(
        "entity.add",
        json!({"name": "Shooter", "at": [0, -100], "components": [
            {"type": "character"},
            {"type": "launcher", "muzzle_velocity_mps": 800, "dispersion_mrad": 0}]}),
    );
    let start = gamecraft::game::Start {
        menu: false,
        view: Some(ViewMode::FirstPerson),
        ..Default::default()
    };
    let mut game = Game::open(session.current_world().clone(), &start).unwrap();
    game.frame(DT);
    let calm = last_of(&mut game, &device, &queue, 2, "window-struck-before.png");
    let fire = json!({"entity": "Shooter", "face": [0, 0], "pitch_deg": -0.1, "fire": true});
    game.session_mut().run("sim.input", &fire).unwrap();
    let health = |game: &Game| {
        let world = game.session().current_world();
        world
            .entities()
            .find_map(|e| e.health())
            .map_or(0.0, |h| h.current)
    };
    let mut frames = 0;
    while health(&game) >= 1_000_000.0 && frames < 60 {
        game.frame(DT);
        frames += 1;
    }
    println!("struck after {frames} frames");
    assert!(frames < 60, "the player is struck");
    let struck = last_of(&mut game, &device, &queue, 4, "window-struck.png");
    // The middle of the picture, without the crosshair: an orange ball differs from the land
    // and the sky by far more than a red edge does.
    let (w, h) = (WIDTH as usize, HEIGHT as usize);
    let (mut other, mut all) = (0, 0);
    for y in h / 4..3 * h / 4 {
        for x in w / 4..3 * w / 4 {
            let i = (y * w + x) * 4;
            all += 1;
            other += usize::from((0..3).any(|k| struck[i + k].abs_diff(calm[i + k]) > 60));
        }
    }
    println!("{other} of {all} pixels of the middle differ from the calm picture");
    assert!(other * 50 < all, "{other} of {all}");
}

/// How many pixels are the orange of the ball a hit used to be drawn as.
fn ball(picture: &[u8]) -> usize {
    picture
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| {
            p[0] > 150
                && p[1] > p[2]
                && p[0].saturating_sub(p[1]) > 35
                && p[0].saturating_sub(p[2]) > 70
        })
        .count()
}

/// A round that strikes a man 4 m ahead shows the engine's small dark burst at the hit, and no
/// glowing ball. Writes `out/window-man-before.png` and `out/window-man-hit.png`.
#[test]
fn a_hit_on_a_man_is_a_dark_burst_and_no_ball() {
    let Some((_one_at_a_time, device, queue)) = gpu() else {
        return;
    };
    let mut session = gamecraft_engine::Session::new(World::new("range", 9));
    let mut run = |command: &str, params: Value| session.run(command, &params).unwrap();
    run(
        "terrain.set",
        json!({"kind": "flat", "size_m": 512, "cell_m": 4}),
    );
    run(
        "entity.add",
        json!({"name": "Player", "at": [0, 0], "components": [{"type": "character"}]}),
    );
    run(
        "entity.add",
        json!({"name": "Man", "at": [0, -4], "rotation_y_deg": 180, "components": [
            {"type": "character"}, {"type": "model", "asset": BODY_ASSET},
            {"type": "health", "max": 1000000, "current": 1000000}]}),
    );
    // From behind the player and to its right, past its shoulder.
    run(
        "entity.add",
        json!({"name": "Shooter", "at": [30, 40], "components": [
            {"type": "character"},
            {"type": "launcher", "muzzle_velocity_mps": 800, "dispersion_mrad": 0}]}),
    );
    let start = gamecraft::game::Start {
        menu: false,
        view: Some(ViewMode::FirstPerson),
        ..Default::default()
    };
    let mut game = Game::open(session.current_world().clone(), &start).unwrap();
    game.provide_assets(vec![(BODY_ASSET.to_string(), BODY.to_vec())]);
    let assets = game.take_assets();
    game.frame(DT);
    let before = last_of_with(
        &mut game,
        &device,
        &queue,
        3,
        "window-man-before.png",
        &assets,
    );
    let fire = json!({"entity": "Shooter", "face_entity": "Man", "pitch_deg": -0.35, "fire": true});
    game.session_mut().run("sim.input", &fire).unwrap();
    let struck = |game: &Game| {
        let world = game.session().current_world();
        world
            .entities()
            .find(|e| e.name == "Man")
            .and_then(|e| e.health())
            .is_some_and(|h| h.current < 1_000_000.0)
    };
    let mut waited = 0;
    while !struck(&game) && waited < 60 {
        game.frame(DT);
        waited += 1;
    }
    assert!(waited < 60, "the man is struck");
    let after = last_of_with(&mut game, &device, &queue, 8, "window-man-hit.png", &assets);
    let (was, is, differ) = (ball(&before), ball(&after), changed(&before, &after));
    println!("struck after {waited} frames: orange {was} then {is}; {differ} pixels differ");
    assert!(is <= was + 20, "no ball: {is} orange pixels");
    assert!(differ > 30, "the hit shows: {differ}");
}

/// The view of a driver whose seat names its eye and keeps its weapon quiet: from the seat, as
/// `entity.get` says, with nothing in the hands. The same frame with and without the weapon in
/// the document is the same picture. Writes `out/window-driver.png`.
#[test]
fn a_driver_sees_from_the_seat_with_empty_hands() {
    let Some((_one_at_a_time, device, queue)) = gpu() else {
        return;
    };
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let weapon = std::fs::read(root.join("examples/models/example-weapon.glb")).unwrap();
    let summary = gamecraft_project::inspect(&weapon, &|_: &str| None).unwrap();
    let body = gamecraft_project::inspect(BODY, &|_: &str| None).unwrap();
    let assets = vec![
        (BODY_ASSET.to_string(), BODY.to_vec()),
        ("weapon.glb".to_string(), weapon),
    ];
    // The weapon in a slot of its own, or mounted on the body beside a plain launcher.
    let armed = [
        vec![
            json!({"type": "model", "asset": BODY_ASSET}),
            json!({"type": "weapons", "slots": [
                {"name": "rifle", "launcher": {}, "model": "weapon.glb"}]}),
        ],
        vec![
            json!({"type": "model", "asset": BODY_ASSET,
                   "attachments": [{"socket": "hand_r", "asset": "weapon.glb"}]}),
            json!({"type": "launcher"}),
        ],
        vec![json!({"type": "model", "asset": BODY_ASSET})],
    ];
    let mut pictures = Vec::new();
    for (index, components) in armed.into_iter().enumerate() {
        let mut world = World::new("cab", 9);
        world.set_model_sockets(BTreeMap::from([
            ("weapon.glb".into(), summary.sockets.clone()),
            (BODY_ASSET.into(), body.sockets.clone()),
        ]));
        world.set_model_holds(BTreeMap::from([(
            "weapon.glb".into(),
            summary.held.clone(),
        )]));
        let mut session = gamecraft_engine::Session::new(world);
        let mut run = |command: &str, params: Value| {
            session
                .run(command, &params)
                .unwrap_or_else(|e| panic!("{command} {params}: {e}"))
        };
        run(
            "terrain.set",
            json!({"kind": "flat", "size_m": 128, "cell_m": 4}),
        );
        run(
            "entity.add",
            json!({"name": "Car", "at": [0, 0], "offset_m": 0.65, "components": [
                {"type": "shape", "kind": "box", "size": [1.8, 0.6, 4.0], "color": [0.35, 0.4, 0.25]},
                {"type": "body"},
                {"type": "vehicle", "engine_force_n": 4000, "drag": 40,
                 "seats": [{"id": "driver", "role": "driver", "position": [-0.4, 0.1, 0.2],
                            "exit": [-1.6, 0.0, 0.2], "eye": [-0.4, 1.3, 0.2],
                            "weapons": false}],
                 "wheels": [
                    {"position": [-0.8, 0.0, -1.3], "steer": true},
                    {"position": [0.8, 0.0, -1.3], "steer": true},
                    {"position": [-0.8, 0.0, 1.3], "drive": true},
                    {"position": [0.8, 0.0, 1.3], "drive": true}]}]}),
        );
        let mut all = vec![json!({"type": "character"})];
        all.extend(components);
        run(
            "entity.add",
            json!({"name": "Driver", "at": [-1.6, 0.2], "components": all}),
        );
        let start = gamecraft::game::Start {
            menu: false,
            view: Some(ViewMode::FirstPerson),
            ..Default::default()
        };
        let mut game = Game::open(session.current_world().clone(), &start).unwrap();
        for _ in 0..30 {
            game.frame(DT);
        }
        let enter = json!({"entity": "Driver", "vehicle": "Car"});
        game.session_mut().run("vehicle.enter", &enter).unwrap();
        // The title of the start is gone by then, and the weapon at rest.
        let picture = last_of_with(
            &mut game,
            &device,
            &queue,
            40,
            [
                "window-driver.png",
                "window-driver-mounted.png",
                "window-driver-bare.png",
            ][index],
            &assets,
        );
        let driver = game
            .session_mut()
            .run("entity.get", &json!({"id": "Driver"}))
            .unwrap();
        let eye = &driver["seated"]["eye_m"];
        let at = game.camera(16.0 / 9.0).position;
        println!("eye_m {eye}, the camera {at:?}");
        for (k, at) in at.iter().enumerate() {
            assert!(
                (at - eye[k].as_f64().unwrap()).abs() < 2e-3,
                "{at:?}: {eye}"
            );
        }
        pictures.push(picture);
    }
    for (name, picture) in ["a slot", "a mount"].into_iter().zip(&pictures) {
        let differ = changed(picture, &pictures[2]);
        println!("with the weapon in {name}: {differ} pixels differ from empty hands");
        assert!(differ < 40, "{name}: {differ}");
    }
}

/// A round on the hull of a vehicle without zones and one on a zone of a vehicle with them (a
/// round meets the zones of such a one and not its hull) both show as the engine's burst of
/// dust where they strike, and neither as a glowing ball. Writes
/// `out/window-vehicle-before.png`, `out/window-vehicle-hull.png` and
/// `out/window-vehicle-zone.png`.
#[test]
fn a_hit_on_a_vehicle_is_a_burst_on_the_hull_and_on_a_zone_and_no_ball() {
    let Some((_one_at_a_time, device, queue)) = gpu() else {
        return;
    };
    // Each shot in a world of its own, so that a picture holds one hit.
    let hit = |zones: Value, fires: bool, name: &str| {
        let mut session = gamecraft_engine::Session::new(World::new("range", 9));
        let mut run = |command: &str, params: Value| session.run(command, &params).unwrap();
        run(
            "terrain.set",
            json!({"kind": "flat", "size_m": 512, "cell_m": 4}),
        );
        run(
            "entity.add",
            json!({"name": "Player", "at": [0, 0], "components": [{"type": "character"}]}),
        );
        // Its back to the player.
        let wheel = |x: f64, z: f64| json!({"position": [x, 0.41, z], "radius_m": 0.47, "suspension_m": 0.35});
        run(
            "entity.add",
            json!({"name": "Truck", "at": [0, -6], "offset_m": 0.41, "components": [
                {"type": "shape", "kind": "box", "size": [2.3, 1.0, 4.8]},
                {"type": "body", "mass_kg": 5500},
                {"type": "vehicle", "drag": 8,
                 "wheels": [wheel(-0.9, -1.65), wheel(0.9, -1.65), wheel(-0.9, 1.65), wheel(0.9, 1.65)],
                 "zones": zones}]}),
        );
        // Behind the player, past its left shoulder.
        run(
            "entity.add",
            json!({"name": "Gun", "at": [-0.6, 40], "components": [
                {"type": "launcher", "muzzle_velocity_mps": 820, "mass_kg": 0.04,
                 "damage_per_joule": 0.01, "muzzle_height_m": 1.0, "dispersion_mrad": 0,
                 "sound_range_m": 0}]}),
        );
        let start = gamecraft::game::Start {
            menu: false,
            view: Some(ViewMode::FirstPerson),
            ..Default::default()
        };
        let mut game = Game::open(session.current_world().clone(), &start).unwrap();
        for _ in 0..30 {
            game.frame(DT);
        }
        if fires {
            let fire = json!({"entity": "Gun", "yaw_deg": 0, "pitch_deg": 0});
            game.session_mut().run("sim.fire", &fire).unwrap();
        }
        let picture = last_of(&mut game, &device, &queue, 10, name);
        let truck = game
            .session_mut()
            .run("vehicle.inspect", &json!({"entity": "Truck"}))
            .unwrap();
        let zone = truck["zones"].clone();
        (picture, zone, game.particle_runs().0.len())
    };
    let back = json!([{"name": "engine", "part": "engine", "health": 800.0,
                       "box": {"at": [-0.6, 0.5, 1.7], "size": [1.1, 0.9, 1.4]}}]);
    let (calm, whole, _) = hit(back.clone(), false, "window-vehicle-before.png");
    for (on, zones, name) in [
        ("the hull", json!([]), "window-vehicle-hull.png"),
        ("a zone", back, "window-vehicle-zone.png"),
    ] {
        let zoned = zones != json!([]);
        let (picture, zone, bursts) = hit(zones, true, name);
        let (was, is, differ) = (ball(&calm), ball(&picture), changed(&calm, &picture));
        println!("{on}: orange {was} then {is}; {differ} pixels differ; {bursts} bursts");
        if zoned {
            assert_ne!(zone, whole, "the zone took the round");
        }
        assert!(is <= was + 20, "{on}: no ball: {is} orange pixels");
        assert_eq!(bursts, 1, "{on}: one burst");
        assert!(differ > 30, "{on}: the hit shows: {differ}");
    }
}
