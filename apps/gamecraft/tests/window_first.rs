//! A window whose game is still being read (`docs/design/hud.md`, *The window opens first*):
//! its loading screen is drawn before a file of the project is there, takes the pack's look
//! when that is known, and says why a game cannot be opened, with a button that closes.
//!
//! Skips without an adapter (and fails with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft::args::Args;
use gamecraft::game::{Game, Start};
use gamecraft::loading::{Joining, LONG_SLICE_MS, LoadStep, SLICE_MS};
use gamecraft::opening::{Ask, News, Opening};
use gamecraft::view::GameView;
use gamecraft_engine::controls::Input;
use gamecraft_render::loading::{back_button, on_back};
use gamecraft_render::{Quality, headless_gpu};
use gamecraft_world::World;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const WIDTH: u32 = 640;
const HEIGHT: u32 = 360;

struct Canvas {
    device: wgpu::Device,
    queue: wgpu::Queue,
    texture: wgpu::Texture,
}

impl Canvas {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Canvas {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("canvas"),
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
        Canvas {
            device: device.clone(),
            queue: queue.clone(),
            texture,
        }
    }

    /// The loading screen of `game` in `view`, read back and written to `out/<name>.png`.
    fn screen(&self, view: &mut GameView, game: &mut Game, name: &str) -> Vec<u8> {
        let target = self.texture.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        view.provide_assets(game.poll_assets());
        view.draw_loading(game, &target, &mut encoder).unwrap();
        let row = WIDTH * 4;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: u64::from(row * HEIGHT),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
            },
            self.texture.size(),
        );
        self.queue.submit([encoder.finish()]);
        buffer.slice(..).map_async(wgpu::MapMode::Read, |_| ());
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        let rgba = buffer.slice(..).get_mapped_range().unwrap().to_vec();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
        std::fs::create_dir_all(&dir).unwrap();
        let png = gamecraft_render::image::encode_png(&rgba, WIDTH, HEIGHT).unwrap();
        std::fs::write(dir.join(format!("window-first-{name}.png")), png).unwrap();
        rgba
    }
}

