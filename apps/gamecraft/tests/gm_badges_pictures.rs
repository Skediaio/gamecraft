//! Pictures of the game master's badges over the characters in view, drawn through the
//! window's frame path on whatever adapter there is (a software one in CI): from 25 m up
//! (the near band) and from 150 m up (the far band), with two sides, two groups, a character
//! down, two selected and the pointer on a badge. Writes `out/gm-badges-near.png` and
//! `out/gm-badges-far.png` at the workspace root, to look at, and a picture of the same
//! frame without badges (`out/gm-badges-none.png`) to count what they change.
//!
//! The pictures show characters, so the test checks them by numbers: the badges the mode
//! lays out (their size, side, glyph, name line and lines), the pixels they change, the
//! `gm.overview` asks they cost and the lines of the mode they replace.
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
use gamecraft_render::inventory::Area;
use gamecraft_render::overlay::{Hue, Ink, Outline, Subject};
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
/// How many pixels a badge changes at least in and round its rectangle: a plate of 24 by 14.
const MIN_CHANGED: usize = 100;

/// One test at a time on the GPU, on one device ([`GPU`]), as the offscreen test does.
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

/// Pixels that differ clearly between two plates in `rect` (a badge's hit rectangle, what it
/// paints and room round it) grown by `margin` pixels.
fn changed_in(a: &[u8], b: &[u8], rect: Area, margin: f32) -> usize {
    let (w, h) = (WIDTH as usize, HEIGHT as usize);
    let px = |v: f32, most: usize| (v.round() as isize).clamp(0, most as isize) as usize;
    let (x0, x1) = (
        px(rect.x - margin, w),
        px(rect.x + rect.w + margin, w).min(w),
    );
    let (y0, y1) = (
        px(rect.y - margin, h),
        px(rect.y + rect.h + margin, h).min(h),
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

/// Pixels that differ clearly between two plates in the square of `radius` pixels round `at`.
fn changed_near(a: &[u8], b: &[u8], at: [f64; 2], radius: usize) -> usize {
    let side = radius as f32 * 2.0;
    changed_in(
        a,
        b,
        Area {
            x: at[0] as f32 - radius as f32,
            y: at[1] as f32 - radius as f32,
            w: side,
            h: side,
        },
        0.0,
    )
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

/// Selects the characters `ids`: a click on the first, Shift and a click on the others.
fn select(game: &mut Game, ids: &[EntityId]) {
    for (i, id) in ids.iter().enumerate() {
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

/// Puts the pointer on the badge of `subject` (where the mode laid it out) and lets a frame
/// pass, so the mode hovers it.
fn hover(game: &mut Game, subject: &Subject) -> [f64; 2] {
    let world = game.session().current_world().clone();
    let overlay = game
        .gm_overlay(&world, WIDTH, HEIGHT)
        .expect("the camera is over characters: badges");
    let badge = overlay.badge(subject).unwrap_or_else(|| {
        panic!(
            "no badge for {subject:?}: {} badges, {} not marked, {:?}",
            overlay.badges.len(),
            game.game_master().unwrap().not_marked(),
            overlay
                .badges
                .iter()
                .map(|b| (b.subject.clone(), b.area))
                .collect::<Vec<_>>()
        )
    });
    let at = badge.hit.centre();
    game.cursor(f64::from(at[0]), f64::from(at[1]), SIZE[0], SIZE[1]);
    frames(game, 1);
    assert_eq!(game.game_master().unwrap().hovered(), Some(subject));
    at.map(f64::from)
}

#[test]
fn badges_near_and_far_with_two_sides_two_groups_one_down_and_a_hover() {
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

    // The example valley with the game master on: Scout, and four soldiers round it in two
    // groups of two sides; Bravo 2 is down.
    let mut world = example_world();
    world.view.game_master = true;
    let mut game = Game::new(world);
    let scout = game.player().unwrap();
    frames(&mut game, 3);
    let home = position(&game, scout);
    // F10: the free camera, south of them and 25 m up, looking north over them.
    game.input(Input::F10, true);
    game.input(Input::F10, false);
    assert_eq!(game.game_master().unwrap().state(), State::Camera);
    let look = home + DVec3::new(0.0, 0.0, -8.0);
    game.place_free_camera(look + DVec3::new(2.0, 25.0, 30.0), look);
    frames(&mut game, 2);

    let mut soldiers = Vec::new();
    for (name, dx, dz, team, group) in [
        ("Alpha 1", 5.0, 2.0, "blue", "alpha"),
        ("Alpha 2", 8.0, 4.0, "blue", "alpha"),
        ("Bravo 1", -6.0, 2.0, "red", "bravo"),
        ("Bravo 2", -9.0, 4.0, "red", "bravo"),
    ] {
        let added = game
            .session_mut()
            .run(
                "entity.add",
                &json!({"name": name, "at": [home.x + dx, home.z + dz], "components": [
                    {"type": "character"}, {"type": "health", "max": 100, "current": 100},
                    {"type": "behaviour", "mode": "idle", "team": team},
                    {"type": "tags", "tags": [format!("group:{group}")]}]}),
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
    let (alpha, bravo) = (soldiers[..2].to_vec(), soldiers[2..].to_vec());
    game.session_mut()
        .run(
            "entity.set_component",
            &json!({"id": bravo[1].0, "component": {"type": "health", "max": 100, "current": 0}}),
        )
        .unwrap();
    frames(&mut game, 2);
    // The picture's size reaches the mode with a cursor event, as a window's does within its
    // first frame (here one on open ground, far from every character): the badges are laid
    // out from the next frame on, and the asks are counted from there, one a second.
    game.cursor(5.0, 40.0, SIZE[0], SIZE[1]);
    frames(&mut game, 2);

    let draw = |game: &mut Game, view: &mut GameView| {
        let mut encoder = device.create_command_encoder(&Default::default());
        let problems = view.draw(game, &surface, &mut encoder).unwrap();
        for problem in &problems {
            println!("renderer: {problem}");
        }
        queue.submit([encoder.finish()]);
    };
    let overlay = |game: &Game| {
        let world = game.session().current_world().clone();
        game.gm_overlay(&world, WIDTH, HEIGHT)
            .expect("the camera is over characters: badges")
    };

    // Near: two selected (their name lines), the pointer on Bravo 1's badge.
    select(&mut game, &alpha);
    let asks_before = game.game_master().unwrap().overview_asks();
    frames(&mut game, 62);
    hover(&mut game, &Subject::Character(bravo[0].0));
    draw(&mut game, &mut view);
    let near = read_back(&device, &queue, &texture);
    save("gm-badges-near.png", &near);

    let frame = overlay(&game);
    let gm = game.game_master().unwrap();
    println!(
        "--- near: {} badges, {} spokes, {} lines on the ground, {} not marked, {} gm.overview \
         asks, {} tracer lines of the mode ---",
        frame.badges.len(),
        frame.lines.len(),
        frame.ground.len(),
        gm.not_marked(),
        gm.overview_asks(),
        game.gm_markers(game.session().current_world()).len()
    );
    for badge in &frame.badges {
        println!(
            "    {:?} at {:?} hit {:?}: {:?} {:?} glyph {:?} health {:?} name {:?}",
            badge.subject,
            badge.area,
            badge.hit,
            badge.hue,
            badge.outline,
            badge.glyph,
            badge.health,
            badge.name.as_ref().map(|n| &n.text)
        );
    }
    assert_eq!(
        frame.badges.len(),
        7,
        "five characters (Scout, the window's own, among them) and two groups"
    );
    // The plate is 2.6 % of the picture's height near (3.8 % wider than high), whatever the
    // distance; the name lines' capitals 0.8 of it.
    for id in &soldiers {
        let badge = frame.badge(&Subject::Character(id.0)).unwrap();
        assert!((badge.area.h - 14.04).abs() < 1e-3, "{}", badge.area.h);
        assert!((badge.area.w - 23.868).abs() < 1e-2, "{}", badge.area.w);
    }
    assert!((frame.caps_px - 11.232).abs() < 1e-3, "{}", frame.caps_px);
    // Two sides: blue is the friend role and round (the first team of the world), red the
    // foe and a lozenge; a group takes its first member's side.
    for (id, hue, outline) in [
        (alpha[0], Hue::Friend, Outline::Round),
        (alpha[1], Hue::Friend, Outline::Round),
        (bravo[0], Hue::Foe, Outline::Lozenge),
        (bravo[1], Hue::Foe, Outline::Lozenge),
    ] {
        let badge = frame.badge(&Subject::Character(id.0)).unwrap();
        assert_eq!((badge.hue, badge.outline), (hue, outline), "{id:?}");
    }
    let group = |name: &str| frame.badge(&Subject::Group(name.into())).unwrap();
    assert_eq!(
        (group("alpha").hue, group("alpha").outline),
        (Hue::Friend, Outline::Round)
    );
    assert_eq!(
        (group("bravo").hue, group("bravo").outline),
        (Hue::Foe, Outline::Lozenge)
    );
    assert_eq!(group("alpha").name.as_ref().unwrap().text, "alpha · 2 up");
    assert_eq!(group("bravo").name.as_ref().unwrap().text, "bravo · 1 up");
    // The selected have their name line and the hovered one; the down one has a cross, no
    // health bar under 0 (nothing to fill) but the words with its seconds; nobody else.
    let a1 = frame.badge(&Subject::Character(alpha[0].0)).unwrap();
    assert!(a1.selected && a1.name.is_some() && !a1.hovered, "{a1:?}");
    assert!(
        a1.name
            .as_ref()
            .unwrap()
            .text
            .starts_with("Alpha 1 · alpha · hold")
    );
    let b1 = frame.badge(&Subject::Character(bravo[0].0)).unwrap();
    assert!(b1.hovered && b1.name.is_some(), "{b1:?}");
    let b2 = frame.badge(&Subject::Character(bravo[1].0)).unwrap();
    assert_eq!(b2.glyph, gamecraft_render::overlay::Glyph::Cross);
    assert!(
        b2.name.as_ref().is_some_and(|n| n.text.contains("down")),
        "the down one's seconds are in its name line: {b2:?}"
    );
    assert!(b2.health.is_some(), "down: a bar with nothing in it");
    assert!(
        frame
            .badge(&Subject::Character(alpha[1].0))
            .unwrap()
            .name
            .is_some(),
        "selected"
    );
    // Near: a spoke from each group's badge to each member's badge (four), and on the
    // ground only the ring of what the pointer rests on (sixteen white segments).
    assert_eq!(frame.lines.len(), 4, "the groups' spokes");
    assert!(frame.lines.iter().all(|l| matches!(l.ink, Ink::Hue(_))));
    assert_eq!(frame.ground.len(), 16, "the ring under the hovered badge");
    assert!(frame.ground.iter().all(|l| l.ink == Ink::White));
    assert!(frame.top.is_empty());
    assert_eq!(gm.not_marked(), 0);
    assert_eq!(
        gm.overview_asks(),
        asks_before + 1,
        "one gm.overview a second while the camera is over characters, not one a frame (62 \
         frames and the hover's)"
    );
    // The badges change the picture round them: the same frame without them.
    game.game_master_mut().unwrap().show_badges(false);
    draw(&mut game, &mut view);
    let none = read_back(&device, &queue, &texture);
    save("gm-badges-none.png", &none);
    game.game_master_mut().unwrap().show_badges(true);
    let frame_with = overlay(&game);
    for (name, id) in [
        ("Alpha 1", alpha[0]),
        ("Scout", scout),
        ("Bravo 2", bravo[1]),
    ] {
        let rect = frame_with
            .badge(&Subject::Character(id.0))
            .unwrap_or_else(|| panic!("a badge over {name}"))
            .hit;
        let changed = changed_in(&none, &near, rect, 4.0);
        println!("pixels changed in and round {name}'s badge: {changed}");
        assert!(
            changed >= MIN_CHANGED,
            "{name}'s badge is drawn: {changed} pixels changed"
        );
    }
    let hovered_rect = frame_with
        .badge(&Subject::Character(bravo[0].0))
        .unwrap()
        .hit;
    let changed = changed_in(&none, &near, hovered_rect, 4.0);
    println!("pixels changed in and round the hovered badge: {changed}");
    assert!(
        changed >= MIN_CHANGED,
        "the hovered badge is drawn: {changed}"
    );
    let feet = pixel(&game, position(&game, bravo[0]));
    let changed = changed_near(&none, &near, feet, 20);
    println!("pixels changed round the hovered one's feet: {changed}");
    assert!(
        changed >= 30,
        "the white ring on the ground round the hovered one: {changed}"
    );

    // Far: 150 m up, the same soldiers; the pointer on the alpha group's badge. The groups
    // are badges with a box on the ground round their members, no lozenges (the mode's
    // lines: before two groups of nine, now none).
    game.place_free_camera(look + DVec3::new(2.0, 150.0, 20.0), look);
    frames(&mut game, 62);
    hover(&mut game, &Subject::Group("alpha".into()));
    draw(&mut game, &mut view);
    let far = read_back(&device, &queue, &texture);
    save("gm-badges-far.png", &far);

    let frame = overlay(&game);
    let gm = game.game_master().unwrap();
    let markers = game.gm_markers(game.session().current_world()).len();
    println!(
        "--- far: {} badges, {} spokes, {} lines on the ground ({} white), {} not marked, {} \
         gm.overview asks, {} tracer lines of the mode (two rings of the selection; the \
         groups' marks were 2 x 9) ---",
        frame.badges.len(),
        frame.lines.len(),
        frame.ground.len(),
        frame.ground.iter().filter(|l| l.ink == Ink::White).count(),
        gm.not_marked(),
        gm.overview_asks(),
        markers
    );
    for badge in &frame.badges {
        println!(
            "    {:?} at {:?}: {:?} {:?} glyph {:?} name {:?}",
            badge.subject,
            badge.area,
            badge.hue,
            badge.outline,
            badge.glyph,
            badge.name.as_ref().map(|n| &n.text)
        );
    }
    assert_eq!(frame.badges.len(), 7, "five characters and two groups");
    assert!(
        (frame.caps_px - 9.0).abs() < 1e-3,
        "0.8 of the plate far, never under 9 pixels: {}",
        frame.caps_px
    );
    for id in &soldiers {
        let badge = frame.badge(&Subject::Character(id.0)).unwrap();
        assert!(
            (badge.area.h - 10.8).abs() < 1e-3,
            "2 % far: {}",
            badge.area.h
        );
        assert!(badge.beak.is_none(), "no beak far");
    }
    // One more second over characters: one more ask.
    assert_eq!(
        gm.overview_asks(),
        asks_before + 2,
        "one gm.overview a second"
    );
    // Far: a health bar only under half, so the down one's bar stays; the words of the
    // down one are still there (it is the one the game master must act on).
    let b2 = frame.badge(&Subject::Character(bravo[1].0)).unwrap();
    assert_eq!(b2.glyph, gamecraft_render::overlay::Glyph::Cross);
    assert!(b2.health.is_some());
    assert!(
        frame
            .badge(&Subject::Character(bravo[0].0))
            .unwrap()
            .name
            .is_none(),
        "far: only the selected and the hovered have a name line"
    );
    // The pointer rests on the alpha group: its members' outlines on the ground, white,
    // and each group a box of four lines in its side's hue; no spokes far.
    assert!(frame.lines.is_empty(), "no spokes far");
    assert_eq!(
        frame.ground.iter().filter(|l| l.ink == Ink::White).count(),
        32,
        "the two members' rings"
    );
    let boxes = frame
        .ground
        .iter()
        .filter(|l| matches!(l.ink, Ink::Hue(_)))
        .count();
    assert_eq!(boxes, 8, "two boxes of four lines");
    assert_eq!(
        markers,
        2 * 16,
        "the two rings of the selection, and no group's mark"
    );
    assert_eq!(gm.not_marked(), 0);
    for line in game.take_notices() {
        println!("told: {line}");
    }
}
