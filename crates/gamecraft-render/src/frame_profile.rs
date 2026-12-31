//! What a host's frames cost, stage by stage: kept by a window's view of the frames it
//! draws and by a host without a window of the pictures it draws (`view.render`), answered
//! by `view.stats`, and said in the window's title while the frame line is on (F3). Both
//! hosts keep the same profile, so a name means the same in either; what a host does not
//! have is left out of its answer and named there ([`FrameProfile::picture_summary`]). The timers say
//! where the time of a frame goes and the counters how much work it did (AGENTS.md rule 18:
//! count the work, never guess): a window that is slow is asked first, not guessed at
//! (2026-12-22, Spoilbank's window on a fast machine).
//!
//! A frame has stages, each timed in milliseconds by the code that runs it. From its first
//! stage to its last is the whole frame, which the window measures itself. The last
//! [`FRAMES`] frames are kept; the averages and the maxima are taken over them.

use crate::WorldRenderer;
use serde_json::{Value, json};
use web_time::Instant;

/// The frames the averages are taken over: the last ones drawn.
pub const FRAMES: usize = 240;

/// The name of the shadow passes in the renderer's statistics
/// ([`WorldRenderer::frame_pass_draws`]).
pub const SHADOW_PASS: &str = "shadow";

/// The stages of one frame of the window, in milliseconds, in the order they run. The whole
/// frame is a little more than their sum (what runs between them). A stage that did not run
/// is 0: the wait and the present of a frame drawn into a texture, the encode of a frame run
/// without drawing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stages {
    /// The game's frame: the ticks the simulation ran and the game's own work between them
    /// (the window's `Game::frame`).
    pub tick: f64,
    /// The world as shown, made for the renderer (the window's `Game::display_world`) and
    /// what the frame hands the renderer before the sync (the wheels, the ruts, the water,
    /// the lamps, the echoes).
    pub world: f64,
    /// The scene brought level with the world: looked over, and built again where something
    /// drawn changed. [`Self::build`] is the part of it that built.
    pub sync: f64,
    /// The part of the sync that built: the scene whole, or the chunks and the items a change
    /// of the moved ground touched. 0 in a frame that built nothing.
    pub build: f64,
    /// The part of the build that drew the plants: a part of [`Self::build`], not of the
    /// whole frame's sum. The plants generated (a whole build after a change of what stands
    /// generates them all again) and their meshes uploaded.
    pub plants: f64,
    /// The rest of what the frame asks of the game: the effects, the bodies, the held item,
    /// the HUD, the inventory screen, the menus, the game master's panels, the map.
    pub frame: f64,
    /// The scene posed for the view: the camera and the shadows' cascades, the characters'
    /// skins and poses, the far cells, the wheels, the decals.
    pub pose: f64,
    /// The frame's commands recorded: the renderer's passes (what it sorts, culls and uploads
    /// among them), the picture copied to the target, the sprites over it. The GPU's own
    /// time is not in it.
    pub encode: f64,
    /// The wait for the surface to give a frame to draw into: how long the frames ahead of
    /// this one took, the vsync among them. 0 without a surface.
    pub wait: f64,
    /// The commands given to the GPU and the frame handed to the surface. 0 without a surface.
    pub present: f64,
    /// A picture drawn and read back ([`WorldRenderer::render_view_over`]): its commands
    /// recorded, the GPU's work on them and the read of its pixels, which the host waits
    /// for. Only a picture has it: a window's frame records its commands ([`Self::encode`])
    /// and does not wait, so it is 0 there and not in a window's answer.
    pub draw: f64,
}

impl Stages {
    /// As JSON: each stage by its name, in milliseconds.
    pub fn to_json(self) -> Value {
        let Self {
            tick,
            world,
            sync,
            build,
            plants,
            frame,
            pose,
            encode,
            wait,
            present,
            draw: _,
        } = self;
        json!({
            "tick": tick,
            "world": world,
            "sync": sync,
            "build": build,
            "plants": plants,
            "frame": frame,
            "pose": pose,
            "encode": encode,
            "wait": wait,
            "present": present,
        })
    }
}

