//! The frame path: a [`Game`] drawn into a colour target with `gamecraft-render`. A window
//! draws into its surface, the offscreen test into a texture; both take this path.

use crate::game::Game;
use crate::profile::{Drawn, FrameProfile, SHADOW_PASS, Stages, Totals};
use gamecraft_automation::StreamingAsk;
#[cfg(target_arch = "wasm32")]
use gamecraft_project::streaming::StreamCost;
use gamecraft_project::streaming::StreamingSettings;
use gamecraft_render::locomotion::LocomotionReport;
use gamecraft_render::{Build, BuildTimings};
use gamecraft_render::{
    CameraView, FarLevelFiles, LiveTuning, Quality, RenderError, ShadowFilter, StreamingReport,
    WorldRenderer,
};
use gamecraft_world::EntityId;
use std::collections::BTreeMap;
use std::path::PathBuf;
use web_time::Instant;

/// Milliseconds since `clock`.
fn ms_since(clock: Instant) -> f64 {
    clock.elapsed().as_secs_f64() * 1000.0
}

#[cfg(not(target_arch = "wasm32"))]
mod far_levels {
    /// The cooked far levels of the open project as the window keeps them: the folder the
    /// game named (`crate::game::Game::far_level_cache`), its files read and written whole.
    pub(super) struct Folder {
        pub cache: std::path::PathBuf,
        pub writable: bool,
    }

    impl super::FarLevelFiles for Folder {
        fn load(&mut self, name: &str) -> Option<Vec<u8>> {
            gamecraft_automation::far_cache::load(&self.cache, name)
        }

        fn store(&mut self, name: &str, bytes: &[u8]) {
            if let Err(e) = gamecraft_automation::far_cache::store(&self.cache, name, bytes) {
                crate::say!("GameCraft: a cooked far level was not kept: {e}");
            }
        }

        fn writable(&self) -> bool {
            self.writable
        }
    }
}

/// The game's folder of cooked far levels as the renderer takes it: natively a folder of files;
/// in the browser nothing (there is no folder: every far level is merged).
#[cfg(not(target_arch = "wasm32"))]
fn far_level_files(cache: Option<(PathBuf, bool)>) -> Option<Box<dyn FarLevelFiles>> {
    cache.map(|(cache, writable)| {
        Box::new(far_levels::Folder { cache, writable }) as Box<dyn FarLevelFiles>
    })
}

#[cfg(target_arch = "wasm32")]
fn far_level_files(cache: Option<(PathBuf, bool)>) -> Option<Box<dyn FarLevelFiles>> {
    let _ = cache;
    None
}

/// The folder of cooked far levels of the game's project ([`Game::far_level_cache`]):
/// natively the open project's, in the browser none.
#[cfg(not(target_arch = "wasm32"))]
fn far_level_cache(game: &Game) -> Option<(PathBuf, bool)> {
    game.far_level_cache()
}

#[cfg(target_arch = "wasm32")]
fn far_level_cache(_game: &Game) -> Option<(PathBuf, bool)> {
    None
}

/// What of the streamer's report the page is told for, when it changes: where the streamer
/// stands, the radius in force, how many cells are resident and what they hold, and the last
/// change.
#[cfg(target_arch = "wasm32")]
type StreamKey = (Option<[f64; 3]>, f64, usize, u64, Option<StreamCost>);

