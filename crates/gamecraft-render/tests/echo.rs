//! The echo of a commanded sound on a real GPU (`docs/design/sound.md`, *The echo of a sound*):
//! in a closed room at midnight, where no pixel is lit, a bell rung at the centre has its echo
//! found by the simulation (`Sim::emit_sound`), and the surfaces it came back from are shown as
//! lights that fade ([`WorldRenderer::set_reveals`]): the walls and the floor light up around
//! the bell, the picture is dark again once the reveal's ticks passed, the lights near each
//! other are folded so a ring of 64 rays is never more lights than a cell holds, and the
//! exposure does not follow them. The pictures are written to `out/render-echo-{dark,rung,
//! faded}.png` and their numbers (lit pixels, mean luminance) are printed and checked. The GPU
//! test skips without an adapter (and fails with `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, encode_png, headless_gpu};
use gamecraft_sim::sound::{Echo, Reveal};
use gamecraft_sim::{Sim, SoundKind};
use gamecraft_world::{
    Character, Component, EntityDraft, Shape, ShapeKind, Sound, Terrain, TerrainSource, World,
};
use std::sync::{Mutex, MutexGuard, OnceLock};

static SERIAL: Mutex<()> = Mutex::new(());

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;
/// The inner faces of the four walls, metres from the centre.
const WALL_M: f64 = 6.0;
/// Where the bell rings.
const RUNG_AT: [f64; 3] = [0.0, 1.2, 0.0];
const REVEAL_TICKS: u64 = 180;
const PALE_BLUE: [f32; 3] = [0.35, 0.65, 1.0];

fn renderer() -> Option<(MutexGuard<'static, ()>, WorldRenderer)> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some((
            guard,
            WorldRenderer::new_for_stills(device.clone(), queue.clone()),
        )),
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            None
        }
    }
}

