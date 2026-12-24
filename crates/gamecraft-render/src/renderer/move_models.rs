//! The models of the bodies the simulation moves follow them between builds, since
//! 2026-12-23. Before, an entity with a model was built where it stood: one vehicle that drove
//! changed where a drawn entity stands at every tick, and every frame built the scene whole,
//! however many thousand entities stood still around it (`docs/decisions.md`, 2026-12-23).
//!
//! What a moved body draws ([`rolls`]) and who places it again:
//!
//! - its own model and every model mounted on its sockets, rows of static items
//!   ([`ModelItem`]): [`WorldRenderer::move_models`], here, makes the lists of the rows it is
//!   in again, as a whole build places them ([`static_pose`]);
//! - the magenta box that stands in for a model whose file cannot be drawn: the same;
//! - the nodes a frame poses in such a row (the wheels and hubs of a vehicle, the ring and the
//!   cradle of a mount, a part a clip plays, a part that is out or held): they are posed from
//!   the row's list at every frame and picture, so they go with it
//!   ([`WorldRenderer::pose`], [`WorldRenderer::place_wheels`]);
//! - its plain shape and the heap of its load: [`WorldRenderer::move_shapes`];
//! - its decal, its glow and its sprite: [`WorldRenderer::move_decals`],
//!   [`WorldRenderer::move_glows`], [`WorldRenderer::move_sprites`];
//! - its lamp: the lights follow the entities that changed at every sync.
//!
//! The work is in proportion to what moved: the entities that changed since the sync before
//! are looked up in an index made once after a build ([`Followers`]), and only the lists of
//! the rows one of them is in are given again. A list given again whole is what a build gives,
//! so the picture is a whole build's to the pixel (`tests/body_models.rs`).
//!
//! A build stays where the scene really changes: another model, scale, mount or override, a
//! part that comes or goes, an entity that comes or goes (with cells streamed: one that
//! enters or leaves the resident cells), a file that arrives.

use super::*;

/// The magenta boxes of a build, one item: the entity and the mount each stands in for, in
/// the list's order, and the list as last handed to the renderer.
pub(super) struct StandIns {
    pub(super) item: vc::ItemId,
    pub(super) of: Vec<(EntityId, Mount)>,
    pub(super) instances: Vec<Mat4>,
}

/// Where the small magenta box stands that is drawn for a model of `e` that cannot be drawn:
/// at the entity for its own model, on its socket for a mount (where the engine places the
/// attachment). `None` for a mount that is nowhere.
pub(super) fn stand_in_pose(
    world: &World,
    e: &Entity,
    model: &Model,
    mount: &Mount,
) -> Option<Mat4> {
    if mount.is_own() {
        let size = MISSING_MODEL_SIZE_M * model.scale;
        return Some(placement_of(e, e.scale.times([size; 3])));
    }
    let at = static_pose(world, e, model, mount, &BTreeMap::new())?;
    Some(at * Mat4::from_scale(Vec3::splat(MISSING_MODEL_SIZE_M as f32)))
}

/// Where the entities the simulation moves are drawn by a build: for each, the rows of static
/// model items it has an instance in (the row among [`Built::models`], and the instance's place
/// in the row's list) and its places among the stand-ins. Made from the build and the world it
/// was made of; an entry is checked against the row again where it is used.
///
/// It keeps who the simulation moves, as the build's world said ([`moved_by_the_simulation`]),
/// for the shapes too ([`WorldRenderer::move_shapes`]): looked up once a build, so that a sync
/// in which nothing was built walks the world not once. An entity that becomes a body, or
/// comes to hang on one, without anything it draws changing is not in it until it moves: then
/// the scene's key, which still holds where it stood, builds the scene, and the index with it.
#[derive(Default)]
pub(super) struct Followers {
    moved: BTreeSet<EntityId>,
    rows: BTreeMap<EntityId, Vec<(usize, usize)>>,
    stand_ins: BTreeMap<EntityId, Vec<usize>>,
}

impl Followers {
    /// The index of `built` for `world`: one walk of the world's bodies and what hangs on
    /// them ([`moved_by_the_simulation`]), once a build. Nothing is walked when the build drew
    /// nothing that can follow: no model that is not a character's, no plain shape.
    pub(super) fn of(built: &Built, world: &World) -> Followers {
        let mut followers = Followers::default();
        if !built.models.iter().any(follows)
            && built.stand_ins.is_none()
            && built.shapes.iter().all(|group| group.ids.is_empty())
        {
            return followers;
        }
        let moved = moved_by_the_simulation(world);
        if moved.is_empty() {
            return followers;
        }
        for (at_row, row) in built.models.iter().enumerate() {
            if !follows(row) {
                continue;
            }
            for (at, id) in row.ids.iter().enumerate() {
                if moved.contains(id) {
                    followers.rows.entry(*id).or_default().push((at_row, at));
                }
            }
        }
        for (at, (id, _)) in built.stand_ins.iter().flat_map(|s| &s.of).enumerate() {
            if moved.contains(id) {
                followers.stand_ins.entry(*id).or_default().push(at);
            }
        }
        followers.moved = moved;
        followers
    }

