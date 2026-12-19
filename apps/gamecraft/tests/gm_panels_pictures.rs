//! Pictures of the rest of the game master's panels (`docs/design/game-master-ui.md`, §4):
//! the head of the left panel with the inspector open and the selection's queue as rows,
//! scrolled by the wheel to the rows under the queue, the sides panel, the quick moves of the
//! Skirmish pack's `menus/game-master.json` under the world panel (its `Storm` button sends
//! `environment.set` and the picture darkens), the inspector in nl-BE with its foot line
//! saying what the hovered row does, and the keys panel with a text twice as tall, its labels
//! whole and the band of the chips inside the window. Every step is given with the mouse and
//! the keys, as a player gives them. Writes `out/gm-panels-head.png`,
//! `out/gm-panels-queue.png`, `out/gm-panels-queue-scrolled.png`,
//! `out/gm-panels-queue-taken.png`, `out/gm-panels-sides.png`,
//! `out/gm-panels-quick-moves.png`, `out/gm-panels-nl-BE.png` and `out/gm-panels-text-200.png`
//! at the workspace root, to look at.
//!
//! The pictures show text, so the test checks them by numbers: the pixels a plate changes
//! where the screen laid a row out, and none at all in the middle the screen keeps clear
//! while the world stands still (the window is paused); and it checks what the clicks send.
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
use gamecraft_gm::KEEP_CLEAR;
use gamecraft_math::DVec3;
use gamecraft_render::inventory::Area;
use gamecraft_render::panel::{self, PanelRowKind};
use gamecraft_render::{Quality, encode_png, headless_gpu};
use gamecraft_sim::DT;
use gamecraft_world::EntityId;
use serde_json::{Value, json};
use std::collections::BTreeMap;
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