/// The renderer's counters as they stand since it was made: a frame's work is what they grew
/// by in it ([`Work`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    /// The scene built whole ([`WorldRenderer::rebuild_count`]).
    pub rebuilds: u64,
    /// The chunks and items a change of the moved ground touched, built where they stand
    /// ([`WorldRenderer::ground_rebuild_count`]).
    pub ground_rebuilds: u64,
    /// Terrain chunks uploaded
    /// ([`WorldRenderer::terrain_chunk_uploads`]).
    pub chunks: u64,
    /// Triangles the scene's builds uploaded
    /// ([`WorldRenderer::scene_triangles_uploaded`]).
    pub triangles_uploaded: u64,
    /// Instance lists given whole ([`WorldRenderer::instance_lists`]): each
    /// a scene change to the renderer, which makes the bounds of everything again and draws
    /// every shadow map again for the frame after.
    pub instance_lists: u64,
    /// Plants generated since the renderer was made
    /// ([`WorldRenderer::plants_generated`]).
    pub plants_generated: u64,
    /// Quads of the map screen worked out ([`crate::MapCounts::quads_built`]).
    pub map_quads_built: u64,
    /// Bytes of maps' sheets uploaded ([`crate::MapCounts::sheet_bytes`]).
    pub sheet_bytes: u64,
    /// Tiles of the water on the ground made ([`WorldRenderer::runoff_tiles_made`]).
    pub water_tiles: u64,
    /// Heights of the terrain and of the roads asked to make them
    /// ([`WorldRenderer::runoff_heights_asked`]).
    pub water_heights: u64,
    /// Triangles of them uploaded ([`WorldRenderer::runoff_triangles_uploaded`]).
    pub water_triangles: u64,
}

impl Totals {
    /// The counters of `renderer` as they stand.
    pub fn of(renderer: &WorldRenderer) -> Totals {
        let map = renderer.map_counts();
        let heights = renderer.runoff_heights_asked();
        Totals {
            rebuilds: renderer.rebuild_count(),
            ground_rebuilds: renderer.ground_rebuild_count(),
            chunks: renderer.terrain_chunk_uploads(),
            triangles_uploaded: renderer.scene_triangles_uploaded(),
            instance_lists: renderer.instance_lists(),
            plants_generated: renderer.plants_generated(),
            map_quads_built: map.quads_built,
            sheet_bytes: map.sheet_bytes,
            water_tiles: renderer.runoff_tiles_made(),
            water_heights: heights.terrain.saturating_add(heights.roads),
            water_triangles: renderer.runoff_triangles_uploaded(),
        }
    }

    /// As JSON: each counter by its name.
    pub fn to_json(self) -> Value {
        json!({
            "rebuilds": self.rebuilds,
            "ground_rebuilds": self.ground_rebuilds,
            "chunks_uploaded": self.chunks,
            "triangles_uploaded": self.triangles_uploaded,
            "instance_lists": self.instance_lists,
            "plants_generated": self.plants_generated,
            "map_quads_built": self.map_quads_built,
            "sheet_bytes": self.sheet_bytes,
            "water_tiles": self.water_tiles,
            "water_heights": self.water_heights,
            "water_triangles": self.water_triangles,
        })
    }
}

/// What one frame drew, as the renderer counted it in that frame (not since it was made).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drawn {
    /// Instances the view drew, after the levels and the culling.
    pub instances: u64,
    /// Triangles submitted in every pass.
    pub triangles: u64,
    /// Draw calls of the shadow passes: every cascade drawn again when a scene change dropped
    /// their caches, the stale ones otherwise.
    pub shadow_draws: u64,
    /// Calls issued in every pass.
    pub calls: u64,
    /// Quads of the map screen in the frame; 0 while it is closed.
    pub map_quads: u64,
    /// Tiles of the water on the ground that waited to be made again after the frame.
    pub water_waiting: u64,
    /// Particles alive in the frame.
    pub particles: u64,
}

impl Drawn {
    /// What `renderer` drew in its last frame or picture of `instances` instances and
    /// `triangles` triangles.
    pub fn of(renderer: &WorldRenderer, instances: u64, triangles: u64) -> Drawn {
        Drawn {
            instances,
            triangles,
            shadow_draws: pass_draws(renderer, SHADOW_PASS),
            calls: calls(renderer),
            map_quads: renderer.map_counts().quads_drawn,
            water_waiting: renderer.runoff_tiles_waiting() as u64,
            particles: renderer.particles_alive() as u64,
        }
    }
}

/// The draw calls of the passes named `pass` in the frame or picture `renderer` drew last.
pub fn pass_draws(renderer: &WorldRenderer, pass: &str) -> u64 {
    renderer
        .frame_pass_draws()
        .into_iter()
        .find(|(name, _)| *name == pass)
        .map_or(0, |(_, draws)| u64::from(draws))
}

/// The calls issued in every pass of the frame or picture `renderer` drew last.
pub fn calls(renderer: &WorldRenderer) -> u64 {
    u64::from(
        renderer
            .frame_pass_calls()
            .iter()
            .map(|(_, calls)| calls)
            .sum::<u32>(),
    )
}

/// How many images of the map's sheet are on the GPU and on their way there, as `view.stats`
/// answers it: `{there, coming}`.
pub fn sheet_images(renderer: &WorldRenderer) -> Value {
    let (there, coming) = renderer.map_images();
    json!({"there": there, "coming": coming})
}

