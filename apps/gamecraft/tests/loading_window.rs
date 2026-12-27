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

use gamecraft::game::{Game, Start};
use gamecraft::input::Key;
use gamecraft::keys;
use gamecraft::loading::{Joining, LoadStep, SLICE_MS, START_NEAR_M};
use gamecraft::pad::{PadState, PadStep};
use gamecraft::view::GameView;
use gamecraft_engine::controls::Input;
use gamecraft_project::hud::BindKind;
use gamecraft_project::loading::Progress;
use gamecraft_project::locale::Translate;
use gamecraft_project::menu::Target;
use gamecraft_render::{Quality, headless_gpu};
use gamecraft_world::{Component, EntityDraft, Plant, Terrain, TerrainLayer, TerrainSource, World};
use serde_json::{Value, json};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Instant;
use winit::keyboard::{KeyCode, PhysicalKey};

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

/// Frames of a first open until its scene is built: every one of them returns soon enough, the
/// fraction only goes forward, and the plants are made over several of them.
fn watch_an_open(game: &mut Game, view: &mut GameView) {
    let mut frames = 0_u32;
    let mut longest = 0.0_f64;
    let mut last_fraction = 0.0_f64;
    let mut screens = 0_u32;
    loop {
        let clock = Instant::now();
        let step = view.load_step(game, None, (0, 0));
        let ms = clock.elapsed().as_secs_f64() * 1000.0;
        longest = longest.max(ms);
        frames += 1;
        let state = view.loading_state(game);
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
                view.advance(game).unwrap();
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
    let after = view.loading_state(game);
    assert_eq!(after["loading"], false);
    assert_eq!(after["fraction"], 1.0, "{after}");
    assert_eq!(after["stage"], "done");
    assert!(after["slices"].as_u64().unwrap() > 1, "{after}");

    // Nothing loads now: the next frame is a frame.
    assert_eq!(view.load_step(game, None, (0, 0)), LoadStep::Idle);
}

#[test]
fn a_world_with_many_plants_opens_without_holding_the_loop() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut game = Game::new(forest());
    let mut view = GameView::new(device, queue, Quality::Low, None, (320, 180));
    watch_an_open(&mut game, &mut view);
}

/// Seen in a browser, where the cells are streamed: the first picture came after seconds in
/// which nothing moved, and the game's own loading screen was never drawn.
#[test]
fn a_streamed_world_opens_behind_its_loading_screen_too() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut game = Game::new(forest());
    let mut view = GameView::new(device, queue, Quality::Low, None, (320, 180));
    view.stream_within_memory(1 << 30).unwrap();
    watch_an_open(&mut game, &mut view);
}