fn press(game: &mut Game, input: Input) {
    game.input(input, true);
    game.input(input, false);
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

/// The screen as the window lays it out now.
fn screen(game: &Game) -> gamecraft_render::panel::PanelFrame {
    game.gm_panels(WIDTH, HEIGHT).expect("the screen")
}

/// The left panel (the one with a title), as the window lays it out now.
fn left_panel(game: &Game) -> gamecraft_render::panel::Panel {
    screen(game)
        .panels
        .into_iter()
        .find(|p| !p.title.is_empty())
        .expect("the left panel")
}

/// The band of the chips: the strip whose rows are chips.
fn band(game: &Game) -> gamecraft_render::panel::Panel {
    screen(game)
        .panels
        .into_iter()
        .find(|p| p.title.is_empty() && p.rows.iter().any(|r| r.id.starts_with("chip:")))
        .expect("the band")
}

/// The left panel's row whose label is `label` and whose detail `detail` (empty for any),
/// as the window lays it out now.
fn row_of(game: &Game, label: &str, detail: &str) -> gamecraft_render::panel::PanelRow {
    screen(game)
        .panels
        .iter()
        .flat_map(|p| p.rows.iter())
        .find(|r| {
            r.id.starts_with("row:") && r.text == label && (detail.is_empty() || r.detail == detail)
        })
        .unwrap_or_else(|| panic!("no row {label} {detail}"))
        .clone()
}

/// A click of the left button on the centre of the screen's row of `id`.
fn click_row(game: &mut Game, id: &str) -> Area {
    let row = screen(game).row(id).expect(id).area;
    let [x, y] = row.centre();
    game.cursor(f64::from(x), f64::from(y), SIZE[0], SIZE[1]);
    press(game, Input::MouseLeft);
    row
}

/// A click of the left button at `at`, in the window's pixels.
fn click_at(game: &mut Game, at: [f64; 2]) {
    game.cursor(at[0], at[1], SIZE[0], SIZE[1]);
    press(game, Input::MouseLeft);
}

/// The head of the left panel: its segments as `(word, key)`, and the one lit.
fn head(game: &Game) -> (Vec<(String, String)>, Option<usize>) {
    match &screen(game).row("head").expect("the head").kind {
        PanelRowKind::Head { segments, lit, .. } => (
            segments
                .iter()
                .map(|s| (s.word.clone(), s.key.clone()))
                .collect(),
            *lit,
        ),
        other => panic!("the head is not a head: {other:?}"),
    }
}

/// A click on the `n`th segment of the head.
fn click_head(game: &mut Game, n: usize) {
    let frame = screen(game);
    let row = frame.row("head").expect("the head").clone();
    let PanelRowKind::Head { segments, caps, .. } = &row.kind else {
        panic!("the head");
    };
    let caps = *caps;
    let places = panel::head_segments(&game.gm_measure(), &row.area, caps, segments);
    let [x, y] = places.get(n).expect("a segment").centre();
    click_at(game, [f64::from(x), f64::from(y)]);
}

/// The text of the foot line.
fn foot(game: &Game) -> String {
    let row = screen(game).row("foot").expect("the foot").clone();
    match row.kind {
        PanelRowKind::Foot { .. } => row.text,
        other => panic!("the foot is not a foot: {other:?}"),
    }
}

/// The journal's entries since `before` that change something.
fn changes(game: &Game, before: usize) -> Vec<(String, Value)> {
    game.session()
        .journal()
        .unwrap()
        .entries
        .iter()
        .skip(before)
        .filter(|e| !matches!(e.command.as_str(), "gm.overview" | "prefab.list"))
        .map(|e| (e.command.clone(), e.params.clone()))
        .collect()
}

/// A character with health and a side (`team` empty: no behaviour, so no side).
fn character(game: &mut Game, name: &str, at: [f64; 2], team: &str) -> EntityId {
    let mut components = vec![
        json!({"type": "character"}),
        json!({"type": "health", "max": 100, "current": 100}),
    ];
    if !team.is_empty() {
        components.push(json!({"type": "behaviour", "mode": "idle", "team": team}));
    }
    let added = game
        .session_mut()
        .run(
            "entity.add",
            &json!({"name": name, "at": at, "components": components}),
        )
        .unwrap();
    EntityId(added["id"].as_u64().unwrap())
}

/// The example valley with the game master on, the free camera over Scout and three
/// characters beside it: Alpha 1 of the blue side, Red 1 of the red side across, and a
/// wanderer without a side. The window is paused, so what changes between two plates is the
/// screen's. Returns the game, the three, and the home point.
struct Scene {
    game: Game,
    alpha: EntityId,
    red: EntityId,
    wanderer: EntityId,
    home: DVec3,
}

fn scene() -> Scene {
    scene_with(|_| {})
}

/// [`scene`] after `setup` ran on the game before the game master's mode opens (what opening
/// a project hands the session: its menus and its languages).
fn scene_with(setup: impl FnOnce(&mut Game)) -> Scene {
    let mut world = example_world();
    world.view.game_master = true;
    let mut game = Game::new(world);
    setup(&mut game);
    let scout = game.player().unwrap();
    frames(&mut game, 3);
    let home = position(&game, scout);
    game.input(Input::F10, true);
    game.input(Input::F10, false);
    let look = home + DVec3::new(0.0, 0.0, -8.0);
    game.place_free_camera(look + DVec3::new(2.0, 24.0, 30.0), look);
    frames(&mut game, 2);
    // The window plays Scout: of the blue side, so blue is the player's side and comes first.
    game.session_mut()
        .run(
            "entity.set_component",
            &json!({"id": scout.0, "component": {"type": "behaviour", "mode": "idle", "team": "blue"}}),
        )
        .unwrap();
    let alpha = character(&mut game, "Alpha 1", [home.x + 5.0, home.z + 2.0], "blue");
    let red = character(&mut game, "Red 1", [home.x - 6.0, home.z - 10.0], "red");
    let wanderer = character(&mut game, "Wanderer", [home.x + 9.0, home.z - 4.0], "");
    for step in 1..12 {
        if seen_at(&game, alpha).is_some() {
            break;
        }
        let south = 2.0 + 1.5 * f64::from(step);
        game.session_mut()
            .run(
                "entity.set",
                &json!({"id": alpha.0, "at": [home.x + 5.0, home.z + south]}),
            )
            .unwrap();
    }
    assert!(
        seen_at(&game, alpha).is_some(),
        "Alpha 1 is hidden from the camera"
    );
    // The picture's size reaches the mode with a cursor event (one on open ground, far from
    // every character).
    game.cursor(5.0, 40.0, SIZE[0], SIZE[1]);
    frames(&mut game, 2);
    press(&mut game, Input::KeyP);
    frames(&mut game, 2);
    Scene {
        game,
        alpha,
        red,
        wanderer,
        home,
    }
}

/// Selects `id` by a click where its body is drawn.
fn select(game: &mut Game, id: EntityId) {
    let seen = seen_at(game, id).unwrap_or_else(|| panic!("entity {} is hidden", id.0));
    game.cursor(seen[0], seen[1], SIZE[0], SIZE[1]);
    press(game, Input::MouseLeft);
    assert_eq!(
        game.game_master().unwrap().selection().as_slice(),
        &[id],
        "the click selects it"
    );
}

fn view(device: &wgpu::Device, queue: &wgpu::Queue) -> GameView {
    GameView::new(
        device.clone(),
        queue.clone(),
        Quality::Medium,
        None,
        (WIDTH, HEIGHT),
    )
}

#[test]
fn the_head_of_the_left_panel_and_the_queue_of_the_selection() {
    let Some((_one_at_a_time, device, queue)) = gpu() else {
        return;
    };
    let texture = target(&device);
    let surface = texture.create_view(&Default::default());
    let mut view = view(&device, &queue);
    let Scene {
        mut game,
        alpha,
        red: _,
        wanderer: _,
        home,
    } = scene();
    // A move under way and four waiting behind it, to whole metres (as the rows say them):
    // with the rows measured by the font, two waiting orders fit the inspector at 960 x 540,
    // four do not.
    let (hx, hz) = (home.x.round(), home.z.round());
    let points = [
        [hx + 2.0, hz - 14.0],
        [hx - 3.0, hz - 20.0],
        [hx + 6.0, hz - 9.0],
        [hx - 7.0, hz - 4.0],
    ];
    game.session_mut()
        .run(
            "gm.order",
            &json!({"entity": alpha.0, "order": "move", "point": [hx, hz - 6.0]}),
        )
        .unwrap();
    for point in points {
        game.session_mut()
            .run(
                "gm.order",
                &json!({"entity": alpha.0, "order": "move", "point": point, "queue": true}),
            )
            .unwrap();
    }
    let draw = |game: &mut Game, view: &mut GameView| {
        let mut encoder = device.create_command_encoder(&Default::default());
        let problems = view.draw(game, &surface, &mut encoder).unwrap();
        for problem in &problems {
            println!("renderer: {problem}");
        }
        queue.submit([encoder.finish()]);
    };

    // Nothing open: no left panel, the picture clear but for the strips.
    frames(&mut game, 2);
    assert!(
        screen(&game).panels.iter().all(|p| p.title.is_empty()),
        "no left panel with nothing open"
    );
    draw(&mut game, &mut view);
    let bare = read_back(&device, &queue, &texture);

    // The `I` key opens the inspector: its head over its one row (nothing is selected) and
    // its foot line, the inspector's segment lit.
    let before = game.session().journal().unwrap().entries.len();
    press(&mut game, Input::KeyI);
    frames(&mut game, 2);
    let (segments, lit) = head(&game);
    assert_eq!(
        segments
            .iter()
            .map(|(word, _)| word.as_str())
            .collect::<Vec<_>>(),
        ["inspector", "world", "sides", "keys"]
    );
    assert_eq!(lit, Some(0));
    assert_eq!(left_panel(&game).title, "inspector");
    assert_eq!(
        screen(&game).row("row:none").unwrap().text,
        "Select something to inspect it."
    );
    assert!(changes(&game, before).is_empty(), "opening sends nothing");
    draw(&mut game, &mut view);
    let opened = read_back(&device, &queue, &texture);
    save("gm-panels-head.png", &opened);
    let head_area = screen(&game).row("head").unwrap().area;
    let foot_area = screen(&game).row("foot").unwrap().area;
    for (name, area) in [("the head", head_area), ("the foot", foot_area)] {
        let changed = changed_in(&bare, &opened, area);
        println!("pixels changed in {name}: {changed}");
        assert!(changed >= MIN_CHANGED, "{name} is drawn: {changed} pixels");
    }
    let clear = changed_in(&bare, &opened, keep_clear());
    println!("pixels changed in the middle of the picture: {clear}");
    assert_eq!(clear, 0, "no panel enters the middle of the picture");

    // Alpha 1 is selected: the inspector fills, the head lights it, and the queue is four
    // rows under the order, each with its ×.
    select(&mut game, alpha);
    frames(&mut game, 2);
    assert_eq!(head(&game).1, Some(0));
    assert_eq!(left_panel(&game).title, "inspector");
    let order = row_of(&game, "Order", "move, 4 waiting");
    let first = row_of(
        &game,
        &format!("1. move to ({:.0}, {:.0})", points[0][0], points[0][1]),
        "",
    );
    let second = row_of(
        &game,
        &format!("2. move to ({:.0}, {:.0})", points[1][0], points[1][1]),
        "",
    );
    for row in [&first, &second] {
        assert_eq!(
            control(row),
            panel::Control::Cross,
            "{} is drawn with its cross",
            row.text
        );
    }
    assert!(order.area.y < first.area.y && first.area.y < second.area.y);
    assert_eq!(foot(&game), "Arrows choose and change; Enter acts.");
    draw(&mut game, &mut view);
    let waiting = read_back(&device, &queue, &texture);
    save("gm-panels-queue.png", &waiting);
    let panel = left_panel(&game).area;
    assert!(panel.x + panel.w <= KEEP_CLEAR[0] as f32 * SIZE[0] as f32);
    for (name, area) in [
        ("the first order", first.area),
        ("the second order", second.area),
    ] {
        let changed = changed_in(&opened, &waiting, area);
        println!("pixels changed in {name}: {changed}");
        assert!(changed >= MIN_CHANGED, "{name} is drawn: {changed} pixels");
    }
    // (The middle of the picture changed too since `opened`: the selection's ring, badge and
    // waypoints are the mode's, drawn in the world. The panel ends before it.)
    assert!(panel.x + panel.w <= KEEP_CLEAR[0] as f32 * SIZE[0] as f32);

    // The rows do not all fit with four waiting: the wheel over the panel scrolls it to the
    // rows under them, Stance and Group among them, shown whole; the head and the foot stay.
    // (batch19.)
    let said = |game: &Game| -> Vec<String> {
        left_panel(game)
            .rows
            .iter()
            .map(|row| row.text.clone())
            .collect()
    };
    let first_rows = said(&game);
    assert!(!first_rows.iter().any(|t| t == "Group"), "{first_rows:?}");
    let seen = seen_at(&game, alpha).expect("Alpha 1 is seen");
    let area = left_panel(&game).area;
    game.cursor(
        f64::from(area.x + area.w * 0.5),
        f64::from(area.y + area.h * 0.5),
        SIZE[0],
        SIZE[1],
    );
    let mut notches = 0;
    while !said(&game).iter().any(|t| t == "Group") && notches < 32 {
        game.wheel(false);
        frames(&mut game, 1);
        notches += 1;
    }
    frames(&mut game, 1);
    let last_rows = said(&game);
    assert_ne!(first_rows, last_rows, "the wheel scrolled the inspector");
    assert!(
        (1..32).contains(&notches),
        "{notches} notches: {last_rows:?}"
    );
    for label in ["Stance", "Group"] {
        assert!(
            last_rows.iter().any(|t| t == label),
            "{label} is shown after {notches} notches: {last_rows:?}"
        );
    }
    assert!(screen(&game).row("head").is_some(), "the head stays");
    assert!(screen(&game).row("foot").is_some(), "the foot stays");
    // Every control row shown is whole: its height is a whole number of a control's lines.
    let caps = left_panel(&game).caps;
    for row in left_panel(&game)
        .rows
        .iter()
        .filter(|row| row.id.starts_with("row:"))
    {
        let lines = (row.area.h + caps * 0.08) / (panel::CONTROL_LINE * caps);
        assert!(
            (lines - lines.round()).abs() < 0.02,
            "{} is shown whole: {} lines of {}",
            row.text,
            lines,
            row.area.h
        );
    }
    draw(&mut game, &mut view);
    let scrolled = read_back(&device, &queue, &texture);
    save("gm-panels-queue-scrolled.png", &scrolled);
    let changed = changed_in(&waiting, &scrolled, left_panel(&game).area);
    println!("pixels changed in the scrolled panel: {changed}");
    assert!(
        changed >= MIN_CHANGED,
        "the panel scrolled: {changed} pixels"
    );
    // Up again, the pointer where it was: the panel shows the rows it did at first, and its
    // picture is the one before, to the pixel.
    for _ in 0..notches + 4 {
        game.wheel(true);
    }
    // The ring went with the scroll; the up arrow walks it back to the first row.
    for _ in 0..40 {
        press(&mut game, Input::ArrowUp);
    }
    game.cursor(seen[0], seen[1], SIZE[0], SIZE[1]);
    frames(&mut game, 2);
    assert_eq!(said(&game), first_rows);
    draw(&mut game, &mut view);
    let again = read_back(&device, &queue, &texture);
    let changed = changed_in(&waiting, &again, left_panel(&game).area);
    println!("pixels changed in the panel after scrolling back: {changed}");
    assert_eq!(changed, 0, "the panel is as before the wheel");

    // Hovering the second order says in the foot what its cross does.
    let [x, y] = second.area.centre();
    game.cursor(f64::from(x), f64::from(y), SIZE[0], SIZE[1]);
    frames(&mut game, 1);
    assert_eq!(
        foot(&game),
        format!(
            "2. move to ({:.0}, {:.0}): the × takes the order off. Sends gm.waypoint.",
            points[1][0], points[1][1]
        )
    );

    // The × of the second takes it off: one command, and the row is gone.
    let before = game.session().journal().unwrap().entries.len();
    let caps = left_panel(&game).caps;
    let [x, y] = panel::cross_box(&game.gm_measure(), &second.area, caps, &second.text).centre();
    click_at(&mut game, [f64::from(x), f64::from(y)]);
    frames(&mut game, 2);
    assert_eq!(
        changes(&game, before),
        vec![(
            "gm.waypoint".to_string(),
            json!({"entity": [alpha.0], "index": 2, "remove": true})
        )]
    );
    assert_eq!(
        row_of(&game, "Order", "move, 3 waiting").detail,
        "move, 3 waiting"
    );
    assert!(
        screen(&game)
            .panels
            .iter()
            .flat_map(|p| p.rows.iter())
            .all(|r| r.text != second.text),
        "the row of the second order is gone"
    );
    draw(&mut game, &mut view);
    let taken = read_back(&device, &queue, &texture);
    save("gm-panels-queue-taken.png", &taken);
    let changed = changed_in(&waiting, &taken, second.area);
    println!("pixels changed where the second order was: {changed}");
    assert!(changed >= MIN_CHANGED, "the row is gone: {changed} pixels");
}

/// The control of a control row.
fn control(row: &gamecraft_render::panel::PanelRow) -> panel::Control {
    match &row.kind {
        PanelRowKind::Control { control, .. } => control.clone(),
        ref other => panic!("{} is not a control: {other:?}", row.id),
    }
}

#[test]
fn the_sides_panel_lists_the_sides_and_a_click_selects_one() {
    let Some((_one_at_a_time, device, queue)) = gpu() else {
        return;
    };
    let texture = target(&device);
    let surface = texture.create_view(&Default::default());
    let mut view = view(&device, &queue);
    let Scene {
        mut game,
        alpha: _,
        red,
        wanderer,
        home: _,
    } = scene();
    let draw = |game: &mut Game, view: &mut GameView| {
        let mut encoder = device.create_command_encoder(&Default::default());
        let problems = view.draw(game, &surface, &mut encoder).unwrap();
        for problem in &problems {
            println!("renderer: {problem}");
        }
        queue.submit([encoder.finish()]);
    };
    frames(&mut game, 2);
    draw(&mut game, &mut view);
    let bare = read_back(&device, &queue, &texture);

    // The sides panel opens from the head's third segment (the inspector opened with `I`
    // first, as nothing is selected): the player's side first with the player's colour, then
    // the other, then no side; then how every two stand to each other.
    press(&mut game, Input::KeyI);
    frames(&mut game, 2);
    assert_eq!(head(&game).1, Some(0));
    let before = game.session().journal().unwrap().entries.len();
    click_head(&mut game, 2);
    frames(&mut game, 2);
    assert_eq!(head(&game).1, Some(2));
    assert_eq!(left_panel(&game).title, "sides");
    use gamecraft_render::overlay::{Hue, Outline};
    let blue = row_of(&game, "blue", "2 up · 0 down");
    let red_row = row_of(&game, "red", "1 up · 0 down");
    let none = row_of(&game, "no side", "1 up · 0 down");
    assert_eq!(
        control(&blue),
        panel::Control::Side {
            hue: Hue::Friend,
            outline: Outline::Round
        }
    );
    assert_eq!(
        control(&red_row),
        panel::Control::Side {
            hue: Hue::Foe,
            outline: Outline::Lozenge
        }
    );
    assert_eq!(
        control(&none),
        panel::Control::Side {
            hue: Hue::Objective,
            outline: Outline::Triangle
        }
    );
    // A relation is a relation row (batch20): the pair on its first line, each a swatch in
    // the shape of its outline, and under it a segmented control, friends, neutral and
    // enemies, with the one in use lit: how the overview says the pair stands. No side has
    // no relation to set: its row is the pair alone, and takes no click.
    let relation = row_of(&game, "blue and red", "enemies");
    let blue_mark = panel::SideMark {
        name: "blue".into(),
        short: "blue".into(),
        hue: Hue::Friend,
        outline: Outline::Round,
    };
    assert_eq!(
        control(&relation),
        panel::Control::Relation {
            first: blue_mark.clone(),
            second: panel::SideMark {
                name: "red".into(),
                short: "red".into(),
                hue: Hue::Foe,
                outline: Outline::Lozenge
            },
            segments: vec!["friends".into(), "neutral".into(), "enemies".into()],
            lit: Some(2)
        }
    );
    let long = row_of(&game, "blue and no side", "");
    assert_eq!(
        control(&long),
        panel::Control::Relation {
            first: blue_mark,
            second: panel::SideMark {
                name: "no side".into(),
                short: "none".into(),
                hue: Hue::Objective,
                outline: Outline::Triangle
            },
            segments: Vec::new(),
            lit: None
        },
        "{:?}",
        control(&long)
    );
    assert!(!control(&long).takes_click(), "nothing to set");
    draw(&mut game, &mut view);
    let sides = read_back(&device, &queue, &texture);
    save("gm-panels-sides.png", &sides);
    for (name, area) in [
        ("blue", blue.area),
        ("red", red_row.area),
        ("no side", none.area),
        ("the relation", relation.area),
    ] {
        let changed = changed_in(&bare, &sides, area);
        println!("pixels changed in the row of {name}: {changed}");
        assert!(changed >= MIN_CHANGED, "{name} is drawn: {changed} pixels");
    }
    assert_eq!(changed_in(&bare, &sides, keep_clear()), 0);
    assert!(changes(&game, before).is_empty(), "opening sends nothing");

    // Hovering a relation says what a click does; a click on no side's row says why nothing
    // can be set. A click on a segment sends `side.relation`, and the segment is lit after.
    let [x, y] = relation.area.centre();
    game.cursor(f64::from(x), f64::from(y), SIZE[0], SIZE[1]);
    frames(&mut game, 1);
    assert_eq!(
        foot(&game),
        "blue and red: a click sets how they stand to each other. Sends side.relation."
    );
    let [x, y] = long.area.centre();
    game.cursor(f64::from(x), f64::from(y), SIZE[0], SIZE[1]);
    frames(&mut game, 1);
    assert_eq!(
        foot(&game),
        "blue and no side: a character without a side is nobody's friend or enemy."
    );
    let places = control(&relation).segments_in(
        &game.gm_measure(),
        &relation.area,
        left_panel(&game).caps,
        &relation.text,
        &relation.detail,
    );
    assert_eq!(places.len(), 3);
    // The three chips share one line under the pair (batch20): the row is two lines, and no
    // chip is on a line of its own.
    assert_eq!(panel::lines_in(&relation.area, left_panel(&game).caps), 2);
    assert!(
        places
            .iter()
            .all(|place| (place.y - places[0].y).abs() < 0.01),
        "{places:?}"
    );
    let [fx, fy] = places[0].centre();
    click_at(&mut game, [f64::from(fx), f64::from(fy)]);
    frames(&mut game, 2);
    assert_eq!(
        changes(&game, before),
        vec![(
            "side.relation".to_string(),
            json!({"a": "blue", "b": "red", "relation": "friend"})
        )]
    );
    assert_eq!(
        game.session().current_world().relation("blue", "red"),
        gamecraft_world::Relation::Friend
    );
    let friends = row_of(&game, "blue and red", "friends");
    assert!(
        matches!(
            control(&friends),
            panel::Control::Relation { lit: Some(0), .. }
        ),
        "{:?}",
        control(&friends)
    );
    // The relation's pixels changed: the first segment is lit now.
    draw(&mut game, &mut view);
    let after = read_back(&device, &queue, &texture);
    assert!(
        changed_in(&sides, &after, friends.area) >= MIN_CHANGED,
        "the lit segment moved"
    );
    let before = game.session().journal().unwrap().entries.len();
    // Nothing is selected by any of it.
    let selection = game
        .game_master()
        .unwrap()
        .selection()
        .entities(game.session().current_world())
        .map(|e| e.id)
        .collect::<Vec<_>>();
    assert!(selection.is_empty(), "{selection:?}");
    let [x, y] = red_row.area.centre();
    game.cursor(f64::from(x), f64::from(y), SIZE[0], SIZE[1]);
    frames(&mut game, 1);
    assert_eq!(
        foot(&game),
        "red: a click selects the characters of this side that are up."
    );
    click_at(&mut game, [f64::from(x), f64::from(y)]);
    frames(&mut game, 2);
    assert_eq!(game.game_master().unwrap().selection().as_slice(), &[red]);
    assert!(changes(&game, before).is_empty());
    // A click on no side selects the wanderer.
    let [x, y] = none.area.centre();
    click_at(&mut game, [f64::from(x), f64::from(y)]);
    frames(&mut game, 2);
    assert_eq!(
        game.game_master().unwrap().selection().as_slice(),
        &[wanderer]
    );
    // The page's corner says the same in words.
    assert!(
        game.hud_text().contains("blue: 2 up"),
        "{}",
        game.hud_text()
    );
}

#[test]
fn the_quick_moves_of_the_skirmish_pack_are_buttons_that_send_their_commands() {
    let Some((_one_at_a_time, device, queue)) = gpu() else {
        return;
    };
    let texture = target(&device);
    let surface = texture.create_view(&Default::default());
    let mut view = view(&device, &queue);
    // The Skirmish pack's game master menu and its languages, as opening the project hands
    // them to the session, before the game master's mode opens and reads the menu.
    let Scene { mut game, .. } = scene_with(|game| {
        let menu = gamecraft_project::menu::Menu::parse(
            include_str!("../../../examples/skirmish/project/menus/game-master.json"),
            "skirmish/menus/game-master.json",
        )
        .unwrap();
        let menus = gamecraft_project::menu::Catalog::of_packs(&[(
            "skirmish",
            &[std::sync::Arc::new(menu)],
        )]);
        let mut files = BTreeMap::new();
        files.insert(
            "lang/en.json".to_string(),
            include_str!("../../../examples/skirmish/project/lang/en.json").to_string(),
        );
        let tables = gamecraft_project::locale::pack_tables(&files, "skirmish").unwrap();
        game.session_mut().set_menus(menus);
        game.session_mut().set_locale_tables(&[tables]);
    });
    let draw = |game: &mut Game, view: &mut GameView| {
        let mut encoder = device.create_command_encoder(&Default::default());
        let problems = view.draw(game, &surface, &mut encoder).unwrap();
        for problem in &problems {
            println!("renderer: {problem}");
        }
        queue.submit([encoder.finish()]);
    };

    // The world panel, scrolled to its end: the two quick moves are buttons there.
    frames(&mut game, 2);
    press(&mut game, Input::KeyI);
    frames(&mut game, 2);
    click_head(&mut game, 1);
    frames(&mut game, 2);
    assert_eq!(left_panel(&game).title, "world");
    // (The wheel over one of the panel's rows.)
    let first_row = left_panel(&game)
        .rows
        .iter()
        .find(|r| r.id.starts_with("row:"))
        .expect("the world panel's first row")
        .area;
    let [x, y] = first_row.centre();
    game.cursor(f64::from(x), f64::from(y), SIZE[0], SIZE[1]);
    for _ in 0..24 {
        if screen(&game).row("head").is_some()
            && left_panel(&game).rows.iter().any(|r| r.detail == "Storm")
        {
            break;
        }
        game.wheel(false);
    }
    frames(&mut game, 2);
    let noon = row_of(&game, "quick move", "Noon");
    let storm = row_of(&game, "quick move", "Storm");
    assert_eq!(control(&noon), panel::Control::Button);
    assert_eq!(control(&storm), panel::Control::Button);
    let panel = left_panel(&game).area;
    draw(&mut game, &mut view);
    let moves = read_back(&device, &queue, &texture);
    save("gm-panels-quick-moves.png", &moves);
    println!("noon at {:?}, storm at {:?}", noon.area, storm.area);
    assert!(panel.x + panel.w <= KEEP_CLEAR[0] as f32 * SIZE[0] as f32);

    // Storm: one command, the weather of the world, and a darker picture.
    let before = game.session().journal().unwrap().entries.len();
    click_row(&mut game, &storm.id);
    frames(&mut game, 3);
    let sent = changes(&game, before);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].0, "environment.set");
    assert_eq!(sent[0].1.get("rain"), Some(&json!(0.9)));
    let env = &game.session().current_world().environment;
    assert!((env.rain - 0.9).abs() < 1e-9 && env.cloud_cover >= 0.999);
    let text = game.hud_text();
    println!("--- after the storm ---\n{text}");
    assert!(text.contains("rain 90 %"), "{text}");
    draw(&mut game, &mut view);
    let stormy = read_back(&device, &queue, &texture);
    save("gm-panels-storm.png", &stormy);
    let brighter = |plate: &[u8]| -> u64 {
        let mut sum = 0u64;
        for y in 60..160 {
            for x in 384..672 {
                let i = (y * WIDTH as usize + x) * 4;
                sum += u64::from(plate[i]) + u64::from(plate[i + 1]) + u64::from(plate[i + 2]);
            }
        }
        sum
    };
    let (was, now) = (brighter(&moves), brighter(&stormy));
    println!("light of the sky before the storm: {was}, after: {now}");
    assert!(now < was, "the storm darkens the sky: {was} -> {now}");
}

