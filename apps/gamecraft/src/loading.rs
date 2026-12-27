//! The window's loading screen (`docs/design/hud.md`, *Loading screens*): what the window
//! shows while a world opens, a session is joined or the scene is built whole again, and how
//! it keeps pumping its events meanwhile.
//!
//! Opening a world used to build its whole scene in the first frame: Spoilbank's 560 plants
//! and the plan of its far levels held the window for about twenty seconds, and it showed
//! nothing. Now a frame that would build the scene whole begins a preparation instead
//! ([`gamecraft_render::WorldRenderer::begin_preparation`]): each frame makes plants for at
//! most [`SLICE_MS`] ([`GameView::load_step`]), draws the loading screen and goes back to the
//! event loop, while the machine's threads generate; when every plant is made, the next
//! frame's sync builds the scene from what was made, which is what a whole build at once
//! draws. The window is never held longer than a slice (and one plant, where there are no
//! threads), and the build after the preparation.
//!
//! The stages ([`Stage`]): `connect` and `snapshot` while a session is joined, `files` while
//! the world's model files are read, `plan` and `plants` while the plants' levels are made,
//! `scene` while the scene is built. A first open and a load a menu began
//! ([`Game::loading_begins`]) show the screen at once; a whole rebuild of a world that is
//! shown already keeps the old picture for [`SHOW_AFTER_MS`] and shows the screen only when
//! it takes longer. What loading is, is the window's: `view.loading` reads it
//! ([`GameView::loading_state`]), never the world's.
//!
//! While cells are streamed (the page's default) the preparation makes the plants of the cells
//! round the start alone, and the screen goes when they and the ground there are drawn: the
//! whole round at a first open, at a start later on what lies within [`START_NEAR_M`]. Files
//! that do not come hold it no longer than [`FILES_PATIENCE_MS`].
//!
//! A failure shows its sentence on the screen with a Back button (a click on it, Escape or
//! Enter, or `view.loading {back: true}`): a join that failed is left, a build that failed is
//! built whole at once as before.

use crate::game::Game;
use crate::view::GameView;
use gamecraft_project::loading::{Progress, Stage, Tracker};
use gamecraft_project::locale::Translate;
use gamecraft_render::loading::LoadingFrame;
use gamecraft_render::{Build, PrepareStage, Preparing, RenderError};
use serde_json::{Value, json};
use web_time::Instant;

/// How long a frame makes plants before it draws: the window pumps its events at least this
/// often, and one plant's generation more, while a world loads.
pub const SLICE_MS: f64 = 12.0;
/// The most a window lengthens a slice to, for its pictures to cost no more than
/// [`PICTURES_SHARE`] of the loading: the bar still moves ten times a second.
pub const LONG_SLICE_MS: f64 = 100.0;
/// The share of a loading its pictures may take.
pub const PICTURES_SHARE: f64 = 0.05;
/// A whole rebuild of a world that is shown already keeps the old picture this long before
/// the loading screen comes.
pub const SHOW_AFTER_MS: f64 = 250.0;

/// How near the player everything must be there before the loading screen goes, metres on the
/// ground, while cells are streamed: what is farther comes in while the game is played.
pub const START_NEAR_M: f64 = 500.0;
/// How long a loading waits for the world's files without one coming in: then the game goes on
/// without them, and they are shown when they come.
pub const FILES_PATIENCE_MS: f64 = 20_000.0;

/// Why the window loads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// A world opens: nothing was drawn of it yet.
    Open,
    /// A world that is shown is built whole again.
    Rebuild,
    /// A session is joined.
    Join,
    /// A game starts: Play on its start menu, `--play`, or a restart that takes a while.
    Start,
}

impl Cause {
    fn id(self) -> &'static str {
        match self {
            Cause::Open => "open",
            Cause::Rebuild => "rebuild",
            Cause::Join => "join",
            Cause::Start => "start",
        }
    }
}

/// A loading going on: its stages, its clock and why it began.
#[derive(Clone, Debug)]
pub struct Loader {
    tracker: Tracker,
    started: Instant,
    cause: Cause,
    /// Whether a preparation of the scene was begun.
    preparing: bool,
    /// Whether the preparation is over: the next frame builds the scene.
    ready: bool,
    /// Whether the scene is built and its pipelines are waited for.
    compiling: bool,
    /// Whether a frame was made ready with the scene built, under the loading screen: what a
    /// character holds and how it stands is told after a scene is built and in its place a
    /// frame later.
    settled: bool,
    /// The most milliseconds one frame's slice took, and how many slices there were.
    longest_slice_ms: f64,
    slices: u64,
    /// How many files the window had read before those of this loading.
    files_before: Option<u64>,
    /// How many files were in, and since when ([`Loader::elapsed_ms`]); `None` before they were
    /// waited for.
    files_came: Option<(u64, f64)>,
    /// Whether the files that are still out are not waited for any more.
    files_given_up: bool,
    /// The stages of a build that was not foreseen ([`Loader::start_alone`]).
    unforeseen: Vec<Stage>,
}

