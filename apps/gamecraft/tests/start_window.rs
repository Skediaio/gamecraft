//! What the window does between the press of Start in a game's menu and the first frame of
//! play (`docs/design/hud.md`, *Loading screens*): `start_bench` measures it, step by step.
//!
//! ```sh
//! cargo test --release -p gamecraft --test start_window -- --ignored --nocapture
//! ```
//!
//! `GAMECRAFT_BENCH_HOUSES` and `GAMECRAFT_BENCH_TRIGGERS` change its size;
//! `GAMECRAFT_BENCH_PROJECT` measures the project in that folder instead, pressing the button
//! `GAMECRAFT_BENCH_BUTTON` (`play`) of its start menu. The GPU tests skip without an adapter
//! (and fail with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod start_field;

use gamecraft::game::{Game, Start};
use gamecraft::loading::LoadStep;
use gamecraft::view::GameView;
use gamecraft_project::menu::MenuOp;
use gamecraft_render::{Quality, headless_gpu};
use gamecraft_world::world_copies;
use serde_json::json;
use start_field::{Size, project};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Instant;

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;
/// The time of a frame the game is told.
const FRAME_S: f64 = 1.0 / 60.0;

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

fn ms(clock: Instant) -> f64 {
    clock.elapsed().as_secs_f64() * 1000.0
}

/// One frame of the window, as `App::frame` and `Gpu::draw` do it, without the drawing: the
/// milliseconds of the game's part, of the loading's slice and of the scene's part, and what
/// the frame was.
struct Frame {
    game_ms: f64,
    load_ms: f64,
    scene_ms: f64,
    step: LoadStep,
}

impl Frame {
    fn whole_ms(&self) -> f64 {
        self.game_ms + self.load_ms + self.scene_ms
    }
}

fn frame(game: &mut Game, view: &mut GameView) -> Frame {
    let clock = Instant::now();
    game.frame(FRAME_S);
    let game_ms = ms(clock);
    let clock = Instant::now();
    view.provide_assets(game.poll_assets());
    view.provide_models_ahead(game.take_models_ahead());
    let files = game.assets_progress();
    let step = view.load_step(game, None, files);
    let load_ms = ms(clock);
    let clock = Instant::now();
    if step != LoadStep::Screen {
        for problem in view.advance(game).unwrap() {
            println!("problem: {problem}");
        }
    }
    Frame {
        game_ms,
        load_ms,
        scene_ms: ms(clock),
        step,
    }
}

/// Frames until nothing loads any more and the scene is level with the world.
fn settle(game: &mut Game, view: &mut GameView) {
    let clock = Instant::now();
    let mut quiet = 0;
    while quiet < 3 {
        let builds = view.rebuild_count();
        let f = frame(game, view);
        let idle = f.step == LoadStep::Idle && view.rebuild_count() == builds;
        quiet = if idle { quiet + 1 } else { 0 };
        assert!(clock.elapsed().as_secs() < 1200, "it does not settle");
    }
}

fn env(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|text| text.parse().ok())
        .unwrap_or(default)
}

#[test]
#[ignore = "a measurement: run it in a release build with --ignored --nocapture"]
fn start_bench() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let size = Size {
        houses: env("GAMECRAFT_BENCH_HOUSES", 6000),
        triggers: env("GAMECRAFT_BENCH_TRIGGERS", 60),
        units: 4,
        depot: 55,
        kinds: 16,
        trees: 24,
    };
    let folder = project("bench", size);
    let dir = std::env::var("GAMECRAFT_BENCH_PROJECT").map_or_else(|_| folder.dir(), Into::into);
    let button = std::env::var("GAMECRAFT_BENCH_BUTTON").unwrap_or_else(|_| "play".into());

    // The simulation's start alone, split: without the triggers, then with them.
    for triggers in [false, true] {
        let mut game = Game::from_project(&dir, &Start::default()).unwrap();
        if !triggers {
            let mut world = game.session().document().clone();
            for t in world.triggers.iter_mut() {
                t.enabled = false;
            }
            *game.session_mut() = gamecraft_engine::Session::new(world);
        }
        let copies = world_copies();
        let clock = Instant::now();
        let started = game.session_mut().run("sim.start", &json!({})).unwrap();
        println!(
            "sim.start, triggers {triggers}: {:.1} ms, {} copies of the world, {} triggers fired, \
             {} entities",
            ms(clock),
            world_copies() - copies,
            started["fired"].as_array().unwrap().len(),
            game.session().current_world().entity_count(),
        );
        let clock = Instant::now();
        game.session_mut()
            .run("sim.step", &json!({"ticks": 1, "hash": false}))
            .unwrap();
        println!("  its first tick: {:.1} ms", ms(clock));
        let clock = Instant::now();
        game.session_mut()
            .run("sim.step", &json!({"ticks": 1, "hash": false}))
            .unwrap();
        println!("  its second tick: {:.1} ms", ms(clock));
    }

    let clock = Instant::now();
    let mut game = Game::from_project(&dir, &Start::default()).unwrap();
    println!("the project opened: {:.1} ms", ms(clock));
    let mut view = GameView::new(device, queue, Quality::Medium, None, (WIDTH, HEIGHT));
    let clock = Instant::now();
    settle(&mut game, &mut view);
    println!(
        "the menu shown: {:.1} ms, {} builds, {}",
        ms(clock),
        view.rebuild_count(),
        view.last_build_timings().to_json()
    );
    assert!(game.at_start_menu());

    // The press, as a click: the row waits, a frame draws it busy, the next runs it.
    game.menu_op(&MenuOp::Activate {
        element: Some(button),
        row: 0,
        defer: true,
    })
    .unwrap();
    let press = Instant::now();
    let (builds, uploads) = (view.rebuild_count(), view.model_reads());
    let mut longest = 0.0_f64;
    let mut quiet = 0;
    let mut n = 0;
    while quiet < 5 {
        let before = view.rebuild_count();
        let f = frame(&mut game, &mut view);
        n += 1;
        longest = longest.max(f.whole_ms());
        let built = view.rebuild_count() > before;
        if f.whole_ms() > 20.0 || built {
            println!(
                "frame {n} at {:.0} ms: {:?}, game {:.1}, loading {:.1}, scene {:.1} ms{}",
                ms(press),
                f.step,
                f.game_ms,
                f.load_ms,
                f.scene_ms,
                if built {
                    format!(", built: {}", view.last_build_timings().to_json())
                } else {
                    String::new()
                }
            );
        }
        let idle = f.step == LoadStep::Idle && !built && game.session().is_playing();
        quiet = if idle { quiet + 1 } else { 0 };
        assert!(press.elapsed().as_secs() < 1200, "it does not start");
    }
    println!(
        "from the press to play: {:.0} ms in {n} frames, the longest {longest:.0} ms; {} builds, \
         model reads {:?} from {uploads:?}, {} entities",
        ms(press),
        view.rebuild_count() - builds,
        view.model_reads(),
        game.session().current_world().entity_count(),
    );
}