/// The passes of the frame or picture `renderer` drew last, as `view.stats` answers them:
/// `[{pass, calls, draws}]` by pass group.
pub fn passes(renderer: &WorldRenderer) -> Value {
    Value::Array(
        renderer
            .frame_pass_calls()
            .into_iter()
            .map(|(pass, calls)| {
                json!({
                    "pass": pass,
                    "calls": calls,
                    "draws": pass_draws(renderer, pass),
                })
            })
            .collect(),
    )
}

/// What `view.stats` of a host without a window leaves out, each by its place in a window's
/// answer: a picture is not paced by a display (`fps`), no simulation steps and no game's
/// frame run in it (`tick`, `world`, `frame`, `ticks`), it is drawn into no surface (`wait`,
/// `present`), its commands are not recorded apart from the GPU's work on them (`encode`:
/// [`Stages::draw`] has both), and the GPU's own time is not read for it (`gpu_ms`).
pub const PICTURE_LEFT_OUT: [&str; 10] = [
    "fps",
    "stages_ms.tick",
    "stages_ms.world",
    "stages_ms.frame",
    "stages_ms.encode",
    "stages_ms.wait",
    "stages_ms.present",
    "work.ticks",
    "work_max.ticks",
    "gpu_ms",
];

/// What one frame did: the simulation's ticks, what was built and uploaded in it, and what
/// it drew.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub ticks: u32,
    pub rebuilds: u64,
    pub ground_rebuilds: u64,
    pub chunks: u64,
    pub triangles_uploaded: u64,
    pub instance_lists: u64,
    /// Plants generated in the frame (a whole build after a change of what stands generates
    /// them all again).
    pub plants: u64,
    pub instances: u64,
    pub triangles: u64,
    pub shadow_draws: u64,
    pub calls: u64,
    /// Quads of the map screen worked out in the frame: none while the map stands still.
    pub map_quads_built: u64,
    /// Quads of the map screen in the frame.
    pub map_quads: u64,
    /// Bytes of the map's sheet uploaded in the frame.
    pub sheet_bytes: u64,
    /// Tiles of the water on the ground made in the frame.
    pub water_tiles: u64,
    /// Heights asked of the ground to make them: what a tile costs goes with it.
    pub water_heights: u64,
    /// Triangles of them uploaded.
    pub water_triangles: u64,
    /// Tiles of the water that still waited to be made again after the frame.
    pub water_waiting: u64,
    /// Particles alive in the frame.
    pub particles: u64,
}

impl Work {
    /// The work of a frame that ran `ticks`, in which the renderer's counters went from
    /// `before` to `after`, and that drew `drawn`.
    pub fn of(ticks: u32, before: Totals, after: Totals, drawn: Drawn) -> Work {
        let grew = |now: u64, then: u64| now.saturating_sub(then);
        Work {
            ticks,
            rebuilds: grew(after.rebuilds, before.rebuilds),
            ground_rebuilds: grew(after.ground_rebuilds, before.ground_rebuilds),
            chunks: grew(after.chunks, before.chunks),
            triangles_uploaded: grew(after.triangles_uploaded, before.triangles_uploaded),
            instance_lists: grew(after.instance_lists, before.instance_lists),
            plants: grew(after.plants_generated, before.plants_generated),
            instances: drawn.instances,
            triangles: drawn.triangles,
            shadow_draws: drawn.shadow_draws,
            calls: drawn.calls,
            map_quads_built: grew(after.map_quads_built, before.map_quads_built),
            map_quads: drawn.map_quads,
            sheet_bytes: grew(after.sheet_bytes, before.sheet_bytes),
            water_tiles: grew(after.water_tiles, before.water_tiles),
            water_heights: grew(after.water_heights, before.water_heights),
            water_triangles: grew(after.water_triangles, before.water_triangles),
            water_waiting: drawn.water_waiting,
            particles: drawn.particles,
        }
    }

    /// As JSON: each count by its name.
    pub fn to_json(self) -> Value {
        let Self {
            ticks,
            rebuilds,
            ground_rebuilds,
            chunks,
            triangles_uploaded,
            instance_lists,
            plants,
            instances,
            triangles,
            shadow_draws,
            calls,
            map_quads_built,
            map_quads,
            sheet_bytes,
            water_tiles,
            water_heights,
            water_triangles,
            water_waiting,
            particles,
        } = self;
        json!({
            "ticks": ticks,
            "rebuilds": rebuilds,
            "ground_rebuilds": ground_rebuilds,
            "chunks": chunks,
            "triangles_uploaded": triangles_uploaded,
            "instance_lists": instance_lists,
            "plants": plants,
            "instances": instances,
            "triangles": triangles,
            "shadow_draws": shadow_draws,
            "calls": calls,
            "map_quads_built": map_quads_built,
            "map_quads": map_quads,
            "sheet_bytes": sheet_bytes,
            "water_tiles": water_tiles,
            "water_heights": water_heights,
            "water_triangles": water_triangles,
            "water_waiting": water_waiting,
            "particles": particles,
        })
    }

