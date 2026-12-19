//! Pictures of the game master's controls, card 4 of `docs/design/game-master-ui.md` (§4):
//! the inspector and the world panel drawn as controls through the window's frame path on
//! whatever adapter there is (a software one in CI): the inspector with its focus ring, a
//! slider held half-way, a field being typed into while the mode's keys are silent, the world
//! panel with its wind dial, the inspector in nl-BE once, and the keys panel with a text twice
//! as tall, as it opens and scrolled to its end. Every step is given with the mouse and the
//! keys, as a player gives them. Writes `out/gm-controls-inspector.png`, `out/gm-controls-drag.png`,
//! `out/gm-controls-typing.png`, `out/gm-controls-world.png`, `out/gm-controls-nl-BE.png`,
//! `out/gm-controls-keys.png` and `out/gm-controls-keys-scrolled.png` at the workspace root,
//! to look at (the head of the left panel and its foot line, the queue, the sides panel and
//! the quick moves are `gm_panels_pictures.rs`).
//!
//! The pictures show text, so the test checks them by numbers: the pixels a plate changes
//! where the screen laid a control out, and none at all in the middle the screen keeps clear
//! while the world stands still (the window is paused); and it checks what the controls send:
//! a slider one command when it is let go, a field its text with Enter, and a letter typed
//! into the field flying nothing.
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
use serde_json::json;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

const WIDTH: u32 = 960;
const HEIGHT: u32 = 540;
const SIZE: [f64; 2] = [960.0, 540.0];
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// How many pixels the screen changes at least in a rectangle where a control appears,
/// changes or goes.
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

/// Pixels that differ clearly between two plates inside `area`: where the screen laid a
/// control out, the plate changes there and nowhere else while the world stands still.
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

/// The screen as the window lays it out now.
fn screen(game: &Game) -> gamecraft_render::panel::PanelFrame {
    game.gm_panels(WIDTH, HEIGHT).expect("the screen")
}

/// A click of the left button on the centre of the screen's row of `id`, where the screen
/// laid it out.
fn click_row(game: &mut Game, id: &str) -> Area {
    let row = screen(game).row(id).expect(id).area;
    let [x, y] = row.centre();
    game.cursor(f64::from(x), f64::from(y), SIZE[0], SIZE[1]);
    press(game, Input::MouseLeft);
    row
}

/// The keys panel, as the window lays it out now: the one with the keys' rows (its title
/// is in the language in use).
fn keys_panel(game: &Game) -> gamecraft_render::panel::Panel {
    screen(game)
        .panels
        .into_iter()
        .find(|p| p.rows.iter().any(|r| r.id.starts_with("key:")))
        .expect("the keys panel")
}

/// The left panel's row whose label is `label`, as the window lays it out now.
fn row_of(game: &Game, label: &str) -> gamecraft_render::panel::PanelRow {
    screen(game)
        .panels
        .iter()
        .flat_map(|p| p.rows.iter())
        .find(|r| r.id.starts_with("row:") && r.text == label)
        .unwrap_or_else(|| panic!("no row {label}"))
        .clone()
}

/// The caps of the left panel.
fn caps(game: &Game) -> f32 {
    screen(game)
        .panels
        .iter()
        .find(|p| !p.title.is_empty())
        .expect("a panel with a title")
        .caps
}

/// The control of the row of `label`.
fn control(game: &Game, label: &str) -> panel::Control {
    match row_of(game, label).kind {
        PanelRowKind::Control { control, .. } => control,
        other => panic!("{label} is not a control: {other:?}"),
    }
}

