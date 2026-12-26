//! A whole build prepared between the frames of a window (`docs/design/hud.md`, *Loading
//! screens*): the dear part of building a world's scene whole, the plants' farthest levels
//! the plan of the far levels counts and the plants' own middle ones, made before the build,
//! into the caches the build takes them from. The build that follows
//! ([`WorldRenderer::sync`]) generates none of them again, so it is short, and what it draws
//! is a whole build's to the pixel: the caches hold the same plants, made from the same
//! recipes, and a build asks for each again in its own order, which is what decides what the
//! caches keep after it. The textures of the plants' species (a leaf atlas and bark, a fifth of
//! a second each to draw) are made with them, kept as they are, and uploaded here.
//!
//! What is made and how is what a whole build does at once ([`super::plant_files`]): a level
//! is read from the host's files where it is kept, the rest is generated on the machine's
//! threads ([`Generators`]), a recipe wanted at both levels off one skeleton, and handed to
//! the host to keep. Here the caller goes on with its frames meanwhile: a call reads files,
//! hands recipes to the threads and takes what they made. Without threads (the browser, one
//! core) it generates them itself, one at a time, for as long as its budget lasts.
//!
//! A window calls [`WorldRenderer::begin_preparation`] when the next sync would build the
//! scene whole, then [`WorldRenderer::prepare_some`] between its frames for as long as its
//! budget lasts, and draws a loading screen meanwhile; the renderer has no clock of its own
//! here, the caller's `keep_going` says when to stop. While cells are streamed it is the plants
//! of the resident cells that are made.

use super::WorldRenderer;
use super::far_ahead::FarAhead;
use super::plant_files::{self, PlantTextureStats, Want};
use crate::plants::{self, SpeciesTextures};
#[cfg(not(target_arch = "wasm32"))]
use crate::plants::{Generators, Grown, Next};
use crate::stream_scene::PlantRecipe;
use gamecraft_world::{Entity, World};
#[cfg(not(target_arch = "wasm32"))]
use std::collections::BTreeMap;
use std::collections::BTreeSet;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

/// How long a step of [`WorldRenderer::prepare_some`] waits for the threads before the caller
/// is asked again whether to go on.
#[cfg(not(target_arch = "wasm32"))]
const PATIENCE: Duration = Duration::from_millis(1);

/// What a preparation is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PrepareStage {
    /// The plants of which only the farthest level is to be made, which the plan of the far
    /// levels counts.
    Plan,
    /// The plants whose own meshes are to be made, their farthest level with them.
    Plants,
    /// The models and the images are uploaded, and the far levels of the cells merged and
    /// uploaded.
    Uploads,
    /// Everything is made: the next sync builds the scene.
    Ready,
}

/// How far a preparation is: its stage, and how much of it is done out of how much. The count
/// of the uploads is known once they are listed, that of the far levels among them once they
/// are planned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Preparing {
    /// The stage.
    pub stage: PrepareStage,
    /// How many plants or uploads of the stage are made.
    pub done: u64,
    /// Out of how many.
    pub total: u64,
    /// How many plants of the plan's stage there were to make, all told.
    pub plan_total: u64,
    /// How many of the near stage.
    pub plants_total: u64,
}

impl Preparing {
    /// Nothing to prepare.
    fn ready() -> Preparing {
        Preparing {
            stage: PrepareStage::Ready,
            done: 0,
            total: 0,
            plan_total: 0,
            plants_total: 0,
        }
    }
}

/// One thing to make.
#[derive(Debug)]
enum Task {
    /// The levels of a recipe.
    Plant(PlantRecipe, Want),
    /// The textures of a species, onto the GPU; they count with the near plants.
    Textures(String),
}

