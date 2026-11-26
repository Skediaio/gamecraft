//! A measurement, not a gate: the window's per-frame path (the game's frame and the renderer's
//! sync, as `GameView::draw` runs them) on a generated world of 300 000 static boxes and one
//! character that walks, timed per frame. Run it in release:
//!
//! `cargo test --release -p gamecraft --test frame_bench -- --ignored --nocapture`
//!
//! Skips with one printed line when no GPU adapter exists (a software one will do).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft::game::Game;
use gamecraft::input::Key;
use gamecraft_render::{WorldRenderer, headless_gpu};
use gamecraft_sim::DT;
use gamecraft_world::{Character, Component, EntityDraft, Shape, Terrain, TerrainSource, World};
use std::time::Instant;

/// How many static boxes the generated world holds, unless `GAMECRAFT_BENCH_STATICS` says.
const DEFAULT_STATICS: usize = 300_000;
/// Frames timed after the warm-up.
const FRAMES: u32 = 30;

fn big_world(statics: usize) -> World {
    let mut world = World::new("bench", 1);
    world.terrain = Some(Terrain {
        size_m: 2048.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    for i in 0..statics {
        world
            .add_entity(EntityDraft {
                position: [
                    -900.0 + (i % 600) as f64 * 3.0,
                    0.0,
                    -900.0 + (i / 600) as f64 * 3.0,
                ],
                components: vec![Component::Shape(Shape {
                    color: [0.2 + (i % 7) as f32 * 0.1, 0.5, 0.4],
                    ..Shape::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    world
        .add_entity(EntityDraft {
            name: "Walker".into(),
            position: [0.0, 0.0, 1000.0],
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    world
}

#[test]
#[ignore = "a measurement: run it in release with --ignored --nocapture"]
fn window_frame_on_300k_static_entities() {
    let (device, queue) = match headless_gpu() {
        Ok(gpu) => gpu,
        Err(e) => {
            println!("skipping the frame bench: {e}");
            return;
        }
    };
    let statics = std::env::var("GAMECRAFT_BENCH_STATICS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(DEFAULT_STATICS);
    let t = Instant::now();
    let mut game = Game::new(big_world(statics));
    println!("game start: {:.0} ms", t.elapsed().as_secs_f64() * 1e3);
    let mut renderer = WorldRenderer::new(device, queue);
    game.key(Key::Forward, true);
    // The phases of one window frame, summed over the timed frames.
    let mut phases = [0.0_f64; 4];
    let one_frame = |game: &mut Game, renderer: &mut WorldRenderer, phases: &mut [f64; 4]| {
        let t = Instant::now();
        game.frame(DT);
        phases[0] += t.elapsed().as_secs_f64();
        let t = Instant::now();
        let _ = game.take_assets();
        phases[1] += t.elapsed().as_secs_f64();
        let t = Instant::now();
        renderer.set_hidden_character(game.hidden_character());
        renderer.set_followed_character(game.player());
        let world = game.display_world();
        phases[2] += t.elapsed().as_secs_f64();
        let t = Instant::now();
        let _ = renderer.sync(&world, game.heights());
        phases[3] += t.elapsed().as_secs_f64();
    };
    let t = Instant::now();
    one_frame(&mut game, &mut renderer, &mut phases);
    println!(
        "first frame (scene built): {:.0} ms",
        t.elapsed().as_secs_f64() * 1e3
    );
    for _ in 0..3 {
        one_frame(&mut game, &mut renderer, &mut phases);
    }
    phases = [0.0; 4];
    let t = Instant::now();
    for _ in 0..FRAMES {
        one_frame(&mut game, &mut renderer, &mut phases);
    }
    let per_frame = t.elapsed().as_secs_f64() * 1e3 / f64::from(FRAMES);
    let ms = |i: usize| phases[i] * 1e3 / f64::from(FRAMES);
    println!(
        "phases per frame: game.frame {:.3} ms, take_assets {:.3} ms, display_world {:.3} ms, \
         sync {:.3} ms",
        ms(0),
        ms(1),
        ms(2),
        ms(3)
    );
    println!("BENCH {statics} statics, 1 character: {per_frame:.2} ms per frame (step + sync)");
    // Where the game's frame goes: the engine's commands alone.
    let time = |game: &mut Game, command: &str, params: serde_json::Value| {
        let t = Instant::now();
        for _ in 0..FRAMES {
            let _ = game.session_mut().run(command, &params);
        }
        t.elapsed().as_secs_f64() * 1e3 / f64::from(FRAMES)
    };
    println!(
        "commands per call: sim.step {:.3} ms, sim.state {:.3} ms, sim.step with 0 ticks {:.3} ms",
        time(
            &mut game,
            "sim.step",
            serde_json::json!({"ticks": 1, "hash": false})
        ),
        time(&mut game, "sim.state", serde_json::json!({"hash": false})),
        time(
            &mut game,
            "sim.step",
            serde_json::json!({"ticks": 0, "hash": false})
        ),
    );
}