/// The journal's entries since `before` that change something.
fn changes(game: &Game, before: usize) -> Vec<(String, serde_json::Value)> {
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

#[test]
fn the_inspector_and_the_world_panel_as_controls() {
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

    // The example valley with the game master on: Scout, and a soldier beside it to
    // inspect, with health and a side.
    let mut world = example_world();
    world.view.game_master = true;
    let mut game = Game::new(world);
    let scout = game.player().unwrap();
    frames(&mut game, 3);
    let home = position(&game, scout);
    game.input(Input::F10, true);
    game.input(Input::F10, false);
    let look = home + DVec3::new(0.0, 0.0, -8.0);
    game.place_free_camera(look + DVec3::new(2.0, 24.0, 30.0), look);
    frames(&mut game, 2);
    let added = game
        .session_mut()
        .run(
            "entity.add",
            &json!({"name": "Alpha 1", "at": [home.x + 5.0, home.z + 2.0], "components": [
                {"type": "character"}, {"type": "health", "max": 100, "current": 100},
                {"type": "behaviour", "mode": "idle", "team": "blue"}]}),
        )
        .unwrap();
    let soldier = EntityId(added["id"].as_u64().unwrap());
    for step in 1..12 {
        if seen_at(&game, soldier).is_some() {
            break;
        }
        let south = 2.0 + 1.5 * f64::from(step);
        game.session_mut()
            .run(
                "entity.set",
                &json!({"id": soldier.0, "at": [home.x + 5.0, home.z + south]}),
            )
            .unwrap();
    }
    // The picture's size reaches the mode with a cursor event (one on open ground, far from
    // every character).
    game.cursor(5.0, 40.0, SIZE[0], SIZE[1]);
    frames(&mut game, 2);
    // The world stands still while the plates are taken: what changes between two of them is
    // the screen's.
    press(&mut game, Input::KeyP);
    frames(&mut game, 2);

    let draw = |game: &mut Game, view: &mut GameView| {
        let mut encoder = device.create_command_encoder(&Default::default());
        let problems = view.draw(game, &surface, &mut encoder).unwrap();
        for problem in &problems {
            println!("renderer: {problem}");
        }
        queue.submit([encoder.finish()]);
    };

    // The soldier is selected: a click where its body is drawn.
    let seen = seen_at(&game, soldier).expect("the soldier is hidden from the camera");
    game.cursor(seen[0], seen[1], SIZE[0], SIZE[1]);
    press(&mut game, Input::MouseLeft);
    assert_eq!(
        game.game_master().unwrap().selection().as_slice(),
        &[soldier]
    );
    // The inspector opens (the `I` key), its ring on the first row.
    press(&mut game, Input::KeyI);
    frames(&mut game, 1);
    let panel = screen(&game)
        .panels
        .into_iter()
        .find(|p| !p.title.is_empty())
        .expect("the inspector")
        .area;
    assert!(panel.x + panel.w <= KEEP_CLEAR[0] as f32 * SIZE[0] as f32);
    draw(&mut game, &mut view);
    let first = read_back(&device, &queue, &texture);
    save("gm-controls-first.png", &first);
    let text = game.hud_text();
    println!("--- the inspector, the ring on the first row ---\n{text}");

    // The ring comes to the health with the down key: a white ring round the row, and gone
    // round the first.
    press(&mut game, Input::ArrowDown);
    press(&mut game, Input::ArrowDown);
    frames(&mut game, 1);
    let health = row_of(&game, "Health");
    let entity = row_of(&game, "Entity");
    assert!(matches!(
        health.kind,
        PanelRowKind::Control { focused: true, .. }
    ));
    assert_eq!(
        control(&game, "Health"),
        panel::Control::Slider {
            share: 1.0,
            drag: false
        },
        "the health is a slider, full"
    );
    draw(&mut game, &mut view);
    let inspector = read_back(&device, &queue, &texture);
    save("gm-controls-inspector.png", &inspector);
    let changed = changed_in(&first, &inspector, health.area);
    println!("pixels changed where the ring came: {changed}");
    assert!(
        changed >= MIN_CHANGED,
        "the ring is drawn: {changed} pixels"
    );
    let changed = changed_in(&first, &inspector, entity.area);
    println!("pixels changed where the ring went from: {changed}");
    assert!(changed >= MIN_CHANGED, "the ring went: {changed} pixels");
    assert_eq!(
        changed_in(&first, &inspector, keep_clear()),
        0,
        "no panel enters the middle of the picture"
    );

    // The slider is dragged half-way: the knob and its number follow while it is held, and
    // nothing is sent; let go, one command.
    let track = panel::track(
        &game.gm_measure(),
        &health.area,
        caps(&game),
        &health.text,
        &health.detail,
    );
    let at = [
        f64::from(track.x + track.w * 0.5),
        f64::from(track.y + track.h * 0.5),
    ];
    let before = game.session().journal().unwrap().entries.len();
    game.cursor(at[0], at[1], SIZE[0], SIZE[1]);
    game.input(Input::MouseLeft, true);
    frames(&mut game, 1);
    let held = control(&game, "Health");
    assert!(
        matches!(
            held,
            panel::Control::Slider {
                share,
                drag: true
            } if (share - 0.5).abs() < 0.02
        ),
        "{held:?}"
    );
    assert_eq!(row_of(&game, "Health").detail, "50 of 100");
    draw(&mut game, &mut view);
    let drag = read_back(&device, &queue, &texture);
    save("gm-controls-drag.png", &drag);
    let changed = changed_in(&inspector, &drag, health.area);
    println!("pixels changed in the slider held: {changed}");
    assert!(
        changed >= MIN_CHANGED,
        "the drag is drawn: {changed} pixels"
    );
    assert!(
        changes(&game, before).is_empty(),
        "nothing is sent while it is held"
    );
    game.input(Input::MouseLeft, false);
    frames(&mut game, 1);
    let sent = changes(&game, before);
    println!("sent: {sent:?}");
    assert_eq!(sent.len(), 1, "one command when it is let go");
    assert_eq!(sent[0].0, "entity.set_component");
    assert_eq!(
        game.session()
            .current_world()
            .entity(soldier)
            .unwrap()
            .health()
            .unwrap()
            .current,
        50.0
    );
    assert_eq!(
        control(&game, "Health"),
        panel::Control::Slider {
            share: 0.5,
            drag: false
        }
    );

    // The name is a field: the ring on it (one row above the health), Enter opens it, a
    // letter is typed into it while the mode's keys are silent (W flies nothing), Enter sends
    // the name.
    assert!(matches!(
        row_of(&game, "Health").kind,
        PanelRowKind::Control { focused: true, .. }
    ));
    press(&mut game, Input::ArrowUp);
    frames(&mut game, 1);
    draw(&mut game, &mut view);
    let ring_on_name = read_back(&device, &queue, &texture);
    let name_row = row_of(&game, "Name").area;
    let changed = changed_in(&drag, &ring_on_name, health.area);
    println!("pixels changed where the ring went from: {changed}");
    assert!(changed >= MIN_CHANGED, "the ring went: {changed} pixels");
    let changed = changed_in(&drag, &ring_on_name, name_row);
    println!("pixels changed where the ring came: {changed}");
    assert!(changed >= MIN_CHANGED, "the ring came: {changed} pixels");
    press(&mut game, Input::Enter);
    frames(&mut game, 1);
    assert!(game.game_master().unwrap().is_typing());
    assert_eq!(
        control(&game, "Name"),
        panel::Control::Field { caret: Some(7) },
        "the field is open, its caret after `Alpha 1`"
    );
    let camera = game.game_master().unwrap().camera().unwrap().position;
    let before = game.session().journal().unwrap().entries.len();
    game.input(Input::KeyW, true);
    game.text("W");
    frames(&mut game, 3);
    game.input(Input::KeyW, false);
    frames(&mut game, 1);
    assert_eq!(
        game.game_master().unwrap().camera().unwrap().position,
        camera,
        "a letter typed into the field flies nothing"
    );
    assert!(
        changes(&game, before).is_empty(),
        "the mode's keys are silent"
    );
    assert_eq!(row_of(&game, "Name").detail, "Alpha 1W");
    assert_eq!(
        control(&game, "Name"),
        panel::Control::Field { caret: Some(8) }
    );
    draw(&mut game, &mut view);
    let typing = read_back(&device, &queue, &texture);
    save("gm-controls-typing.png", &typing);
    let changed = changed_in(&ring_on_name, &typing, name_row);
    println!("pixels changed in the field: {changed}");
    assert!(
        changed >= MIN_CHANGED,
        "the field is drawn: {changed} pixels"
    );
    let clear = changed_in(&ring_on_name, &typing, keep_clear());
    println!("pixels changed in the middle of the picture while typing: {clear}");
    assert_eq!(clear, 0, "no panel enters the middle of the picture");
    press(&mut game, Input::Enter);
    frames(&mut game, 1);
    assert!(!game.game_master().unwrap().is_typing());
    let sent = changes(&game, before);
    assert_eq!(
        sent,
        vec![(
            "entity.set".to_string(),
            json!({"id": soldier.0, "name": "Alpha 1W"})
        )]
    );
    assert_eq!(
        game.session().current_world().entity(soldier).unwrap().name,
        "Alpha 1W"
    );

    // The world panel comes after the inspector: the time, the rain, the mist, the clouds
    // as sliders, the wind as a dial, with the ring on the first row. (The plate before it is
    // taken once the badge says the new name.)
    frames(&mut game, 2);
    draw(&mut game, &mut view);
    let committed = read_back(&device, &queue, &texture);
    press(&mut game, Input::KeyI);
    frames(&mut game, 2);
    assert!(screen(&game).panels.iter().any(|p| p.title == "world"));
    let wind = row_of(&game, "Wind");
    assert!(matches!(
        control(&game, "Wind"),
        panel::Control::Dial {
            drag: false,
            sliding: false,
            ..
        }
    ));
    assert!(matches!(
        control(&game, "Rain"),
        panel::Control::Slider { drag: false, .. }
    ));
    draw(&mut game, &mut view);
    let world_panel = read_back(&device, &queue, &texture);
    save("gm-controls-world.png", &world_panel);
    let changed = changed_in(&committed, &world_panel, panel);
    println!("pixels changed in the world panel: {changed}");
    assert!(
        changed >= MIN_CHANGED,
        "the world panel is drawn: {changed} pixels"
    );
    let changed = changed_in(&committed, &world_panel, wind.area);
    println!("pixels changed in the wind's row: {changed}");
    assert!(
        changed >= MIN_CHANGED,
        "the dial is drawn: {changed} pixels"
    );
    assert_eq!(
        changed_in(&committed, &world_panel, keep_clear()),
        0,
        "no panel enters the middle of the picture"
    );

    // In nl-BE once: the inspector's words are Dutch, the controls the same.
    game.session_mut()
        .run(
            "ui.setting",
            &json!({"lang": "nl-BE", "ui_scale": 1.0, "palette": "default", "reduce_motion": false}),
        )
        .unwrap();
    press(&mut game, Input::KeyI);
    press(&mut game, Input::KeyI);
    frames(&mut game, 1);
    let naam = row_of(&game, "Naam");
    assert_eq!(naam.detail, "Alpha 1W");
    assert_eq!(
        control(&game, "Kant"),
        panel::Control::Segmented {
            segments: vec!["geen kant".into(), "blue".into()],
            lit: Some(1)
        }
    );
    draw(&mut game, &mut view);
    let dutch = read_back(&device, &queue, &texture);
    save("gm-controls-nl-BE.png", &dutch);
    let text = game.hud_text();
    println!("--- nl-BE ---\n{text}");
    let changed = changed_in(&world_panel, &dutch, panel);
    println!("pixels changed in the inspector in Dutch: {changed}");
    assert!(
        changed >= MIN_CHANGED,
        "the inspector is drawn in Dutch: {changed} pixels"
    );

    // The keys panel with a text twice as tall shows its first rows; the wheel scrolls it to
    // its last, without a line that counts what is hidden.
    game.session_mut()
        .run(
            "ui.setting",
            &json!({"lang": "nl-BE", "ui_scale": 2.0, "palette": "default", "reduce_motion": false}),
        )
        .unwrap();
    // (With nothing selected the band of the chips has room for the keys chip, also with a
    // text twice as tall.)
    let empty = open_ground(&game, home).expect("open ground in the middle of the picture");
    click(&mut game, Input::MouseLeft, empty);
    assert!(
        game.game_master().unwrap().selection().is_empty(),
        "a click on open ground at {empty:?} selects nothing: {:?}",
        game.game_master().unwrap().selection().as_slice()
    );
    click_row(&mut game, "chip:gm_help");
    frames(&mut game, 2);
    let keys_area = keys_panel(&game).area;
    let [x, y] = keys_area.centre();
    game.cursor(f64::from(x), f64::from(y), SIZE[0], SIZE[1]);
    frames(&mut game, 1);
    let key_rows = |game: &Game| -> Vec<String> {
        keys_panel(game)
            .rows
            .iter()
            .map(|r| r.id.clone())
            .filter(|id| id.starts_with("key:"))
            .collect()
    };
    let first = key_rows(&game);
    draw(&mut game, &mut view);
    let keys = read_back(&device, &queue, &texture);
    save("gm-controls-keys.png", &keys);
    for _ in 0..40 {
        game.wheel(false);
    }
    frames(&mut game, 2);
    let last = key_rows(&game);
    assert_ne!(first, last, "the wheel scrolled the keys panel");
    assert!(
        last.iter().all(|id| id != "row:more"),
        "nothing counts the hidden rows: {last:?}"
    );
    draw(&mut game, &mut view);
    let scrolled = read_back(&device, &queue, &texture);
    save("gm-controls-keys-scrolled.png", &scrolled);
    let changed = changed_in(&keys, &scrolled, keys_area);
    println!("pixels changed in the keys panel scrolled: {changed}");
    assert!(
        changed >= MIN_CHANGED,
        "the keys panel scrolled: {changed} pixels"
    );
    assert_eq!(
        changed_in(&keys, &scrolled, keep_clear()),
        0,
        "no panel enters the middle of the picture"
    );
    for line in game.take_notices() {
        println!("told: {line}");
    }
}