/// The plants a preparation still has to make, and those that are being made.
pub(crate) struct Preparation {
    /// What was not looked at yet, that of the plan's stage first.
    todo: std::vec::IntoIter<Task>,
    plan_total: u64,
    plants_total: u64,
    plan_done: u64,
    plants_done: u64,
    /// The uploads and the far levels, after the plants; `None` when they are made.
    far: Option<FarAhead>,
    /// The threads that generate; `None` where there are none.
    #[cfg(not(target_arch = "wasm32"))]
    generators: Option<Generators>,
    /// The recipes the threads have, each with the stage it counts for.
    #[cfg(not(target_arch = "wasm32"))]
    making: BTreeMap<PlantRecipe, PrepareStage>,
    /// Which threads made a recipe so far.
    #[cfg(not(target_arch = "wasm32"))]
    threads: BTreeSet<usize>,
}

impl Preparation {
    fn report(&self) -> Preparing {
        let (stage, done, total) = if self.plan_done < self.plan_total {
            (PrepareStage::Plan, self.plan_done, self.plan_total)
        } else if self.plants_done < self.plants_total {
            (PrepareStage::Plants, self.plants_done, self.plants_total)
        } else if let Some(far) = &self.far {
            let (done, total) = far.progress();
            (PrepareStage::Uploads, done, total)
        } else {
            (PrepareStage::Ready, 0, 0)
        };
        Preparing {
            stage,
            done,
            total,
            plan_total: self.plan_total,
            plants_total: self.plants_total,
        }
    }

    /// A plant of `stage` is made.
    fn made(&mut self, stage: PrepareStage) {
        match stage {
            PrepareStage::Plan => self.plan_done += 1,
            PrepareStage::Plants => self.plants_done += 1,
            PrepareStage::Uploads | PrepareStage::Ready => {}
        }
    }

    /// No plant will come any more: what a thread could not make is left to the build.
    fn leave_the_rest(&mut self) {
        self.plan_done = self.plan_total;
        self.plants_done = self.plants_total;
    }
}

impl WorldRenderer {
    /// Begins to prepare a whole build of `world` (any preparation before is dropped): lists
    /// the plants a level of which the build would make because the caches do not hold it.
    /// Nothing is made yet ([`Self::prepare_some`] makes them). While cells are streamed the
    /// build is the resident cells'. When the caches hold every plant, and every model and
    /// image is uploaded, it is ready at once.
    pub fn begin_preparation(&mut self, world: &World) -> Preparing {
        let uploads = self.uploads_due(world);
        self.begin(world, uploads)
    }

    /// [`Self::begin_preparation`] for a world that is played: only plants to make are worth a
    /// loading screen, and what is to be uploaded besides is left to the build without them.
    pub fn begin_preparation_in_play(&mut self, world: &World) -> Preparing {
        self.begin(world, false)
    }

    fn begin(&mut self, world: &World, uploads: bool) -> Preparing {
        self.preparation = None;
        let streamer = self.streaming.as_ref();
        let built = |e: &Entity| {
            streamer.is_none_or(|streamer| streamer.contains(e.position[0], e.position[2]))
        };
        let wanted = plant_files::wanted(world, built, true, &self.coarsest, &self.plant_meshes);
        let first = self.rebuilds == 0;
        let textures = self.species_without_textures(world, |e| first || built(e));
        if wanted.is_empty() && textures.is_empty() && !uploads {
            return Preparing::ready();
        }
        let (near, plan): (Vec<_>, Vec<_>) = wanted.into_iter().partition(|(_, want)| want.middle);
        let plan_total = plan.len() as u64;
        let plants_total = (near.len() + textures.len()) as u64;
        let plant = |(recipe, want)| Task::Plant(recipe, want);
        let todo: Vec<Task> = (plan.into_iter().map(plant))
            .chain(textures.into_iter().map(Task::Textures))
            .chain(near.into_iter().map(plant))
            .collect();
        let preparation = Preparation {
            #[cfg(not(target_arch = "wasm32"))]
            generators: Generators::start(todo.len()),
            #[cfg(not(target_arch = "wasm32"))]
            making: BTreeMap::new(),
            #[cfg(not(target_arch = "wasm32"))]
            threads: BTreeSet::new(),
            todo: todo.into_iter(),
            plan_total,
            plants_total,
            plan_done: 0,
            plants_done: 0,
            far: Some(FarAhead::Unplanned(world.clone())),
        };
        let report = preparation.report();
        self.preparation = Some(preparation);
        report
    }

