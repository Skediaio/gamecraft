//! A measurement, not a gate: what a frame costs in the game master's view against the
//! player's, on a plain with 14 000 entities and soldiers on it, half of them walking, at
//! one tick a frame. Three seconds of frames in the player's view, then with the game
//! master's camera up (where the window looked, over the soldiers, and with the cursor
//! moving), then in the player's view again; each with the window's own stages
//! (`gamecraft::profile::Stages`), the tick frame by frame (what comes once a second shows
//! as a few long frames), the walks over the entities by place and, with
//! `--features profile`, the simulation's stages inside the tick. Then what the mode asks
//! now and then, each alone. Times on a shared machine drift between stretches: read the
//! counts, and compare times only within a stretch. Run it in release:
//!
//! `cargo test --release -p gamecraft --features profile --test gmview_bench -- --ignored
//! --nocapture --test-threads 1`
//!
//! Skips with one printed line when no GPU adapter exists (a software one will do: the
//! stages before the GPU are the processor's either way).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft::game::Game;
use gamecraft::profile::Stages;
use gamecraft::view::GameView;
use gamecraft_engine::controls::Input;
use gamecraft_gm::State;
use gamecraft_math::DVec3;
use gamecraft_render::{Quality, headless_gpu};
use gamecraft_world::{Character, Component, EntityDraft, Terrain, TerrainSource, World};
use serde_json::json;
use std::time::Instant;

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const FPS: f64 = 60.0;
/// Frames of a stretch.
const FRAMES: u32 = 180;
/// Entities the world holds when the frames are measured.
const ENTITIES: usize = 14_000;

thread_local! {
    /// When the stage of the tick being timed began: the mark before, or the game's frame.
    static LAST: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
}

/// The work counted on this thread: walks over the entities and prefabs read for their
/// assets.
fn work() -> (u64, u64) {
    (
        gamecraft_world::entity_walks(),
        gamecraft_automation::prefab_asset_reads(),
    )
}

/// What a stretch of frames cost a frame: the stages, the hand-over of assets, the whole,
/// and the work.
#[derive(Default)]
struct Stretch {
    stages: Stages,
    assets_ms: f64,
    whole_ms: f64,
    walks: u64,
    prefabs: u64,
    /// The places that walked over the entities, with how often.
    places: std::collections::BTreeMap<String, u64>,
}

impl Stretch {
    fn tell(&self, name: &str) {
        let n = f64::from(FRAMES);
        let s = &self.stages;
        let cpu = self.whole_ms / n;
        println!(
            "== {name}: {cpu:.3} ms a frame on the processor (the GPU's own time is not in it)"
        );
        let share = |ms: f64| 100.0 * ms / self.whole_ms.max(f64::MIN_POSITIVE);
        for (stage, ms) in [
            ("tick (Game::frame)", s.tick),
            ("assets (Game::poll_assets)", self.assets_ms),
            ("world (display_world)", s.world),
            ("sync", s.sync),
            ("frame (what the frame asks of the game)", s.frame),
            ("pose", s.pose),
            ("encode", s.encode),
        ] {
            println!("  {stage}: {:.3} ms, {:.1} %", ms / n, share(ms));
        }
        let sum = s.tick + self.assets_ms + s.world + s.sync + s.frame + s.pose + s.encode;
        println!(
            "  the stages together: {:.3} ms, {:.1} % of the frame",
            sum / n,
            share(sum)
        );
        println!(
            "  a frame: {:.1} walks over the entities, {:.1} prefabs read for their assets",
            self.walks as f64 / n,
            self.prefabs as f64 / n
        );
        for (place, count) in &self.places {
            println!("    {count} walks in the stretch at {place}");
        }
    }
}

