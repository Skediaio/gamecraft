//! The far levels of a whole build, merged and uploaded between the frames of a loading screen
//! ([`super::prepare`]): the plan of the build that comes is made here first, then a level a
//! step, for as long as the caller's budget lasts. The build makes its own plan, takes every
//! level that is of its content ([`HlodBuilt::key`]) and only stands its item up, in its own
//! order; a level that is of another content, or that could not be made here, it makes itself
//! and says why. So what is made here changes when the work is done and never what is drawn.

use super::{
    Cell, HlodBuilt, HlodPlan, KeptMaterials, WorldRenderer, free_hlod, separable_of, upload_level,
    upload_missing,
};
use crate::streaming_view::StreamView;
use gamecraft_world::World;
use std::collections::BTreeMap;

/// The far levels a preparation still has to make.
pub(super) enum FarAhead {
    /// Not planned yet: the plan asks for the plants the preparation makes first.
    Unplanned(World),
    /// Planned: the cells still to make, and how many of how many are.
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
    /// How many levels are made of how many; none are known of before the plan.
    pub(super) fn progress(&self) -> (u64, u64) {
        match self {
            FarAhead::Unplanned(_) => (0, 0),
            FarAhead::Planned { done, total, .. } => (*done, *total),
        }
    }
}

impl WorldRenderer {
    /// One step: the plan, or the merged meshes of one cell. `None` when nothing is left.
    pub(super) fn far_ahead_step(&mut self, far: FarAhead) -> Option<FarAhead> {
        match far {
            FarAhead::Unplanned(world) => self.plan_far_ahead(&world),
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

    /// Uploads the models the levels show and plans them as the next sync of `world` will.
    /// `None` when there is no level to make.
    fn plan_far_ahead(&mut self, world: &World) -> Option<FarAhead> {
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
        let problems = upload_missing(
            &mut self.renderer,
            &view,
            &self.held_separable,
            &mut self.models,
            &self.asset_files,
            &mut self.model_uploads,
            &mut self.model_textures,
            &mut self.reserved_meshes,
            &mut 0,
            &mut self.models_ahead,
        );
        self.problems_ahead.extend(problems);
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
            done: 0,
            total: todo.len() as u64,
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
            &plan.mounts,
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