impl Loader {
    /// A loading for `cause`, beginning now.
    pub fn new(cause: Cause) -> Loader {
        let stages: &[Stage] = match cause {
            Cause::Join => &[
                Stage::Connect,
                Stage::Snapshot,
                Stage::Plan,
                Stage::Plants,
                Stage::Scene,
                Stage::Pipelines,
            ],
            Cause::Open => &[
                Stage::Files,
                Stage::Plan,
                Stage::Plants,
                Stage::Scene,
                Stage::Pipelines,
            ],
            Cause::Rebuild => &[Stage::Plan, Stage::Plants, Stage::Scene, Stage::Pipelines],
            Cause::Start => &[
                Stage::Start,
                Stage::Files,
                Stage::Plan,
                Stage::Plants,
                Stage::Scene,
                Stage::Pipelines,
            ],
        };
        Loader {
            tracker: Tracker::new(stages),
            started: Instant::now(),
            cause,
            preparing: false,
            ready: false,
            compiling: false,
            settled: false,
            longest_slice_ms: 0.0,
            slices: 0,
            files_before: None,
            files_came: None,
            files_given_up: false,
            unforeseen: Vec::new(),
        }
    }

    /// A game starts in a world that is built: nothing is known to come after its commands, so
    /// they are the whole bar and it says what their count says. A build that follows all the
    /// same goes on from where that bar was last shown and fills the rest
    /// ([`Loader::report`]), so the bar never moves back. What is left for it can be little: a
    /// start last shown at 95 % leaves the build the last 5 %.
    pub fn start_alone(&mut self) {
        let after = |stage: &Stage| *stage > Stage::Start;
        self.unforeseen = self
            .tracker
            .stages()
            .iter()
            .copied()
            .filter(after)
            .collect();
        for stage in &self.unforeseen {
            self.tracker.leave_out(*stage);
        }
    }

    /// Whether it reads the game of a window that has just opened, and nothing else yet.
    fn reads_the_game(&self) -> bool {
        self.tracker.progress().stage == Stage::Project
    }

    /// Goes on where `before` was: the bar never moves back, and the tips keep their turns.
    fn go_on_from(&mut self, before: &Loader) {
        let fraction = before.tracker.progress().fraction;
        self.tracker = self.tracker.clone().beginning_at(fraction);
        self.started = before.started;
    }

    /// Milliseconds since it began.
    pub fn elapsed_ms(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1000.0
    }

    /// Whether the next frame builds the scene, or built it and asks whether its pipelines are
    /// there.
    pub(crate) fn builds(&self) -> bool {
        self.ready && !self.compiling
    }

    /// Why it loads.
    pub fn cause(&self) -> Cause {
        self.cause
    }

    /// Whether the loading screen is drawn: at once for an open or a join, after
    /// [`SHOW_AFTER_MS`] for a rebuild, and always once it failed.
    pub fn shows(&self) -> bool {
        self.cause != Cause::Rebuild || self.failed() || self.elapsed_ms() >= SHOW_AFTER_MS
    }

    /// Loading is at `stage`, `done` of `total`.
    pub fn report(&mut self, stage: Stage, done: u64, total: u64) {
        let elapsed = self.elapsed_ms();
        if self.unforeseen.contains(&stage) {
            let mut stages = std::mem::take(&mut self.unforeseen);
            stages.retain(|s| *s >= stage);
            let shown = self.tracker.progress().fraction;
            self.tracker = Tracker::new(&stages).beginning_at(shown);
        }
        self.tracker.report(stage, done, total, elapsed);
    }

    /// The world's files: `files_in` were read and `files_out` were not. The files read before
    /// this loading, `before`, are not its own.
    pub fn read_files(&mut self, (files_in, files_out): (u64, u64), before: u64) {
        let before = *self.files_before.get_or_insert(before);
        let done = files_in.saturating_sub(before);
        self.report(Stage::Files, done, done.saturating_add(files_out));
    }

    /// Whether the files that are still out are waited for at `elapsed_ms`: until none came for
    /// [`FILES_PATIENCE_MS`]. Given up once, they are for good.
    fn waits_for_files(&mut self, files_in: u64, elapsed_ms: f64) -> bool {
        let since = match self.files_came {
            Some((came, since)) if came == files_in => since,
            _ => elapsed_ms,
        };
        self.files_came = Some((files_in, since));
        if !self.files_given_up && elapsed_ms - since >= FILES_PATIENCE_MS {
            self.files_given_up = true;
            crate::app::tell(&format!(
                "No file of the world came in for {} seconds: the game goes on without those \
                 that are missing, and shows them when they come",
                FILES_PATIENCE_MS / 1000.0
            ));
        }
        !self.files_given_up
    }

    /// The renderer's preparation is where `p` says.
    pub fn prepared(&mut self, p: Preparing) {
        match p.stage {
            PrepareStage::Plan => self.report(Stage::Plan, p.done, p.total),
            PrepareStage::Plants => self.report(Stage::Plants, p.done, p.total),
            PrepareStage::Uploads => self.report(Stage::Scene, p.done, p.total),
            PrepareStage::Ready => {
                self.report(Stage::Scene, 0, 0);
                self.ready = true;
            }
        }
    }

    /// Loading failed, for the reason `why`.
    pub fn fail(&mut self, why: &str) {
        let elapsed = self.elapsed_ms();
        self.tracker.fail(why, elapsed);
    }

