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
use gamecraft::input::Key;
use gamecraft::loading::LoadStep;
use gamecraft::pad::PadState;
use gamecraft::view::GameView;
use gamecraft_engine::controls::Input;
use gamecraft_project::loading::Stage;
use gamecraft_project::menu::MenuOp;
use gamecraft_render::{Quality, encode_png, headless_gpu};
use gamecraft_world::world_copies;
use serde_json::json;
use start_field::{Size, project};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Instant;

const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;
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
    game.hold_ticks(view.starting());
    game.hold_input(view.loading_unseen());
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

/// The loading screen as the window draws it now, written to `out/<name>.png` for a person to
/// look at; the problems the renderer has with it.
fn draw_screen(
    name: &str,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    game: &mut Game,
    view: &mut GameView,
) -> Vec<String> {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("loading screen"),
        size: wgpu::Extent3d {
            width: WIDTH,
            height: HEIGHT,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let target = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    view.draw_loading(game, &target, &mut encoder).unwrap();
    let row = WIDTH * 4;
    assert_eq!(row % wgpu::COPY_BYTES_PER_ROW_ALIGNMENT, 0);
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: u64::from(row * HEIGHT),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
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
        texture.size(),
    );
    queue.submit([encoder.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |_| ());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let rgba = buffer.slice(..).get_mapped_range().unwrap().to_vec();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(format!("{name}.png"));
    std::fs::write(&path, encode_png(&rgba, WIDTH, HEIGHT).unwrap()).unwrap();
    println!("wrote {}", path.display());
    view.loading_problems()
}

/// A few houses, a few triggers and two trees: what a gate test starts.
const SMALL: Size = Size {
    houses: 40,
    triggers: 6,
    units: 2,
    depot: 20,
    kinds: 4,
    trees: 2,
};

/// Seen in a window: "The loading screen's background ... was not drawn: its file was not
/// handed to the renderer", and the first frame dark, in the engine's font.
#[test]
fn the_first_loading_frame_has_the_packs_image_and_fonts() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let folder = project("first-frame", SMALL);
    let mut game = Game::from_project(&folder.dir(), &Start::default()).unwrap();
    let size = (WIDTH, HEIGHT);
    let mut view = GameView::new(device.clone(), queue.clone(), Quality::Low, None, size);
    let given = game.poll_assets();
    for path in [
        "ui/loading.png",
        "fonts/aileron-regular.ttf",
        "fonts/aileron-bold.ttf",
    ] {
        assert!(
            given.iter().any(|(p, _)| p == path),
            "{path} is not among the {} files of the first frame",
            given.len()
        );
    }
    view.provide_assets(given);
    let files = game.assets_progress();
    assert_eq!(view.load_step(&game, None, files), LoadStep::Screen);
    let problems = draw_screen("loading-first-frame", &device, &queue, &mut game, &mut view);
    assert!(problems.is_empty(), "{problems:?}");
}

/// How the window starts a game: in slices.
fn sliced(menu: bool) -> Start {
    Start {
        menu,
        slices: true,
        ..Start::default()
    }
}

fn press_play(game: &mut Game) {
    game.menu_op(&MenuOp::Activate {
        element: Some("play".into()),
        row: 0,
        defer: true,
    })
    .unwrap();
}

/// The world and the hash of a running game.
fn state(game: &Game) -> (String, u64, String) {
    let sim = game.session().live().unwrap();
    let world = game.session().current_world().to_json().unwrap();
    (world, sim.tick(), sim.state_hash().to_string())
}

