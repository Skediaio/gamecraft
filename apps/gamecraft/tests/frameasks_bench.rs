//! A measurement, not a gate: what a window's frame asks of the game and its host although
//! nothing changed, on a project with its own HUD, menus and prefabs and 14 000 entities.
//! Sixty frames of play with nobody at the keys, then sixty in which the HUD shows a number
//! that changes with every frame. The frame's stages are the window's own
//! (`gamecraft::profile::Stages`); the asks are then timed one by one, each sixty times,
//! with the walks over the entities and the prefabs read that each of them cost. Run it in
//! release:
//!
//! `cargo test --release -p gamecraft --test frameasks_bench -- --ignored --nocapture`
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

use gamecraft::game::{Game, Start};
use gamecraft::profile::Stages;
use gamecraft::view::GameView;
use gamecraft_render::{Quality, headless_gpu};
use serde_json::json;
use std::path::Path;
use std::time::Instant;

const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const FPS: f64 = 60.0;
/// Frames of a stretch.
const FRAMES: u32 = 60;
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

/// One ask, `FRAMES` times: its time a call and the work it did.
fn ask<T>(name: &str, whole_ms: f64, mut call: impl FnMut() -> T) {
    let (walks, prefabs) = work();
    let clock = Instant::now();
    for _ in 0..FRAMES {
        std::hint::black_box(call());
    }
    let ms = clock.elapsed().as_secs_f64() * 1e3 / f64::from(FRAMES);
    let (walks_after, prefabs_after) = work();
    println!(
        "  {name}: {ms:.4} ms, {:.2} % of the frame; a call: {} walks, {} prefabs read",
        100.0 * ms / whole_ms.max(f64::MIN_POSITIVE),
        (walks_after - walks) / u64::from(FRAMES),
        (prefabs_after - prefabs) / u64::from(FRAMES),
    );
}

/// The mannequin (`examples/characters/mannequin.glb`): a soldier's body.
const BODY: &[u8] = include_bytes!("../../../examples/characters/mannequin.glb");
const BODY_ASSET: &str = "characters/mannequin.glb";

/// The town alone: nothing moves and nobody is armed.
#[test]
#[ignore = "a measurement: run it in release with --ignored --nocapture"]
fn what_a_frame_asks_on_14k_entities() {
    measure(0);
}

/// The town with sixty soldiers in it, each a character in the mannequin with a launcher,
/// half of them walking: what a game with units looks like, which an idle town is not.
#[test]
#[ignore = "a measurement: run it in release with --ignored --nocapture"]
fn what_a_frame_asks_with_sixty_soldiers() {
    measure(60);
}

