//! A measurement, not a gate: the window's per-frame path on Spoilbank
//! (`examples/spoilbank/world.gamecraft` with its pack), played as its playthrough plays it, a
//! frame at a time as the window plays it (the game's frame, then the view's
//! [`GameView::advance`]: the scene brought level with the world and posed). Three stretches
//! are measured apart, each with the work its frames did counted by the renderer: the idle
//! world, the excavator's first bucket (digging, and dumping into the dumper) and the laden
//! dumper's drive out of the pit.
//!
//! A stretch's frames run for real until it has built the scene whole
//! [`SCENE_BUILDS_RUN`] times: a whole build of this world is dear (it generates every plant
//! again), and what is to know of it is known after a few. The stretch's other frames are only
//! foretold ([`GameView::foretell`]): the simulation runs, and the renderer says what its sync
//! would build and why, without building; the foretelling is checked against what the real
//! frames built. Two frames of the idle stretch and the first of each other are drawn into a
//! texture too ([`GameView::draw`]), for the time of recording the frame's commands and what
//! it drew (a software adapter's GPU time is not a machine's). Run it in release:
//!
//! `cargo test --release -p gamecraft --test sbframe_bench -- --ignored --nocapture`
//!
//! `GAMECRAFT_BENCH_PROJECT=1` opens the example as its project (the window's `gamecraft
//! examples/spoilbank`), so the project's cache folder is used: the second run then reads the
//! far levels and the plants the first one kept. `spoilbank_opens` measures the first frame
//! alone and, with `GAMECRAFT_BENCH_STILL=<file.png>`, writes a still of the first scene.
//!
//! `GAMECRAFT_BENCH_QUALITY=low|medium|high` picks the quality of the live frames (the
//! default: medium, the window's). Skips with one printed line when no GPU adapter exists (a
//! software one will do).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft::game::{Game, Start};
use gamecraft::profile::{Stages, Work};
use gamecraft::view::GameView;
use gamecraft_render::{Build, BuildTimings, Quality, encode_png, headless_gpu};
use gamecraft_sim::DT;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

/// The size the frames are drawn at: small, as a software adapter draws a frame in seconds
/// (the CPU's work of a frame barely depends on it).
const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// The frames a second the window is asked to keep up with: every frame is a frame's time
/// of the clock ([`DT`] is the simulation's tick, 30 a second).
const FPS: f64 = 60.0;

/// A stretch of the playthrough by its ticks.
struct Stretch {
    name: &'static str,
    from_tick: u64,
    to_tick: u64,
}

/// The stretches of the playthrough measured: the excavator's first bucket, from the moment
/// its arm moves to the moment it has dumped into the dumper, and the laden dumper's drive
/// out of the pit (its first two `ai.drive` legs). The idle world is measured before them,
/// after the playthrough's first 60 ticks: [`IDLE_TICKS`] ticks nobody gives input in.
const STRETCHES: [Stretch; 2] = [
    Stretch {
        name: "digging (the first bucket, dumped into the dumper)",
        from_tick: 66,
        to_tick: 1046,
    },
    Stretch {
        name: "driving (the laden dumper out of the pit)",
        from_tick: 5331,
        to_tick: 6411,
    },
];
const IDLE: &str = "idle (nobody gives input; the rules run)";
const IDLE_TICKS: u64 = 300;

/// The frames the window keeps in `ticks` of the simulation.
fn frames_of(ticks: u64) -> u64 {
    (ticks as f64 * DT * FPS).round() as u64
}

/// How many times a stretch runs a whole build of the scene for real before its frames are
/// only foretold.
const SCENE_BUILDS_RUN: u64 = 2;

fn steps() -> Vec<(String, Value)> {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/spoilbank/playthrough.json");
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap()
}

/// What a frame built, as the renderer's counters say of the frame's work ([`Work`]).
fn built(work: Work) -> Build {
    if work.rebuilds > 0 {
        Build::Scene
    } else if work.ground_rebuilds > 0 {
        Build::Ground
    } else {
        Build::Nothing
    }
}