/// Frames of a start until the scene is built, from a first one that must show the screen: the
/// cause is the start, the loading's fraction only goes forward and its stages never come back
/// to an earlier one, and no tick runs before the player sees the world. In a world that is
/// built the bar is the start's own and says what its count says.
///
/// Whatever the machine's speed. The frame that begins a start says `start` because nothing of
/// it ran yet; the frame after may be past the start's commands altogether, and its stages are
/// then the build's. What holds is the order: `start` before the files, the plan, the plants,
/// the scene and the pipelines.
fn watch(game: &mut Game, view: &mut GameView) -> u64 {
    let built = view.rebuild_count() > 0;
    let (mut last, mut screens) = (0.0, 0);
    let mut stage = Stage::Start;
    loop {
        let f = frame(game, view);
        if f.step == LoadStep::Idle {
            assert!(screens > 0, "the start's first frame shows no screen");
            break;
        }
        assert_eq!(f.step, LoadStep::Screen);
        let said = view.loading_state(game);
        assert_eq!(said["cause"], "start", "{said}");
        let fraction = said["fraction"].as_f64().unwrap();
        assert!(fraction >= last, "{fraction} after {last}: {said}");
        last = fraction;
        let now = stage_of(&said);
        assert!(now >= stage, "{} after {}: {said}", now.id(), stage.id());
        stage = now;
        if built && now == Stage::Start && said["total"] != 0 {
            let share = said["done"].as_f64().unwrap() / said["total"].as_f64().unwrap();
            assert!((fraction - share).abs() < 1e-9, "{said}");
        }
        // Keys and the pointer are nobody's while it starts: a menu that the world's own rules
        // open or close behind the screen is not Escape's doing.
        let menu_open = |game: &Game| {
            let menu = game.session().open_menu();
            menu.map(|(id, screen)| (id.to_string(), screen.to_string()))
        };
        let before = menu_open(game);
        game.input(Input::Escape, true);
        game.input(Input::Escape, false);
        assert_eq!(
            menu_open(game),
            before,
            "Escape reached the game behind the screen"
        );
        if let Some(sim) = game.session().live() {
            assert_eq!(sim.tick(), 0, "a tick ran behind the loading screen");
        }
        screens += 1;
        assert!(screens < 10_000, "the start does not end");
    }
    screens
}

/// The stage `view.loading` names.
fn stage_of(said: &serde_json::Value) -> Stage {
    said["stage"]
        .as_str()
        .and_then(Stage::parse)
        .unwrap_or_else(|| panic!("no stage in {said}"))
}

#[test]
fn play_shows_the_screen_at_once_and_starts_what_a_start_in_one_go_does() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let folder = project("play", SMALL);
    // In one go, as a host without a window: no frame, so no tick.
    let mut whole = Game::from_project(&folder.dir(), &Start::default()).unwrap();
    press_play(&mut whole);
    whole.menu_settle().unwrap().unwrap();
    assert!(whole.session().is_playing() && !whole.menu_open());

    let mut game = Game::from_project(&folder.dir(), &sliced(true)).unwrap();
    let size = (WIDTH, HEIGHT);
    let mut view = GameView::new(device.clone(), queue.clone(), Quality::Low, None, size);
    settle(&mut game, &mut view);
    press_play(&mut game);
    // The frame of the press may draw the row busy; the frame that runs it shows the screen.
    let _ = game.menu_frame(WIDTH, HEIGHT);
    assert_eq!(frame(&mut game, &mut view).step, LoadStep::Screen);
    let problems = draw_screen("loading-start", &device, &queue, &mut game, &mut view);
    assert!(problems.is_empty(), "{problems:?}");
    let screens = watch(&mut game, &mut view);
    assert!(screens > 0, "one frame of loading");
    assert!(game.session().is_playing() && !game.menu_open());
    assert_eq!(state(&game), state(&whole));
    // It plays.
    for _ in 0..5 {
        frame(&mut game, &mut view);
    }
    assert!(game.session().live().unwrap().tick() > 0);
}

/// Seen in a game: for a tenth of a second the world without its menu, between the loading
/// screen and the menu's fade.
#[test]
fn the_first_frame_after_the_loading_screen_has_the_whole_menu() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let folder = project("menu-first", SMALL);
    let mut game = Game::from_project(&folder.dir(), &sliced(true)).unwrap();
    let size = (WIDTH, HEIGHT);
    let mut view = GameView::new(device.clone(), queue.clone(), Quality::Low, None, size);
    let mut screens = 0;
    while frame(&mut game, &mut view).step == LoadStep::Screen {
        draw_screen("menu-first", &device, &queue, &mut game, &mut view);
        screens += 1;
        assert!(screens < 10_000, "the loading does not end");
    }
    assert!(screens > 0 && game.at_start_menu());
    let menu = game.menu_frame(WIDTH, HEIGHT).unwrap();
    assert_eq!(menu.look.opacity, 1.0);
}

#[test]
fn play_from_the_command_line_shows_the_screen_before_it_starts() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let folder = project("command-line", SMALL);
    let whole = Game::from_project(
        &folder.dir(),
        &Start {
            menu: false,
            ..Start::default()
        },
    )
    .unwrap();
    let mut game = Game::from_project(&folder.dir(), &sliced(false)).unwrap();
    assert!(!game.session().is_playing(), "it started before its window");
    let mut view = GameView::new(device, queue, Quality::Low, None, (WIDTH, HEIGHT));
    watch(&mut game, &mut view);
    assert_eq!(state(&game), state(&whole));
}