/// A project of one pack in a folder of its own, removed at the end.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str, layer: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("gc-first-{name}-{}", std::process::id()));
        for (path, text) in [
            (
                "pack.json",
                r#"{"gamecraft_pack": 1, "id": "tiny", "name": "Tiny", "version": "1.0.0",
                    "worlds": ["main"]}"#,
            ),
            (
                "worlds/main/world.json",
                r#"{"name": "Tiny Isle", "seed": 3}"#,
            ),
            ("worlds/main/layers/base.json", layer),
            (
                "loading/default.json",
                r#"{"gamecraft_loading": 1, "id": "default",
                    "background": {"color": [0.25, 0.02, 0.02, 1]},
                    "widgets": [
                      {"kind": "text", "anchor": "center", "offset": [0, -0.1], "size": 0.08,
                       "bind": "loading.title", "color": [1, 0.9, 0.6, 1]},
                      {"kind": "bar", "anchor": "center", "offset": [0, 0], "size": 0.03,
                       "length": 1.0, "range": [0, 1], "bind": "loading.fraction",
                       "color": [1, 0.75, 0.2, 1], "back_color": [0, 0, 0, 0.5]}
                    ]}"#,
            ),
        ] {
            let path = dir.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        Folder(dir)
    }

    /// The window's opening of the game in this folder; with `play`, as `--play` starts it:
    /// at once, in slices behind the screen.
    fn open(&self, play: bool) -> Opening {
        let args = Args {
            world: Some(self.0.clone()),
            play,
            ..Args::default()
        };
        Opening::begin(Ask::of(&args).unwrap()).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn next(opening: &mut Opening) -> News {
    let clock = Instant::now();
    loop {
        match opening.news() {
            News::Nothing if clock.elapsed() < Duration::from_secs(60) => {
                std::thread::sleep(Duration::from_millis(1));
            }
            news => return news,
        }
    }
}

#[test]
fn the_screen_is_there_before_the_game_and_says_why_there_is_none() {
    let (device, queue) = match headless_gpu() {
        Ok(gpu) => gpu,
        Err(e) if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") => {
            panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}")
        }
        Err(e) => {
            println!("skipping GPU test: {e}");
            return;
        }
    };
    let canvas = Canvas::new(&device, &queue);
    let window = || {
        let size = (WIDTH, HEIGHT);
        GameView::new(device.clone(), queue.clone(), Quality::Low, None, size)
    };

    let good = Folder::new("good", r#"{"gamecraft_layer": 1, "entities": []}"#);
    let mut opening = good.open(false);
    let mut view = window();
    // Nothing is heard of the reading yet: the engine's own screen.
    let progress = opening.progress();
    assert_eq!(view.open_step(progress, None), LoadStep::Screen);
    let state = view.loading_state(opening.shown());
    assert_eq!(
        (&state["stage"], &state["cause"]),
        (&"project".into(), &"open".into())
    );
    let plain = canvas.screen(&mut view, opening.shown(), "1-plain");
    // The pack's look, with nothing of the project but its small files.
    assert!(matches!(next(&mut opening), News::Cover));
    view.open_step((1, 4), None);
    let covered = canvas.screen(&mut view, opening.shown(), "2-pack");
    assert_ne!(plain, covered);
    let bar = view.loading_state(opening.shown())["fraction"].clone();
    let News::Game(mut game) = next(&mut opening) else {
        panic!("the game is read");
    };
    // The game's own loading goes on with the same screen and the same bar.
    let step = view.load_step(&game, None, (0, 1));
    assert_eq!(step, LoadStep::Screen);
    let state = view.loading_state(&game);
    assert_eq!(state["stage"], "files");
    assert!(state["fraction"].as_f64().unwrap() >= bar.as_f64().unwrap());
    canvas.screen(&mut view, &mut game, "3-game");

    // A game that plays as it opens: its start goes on from there too.
    let start = Start {
        slices: true,
        menu: false,
        ..Start::default()
    };
    let playing = Game::from_project(&good.0, &start).unwrap();
    let mut view = window();
    view.open_step((3, 4), None);
    let bar = view.loading_state(&playing)["fraction"].as_f64().unwrap();
    assert!(bar > 0.0);
    view.load_step(&playing, None, (0, 1));
    let state = view.loading_state(&playing);
    assert_eq!(state["stage"], "start");
    assert!(state["fraction"].as_f64().unwrap() >= bar, "{state}");

    // A slice grows with what a picture costs, within bounds, and only under the screen.
    assert_eq!(view.slice_ms(), SLICE_MS);
    view.screen_took(3.0);
    assert!((view.slice_ms() - 57.0).abs() < 1e-9, "{}", view.slice_ms());
    view.screen_took(40.0);
    assert_eq!(view.slice_ms(), LONG_SLICE_MS);
    assert_eq!(window().slice_ms(), SLICE_MS);

    // What is wrong with a file is told on the pack's own screen, with a button to close.
    let broken = Folder::new("broken", "{ not json");
    let mut opening = broken.open(false);
    let mut view = window();
    assert!(matches!(next(&mut opening), News::Cover));
    view.open_step((0, 0), None);
    assert!(!view.loading_failed());
    let News::Refused(why) = next(&mut opening) else {
        panic!("the layer is refused");
    };
    assert!(why.contains("base.json"), "{why}");
    view.open_step(opening.progress(), opening.why());
    assert!(view.loading_failed());
    let frame = view.loading_frame(opening.shown()).unwrap();
    assert_eq!(frame.error.as_deref(), opening.why());
    assert_eq!(frame.back, "Close");
    let refused = canvas.screen(&mut view, opening.shown(), "4-refused");
    assert_ne!(refused, covered);
}

/// The adapter of the tests below, or `None` without one: they skip, and fail when a GPU is
/// required.
fn adapter() -> Option<(wgpu::Device, wgpu::Queue)> {
    match headless_gpu() {
        Ok(gpu) => Some(gpu),
        Err(e) if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") => {
            panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}")
        }
        Err(e) => {
            println!("skipping GPU test: {e}");
            None
        }
    }
}

