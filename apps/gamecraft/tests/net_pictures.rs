//! A joined window's picture, without a window: a window serves a world and a second one
//! joins it over a socket; the second walks its seat's character (the host keeps its own) and
//! draws what it sees through `GameView` into a texture as into a window's surface. The
//! serving window draws the same character from its own session, smaller once it walked away
//! from it. Writes `out/window-joined.png`, `out/window-serving.png` and
//! `out/window-serving-before.png` (the serving window before the walk) at the workspace
//! root to look at: the joined window shows its character where it walks, third person as a
//! window that plays alone, and the serving window shows it where its own simulation has it.
//!
//! The frames before the two drawn are run without drawing (`GameView::advance`). Skips with
//! one printed line when no GPU adapter exists, and fails instead when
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

use gamecraft::game::Game;
use gamecraft::input::Key;
use gamecraft::view::GameView;
use gamecraft_render::{Quality, encode_png, headless_gpu};
use gamecraft_sim::DT;
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Health, Terrain, TerrainSource, World,
};
use serde_json::json;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::Duration;

const WIDTH: u32 = 960;
const HEIGHT: u32 = 540;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// One test at a time on the GPU, on one device, as `offscreen` takes it.
static SERIAL: Mutex<()> = Mutex::new(());
static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();

/// The GPU for this test, after taking it alone; `None` (one printed line) when there is no
/// adapter and `GAMECRAFT_REQUIRE_GPU` is not 1.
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

/// Flat land and two players: the host's own, and the one its seat is given, twelve metres
/// ahead of it, where the host's third-person camera sees it walk.
fn world() -> World {
    let mut world = World::new("net", 9);
    world.terrain = Some(Terrain {
        size_m: 128.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    for (name, z) in [("ana", 60.0), ("ben", 48.0)] {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: [60.0, 0.0, z],
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .expect("an entity");
    }
    world
}

/// A frame of `game` drawn through `view` into a fresh texture, read back as RGBA.
fn picture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    view: &mut GameView,
    game: &mut Game,
) -> Vec<u8> {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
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
    });
    let surface = texture.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    let problems = view.draw(game, &surface, &mut encoder).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    queue.submit([encoder.finish()]);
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

fn save(name: &str, rgba: &[u8]) {
    save_wide(name, rgba, WIDTH);
}

/// Saves a picture of `width` pixels wide and `HEIGHT` high.
fn save_wide(name: &str, rgba: &[u8], width: u32) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(rgba, width, HEIGHT).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

/// The character's safety orange pixels in the picture rows `rows`: where they are on average
/// (x, y in pixels) and how many they are; `None` when there are fewer than 50.
fn orange_centre(rgba: &[u8], rows: std::ops::Range<usize>) -> Option<(f64, f64, u32)> {
    let w = WIDTH as usize;
    let (mut n, mut sx, mut sy) = (0_u32, 0_u64, 0_u64);
    for y in rows {
        for x in 0..w {
            let i = (y * w + x) * 4;
            let (r, g, b) = (
                i32::from(rgba[i]),
                i32::from(rgba[i + 1]),
                i32::from(rgba[i + 2]),
            );
            if r > 120 && r > g + 40 && g > b {
                n += 1;
                sx += x as u64;
                sy += y as u64;
            }
        }
    }
    (n >= 50).then(|| (sx as f64 / f64::from(n), sy as f64 / f64::from(n), n))
}

/// Where the simulation `game` shows has the character `id`.
fn shown(game: &Game, id: EntityId) -> [f64; 3] {
    game.session()
        .live()
        .and_then(|sim| sim.character_state(id))
        .expect("the character is simulated")
        .position
}