    /// Each count of both together.
    fn add(self, other: Work) -> Work {
        let sum = |a: u64, b: u64| a.saturating_add(b);
        Work {
            ticks: self.ticks.saturating_add(other.ticks),
            rebuilds: sum(self.rebuilds, other.rebuilds),
            ground_rebuilds: sum(self.ground_rebuilds, other.ground_rebuilds),
            chunks: sum(self.chunks, other.chunks),
            triangles_uploaded: sum(self.triangles_uploaded, other.triangles_uploaded),
            instance_lists: sum(self.instance_lists, other.instance_lists),
            plants: sum(self.plants, other.plants),
            instances: sum(self.instances, other.instances),
            triangles: sum(self.triangles, other.triangles),
            shadow_draws: sum(self.shadow_draws, other.shadow_draws),
            calls: sum(self.calls, other.calls),
            map_quads_built: sum(self.map_quads_built, other.map_quads_built),
            map_quads: sum(self.map_quads, other.map_quads),
            sheet_bytes: sum(self.sheet_bytes, other.sheet_bytes),
            water_tiles: sum(self.water_tiles, other.water_tiles),
            water_heights: sum(self.water_heights, other.water_heights),
            water_triangles: sum(self.water_triangles, other.water_triangles),
            water_waiting: sum(self.water_waiting, other.water_waiting),
            particles: sum(self.particles, other.particles),
        }
    }

    /// The greatest count of each over both.
    fn largest(self, other: Work) -> Work {
        Work {
            ticks: self.ticks.max(other.ticks),
            rebuilds: self.rebuilds.max(other.rebuilds),
            ground_rebuilds: self.ground_rebuilds.max(other.ground_rebuilds),
            chunks: self.chunks.max(other.chunks),
            triangles_uploaded: self.triangles_uploaded.max(other.triangles_uploaded),
            instance_lists: self.instance_lists.max(other.instance_lists),
            plants: self.plants.max(other.plants),
            instances: self.instances.max(other.instances),
            triangles: self.triangles.max(other.triangles),
            shadow_draws: self.shadow_draws.max(other.shadow_draws),
            calls: self.calls.max(other.calls),
            map_quads_built: self.map_quads_built.max(other.map_quads_built),
            map_quads: self.map_quads.max(other.map_quads),
            sheet_bytes: self.sheet_bytes.max(other.sheet_bytes),
            water_tiles: self.water_tiles.max(other.water_tiles),
            water_heights: self.water_heights.max(other.water_heights),
            water_triangles: self.water_triangles.max(other.water_triangles),
            water_waiting: self.water_waiting.max(other.water_waiting),
            particles: self.particles.max(other.particles),
        }
    }

    /// Each count per frame, over `frames` frames: the JSON of [`Self::to_json`] with a
    /// number for each count (`frames` 0 counts as one, and gives zeros).
    fn per_frame(self, frames: u64) -> Value {
        let each = |n: u64| n as f64 / frames.max(1) as f64;
        json!({
            "ticks": f64::from(self.ticks) / frames.max(1) as f64,
            "rebuilds": each(self.rebuilds),
            "ground_rebuilds": each(self.ground_rebuilds),
            "chunks": each(self.chunks),
            "triangles_uploaded": each(self.triangles_uploaded),
            "instance_lists": each(self.instance_lists),
            "plants": each(self.plants),
            "instances": each(self.instances),
            "triangles": each(self.triangles),
            "shadow_draws": each(self.shadow_draws),
            "calls": each(self.calls),
            "map_quads_built": each(self.map_quads_built),
            "map_quads": each(self.map_quads),
            "sheet_bytes": each(self.sheet_bytes),
            "water_tiles": each(self.water_tiles),
            "water_heights": each(self.water_heights),
            "water_triangles": each(self.water_triangles),
            "water_waiting": each(self.water_waiting),
            "particles": each(self.particles),
        })
    }
}

/// The average of `values` (0 over none).
fn mean(values: impl Iterator<Item = f64>) -> f64 {
    let (sum, n) = values.fold((0.0_f64, 0_u64), |(sum, n), v| {
        (sum + v, n.saturating_add(1))
    });
    sum / n.max(1) as f64
}

/// A frame that ended: its stages, its whole, its work and when it ended.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Kept {
    stages: Stages,
    whole_ms: f64,
    work: Work,
    at: Instant,
}