#[test]
fn the_panels_in_nl_be_and_the_keys_panel_with_a_text_twice_as_tall() {
    let Some((_one_at_a_time, device, queue)) = gpu() else {
        return;
    };
    let texture = target(&device);
    let surface = texture.create_view(&Default::default());
    let mut view = view(&device, &queue);
    let Scene {
        mut game,
        alpha,
        home,
        ..
    } = scene();
    let draw = |game: &mut Game, view: &mut GameView| {
        let mut encoder = device.create_command_encoder(&Default::default());
        let problems = view.draw(game, &surface, &mut encoder).unwrap();
        for problem in &problems {
            println!("renderer: {problem}");
        }
        queue.submit([encoder.finish()]);
    };
    // In nl-BE: the inspector's values, its head and its foot line are Dutch; a side keeps
    // the name the world gives it.
    game.session_mut()
        .run(
            "ui.setting",
            &json!({"lang": "nl-BE", "ui_scale": 1.0, "palette": "default", "reduce_motion": false}),
        )
        .unwrap();
    select(&mut game, alpha);
    press(&mut game, Input::KeyI);
    frames(&mut game, 2);
    let (segments, lit) = head(&game);
    assert_eq!(
        segments
            .iter()
            .map(|(word, _)| word.as_str())
            .collect::<Vec<_>>(),
        ["info", "wereld", "kanten", "toetsen"]
    );
    assert_eq!(lit, Some(0));
    for row in &left_panel(&game).rows {
        println!(
            "nl-BE inspector: {} {:?} {:.1}",
            row.id, row.text, row.area.h
        );
    }
    assert_eq!(row_of(&game, "Order", "").detail, "houden");
    assert_eq!(row_of(&game, "Alertheid", "").detail, "veilig");
    assert_eq!(row_of(&game, "Houding", "").detail, "staand");
    assert_eq!(row_of(&game, "Kant", "").detail, "blue");
    let order = row_of(&game, "Order", "");
    let [x, y] = order.area.centre();
    game.cursor(f64::from(x), f64::from(y), SIZE[0], SIZE[1]);
    frames(&mut game, 1);
    assert_eq!(
        foot(&game),
        "Order: klik een keuze, of stap met de pijltjes."
    );
    draw(&mut game, &mut view);
    let dutch = read_back(&device, &queue, &texture);
    save("gm-panels-nl-BE.png", &dutch);
    let text = game.hud_text();
    println!("--- nl-BE ---\n{text}");

    // The keys panel with a text twice as tall: every label that is shown is whole, the head
    // is over it, and the band holds its three rows inside the window.
    game.session_mut()
        .run(
            "ui.setting",
            &json!({"lang": "nl-BE", "ui_scale": 2.0, "palette": "default", "reduce_motion": false}),
        )
        .unwrap();
    // (With nothing selected the band of the chips has room for the keys chip, also with a
    // text twice as tall.)
    let empty = open_ground(&game, home).expect("open ground in the middle of the picture");
    let at = pixel(&game, empty);
    click_at(&mut game, at);
    frames(&mut game, 1);
    assert!(
        game.game_master().unwrap().selection().is_empty(),
        "a click on open ground selects nothing"
    );
    click_head(&mut game, 3);
    frames(&mut game, 2);
    assert!(game.game_master().unwrap().help_open());
    assert_eq!(head(&game).1, Some(3));
    let left = left_panel(&game);
    assert!(left.rows.iter().any(|r| r.id == "head") && left.rows.iter().all(|r| r.id != "foot"));
    let [x, y] = screen(&game).row("head").unwrap().area.centre();
    game.cursor(f64::from(x), f64::from(y), SIZE[0], SIZE[1]);
    frames(&mut game, 1);
    draw(&mut game, &mut view);
    let keys = read_back(&device, &queue, &texture);
    save("gm-panels-text-200.png", &keys);
    let left = left_panel(&game);
    assert!(
        left.area.y >= 0.0 && left.area.y + left.area.h <= SIZE[1] as f32 + 0.01,
        "{:?}",
        left.area
    );
    let shown: Vec<_> = left
        .rows
        .iter()
        .filter(|r| r.id.starts_with("key:"))
        .collect();
    assert!(!shown.is_empty());
    for row in &shown {
        assert!(matches!(row.kind, PanelRowKind::Wrapped));
        let (lines, _) = panel::wrapped_lines(
            &game.gm_measure(),
            &row.area,
            left.caps,
            &row.text,
            &row.detail,
        );
        assert_eq!(lines.join(" ").trim(), row.text, "{}", row.id);
        assert!(!row.text.contains("Spelleider:"), "{}", row.text);
    }
    let band = band(&game);
    assert!(band.caps >= gamecraft_gm::MIN_CAPS_PX as f32 && band.caps < 9.72 * 2.0);
    for row in &band.rows {
        assert!(
            row.area.y >= 0.0 && row.area.y + row.area.h <= SIZE[1] as f32 + 0.01,
            "{:?}",
            row.area
        );
    }
    let frame = screen(&game);
    for p in &frame.panels {
        assert!(
            p.area.y >= 0.0 && p.area.y + p.area.h <= SIZE[1] as f32 + 0.01,
            "{:?}",
            p.area
        );
    }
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

/// A point of open ground round `home` that the middle of the picture shows, clear of the
/// screen's panels, with no entity to pick: the first of a small grid.
fn open_ground(game: &Game, home: DVec3) -> Option<DVec3> {
    let camera = game.camera(SIZE[0] / SIZE[1]);
    let keep = keep_clear();
    (-8..=8)
        .flat_map(|dx| (-8..=8).map(move |dz| (f64::from(dx) * 2.0, f64::from(dz) * 2.0)))
        .map(|(dx, dz)| ground(game, home.x + dx, home.z + dz))
        .find(|point| {
            let Some(at) = gamecraft_gm::pixel(&camera, *point, SIZE) else {
                return false;
            };
            let p = [at[0] as f32, at[1] as f32];
            keep.contains(p)
                && !screen(game)
                    .panels
                    .iter()
                    .any(|panel| panel.area.contains(p))
                && gamecraft_gm::ray(&camera, at, SIZE)
                    .and_then(|ray| gamecraft_gm::pick(game.session().current_world(), &ray, 500.0))
                    .is_none()
        })
}