/// One frame as the window runs it, drawn into `target`, added to `into`.
fn frame(
    game: &mut Game,
    view: &mut GameView,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    target: &wgpu::TextureView,
    into: &mut Stretch,
) {
    let (walks, prefabs) = work();
    let places = gamecraft_world::entity_walk_places();
    let started = Instant::now();
    LAST.with(|last| last.set(Some(started)));
    let ticks = game.frame(1.0 / FPS);
    let tick_ms = started.elapsed().as_secs_f64() * 1e3;
    let clock = Instant::now();
    let files = game.poll_assets();
    into.assets_ms += clock.elapsed().as_secs_f64() * 1e3;
    view.provide_assets(files);
    view.provide_models_ahead(game.take_models_ahead());
    view.ticked(ticks, tick_ms);
    let mut encoder = device.create_command_encoder(&Default::default());
    let _ = view.draw(game, target, &mut encoder).unwrap();
    // Until here the processor's part of the frame; what follows is the GPU's.
    let whole = started.elapsed().as_secs_f64() * 1e3;
    queue.submit([encoder.finish()]);
    view.frame_over(0.0, whole);
    let last = view.profile().last();
    let s = &mut into.stages;
    s.tick += last.tick;
    s.world += last.world;
    s.sync += last.sync;
    s.frame += last.frame;
    s.pose += last.pose;
    s.encode += last.encode;
    into.whole_ms += whole;
    let (walks_after, prefabs_after) = work();
    into.walks += walks_after - walks;
    into.prefabs += prefabs_after - prefabs;
    for (place, count) in gamecraft_world::entity_walk_places_since(&places) {
        *into.places.entry(place).or_default() += count;
    }
}

/// The mannequin (`examples/characters/mannequin.glb`): a soldier's body.
const BODY: &[u8] = include_bytes!("../../../examples/characters/mannequin.glb");
const BODY_ASSET: &str = "characters/mannequin.glb";

/// The game master's view against the player's, on the same world in the same minutes.
#[test]
#[ignore = "a measurement: run it in release with --ignored --nocapture"]
fn what_the_game_master_s_view_costs_with_sixty_soldiers() {
    measure(60);
}

#[test]
#[ignore = "a measurement: run it in release with --ignored --nocapture"]
fn what_the_game_master_s_view_costs_with_three_hundred_soldiers() {
    measure(300);
}