fn apart(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Runs a frame of each of three windows, without drawing.
#[allow(clippy::too_many_arguments)]
fn frames(
    host: &mut Game,
    guest: &mut Game,
    cy: &mut Game,
    host_view: &mut GameView,
    guest_view: &mut GameView,
    cy_view: &mut GameView,
) {
    host.frame(DT);
    guest.frame(DT);
    cy.frame(DT);
    for (game, view) in [(host, host_view), (guest, guest_view), (cy, cy_view)] {
        let problems = view.advance(game).unwrap();
        assert!(problems.is_empty(), "{problems:?}");
    }
    std::thread::yield_now();
    std::thread::sleep(Duration::from_millis(1));
}

/// Runs a frame of each window, without drawing.
fn both(host: &mut Game, guest: &mut Game, host_view: &mut GameView, guest_view: &mut GameView) {
    host.frame(DT);
    guest.frame(DT);
    let problems = host_view.advance(host).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    let problems = guest_view.advance(guest).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    // The reader threads hand over what was written.
    std::thread::yield_now();
    std::thread::sleep(Duration::from_millis(1));
}

#[test]
fn a_joined_window_shows_its_character_where_the_serving_window_has_it() {
    let Some((_one_at_a_time, device, queue)) = gpu() else {
        return;
    };
    let view = || {
        GameView::new(
            device.clone(),
            queue.clone(),
            Quality::Medium,
            None,
            (WIDTH, HEIGHT),
        )
    };
    let (mut host_view, mut guest_view) = (view(), view());
    let mut host = Game::new(world());
    let url = host.serve(0).expect("the window serves its world");
    let mut guest = Game::new(world());
    guest.join(&url).expect("the window joins the server");
    let mut own = None;
    for _ in 0..400 {
        both(&mut host, &mut guest, &mut host_view, &mut guest_view);
        if let Some(id) = guest.joined_character() {
            own = Some(id);
            break;
        }
    }
    let own = own.expect("the server gives the window a seat within 400 frames");
    assert_eq!(
        guest.player(),
        Some(own),
        "the entity in the window's document: {:?}; state {:?}",
        guest
            .session()
            .current_world()
            .entity(own)
            .map(|e| (e.name.clone(), e.character().is_some())),
        guest.host_mut().execute("net.state", &json!({}))
    );
    // The host keeps its own character: the seat's is the other one.
    assert_ne!(host.player(), Some(own), "the host plays its own character");
    let start = shown(&host, own);
    let ahead = picture(&device, &queue, &mut host_view, &mut host);
    save("window-serving-before.png", &ahead);
    // W held: the guest's character walks on, away from the host's, in the host's world.
    guest.key(Key::Forward, true);
    for _ in 0..90 {
        both(&mut host, &mut guest, &mut host_view, &mut guest_view);
    }
    guest.key(Key::Forward, false);
    for _ in 0..30 {
        both(&mut host, &mut guest, &mut host_view, &mut guest_view);
    }
    let (served_at, joined_at) = (shown(&host, own), shown(&guest, own));
    println!("walked from {start:?}: the host has {served_at:?}, the guest shows {joined_at:?}");
    assert!(apart(start, served_at) > 1.0, "the character walked");
    assert!(
        apart(served_at, joined_at) < 1.0,
        "the guest shows it where the host has it"
    );

    let serving = picture(&device, &queue, &mut host_view, &mut host);
    save("window-serving.png", &serving);
    let joined = picture(&device, &queue, &mut guest_view, &mut guest);
    save("window-joined.png", &joined);
    // Of the serving window: the seat's character between the horizon and the host's own,
    // ahead of the camera, and fewer orange pixels once it walked away.
    let rows = 150..252;
    let (before, served) = (
        orange_centre(&ahead, rows.clone()).expect("ahead of the host before the walk"),
        orange_centre(&serving, rows.clone()).expect("ahead of the host after the walk"),
    );
    println!(
        "in the serving window's picture the seat's character is at ({:.0}, {:.0}) in {} pixels \
         before the walk and at ({:.0}, {:.0}) in {} after",
        before.0, before.1, before.2, served.0, served.1, served.2
    );
    assert!(
        (served.0 - 480.0).abs() < 25.0,
        "ahead of the host's own character, where it walked"
    );
    assert!(
        f64::from(served.2) < f64::from(before.2) * 0.92,
        "smaller once it walked away from the host's camera"
    );
    // Of the joined window: its own character in the middle of its picture, as a window
    // that plays alone shows it.
    let seen = orange_centre(&joined, 0..HEIGHT as usize).expect("the joined window's own");
    println!(
        "in the joined window's picture its own character is at ({:.0}, {:.0}) in {} pixels",
        seen.0, seen.1, seen.2
    );
    assert!(
        (seen.0 - 480.0).abs() < 15.0 && (290.0..390.0).contains(&seen.1),
        "third person, in the middle of the picture"
    );
    for line in guest.take_notices() {
        println!("told: {line}");
    }
}

/// Flat land with four players: the host's own and a second client's, half a metre either side
/// of the middle, facing the same way (their third-person cameras stand almost where the
/// other does), and the two who go down twelve metres ahead of them, three metres either side
/// of their line: the guest's own body, and one more. Every character falls when it goes down.
fn falling_world() -> World {
    let mut world = World::new("net-fall", 9);
    world.terrain = Some(Terrain {
        size_m: 128.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    // Round the middle of the world, well inside it: a body that falls towards the edge has
    // no ground to lie on.
    for (name, at) in [
        ("ana", [-0.5, 0.0, 0.0]),
        ("cy", [0.5, 0.0, 0.0]),
        ("ben", [-3.0, 0.0, -12.0]),
        ("dee", [3.0, 0.0, -12.0]),
    ] {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: at,
                components: vec![
                    Component::Character(Character::falling()),
                    Component::Health(Health::default()),
                ],
                ..EntityDraft::default()
            })
            .expect("an entity");
    }
    world
}

/// The host's record of the fall of `id` as the serving window's simulation holds it.
fn host_fall(game: &Game, id: EntityId) -> Option<gamecraft_sim::collapse::Fallen> {
    game.session()
        .live()
        .and_then(|sim| sim.fallen(id).cloned())
}

/// Where the joined window shows a body that fell: its record in the simulation the window
/// shows (the predictor's or the proxies'), and the box the picture is given.
fn shown_fall(game: &Game, id: EntityId) -> Option<gamecraft_render::collapse_pose::Fall> {
    let sim = game.session().live()?;
    let fallen = sim.fallen(id)?;
    let facing = sim.world().entity(id).map_or(0.0, |e| e.rotation_y_deg);
    Some(gamecraft_render::collapse_pose::Fall::of(fallen, facing))
}

#[test]
fn a_body_that_falls_is_drawn_by_the_server_and_the_client_alike_at_three_moments() {
    let Some((_one_at_a_time, device, queue)) = gpu() else {
        return;
    };
    let view = || {
        GameView::new(
            device.clone(),
            queue.clone(),
            Quality::Medium,
            None,
            (WIDTH, HEIGHT),
        )
    };
    let (mut host_view, mut guest_view, mut cy_view) = (view(), view(), view());
    let mut host = Game::new(falling_world());
    let url = host.serve(0).expect("the window serves its world");
    // A second client first: seats are given in the order the hellos come, and it is to play
    // the character beside the host, looking the way it does, so its third-person camera
    // stands half a metre from the server's on the same two bodies, and its picture can be set
    // beside the server's.
    let mut cy = Game::new(falling_world());
    cy.join(&url).expect("the second window joins the server");
    // The guest, to play the one of the two who go down that stands far off: it looks through
    // its own eyes, and when its body goes down the eye goes with the head.
    let mut guest = Game::new(falling_world());
    guest.join(&url).expect("the window joins the server");
    let (mut own, mut cy_own) = (None, None);
    for _ in 0..500 {
        frames(
            &mut host,
            &mut guest,
            &mut cy,
            &mut host_view,
            &mut guest_view,
            &mut cy_view,
        );
        own = own.or_else(|| guest.joined_character());
        cy_own = cy_own.or_else(|| cy.joined_character());
        if own.is_some() && cy_own.is_some() {
            break;
        }
    }
    let own = own.expect("the server gives the first window a seat within 500 frames");
    let cy_own = cy_own.expect("the server gives the second window a seat within 500 frames");
    // The guest looks through its own eyes: when its body goes down, the eye goes with the head.
    guest.key(Key::ToggleView, true);
    guest.key(Key::ToggleView, false);
    for _ in 0..30 {
        frames(
            &mut host,
            &mut guest,
            &mut cy,
            &mut host_view,
            &mut guest_view,
            &mut cy_view,
        );
    }
    let players: Vec<EntityId> = host
        .session()
        .current_world()
        .entities()
        .filter(|e| e.character().is_some())
        .map(|e| e.id)
        .collect();
    let other = *players
        .iter()
        .find(|id| ![own, cy_own].contains(id) && Some(**id) != host.player())
        .expect("the one the server plays no more than the host");
    // The guest's own body is the one far off, the second client's the one beside the host.
    let far = [-3.0, 0.0, -12.0];
    assert!(
        apart(shown(&host, own), far) < 1.0,
        "the guest plays the far one: {:?}",
        shown(&host, own)
    );
    assert!(
        apart(shown(&host, cy_own), [-0.5, 0.0, 0.0]) < 2.0,
        "the second client plays the one beside the host: {:?}",
        shown(&host, cy_own)
    );
    println!(
        "the guest plays {own:?}, the second window {cy_own:?}; the host puts down {other:?} \
         and {own:?}"
    );
    // The host, as the world's master would, puts both down in one tick: the guest's own body
    // and the one beside it.
    for id in [other, own] {
        host.session_mut()
            .run(
                "entity.set_component",
                &json!({"id": id.0, "component": {"type": "health", "max": 100, "current": 0}}),
            )
            .unwrap();
    }
    let mut drawn = Vec::new();
    let mut moments = Vec::new();
    let mut eyes: Vec<(&str, f64)> = Vec::new();
    // Four moments: late in the swing (the swing goes by the square of its share, so it is
    // slow to start and fast at the end: nine tenths of it is the first clearly tilted moment),
    // one more while it settles, between two states, just rested, and long after.
    let mut since_frame = None;
    for frame in 0..600 {
        frames(
            &mut host,
            &mut guest,
            &mut cy,
            &mut host_view,
            &mut guest_view,
            &mut cy_view,
        );
        if host_fall(&host, other).is_some() && since_frame.is_none() {
            since_frame = Some(frame);
        }
        let Some(since) = since_frame else {
            continue;
        };
        let elapsed = frame - since;
        let moment = match elapsed {
            50 => Some("midway"),
            75 => Some("settling"),
            130 => Some("rested"),
            420 => Some("after"),
            _ => None,
        };
        let Some(moment) = moment else {
            continue;
        };
        let served = picture(&device, &queue, &mut host_view, &mut host);
        let beside = picture(&device, &queue, &mut cy_view, &mut cy);
        let joined = picture(&device, &queue, &mut guest_view, &mut guest);
        // Three in a row: the server's picture, the second client's, and the guest's own eyes.
        let mut side = vec![0_u8; (WIDTH * 3 * HEIGHT * 4) as usize];
        for y in 0..HEIGHT as usize {
            let (l, r) = (y * WIDTH as usize * 4, (y + 1) * WIDTH as usize * 4);
            let to = y * WIDTH as usize * 12;
            side[to..to + WIDTH as usize * 4].copy_from_slice(&served[l..r]);
            side[to + WIDTH as usize * 4..to + WIDTH as usize * 8].copy_from_slice(&beside[l..r]);
            side[to + WIDTH as usize * 8..to + WIDTH as usize * 12].copy_from_slice(&joined[l..r]);
        }
        let name = format!("fall-{moment}.png");
        save_wide(&name, &side, WIDTH * 3);
        // The eye of the guest, who looks through its own fallen body's head: its height.
        let eye = guest.camera(16.0 / 9.0).position;
        println!(
            "{moment}: the guest's eye at {:.3} m; the server's record {:?}; the guest's {:?}; \
             the second client's {:?}",
            eye[1],
            host_fall(&host, other).map(|f| (f.stage, f.since_tick, f.pose.position)),
            shown_fall(&guest, other).map(|f| (f.resting, f.since_tick, f.centre)),
            shown_fall(&cy, other).map(|f| (f.resting, f.since_tick, f.centre)),
        );
        // Where the two bodies are in the server's picture and in the second client's: the
        // safety orange of the rows under the horizon and above the near characters (the
        // windows' own stand in the lower rows).
        let rows = 150..250;
        let (here, there) = (
            orange_centre(&served, rows.clone()),
            orange_centre(&beside, rows.clone()),
        );
        println!("{moment}: orange at {here:?} on the server, {there:?} on the second client");
        // The window's clocks as it draws this moment: the server's tick it shows, and the
        // tick its own simulation runs on.
        let clocks = guest.host_mut().execute("net.profile", &json!({})).unwrap();
        let render = clocks["render_tick"].as_u64().expect("the render tick");
        let own_tick = clocks["prediction"]["tick"]
            .as_u64()
            .expect("the prediction's tick");
        eyes.push((moment, eye[1]));
        drawn.push(name);
        moments.push((
            moment,
            host_fall(&host, other).map(|f| (f.stage, f.since_tick)),
            shown_fall(&guest, other).map(|f| (f.resting, f.since_tick, f.centre)),
            shown_fall(&guest, own).map(|f| (f.resting, f.since_tick, f.centre)),
            (render, own_tick),
            (here, there),
        ));
    }
    for m in &moments {
        println!("{m:?}");
    }
    assert_eq!(drawn.len(), 4, "four moments drawn");
    let (midway, settling, rested, after) = (&moments[0], &moments[1], &moments[2], &moments[3]);
    // Late in the swing: the server has it falling; the client shows it fallen and not yet
    // at rest, with the fall begun at the same moment of its own clock: its since_tick is the
    // server's moved by the lead the window had when the word came. The eye of the guest, who
    // looks through its own fallen body's head, is well down from where it stood.
    let (stage, since_server) = midway.1.expect("the server has a record");
    assert!(
        stage != gamecraft_sim::collapse::FallStage::Resting,
        "falling on the server"
    );
    let (_, since_shown, _) = midway.2.expect("the client shows the other's fall");
    let (render, own_tick) = midway.4;
    let lead = i64::try_from(own_tick).unwrap() - i64::try_from(render).unwrap();
    let shift = i64::try_from(since_shown).unwrap() - i64::try_from(since_server).unwrap();
    println!(
        "the fall began at {since_server} on the server; at this moment the window shows tick \
         {render} on its clock {own_tick} (a lead of {lead}); its record carries a shift of {shift}"
    );
    // The shift was settled when the word came, by the lead the window had then, and kept: a
    // lead of a dozen ticks or so, and it does not follow the lead of later frames.
    assert!(
        (6..=16).contains(&shift),
        "begun at the same moment of the window's own clock: a shift of {shift}"
    );
    assert_eq!(
        midway.3.unwrap().1,
        since_shown,
        "the window's own body carries the same shift"
    );
    assert!(!midway.2.unwrap().0, "not yet at rest midway");
    assert!(!midway.3.unwrap().0, "its own not yet at rest midway");
    let (eye_midway, eye_rested, eye_after) = (eyes[0].1, eyes[2].1, eyes[3].1);
    println!(
        "the guest's eye: {eye_midway:.3} m midway, {eye_rested:.3} at rest, {eye_after:.3} after"
    );
    // Standing it is 1.65 (the character's eye height), lying 0.125: well down from standing
    // and not yet on the ground. The swing goes by the square of its share and the window
    // shows a packet behind the server, so the eye is a little higher than the server's box.
    assert!(
        eye_midway < 1.3,
        "the eye goes down with the head during the swing: {eye_midway:.3} m"
    );
    // The server's picture and the second client's, taken half a metre apart on the same two
    // bodies: the orange of them lies at the same place in both, the same amount of it, at
    // every moment; and between two states while it settles the client's is no stiller than the
    // server's (a packet behind, not a body held).
    for (moment, (here, there)) in [
        ("midway", midway.5),
        ("settling", settling.5),
        ("rested", rested.5),
        ("after", after.5),
    ] {
        let (here, there) = (
            here.expect("orange on the server"),
            there.expect("orange on the client"),
        );
        println!(
            "{moment}: the bodies at ({:.0}, {:.0}) in {} pixels on the server, ({:.0}, {:.0}) in \
             {} on the client",
            here.0, here.1, here.2, there.0, there.1, there.2
        );
        assert!(
            (here.0 - there.0).abs() < 40.0 && (here.1 - there.1).abs() < 25.0,
            "{moment}: the bodies lie at another place on the client: {here:?} against {there:?}"
        );
        assert!(
            (f64::from(here.2) - f64::from(there.2)).abs() <= 0.15 * f64::from(here.2.max(there.2)),
            "{moment}: another amount of body on the client: {} against {} pixels",
            here.2,
            there.2
        );
    }
    // While it settles the server is still moving it: the moment is between two states.
    assert_ne!(
        settling.1.map(|m| m.0),
        Some(gamecraft_sim::collapse::FallStage::Resting),
        "still settling on the server"
    );
    // Rested: both at rest; the client's record says so too; its box is the server's; the eye
    // is on the ground, at the height of the head of a body that lies.
    assert_eq!(
        rested.1.map(|m| m.0),
        Some(gamecraft_sim::collapse::FallStage::Resting)
    );
    let rested_client = rested
        .2
        .as_ref()
        .expect("the client shows the other's fall");
    assert!(rested_client.0, "the client shows it at rest");
    assert!(rested.3.unwrap().0, "its own at rest");
    assert!(
        (eye_rested - 0.2).abs() < 0.15,
        "the eye at the height of a lying head: {eye_rested:.3} m"
    );
    // Long after: the same pose as at rest, on both, and nothing moved again.
    assert_eq!(
        rested_client.2,
        after.2.unwrap().2,
        "the other's box does not move again"
    );
    assert_eq!(
        rested.3.unwrap().2,
        after.3.unwrap().2,
        "its own box does not move again"
    );
    assert!((eye_after - eye_rested).abs() < 1e-3, "the eye stays down");
    // The shift was kept: the same over the moments, while the window's lead grew.
    assert_eq!(
        midway.2.unwrap().1,
        rested.2.unwrap().1,
        "kept: midway and rested"
    );
    assert_eq!(
        rested.2.unwrap().1,
        after.2.unwrap().1,
        "kept: rested and after"
    );
    for line in guest.take_notices() {
        println!("told: {line}");
    }
}