/// The frames kept: the last [`FRAMES`], with what the renderer's counters stood at when each
/// ended.
#[derive(Debug, Default, PartialEq)]
pub struct FrameProfile {
    /// The stages of the frame being drawn, as its parts report them.
    stages: Stages,
    /// The last frames, the oldest first: at most [`FRAMES`].
    kept: Vec<Kept>,
    /// The whole of the last frame, milliseconds: from its first stage to its last.
    whole_ms: f64,
    /// Every frame since the profile was made or last reset, kept or not.
    frames: u64,
    /// The renderer's counters when the last frame ended.
    totals: Totals,
}

impl FrameProfile {
    /// A profile of no frame yet.
    pub fn new() -> FrameProfile {
        FrameProfile::default()
    }

    /// Where the frame being drawn is in its stages: set as each part reports its time.
    pub fn stages(&mut self) -> &mut Stages {
        &mut self.stages
    }

    /// The frame is over: from its first stage to its last it took `whole_ms`, it ran `ticks`
    /// ticks, the renderer's counters went to `totals` and it drew `drawn`. Kept with the
    /// last [`FRAMES`] frames; the stages of the next frame start at zero.
    pub fn end(&mut self, whole_ms: f64, ticks: u32, totals: Totals, drawn: Drawn) {
        let work = Work::of(ticks, self.totals, totals, drawn);
        self.totals = totals;
        let stages = std::mem::take(&mut self.stages);
        self.whole_ms = whole_ms;
        self.frames = self.frames.saturating_add(1);
        if self.kept.len() >= FRAMES {
            self.kept.remove(0);
        }
        self.kept.push(Kept {
            stages,
            whole_ms,
            work,
            at: Instant::now(),
        });
    }

    /// Forgets the frames kept and the count: the averages start again from the next frame.
    /// The renderer's counters stay as they are, so the next frame's work is still what they
    /// grow by in it.
    pub fn reset(&mut self) {
        self.kept.clear();
        self.frames = 0;
    }

    /// The stages of the last frame that ended, or of the one being drawn before any did.
    pub fn last(&self) -> Stages {
        self.kept.last().map_or(self.stages, |kept| kept.stages)
    }

    /// The work of the last frame that ended.
    pub fn last_work(&self) -> Work {
        self.kept.last().map_or(Work::default(), |kept| kept.work)
    }

    /// How many frames ended since the profile was made or last reset.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// The whole of the last frame, milliseconds (0 before any).
    pub fn last_whole_ms(&self) -> f64 {
        self.whole_ms
    }

    /// The frames a second over the kept ones: the kept frames over the time from the first
    /// to the last, so a wait for vsync counts and so does a frame that took long. 0 before
    /// two frames, and when they all ended within a millisecond (no display paces them: a
    /// headless run, a test), where the number would say nothing of a window.
    fn fps(&self) -> f64 {
        let n = self.kept.len();
        let (Some(first), Some(last)) = (self.kept.first(), self.kept.last()) else {
            return 0.0;
        };
        let s = last.at.duration_since(first.at).as_secs_f64();
        if n > 1 && s >= 0.001 {
            (n - 1) as f64 / s
        } else {
            0.0
        }
    }

    /// The same in one line, for the window's title bar (F3): the frames a second, the whole
    /// of a frame (average and worst), each stage's average, and what a frame drew and did
    /// on average. That no frame was kept yet, said so.
    pub fn line(&self) -> String {
        if self.kept.is_empty() {
            return "no frame kept yet".to_string();
        }
        let stage = |of: fn(Stages) -> f64| mean(self.kept.iter().map(move |kept| of(kept.stages)));
        let work =
            |of: fn(Work) -> u64| mean(self.kept.iter().map(move |kept| of(kept.work) as f64));
        let worst = self
            .kept
            .iter()
            .map(|kept| kept.whole_ms)
            .fold(0.0_f64, f64::max);
        let fps = self.fps();
        format!(
            "{fps:.1} fps | frame {:.1} ms (worst {worst:.0}) | tick {:.1} world {:.1} sync {:.1} \
             (build {:.1}, plants {:.1}) frame {:.1} pose {:.1} encode {:.1} wait {:.1} \
             present {:.1} ms | \
             draws {:.0} (shadow {:.0}), calls {:.0}, triangles {:.0} | per frame: ticks {:.2}, \
             scene builds {:.2}, ground redraws {:.2}, chunks {:.2}, instance lists {:.1}",
            mean(self.kept.iter().map(|kept| kept.whole_ms)),
            stage(|s| s.tick),
            stage(|s| s.world),
            stage(|s| s.sync),
            stage(|s| s.build),
            stage(|s| s.plants),
            stage(|s| s.frame),
            stage(|s| s.pose),
            stage(|s| s.encode),
            stage(|s| s.wait),
            stage(|s| s.present),
            work(|w| w.instances),
            work(|w| w.shadow_draws),
            work(|w| w.calls),
            work(|w| w.triangles),
            work(|w| u64::from(w.ticks)),
            work(|w| w.rebuilds),
            work(|w| w.ground_rebuilds),
            work(|w| w.chunks),
            work(|w| w.instance_lists),
        )
    }

