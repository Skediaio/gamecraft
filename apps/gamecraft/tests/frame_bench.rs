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
use gamecraft_render::{PictureRequest, WorldRenderer, headless_gpu};
use gamecraft_sim::DT;
use gamecraft_world::{
    Character, Component, EntityDraft, Model, Shape, Terrain, TerrainSource, World,
};
use std::time::Instant;

/// The base body (`examples/characters/base-body.glb`): a character's model skinned on the
/// canonical skeleton, posed and drawn through its joint palette.
const BODY: &[u8] = include_bytes!("../../../examples/characters/base-body.glb");
const BODY_ASSET: &str = "characters/base-body.glb";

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

/// Fifty characters that all walk, in a small flat world: once as capsules (a character
/// without a model, the window before skinned models) and once wearing the base body (posed
/// from the bodies handed over as the window does, a palette per character per picture). The
/// window's frame, the sync and a picture are timed apart, as the pose is taken in the picture.
///
/// `cargo test --release -p gamecraft --test frame_bench fifty -- --ignored --nocapture`
#[test]
#[ignore = "a measurement: run it in release with --ignored --nocapture"]
fn fifty_walking_characters_as_capsules_and_in_the_base_body() {
    let (device, queue) = match headless_gpu() {
        Ok(gpu) => gpu,
        Err(e) => {
            println!("skipping the skinned bench: {e}");
            return;
        }
    };
    const WARM_UP: u32 = 3;
    const TIMED: u32 = 20;
    for (what, model) in [("capsules", false), ("the base body", true)] {
        let mut world = World::new("bench", 1);
        world.terrain = Some(Terrain {
            size_m: 256.0,
            cell_m: 1.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Terrain::default()
        });
        let mut walkers = Vec::new();
        for i in 0..50 {
            let mut components = vec![Component::Character(Character::default())];
            if model {
                components.push(Component::Model(Model::of(BODY_ASSET)));
            }
            walkers.push(
                world
                    .add_entity(EntityDraft {
                        name: format!("Walker {i}"),
                        position: [-15.0 + (i % 10) as f64 * 3.0, 0.0, -(i / 10) as f64 * 3.0],
                        components,
                        ..EntityDraft::default()
                    })
                    .unwrap(),
            );
        }
        let mut game = Game::new(world);
        if model {
            game.provide_assets(vec![(BODY_ASSET.to_string(), BODY.to_vec())]);
        }
        let mut renderer = WorldRenderer::new(device.clone(), queue.clone());
        game.key(Key::Forward, true);
        // The first frame starts the simulation; then every other character walks north too,
        // by its stored input, as a behaviour would have it.
        game.frame(DT);
        for id in walkers.iter().skip(1) {
            let _ = game.session_mut().run(
                "sim.input",
                &serde_json::json!({"entity": id.0, "forward": 1.0}),
            );
        }
        let camera = gamecraft_render::Camera {
            position: [0.0, 2.5, 12.0],
            target: [0.0, 1.0, -5.0],
            fov_y_deg: 60.0,
        };
        let mut clock = 0.0_f64;
        let mut ms = [0.0_f64; 3];
        let one_frame =
            |game: &mut Game, renderer: &mut WorldRenderer, clock: &mut f64, ms: &mut [f64; 3]| {
                let t = Instant::now();
                game.frame(DT);
                ms[0] += t.elapsed().as_secs_f64();
                let assets = game.take_assets();
                let t = Instant::now();
                renderer.set_hidden_character(game.hidden_character());
                renderer.set_followed_character(game.player());
                for (path, bytes) in assets {
                    renderer.provide_asset(&path, bytes);
                }
                let world = game.display_world();
                let _ = renderer.sync(&world, game.heights());
                renderer.set_bodies(game.bodies());
                ms[1] += t.elapsed().as_secs_f64();
                *clock += DT;
                let t = Instant::now();
                let picture = renderer.render(&PictureRequest {
                    width: 320,
                    height: 240,
                    camera,
                    time_s: *clock,
                    shadow_filter: None,
                    exposure: None,
                });
                ms[2] += t.elapsed().as_secs_f64();
                picture.map(|p| (p.stats.draws, p.stats.instances))
            };
        for _ in 0..WARM_UP {
            let _ = one_frame(&mut game, &mut renderer, &mut clock, &mut ms);
        }
        ms = [0.0; 3];
        let t = Instant::now();
        let mut last = Ok((0, 0));
        for _ in 0..TIMED {
            last = one_frame(&mut game, &mut renderer, &mut clock, &mut ms);
        }
        let per_frame = t.elapsed().as_secs_f64() * 1e3 / f64::from(TIMED);
        let phase = |i: usize| ms[i] * 1e3 / f64::from(TIMED);
        println!(
            "phases per frame as {what}: game.frame {:.2} ms, sync with the bodies handed over \
             {:.2} ms, the picture (the pose taken in it) {:.2} ms; the picture drew {:?}",
            phase(0),
            phase(1),
            phase(2),
            last
        );
        println!(
            "BENCH 50 walking characters as {what}: {per_frame:.2} ms per frame (frame + sync + picture)"
        );
    }
    // The pose alone, on the CPU, as the renderer takes it in every picture: fifty characters'
    // locomotion states stepped and their palettes built, 200 frames, in release. The picture
    // above is the software rasteriser's work (llvmpipe), not the pose's.
    let data = gamecraft_render::model::parse(BODY, &|_: &str| None).expect("the body reads");
    let rig = data.rig.as_ref().expect("the body has a rig");
    let set = rig
        .locomotion
        .as_ref()
        .expect("the body has locomotion clips");
    let motion = gamecraft_render::rig::BodyMotion {
        velocity: [0.0, 0.0, -1.6],
        ..gamecraft_render::rig::BodyMotion::default()
    }
    .motion(&Character::default(), 0.0);
    let mut states: Vec<gamecraft_render::locomotion::LocomotionState> =
        (0..50).map(|_| Default::default()).collect();
    let frames = 200;
    let t = Instant::now();
    let mut bytes = 0usize;
    for k in 0..frames {
        for state in &mut states {
            let pose = state.step(set, &rig.skeleton, &motion, DT).drawn;
            bytes += pose.palette(&rig.skeleton).len();
        }
        let _ = k;
    }
    let per_frame = t.elapsed().as_secs_f64() * 1e3 / f64::from(frames);
    println!(
        "BENCH pose on the CPU: 50 walking characters stepped and paletted: {per_frame:.3} ms per \
         frame ({:.1} us a character, {} palette bytes a frame)",
        per_frame * 1e3 / 50.0,
        bytes / frames as usize * 64
    );
}