/// The frames of a window while the game in `folder` is read (`App::opening_frame`): each
/// draws the screen of how far the reading is, until the game is there.
fn read(folder: &Folder, play: bool, view: &mut GameView) -> Game {
    let mut opening = folder.open(play);
    loop {
        view.open_step(opening.progress(), opening.why());
        match next(&mut opening) {
            News::Game(game) => return *game,
            News::Cover | News::Nothing => {}
            News::Refused(why) => panic!("the game is refused: {why}"),
        }
    }
}

/// A join asked at once after the game is read (`gamecraft --net URL PROJECT`, which joins in
/// `App::take_game`) is a join like one from the menu: its screen is the join's, Escape is Back
/// on it while nobody answers (`GameView::loading_back`), and a refusal fails it, with its Back
/// button (`GameView::loading_has_back`, `GameView::loading_failed`).
///
/// Seen after the merge of the window that opens first with the one that holds the input: the
/// reading's loader, of the cause `open`, was kept for the join, so the screen said `open`,
/// Escape was nobody's behind it, and a refusal never failed it, so its button never came.
#[test]
fn a_join_asked_at_once_after_the_game_is_read_is_a_join_with_its_way_out() {
    let Some((device, queue)) = adapter() else {
        return;
    };
    // A host that serves and shows no frame: it takes the connection and its handshake, and
    // nobody reads the hello, so the join stands.
    let mut host = Game::new(World::new("Host", 1));
    let url = host.serve(0).expect("the window serves its world");
    let good = Folder::new("join", r#"{"gamecraft_layer": 1, "entities": []}"#);
    let mut view = GameView::new(
        device.clone(),
        queue.clone(),
        Quality::Low,
        None,
        (WIDTH, HEIGHT),
    );
    let mut game = read(&good, false, &mut view);
    game.join_returning(&url).expect("the window joins");
    assert_eq!(game.joining(), Some(Joining::Connecting));
    assert_eq!(
        view.load_step(&game, game.joining(), (0, 0)),
        LoadStep::Screen
    );
    let state = view.loading_state(&game);
    assert_eq!(state["cause"], "join", "{state}");
    assert_eq!(state["stage"], "connect", "{state}");
    assert!(!view.loading_failed(), "nothing failed: nobody answered");
    assert!(
        view.loading_has_back(),
        "Escape behind the join's screen does nothing: the window cannot leave"
    );
    assert!(view.loading_back(&mut game));
    assert!(!view.loading());
    assert_eq!(game.net_role(), None, "the window is still in the session");

    // A session that refuses: the screen says why, with its Back button, and Back leaves it.
    let mut view = GameView::new(device, queue, Quality::Low, None, (WIDTH, HEIGHT));
    let mut game = read(&good, false, &mut view);
    assert_eq!(
        view.load_step(&game, Some(Joining::Connecting), (0, 0)),
        LoadStep::Screen
    );
    let why = "The session at ws://127.0.0.1:9/ refused this window: it is full.";
    assert_eq!(
        view.load_step(&game, Some(Joining::Failed(why.into())), (0, 0)),
        LoadStep::Screen
    );
    let state = view.loading_state(&game);
    assert_eq!(state["error"], why, "{state}");
    assert!(
        view.loading_failed(),
        "a refusal does not fail the join's screen"
    );
    let frame = view.loading_frame(&game).unwrap();
    assert_eq!(frame.back, "Back");
    assert!(view.loading_back(&mut game));
    assert!(!view.loading());
}

/// What was pressed while the game was read reaches nothing: the reading has no input of its
/// own, and the game that comes is nobody's from its first frame on, as behind any screen over
/// a world not seen yet (`Game::behind_the_screen`), the reading's loader among them
/// (`GameView::loading_unseen`). A key, a button and a notch of the wheel that come as the game
/// comes are not kept for when the screen is gone; a press after it is the game's. The game is
/// one started with `--play`: its start goes on behind the screen that read it.
#[test]
fn what_is_pressed_as_the_game_comes_from_the_reading_is_nobodys_and_is_not_kept() {
    let Some((device, queue)) = adapter() else {
        return;
    };
    let good = Folder::new("held", r#"{"gamecraft_layer": 1, "entities": []}"#);
    let mut view = GameView::new(device, queue, Quality::Low, None, (WIDTH, HEIGHT));
    let mut game = read(&good, true, &mut view);
    // The window's frame after the reading (`App::take_game`, then `Gpu::draw`): the screen
    // stays, and goes on from the reading's bar.
    assert_eq!(view.load_step(&game, None, (0, 0)), LoadStep::Screen);
    assert_eq!(view.loading_state(&game)["stage"], "start");
    assert!(view.loading_unseen());
    game.hold_input(view.loading_unseen());
    let _ = game.input(Input::KeyW, true);
    let _ = game.input(Input::MouseLeft, true);
    assert!(game.wheel(true).is_none());
    assert!(
        !game.key_held(Input::KeyW) && !game.key_held(Input::MouseLeft),
        "a press as the game came reached it"
    );
    // Their releases behind the screen are nobody's too.
    let _ = game.input(Input::KeyW, false);
    let _ = game.input(Input::MouseLeft, false);
    let mut screens = 1;
    loop {
        game.frame(1.0 / 60.0);
        view.provide_assets(game.poll_assets());
        view.provide_models_ahead(game.take_models_ahead());
        let step = view.load_step(&game, None, game.assets_progress());
        game.hold_ticks(view.starting());
        game.hold_input(view.loading_unseen());
        if step != LoadStep::Screen {
            view.advance(&mut game).unwrap();
            if !view.loading() {
                break;
            }
        } else {
            screens += 1;
            assert!(screens < 100_000, "loading does not end");
        }
    }
    assert!(screens > 1, "no screen stood after the reading");
    game.hold_input(view.loading_unseen());
    let _ = game.input(Input::KeyW, true);
    assert!(
        game.key_held(Input::KeyW),
        "once the screen is seen a press is the game's"
    );
    assert!(
        !game.key_held(Input::MouseLeft),
        "the button pressed behind the screen was kept"
    );
}

/// The Close of a game that cannot be opened answers to the pointer as to Enter and Escape.
/// The window asks the view whether the loading failed (`GameView::loading_failed`: the gate
/// of Enter and of a click on the button) and whether Back does something
/// (`GameView::loading_has_back`: the gate of Escape), and hit-tests the button the picture
/// draws (`back_button`), whose words are Close. The window has nothing to go back to, so Back
/// closes it (`App::loading_back`): the opening is failed, which is what that asks.
#[test]
fn the_close_of_a_game_that_cannot_be_opened_is_the_back_button_of_a_failed_loading() {
    let Some((device, queue)) = adapter() else {
        return;
    };
    let broken = Folder::new("close", "{ not json");
    let mut opening = broken.open(false);
    let mut view = GameView::new(device, queue, Quality::Low, None, (WIDTH, HEIGHT));
    assert!(matches!(next(&mut opening), News::Cover));
    view.open_step((0, 0), None);
    assert!(!view.loading_failed());
    let News::Refused(_) = next(&mut opening) else {
        panic!("the layer is refused");
    };
    view.open_step(opening.progress(), opening.why());
    assert!(
        view.loading_failed(),
        "Enter and a click on Close do nothing"
    );
    assert!(view.loading_has_back(), "Escape does nothing");
    assert!(
        opening.failed(),
        "Back would leave a screen instead of closing"
    );
    let frame = view.loading_frame(opening.shown()).unwrap();
    assert_eq!(frame.back, "Close");
    let (width, height) = view.size();
    let size = [width as f32, height as f32];
    let theme = view.theme();
    let [x0, y0, x1, y1] = back_button(size, &theme);
    let centre = [(x0 + x1) / 2.0, (y0 + y1) / 2.0];
    assert!(on_back(centre, size, &theme));
    assert!(
        !on_back([1.0, 1.0], size, &theme),
        "a click beside Close closes"
    );
    assert!(!on_back([x0 - 1.0, centre[1]], size, &theme));
    assert!(!on_back([centre[0], y1 + 1.0], size, &theme));
}