    /// The entities the simulation moves, as the build's world said.
    pub(super) fn moved(&self) -> &BTreeSet<EntityId> {
        &self.moved
    }

    fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.stand_ins.is_empty()
    }

    fn has(&self, id: EntityId) -> bool {
        self.rows.contains_key(&id) || self.stand_ins.contains_key(&id)
    }

    /// Every entity of the index, in id order, each once.
    fn ids(&self) -> Vec<EntityId> {
        let all: BTreeSet<EntityId> = self
            .rows
            .keys()
            .chain(self.stand_ins.keys())
            .copied()
            .collect();
        all.into_iter().collect()
    }
}

/// Whether a row is one whose instances can be placed again one by one: a static row (it has
/// items of its own) that knows the mount of every instance, each of its entities drawn.
fn follows(row: &ModelItem) -> bool {
    !row.items.is_empty()
        && row.mounts.len() == row.ids.len()
        && row.instances.len() == row.ids.len()
}

impl WorldRenderer {
    /// Makes the index of what follows ([`Followers`]) when the last build has none yet.
    pub(super) fn index_followers(&mut self, world: &World) {
        if self.built.followers.is_none() {
            self.built.followers = Some(Followers::of(&self.built, world));
        }
    }

    /// Moves the models of the entities the simulation moves to where they stand now
    /// ([`rolls`]): the list of each row that holds one is made again, in its order, as a
    /// whole build places it, and given to every item of the row; the stand-ins' the same. A
    /// list that did not change is not given again. `changed` are the entities that differ
    /// from the sync before (`None`: every entity of the index is looked at), so a sync in
    /// which a vehicle drove looks at the vehicle, not at the world. What a frame posed in a
    /// row that is given again (a wheel's node left out, a part a clip moved) is at rest in
    /// the new list: the next frame poses it from there ([`WorldRenderer::pose`]).
    pub(super) fn move_models(&mut self, world: &World, changed: Option<&[EntityId]>) {
        self.index_followers(world);
        let Self {
            renderer,
            built,
            instance_lists,
            posed,
            model_moves,
            ..
        } = self;
        let Built {
            followers,
            models,
            stand_ins,
            ..
        } = built;
        let Some(followers) = followers.as_ref() else {
            return;
        };
        if followers.is_empty() {
            return;
        }
        let ids: Vec<EntityId> = match changed {
            Some(list) => list
                .iter()
                .copied()
                .filter(|id| followers.has(*id))
                .collect(),
            None => followers.ids(),
        };
        if ids.is_empty() {
            return;
        }
        let no_hands = BTreeMap::new();
        let mut dirty: BTreeSet<usize> = BTreeSet::new();
        let mut stand_ins_dirty = false;
        for id in ids {
            let Some(e) = world.entity(id) else { continue };
            let Some(model) = e.model() else { continue };
            for &(at_row, at) in followers.rows.get(&id).map_or(&[][..], Vec::as_slice) {
                let Some(row) = models.get_mut(at_row) else {
                    continue;
                };
                if row.ids.get(at) != Some(&id) {
                    continue;
                }
                let Some(now) = row
                    .mounts
                    .get(at)
                    .and_then(|mount| static_pose(world, e, model, mount, &no_hands))
                else {
                    continue;
                };
                if let Some(instance) = row.instances.get_mut(at)
                    && *instance != now
                {
                    *instance = now;
                    *model_moves += 1;
                    dirty.insert(at_row);
                }
            }
            let Some(stand_ins) = stand_ins.as_mut() else {
                continue;
            };
            for &at in followers.stand_ins.get(&id).map_or(&[][..], Vec::as_slice) {
                let Some(now) = stand_ins
                    .of
                    .get(at)
                    .filter(|(of, _)| *of == id)
                    .and_then(|(_, mount)| stand_in_pose(world, e, model, mount))
                else {
                    continue;
                };
                if let Some(instance) = stand_ins.instances.get_mut(at)
                    && *instance != now
                {
                    *instance = now;
                    *model_moves += 1;
                    stand_ins_dirty = true;
                }
            }
        }
        for at_row in dirty {
            let Some(row) = models.get_mut(at_row) else {
                continue;
            };
            // Where the renderer puts each instance of the new list: what poses one finds
            // it through this.
            let order = vc::Renderer::instance_order(&row.instances);
            for item in &mut row.items {
                give_instances(instance_lists, renderer, item.item, &row.instances);
                item.order.clone_from(&order);
                // Every instance of the item is at rest again: nothing is left to put back.
                posed.retain(|(moved, _, _)| *moved != item.item);
            }
        }
        if stand_ins_dirty && let Some(stand_ins) = stand_ins.as_ref() {
            give_instances(
                instance_lists,
                renderer,
                stand_ins.item,
                &stand_ins.instances,
            );
        }
    }

    /// How many instances of models followed the bodies the simulation moves since the
    /// renderer was made, each placed again without a build: a count for tests and
    /// measurements (a driving vehicle moves its own model and what is mounted on it, a frame;
    /// one at rest moves nothing).
    pub fn model_moves(&self) -> u64 {
        self.model_moves
    }
}