/// The trees stand where the player is put as the game starts, a kilometre and a half from
/// where its menu looks: they and the ground under them are there when the screen goes.
#[test]
fn a_streamed_start_far_from_the_menu_is_whole_near_the_player() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    const FAR_M: f64 = 1500.0;
    let text = forest().to_json().unwrap();
    let mut world: serde_json::Value = serde_json::from_str(&text).unwrap();
    world["terrain"]["size_m"] = json!(4096.0);
    for entity in world["entities"].as_array_mut().unwrap() {
        let x = entity["position"][0].as_f64().unwrap();
        entity["position"][0] = json!(x + FAR_M);
    }
    world["triggers"] = json!([{
        "id": "place", "when": {"event": "start"}, "once": true,
        "do": [{"command": "entity.set",
                "params": {"id": "Player", "position": [FAR_M, 0.0, -10.0]}}],
    }]);
    let mut world = World::from_json(&world.to_string()).unwrap();
    world
        .add_entity(EntityDraft {
            name: "Player".into(),
            components: vec![Component::Character(Default::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    let start = Start {
        menu: false,
        slices: true,
        ..Start::default()
    };
    let mut game = Game::open(world, &start).unwrap();
    let mut view = GameView::new(device, queue, Quality::Low, None, (320, 180));
    view.streaming(
        &game,
        gamecraft_automation::StreamingAsk {
            on: Some(true),
            radius_m: Some(700.0),
            band_m: Some(50.0),
            cells_per_frame: Some(1),
            cell_m: Some(100.0),
            eye: Some([0.0, 2.0, 0.0]),
            ..Default::default()
        },
    )
    .unwrap();
    let mut screens = 0;
    loop {
        game.frame(1.0 / 60.0);
        let step = view.load_step(&game, None, (0, 0));
        game.hold_ticks(view.starting());
        if step == LoadStep::Idle {
            break;
        }
        assert_eq!(step, LoadStep::Screen);
        screens += 1;
        assert!(screens < 100_000, "the start does not end");
    }
    assert!(screens > 1);
    let after = view.loading_state(&game);
    assert_eq!(after["cause"], "start", "{after}");
    view.advance(&mut game).unwrap();
    let report = view.streaming_report().unwrap();
    let [x, _, z] = report.point.unwrap();
    assert!((x - FAR_M).abs() < 20.0, "the view stands at {x}, {z}");
    let waiting: Vec<_> = report
        .pending
        .iter()
        .filter(|cell| {
            let near = |c: i32, at: f64| {
                let low = f64::from(c) * 100.0;
                (low - at).max(at - low - 100.0).max(0.0)
            };
            let (dx, dz) = (near(cell.x, x), near(cell.z, z));
            dx * dx + dz * dz <= START_NEAR_M * START_NEAR_M
        })
        .collect();
    assert!(waiting.is_empty(), "not there yet: {waiting:?}");
    assert!(
        !report.pending.is_empty(),
        "what is farther comes in while it is played"
    );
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

/// One frame of the window while it loads, as `App::frame` and `Gpu::draw` do it without the
/// drawing: the game's frame, a slice of the loading, what the view then tells the game of
/// it, and the scene brought level with the world when the frame is not the screen. Says what
/// the frame drew.
fn frame(game: &mut Game, view: &mut GameView) -> LoadStep {
    game.frame(1.0 / 60.0);
    view.provide_assets(game.poll_assets());
    view.provide_models_ahead(game.take_models_ahead());
    let step = view.load_step(game, None, game.assets_progress());
    game.hold_ticks(view.starting());
    game.hold_input(view.loading_unseen());
    if step != LoadStep::Screen {
        view.advance(game).unwrap();
    }
    step
}

/// A click of the left button at `at`, pixels of the picture, as the window's pointer makes
/// it: the cursor moves there, the button goes down and up.
fn click(game: &mut Game, at: [f64; 2]) {
    press(game, at);
    let _ = game.input(Input::MouseLeft, false);
}

/// The left button goes down at `at` and stays down, as a press of the window's pointer does
/// before its release.
fn press(game: &mut Game, at: [f64; 2]) {
    game.cursor(at[0], at[1], 320.0, 180.0);
    let _ = game.input(Input::MouseLeft, true);
}

/// Where the row `id` of the open menu is, in pixels of the picture.
fn where_the_row_is(game: &Game, id: &str) -> [f64; 2] {
    let placed = game.menu_placed().unwrap();
    let row = placed
        .row(id)
        .unwrap_or_else(|| panic!("the menu draws no row `{id}`"));
    let [x, y] = row.area.centre();
    [f64::from(x), f64::from(y)]
}

/// A window whose world is shown, the pause menu open and a world file beside it that a row
/// can open: what a player has when a row of the menu loads another world. The folder is the
/// caller's to remove.
fn shown_with_the_pause_menu(
    device: wgpu::Device,
    queue: wgpu::Queue,
) -> (Game, GameView, std::path::PathBuf) {
    let mut game = Game::new(World::new("Empty", 1));
    let mut view = GameView::new(device, queue, Quality::Low, None, (320, 180));
    assert_eq!(frame(&mut game, &mut view), LoadStep::Idle);
    game.key(Key::Release, true);
    game.key(Key::Release, false);
    assert!(game.menu_open());
    let dir = std::env::temp_dir().join(format!("gamecraft-open-click-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    game.host_mut().set_access(gamecraft_automation::Access {
        read_root: Some(dir.clone()),
        ..Default::default()
    });
    std::fs::write(dir.join("forest.gamecraft"), forest().to_json().unwrap()).unwrap();
    (game, view, dir)
}

/// Seen in a window: a row of the pause menu opened another world, and while the loading
/// screen stood over the menu a click reached the row under the pointer: Quit asked its
/// question behind the screen, and one more click closed the window. Keys, the pointer and
/// the pads are nobody's until the player sees the menu (`Game::behind_the_screen`), and the
/// click is not kept for when the screen is gone. Once the menu is seen, the same clicks are
/// the menu's.
#[test]
fn a_click_behind_the_loading_screen_of_an_open_reaches_no_menu_row() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let (mut game, mut view, dir) = shown_with_the_pause_menu(device, queue);
    let loaded = open_by_a_row(&mut game, "forest.gamecraft");
    assert_ne!(loaded["ok"], false, "{loaded}");
    // The frame after the press shows the screen, and the menu stays open under it.
    assert_eq!(frame(&mut game, &mut view), LoadStep::Screen);
    let state = view.loading_state(&game);
    assert_eq!(state["cause"], "open", "{state}");
    assert!(game.menu_open(), "the menu is under the screen");
    let quit = where_the_row_is(&game, "quit");
    // The player clicks where Quit is, behind the screen.
    click(&mut game, quit);
    let mut screens = 1;
    while frame(&mut game, &mut view) == LoadStep::Screen {
        screens += 1;
        assert!(screens < 100_000, "loading does not end");
    }
    assert!(
        screens > 1,
        "the screen stood over the menu while it was clicked"
    );
    // The menu is drawn now, and the frame after it runs a row that waits.
    frame(&mut game, &mut view);
    frame(&mut game, &mut view);
    assert!(
        !game.take_quit(),
        "a click behind the screen asked the window to close"
    );
    assert!(game.menu_open(), "the menu is where it was");
    assert!(
        game.menu_state()["confirm"].is_null(),
        "Quit's question came up behind the screen"
    );
    assert_eq!(game.display_world().name, "Forest");
    // The player sees the menu: Quit asks its question, and yes closes the window.
    click(&mut game, quit);
    let yes = where_the_row_is(&game, "confirm_yes");
    click(&mut game, yes);
    frame(&mut game, &mut view);
    frame(&mut game, &mut view);
    assert!(game.take_quit(), "Quit does nothing once the menu is seen");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Seen in a window: the left button went down on a row that opened another world and came up
/// behind the loading screen; after the screen the game still held it, and a weapon would
/// fire at once. A movement key held while the world opened stayed down the same way. When the
/// screen comes, all that is held is let go, as when the window loses the keyboard; a key still
/// held then does not come back by itself, and the first click once the menu is seen is the
/// menu's.
#[test]
fn a_button_let_go_behind_the_loading_screen_does_not_stay_down() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let (mut game, mut view, dir) = shown_with_the_pause_menu(device, queue);
    // The player presses the pause menu's first row with the pointer; here that row opens a
    // world file, as a pack's own row may.
    let resume = where_the_row_is(&game, "resume");
    press(&mut game, resume);
    assert!(game.key_held(Input::MouseLeft));
    let row = Target {
        element: "resume".into(),
        row: 0,
    };
    let act =
        json!({"op": "command", "command": "file.open", "params": {"path": "forest.gamecraft"}});
    assert!(
        game.session_mut().menu_set_busy(Some((row, act))).is_some(),
        "the press left no row waiting"
    );
    // A movement key is held, and Shift with it.
    let _ = game.input(Input::KeyW, true);
    let _ = game.input(Input::ShiftLeft, true);
    assert!(game.key_held(Input::KeyW) && game.key_held(Input::ShiftLeft));
    // A frame draws the row busy, the one after runs it, and the screen comes.
    assert_eq!(frame(&mut game, &mut view), LoadStep::Idle);
    assert_eq!(frame(&mut game, &mut view), LoadStep::Screen);
    assert_eq!(view.loading_state(&game)["cause"], "open");
    // The button and the key come up behind the screen, where their release is nobody's:
    // they may not stay down.
    let _ = game.input(Input::MouseLeft, false);
    let _ = game.input(Input::KeyW, false);
    assert!(
        !game.key_held(Input::MouseLeft),
        "the button let go behind the screen stays down"
    );
    assert!(
        !game.key_held(Input::KeyW),
        "the key let go behind the screen stays down"
    );
    // Shift is still held when the screen comes: it is let go all the same.
    assert!(
        !game.key_held(Input::ShiftLeft),
        "a key held when the screen came stays down"
    );
    let mut screens = 1;
    while frame(&mut game, &mut view) == LoadStep::Screen {
        screens += 1;
        assert!(screens < 100_000, "loading does not end");
    }
    frame(&mut game, &mut view);
    frame(&mut game, &mut view);
    let held = |game: &Game| {
        [Input::MouseLeft, Input::KeyW, Input::ShiftLeft]
            .iter()
            .any(|input| game.key_held(*input))
    };
    assert!(
        !held(&game),
        "something let go behind the screen is down again"
    );
    // The platform repeats a key that is still held: a repeat is not a press.
    assert!(!keys::key_event(
        &mut game,
        &PhysicalKey::Code(KeyCode::ShiftLeft),
        true,
        true,
        None
    ));
    assert!(
        !held(&game),
        "a key still held when the screen came came back by itself"
    );
    // No row is drawn pressed for a button that is up, and the first click is the menu's.
    assert!(
        game.menu_frame(320, 180).unwrap().look.pressed.is_none(),
        "a row is drawn pressed for a button that is up"
    );
    let quit = where_the_row_is(&game, "quit");
    click(&mut game, quit);
    assert!(
        !game.menu_state()["confirm"].is_null(),
        "the first click once the menu is seen does nothing"
    );
    let yes = where_the_row_is(&game, "confirm_yes");
    click(&mut game, yes);
    frame(&mut game, &mut view);
    frame(&mut game, &mut view);
    assert!(game.take_quit(), "yes does nothing once the menu is seen");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A join has a way out whatever the other side does. A server that took the connection and
/// its handshake, and then said nothing, used to be never found out: the link's reader
/// waited for ever and nothing clocked the hello (since 2026-12-27 the client gives up at
/// its patience, `gamecraft_net::Patience`, and the screen says why). Until then the screen
/// of a join stood for ever, and since keys do nothing behind it, Escape is Back there, as
/// it is on a loading that failed: the window leaves the session and the screen goes.
#[test]
fn a_join_nobody_answers_has_a_way_out() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    // A host that serves and shows no frame: it takes the connection and its handshake, and
    // nobody reads the hello.
    let mut host = Game::new(World::new("Host", 1));
    let url = host.serve(0).expect("the window serves its world");
    let mut game = Game::new(World::new("Empty", 1));
    let mut view = GameView::new(
        device.clone(),
        queue.clone(),
        Quality::Low,
        None,
        (320, 180),
    );
    game.join_returning(&url).expect("the window joins");
    assert_eq!(game.net_role(), Some("client"));
    assert_eq!(game.joining(), Some(Joining::Connecting));
    assert_eq!(
        view.load_step(&game, game.joining(), (0, 0)),
        LoadStep::Screen
    );
    assert!(!view.loading_failed(), "nothing failed: nobody answered");
    assert!(view.loading_has_back());
    assert!(
        view.loading_back(&mut game),
        "Escape behind a join's screen does nothing: the window cannot leave"
    );
    assert!(!view.loading());
    assert!(!view.loading_has_back());
    assert_eq!(game.net_role(), None, "the window is still in the session");
    assert_eq!(
        view.load_step(&game, game.joining(), (0, 0)),
        LoadStep::Idle
    );

    // An opening has no Back, as a start has none: a join is the only one that is left.
    let mut opening = Game::new(forest());
    let mut view = GameView::new(device, queue, Quality::Low, None, (320, 180));
    assert_eq!(view.load_step(&opening, None, (0, 0)), LoadStep::Screen);
    assert_eq!(view.loading_state(&opening)["cause"], "open");
    assert!(!view.loading_has_back());
    assert!(!view.loading_back(&mut opening));
    assert!(view.loading());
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

/// The pad as it is when only `button` is down.
fn pad_with(button: fn(&mut PadState)) -> PadState {
    let mut state = PadState::default();
    button(&mut state);
    state
}

fn east(state: &mut PadState) {
    state.east = true;
}

fn start_held(state: &mut PadState) {
    state.start = true;
}

/// A snapshot of the pad `age_ms` before now.
fn pad_at(state: PadState, age_ms: f64) -> PadStep {
    PadStep {
        state,
        age_ms: Some(age_ms),
    }
}

/// What the screen's widgets show for `value` under the binding `name` of the loading screen
/// `game` shows: the text of the widget bound to it, `None` when that widget is not drawn
/// (the binding reads `null`, or its `when` fails).
fn widget_text(game: &Game, progress: &Progress, name: &str) -> Option<String> {
    let screen = game.session().loading_screen(None);
    let shown = screen.shown(progress, &game.game_name(), &game.session().catalog_texts());
    screen
        .widgets
        .widgets
        .iter()
        .zip(shown)
        .find(|(widget, _)| widget.bind.as_deref() == Some(name))
        .and_then(|(_, shown)| shown.text.clone())
}

/// A join's screen says how to leave it, through the loading screen's own document: a widget
/// bound to `loading.leave`, in the engine's default screen and so in every pack's that keeps
/// it, with the words of the language in use (`loading.leave`, `loading.leave.pad`). The
/// binding reads how to leave only while a session is joined, and `null` otherwise: the same
/// widget in a HUD is never drawn, and on an opening's or a start's screen it is not drawn
/// either, for those have no way out.
#[test]
fn a_joins_screen_says_how_to_leave_it_through_its_own_document() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut game = Game::new(World::new("Empty", 1));
    let mut host = Game::new(World::new("Host", 1));
    let url = host.serve(0).expect("the window serves its world");
    let progress = Progress::default();
    // The engine's default screen has the widget, below the tip's place.
    let screen = game.session().loading_screen(None);
    let widget = screen
        .widgets
        .widgets
        .iter()
        .find(|w| w.bind.as_deref() == Some("loading.leave"))
        .expect("the default loading screen has a widget bound to loading.leave");
    assert!(
        matches!(widget.kind, gamecraft_project::hud::Kind::Text { .. }),
        "{:?}",
        widget.kind
    );
    let texts = game.session().catalog_texts();
    // The words by key, with the names as `{value}`; the key names come from the same files.
    assert_eq!(
        texts.text("loading.leave", &[]),
        "{value} leaves this screen."
    );
    assert_eq!(texts.text("key.Escape", &[]), "Escape");
    assert_eq!(texts.text("key.PadEast", &[]), "Pad B");
    // The binding is known to the HUD too: there it reads null, so the widget is never drawn.
    assert_eq!(
        gamecraft_project::loading::binding_kind("loading.leave"),
        Some(BindKind::Text)
    );
    let hud = game
        .host_mut()
        .execute("hud.state", &json!({}))
        .unwrap_or_else(|e| panic!("hud.state: {e}"));
    assert_eq!(hud["bindings"]["loading.leave"], Value::Null, "{hud}");
    let values = |game: &Game, progress: &Progress| {
        gamecraft_project::loading::values(&screen, progress, &game.game_name(), &texts)
            .get("loading.leave")
            .cloned()
    };
    // Not joining: a loading's progress says no way out, and the widget is not drawn.
    assert_eq!(values(&game, &progress), Some(Value::Null));
    assert_eq!(widget_text(&game, &progress, "loading.leave"), None);

    // What the window draws while it joins, from the start menu, without a pad: the screen
    // says how to leave by keyboard.
    let mut view = GameView::new(
        device.clone(),
        queue.clone(),
        Quality::Low,
        None,
        (320, 180),
    );
    assert_eq!(view.load_step(&game, None, (0, 0)), LoadStep::Idle);
    view.advance(&mut game).unwrap();
    game.join_returning(&url).expect("the window joins");
    assert_eq!(game.joining(), Some(Joining::Connecting));
    assert_eq!(
        view.load_step(&game, game.joining(), (0, 0)),
        LoadStep::Screen
    );
    let frame = view.loading_frame(&game).unwrap();
    let hint = frame
        .hud
        .shown
        .iter()
        .find(|s| s.bind.as_deref() == Some("loading.leave"))
        .expect("the hint's widget is evaluated");
    assert!(hint.drawn, "{hint:?}");
    assert_eq!(hint.text.as_deref(), Some("Escape leaves this screen."));
    // The engine's own tip speaks of the game ("Escape opens the pause menu."), which is not
    // true here, and under a line of the same key it read wrong (review of 2026-12-27): while
    // the screen says how to leave, the engine's rotation shows none.
    let tip = frame
        .hud
        .shown
        .iter()
        .find(|s| s.bind.as_deref() == Some("loading.tip"))
        .expect("the tip's widget is evaluated");
    assert!(!tip.drawn, "no engine tip over the hint: {tip:?}");
    // A pad in use: the pad's button is named too, in the language in use.
    game.pad_steps(
        &[PadStep {
            state: PadState::default(),
            age_ms: Some(5.0),
        }],
        1.0 / 60.0,
    );
    let frame = view.loading_frame(&game).unwrap();
    let text = frame
        .hud
        .shown
        .iter()
        .find(|s| s.bind.as_deref() == Some("loading.leave"))
        .and_then(|s| s.text.clone());
    assert_eq!(text.as_deref(), Some("Escape / Pad B leaves this screen."));
    // Once the join is left the hint is gone: nothing loads.
    assert!(view.loading_back(&mut game));
    assert_eq!(game.joining(), None);
    assert!(view.loading_frame(&game).is_none(), "nothing loads");
    host.leave().expect("net.leave");
}

/// The pad's Back button leaves a join at every stage of it, to where the player came from:
/// from the start menu back to it, from a world that plays back to it. A join stands behind
/// the screen that hides the world nobody saw, and behind it the pad was nobody's: only
/// Escape got out (2026-12-26). The pad's east button (B) is Back on it, as it is in a menu.
#[test]
fn the_pads_back_button_leaves_a_join_at_every_stage() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    // A host that serves and is never framed: it takes the connection and its handshake, and
    // nobody reads the hello, so the join stands on its connecting stage.
    let mut host = Game::new(World::new("Host", 1));
    let url = host.serve(0).expect("the window serves its world");
    let new_view = |device, queue| GameView::new(device, queue, Quality::Low, None, (320, 180));
    let east_down = pad_at(pad_with(east), 10.0);
    let up = pad_at(PadState::default(), 0.0);
    // One frame of the window as `App` runs it: the pad first, then the game's frame, and the
    // pad's Back on the screen as Escape is.
    // One frame as `App::frame` runs it: the view says whether its screen hides a world
    // nobody saw, the pad is read, and the pad's Back leaves the screen as Escape does.
    let frame = |game: &mut Game, view: &mut GameView, steps: &[PadStep]| {
        let _ = view.load_step(game, game.joining(), (0, 0));
        game.hold_input(view.loading_unseen());
        game.pad_steps(steps, 1.0 / 60.0);
        let back = game.pad_back() && view.loading_has_back();
        view.advance(game).unwrap();
        if back {
            assert!(view.loading_back(game));
        }
    };

    // From the start menu: the join leaves the window at its start menu, as it stood.
    let mut game = Game::open(
        World::new("Menu", 1),
        &Start {
            menu: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(game.at_start_menu(), "the start menu is shown first");
    let mut view = new_view(device.clone(), queue.clone());
    assert_eq!(view.load_step(&game, None, (0, 0)), LoadStep::Idle);
    game.join_returning(&url).expect("the window joins");
    assert_eq!(game.joining(), Some(Joining::Connecting));
    frame(&mut game, &mut view, &[east_down]);
    assert_eq!(
        game.net_role(),
        None,
        "Pad B left the join at once: {:?}",
        game.net_brief()
    );
    assert!(!view.loading());
    // The window's own world starts again as after any `net.leave`, in slices: the start menu
    // is back over it, where the player came from.
    for _ in 0..200 {
        let step = view.load_step(&game, None, (0, 0));
        view.advance(&mut game).unwrap();
        if game.at_start_menu() && step == LoadStep::Idle {
            break;
        }
    }
    assert!(
        game.at_start_menu(),
        "back where the player came from: the start menu"
    );
    assert_eq!(view.load_step(&game, None, (0, 0)), LoadStep::Idle);
    // The button is still down: its release is nothing, and no menu is navigated by it.
    frame(&mut game, &mut view, &[up]);
    assert!(game.at_start_menu(), "the release of Pad B does nothing");

    // From a world that plays: back to that world, playing.
    let mut game = Game::new(World::new("Playing", 1));
    let mut view = new_view(device.clone(), queue.clone());
    assert_eq!(view.load_step(&game, None, (0, 0)), LoadStep::Idle);
    view.advance(&mut game).unwrap();
    game.frame(0.5);
    assert!(game.session().is_playing());
    game.join_returning(&url).expect("the window joins");
    assert_eq!(game.joining(), Some(Joining::Connecting));
    frame(&mut game, &mut view, &[east_down]);
    assert_eq!(game.net_role(), None, "Pad B left the join");
    assert!(!view.loading());
    assert!(
        game.session().is_playing(),
        "its own world plays here again"
    );
    frame(&mut game, &mut view, &[up]);
    // The stage of receiving: seated, and the world not come yet. A screen drawn for a join
    // at that stage is left the same.
    game.join_returning(&url).expect("the window joins");
    assert_eq!(
        view.load_step(&game, Some(Joining::Receiving), (0, 0)),
        LoadStep::Screen
    );
    assert!(view.loading_has_back());
    // A frame of that stage: the screen stays as drawn, the pad is read behind it.
    game.hold_input(view.loading_unseen());
    game.pad_steps(&[east_down], 1.0 / 60.0);
    assert!(game.pad_back(), "Pad B is Back on the receiving stage");
    assert!(view.loading_back(&mut game));
    assert_eq!(game.net_role(), None, "Pad B left the join that received");
    assert!(!view.loading());
    // The stage after a failure: its Back button leaves too.
    game.join_returning(&url).expect("the window joins");
    assert_eq!(
        view.load_step(&game, Some(Joining::Connecting), (0, 0)),
        LoadStep::Screen
    );
    assert_eq!(
        view.load_step(&game, Some(Joining::Failed("Nobody there.".into())), (0, 0)),
        LoadStep::Screen
    );
    assert!(view.loading_failed());
    game.hold_input(view.loading_unseen());
    game.pad_steps(&[pad_at(PadState::default(), 10.0)], 1.0 / 60.0);
    game.pad_steps(&[east_down], 1.0 / 60.0);
    assert!(game.pad_back(), "Pad B is Back on a failed join");
    assert!(view.loading_back(&mut game));
    assert_eq!(game.net_role(), None, "Pad B left the failed join");
    host.leave().expect("net.leave");
}

/// A pad's button that is not Back leaves nothing: the join's screen takes the east button
/// alone, as a menu does.
#[test]
fn another_pad_button_leaves_no_join() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut host = Game::new(World::new("Host", 1));
    let url = host.serve(0).expect("the window serves its world");
    let mut game = Game::new(World::new("Empty", 1));
    let mut view = GameView::new(device, queue, Quality::Low, None, (320, 180));
    game.join_returning(&url).expect("the window joins");
    assert_eq!(
        view.load_step(&game, Some(Joining::Connecting), (0, 0)),
        LoadStep::Screen
    );
    game.pad_steps(&[pad_at(pad_with(start_held), 10.0)], 1.0 / 60.0);
    assert!(!game.pad_back(), "Start is not Back");
    assert!(view.loading(), "the join's screen stands");
    assert_eq!(game.net_role(), Some("client"));
    host.leave().expect("net.leave");
    game.leave().expect("net.leave");
}

/// Draws a loading screen of `size` to `out/join-hint-<name>.png` and answers its pixels.
struct Picture {
    device: wgpu::Device,
    queue: wgpu::Queue,
    size: (u32, u32),
}

impl Picture {
    fn new(device: wgpu::Device, queue: wgpu::Queue, size: (u32, u32)) -> Picture {
        Picture {
            device,
            queue,
            size,
        }
    }

    fn draw(&self, view: &mut GameView, game: &mut Game, name: &str) {
        let (width, height) = self.size;
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("picture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let target = texture.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        view.provide_assets(game.poll_assets());
        view.draw_loading(game, &target, &mut encoder).unwrap();
        let row = width * 4;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: u64::from(row * height),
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
        self.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| ());
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        let rgba = buffer.slice(..).get_mapped_range().unwrap().to_vec();
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
        std::fs::create_dir_all(&dir).unwrap();
        let png = gamecraft_render::image::encode_png(&rgba, width, height).unwrap();
        std::fs::write(dir.join(format!("join-hint-{name}.png")), png).unwrap();
    }
}

/// The screen of a join before and after it says how to leave (2026-12-27): the engine's
/// default screen while a join connects, without the hint (the screen as it was: its widget
/// taken out) and with it, a pad in use; at 1280 by 720 and at 640 by 360. The pictures are
/// `out/join-hint-before-1280x720.png`, `out/join-hint-after-1280x720.png`,
/// `out/join-hint-before-640x360.png` and `out/join-hint-after-640x360.png`.
#[test]
fn pictures_of_a_joins_screen_before_and_after_it_says_how_to_leave() {
    let Some((_guard, device, queue)) = gpu() else {
        return;
    };
    let mut host = Game::new(World::new("Host", 1));
    let url = host.serve(0).expect("the window serves its world");
    for (width, height) in [(1280, 720), (640, 360)] {
        let name = format!("{width}x{height}");
        // Before: the default screen without the hint's widget.
        let mut game = Game::new(World::new("Empty", 1));
        // The default file with the hint's widget taken out, read as a pack's file is.
        let mut file: serde_json::Value =
            serde_json::from_str(gamecraft_project::loading::builtin_text()).unwrap();
        file["widgets"]
            .as_array_mut()
            .unwrap()
            .retain(|w| w["bind"] != "loading.leave");
        let screen = gamecraft_project::loading::LoadingScreen::parse(
            &file.to_string(),
            "loading/default.json",
        )
        .unwrap();
        assert_eq!(
            screen.widgets.widgets.len(),
            5,
            "title, bar, stage, count and tip"
        );
        // The only screen of the catalog, in the engine's own place: the one a window asks
        // for when it names none.
        let mut catalog = gamecraft_project::loading::Catalog::engine();
        catalog.screens.clear();
        catalog.screens.push((std::sync::Arc::new(screen), None));
        game.session_mut().set_loading_screens(catalog);
        let mut view = GameView::new(
            device.clone(),
            queue.clone(),
            Quality::Low,
            None,
            (width, height),
        );
        game.join_returning(&url).expect("the window joins");
        assert_eq!(
            view.load_step(&game, Some(Joining::Connecting), (0, 0)),
            LoadStep::Screen
        );
        let frame = view.loading_frame(&game).unwrap();
        let drawn: Vec<&str> = frame
            .hud
            .shown
            .iter()
            .filter(|s| s.drawn)
            .filter_map(|s| s.bind.as_deref())
            .collect();
        assert_eq!(
            drawn,
            [
                "loading.title",
                "loading.fraction",
                "loading.stage",
                "loading.tip"
            ],
            "no hint before"
        );
        Picture::new(device.clone(), queue.clone(), (width, height)).draw(
            &mut view,
            &mut game,
            &format!("before-{name}"),
        );
        assert!(view.loading_back(&mut game));
        assert_eq!(game.net_role(), None);

        // After: the default screen, a pad in use, the hint in the language in use.
        let mut game = Game::new(World::new("Empty", 1));
        game.pad_steps(
            &[PadStep {
                state: PadState::default(),
                age_ms: Some(5.0),
            }],
            1.0 / 60.0,
        );
        assert!(game.pad_in_use());
        let mut view = GameView::new(
            device.clone(),
            queue.clone(),
            Quality::Low,
            None,
            (width, height),
        );
        game.join_returning(&url).expect("the window joins");
        assert_eq!(
            view.load_step(&game, Some(Joining::Connecting), (0, 0)),
            LoadStep::Screen
        );
        let frame = view.loading_frame(&game).unwrap();
        // The connecting stage counts nothing, so its count is not drawn, and the engine's
        // tip steps aside for the hint: title, bar, stage, and the hint.
        let drawn: Vec<&str> = frame
            .hud
            .shown
            .iter()
            .filter(|s| s.drawn)
            .filter_map(|s| s.bind.as_deref())
            .collect();
        assert_eq!(
            drawn,
            [
                "loading.title",
                "loading.fraction",
                "loading.stage",
                "loading.leave"
            ],
            "the three and the hint"
        );
        let hint = frame
            .hud
            .shown
            .iter()
            .find(|s| s.bind.as_deref() == Some("loading.leave"))
            .expect("the hint is shown");
        assert!(hint.drawn, "{hint:?}");
        assert_eq!(
            hint.text.as_deref(),
            Some("Escape / Pad B leaves this screen.")
        );
        Picture::new(device.clone(), queue.clone(), (width, height)).draw(
            &mut view,
            &mut game,
            &format!("after-{name}"),
        );
        assert!(view.loading_back(&mut game));
        assert_eq!(game.net_role(), None);
    }
    host.leave().expect("net.leave");
}