    /// The averages and the maxima over the kept frames, as `view.stats` answers them:
    /// `frames` kept and `since_reset` frames since the last reset, `fps` over the kept ones
    /// (0 before two), `frame_ms` the whole frame as `{last, avg, max}`, `stages_ms` each
    /// stage as `{avg, max}`, `work` what a frame did on average and `work_max` the most any
    /// kept frame did.
    pub fn summary(&self) -> Value {
        let n = self.kept.len();
        // The average and the maximum of `times` (0 and 0 over no frame).
        let over = |times: Vec<f64>| -> (f64, f64) {
            let avg = if n == 0 {
                0.0
            } else {
                times.iter().sum::<f64>() / n as f64
            };
            let max = times.iter().copied().fold(0.0_f64, f64::max);
            (avg, max)
        };
        let both = |(avg, max): (f64, f64)| json!({"avg": avg, "max": max});
        let stage = |of: fn(Stages) -> f64| {
            both(over(self.kept.iter().map(|kept| of(kept.stages)).collect()))
        };
        let wholes = over(self.kept.iter().map(|kept| kept.whole_ms).collect());
        // The frames a second: the kept ones over the time from the first to the last.
        let fps = self.fps();
        let sum = self
            .kept
            .iter()
            .fold(Work::default(), |sum, kept| sum.add(kept.work));
        let most = self
            .kept
            .iter()
            .fold(Work::default(), |most, kept| most.largest(kept.work));
        json!({
            "frames": n,
            "since_reset": self.frames,
            "fps": fps,
            "frame_ms": {
                "last": self.whole_ms,
                "avg": wholes.0,
                "max": wholes.1,
            },
            "stages_ms": {
                "tick": stage(|s| s.tick),
                "world": stage(|s| s.world),
                "sync": stage(|s| s.sync),
                "build": stage(|s| s.build),
                "plants": stage(|s| s.plants),
                "frame": stage(|s| s.frame),
                "pose": stage(|s| s.pose),
                "encode": stage(|s| s.encode),
                "wait": stage(|s| s.wait),
                "present": stage(|s| s.present),
            },
            "work": sum.per_frame(n as u64),
            "work_max": most.to_json(),
        })
    }