/// What became of the frames of one stretch.
#[derive(Default)]
struct Measured {
    /// The frames of the stretch, drawn or not, real or foretold.
    frames: u64,
    /// The frames run for real without drawing that built nothing, with their work.
    real: Vec<(Stages, Work)>,
    /// The frames run for real that built: what, their stages and their work.
    builds: Vec<(Build, Stages, Work)>,
    /// Where the time of each whole build the stretch ran went.
    whole: Vec<BuildTimings>,
    /// The frames drawn into the texture.
    drawn: Vec<(Stages, Work, Value)>,
    /// The foretold frames by what they would build.
    foretold: BTreeMap<&'static str, u64>,
    /// The entities whose change made a foretold frame a whole build, with how many frames.
    culprits: BTreeMap<String, u64>,
    /// The real frames whose foretelling and counters agreed, and all the real frames.
    agreed: (u64, u64),
}

impl Measured {
    fn keep(&mut self, stages: Stages, work: Work, stats: Option<Value>, predicted: Build) {
        self.frames += 1;
        let actual = built(work);
        self.agreed = (
            self.agreed.0 + u64::from(predicted == actual),
            self.agreed.1 + 1,
        );
        if actual != Build::Nothing {
            self.builds.push((actual, stages, work));
        }
        if let Some(stats) = stats {
            self.drawn.push((stages, work, stats));
        } else if actual == Build::Nothing {
            self.real.push((stages, work));
        }
    }