/// The renderer of a game's frames on one device.
pub struct GameView {
    renderer: WorldRenderer,
    /// The device and the queue the renderer draws with: the stills renderer of the game
    /// master's catalog is made on them, at the first tile.
    #[cfg(not(target_arch = "wasm32"))]
    device: wgpu::Device,
    #[cfg(not(target_arch = "wasm32"))]
    queue: wgpu::Queue,
    /// The renderer that draws a prefab alone for a tile of the catalog
    /// ([`crate::game::tiles`]), at most one a frame: a scene of its own, so the live
    /// frame's is never rebuilt for a tile.
    #[cfg(not(target_arch = "wasm32"))]
    stills: Option<WorldRenderer>,
    /// The tiles whose pictures the live renderer was given, each once.
    #[cfg(not(target_arch = "wasm32"))]
    tiles_given: std::collections::BTreeSet<String>,
    /// The problems of the last sync, so new ones are told once.
    problems: Vec<String>,
    /// The last frame's scene (checked or built, and uploaded) and its draw, milliseconds.
    timings: (f64, f64),
    /// The folder of cooked far levels the renderer was last given
    /// ([`far_level_cache`]); compared with the game's before every frame.
    far_cache: Option<(PathBuf, bool)>,
    /// What the renderer could not draw of the held view at the last frame, told once.
    held_view_told: Option<String>,
    /// The sentences told so far of the interface's fonts: a file not handed over or refused,
    /// and the characters the pack's fonts lacked (`design/ui.md`, *Fonts*), each once.
    font_told: std::collections::BTreeSet<String>,
    /// What the renderer could not draw of the map screen at the last frame, told once.
    map_told: Option<String>,
    /// Where the camera of the last frame stood, world metres: `view.streaming` starts the
    /// cells round it when the command gives no place of its own.
    eye: Option<[f64; 3]>,
    /// What the frames cost, stage by stage, and the work they did
    /// ([`Self::stats`], `view.stats`).
    profile: FrameProfile,
    /// The ticks the game's frame ran and how long it took, said by the window
    /// ([`Self::ticked`]) and kept until the frame is drawn.
    ticked: (u32, f64),
    /// How long the surface took to give its frame ([`Self::waited`]), kept until the frame
    /// is over.
    waited_ms: f64,
    /// What the page was last told of the streamer (`window.__gcStream`).
    #[cfg(target_arch = "wasm32")]
    stream_told: Option<StreamKey>,
    /// The plants the browser keeps, until the world is built ([`Self::keep_plants`]).
    #[cfg(target_arch = "wasm32")]
    kept_plants: Option<crate::plant_shelf::KeptPlants<crate::web_plants::Browser>>,
    /// The loading going on ([`crate::loading`]): while it is, the frame does not bring the
    /// scene level with the world.
    pub(crate) loader: Option<crate::loading::Loader>,
    /// Compiles the pipelines beside the frames ([`GameView::compile_beside`]); `None`, and a
    /// frame compiles what it needs itself.
    pub(crate) compiler: Option<crate::pipelines::Compiler>,
    /// Whether a world was drawn since: until then nothing of it is, but whole.
    pub(crate) world_shown: bool,
    /// The quality changed since: the next frame of the world waits for all that it can come
    /// to need at this one.
    pub(crate) quality_changed: bool,
    /// The files the renderer had when the pipelines of the world were last asked for.
    pub(crate) asked_at: Option<u64>,
    /// Where the first loading's bar begins ([`Self::loading_goes_on_from`]).
    pub(crate) bar_so_far: Option<f64>,
    /// How long the last picture of a loading screen took ([`GameView::slice_ms`]).
    pub(crate) screen_ms: f64,
    /// The last loading, as it ended: what `view.loading` says after it.
    pub(crate) last_loading: Option<crate::loading::Loader>,
    /// The loads the game's menus had begun when a frame last looked ([`Game::menu_loads`]).
    pub(crate) menu_loads: u64,
    /// The revision of the document whose failed loading was given up (Back): it is built
    /// at once, as before.
    pub(crate) given_up: Option<u64>,
}

impl GameView {
    /// The effects of the live frames from now on, and what the player's settings lay over
    /// them.
    pub fn set_live(&mut self, quality: Quality, tuning: LiveTuning) {
        self.quality_changed = true;
        self.renderer.set_quality(quality);
        self.renderer.set_live_tuning(tuning);
    }