    /// Goes on with the preparation while `keep_going` says so, one step at least: each reads
    /// the kept files of one recipe and hands what they lack to the threads, or takes what a
    /// thread made (waited for no longer than [`PATIENCE`]). Without threads a step generates
    /// one recipe itself. When the plants are there a step uploads one model or image, or merges
    /// and uploads one far level (`renderer/far_ahead.rs`). Ready when nothing was begun or
    /// everything is made.
    pub fn prepare_some(&mut self, keep_going: &mut dyn FnMut() -> bool) -> Preparing {
        let Some(mut preparation) = self.preparation.take() else {
            return Preparing::ready();
        };
        loop {
            match preparation.report().stage {
                PrepareStage::Plan | PrepareStage::Plants => {
                    if !self.prepare_step(&mut preparation) {
                        preparation.leave_the_rest();
                    }
                }
                PrepareStage::Uploads => {
                    preparation.far = preparation
                        .far
                        .take()
                        .and_then(|far| self.far_ahead_step(far));
                }
                PrepareStage::Ready => return Preparing::ready(),
            }
            let report = preparation.report();
            if report.stage == PrepareStage::Ready {
                return report;
            }
            if !keep_going() {
                self.preparation = Some(preparation);
                return report;
            }
        }
    }

    /// One step of a preparation; false when there is nothing left to do or to wait for.
    fn prepare_step(&mut self, preparation: &mut Preparation) -> bool {
        let (recipe, mut want) = match preparation.todo.next() {
            Some(Task::Plant(recipe, want)) => (recipe, want),
            Some(Task::Textures(species)) => {
                self.prepare_textures(preparation, species);
                #[cfg(not(target_arch = "wasm32"))]
                self.asked_all(preparation);
                return true;
            }
            None => return self.take_made(preparation),
        };
        let stage = if want.middle {
            PrepareStage::Plants
        } else {
            PrepareStage::Plan
        };
        if let Some(files) = plant_files::folder(&mut self.plant_host, &mut self.far_cache) {
            self.plant_files.load(
                &recipe,
                &mut want,
                &mut self.coarsest,
                &mut self.plant_meshes,
                files,
            );
        }
        if let Some(asked) = want.of(&recipe) {
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(generators) = &preparation.generators {
                generators.ask(plants::Asked::Levels(asked));
                preparation.making.insert(recipe, stage);
                self.asked_all(preparation);
                return true;
            }
            let levels = plants::generate_wanted(&asked);
            self.keep_made(&asked, levels);
        }
        preparation.made(stage);
        #[cfg(not(target_arch = "wasm32"))]
        self.asked_all(preparation);
        true
    }

    /// Lets the threads end once every recipe was looked at.
    #[cfg(not(target_arch = "wasm32"))]
    fn asked_all(&self, preparation: &mut Preparation) {
        if preparation.todo.len() == 0
            && let Some(generators) = &mut preparation.generators
        {
            generators.asked_all();
        }
    }

    /// Takes a recipe a thread made, if one is; false when none will come any more.
    #[cfg(not(target_arch = "wasm32"))]
    fn take_made(&mut self, preparation: &mut Preparation) -> bool {
        let Some(generators) = &preparation.generators else {
            return false;
        };
        let made = match generators.next(PATIENCE) {
            Next::Made(made) => made,
            Next::Wait => return true,
            Next::Over => return false,
        };
        preparation.threads.insert(made.thread);
        self.plant_files.preparation_threads = preparation.threads.len();
        match made.grown {
            Grown::Levels(wanted, levels) => {
                let recipe = plant_files::recipe_of(&wanted);
                self.keep_made(&wanted, levels);
                if let Some(stage) = preparation.making.remove(&recipe) {
                    preparation.made(stage);
                }
            }
            Grown::Textures(species, drawn) => {
                self.keep_textures(species, drawn);
                preparation.made(PrepareStage::Plants);
            }
        }
        true
    }