    /// Whether it failed.
    pub fn failed(&self) -> bool {
        self.tracker.progress().error.is_some()
    }

    /// Where it is.
    pub fn progress(&self) -> Progress {
        let mut p = self.tracker.progress().clone();
        p.elapsed_ms = self.elapsed_ms();
        p
    }

    /// A slice of `ms` milliseconds was made.
    fn sliced(&mut self, ms: f64) {
        self.slices = self.slices.saturating_add(1);
        if ms.is_finite() {
            self.longest_slice_ms = self.longest_slice_ms.max(ms);
        }
    }
}

/// What a frame does while the window loads ([`GameView::load_step`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadStep {
    /// Nothing loads: the frame is drawn as ever.
    Idle,
    /// Loading, but the old picture stays a little longer (a short rebuild): the frame is
    /// drawn without bringing the scene level with the world.
    Hold,
    /// The loading screen is drawn in the frame's place.
    Screen,
}

/// What the window's game says of a join in progress.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Joining {
    /// The connection is being made.
    Connecting,
    /// Seated, the world not received yet.
    Receiving,
    /// Refused or lost, with why.
    Failed(String),
}

impl GameView {
    /// One frame's work of loading, before the frame is drawn: whether the window is joining
    /// a session (`joining`), how many of the world's model files are in out of how many
    /// (`files`), and else whether the next sync would build the scene whole; then the
    /// plants of the preparation, for at most [`SLICE_MS`]. Says what the frame draws.
    pub fn load_step(
        &mut self,
        game: &Game,
        joining: Option<Joining>,
        files: (u64, u64),
    ) -> LoadStep {
        self.compile_ahead(game);
        // A join that follows the reading of the game of a window that has just opened (`--net`
        // with a project, `App::take_game`): the reading's loader gives way to the join's, and
        // the bar goes on from where the reading stood. Kept, it would be a screen of the cause
        // `open`: Escape is Back on a join's only ([`Self::loading_has_back`]), and a refusal
        // fails a join's only.
        if joining.is_some() && self.loader.as_ref().is_some_and(Loader::reads_the_game) {
            let reading = self.loader.take();
            let mut join = self.new_loader(Cause::Join);
            if let Some(reading) = reading {
                join.go_on_from(&reading);
            }
            self.loader = Some(join);
        }
        // A join: its stages until the world is received, then the build as for an open.
        match joining {
            Some(Joining::Connecting) => {
                let loader = self.loader_for(Cause::Join);
                loader.report(Stage::Connect, 0, 0);
                return LoadStep::Screen;
            }
            Some(Joining::Receiving) => {
                let loader = self.loader_for(Cause::Join);
                loader.report(Stage::Snapshot, 0, 0);
                return LoadStep::Screen;
            }
            Some(Joining::Failed(why)) => {
                if let Some(loader) = self.loader.as_mut()
                    && loader.cause() == Cause::Join
                {
                    loader.fail(&why);
                }
            }
            None => {}
        }
        if self.loader.as_ref().is_some_and(Loader::failed) {
            return LoadStep::Screen;
        }
        // A row of a menu loaded a world: the screen comes at once, whatever is shown now. A
        // session it joined has its own loading.
        let menu_loads = game.menu_loads();
        if menu_loads != self.menu_loads {
            self.menu_loads = menu_loads;
            if self
                .loader
                .as_ref()
                .is_none_or(|l| l.cause() != Cause::Join)
            {
                self.loader = Some(self.new_loader(Cause::Open));
            }
        }
        // A game starts: its commands run a slice at a frame, in the game's own part of it.
        if let Some((done, total)) = game.start_progress() {
            if !self.starting() {
                self.renderer_mut().cancel_preparation();
                let opening = self.loader.take().filter(Loader::reads_the_game);
                let mut loader = self.new_loader(Cause::Start);
                if let Some(opening) = opening {
                    loader.go_on_from(&opening);
                }
                if self.rebuild_count() > 0 && files.1 == 0 {
                    loader.start_alone();
                }
                self.loader = Some(loader);
            }
            if let Some(loader) = self.loader.as_mut() {
                loader.report(Stage::Start, done, total);
            }
            return LoadStep::Screen;
        }
        // The scene is built: its pipelines, counted, until the last one is there.
        if let (Some(loader), Some(compiler)) = (self.loader.as_mut(), self.compiler.as_ref())
            && loader.compiling
        {
            let (done, total) = compiler.progress();
            loader.report(Stage::Pipelines, done, total);
            if !compiler.is_done() {
                return LoadStep::Screen;
            }
            // The frame asks for the list again: what it finds missing yet is waited for too.
            loader.compiling = false;
            return LoadStep::Idle;
        }
        // The world's files, before anything of it is built: a first open waits for them,
        // so it opens on the whole picture.
        let first = self.rebuild_count() == 0;
        if files.1 > 0 && (first || self.loader.is_some()) {
            let loader = self.loader_for(Cause::Open);
            if loader.waits_for_files(files.0, loader.elapsed_ms()) {
                loader.read_files(files, if first { 0 } else { files.0 });
                return if loader.shows() {
                    LoadStep::Screen
                } else {
                    LoadStep::Hold
                };
            }
        }
        // The preparation is over: this frame's sync builds the scene from what it made.
        if self.loader.as_ref().is_some_and(|l| l.ready) {
            self.now_builds();
            return LoadStep::Idle;
        }
        // The kept plants are in the folder of the project's far levels: the preparation
        // reads them.
        self.take_far_cache(game);
        let preparing = self.loader.as_ref().is_some_and(|l| l.preparing);
        if !preparing {
            // Streamed, a loading is for the cells round where the player is to be; without one
            // the frames bring cells in by their own budgets.
            let streamed = self.renderer_mut().is_streaming();
            let placed = streamed && self.place_start(game, first);
            let (build, _) = self.foretell(game);
            if (build != Build::Scene && !placed) || self.given_up_on(game) {
                // A loader that waited for files or a join and finds nothing dear to build.
                self.now_builds();
                return LoadStep::Idle;
            }
            if streamed && !first && self.loader.is_none() {
                return LoadStep::Idle;
            }
            // Only a scene that is due is prepared: a frame of play shows no world for it.
            // What a played world uploads for a thing that came into it is no loading.
            let world = game.display_world();
            let loads = first || self.loader.is_some();
            let renderer = self.renderer_mut();
            let begun = if loads {
                renderer.begin_preparation(&world)
            } else {
                renderer.begin_preparation_in_play(&world)
            };
            // Without a plant to make, the cells that come in are a build long enough to show
            // the screen for.
            if begun.stage == PrepareStage::Ready && !placed {
                self.now_builds();
                return LoadStep::Idle;
            }
            let cause = if self.rebuild_count() == 0 {
                Cause::Open
            } else {
                Cause::Rebuild
            };
            let loader = self.loader_for(cause);
            loader.preparing = true;
            // A stage with no plant to make is not gone through.
            for (stage, plants) in [
                (Stage::Plan, begun.plan_total),
                (Stage::Plants, begun.plants_total),
            ] {
                if plants == 0 {
                    loader.tracker.leave_out(stage);
                }
            }
            loader.prepared(begun);
        }
        let clock = Instant::now();
        let slice_ms = self.slice_ms();
        let renderer = self.renderer_mut();
        let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            renderer.prepare_some(&mut || clock.elapsed().as_secs_f64() * 1000.0 < slice_ms)
        }));
        let ms = clock.elapsed().as_secs_f64() * 1000.0;
        let Some(loader) = self.loader.as_mut() else {
            return LoadStep::Idle;
        };
        loader.sliced(ms);
        match made {
            Ok(p) => loader.prepared(p),
            Err(_) => {
                loader.fail(
                    "The scene could not be prepared: an internal error (a bug) while the \
                     plants were made. Back builds it at once, as before.",
                );
            }
        }
        if loader.shows() {
            LoadStep::Screen
        } else {
            LoadStep::Hold
        }
    }

    /// One frame of a window whose game is still being read ([`crate::opening`]): `done` of
    /// `total` of it, and why it cannot be opened once that is known. The pipelines every
    /// frame draws with are compiled meanwhile. The loading of the game that comes goes on
    /// from here.
    pub fn open_step(&mut self, (done, total): (u64, u64), failed: Option<&str>) -> LoadStep {
        if let Some(mut compiler) = self.compiler.take() {
            compiler.ask(self.renderer_mut().pipelines_ahead(None));
            compiler.slice();
            self.compiler = Some(compiler);
        }
        let loader = self.loader_for(Cause::Open);
        loader.report(Stage::Project, done, total);
        if let Some(why) = failed {
            loader.fail(why);
        }
        LoadStep::Screen
    }

    /// How long the next slice of a loading may be, milliseconds: [`SLICE_MS`], and longer in
    /// a window whose pictures cost more than [`PICTURES_SHARE`] of that
    /// ([`Self::screen_took`]), while its loading screen shows.
    pub fn slice_ms(&self) -> f64 {
        let shows = self.loader.as_ref().is_some_and(Loader::shows);
        // A page has slices of its own (`App::load_between_frames`).
        if !shows || cfg!(target_arch = "wasm32") {
            return SLICE_MS;
        }
        let work = self.screen_ms * (1.0 - PICTURES_SHARE) / PICTURES_SHARE;
        work.clamp(SLICE_MS, LONG_SLICE_MS)
    }

    /// The window drew its loading screen and presented it in `ms` milliseconds.
    pub fn screen_took(&mut self, ms: f64) {
        self.screen_ms = if ms.is_finite() { ms.max(0.0) } else { 0.0 };
    }

    /// The next loading's bar goes on from `fraction`: what the page's card showed of its files
    /// before there was a window ([`crate::files_bar`]).
    pub fn loading_goes_on_from(&mut self, fraction: f64) {
        self.bar_so_far = Some(fraction);
    }

    /// A loading for `cause`, on from the page's bar when it is the first
    /// ([`Self::loading_goes_on_from`]).
    fn new_loader(&mut self, cause: Cause) -> Loader {
        let mut loader = Loader::new(cause);
        if let Some(fraction) = self.bar_so_far.take() {
            loader.tracker = loader.tracker.beginning_at(fraction);
            // Its files are in: a share for them would be a jump.
            loader.tracker.leave_out(Stage::Files);
        }
        match self.compiler.as_mut() {
            Some(compiler) => compiler.begin(),
            None => loader.tracker.leave_out(Stage::Pipelines),
        }
        loader
    }

    /// Compiles the pipelines beside the frames from now on ([`crate::pipelines`]), on
    /// `threads` threads, or in slices of the frames with none: the first picture is the
    /// loading screen and comes at once, a stage of it counts the pipelines the world can come
    /// to need, and what a frame of the game lacks all the same is counted. For a window; without it a frame compiles what it needs and is whole.
    pub fn compile_beside(&mut self, threads: usize, queue: wgpu::Queue) {
        self.renderer_mut().set_leave_out_uncompiled(true);
        self.compiler = Some(crate::pipelines::Compiler::new(threads, queue));
    }

    /// Asks for the pipelines of the world as far as its files say, when more of them came,
    /// and gives a compiler without threads its slice.
    fn compile_ahead(&mut self, game: &Game) {
        let Some(mut compiler) = self.compiler.take() else {
            return;
        };
        let files = self.renderer_mut().assets_revision();
        if self.asked_at.is_none() {
            compiler.ask(self.renderer_mut().pipelines_ahead(None));
        }
        if self.asked_at != Some(files) {
            self.asked_at = Some(files);
            let world = game.display_world();
            compiler.ask(self.renderer_mut().pipelines_ahead(Some(&world)));
        }
        compiler.slice();
        self.compiler = Some(compiler);
    }

    /// The scene is built by the frame that comes. Without a compiler that ends the loading;
    /// with one the frame sees whether the pipelines are there
    /// ([`GameView::waits_for_pipelines`]).
    fn now_builds(&mut self) {
        match self.loader.as_mut() {
            Some(loader) if self.compiler.is_some() => loader.ready = true,
            Some(_) => self.finish_loading(),
            None => {}
        }
    }

    /// Whether the frame shows the loading screen for want of a pipeline, asked once the scene
    /// is level with the world: a world that is shown for the first time or was loaded waits
    /// for all it can come to need, and so does one whose quality changed, which draws with
    /// other pipelines. What else a played world lacks is compiled behind it. A scene that was
    /// built under the loading screen gets a frame there besides, to settle in
    /// ([`Loader::settled`]).
    pub(crate) fn waits_for_pipelines(&mut self, game: &Game) -> bool {
        if self.compiler.is_none() {
            return false;
        }
        let loading = self.loader.is_some();
        if loading && !self.loader.as_ref().is_some_and(Loader::builds) {
            // A short rebuild keeps the picture there is, if there is one.
            return !self.world_shown;
        }
        let whole = loading || !self.world_shown || self.quality_changed;
        let settles = self
            .loader
            .as_ref()
            .is_some_and(|l| l.shows() && !l.settled);
        if !settles && self.pipelines_missing(game, whole).is_empty() {
            let late = self.renderer_mut().take_pipelines_waited_for();
            if let Some(compiler) = self.compiler.as_mut() {
                compiler.ask_late(late);
                compiler.play();
            }
            self.finish_loading();
            self.world_shown = true;
            self.quality_changed = false;
            return false;
        }
        let jobs = self.pipelines_missing(game, true);
        let cause = if self.world_shown {
            Cause::Rebuild
        } else {
            Cause::Open
        };
        // The loading first: the count begins with it.
        let loader = self.loader_for(cause);
        if !loading {
            // Nothing else is to be done in it, so the bar is the pipelines'.
            for stage in Stage::ALL {
                if stage != Stage::Pipelines {
                    loader.tracker.leave_out(stage);
                }
            }
        }
        loader.ready = true;
        loader.compiling = true;
        loader.settled = true;
        if let Some(compiler) = self.compiler.as_mut() {
            compiler.ask(jobs);
            let (done, total) = compiler.progress();
            self.loader_for(cause).report(Stage::Pipelines, done, total);
        }
        true
    }

    /// The pipelines that are not compiled of what every frame draws with, or of the `whole`
    /// world and all it can come to need; without those that were given up.
    fn pipelines_missing(
        &mut self,
        game: &Game,
        whole: bool,
    ) -> Vec<gamecraft_render::PipelineJob> {
        let world = whole.then(|| game.display_world());
        let mut jobs = self.renderer_mut().pipelines_ahead(world.as_ref());
        if let Some(compiler) = &self.compiler {
            jobs.retain(|job| !compiler.gave_up(job));
        }
        jobs
    }

    /// The pipelines as `view.stats` says them: how many of those listed for the world since
    /// it was last loaded are compiled, and how many a frame of the game needed before they
    /// were, since the window opened (`late`: it came late by the compile, or left out the
    /// smoke or the rain; `late_names` says which).
    pub(crate) fn pipelines_json(&self) -> Value {
        let Some(compiler) = &self.compiler else {
            return json!({"compiled": 0, "listed": 0, "late": 0, "late_names": []});
        };
        let (compiled, listed) = compiler.progress();
        json!({
            "compiled": compiled,
            "listed": listed,
            "late": compiler.late(),
            "late_names": compiler.late_names(),
        })
    }

    /// The loading going on, or one for `cause` begun now.
    fn loader_for(&mut self, cause: Cause) -> &mut Loader {
        let loader = match self.loader.take() {
            Some(loader) => loader,
            None => self.new_loader(cause),
        };
        self.loader.insert(loader)
    }

    /// Streamed, stands the view where the player is to be and says whether the next sync
    /// builds cells for it: every one of the round when a world opens, and when a game starts
    /// those within [`START_NEAR_M`] that are missing.
    fn place_start(&mut self, game: &Game, first: bool) -> bool {
        let Some(cause) = self
            .loader
            .as_ref()
            .map(Loader::cause)
            .or(first.then_some(Cause::Open))
        else {
            return false;
        };
        let (width, height) = self.renderer_mut().size();
        let eye = game.camera(f64::from(width) / f64::from(height)).position;
        if cause == Cause::Start && !first {
            return self.renderer_mut().bring_near(eye, START_NEAR_M);
        }
        self.renderer_mut().set_view_point(eye);
        true
    }

    /// Loading is over: what it was is kept for `view.loading` ([`Self::loading_state`]).
    fn finish_loading(&mut self) {
        if let Some(mut loader) = self.loader.take() {
            let elapsed = loader.elapsed_ms();
            loader.tracker.finish(elapsed);
            self.last_loading = Some(loader);
        }
    }

    /// Whether loading this world was given up (Back on a failed build): it is built at once.
    fn given_up_on(&self, game: &Game) -> bool {
        self.given_up == Some(game.session().revision())
    }

    /// Back: a join is left and its screen goes, and a build that failed is given up and built
    /// at once as before. False when there is nothing to go back from ([`Self::loading_has_back`]).
    ///
    /// A join that did not fail is left all the same. A server can take a connection and its
    /// handshake and then say nothing: the link's reader waits for ever and nothing clocks the
    /// hello, so its screen would stand for ever, with every key nobody's behind it
    /// ([`Game::behind_the_screen`]). Escape is Back there, through this way.
    pub fn loading_back(&mut self, game: &mut Game) -> bool {
        let Some(loader) = self.loader.as_ref() else {
            return false;
        };
        let joining = loader.cause() == Cause::Join;
        if !loader.failed() && !joining {
            return false;
        }
        if joining {
            if let Err(e) = game.leave() {
                crate::app::tell(&format!("Leaving the session from its loading screen: {e}"));
            }
        } else {
            self.given_up = Some(game.session().revision());
        }
        self.renderer_mut().cancel_preparation();
        self.loader = None;
        true
    }

    /// Whether Back does something now ([`Self::loading_back`]): a loading that failed, or the
    /// screen of a join, which is left. An opening and a start have no Back.
    pub fn loading_has_back(&self) -> bool {
        self.loader
            .as_ref()
            .is_some_and(|l| l.failed() || l.cause() == Cause::Join)
    }

    /// Whether a failed loading shows its Back button.
    pub fn loading_failed(&self) -> bool {
        self.loader.as_ref().is_some_and(Loader::failed)
    }

    /// Whether what loads is a game that starts: its ticks wait ([`Game::hold_ticks`]).
    pub fn starting(&self) -> bool {
        self.loader
            .as_ref()
            .is_some_and(|l| l.cause() == Cause::Start)
    }

    /// Whether the loading screen is over a world the player has not seen yet: one that opens,
    /// a session that is joined, or a game that starts ([`Game::hold_input`]). Not a rebuild
    /// of a world that is shown already: its old picture stays and the player goes on under
    /// it, and when its screen comes the world is the one they know.
    pub fn loading_unseen(&self) -> bool {
        self.loader
            .as_ref()
            .is_some_and(|l| l.cause() != Cause::Rebuild)
    }

    /// Whether the window is loading.
    pub fn loading(&self) -> bool {
        self.loader.is_some()
    }

    /// Whether the loading has work of its own to go on with before its next frame: a start's
    /// commands or the preparation, and not a wait for files or a session, nor the build,
    /// which comes after a frame that says so.
    pub fn has_loading_work(&self) -> bool {
        self.loader.as_ref().is_some_and(|l| {
            let stages = [Stage::Start, Stage::Plan, Stage::Plants, Stage::Scene];
            !l.ready && !l.failed() && stages.contains(&l.tracker.progress().stage)
        })
    }

    /// What `view.loading` answers: `{loading, stage, done, total, fraction, elapsed_ms,
    /// error, cause, shown, slices, longest_slice_ms, screen, problems}`; after a loading,
    /// the last one's end with `loading` false.
    pub fn loading_state(&self, game: &Game) -> Value {
        let catalog = game.session().loading_screens();
        let (mut out, loader) = match (&self.loader, &self.last_loading) {
            (Some(l), _) => (l.progress().to_json(true), Some(l)),
            (None, Some(l)) => (l.progress().to_json(false), Some(l)),
            (None, None) => (Progress::default().to_json(false), None),
        };
        if let Value::Object(map) = &mut out {
            map.insert(
                "cause".into(),
                loader.map_or(Value::Null, |l| json!(l.cause().id())),
            );
            map.insert(
                "shown".into(),
                json!(self.loader.as_ref().is_some_and(Loader::shows)),
            );
            map.insert("slices".into(), json!(loader.map_or(0, |l| l.slices)));
            map.insert(
                "longest_slice_ms".into(),
                json!(loader.map_or(0.0, |l| l.longest_slice_ms)),
            );
            map.insert("screen".into(), json!(catalog.chosen(None).id));
            map.insert("problems".into(), json!(catalog.problems));
        }
        out
    }

    /// The loading screen of `game` for the loading going on, as it is drawn now.
    pub fn loading_frame(&self, game: &Game) -> Option<LoadingFrame> {
        let loader = self.loader.as_ref()?;
        let (progress, failed, closes) = {
            let mut progress = loader.progress();
            // A join's screen can be left, by Escape and, when a pad is in use, by its Back
            // button (`Self::loading_back`); the screen says so through its own document
            // (`loading.leave`). A failure says so with its button, an opening and a start
            // cannot be left.
            if loader.cause() == Cause::Join && !loader.failed() {
                let texts = game.session().catalog_texts();
                progress.leaving = Some(crate::pad::leave_names(game.pad_in_use(), &|key| {
                    texts.text(key, &[])
                }));
            }
            (progress, loader.failed(), loader.reads_the_game())
        };
        let mut frame = frame_of(game, &progress);
        if failed && closes {
            // There is nothing to go back to.
            let texts = game.session().catalog_texts();
            let close = gamecraft_project::loading::CLOSE_KEY;
            frame.back = gamecraft_project::locale::Translate::text(&texts, close, &[]);
        }
        Some(frame)
    }

    /// What the last loading screen could not draw (an image that is not there), and what is
    /// wrong with the fonts.
    pub fn loading_problems(&mut self) -> Vec<String> {
        let renderer = self.renderer_mut();
        let mut problems = renderer.ui_problems().to_vec();
        problems.extend(renderer.font_problems().iter().cloned());
        problems
    }

    /// Draws the loading screen into `target` instead of the frame.
    pub fn draw_loading(
        &mut self,
        game: &mut Game,
        target: &wgpu::TextureView,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Result<(), RenderError> {
        let frame = self.loading_frame(game);
        game.menu_under_screen();
        let renderer = self.renderer_mut();
        game.apply_ui(renderer);
        game.apply_fonts(renderer);
        // The map's sheet comes along with the frames of the loading screen, which does not
        // wait for it: no stage of its own.
        renderer.expect_map(game.sheet_to_open());
        renderer.set_loading(frame);
        let drawn = renderer.draw_loading(target, encoder);
        renderer.set_loading(None);
        drawn
    }
}