/// A closed room of 12 m by 12 m on flat ground on the darkest night (`dark_night`, the sky
/// covered): four walls of dark rock whose inner faces are `WALL_M` from the centre, a
/// ceiling, and a character at the centre, with sound settings; playing, one tick in.
fn room() -> (Sim, gamecraft_world::HeightField, gamecraft_world::EntityId) {
    let mut world = World::new("room", 5);
    let terrain = Terrain {
        size_m: 64.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    };
    let heights = terrain.build().unwrap();
    world.terrain = Some(terrain);
    world.environment.time_of_day_h = 0.0;
    world.environment.mist = 0.0;
    world.environment.cloud_cover = 1.0;
    world.environment.dark_night = Some(true);
    world.sound = Some(Sound::default());
    for (name, position, size) in [
        ("Wall north", [0.0, 0.0, -(WALL_M + 0.2)], [12.8, 4.0, 0.4]),
        ("Wall south", [0.0, 0.0, WALL_M + 0.2], [12.8, 4.0, 0.4]),
        ("Wall east", [WALL_M + 0.2, 0.0, 0.0], [0.4, 4.0, 12.8]),
        ("Wall west", [-(WALL_M + 0.2), 0.0, 0.0], [0.4, 4.0, 12.8]),
        ("Ceiling", [0.0, 4.0, 0.0], [13.6, 0.3, 13.6]),
    ] {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position,
                components: vec![Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size,
                    solid: true,
                    color: [0.16, 0.15, 0.14],
                    ..Shape::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    let ringer = world
        .add_entity(EntityDraft {
            name: "Ringer".into(),
            position: [0.0, 0.0, 0.0],
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    (sim, heights, ringer)
}

fn camera() -> Camera {
    // The eyes of the ringer, looking north at the wall: the character's own body is left out.
    Camera {
        position: [0.0, 1.6, 0.0],
        target: [0.0, 1.4, -WALL_M],
        fov_y_deg: 70.0,
    }
}

/// The picture of the room while `reveals` are shown at `tick` (none for an empty list).
fn show(
    r: &mut WorldRenderer,
    sim: &Sim,
    heights: &gamecraft_world::HeightField,
    ringer: gamecraft_world::EntityId,
    reveals: &[Reveal],
    tick: u64,
) -> Picture {
    r.set_hidden_character(Some(ringer));
    r.set_followed_character(Some(ringer));
    r.set_reveals(reveals.iter().copied(), tick);
    r.sync(sim.world(), Some(heights));
    let picture = r
        .render(&PictureRequest {
            width: WIDTH,
            height: HEIGHT,
            camera: camera(),
            time_s: 0.0,
            shadow_filter: None,
            exposure: None,
        })
        .unwrap();
    assert!(
        !picture.problems.iter().any(|p| p.contains("left out")),
        "lights left out: {:?}",
        picture.problems
    );
    picture
}

fn save(name: &str, p: &Picture) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR").map_or_else(
        || std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out"),
        std::path::PathBuf::from,
    );
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, encode_png(&p.rgba, p.width, p.height).unwrap()).unwrap();
    println!("wrote {}", path.display());
}

fn luminance(p: &Picture, x: u32, y: u32) -> f64 {
    let i = ((y * p.width + x) * 4) as usize;
    let [r, g, b] = [p.rgba[i], p.rgba[i + 1], p.rgba[i + 2]].map(|v| f64::from(v) / 255.0);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// The pixels of the whole picture over `threshold` in luminance, and the picture's mean.
fn stats(p: &Picture, threshold: f64) -> (u32, f64) {
    let (mut count, mut sum) = (0, 0.0);
    for y in 0..p.height {
        for x in 0..p.width {
            let l = luminance(p, x, y);
            if l > threshold {
                count += 1;
            }
            sum += l;
        }
    }
    let n = f64::from(p.width * p.height);
    (count, sum / n)
}

/// Luminance above which a pixel counts as lit by an echo.
const LIT_ABOVE: f64 = 0.04;

#[test]
fn the_echo_of_a_bell_shows_the_room_as_lights_that_fade() {
    let Some((_guard, mut r)) = renderer() else {
        return;
    };
    let (mut sim, heights, ringer) = room();
    // Dark: the closed room at midnight lights nothing.
    let dark = show(&mut r, &sim, &heights, ringer, &[], 0);
    save("render-echo-dark.png", &dark);
    let (lit_dark, mean_dark) = stats(&dark, LIT_ABOVE);
    println!("dark: {lit_dark} lit pixels, mean luminance {mean_dark:.5}");
    assert_eq!(lit_dark, 0, "the closed room at midnight lights no pixel");
    assert!(mean_dark < 0.01, "the dark room: {mean_dark}");

    // Rung: the bell's echo comes back from the walls and the floor around it.
    let before = sim.tick();
    let found = sim
        .emit_sound(
            ringer,
            RUNG_AT[1],
            100.0,
            Some("bell.ring"),
            Some(Echo {
                // The count the example game's hand bell asks for.
                rays: 48,
                max_m: 20.0,
                reveal_ticks: REVEAL_TICKS,
                color: PALE_BLUE,
            }),
        )
        .unwrap();
    assert!(found.len() > 20, "{} surfaces", found.len());
    let tick = sim.tick();
    assert_eq!(tick, before, "a sound is not a tick");
    let reveals: Vec<Reveal> = sim.reveals().collect();
    assert_eq!(reveals.len(), found.len());
    let rung = show(&mut r, &sim, &heights, ringer, &reveals, tick);
    save("render-echo-rung.png", &rung);
    let (lit_rung, mean_rung) = stats(&rung, LIT_ABOVE);
    // The floor right under the bell answers first (2.4 m: 7 ms), the walls from 12 m on.
    let events = {
        sim.step(1);
        let first = sim.take_events();
        sim.step(8);
        let mut all = first;
        all.extend(sim.take_events());
        all
    };
    let echoes = events
        .iter()
        .filter(|e| {
            matches!(
                e.kind,
                gamecraft_sim::EventKind::Heard {
                    kind: Some(SoundKind::Echo),
                    ..
                }
            )
        })
        .count();
    println!(
        "rung: {} surfaces, {lit_rung} lit pixels over {LIT_ABOVE}, mean luminance {mean_rung:.4}; \
{echoes} echoes heard in nine ticks",
        found.len()
    );
    assert!(
        lit_rung > WIDTH * HEIGHT / 12,
        "the echo lights the room: {lit_rung} pixels over {LIT_ABOVE}"
    );
    assert!(
        mean_rung > 4.0 * mean_dark.max(1e-4),
        "the room with the echo: {mean_rung} against {mean_dark}"
    );
    // Half way through the reveal the lights are half as strong: fewer lit pixels.
    let half = show(
        &mut r,
        &sim,
        &heights,
        ringer,
        &reveals,
        tick + REVEAL_TICKS / 2,
    );
    let (lit_half, mean_half) = stats(&half, LIT_ABOVE);
    println!("half: {lit_half} lit pixels, mean luminance {mean_half:.4}");
    assert!(
        mean_half < 0.75 * mean_rung && lit_half < lit_rung,
        "fading: {lit_half} pixels and {mean_half} against {lit_rung} and {mean_rung}"
    );
    assert!(mean_half > 0.3 * mean_rung, "not gone at half: {mean_half}");

    // After the last tick of the reveal the room is dark again.
    let faded = show(
        &mut r,
        &sim,
        &heights,
        ringer,
        &reveals,
        tick + REVEAL_TICKS,
    );
    save("render-echo-faded.png", &faded);
    let (lit_faded, mean_faded) = stats(&faded, LIT_ABOVE);
    println!("faded: {lit_faded} lit pixels, mean luminance {mean_faded:.5}");
    assert_eq!(lit_faded, 0, "the echo is over: {lit_faded} pixels");
    assert!(mean_faded < 0.01, "the dark again: {mean_faded}");
}