    /// Without threads everything was made when it was looked at.
    #[cfg(target_arch = "wasm32")]
    fn take_made(&mut self, _preparation: &mut Preparation) -> bool {
        false
    }

    /// The species of `world`'s plants whose textures are not on the GPU: a plant that stands
    /// draws with them, and so does a far level. The first build is asked for all of them; a
    /// later one only for the plants it stands up, since a species it does not show is let go
    /// and would be asked for at every build.
    fn species_without_textures(
        &self,
        world: &World,
        shown: impl Fn(&Entity) -> bool,
    ) -> Vec<String> {
        let species: BTreeSet<&str> = world
            .entities()
            .filter(|e| shown(e))
            .filter_map(|e| Some(e.plant()?.species.as_str()))
            .filter(|s| !self.plant_species.contains_key(*s) && plants::known(s))
            .collect();
        species.into_iter().map(str::to_owned).collect()
    }

    /// The textures of `species`: from the host's file, else asked of the threads, else drawn
    /// here.
    fn prepare_textures(&mut self, preparation: &mut Preparation, species: String) {
        let kept = plant_files::folder(&mut self.plant_host, &mut self.far_cache)
            .and_then(|files| self.plant_files.load_textures(&species, files));
        if let Some(textures) = kept {
            self.show_textures(species, &textures);
        } else {
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(generators) = &preparation.generators {
                generators.ask(plants::Asked::Textures(species));
                return;
            }
            let drawn = plants::textures(&species);
            self.keep_textures(species, drawn);
        }
        preparation.made(PrepareStage::Plants);
    }

    /// Takes the textures drawn of `species` onto the GPU and into the host's files. Without
    /// any the build draws them again, and says why when it cannot.
    fn keep_textures(&mut self, species: String, drawn: Option<SpeciesTextures>) {
        if let Some(textures) = drawn {
            let folder = plant_files::folder(&mut self.plant_host, &mut self.far_cache);
            self.plant_files.keep_textures(&species, &textures, folder);
            self.show_textures(species, &textures);
        }
    }

    /// Uploads the textures of `species` as the build that comes asks for them: one that does
    /// not show the species lets go of them, as of any other.
    fn show_textures(&mut self, species: String, textures: &SpeciesTextures) {
        if let Ok(textures) = super::upload_textures(&mut self.renderer, textures) {
            let build = self.rebuilds.saturating_add(1);
            let materials = super::PlantMaterials::of(Some(textures), build);
            self.plant_species.insert(species, materials);
        }
    }

    /// How the textures of the plants' species came ahead of the builds, since the host named
    /// its folder.
    pub fn plant_texture_stats(&self) -> PlantTextureStats {
        self.plant_files.textures
    }

    /// Takes what was generated of a recipe into the caches and the host's files.
    fn keep_made(&mut self, asked: &plants::Wanted, levels: plants::Levels) {
        self.plant_files.keep(
            asked,
            levels,
            &mut self.coarsest,
            &mut self.plant_meshes,
            plant_files::folder(&mut self.plant_host, &mut self.far_cache),
        );
    }

    /// How far the preparation is; `None` when none is going on.
    pub fn preparation(&self) -> Option<Preparing> {
        self.preparation.as_ref().map(Preparation::report)
    }

    /// Drops the preparation: what it made stays in the caches, for the build to take.
    pub fn cancel_preparation(&mut self) {
        self.preparation = None;
    }

    /// How many threads made plants of the last preparation: a count for tests. Nought when
    /// it generated them itself, and when all were read from the host's files.
    pub fn preparation_threads(&self) -> usize {
        self.plant_files.preparation_threads
    }
}
