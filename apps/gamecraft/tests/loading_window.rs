//! The window loads a world with many plants without holding its event loop
//! (`docs/design/hud.md`, *Loading screens*): every frame of loading returns within
//! [`MAX_PUMP_GAP_MS`], the fraction only moves forward and reaches 1, the frame after the
//! preparation builds the scene, and a failure gives its sentence and a Back button.
//!
//! The frames are the window's own (`GameView::load_step`, then `GameView::advance` as a frame
//! that is not drawn), on a software adapter where there is no GPU. The GPU tests skip without
//! an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft::game::Game;
use gamecraft::input::Key;
use gamecraft::loading::{Joining, LoadStep, SLICE_MS};
use gamecraft::view::GameView;
use gamecraft_project::menu::Target;
use gamecraft_render::{Quality, headless_gpu};
use gamecraft_world::{Component, EntityDraft, Plant, Terrain, TerrainLayer, TerrainSource, World};
use serde_json::json;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Instant;

/// The longest a frame of loading may hold the window's loop: a slice and the generation of
/// one plant on a software adapter's slow processor, with room to spare. Before 2026-12-22 a
/// world with this many plants held it for the whole build in one frame.
const MAX_PUMP_GAP_MS: f64 = 400.0;

/// Plants of the world: enough that a whole build takes many slices.
const PLANTS: usize = 48;

static SERIAL: Mutex<()> = Mutex::new(());

fn gpu() -> Option<(MutexGuard<'static, ()>, wgpu::Device, wgpu::Queue)> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some((guard, device.clone(), queue.clone())),
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            None
        }
    }
}