/// Whatever the machine's speed: the start's commands are over and its scene is being built.
#[test]
fn a_key_behind_the_loading_screen_of_a_start_does_nothing() {
    let folder = project("keys", SMALL);
    let mut game = Game::from_project(&folder.dir(), &sliced(true)).unwrap();
    press_play(&mut game);
    // The row is drawn busy; the frame after runs it.
    let _ = game.menu_frame(WIDTH, HEIGHT);
    game.frame(FRAME_S);
    assert!(game.start_progress().is_some(), "Play began no start");
    game.hold_ticks(true);
    let mut frames = 0;
    while game.start_progress().is_some() {
        game.frame(FRAME_S);
        frames += 1;
        assert!(frames < 10_000, "the start does not end");
    }
    assert!(game.session().is_playing() && !game.menu_open());
    let escape = |game: &mut Game| {
        let _ = game.input(Input::Escape, true);
        let _ = game.input(Input::Escape, false);
        game.frame(FRAME_S);
    };
    escape(&mut game);
    assert!(!game.menu_open(), "Escape opened a menu behind the screen");
    // The player sees the world: the same key opens the pause menu.
    game.hold_ticks(false);
    escape(&mut game);
    assert!(game.menu_open(), "Escape opens no menu in play");
}

/// Whatever the machine's speed: a game that opens is behind its loading screen from its
/// first frame, and until the player sees the start menu a key and the pad change nothing of
/// it. Seen in a window: P pressed during the screen brought the game up paused, and so did
/// the pad's Start. A control line is answered meanwhile, as during a start. Once the menu is
/// seen the same key is the game's.
#[test]
fn a_key_behind_the_loading_screen_of_an_open_does_nothing() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let folder = project("open-key", SMALL);
    let mut game = Game::from_project(&folder.dir(), &sliced(true)).unwrap();
    let mut view = GameView::new(
        device.clone(),
        queue.clone(),
        Quality::Low,
        None,
        (WIDTH, HEIGHT),
    );
    let pause = |game: &mut Game| {
        let _ = game.key(Key::Pause, true);
        let _ = game.key(Key::Pause, false);
    };
    let start = PadState {
        start: true,
        ..PadState::default()
    };
    let mut screens = 0;
    loop {
        let step = frame(&mut game, &mut view).step;
        if step == LoadStep::Idle {
            break;
        }
        assert_eq!(step, LoadStep::Screen);
        assert_eq!(view.loading_state(&game)["cause"], "open");
        pause(&mut game);
        assert!(!game.is_paused(), "P paused the game behind the screen");
        game.pad(&start, FRAME_S);
        game.pad(&PadState::default(), FRAME_S);
        assert!(
            !game.is_paused(),
            "the pad's Start paused the game behind the screen"
        );
        // The automation is not the player's: its lines are answered behind the screen.
        let answer = game
            .control(r#"{"id": 1, "method": "engine.execute", "params": {"command": "ui.state", "params": {}}}"#)
            .unwrap();
        assert!(answer.contains("\"menu\":\"start\""), "{answer}");
        screens += 1;
        assert!(screens < 10_000, "the open does not end");
    }
    assert!(screens > 0 && game.at_start_menu());
    // The player sees the menu: the same key is the game's.
    pause(&mut game);
    assert!(game.is_paused(), "P pauses nothing once the menu is seen");
}

#[test]
fn a_control_line_during_a_start_meets_the_whole_of_it() {
    let folder = project("control", SMALL);
    let whole = Game::from_project(
        &folder.dir(),
        &Start {
            menu: false,
            ..Start::default()
        },
    )
    .unwrap();
    let mut game = Game::from_project(&folder.dir(), &sliced(false)).unwrap();
    game.frame(FRAME_S);
    let answer = game
        .control(r#"{"id": 1, "method": "engine.execute", "params": {"command": "sim.state", "params": {}}}"#)
        .unwrap();
    assert!(answer.contains("\"tick\":0"), "{answer}");
    assert!(game.start_progress().is_none());
    assert_eq!(state(&game), state(&whole));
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
    let mut game = Game::from_project(&dir, &sliced(true)).unwrap();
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
        let (before, compiled) = (view.rebuild_count(), view.pipeline_families());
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
                    format!(
                        ", {} families of pipelines more, built: {}",
                        view.pipeline_families() - compiled,
                        view.last_build_timings().to_json()
                    )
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
    // What a frame of the same game costs once it plays, to hold the others against.
    let frames: Vec<Frame> = (0..60).map(|_| frame(&mut game, &mut view)).collect();
    let mean = |part: fn(&Frame) -> f64| frames.iter().map(part).sum::<f64>() / 60.0;
    println!(
        "then 60 frames of play: game {:.1}, loading {:.1}, scene {:.1} ms a frame",
        mean(|f| f.game_ms),
        mean(|f| f.load_ms),
        mean(|f| f.scene_ms),
    );
}