    /// A view on `device` with live frames of `quality` and, over the quality's own, the sun's
    /// shadow filter `shadow_filter` (`None`: the quality's), `width` x `height` pixels.
    /// Nothing is compiled yet: a pipeline is when a frame first needs it, unless the view is
    /// told to do that beside its frames ([`GameView::compile_beside`]).
    pub fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        quality: Quality,
        shadow_filter: Option<ShadowFilter>,
        (width, height): (u32, u32),
    ) -> GameView {
        #[cfg(not(target_arch = "wasm32"))]
        let stills_on = (device.clone(), queue.clone());
        // Made for the live quality: made for another shading and told the quality after,
        // the renderer compiled every pipeline of the scene twice (`WorldRenderer::new_live`).
        let mut renderer = WorldRenderer::new_live(device, queue, quality, shadow_filter);
        renderer.resize(width, height);
        GameView {
            renderer,
            #[cfg(not(target_arch = "wasm32"))]
            device: stills_on.0,
            #[cfg(not(target_arch = "wasm32"))]
            queue: stills_on.1,
            #[cfg(not(target_arch = "wasm32"))]
            stills: None,
            #[cfg(not(target_arch = "wasm32"))]
            tiles_given: std::collections::BTreeSet::new(),
            problems: Vec::new(),
            timings: (0.0, 0.0),
            far_cache: None,
            held_view_told: None,
            font_told: std::collections::BTreeSet::new(),
            map_told: None,
            eye: None,
            profile: FrameProfile::new(),
            ticked: (0, 0.0),
            waited_ms: 0.0,
            #[cfg(target_arch = "wasm32")]
            stream_told: None,
            #[cfg(target_arch = "wasm32")]
            kept_plants: None,
            loader: None,
            compiler: None,
            world_shown: false,
            quality_changed: false,
            asked_at: None,
            bar_so_far: None,
            screen_ms: 0.0,
            last_loading: None,
            menu_loads: 0,
            given_up: None,
        }
    }

    /// How many families of scene pipelines the view holds
    /// (`WorldRenderer::pipeline_families`): 1 for a view that kept its quality's shaders. A
    /// count for tests and measurements.
    pub fn pipeline_families(&self) -> usize {
        self.renderer.pipeline_families()
    }

    /// The renderer, for what a frame of loading asks of it ([`crate::loading`]).
    pub(crate) fn renderer_mut(&mut self) -> &mut WorldRenderer {
        &mut self.renderer
    }

    /// The world is built from the plants the browser kept, and what is generated is handed
    /// back to it once it stands ([`crate::plant_shelf`]).
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn keep_plants(
        &mut self,
        plants: crate::plant_shelf::KeptPlants<crate::web_plants::Browser>,
    ) {
        self.renderer.set_plant_files(Some(plants.files()));
        self.kept_plants = Some(plants);
    }

    /// The size the frames are drawn at, pixels.
    pub fn size(&self) -> (u32, u32) {
        self.renderer.size()
    }

    /// The interface's palette and text size in use: what a hit test of the loading screen's
    /// Back button lays it out with.
    pub fn theme(&self) -> gamecraft_render::theme::Theme {
        *self.renderer.theme()
    }

    /// The game's frame ran `ticks` ticks and took `ms` milliseconds ([`Game::frame`]): the
    /// first stage of the frame about to be drawn ([`Self::stats`]).
    pub fn ticked(&mut self, ticks: u32, ms: f64) {
        self.ticked = (ticks, ms);
    }

    /// The surface took `ms` to give its frame to draw into: the stage before the frame is
    /// drawn. Without a surface nothing is said.
    pub fn waited(&mut self, ms: f64) {
        self.waited_ms = ms;
    }

    /// The frame drawn is over: its commands were given to the GPU and its frame handed to
    /// the surface in `present_ms`, and from its first stage to its last it took `whole_ms`.
    /// The window says so after it presents ([`crate::app`]); a test after it drew into a
    /// texture. Kept with the last frames ([`Self::stats`]).
    pub fn frame_over(&mut self, present_ms: f64, whole_ms: f64) {
        let (ticks, tick_ms) = std::mem::take(&mut self.ticked);
        let wait_ms = std::mem::take(&mut self.waited_ms);
        {
            let stages = self.profile.stages();
            stages.tick = tick_ms;
            stages.wait = wait_ms;
            stages.present = present_ms;
        }
        let drawn = self.drawn();
        let totals = self.totals();
        self.profile.end(whole_ms, ticks, totals, drawn);
    }

    /// The frame was not drawn (the surface had to be made again): what was said of it is
    /// let go, and it is not kept.
    pub fn frame_dropped(&mut self) {
        self.ticked = (0, 0.0);
        self.waited_ms = 0.0;
    }

    /// What the last frames cost, stage by stage, and the work they did: `view.stats` as the
    /// window answers it ([`FrameProfile::summary`]), with the size the frames are drawn at,
    /// the renderer's counters since it was made (`scene`), its passes of the last frame
    /// (`passes`: draws and calls by pass group), how many images of the map's sheet are on the
    /// GPU and on their way there (`sheet_images`) and, when the device was made with timestamp
    /// queries, the GPU's own time by pass (`gpu_ms`; empty otherwise).
    pub fn stats(&self) -> serde_json::Value {
        use serde_json::Value;
        let mut out = self.profile.summary();
        let Some(fields) = out.as_object_mut() else {
            return out;
        };
        let (width, height) = self.renderer.size();
        fields.insert("size".into(), serde_json::json!([width, height]));
        fields.insert("scene".into(), self.totals().to_json());
        fields.insert(
            "sheet_images".into(),
            crate::profile::sheet_images(&self.renderer),
        );
        fields.insert("pipelines".into(), self.pipelines_json());
        fields.insert("passes".into(), crate::profile::passes(&self.renderer));
        let gpu: Vec<Value> = self
            .renderer
            .frame_gpu_passes()
            .into_iter()
            .map(|(pass, ms)| serde_json::json!({"pass": pass, "ms": ms}))
            .collect();
        fields.insert("gpu_ms".into(), Value::Array(gpu));
        out
    }

    /// Forgets the frames kept: the averages of [`Self::stats`] start again from the next
    /// frame.
    pub fn reset_stats(&mut self) {
        self.profile.reset();
    }

    /// Where the time of the last whole build of the scene went
    /// ([`gamecraft_render::WorldRenderer::last_build_timings`]): for a measurement.
    pub fn last_build_timings(&self) -> BuildTimings {
        self.renderer.last_build_timings()
    }

    /// How many plants the renderer generated since it was made, at the middle level and at
    /// the farthest, and what became of the plants kept in the project's cache folder
    /// (`gamecraft_render::WorldRenderer::plant_cache_stats`): for a measurement.
    pub fn plants_made(&self) -> (u64, u64, gamecraft_render::PlantCacheStats) {
        (
            self.renderer.plants_generated(),
            self.renderer.far_plants_generated(),
            self.renderer.plant_cache_stats(),
        )
    }

    /// The frames as they were kept, stage by stage ([`FrameProfile`]): for a measurement
    /// that reads them itself.
    pub fn profile(&self) -> &FrameProfile {
        &self.profile
    }

    /// What the next frame's sync would build of the world as the game shows it, with the
    /// entities whose change makes it the scene whole
    /// ([`gamecraft_render::WorldRenderer::foretell`]): the frame itself runs nothing, so a
    /// measurement counts a playthrough's builds without paying for them.
    pub fn foretell(&mut self, game: &Game) -> (Build, Vec<EntityId>) {
        let world = game.display_world();
        self.renderer.foretell(&world, game.heights())
    }

    /// What the last frames cost, in one line for the window's title bar while F3 has it on
    /// ([`FrameProfile::line`]).
    pub fn stats_line(&self) -> String {
        self.profile.line()
    }

    /// What the last frame drew, as the renderer counted it.
    fn drawn(&self) -> Drawn {
        let frame = self.renderer.frame_stats();
        Drawn {
            instances: frame.instances,
            triangles: frame.triangles,
            shadow_draws: crate::profile::pass_draws(&self.renderer, SHADOW_PASS),
            calls: crate::profile::calls(&self.renderer),
            map_quads: self.renderer.map_counts().quads_drawn,
        }
    }

    /// The renderer's counters since it was made.
    fn totals(&self) -> Totals {
        Totals::of(&self.renderer)
    }

    /// Streams the cells of the world within a memory budget of `memory_bytes`
    /// (`docs/design/streaming.md`, *The browser*): the streamer's other settings are their
    /// defaults, `radius_m` is the cap, and the radius in force is chosen at every view from
    /// what the cells are taken to hold. The page starts with this where the native window
    /// streams only when `view.streaming` asks for it: a page has far less memory than a
    /// native host. The streamer stands nowhere yet: the first frame's camera places it,
    /// before the scene is built ([`Self::prepare`]), so the whole world is never built in
    /// parts.
    pub fn stream_within_memory(&mut self, memory_bytes: u64) -> Result<(), String> {
        self.renderer.set_streaming(StreamingSettings {
            memory_bytes: Some(memory_bytes),
            ..StreamingSettings::default()
        })
    }

    /// How the window streams now ([`gamecraft_render::WorldRenderer::streaming`]): `None`
    /// while it does not.
    pub fn streaming_report(&self) -> Option<StreamingReport> {
        self.renderer.streaming()
    }

    /// Tells the page how the window streams its cells: `window.__gcStream` holds what
    /// `view.streaming` answers, as JSON text, for a test or a tool that reads the page. The
    /// page is told again only when that changed.
    #[cfg(target_arch = "wasm32")]
    fn tell_stream(&mut self) {
        let Some(report) = self.renderer.streaming() else {
            return;
        };
        let key: StreamKey = (
            report.point,
            report.radius_m,
            report.resident.len(),
            report.resident_bytes,
            report.last_change,
        );
        if self.stream_told != Some(key) {
            self.stream_told = Some(key);
            crate::web::stream_state(&gamecraft_automation::streaming_json(&report).to_string());
        }
    }

    /// Applies what `view.streaming` asks to the renderer and says how the window streams
    /// now: what the control hands the host for the command (`crate::control`). The settings
    /// not given stay as they were; with `eye` left out the cells are those round the camera
    /// of the last frame. The scene is built for the cells there are now, as the next frame's
    /// sync would build it, so what the answer counts is what the window draws.
    pub fn streaming(
        &mut self,
        game: &Game,
        ask: StreamingAsk,
    ) -> Result<Option<StreamingReport>, String> {
        let current = self.renderer.streaming().map(|report| report.settings);
        let settings = ask.resolve(current)?;
        // A rule that stands as it was does not build the scene again.
        if settings != current {
            match settings {
                Some(settings) => self.renderer.set_streaming(settings)?,
                None => self.renderer.stop_streaming(),
            }
        }
        if let Some(eye) = ask.eye.or(self.eye) {
            self.renderer.set_view_point(eye);
        }
        let world = game.display_world();
        let problems = self.renderer.sync(&world, game.heights());
        for problem in problems.iter().filter(|p| !self.problems.contains(p)) {
            crate::app::tell(problem);
        }
        self.problems = problems;
        // `None`: streaming was stopped, and the whole world is resident again.
        Ok(self.renderer.streaming())
    }

    /// What became of the cooked far levels of the project since the view was given their
    /// folder (`gamecraft_render::WorldRenderer::far_level_cache_stats`).
    pub fn far_level_cache_stats(&self) -> gamecraft_render::FarCacheStats {
        self.renderer.far_level_cache_stats()
    }

    /// The last frame's scene sync (the scene checked against the world, built when something
    /// drawn changed, models read and uploaded) and its draw, milliseconds: what a frame cost,
    /// in two parts.
    pub fn last_timings(&self) -> (f64, f64) {
        self.timings
    }

    /// Hands asset files to the renderer ([`Game::take_assets`]).
    pub fn provide_assets(&mut self, files: Vec<(String, Vec<u8>)>) {
        for (path, bytes) in files {
            self.renderer.provide_asset(&path, bytes);
        }
    }

    /// Hands the models a reader read ahead of the frames to the renderer
    /// ([`Game::take_models_ahead`]), after their files.
    pub fn provide_models_ahead(&mut self, models: Vec<gamecraft_render::ModelAhead>) {
        for model in models {
            self.renderer.provide_model_ahead(model);
        }
    }

    /// Hands what the reader decoded and baked ahead of the frames to the renderer
    /// ([`Game::take_decoded_ahead`]), after the files: the images, the road surfaces and
    /// the terrain layers' images, which the builds take by their content.
    /// The files whose images the view uploaded already
    /// ([`gamecraft_render::WorldRenderer::uploaded_images`]), for
    /// [`crate::game::Game::note_uploaded`].
    pub fn uploaded_images(&self) -> std::collections::BTreeSet<String> {
        self.renderer.uploaded_images()
    }

    /// Shares `budget` with the renderer: what the reader's threads decode ahead waits in
    /// it, wherever it waits, and never passes it.
    pub fn share_decode_budget(&mut self, budget: gamecraft_render::SharedBudget) {
        self.renderer.set_decode_budget(budget);
    }

    pub fn provide_decoded_ahead(&mut self, decoded: gamecraft_render::DecodedAhead) {
        self.renderer.provide_decoded_ahead(decoded);
    }

    /// Hands the variants of the dressed characters' models a reader read ahead of the
    /// frames ([`Game::take_variants_ahead`]), after their files: the builds take them by
    /// the content of the files they saw.
    pub fn provide_variants_ahead(&mut self, variants: Vec<gamecraft_render::VariantAhead>) {
        self.renderer.provide_variants_ahead(variants);
    }

    /// How the renderer came by the images it built with: how many taken from a result made
    /// ahead and how many a frame made itself (`gamecraft_render::WorldRenderer::image_decodes`).
    pub fn image_decodes(&self) -> gamecraft_render::ImageDecodes {
        self.renderer.image_decodes()
    }

    /// How the renderer came by the models it built: (reads taken from a read made ahead,
    /// reads a frame made itself) (`gamecraft_render::WorldRenderer::model_reads`).
    pub fn model_reads(&self) -> (u64, u64) {
        self.renderer.model_reads()
    }

    /// How the renderer came by the variants of the models it built: (reads taken from a
    /// read made ahead, reads a frame made itself)
    /// (`gamecraft_render::WorldRenderer::variant_reads`).
    pub fn variant_reads(&self) -> gamecraft_render::DecodeCount {
        self.renderer.variant_reads()
    }

    /// The frames' size changed (the window was resized).
    pub fn resize(&mut self, width: u32, height: u32) {
        self.renderer.resize(width, height);
    }

    /// Draws the next picture of the catalog's tiles, if one is asked for
    /// ([`Game::gm_tile_to_draw`]): the prefab alone, as `prefab.picture` describes it, on the
    /// stills renderer, with the files it shows as the live renderer had them handed over.
    /// What it drew is the game's to keep ([`Game::gm_tile_drawn`]).
    #[cfg(not(target_arch = "wasm32"))]
    fn draw_a_tile(&mut self, game: &mut Game) {
        let Some(shot) = game.gm_tile_to_draw() else {
            return;
        };
        let stills = self.stills.get_or_insert_with(|| {
            WorldRenderer::new_for_stills(self.device.clone(), self.queue.clone())
        });
        for path in gamecraft_automation::prefab_assets_of(&shot.world, &shot.prefab) {
            if let Some(bytes) = self.renderer.asset(&path) {
                stills.provide_asset(&path, bytes.to_vec());
            }
        }
        for problem in stills.sync(&shot.world, None) {
            crate::app::tell(&problem);
        }
        let drawn = stills.render(&gamecraft_render::PictureRequest {
            width: shot.size_px,
            height: shot.size_px,
            camera: gamecraft_render::Camera {
                position: shot.camera.position,
                target: shot.camera.target,
                fov_y_deg: shot.camera.fov_y_deg,
            },
            time_s: 0.0,
            shadow_filter: None,
            exposure: None,
        });
        let side = usize::try_from(shot.size_px).unwrap_or(0);
        match drawn {
            Ok(picture)
                if picture.width == shot.size_px
                    && picture.height == shot.size_px
                    && picture.rgba.len() == side * side * 4 =>
            {
                let rgba = gamecraft_render::model::Rgba {
                    width: picture.width,
                    height: picture.height,
                    pixels: picture.rgba,
                };
                if let Some(tile) = game.gm_tile_drawn(&shot, rgba) {
                    self.renderer.set_tile_image(&tile.path, &tile.rgba);
                    self.tiles_given.insert(tile.path.clone());
                }
            }
            Ok(_) => game.gm_tile_failed(&shot),
            Err(why) => {
                crate::app::tell(&format!(
                    "The picture of `{}` for the catalog was not drawn: {why}",
                    shot.prefab
                ));
                game.gm_tile_failed(&shot);
            }
        }
    }

    /// Records a frame of `game` into `target` (a view in its texture's own format); submit
    /// `encoder` afterwards. Returns the renderer's problems that are new since the last frame
    /// (an unknown plant species, ...), as sentences to tell.
    pub fn draw(
        &mut self,
        game: &mut Game,
        target: &wgpu::TextureView,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Result<Vec<String>, RenderError> {
        let (camera, fresh, scene_ms, clock) = self.prepare(game)?;
        if self.waits_for_pipelines(game) {
            self.draw_loading(game, target, encoder)?;
            return Ok(self.told(fresh, scene_ms, clock));
        }
        self.eye = Some(camera.camera.position);
        self.renderer
            .draw_view(&camera, game.time_s(), target, encoder)?;
        // The frame's two halves as the renderer timed them: the scene posed, the commands
        // recorded.
        let timings = self.renderer.last_timings();
        {
            let stages = self.profile.stages();
            stages.pose = timings.pose_ms;
            stages.encode = timings.encode_ms;
        }
        #[cfg(target_arch = "wasm32")]
        if self.loader.is_none()
            && self.renderer.rebuild_count() > 0
            && let Some(plants) = self.kept_plants.take()
        {
            crate::web_plants::settle(plants);
        }
        Ok(self.told(fresh, scene_ms, clock))
    }

    /// The window's frame drawn again into a texture, as `view.screenshot` takes it: the
    /// picture of [`Self::draw`], but not a frame of the window, so none of its time is kept.
    pub fn redraw(
        &mut self,
        game: &mut Game,
        target: &wgpu::TextureView,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Result<Vec<String>, RenderError> {
        let stages = self.profile.stages();
        let kept = *stages;
        let told = self.draw(game, target, encoder);
        *self.profile.stages() = kept;
        told
    }

    /// A frame of `game` not drawn: everything [`Self::draw`] hands the renderer and asks of
    /// the game (the scene synced, the bodies, the shots played, the lights, the interface's
    /// images), then the frame's clock run without drawing
    /// (`WorldRenderer::advance_view`), so the frame drawn after it is the one that would
    /// have followed the frames not drawn. Returns what [`Self::draw`] returns. For a host
    /// that plays before it looks, and for a test that reads the last frame of a walk alone:
    /// a frame costs seconds on a software adapter, this costs the scene's work.
    pub fn advance(&mut self, game: &mut Game) -> Result<Vec<String>, RenderError> {
        let (camera, fresh, scene_ms, clock) = self.prepare(game)?;
        self.eye = Some(camera.camera.position);
        self.renderer.advance_view(&camera, game.time_s())?;
        let timings = self.renderer.last_timings();
        {
            let stages = self.profile.stages();
            stages.pose = timings.pose_ms;
            stages.encode = timings.encode_ms;
        }
        Ok(self.told(fresh, scene_ms, clock))
    }

    /// The cooked far levels and the kept plants of the open project: another folder (a
    /// project opened through the control channel) is given to the renderer before the scene
    /// is prepared or built.
    pub(crate) fn take_far_cache(&mut self, game: &Game) {
        let far_cache = far_level_cache(game);
        if far_cache != self.far_cache {
            self.far_cache = far_cache.clone();
            self.renderer
                .set_far_level_cache(far_level_files(far_cache));
        }
    }

    /// What a frame asks of `game` and hands the renderer before it is drawn or run: the
    /// camera the frame is seen through, the renderer's problems that are new since the
    /// frame before, and the clock of its two halves (the sync's milliseconds, when the rest
    /// began).
    fn prepare(
        &mut self,
        game: &mut Game,
    ) -> Result<(CameraView, Vec<String>, f64, Instant), RenderError> {
        // The stages of the frame being drawn start here; the tick and the wait were said
        // before ([`Self::ticked`], [`Self::waited`]).
        let frame_clock = Instant::now();
        *self.profile.stages() = Stages::default();
        let world = game.display_world();
        self.take_far_cache(game);
        self.renderer.expect_map(game.sheet_to_open());
        self.profile.stages().world = ms_since(frame_clock);
        let clock = Instant::now();
        self.renderer.set_hidden_character(game.hidden_character());
        self.renderer.set_followed_character(game.camera_target());
        self.renderer
            .set_hands(game.session().live().map_or_else(Default::default, |sim| {
                gamecraft_automation::HandsState::all(sim)
                    .into_iter()
                    .map(|(id, hands)| {
                        let switching = hands.switching.map(|(from, to, progress)| {
                            gamecraft_render::held::Switch { from, to, progress }
                        });
                        let active = hands.active;
                        (id, gamecraft_render::held::Hands { active, switching })
                    })
                    .collect()
            }));
        // What the simulation has of the vehicles' wheels: where each is drawn, steered and
        // spun.
        self.renderer
            .set_wheels(game.session().live().map_or_else(Default::default, |sim| {
                sim.vehicles()
                    .filter_map(|id| sim.vehicle(id).ok())
                    .map(|vehicle| {
                        (
                            vehicle.id,
                            vehicle
                                .wheels
                                .iter()
                                .map(gamecraft_render::WheelPose::of)
                                .collect(),
                        )
                    })
                    .collect()
            }));
        // What the simulation has of the vehicles' ring mounts: where each ring and cradle
        // stand.
        self.renderer
            .set_mounts(game.session().live().map_or_else(Default::default, |sim| {
                sim.vehicles()
                    .filter_map(|id| sim.vehicle(id).ok())
                    .map(|vehicle| {
                        (
                            vehicle.id,
                            vehicle
                                .mounts
                                .iter()
                                .flatten()
                                .map(gamecraft_render::MountPose::of)
                                .collect(),
                        )
                    })
                    .filter(
                        |(_, mounts): &(EntityId, Vec<gamecraft_render::MountPose>)| {
                            !mounts.is_empty()
                        },
                    )
                    .collect()
            }));
        // Where the wheels of the run left ruts in soft ground, as the layer stands now.
        self.renderer
            .set_ruts(game.session().live().map(|sim| (sim.ruts(), sim.tick())));
        // The water on the ground and where it is soaked, as the layer stands now: read
        // again only when the layer moved or is another than the one last handed.
        self.renderer
            .follow_runoff(game.session().live().map(|sim| sim.runoff()));
        let (lamps, look) = game.lamps();
        self.renderer.set_lamps(&lamps);
        self.renderer.set_lamp_look(look);
        // The surfaces the echoes of commanded sounds showed, as lights that fade.
        let (reveals, tick) = game.session().live().map_or_else(
            || (Vec::new(), 0),
            |sim| (sim.reveals().collect(), sim.tick()),
        );
        self.renderer.set_reveals(reveals, tick);
        self.renderer.set_natural_heights(
            game.session()
                .current_ground()
                .and_then(|g| g.natural)
                .as_ref(),
        );
        // A streamer that stands nowhere yet (the page's, or one `view.streaming` started
        // before the first frame) stands where the frame's camera does, so the first sync
        // builds the cells round it and not the whole world. A shot's kick turns the view and
        // moves the camera by less than a cell; the frame itself places the streamer exactly.
        if self
            .renderer
            .streaming()
            .is_some_and(|report| report.point.is_none())
        {
            let (width, height) = self.renderer.size();
            let eye = game.camera(f64::from(width) / f64::from(height)).position;
            self.renderer.set_view_point(eye);
        }
        // While the window loads ([`crate::loading`]) the scene stays as it was: the
        // preparation makes its plants in slices, and the frame after it builds.
        let problems = if self.loader.as_ref().is_some_and(|l| !l.builds()) {
            self.problems.clone()
        } else {
            self.renderer.sync(&world, game.heights())
        };
        {
            // The sync as the renderer timed it, and the part that built.
            let timings = self.renderer.last_timings();
            let stages = self.profile.stages();
            stages.sync = timings.sync_ms;
            stages.build = timings.build_ms;
            stages.plants = timings.plants_ms;
        }
        // The page is told how the window streams, when that changed.
        #[cfg(target_arch = "wasm32")]
        self.tell_stream();
        let scene_ms = clock.elapsed().as_secs_f64() * 1000.0;
        let clock = Instant::now();
        let fresh: Vec<String> = problems
            .iter()
            .filter(|p| !self.problems.contains(p))
            .cloned()
            .collect();
        self.problems = problems;
        // What is in flight and what just hit, and what the game master's mode draws over the
        // world (its rings and its ghost), with the same overlay lines.
        let mut effects = game.effects();
        effects.tracers.extend(game.gm_markers(&world));
        self.renderer.set_effects(&effects);
        // The particles of the effects: the runs the engine lists while the world plays, on
        // the clock drawn with; a document's standing emitters, warm, when nothing plays.
        let (runs, particle_clock) = game.particle_runs();
        self.renderer.set_particles(
            &runs,
            particle_clock,
            gamecraft_render::particles::wind_vector(Some(&world.environment)),
        );
        self.renderer
            .set_debug_shapes(game.session().debug_shapes());
        // What the launchers did in the steps: clips, kicks and flashes, on the clock drawn with.
        for shot in game.take_shots() {
            if shot.mount {
                self.renderer
                    .mount_shot(shot.entity, shot.kind, shot.at_s, shot.point, shot.cycle);
            } else {
                self.renderer
                    .shot(shot.entity, shot.kind, shot.at_s, shot.point, shot.cycle);
            }
        }
        self.renderer
            .set_crosshair(game.first_person_view() && game.player().is_some() && game.crosshair());
        let (width, height) = self.renderer.size();
        // The player's latest shot kicks a first-person camera.
        let kick = game
            .player()
            .filter(|_| game.first_person_view())
            .map_or(0.0, |player| {
                self.renderer.recoil_deg(player, game.time_s())
            });
        let camera = game.camera_kicked(f64::from(width) / f64::from(height), kick);
        // What the simulation has of each character's body, for the renderer to pose a model
        // skinned on the canonical skeleton: the stance, and the locomotion from the motion.
        self.renderer.set_bodies(game.bodies());
        // The ground under their feet, as the host finds it under where they stood in the
        // picture before: from the next picture on each foot is on it.
        self.renderer
            .set_feet_ground(game.feet_ground(&self.renderer));
        // The ground under the player's support elbow, as the host finds it under where it
        // stood in the picture before: from the next picture on a lying body's elbows rest
        // on it. One ray a frame, only for a lying first person viewer.
        self.renderer
            .set_elbow_ground(game.elbow_ground(&self.renderer));
        // What the simulation has of the launchers' separable parts: the cover and the bolt
        // held by state, the cases and magazines loose in the world, and the nodes of a
        // weapon's model that are out while their parts are.
        let parts = game.parts();
        self.renderer.set_held_parts(
            parts
                .held
                .iter()
                .map(|(id, held)| {
                    (
                        *id,
                        held.iter()
                            .map(|part| gamecraft_render::HeldPart {
                                node: part.node.clone(),
                                clip: part.clip.clone(),
                            })
                            .collect(),
                    )
                })
                .collect(),
        );
        self.renderer.set_loose_parts(
            parts
                .loose
                .iter()
                .map(|part| gamecraft_render::LoosePart {
                    asset: part.asset.clone(),
                    node: part.node.clone(),
                    position: part.position,
                    rotation: part.rotation,
                    thrown: Some(gamecraft_render::Thrown {
                        entity: part.entity,
                        id: part.id,
                        age_s: part.age_s,
                        socket: part.socket.clone(),
                        outlet: part.outlet,
                        outlet_rotation: part.outlet_rotation,
                    }),
                })
                .collect(),
        );
        self.renderer
            .set_out_nodes(parts.out.iter().cloned().collect());
        // The reloads under way, as the simulation says of them: each weapon tilted and its
        // support hand on the reload, the player's included (`design/held-weapon.md`, *A
        // visible reload*).
        self.renderer.set_reloads(game.reloads());
        // The weapons that are down, as the simulation says of them: low against the chest
        // on a toggle, or low and across while it runs.
        self.renderer.set_down(game.weapon_down());
        // The clips played by name, at the simulation's clock and a fraction of a tick on.
        self.renderer.set_plays(game.plays());
        // What the player carries, held to the eye while the view is through them, kept out
        // of the walls and off the ground: a ray from the camera along the weapon.
        self.renderer.set_held(game.held_from(&camera.camera));
        // What the player looks through, raised: the overlay over the frame and its compass
        // face, drawn after the world (`game/held_view.rs`).
        self.renderer
            .set_held_view(game.held_view_frame(width, height));
        // The interface's palette, text size and language, when the player's settings changed
        // (`design/locale.md`), and its fonts (`design/ui.md`, *Fonts*).
        game.apply_ui(&mut self.renderer);
        game.apply_fonts(&mut self.renderer);
        // The HUD of the chosen profile, over the world and the held view (`design/hud.md`).
        // While the game master directs, the screen's panels stand in the HUD's place
        // (`game/gm.rs`); the character is parked and shows nothing of its own.
        let hud = if game.gm_directing() {
            None
        } else {
            game.hud_frame()
        };
        self.renderer.set_hud(hud);
        // The inventory screen, in the HUD's place while it is open (`game/inventory.rs`).
        self.renderer
            .set_inventory(game.inventory_frame(width, height));
        // The menu, in the HUD's place while one is open (`game/menu.rs`).
        self.renderer.set_menu(game.menu_frame(width, height));
        // The game master's screen over them all, at the edges of the picture: a tile of its
        // catalog that was still a glyph may get its picture this frame (one is drawn a
        // frame, [`Self::draw_a_tile`]), and what was drawn is given to the renderer once.
        #[cfg(not(target_arch = "wasm32"))]
        self.draw_a_tile(game);
        let panels = game.gm_panels(width, height);
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(panels) = &panels {
            for path in panels.images() {
                if !self.tiles_given.contains(&path)
                    && let Some(tile) = game.gm_tile_pixels(&path)
                {
                    self.renderer.set_tile_image(&path, &tile);
                    self.tiles_given.insert(path);
                }
            }
        }
        self.renderer.set_panels(panels);
        // The game master's badges over the characters in view, and their lines.
        self.renderer
            .set_overlay(game.gm_overlay(&world, width, height));
        // The map screen, over everything: the sheet, its notes and tools, the compass laid on
        // it (`game/map.rs`); the renderer's knowledge of the sheet's image sets the view.
        let map = game.map_frame(width, height, &mut |image| self.renderer.image_size(image));
        self.renderer.set_map(map);
        Ok((camera, fresh, scene_ms, clock))
    }

    /// The renderer's problems of the frame that are told once each (an image of the view it
    /// cannot draw, a font's): added to `fresh`. Keeps the frame's timings: the sync's
    /// `scene_ms`, and the rest until now.
    fn told(&mut self, mut fresh: Vec<String>, scene_ms: f64, clock: Instant) -> Vec<String> {
        // An image of the view the renderer cannot draw is told once, like a sync problem.
        if let Some(problem) = self.renderer.held_view_problem() {
            if self.held_view_told.as_deref() != Some(problem) {
                self.held_view_told = Some(problem.to_string());
                fresh.push(problem.to_string());
            }
        } else {
            self.held_view_told = None;
        }
        if let Some(problem) = self.renderer.map_problem() {
            if self.map_told.as_deref() != Some(problem) {
                self.map_told = Some(problem.to_string());
                fresh.push(problem.to_string());
            }
        } else {
            self.map_told = None;
        }
        // The interface's fonts (`design/ui.md`, *Fonts*), each sentence once: a file not
        // handed over or refused, and a character the pack's font lacked.
        for sentence in self
            .renderer
            .font_problems()
            .iter()
            .chain(self.renderer.font_notes())
        {
            if self.font_told.insert(sentence.clone()) {
                fresh.push(sentence.clone());
            }
        }
        let rest_ms = ms_since(clock);
        self.timings = (scene_ms, rest_ms);
        // The stages are parts of the frame, one after the other. The rest ran on while the
        // scene was posed and its commands recorded, which are stages of their own; and what
        // the frame handed the renderer before the sync belongs with the world as shown.
        let stages = self.profile.stages();
        stages.frame = (rest_ms - stages.pose - stages.encode).max(0.0);
        stages.world += (scene_ms - stages.sync).max(0.0);
        fresh
    }

    /// How many times the scene was built: a walk moves characters without a rebuild.
    pub fn rebuild_count(&self) -> u64 {
        self.renderer.rebuild_count()
    }

    /// How many terrain chunks were uploaded since the view was made: a count for tests of
    /// what a build kept for the streamer's sake.
    pub fn terrain_chunk_uploads(&self) -> u64 {
        self.renderer.terrain_chunk_uploads()
    }

    /// What the latest frame played for the locomotion of every character it posed by a graph
    /// ([`WorldRenderer::locomotion_of_all`]): what the control hands the host for
    /// `graph.state`. Nothing before the first frame.
    pub fn played(&self) -> BTreeMap<EntityId, LocomotionReport> {
        self.renderer.locomotion_of_all()
    }
}