fn forest() -> World {
    let mut world = World::new("Forest", 7);
    world.terrain = Some(Terrain {
        size_m: 512.0,
        cell_m: 8.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        layers: vec![TerrainLayer {
            name: "earth".into(),
            color: [0.34, 0.26, 0.16],
            roughness: 0.9,
            material: None,
            made_of: None,
        }]
        .into(),
        ..Terrain::default()
    });
    let species = ["betula-pendula", "quercus-robur", "pinus-sylvestris"];
    for i in 0..PLANTS {
        world
            .add_entity(EntityDraft {
                name: format!("Tree {i}"),
                position: [7.0 * (i % 8) as f64, 0.0, 7.0 * (i / 8) as f64],
                components: vec![Component::Plant(Plant {
                    species: species[i % species.len()].to_string(),
                    seed: 1000 + i as u64,
                    growth: 0.5 + 0.01 * i as f64,
                    leaf_density_per_m: None,
                    felled: None,
                })],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    world
}

#[test]
fn a_world_with_many_plants_opens_without_holding_the_loop() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut game = Game::new(forest());
    let mut view = GameView::new(device, queue, Quality::Low, None, (320, 180));
    let mut frames = 0_u32;
    let mut longest = 0.0_f64;
    let mut last_fraction = 0.0_f64;
    let mut screens = 0_u32;
    loop {
        let clock = Instant::now();
        let step = view.load_step(&game, None, (0, 0));
        let ms = clock.elapsed().as_secs_f64() * 1000.0;
        longest = longest.max(ms);
        frames += 1;
        let state = view.loading_state(&game);
        let fraction = state["fraction"].as_f64().unwrap();
        assert!(
            fraction >= last_fraction,
            "frame {frames}: the fraction went back from {last_fraction} to {fraction}"
        );
        last_fraction = fraction;
        match step {
            LoadStep::Screen => {
                screens += 1;
                assert_eq!(state["loading"], true);
                assert_eq!(state["cause"], "open", "{state}");
            }
            LoadStep::Hold => panic!("a first open shows the screen at once: {state}"),
            LoadStep::Idle => {
                // The preparation is over: this frame builds the scene.
                view.advance(&mut game).unwrap();
                break;
            }
        }
        assert!(frames < 100_000, "loading does not end: {state}");
    }
    println!(
        "{PLANTS} plants: {frames} frames of loading, {screens} with the screen, the longest \
         frame {longest:.1} ms (slice {SLICE_MS} ms)"
    );
    assert!(
        longest <= MAX_PUMP_GAP_MS,
        "a frame of loading held the loop {longest:.1} ms, more than {MAX_PUMP_GAP_MS} ms"
    );
    assert!(screens > 1, "the plants were made over several frames");
    assert_eq!(
        view.rebuild_count(),
        1,
        "the scene was built once, after the preparation"
    );
    let after = view.loading_state(&game);
    assert_eq!(after["loading"], false);
    assert_eq!(after["fraction"], 1.0, "{after}");
    assert_eq!(after["stage"], "done");
    assert!(after["slices"].as_u64().unwrap() > 1, "{after}");

    // Nothing loads now: the next frame is a frame.
    assert_eq!(view.load_step(&game, None, (0, 0)), LoadStep::Idle);
}

/// Presses the resume row of the open menu as one that opens the world file `path`, and
/// settles it: the menu's result line after it.
fn open_by_a_row(game: &mut Game, path: &str) -> serde_json::Value {
    if !game.menu_open() {
        game.key(Key::Release, true);
        game.key(Key::Release, false);
    }
    assert!(game.menu_open());
    let row = Target {
        element: "resume".into(),
        row: 0,
    };
    let act = json!({"op": "command", "command": "file.open", "params": {"path": path}});
    game.session_mut().menu_set_busy(Some((row, act)));
    let _ = game.menu_settle().unwrap();
    game.menu_state()["result"].clone()
}

#[test]
fn a_menu_row_that_loads_a_world_shows_the_screen_and_a_refused_one_comes_back_to_the_menu() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    // A small world is shown already: another build of it would keep its picture a while.
    let mut game = Game::new(World::new("Empty", 1));
    let mut view = GameView::new(device, queue, Quality::Low, None, (320, 180));
    assert_eq!(view.load_step(&game, None, (0, 0)), LoadStep::Idle);
    view.advance(&mut game).unwrap();
    let dir = std::env::temp_dir().join(format!("gamecraft-loading-row-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    game.host_mut().set_access(gamecraft_automation::Access {
        read_root: Some(dir.clone()),
        ..Default::default()
    });

    // A file that is not there: the reason stands under the row, the menu stays, no screen.
    let refused = open_by_a_row(&mut game, "nowhere.gamecraft");
    assert_eq!(refused["ok"], false, "{refused}");
    assert_eq!(refused["element"], "resume");
    assert!(
        refused["text"]
            .as_str()
            .is_some_and(|text| !text.is_empty()),
        "{refused}"
    );
    assert!(game.menu_open(), "the menu is still there");
    assert_eq!(view.load_step(&game, None, (0, 0)), LoadStep::Idle);
    assert!(!view.loading());

    // The forest: the frame after the press shows the screen.
    std::fs::write(dir.join("forest.gamecraft"), forest().to_json().unwrap()).unwrap();
    let loaded = open_by_a_row(&mut game, "forest.gamecraft");
    assert_ne!(loaded["ok"], false, "{loaded}");
    assert_eq!(game.display_world().name, "Forest");
    assert_eq!(view.load_step(&game, None, (0, 0)), LoadStep::Screen);
    let state = view.loading_state(&game);
    assert_eq!(state["cause"], "open", "{state}");
    assert_eq!(state["loading"], true, "{state}");
    let began = Instant::now();
    while view.load_step(&game, None, (0, 0)) == LoadStep::Screen {
        assert!(began.elapsed().as_secs() < 600, "loading does not end");
    }
    view.advance(&mut game).unwrap();
    assert!(!view.loading());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_join_that_fails_says_why_and_has_a_back_button() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut game = Game::new(World::new("Empty", 1));
    let mut view = GameView::new(device, queue, Quality::Low, None, (320, 180));
    assert_eq!(
        view.load_step(&game, Some(Joining::Connecting), (0, 0)),
        LoadStep::Screen
    );
    assert_eq!(view.loading_state(&game)["stage"], "connect");
    assert_eq!(
        view.load_step(&game, Some(Joining::Receiving), (0, 0)),
        LoadStep::Screen
    );
    assert_eq!(view.loading_state(&game)["stage"], "snapshot");
    let why = "The session at ws://127.0.0.1:9/ refused this window: it is full.";
    assert_eq!(
        view.load_step(&game, Some(Joining::Failed(why.into())), (0, 0)),
        LoadStep::Screen
    );
    let state = view.loading_state(&game);
    assert_eq!(state["error"], why, "{state}");
    assert!(view.loading_failed());
    let frame = view.loading_frame(&game).unwrap();
    assert_eq!(frame.error.as_deref(), Some(why));
    assert_eq!(frame.back, "Back");
    // The screen stays until Back: a failure is never a blank window.
    assert_eq!(view.load_step(&game, None, (0, 0)), LoadStep::Screen);
    assert!(view.loading_back(&mut game));
    assert!(!view.loading());
    assert!(!view.loading_failed());
}