    /// [`Self::summary`] of a host without a window, whose frames are the pictures it drew:
    /// the same names with the same meaning, without what a picture does not have
    /// ([`PICTURE_LEFT_OUT`], named in `left_out`: left out, never 0), and with the stage
    /// only a picture has (`stages_ms.draw`, [`Stages::draw`]). `frames_are` says
    /// `"pictures"`. `None` while no picture is kept: there is nothing to tell.
    pub fn picture_summary(&self) -> Option<Value> {
        if self.kept.is_empty() {
            return None;
        }
        let mut out = self.summary();
        let n = self.kept.len() as f64;
        let draws: Vec<f64> = self.kept.iter().map(|kept| kept.stages.draw).collect();
        let draw = json!({
            "avg": draws.iter().sum::<f64>() / n,
            "max": draws.iter().copied().fold(0.0_f64, f64::max),
        });
        if let Some(stages) = out.get_mut("stages_ms").and_then(Value::as_object_mut) {
            stages.insert("draw".into(), draw);
        }
        for name in PICTURE_LEFT_OUT {
            let mut at = &mut out;
            let mut parts = name.split('.').peekable();
            while let Some(part) = parts.next() {
                let Some(fields) = at.as_object_mut() else {
                    break;
                };
                if parts.peek().is_none() {
                    fields.remove(part);
                    break;
                }
                let Some(next) = fields.get_mut(part) else {
                    break;
                };
                at = next;
            }
        }
        if let Some(fields) = out.as_object_mut() {
            fields.insert("frames_are".into(), json!("pictures"));
            fields.insert("left_out".into(), json!(PICTURE_LEFT_OUT));
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn totals(n: u64) -> Totals {
        Totals {
            rebuilds: n,
            ground_rebuilds: 10 * n,
            chunks: 2 * n,
            triangles_uploaded: 100 * n,
            instance_lists: 3 * n,
            plants_generated: 5 * n,
            map_quads_built: 7 * n,
            sheet_bytes: 1000 * n,
            water_tiles: n,
            water_heights: 200 * n,
            water_triangles: 50 * n,
        }
    }

    /// A frame's work is what the counters grew by in it, and what it drew as it drew it.
    #[test]
    fn a_frames_work_is_what_the_counters_grew_by_in_it() {
        let work = Work::of(
            2,
            totals(1),
            totals(4),
            Drawn {
                instances: 50,
                triangles: 900,
                shadow_draws: 7,
                calls: 12,
                map_quads: 40,
                water_waiting: 6,
                particles: 80,
            },
        );
        assert_eq!(
            work,
            Work {
                ticks: 2,
                rebuilds: 3,
                ground_rebuilds: 30,
                chunks: 6,
                triangles_uploaded: 300,
                instance_lists: 9,
                plants: 15,
                instances: 50,
                triangles: 900,
                shadow_draws: 7,
                calls: 12,
                map_quads_built: 21,
                map_quads: 40,
                sheet_bytes: 3000,
                water_tiles: 3,
                water_heights: 600,
                water_triangles: 150,
                water_waiting: 6,
                particles: 80,
            }
        );
        // Counters that went down (a renderer made anew) grow by nothing.
        assert_eq!(
            Work::of(0, totals(5), totals(2), Drawn::default()).rebuilds,
            0
        );
    }

    /// A host without a window answers its pictures under the window's names, leaves out
    /// what a picture does not have (absent, never 0) and names what it left out.
    #[test]
    fn the_summary_of_pictures_leaves_out_what_a_picture_has_not_and_says_so() {
        let mut profile = FrameProfile::new();
        assert_eq!(profile.picture_summary(), None, "no picture yet");
        for (sync, draw) in [(4.0, 10.0), (0.0, 30.0)] {
            let stages = profile.stages();
            stages.sync = sync;
            stages.pose = 2.0;
            stages.draw = draw;
            profile.end(sync + 2.0 + draw, 0, totals(1), Drawn::default());
        }
        let window = profile.summary();
        let pictures = profile.picture_summary().unwrap();
        assert_eq!(pictures["frames"], 2);
        assert_eq!(pictures["frames_are"], "pictures");
        assert_eq!(
            pictures["stages_ms"]["draw"],
            json!({"avg": 20.0, "max": 30.0})
        );
        assert_eq!(pictures["stages_ms"]["sync"], window["stages_ms"]["sync"]);
        assert_eq!(pictures["frame_ms"], window["frame_ms"]);
        assert_eq!(pictures["left_out"], json!(PICTURE_LEFT_OUT));
        for name in PICTURE_LEFT_OUT {
            let pointer = format!("/{}", name.replace('.', "/"));
            // The GPU's time is the view's to add to a window's answer, not the profile's.
            assert!(
                window.pointer(&pointer).is_some() || name == "gpu_ms",
                "{name} is the window's"
            );
            assert_eq!(pictures.pointer(&pointer), None, "{name} is left out");
        }
        // Everything else of the window's answer is there, under the same name.
        for (group, fields) in [
            ("stages_ms", &window["stages_ms"]),
            ("work", &window["work"]),
        ] {
            for name in fields.as_object().unwrap().keys() {
                let left = PICTURE_LEFT_OUT.contains(&format!("{group}.{name}").as_str());
                assert_eq!(pictures[group].get(name).is_none(), left, "{group}.{name}");
            }
        }
        profile.reset();
        assert_eq!(profile.picture_summary(), None, "forgotten");
    }

    /// `summary[name]` as a number, when it is one.
    fn number(summary: &Value, name: &str) -> f64 {
        summary[name]
            .as_f64()
            .unwrap_or_else(|| panic!("{name} is no number: {summary}"))
    }

    /// The summary averages the kept frames, names the most any did, says the frames a second
    /// over them, and starts again at a reset.
    #[test]
    fn the_summary_averages_the_kept_frames_and_starts_again_at_a_reset() {
        let mut profile = FrameProfile::new();
        let before = profile.summary();
        assert_eq!(before["frames"], 0, "{before}");
        assert_eq!(number(&before, "fps"), 0.0, "{before}");
        assert_eq!(number(&before["frame_ms"], "avg"), 0.0, "{before}");
        let drawn = Drawn {
            instances: 10,
            ..Drawn::default()
        };
        // Every frame: one scene build, ten ground redraws, two chunks, a hundred triangles
        // and three instance lists.
        let mut at = Totals::default();
        for (tick, sync) in [(1.0, 0.5), (3.0, 1.5)] {
            let stages = profile.stages();
            stages.tick = tick;
            stages.sync = sync;
            at.rebuilds += 1;
            at.ground_rebuilds += 10;
            at.chunks += 2;
            at.triangles_uploaded += 100;
            at.instance_lists += 3;
            profile.end(tick + sync + 0.5, 1, at, drawn);
        }
        let after = profile.summary();
        assert_eq!(after["frames"], 2, "{after}");
        assert_eq!(after["since_reset"], 2, "{after}");
        assert_eq!(number(&after["frame_ms"], "last"), 5.0, "{after}");
        assert_eq!(number(&after["frame_ms"], "avg"), 3.5, "{after}");
        assert_eq!(number(&after["frame_ms"], "max"), 5.0, "{after}");
        assert_eq!(number(&after["stages_ms"]["tick"], "avg"), 2.0, "{after}");
        assert_eq!(number(&after["stages_ms"]["sync"], "max"), 1.5, "{after}");
        assert_eq!(number(&after["stages_ms"]["pose"], "avg"), 0.0, "{after}");
        assert_eq!(number(&after["work"], "ticks"), 1.0, "{after}");
        assert_eq!(number(&after["work"], "rebuilds"), 1.0, "{after}");
        assert_eq!(number(&after["work"], "ground_rebuilds"), 10.0, "{after}");
        assert_eq!(number(&after["work"], "chunks"), 2.0, "{after}");
        assert_eq!(
            number(&after["work"], "triangles_uploaded"),
            100.0,
            "{after}"
        );
        assert_eq!(number(&after["work"], "instance_lists"), 3.0, "{after}");
        assert_eq!(number(&after["work"], "instances"), 10.0, "{after}");
        assert_eq!(after["work_max"]["ticks"], 1, "{after}");
        assert_eq!(after["work_max"]["triangles_uploaded"], 100, "{after}");
        assert_eq!(profile.last().sync, 1.5);
        assert_eq!(profile.last_work().rebuilds, 1);
        // The stages of the next frame start at zero.
        assert_eq!(*profile.stages(), Stages::default());
        // The frames a second is not guessed from two frames that ended together.
        assert_eq!(number(&after, "fps"), 0.0, "{after}");
        profile.reset();
        let reset = profile.summary();
        assert_eq!(reset["frames"], 0, "{reset}");
        assert_eq!(reset["since_reset"], 0, "{reset}");
        // The counters stay: the next frame's work is still what they grow by.
        at.rebuilds += 1;
        at.triangles_uploaded += 100;
        profile.end(1.0, 0, at, drawn);
        assert_eq!(profile.last_work().rebuilds, 1);
        assert_eq!(profile.last_work().triangles_uploaded, 100);
    }

    /// No more than [`FRAMES`] frames are kept: the oldest goes.
    #[test]
    fn no_more_frames_are_kept_than_the_profile_holds() {
        let mut profile = FrameProfile::new();
        for i in 0..=(FRAMES as u64) {
            profile.stages().tick = i as f64;
            profile.end(1.0, 0, totals(i), Drawn::default());
        }
        assert_eq!(profile.frames(), FRAMES as u64 + 1);
        let summary = profile.summary();
        assert_eq!(summary["frames"], FRAMES, "{summary}");
        assert_eq!(summary["since_reset"], FRAMES as u64 + 1, "{summary}");
        assert_eq!(profile.last().tick, FRAMES as f64);
        assert_eq!(
            number(&summary["stages_ms"]["tick"], "max"),
            FRAMES as f64,
            "{summary}"
        );
    }

    /// The line of a title bar says every stage and every count, and nothing before a frame.
    #[test]
    fn the_line_names_each_stage_and_the_work() {
        assert_eq!(FrameProfile::new().line(), "no frame kept yet");
        let mut profile = FrameProfile::new();
        profile.stages().sync = 1.5;
        profile.stages().tick = 2.0;
        profile.end(5.0, 1, Totals::default(), Drawn::default());
        profile.end(
            2.0,
            0,
            totals(2),
            Drawn {
                instances: 50,
                triangles: 900,
                shadow_draws: 7,
                calls: 12,
                ..Drawn::default()
            },
        );
        assert_eq!(
            profile.line(),
            "0.0 fps | frame 3.5 ms (worst 5) | tick 1.0 world 0.0 sync 0.8 (build 0.0, plants \
             0.0) frame 0.0 pose 0.0 encode 0.0 wait 0.0 present 0.0 ms | draws 25 (shadow 4), \
             calls 6, triangles 450 | per frame: ticks 0.50, scene builds 1.00, ground redraws \
             10.00, chunks 2.00, instance lists 3.0"
        );
    }

    /// Two frames a tenth of a second apart are about ten frames a second.
    #[test]
    fn the_frames_a_second_is_the_kept_frames_over_their_time() {
        let mut profile = FrameProfile::new();
        profile.end(1.0, 0, Totals::default(), Drawn::default());
        std::thread::sleep(std::time::Duration::from_millis(110));
        profile.end(1.0, 0, Totals::default(), Drawn::default());
        let fps = number(&profile.summary(), "fps");
        assert!((6.0..14.0).contains(&fps), "{fps}");
    }
}
