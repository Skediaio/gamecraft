//! What a whole build uploads, made between the frames of a loading screen
//! ([`super::prepare`]), a thing a step, for as long as the caller's budget lasts: the models and
//! the images ([`super::uploads_ahead`]), then the far levels, merged here by the plan the build
//! that comes makes too. The build makes its own plan, takes every
//! level that is of its content ([`HlodBuilt::key`]) and only stands its item up, in its own
//! order; a level that is of another content, or that could not be made here, it makes itself
//! and says why. So what is made here changes when the work is done and never what is drawn.

use super::uploads_ahead::Uploads;
use super::{
    Cell, HlodBuilt, HlodPlan, KeptMaterials, WorldRenderer, free_hlod, separable_of, upload_level,
};
use crate::streaming_view::StreamView;
use gamecraft_world::World;
use std::collections::BTreeMap;

/// The uploads and the far levels a preparation still has to make.
pub(super) enum FarAhead {
    /// Nothing is listed yet: the plan asks for the plants the preparation makes first.
    Unplanned(World),
    /// The models and the images, which the plan asks for as well.
    Uploads {
        /// The mounted world the build will draw, in the cells that are resident.
        view: World,
        uploads: Box<Uploads>,
    },
    /// Planned: the cells still to make, and how many of how many are, the uploads before them
    /// with them.
    Planned {
        /// The mounted world the build will draw, in the cells that are resident.
        view: World,
        plan: Box<HlodPlan>,
        todo: std::vec::IntoIter<Cell>,
        done: u64,
        total: u64,
    },
}

impl FarAhead {
    /// How many things are made of how many; none are known of at first, and the far levels
    /// only when they are planned.
    pub(super) fn progress(&self) -> (u64, u64) {
        match self {
            FarAhead::Unplanned(_) => (0, 0),
            FarAhead::Uploads { uploads, .. } => uploads.progress(),
            FarAhead::Planned { done, total, .. } => (*done, *total),
        }
    }
}

impl WorldRenderer {
    /// One step: the list of the uploads, one of them, the plan, or the merged meshes of one
    /// cell. `None` when nothing is left.
    pub(super) fn far_ahead_step(&mut self, far: FarAhead) -> Option<FarAhead> {
        match far {
            FarAhead::Unplanned(world) => self.list_ahead(&world),
            FarAhead::Uploads { view, mut uploads } => {
                if self.upload_step(&mut uploads, &view) {
                    Some(FarAhead::Uploads { view, uploads })
                } else {
                    // The loading's uploads are done: what no step took is let go of, its
                    // room back to the threads (the first live sync does the same).
                    self.let_go_of_what_no_build_took();
                    self.plan_far_ahead(view, uploads.progress().1)
                }
            }
            FarAhead::Planned {
                view,
                plan,
                mut todo,
                done,
                total,
            } => {
                let cell = todo.next()?;
                self.make_level_ahead(cell, &plan, &view);
                (todo.len() > 0).then_some(FarAhead::Planned {
                    view,
                    plan,
                    todo,
                    done: done.saturating_add(1),
                    total,
                })
            }
        }
    }

    /// Lists what the next sync of `world` uploads. `None` when it lets go of models first.
    fn list_ahead(&mut self, world: &World) -> Option<FarAhead> {
        self.held_separable = crate::held_item::separable(world);
        self.held_separable
            .extend(self.loose_separable.iter().cloned());
        let mounted = crate::held_item::mounted(world, world.without_stowed());
        let view = match self.streaming.as_ref() {
            Some(streamer) => StreamView::make(&mounted, streamer, [self.followed, self.hidden])
                .view()
                .clone(),
            None => mounted.into_owned(),
        };
        // The build lets go of these models first, and the picture there is shows them.
        if !self.models_to_read_again(&view).is_empty() {
            return None;
        }
        let uploads = Box::new(self.list_uploads(&view));
        Some(FarAhead::Uploads { view, uploads })
    }

    /// Plans the far levels as the next sync of `view` will, `uploaded` things being made before
    /// them. `None` when there is no level to make.
    fn plan_far_ahead(&mut self, view: World, uploaded: u64) -> Option<FarAhead> {
        // What the plan has to say the build's own says.
        let plan = HlodPlan::of(
            &view,
            &self.models,
            self.assets_revision,
            &mut self.coarsest,
            &mut Vec::new(),
        );
        for (_, level) in std::mem::take(&mut self.levels_ahead) {
            free_hlod(&mut self.renderer, level);
        }
        let todo: Vec<Cell> = plan
            .cells
            .iter()
            .filter(|(cell, (planned, _))| {
                let built = self.built.hlod.get(cell);
                built.is_none_or(|built| built.key != planned.key())
            })
            .map(|(cell, _)| *cell)
            .collect();
        (!todo.is_empty()).then(|| FarAhead::Planned {
            view,
            plan: Box::new(plan),
            done: uploaded,
            total: uploaded.saturating_add(todo.len() as u64),
            todo: todo.into_iter(),
        })
    }

    /// Merges and uploads the level of `cell`, for the build to stand up.
    fn make_level_ahead(&mut self, cell: Cell, plan: &HlodPlan, view: &World) {
        let Some((planned, members)) = plan.cells.get(&cell) else {
            return;
        };
        let meshes = self.far_cache.cell(
            cell,
            members,
            view,
            &self.models,
            &plan.models,
            &mut self.coarsest,
        );
        if meshes.over {
            return;
        }
        let mut problems = Vec::new();
        let level = upload_level(
            &mut self.renderer,
            &mut KeptMaterials {
                colors: &mut self.colour_materials,
                glows: &mut self.glow_materials,
                plants: &mut self.plant_species,
                // The materials are the next build's, which lets go of those of no build.
                build: self.rebuilds.saturating_add(1),
                revision: self.assets_revision,
            },
            &mut problems,
            cell,
            HlodBuilt::empty(planned.key(), planned.near_m, planned.cells),
            meshes,
            &self.models,
        );
        if problems.is_empty() {
            self.levels_ahead.insert(cell, level);
        } else {
            free_hlod(&mut self.renderer, level);
        }
    }

    /// Hands the levels made ahead to a build, among those it keeps of the one before
    /// (`cells`).
    pub(super) fn take_levels_ahead(&mut self, cells: &mut BTreeMap<Cell, HlodBuilt>) {
        for (cell, level) in std::mem::take(&mut self.levels_ahead) {
            let kept = cells.get(&cell).is_some_and(|kept| kept.key == level.key);
            let spare = if kept {
                Some(level)
            } else {
                cells.insert(cell, level)
            };
            if let Some(spare) = spare {
                free_hlod(&mut self.renderer, spare);
            }
        }
    }

    /// How many far levels are made and wait for the build to stand them up: a count for tests.
    pub fn far_levels_ahead(&self) -> usize {
        self.levels_ahead.len()
    }

    /// The models that are resident without a node that is a part now ([`separable_of`]).
    pub(super) fn models_to_read_again(&self, world: &World) -> Vec<String> {
        let separable = separable_of(world, &self.held_separable);
        self.models
            .iter()
            .filter(|(asset, m)| {
                let Ok(m) = m else { return false };
                separable
                    .get(*asset)
                    .is_some_and(|nodes| nodes.iter().any(|n| !m.separable.contains(n)))
            })
            .map(|(asset, _)| asset.clone())
            .collect()
    }
}