    fn tell(&self) {
        let ms = |of: fn(Stages) -> f64| {
            let n = self.real.len().max(1);
            self.real.iter().map(|(s, _)| of(*s)).sum::<f64>() / n as f64
        };
        let work = |of: fn(Work) -> f64| {
            let n = self.real.len().max(1);
            self.real.iter().map(|(_, w)| of(*w)).sum::<f64>() / n as f64
        };
        println!("{} frames", self.frames);
        println!(
            "  {} of them built nothing (run for real): per frame, ms: tick {:.3} | world {:.3} | \
             sync {:.3} | frame {:.3} | pose {:.3}",
            self.real.len(),
            ms(|s| s.tick),
            ms(|s| s.world),
            ms(|s| s.sync),
            ms(|s| s.frame),
            ms(|s| s.pose),
        );
        println!(
            "    their work: ticks {:.2} | scene builds {:.3} | ground redraws {:.3} | chunks \
             {:.3} | triangles uploaded {:.0} | instance lists {:.3} | plants generated {:.2}",
            work(|w| f64::from(w.ticks)),
            work(|w| w.rebuilds as f64),
            work(|w| w.ground_rebuilds as f64),
            work(|w| w.chunks as f64),
            work(|w| w.triangles_uploaded as f64),
            work(|w| w.instance_lists as f64),
            work(|w| w.plants as f64),
        );
        for kind in [Build::Ground, Build::Scene] {
            let of_kind: Vec<&(Build, Stages, Work)> =
                self.builds.iter().filter(|(b, _, _)| *b == kind).collect();
            if of_kind.is_empty() {
                continue;
            }
            let n = of_kind.len();
            let avg = |of: fn(&(Build, Stages, Work)) -> f64| {
                of_kind.iter().map(|kept| of(kept)).sum::<f64>() / n as f64
            };
            println!(
                "  {n} frames built the {} (run for real): each {:.0} ms of sync, of which the \
                 build {:.0} and the plants {:.0}; each uploaded {:.0} triangles in {:.1} chunks, \
                 generated {:.0} plants, gave {:.0} instance lists",
                kind.name(),
                avg(|(_, s, _)| s.sync),
                avg(|(_, s, _)| s.build),
                avg(|(_, s, _)| s.plants),
                avg(|(_, _, w)| w.triangles_uploaded as f64),
                avg(|(_, _, w)| w.chunks as f64),
                avg(|(_, _, w)| w.plants as f64),
                avg(|(_, _, w)| w.instance_lists as f64),
            );
        }
        if !self.whole.is_empty() {
            let t = means(&self.whole);
            println!(
                "  a whole build's time, ms: models {:.0} | plan {:.0} | prepare {:.0} | ground \
                 {:.0} | entities {:.0} | plants {:.0} | far {:.0} | other {:.0}",
                t.models_ms,
                t.plan_ms,
                t.prepare_ms,
                t.ground_ms,
                t.entities_ms,
                t.plants_ms,
                t.far_ms,
                t.other_ms,
            );
        }
        println!(
            "  the real frames' foretelling agreed with their counters {} of {} times",
            self.agreed.0, self.agreed.1
        );
        let foretold: u64 = self.foretold.values().sum();
        if foretold > 0 {
            let by = |kind: Build| self.foretold.get(kind.name()).copied().unwrap_or(0);
            let per_s = foretold as f64 / (2.0 * FPS);
            println!(
                "  {foretold} frames foretold (not run): nothing {} | ground {} | scene {}: the \
                 scene whole {:.1} times a second of play",
                by(Build::Nothing),
                by(Build::Ground),
                by(Build::Scene),
                by(Build::Scene) as f64 / per_s,
            );
            let mut culprits: Vec<(&String, &u64)> = self.culprits.iter().collect();
            culprits.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
            let said: Vec<String> = culprits
                .iter()
                .take(12)
                .map(|(name, times)| format!("{name} {times}"))
                .collect();
            println!("  the scene for: {}", said.join(", "));
        }
        let d = self.drawn.len();
        if d > 0 {
            let davg = |of: fn(Stages) -> f64| {
                self.drawn.iter().map(|(s, _, _)| of(*s)).sum::<f64>() / d as f64
            };
            let count = |of: fn(Work) -> f64| {
                self.drawn.iter().map(|(_, w, _)| of(*w)).sum::<f64>() / d as f64
            };
            println!("  {d} frames drawn at {WIDTH}x{HEIGHT}");
            println!(
                "    each, ms: tick {:.3} | world {:.3} | sync {:.3} | frame {:.3} | pose {:.3} | \
                 encode {:.3}",
                davg(|s| s.tick),
                davg(|s| s.world),
                davg(|s| s.sync),
                davg(|s| s.frame),
                davg(|s| s.pose),
                davg(|s| s.encode),
            );
            println!(
                "    the frame drew: instances {:.0} | triangles, every pass {:.0} | shadow draws \
                 {:.0} | calls {:.0} | instance lists {:.2}",
                count(|w| w.instances as f64),
                count(|w| w.triangles as f64),
                count(|w| w.shadow_draws as f64),
                count(|w| w.calls as f64),
                count(|w| w.instance_lists as f64),
            );
            if let Some((_, _, stats)) = self.drawn.last() {
                let passes: Vec<String> = stats["passes"]
                    .as_array()
                    .map(|list| {
                        list.iter()
                            .map(|p| {
                                format!("{}: {} draws, {} calls", p["pass"], p["draws"], p["calls"])
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                println!("    the last one's passes: {}", passes.join("; "));
            }
        }
    }
}

/// The means of whole builds' parts.
fn means(times: &[BuildTimings]) -> BuildTimings {
    let n = (times.len().max(1)) as f64;
    let mean = |of: fn(BuildTimings) -> f64| times.iter().map(|t| of(*t)).sum::<f64>() / n;
    BuildTimings {
        models_ms: mean(|t| t.models_ms),
        plan_ms: mean(|t| t.plan_ms),
        prepare_ms: mean(|t| t.prepare_ms),
        ground_ms: mean(|t| t.ground_ms),
        entities_ms: mean(|t| t.entities_ms),
        plants_ms: mean(|t| t.plants_ms),
        far_ms: mean(|t| t.far_ms),
        other_ms: mean(|t| t.other_ms),
    }
}

/// One frame of the window run for real: what its sync would build is foretold first, then
/// the game's frame, then the view's (drawn into `target` when `draw`). What the frame built
/// is said with its counters ([`Work`]), with its stages, its statistics when it drew, and
/// how many ticks it ran; the foretelling comes first, with the entities that made it.
fn real(
    game: &mut Game,
    view: &mut GameView,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    target: &wgpu::TextureView,
    draw: bool,
    frame_s: f64,
) -> (
    Build,
    Vec<gamecraft_world::EntityId>,
    Stages,
    Work,
    Option<Value>,
    u32,
) {
    let started = Instant::now();
    let tick_clock = Instant::now();
    let ticks = game.frame(frame_s);
    let tick_ms = tick_clock.elapsed().as_secs_f64() * 1e3;
    // After the frame's own ticks, as the sync that follows sees the world: the foretelling
    // and the sync look over the same change.
    let (predicted, culprits) = view.foretell(game);
    view.provide_assets(game.take_assets());
    view.provide_models_ahead(game.take_models_ahead());
    view.ticked(ticks, tick_ms);
    let problems = if draw {
        let mut encoder = device.create_command_encoder(&Default::default());
        let problems = view.draw(game, target, &mut encoder).unwrap();
        queue.submit([encoder.finish()]);
        problems
    } else {
        view.advance(game).unwrap()
    };
    assert!(problems.is_empty(), "{problems:?}");
    view.frame_over(0.0, started.elapsed().as_secs_f64() * 1e3);
    (
        predicted,
        culprits,
        view.profile().last(),
        view.profile().last_work(),
        draw.then(|| view.stats()),
        ticks,
    )
}

/// The playthrough run a frame at a time, as the window plays it: the simulation ticks by the
/// frames' clock, the playthrough's other steps are sent when its clock comes to them and a
/// `sim.step` waits for its ticks.
struct Run {
    game: Game,
    view: GameView,
    device: wgpu::Device,
    queue: wgpu::Queue,
    texture: wgpu::Texture,
    target: wgpu::TextureView,
    frame_s: f64,
    steps: Vec<(String, Value)>,
    /// The playthrough's step the clock stands at, and the tick a reached `sim.step` waits
    /// for (`None` when the step before it was not a `sim.step`).
    k: usize,
    waiting: Option<u64>,
    /// The playthrough's tick.
    tick: u64,
    frames: u64,
    /// The frames in a row that ticked nothing (a stall guard).
    idle_frames: u64,
    idled: bool,
    scene_builds: [u64; 3],
    measured: Vec<Measured>,
}

impl Run {
    /// The stretch of the playthrough the tick is in: an index into `STRETCHES`.
    fn stretch(tick: u64) -> Option<usize> {
        STRETCHES
            .iter()
            .position(|s| tick >= s.from_tick && tick < s.to_tick)
    }

    /// Sends the playthrough's steps its clock has come to.
    fn send(&mut self) {
        while let Some((command, params)) = self.steps.get(self.k) {
            if command == "sim.step" {
                let ticks = params["ticks"].as_u64().unwrap_or(0);
                if self.waiting.is_none() {
                    // The step is reached: its ticks run from here.
                    self.waiting = Some(self.tick.saturating_add(ticks));
                }
                if self.tick < self.waiting.unwrap_or(0) {
                    break;
                }
                self.waiting = None;
                self.k += 1;
                continue;
            }
            let reply = self
                .game
                .control(
                    &json!({
                        "id": 1, "method": "engine.execute",
                        "params": {"command": command, "params": params}
                    })
                    .to_string(),
                )
                .unwrap_or_else(|| "no reply".to_string());
            let reply: Value = serde_json::from_str(&reply).unwrap_or(Value::Null);
            assert_eq!(reply["ok"], json!(true), "{command} {params}: {reply}");
            self.k += 1;
        }
    }

    /// The names of the entities that made a foretelling a whole build.
    fn names(&self, culprits: &[gamecraft_world::EntityId]) -> Vec<String> {
        let world = self.game.display_world();
        culprits
            .iter()
            .map(|id| {
                world
                    .entity(*id)
                    .map_or_else(|| format!("entity {}", id.0), |e| e.name.clone())
            })
            .collect()
    }

    /// One frame of the window. `at` is the stretch it is kept in: a frame of a stretch runs
    /// for real until the stretch built the scene whole [`SCENE_BUILDS_RUN`] times (a drawn
    /// frame always runs for real); a frame outside the stretches only runs and is foretold,
    /// as the scene is not brought level with the world there at all. Whether the clock went
    /// on: false when the simulation stopped ticking (a world's rule that ends the play).
    fn frame(&mut self, at: Option<usize>, draw: bool) -> bool {
        let frame = self.frames;
        let tick = self.tick;
        let ticks = match at {
            None => {
                let ticks = self.game.frame(self.frame_s);
                let (build, culprits) = self.view.foretell(&self.game);
                if build != Build::Nothing && frame.is_multiple_of(200) {
                    eprintln!(
                        "  frame {frame} (tick {tick}, outside the stretches) would build {}: {}",
                        build.name(),
                        self.names(&culprits).join(", ")
                    );
                }
                ticks
            }
            Some(i) => self.kept_frame(i, draw, frame, tick),
        };
        self.tick += u64::from(ticks);
        self.frames += 1;
        if ticks == 0 {
            self.idle_frames += 1;
        } else {
            self.idle_frames = 0;
        }
        // A simulation that stops ticking (a world's rule that ends the play) would run
        // frames for ever: the playthrough ends there.
        const STALLED: u64 = 3000;
        if self.idle_frames >= STALLED {
            println!(
                "  the simulation stopped ticking at playthrough tick {tick} (step {} of {}, \
                 waiting for tick {}): the playthrough ends there",
                self.k,
                self.steps.len(),
                self.waiting.unwrap_or(0),
            );
            return false;
        }
        if self.frames.is_multiple_of(2000) {
            eprintln!(
                "  .. frame {frame}, playthrough tick {tick}, step {} of {}",
                self.k,
                self.steps.len()
            );
        }
        true
    }

    /// One frame kept in the stretch `i` ([`Self::frame`]).
    fn kept_frame(&mut self, i: usize, draw: bool, frame: u64, tick: u64) -> u32 {
        let real_frame = draw || self.scene_builds[i] < SCENE_BUILDS_RUN;
        if !real_frame {
            // Only foretold: the simulation runs, the scene is not brought level with it.
            let ticks = self.game.frame(self.frame_s);
            let (build, culprits) = self.view.foretell(&self.game);
            *self.measured[i].foretold.entry(build.name()).or_insert(0) += 1;
            self.measured[i].frames += 1;
            let names = self.names(&culprits);
            for name in names {
                *self.measured[i].culprits.entry(name).or_insert(0) += 1;
            }
            return ticks;
        }
        let (predicted, _, stages, work, stats, ticks) = real(
            &mut self.game,
            &mut self.view,
            &self.device,
            &self.queue,
            &self.target,
            draw,
            self.frame_s,
        );
        if built(work) == Build::Scene {
            self.scene_builds[i] += 1;
            self.measured[i].whole.push(self.view.last_build_timings());
        }
        self.measured[i].keep(stages, work, stats, predicted);
        if built(work) != Build::Nothing || draw {
            eprintln!(
                "  frame {frame} (tick {tick}, stretch {i}, drawn {draw}): built {}, sync {:.1} \
                 ms (build {:.1}, plants {:.1}), frame {:.1}, pose {:.1}",
                built(work).name(),
                stages.sync,
                stages.build,
                stages.plants,
                stages.frame,
                stages.pose,
            );
        }
        ticks
    }

    /// The idle stretch: [`IDLE_TICKS`] ticks with the playthrough's clock standing.
    fn idle(&mut self) {
        let frames = frames_of(IDLE_TICKS);
        for f in 0..frames {
            // Halfway and the last frame are drawn.
            self.frame(Some(0), f == frames / 2 || f + 1 == frames);
        }
    }

    /// The first frame, which builds the scene: said apart, not measured with the stretches.
    fn first(&mut self) {
        self.send();
        let (_, _, first, work, _, _) = real(
            &mut self.game,
            &mut self.view,
            &self.device,
            &self.queue,
            &self.target,
            false,
            self.frame_s,
        );
        println!(
            "the first frame: tick {:.1} ms, world {:.1}, sync {:.1} (build {:.1}, plants \
             {:.1}), frame {:.1}, pose {:.1}; scene builds {}, chunks {}, triangles uploaded \
             {}, plants generated {}",
            first.tick,
            first.world,
            first.sync,
            first.build,
            first.plants,
            first.frame,
            first.pose,
            work.rebuilds,
            work.chunks,
            work.triangles_uploaded,
            work.plants,
        );
        let t = self.view.last_build_timings();
        println!(
            "  its build's time, ms: models {:.0} | plan {:.0} | prepare {:.0} | ground {:.0} | \
             entities {:.0} | plants {:.0} | far {:.0} | other {:.0}",
            t.models_ms,
            t.plan_ms,
            t.prepare_ms,
            t.ground_ms,
            t.entities_ms,
            t.plants_ms,
            t.far_ms,
            t.other_ms,
        );
        let (middle, farthest, kept) = self.view.plants_made();
        println!(
            "  its plants: {middle} generated at the middle level, {farthest} at the \
             farthest; {}; {}",
            kept.line(),
            self.view.far_level_cache_stats().line(),
        );
    }

    /// Plays the playthrough to its end.
    fn play(&mut self) {
        self.first();
        while self.k < self.steps.len() || self.waiting.is_some() {
            self.send();
            // The idle stretch, once the playthrough's clock stands at tick 60.
            if !self.idled && self.tick >= 60 {
                self.idle();
                self.idled = true;
                continue;
            }
            let at = Self::stretch(self.tick);
            // The first frame of a stretch of the playthrough is drawn.
            let draw = at.is_some_and(|i| {
                self.tick == STRETCHES[i].from_tick && self.measured[i + 1].drawn.is_empty()
            });
            if !self.frame(at.map(|i| i + 1), draw) {
                break;
            }
        }
    }
}

/// Spoilbank opened as the window opens it, before its first frame; `None` (said in one
/// line) when no GPU adapter exists.
fn opened() -> Option<Run> {
    let (device, queue) = match headless_gpu() {
        Ok(gpu) => gpu,
        Err(e) => {
            println!("skipping the Spoilbank frame bench: {e}");
            return None;
        }
    };
    let quality = match std::env::var("GAMECRAFT_BENCH_QUALITY") {
        Ok(name) => {
            Quality::parse(&name).unwrap_or_else(|e| panic!("GAMECRAFT_BENCH_QUALITY: {e}"))
        }
        Err(_) => Quality::default(),
    };
    println!("the quality of the frames: {quality:?}");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let world: PathBuf = root.join("examples/spoilbank/world.gamecraft");
    let started = Instant::now();
    let start = Start {
        menu: false,
        ..Start::default()
    };
    // As a project (`gamecraft examples/spoilbank`) the window has the project's cache
    // folder, where the far levels and the plants are kept from one open to the next.
    let mut game = if std::env::var("GAMECRAFT_BENCH_PROJECT").as_deref() == Ok("1") {
        Game::from_project(&root.join("examples/spoilbank"), &start)
    } else {
        Game::from_world_file(&world, None, &start)
    }
    .unwrap();
    println!(
        "Spoilbank opened in {:.0} ms: {}",
        started.elapsed().as_secs_f64() * 1e3,
        game.open_line()
    );
    let mut view = GameView::new(
        device.clone(),
        queue.clone(),
        quality,
        None,
        (WIDTH, HEIGHT),
    );
    view.provide_assets(game.take_assets());
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("sbframe bench target"),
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
    Some(Run {
        game,
        view,
        texture,
        target,
        device,
        queue,
        frame_s: 1.0 / FPS,
        steps: steps(),
        k: 0,
        waiting: None,
        tick: 0,
        frames: 0,
        idle_frames: 0,
        idled: false,
        scene_builds: [0; 3],
        measured: [IDLE, STRETCHES[0].name, STRETCHES[1].name]
            .iter()
            .map(|_| Measured::default())
            .collect(),
    })
}

/// The first frame alone: what opening Spoilbank costs before anything is seen (the scene's
/// first build, with where its time went and how many plants it generated).
///
/// `cargo test --release -p gamecraft --test sbframe_bench spoilbank_opens -- --ignored
/// --nocapture`
#[test]
#[ignore = "a measurement: run it in release with --ignored --nocapture"]
fn spoilbank_opens() {
    let Some(mut run) = opened() else {
        return;
    };
    let started = Instant::now();
    run.first();
    println!(
        "the first frame took {:.1} s of wall time",
        started.elapsed().as_secs_f64()
    );
    // The scene as it was built, drawn once: a still to compare two builds of the engine by
    // (`GAMECRAFT_BENCH_STILL` names the PNG to write).
    let Ok(path) = std::env::var("GAMECRAFT_BENCH_STILL") else {
        return;
    };
    let mut encoder = run.device.create_command_encoder(&Default::default());
    let problems = run
        .view
        .draw(&mut run.game, &run.target, &mut encoder)
        .unwrap();
    run.queue.submit([encoder.finish()]);
    assert!(problems.is_empty(), "{problems:?}");
    let rgba = read_back(&run.device, &run.queue, &run.texture);
    std::fs::write(&path, encode_png(&rgba, WIDTH, HEIGHT).unwrap()).unwrap();
    println!("the still of the first scene: {path}");
}

/// The pixels of `texture` ([`WIDTH`] x [`HEIGHT`], RGBA8), rows top to bottom.
fn read_back(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture) -> Vec<u8> {
    let row = WIDTH * 4;
    assert_eq!(row % wgpu::COPY_BYTES_PER_ROW_ALIGNMENT, 0);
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

#[test]
#[ignore = "a measurement: run it in release with --ignored --nocapture"]
fn spoilbank_frames_idle_digging_and_driving() {
    let Some(mut run) = opened() else {
        return;
    };
    let started = Instant::now();
    run.play();
    println!(
        "the playthrough ran {:.1} s of wall time for {} ticks, {} frames",
        started.elapsed().as_secs_f64(),
        run.tick - IDLE_TICKS,
        run.frames,
    );
    let names = [IDLE, STRETCHES[0].name, STRETCHES[1].name];
    for (name, m) in names.iter().zip(&run.measured) {
        println!();
        println!("== {name}");
        m.tell();
    }
    for line in run.game.take_notices() {
        println!("told: {line}");
    }
}