/// The frames and the asks, on the project filled to [`ENTITIES`] entities, `soldiers` of
/// them armed characters of whom every second one walks.
fn measure(soldiers: usize) {
    let (device, queue) = match headless_gpu() {
        Ok(gpu) => gpu,
        Err(e) => {
            println!("skipping the frame asks bench: {e}");
            return;
        }
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let start = Start {
        menu: false,
        ..Start::default()
    };
    let mut game = Game::from_project(&root.join("examples/spoilbank"), &start).unwrap();
    // The working day: the HUD shows the cash.
    game.session_mut()
        .run("var.set", &json!({"name": "phase", "value": 1}))
        .unwrap();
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
        "{soldiers} soldiers, {} of them walking; the project with {} entities, {} prefabs, \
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
        label: Some("frame asks bench target"),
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
    let mut idle = Stretch::default();
    for _ in 0..FRAMES {
        frame(&mut game, &mut view, &device, &queue, &target, &mut idle);
    }
    #[cfg(feature = "profile")]
    gamecraft_sim::profile::set_hook(None);
    idle.tell("nobody at the keys");
    // For a comparison of two builds in one job: only this stretch, so many times, each when
    // it is this build's turn. The turn is a file the two processes pass between them, so
    // that their rounds alternate on the same machine in the same minutes.
    let rounds = std::env::var("FRAMEASKS_IDLE_ROUNDS")
        .ok()
        .and_then(|rounds| rounds.parse::<u32>().ok());
    if let Some(rounds) = rounds {
        let baton = std::env::var("FRAMEASKS_BATON").ok();
        let me = std::env::var("FRAMEASKS_TURN").unwrap_or_default();
        let next = std::env::var("FRAMEASKS_NEXT").unwrap_or_default();
        for _ in 0..rounds {
            if let Some(baton) = &baton {
                let waited = Instant::now();
                while waited.elapsed().as_secs() < 3600
                    && std::fs::read_to_string(baton)
                        .ok()
                        .is_none_or(|turn| turn.trim() != me)
                {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
            let mut round = Stretch::default();
            for _ in 0..FRAMES {
                frame(&mut game, &mut view, &device, &queue, &target, &mut round);
            }
            round.tell("a round with nobody at the keys");
            let clock = Instant::now();
            for _ in 0..FRAMES {
                let _ = game.hud_frame();
            }
            println!(
                "== the HUD's frame in that round: {:.4} ms a call",
                clock.elapsed().as_secs_f64() * 1e3 / f64::from(FRAMES)
            );
            if let Some(baton) = &baton {
                let _ = std::fs::write(baton, &next);
            }
        }
        return;
    }
    #[cfg(feature = "profile")]
    {
        let stages = stages.borrow();
        let tick = idle.stages.tick / f64::from(FRAMES);
        let mut sorted: Vec<_> = stages.iter().collect();
        sorted.sort_by(|a, b| b.1.total_cmp(a.1));
        let mut inside = 0.0;
        println!("  the tick of {tick:.3} ms a frame, by the simulation's stages:");
        for (stage, took) in sorted {
            let ms = took / f64::from(FRAMES);
            inside += ms;
            println!(
                "    {ms:>8.4} ms  {:5.1} % of the tick  {stage}",
                100.0 * ms / tick.max(f64::MIN_POSITIVE)
            );
        }
        println!(
            "    {:>8.4} ms  {:5.1} % of the tick  after the tick's last mark (the command's \
             answer, the scripts and triggers, the journal, the game's frame after the step); \
             the first stage has the game's frame before the step in it",
            tick - inside,
            100.0 * (tick - inside) / tick.max(f64::MIN_POSITIVE)
        );
    }

    let mut counting = Stretch::default();
    for i in 0..FRAMES {
        game.session_mut()
            .run("var.set", &json!({"name": "cash", "value": 100 + i}))
            .unwrap();
        frame(
            &mut game,
            &mut view,
            &device,
            &queue,
            &target,
            &mut counting,
        );
    }
    counting.tell(
        "the HUD shows a number that changes every frame (a var.set a frame, in the tick's share)",
    );

    // The asks one by one, on the world as it stands after the frames: nothing changes
    // between two calls of one.
    let whole = idle.whole_ms / f64::from(FRAMES);
    println!("== the asks, each {FRAMES} times in a row, against the idle frame of {whole:.3} ms");
    ask(
        "Game::poll_assets (Host::wanted_assets and the reader)",
        whole,
        || game.poll_assets().len(),
    );
    ask("Session::hud_images", whole, || {
        game.session().hud_images().len()
    });
    ask("Session::loading_images", whole, || {
        game.session().loading_images().len()
    });
    ask("Session::menu_images", whole, || {
        game.session().menu_images().len()
    });
    ask("Session::ui_images", whole, || {
        game.session().ui_images().len()
    });
    ask("Game::display_world", whole, || {
        game.display_world().name.len()
    });
    ask("Game::hud_frame", whole, || game.hud_frame().is_some());
    let who = game.player();
    let view_kind = if game.first_person_view() {
        gamecraft_project::hud::ViewKind::First
    } else {
        gamecraft_project::hud::ViewKind::Third
    };
    ask("  of it, Session::hud_shown", whole, || {
        game.session().hud_shown(None, who, view_kind).is_ok()
    });
    ask("  of it, Session::hud_key_actions", whole, || {
        game.session().hud_key_actions().len()
    });
    ask("  of it, Session::hud_current_id", whole, || {
        game.session().hud_current_id().len()
    });
    let parsed = gamecraft_project::hud::profiles_parsed();
    let shown = game.hud_frame().is_some();
    println!(
        "  Game::hud_frame ({shown}) reads {} profile texts a call",
        gamecraft_project::hud::profiles_parsed() - parsed
    );
    if let Some(who) = who {
        ask(
            "  of it, hud_cmds::bindings (the character's state)",
            whole,
            || gamecraft_engine::hud_cmds::bindings(game.session(), who).len(),
        );
    }
    ask("Game::reloads", whole, || game.reloads().len());
    ask("Game::plays", whole, || game.plays().len());
    ask("Game::held_view_frame", whole, || {
        game.held_view_frame(WIDTH, HEIGHT).is_some()
    });
    ask("Game::map_frame", whole, || {
        game.map_frame(WIDTH, HEIGHT, &mut |_| None).is_some()
    });
    ask("Game::menu_frame", whole, || {
        game.menu_frame(WIDTH, HEIGHT).is_some()
    });
    ask("Game::inventory_frame", whole, || {
        game.inventory_frame(WIDTH, HEIGHT).is_some()
    });
    ask("Game::gm_panels", whole, || {
        game.gm_panels(WIDTH, HEIGHT).is_some()
    });
    ask("Game::effects", whole, || game.effects().tracers.len());
    ask("Game::bodies", whole, || game.bodies().len());
    ask("Game::parts", whole, || game.parts().held.len());
    ask("Game::lamps", whole, || game.lamps().0.len());
    ask("Game::particle_runs", whole, || {
        game.particle_runs().0.len()
    });
    ask("Game::title", whole, || game.title().len());
    ask("Game::follows", whole, || game.follows());
    ask("Game::hud_text", whole, || game.hud_text().len());
    ask("Game::camera", whole, || {
        game.camera(f64::from(WIDTH) / f64::from(HEIGHT)).position
    });
    ask("Game::frame of no time (no tick)", whole, || {
        game.frame(0.0)
    });
    ask("Game::frame of a sixtieth (its ticks)", whole, || {
        game.frame(1.0 / FPS)
    });
    for line in game.take_notices() {
        println!("told: {line}");
    }
}