/// The frames and the asks, on the project filled to [`ENTITIES`] entities, `soldiers` of
/// them armed characters of whom every second one walks.
fn measure(soldiers: usize) {
    let (device, queue) = match headless_gpu() {
        Ok(gpu) => gpu,
        Err(e) => {
            println!("skipping the game master view bench: {e}");
            return;
        }
    };
    // A plain a game master may direct, with the window's own character on it.
    let mut world = World::new("Plain", 3);
    world.terrain = Some(Terrain {
        size_m: 1200.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    world.view.game_master = true;
    world
        .add_entity(EntityDraft {
            name: "Player".into(),
            position: [50.0, 0.0, 50.0],
            components: vec![Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    let mut game = Game::new(world);
    game.provide_assets(vec![(BODY_ASSET.to_string(), BODY.to_vec())]);
    let mut walkers = Vec::new();
    for i in 0..soldiers {
        let added = game
            .session_mut()
            .run(
                "entity.add",
                &json!({
                    "name": format!("Soldier {i}"),
                    "position": [60.0 + (i % 10) as f64 * 4.0, 0.0, 60.0 + (i / 10) as f64 * 4.0],
                    "components": [
                        {"type": "character"},
                        {"type": "health", "max": 100.0, "current": 100.0},
                        {
                            "type": "launcher",
                            "muzzle_velocity_mps": 800.0,
                            "mass_kg": 0.0109,
                            "rate_s": 0.8,
                            "magazine": 10,
                            "reload_s": 3.0,
                        },
                        {"type": "model", "asset": BODY_ASSET},
                    ],
                }),
            )
            .unwrap();
        if i % 2 == 0 {
            walkers.push(added["id"].as_u64().unwrap());
        }
    }
    for id in &walkers {
        game.session_mut()
            .run(
                "sim.input",
                &json!({"entity": id, "forward": 1, "yaw_deg": 270}),
            )
            .unwrap();
    }
    let have = game.session().current_world().entities().count();
    let shape = serde_json::to_value(gamecraft_world::Component::Shape(
        gamecraft_world::Shape::default(),
    ))
    .unwrap();
    let clock = Instant::now();
    for i in 0..ENTITIES.saturating_sub(have) {
        game.session_mut()
            .run(
                "entity.add",
                &json!({
                    "position": [
                        150.0 + (i % 120) as f64 * 3.0,
                        0.0,
                        150.0 + (i / 120) as f64 * 3.0
                    ],
                    "components": [shape.clone()],
                }),
            )
            .unwrap();
    }
    let world = game.session().current_world();
    println!(
        "{soldiers} soldiers, {} of them walking; the plain with {} entities, {} prefabs, \
         {} triggers, {} scripts ({:.0} ms to add the boxes, a command each)",
        walkers.len(),
        world.entities().count(),
        world.prefabs.len(),
        world.triggers.len(),
        world.scripts.len(),
        clock.elapsed().as_secs_f64() * 1e3
    );
    let mut view = GameView::new(
        device.clone(),
        queue.clone(),
        Quality::default(),
        None,
        (WIDTH, HEIGHT),
    );
    view.provide_assets(game.take_assets());
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("game master view bench target"),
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
    let target = texture.create_view(&wgpu::TextureViewDescriptor::default());
    // The first frames build the scene and settle the hand-over of assets.
    let mut settle = Stretch::default();
    let clock = Instant::now();
    for _ in 0..30 {
        frame(&mut game, &mut view, &device, &queue, &target, &mut settle);
    }
    println!(
        "30 frames to settle: {:.0} ms",
        clock.elapsed().as_secs_f64() * 1e3
    );

    // Where the tick goes (with `--features profile`): the simulation's own stages, timed
    // between its marks, over the frames nobody touches a key in.
    #[cfg(feature = "profile")]
    let stages = {
        use std::cell::RefCell;
        use std::collections::BTreeMap;
        use std::rc::Rc;
        let stages: Rc<RefCell<BTreeMap<&'static str, f64>>> = Rc::default();
        let kept = Rc::clone(&stages);
        gamecraft_sim::profile::set_hook(Some(Box::new(move |stage| {
            // What ran since the mark before, or since the game's frame began: the first
            // mark of a frame's first tick ends the game's own work before the step too.
            let took = LAST.with(|last| {
                let took = last
                    .get()
                    .map_or(0.0, |at| at.elapsed().as_secs_f64() * 1e3);
                last.set(Some(Instant::now()));
                took
            });
            *kept.borrow_mut().entry(stage).or_default() += took;
        })));
        stages
    };
    #[cfg(feature = "profile")]
    let told = |name: &str, tick_ms: f64| {
        let mut stages = stages.borrow_mut();
        let tick = tick_ms / f64::from(FRAMES);
        let mut sorted: Vec<_> = stages.iter().map(|(k, v)| (*k, *v)).collect();
        sorted.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut inside = 0.0;
        println!("  {name}: the tick of {tick:.3} ms a frame, by the simulation's stages:");
        for (stage, took) in sorted.iter().take(12) {
            let ms = took / f64::from(FRAMES);
            inside += ms;
            println!("    {ms:>8.4} ms  {stage}");
        }
        println!(
            "    {:>8.4} ms  the rest: after the tick's last mark (the answer, the scripts, \
             the game's frame after the step) and the smaller stages; the first stage has the \
             game's frame before the step in it",
            tick - inside
        );
        stages.clear();
    };
    #[cfg(not(feature = "profile"))]
    let told = |_: &str, _: f64| {};

    println!(
        "the player: {:?}; the mode: {:?}",
        game.player(),
        game.game_master().map(|gm| gm.state())
    );
    let stretch = |game: &mut Game, view: &mut GameView, name: &str, cursor: bool| {
        let mut s = Stretch::default();
        // Ten frames first: what the change of view itself costs is not the view's frame.
        for _ in 0..10 {
            frame(
                game,
                view,
                &device,
                &queue,
                &target,
                &mut Stretch::default(),
            );
        }
        #[cfg(feature = "profile")]
        stages.borrow_mut().clear();
        let mut ticks_ms = Vec::new();
        for i in 0..FRAMES {
            if cursor {
                game.cursor(
                    40.0 + f64::from(i) * 4.0,
                    60.0 + f64::from(i % 7),
                    f64::from(WIDTH),
                    f64::from(HEIGHT),
                );
            }
            let before = s.stages.tick;
            frame(game, view, &device, &queue, &target, &mut s);
            ticks_ms.push(s.stages.tick - before);
        }
        s.tell(name);
        // The tick frame by frame: what comes once a second shows as a few long ones.
        let mut sorted = ticks_ms.clone();
        sorted.sort_by(f64::total_cmp);
        let median = sorted[sorted.len() / 2];
        let long: Vec<String> = ticks_ms
            .iter()
            .enumerate()
            .filter(|(_, ms)| **ms > 2.0 * median)
            .map(|(i, ms)| format!("frame {i}: {ms:.1}"))
            .collect();
        println!(
            "  the tick frame by frame: median {median:.3} ms, longest {:.3} ms, the sum over \
             the median {:.1} ms of {:.1} ms; over twice the median: {}",
            sorted[sorted.len() - 1],
            ticks_ms
                .iter()
                .map(|ms| (ms - median).max(0.0))
                .sum::<f64>(),
            ticks_ms.iter().sum::<f64>(),
            long.join(", ")
        );
        told(name, s.stages.tick);
    };
    stretch(&mut game, &mut view, "the player's view", false);
    game.input(Input::F10, true);
    game.input(Input::F10, false);
    assert_eq!(game.game_master().unwrap().state(), State::Camera);
    stretch(
        &mut game,
        &mut view,
        "the game master's camera, where the window looked",
        false,
    );
    game.place_free_camera(DVec3::new(80.0, 70.0, 150.0), DVec3::new(80.0, 0.0, 75.0));
    stretch(
        &mut game,
        &mut view,
        "the game master's camera over the soldiers",
        false,
    );
    stretch(
        &mut game,
        &mut view,
        "the game master's camera over the soldiers, the cursor moving",
        true,
    );
    game.input(Input::F10, true);
    game.input(Input::F10, false);
    println!("the mode: {:?}", game.game_master().map(|gm| gm.state()));
    stretch(&mut game, &mut view, "the player's view again", false);
    #[cfg(feature = "profile")]
    gamecraft_sim::profile::set_hook(None);

    // What the mode asks once a second, each alone, ten times.
    let ask = |name: &str, call: &mut dyn FnMut()| {
        let walks = gamecraft_world::entity_walks();
        let clock = Instant::now();
        for _ in 0..10 {
            call();
        }
        println!(
            "  {name}: {:.3} ms a call, {} walks over the entities",
            clock.elapsed().as_secs_f64() * 100.0,
            (gamecraft_world::entity_walks() - walks) / 10
        );
    };
    println!("== what the mode asks once a second");
    ask("the state hash (the top strip's eight digits)", &mut || {
        std::hint::black_box(game.session().live().map(|sim| sim.state_hash()));
    });
    ask(
        "gm.overview near nowhere (the world panel, the sides)",
        &mut || {
            let _ = std::hint::black_box(game.session_mut().run(
                "gm.overview",
                &json!({"near": [9.0e8, 9.0e8], "radius_m": 1.0}),
            ));
        },
    );
    ask(
        "gm.overview of the characters in view (the badges before 2026-12-25)",
        &mut || {
            let _ = std::hint::black_box(game.session_mut().run(
                "gm.overview",
                &json!({"near": [80.0, 80.0], "radius_m": 120.0}),
            ));
        },
    );
    ask(
        "gm.characters of sixteen (the badges now, a frame's part)",
        &mut || {
            let ids: Vec<u64> = walkers.iter().take(16).copied().collect();
            let _ = std::hint::black_box(
                game.session_mut()
                    .run("gm.characters", &json!({"ids": ids})),
            );
        },
    );
    ask("the texts of the language in use", &mut || {
        std::hint::black_box(game.session().texts());
    });
}