/// The loading screen of `game`'s project for `progress`: its pack's `default`, else the
/// engine's, in the language in use, under the game's name.
pub fn frame_of(game: &Game, progress: &Progress) -> LoadingFrame {
    let screen = game.session().loading_screen(None);
    let texts = game.session().catalog_texts();
    LoadingFrame::of(screen, progress, &game.game_name(), &texts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rebuild_keeps_the_old_picture_until_the_threshold_and_an_open_shows_at_once() {
        let open = Loader::new(Cause::Open);
        assert!(open.shows());
        let mut rebuild = Loader::new(Cause::Rebuild);
        assert!(
            !rebuild.shows(),
            "a rebuild shows only after {SHOW_AFTER_MS} ms"
        );
        rebuild.fail("The scene could not be prepared.");
        assert!(rebuild.shows(), "a failure always shows");
    }

    /// The steps a loading screen shows while a world's files are read, one let through at a
    /// time: a reader's jobs of one batch, whose results come out together at the end.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_bar_moves_with_each_file_of_a_batch_and_never_back() {
        use crate::asset_reader::AssetReader;
        use std::sync::{Arc, Mutex, mpsc};
        let (let_through, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let work = move |file: u32| {
            let _ = gate.lock().unwrap().recv();
            file
        };
        let mut reader = AssetReader::new(2, Arc::new(work));
        let mut l = Loader::new(Cause::Open);
        let mut steps: Vec<(String, f64)> = Vec::new();
        let mut done = 0;
        // Two batches, as when the first files name others: the total grows.
        for batch in [0..6, 6..8] {
            reader.ask(batch.clone().collect());
            for _ in batch {
                let_through.send(()).unwrap();
                done += 1;
                let clock = Instant::now();
                while reader.progress().0 < done && clock.elapsed().as_secs() < 2 {
                    reader.poll();
                    std::thread::yield_now();
                }
                l.read_files(reader.progress(), 0);
                let p = l.progress();
                steps.push((p.count().unwrap_or_default(), p.fraction));
            }
        }
        let counts: Vec<&str> = steps.iter().map(|(count, _)| count.as_str()).collect();
        let first = ["1 / 6", "2 / 6", "3 / 6", "4 / 6", "5 / 6", "6 / 6"];
        assert_eq!(counts[..6], first);
        assert_eq!(counts[6..], ["7 / 8", "8 / 8"]);
        assert!(steps[..6].is_sorted_by(|a, b| a.1 < b.1), "{steps:?}");
        assert!(steps.is_sorted_by(|a, b| a.1 <= b.1), "{steps:?}");
    }

    #[test]
    fn files_that_stop_coming_are_not_waited_for() {
        let mut l = Loader::new(Cause::Open);
        // The stages before may have taken long.
        let began = 3.0 * FILES_PATIENCE_MS;
        assert!(l.waits_for_files(0, began));
        assert!(l.waits_for_files(0, began + FILES_PATIENCE_MS - 1.0));
        // One came: the patience begins again.
        let came = began + FILES_PATIENCE_MS;
        assert!(l.waits_for_files(1, came));
        assert!(l.waits_for_files(1, came + FILES_PATIENCE_MS - 1.0));
        assert!(!l.waits_for_files(1, came + FILES_PATIENCE_MS));
        assert!(!l.waits_for_files(2, came + FILES_PATIENCE_MS + 1.0));
    }

    #[test]
    fn a_later_loading_counts_its_own_files() {
        let mut l = Loader::new(Cause::Start);
        let mut counts = Vec::new();
        for (files, before) in [((117, 3), 117), ((118, 2), 118), ((120, 0), 120)] {
            l.read_files(files, before);
            counts.push(l.progress().count().unwrap_or_default());
        }
        assert_eq!(counts, ["0 / 3", "1 / 3", "3 / 3"]);
    }

    /// Seen in a game: "Starting the game 265 / 265" beside a bar at 28 %, for the bar kept
    /// room for a build that did not come.
    #[test]
    fn the_bar_of_a_start_in_a_built_world_says_what_its_count_says() {
        let mut l = Loader::new(Cause::Start);
        l.start_alone();
        for done in [0, 1, 132, 265] {
            l.report(Stage::Start, done, 265);
            let p = l.progress();
            assert_eq!(p.count(), Some(format!("{done} / 265")));
            assert!((p.fraction - done as f64 / 265.0).abs() < 1e-9, "{p:?}");
        }
    }

    #[test]
    fn a_build_after_a_start_goes_on_from_where_the_bar_was() {
        let mut l = Loader::new(Cause::Start);
        l.start_alone();
        l.report(Stage::Start, 132, 265);
        let mut last = l.progress().fraction;
        l.report(Stage::Plants, 0, 8);
        assert_eq!(l.progress().fraction, last);
        for (stage, done, total) in [
            (Stage::Plants, 8, 8),
            (Stage::Scene, 2, 2),
            (Stage::Pipelines, 3, 6),
            (Stage::Pipelines, 6, 6),
        ] {
            l.report(stage, done, total);
            let fraction = l.progress().fraction;
            assert!(fraction > last, "{fraction} after {last} at {stage:?}");
            last = fraction;
        }
        assert_eq!(last, 1.0);
    }

    /// Seen in a game: the bar at 71 % and then empty while the scene was built, for the
    /// preparation was over in one slice and `Ready` was the first thing it said.
    #[test]
    fn the_bar_does_not_fall_when_a_build_after_a_start_is_ready_at_once() {
        let mut l = Loader::new(Cause::Start);
        l.start_alone();
        l.report(Stage::Start, 27, 38);
        let start = l.progress().fraction;
        l.prepared(Preparing {
            stage: PrepareStage::Ready,
            done: 0,
            total: 0,
            plan_total: 0,
            plants_total: 0,
        });
        let p = l.progress();
        assert_eq!((p.stage, p.done, p.total), (Stage::Scene, 0, 0));
        assert_eq!(p.fraction, start);
        assert!(l.builds());
    }

    #[test]
    fn a_game_that_starts_as_it_opens_goes_on_with_the_bar_of_its_reading() {
        let mut opening = Loader::new(Cause::Open);
        opening.report(Stage::Project, 3, 4);
        assert!(opening.reads_the_game());
        let shown = opening.progress().fraction;
        assert!(shown > 0.1, "{shown}");
        let mut start = Loader::new(Cause::Start);
        start.go_on_from(&opening);
        start.report(Stage::Start, 0, 10);
        assert!((start.progress().fraction - shown).abs() < 1e-9);
        start.report(Stage::Start, 5, 10);
        assert!(start.progress().fraction > shown);
        assert!(!start.reads_the_game());
    }

    #[test]
    fn the_bar_is_full_when_the_last_stage_is() {
        for cause in [Cause::Open, Cause::Rebuild, Cause::Join, Cause::Start] {
            let mut l = Loader::new(cause);
            let stage = l.tracker.stages().last().copied().unwrap();
            l.report(stage, 7, 7);
            assert_eq!(l.progress().fraction, 1.0, "{cause:?}");
        }
    }

    #[test]
    fn the_preparation_moves_the_stages_and_ends_ready() {
        let mut l = Loader::new(Cause::Open);
        l.report(Stage::Files, 3, 3);
        let mut last = l.progress().fraction;
        for (stage, done, total) in [
            (PrepareStage::Plan, 0, 10),
            (PrepareStage::Plan, 9, 10),
            (PrepareStage::Plants, 0, 10),
            (PrepareStage::Plants, 10, 10),
            (PrepareStage::Ready, 0, 0),
        ] {
            l.prepared(Preparing {
                stage,
                done,
                total,
                plan_total: 10,
                plants_total: 10,
            });
            let f = l.progress().fraction;
            assert!(f >= last, "{f} after {last}");
            last = f;
        }
        assert!(l.ready);
        assert_eq!(l.progress().stage, Stage::Scene);
    }
}
