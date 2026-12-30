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
//! - the nodes a frame poses in such a row, as a clip poses a door: a part a clip plays and a
//!   part that is out or held are posed from the row's list at every frame and picture, so
//!   they go with it ([`WorldRenderer::pose`]); the parts the simulation says of a vehicle
//!   (its wheels and hubs, the ring and the cradle of a mount) are written only where their
//!   place changed ([`WorldRenderer::place_wheels`], [`super::part_poses`]), and what a sync
//!   writes of them here is written again there;
//! - its plain shape and the heap of its load: [`WorldRenderer::move_shapes`];
//! - its decal, its glow and its sprite: [`WorldRenderer::move_decals`],
//!   [`WorldRenderer::move_glows`], [`WorldRenderer::move_sprites`];
//! - its lamp: the lights follow the entities that changed at every sync.
//!
//! The work is in proportion to what moved: the entities that changed since the sync before
//! are looked up in an index made once after a build ([`Followers`]), and only the instances
//! that moved are written, each where it is in its item's list ([`place_list`]): the models
//! of what the simulation moves are in items of their own ([`ModelKey::follows`]), so the
//! lists of what stands still, their bounds and their shadow caches stay. The renderer keeps
//! an item's instances sorted by ground cell and draws them in clusters of a cell; an
//! instance written in its place stays in its cluster, so one that left its cell has its
//! item's list given instead, as a move ([`give_list`], since 2026-12-25): the renderer sorts
//! and clusters that item again and is told of a move, not of a change of the scene, so the
//! other lists keep their bounds and no shadow cache is dropped. Either way the renderer
//! holds what a whole build would give it, so the picture is a whole build's to the pixel
//! (`tests/body_models.rs`).
//!
//! A build stays where the scene really changes: another model, scale, mount or override, a
//! part that comes or goes, an entity that comes or goes (with cells streamed: one that
//! enters or leaves the resident cells), a file that arrives.

use super::*;
use std::collections::HashSet;

/// Whether the renderer keeps `now` in the cluster `before` is in: both lie in one ground cell
/// of its instance sort. Asked of the sort itself ([`vc::Renderer::instance_order`], which is
/// stable): two instances of one cell stay in the order they are listed in, either way round.
fn same_cluster(before: &Mat4, now: &Mat4) -> bool {
    const AS_LISTED: [u32; 2] = [0, 1];
    vc::Renderer::instance_order(&[*before, *now]) == AS_LISTED
        && vc::Renderer::instance_order(&[*now, *before]) == AS_LISTED
}

/// Whether every instance of `held` that differs in `now` may be written where it is: the
/// lists are as long, and each that moved is finite and stays in its cluster.
pub(super) fn stays(held: &[Mat4], now: &[Mat4]) -> bool {
    held.len() == now.len()
        && held
            .iter()
            .zip(now)
            .all(|(before, now)| before == now || (now.is_finite() && same_cluster(before, now)))
}

/// What a sync put at rest again where it is now: instances written in their place, and items
/// given their whole list. What a play moved of them ([`WorldRenderer`]'s `posed`, put back at
/// the next frame) has nothing left to put back. Gathered while the lists are given and taken
/// out of that list in one pass ([`AtRest::leave`]): a walking crowd writes hundreds of
/// places a sync, and a pass a place cost places times entries.
#[derive(Default)]
pub(super) struct AtRest {
    places: HashSet<(vc::ItemId, u32)>,
    items: HashSet<vc::ItemId>,
}

impl AtRest {
    /// The instance at `index` (the renderer's) of `item` was written in its place.
    pub(super) fn place(&mut self, item: vc::ItemId, index: u32) {
        self.places.insert((item, index));
    }

    /// Every instance of `item` was given again.
    pub(super) fn item(&mut self, item: vc::ItemId) {
        self.items.insert(item);
    }

    /// Takes what is at rest again out of `posed`, in one pass over it, counted in `checks`
    /// by the entries looked at. Nothing when nothing was put at rest.
    pub(super) fn leave(&self, posed: &mut Vec<(vc::ItemId, u32, Mat4)>, counts: &ListCounts) {
        if posed.is_empty() || (self.places.is_empty() && self.items.is_empty()) {
            return;
        }
        counts
            .checks
            .fetch_add(posed.len() as u64, Ordering::Relaxed);
        posed.retain(|(item, at, _)| {
            !self.items.contains(item) && !self.places.contains(&(*item, *at))
        });
    }
}

/// Whether the list `now` is the list `held` but for where its instances are: as long, and
/// every instance finite. Such a list is given as a move ([`give_list`]).
pub(super) fn only_moved(held: &[Mat4], now: &[Mat4]) -> bool {
    held.len() == now.len() && now.iter().all(Mat4::is_finite)
}

/// An item's list `now`: as a move when `as_move` ([`vc::Renderer::move_instances`], counted
/// in `moves`: the item is sorted and clustered again, the scene is told of a move only),
/// else whole ([`give_instances`], a change of the scene).
pub(super) fn give_list(
    counts: &ListCounts,
    renderer: &mut vc::Renderer,
    item: vc::ItemId,
    now: &[Mat4],
    as_move: bool,
) {
    if as_move {
        if door::set_instances(renderer, counts, item, now, true) {
            counts.moves.fetch_add(1, Ordering::Relaxed);
        }
    } else {
        give_instances(counts, renderer, item, now);
    }
}

/// Makes the instances of `item`, which holds the list `held`, the list `now`: each that
/// differs written where it is when all of them stay in their clusters ([`stays`]; counted
/// as writes), else the list given: as a move when it is as long as the one held (one left
/// its cell), whole when it is another list ([`give_list`]). Nothing when the lists are the
/// same.
pub(super) fn place_list(
    counts: &ListCounts,
    renderer: &mut vc::Renderer,
    item: vc::ItemId,
    held: &mut Vec<Mat4>,
    now: &[Mat4],
) {
    if held.as_slice() == now {
        return;
    }
    if !stays(held, now) {
        give_list(counts, renderer, item, now, only_moved(held, now));
        *held = now.to_vec();
        return;
    }
    // Where the renderer has each instance of the list: no instance left its cell since the
    // list was given, so the order is still the one it was sorted in.
    let order = vc::Renderer::instance_order(held);
    for ((before, now), index) in held.iter_mut().zip(now).zip(order) {
        if before != now && door::set_instance(renderer, counts, item, index as usize, *now) {
            counts.writes.fetch_add(1, Ordering::Relaxed);
            *before = *now;
        }
    }
}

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
    /// ([`rolls`]): each is placed as a whole build places it and written where it is in the
    /// list of every item of its row, or the row's list is given whole when one left its
    /// ground cell ([`place_list`]); the stand-ins' the same. An instance that did not move is
    /// not written. `changed` are the entities that differ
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
            part_poses,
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
        // Per row with an instance that moved: its list as it is now. A row's own list is
        // left as the renderer holds it until the row is placed, below.
        let mut dirty: BTreeMap<usize, Vec<Mat4>> = BTreeMap::new();
        let mut stood_in: Option<Vec<Mat4>> = None;
        for id in ids {
            let Some(e) = world.entity(id) else { continue };
            let Some(model) = e.model() else { continue };
            for &(at_row, at) in followers.rows.get(&id).map_or(&[][..], Vec::as_slice) {
                let Some(row) = models.get(at_row) else {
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
                let list = dirty.entry(at_row).or_insert_with(|| row.instances.clone());
                if let Some(instance) = list.get_mut(at)
                    && *instance != now
                {
                    *instance = now;
                    *model_moves += 1;
                }
            }
            let Some(stand_ins) = stand_ins.as_ref() else {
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
                let list = stood_in.get_or_insert_with(|| stand_ins.instances.clone());
                if let Some(instance) = list.get_mut(at)
                    && *instance != now
                {
                    *instance = now;
                    *model_moves += 1;
                }
            }
        }
        let counts: &ListCounts = instance_lists;
        // What is at rest again where it is now leaves the list of what to put back in one
        // pass over it after the rows.
        let mut at_rest = AtRest::default();
        for (at_row, now) in dirty {
            let Some(row) = models.get_mut(at_row) else {
                continue;
            };
            if row.instances == now {
                continue;
            }
            if stays(&row.instances, &now) {
                // Each that moved, where each item of the row has it. What a frame posed
                // there is at rest again at its new place: nothing is left to put back, and
                // a part posed from what the simulation says is written there again.
                for (at, (before, now)) in row.instances.iter().zip(&now).enumerate() {
                    if before == now {
                        continue;
                    }
                    for item in &row.items {
                        let Some(&index) = item.order.get(at) else {
                            continue;
                        };
                        if door::set_instance(renderer, counts, item.item, index as usize, *now) {
                            counts.writes.fetch_add(1, Ordering::Relaxed);
                            at_rest.place(item.item, index);
                            part_poses.forget((item.item.index(), index));
                        }
                    }
                }
            } else {
                // One left its ground cell: the list as a move, sorted and clustered again as
                // a build gives it (whole, a change of the scene, were it not finite). Where the
                // renderer puts each instance of the new list: what poses one finds it
                // through this.
                let order = vc::Renderer::instance_order(&now);
                let as_move = only_moved(&row.instances, &now);
                for item in &mut row.items {
                    give_list(counts, renderer, item.item, &now, as_move);
                    item.order.clone_from(&order);
                    // Every instance of the item is at rest again: nothing is left to put
                    // back, and a part posed from what the simulation says is written again.
                    at_rest.item(item.item);
                    part_poses.forget_item(item.item.index());
                }
            }
            row.instances = now;
        }
        at_rest.leave(posed, counts);
        if let (Some(now), Some(stand_ins)) = (stood_in, stand_ins.as_mut()) {
            place_list(
                counts,
                renderer,
                stand_ins.item,
                &mut stand_ins.instances,
                &now,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn at(x: f32, z: f32) -> Mat4 {
        Mat4::from_translation(Vec3::new(x, 0.5, z))
    }

    /// An instance that stays in the renderer's ground cell (8 m) may be written where it is;
    /// one that crossed into another, either way and on either axis, may not.
    #[test]
    fn an_instance_stays_in_its_cluster_while_it_stays_in_its_ground_cell() {
        assert!(same_cluster(&at(1.0, 1.0), &at(7.5, 0.2)));
        assert!(same_cluster(&at(-1.0, -1.0), &at(-7.5, -0.2)));
        assert!(same_cluster(
            &at(3.0, 3.0),
            &(at(4.0, 2.0) * Mat4::from_rotation_y(1.0))
        ));
        assert!(!same_cluster(&at(7.9, 1.0), &at(8.1, 1.0)));
        assert!(!same_cluster(&at(8.1, 1.0), &at(7.9, 1.0)));
        assert!(!same_cluster(&at(1.0, 0.1), &at(1.0, -0.1)));
        assert!(!same_cluster(&at(1.0, -0.1), &at(1.0, 0.1)));
    }

    /// A list may be placed instance by instance when it is as long as the one held and each
    /// instance that differs is finite and stays in its cell; one that did not move may stand
    /// anywhere.
    #[test]
    fn a_list_is_placed_in_place_only_when_every_moved_instance_stays() {
        let held = [at(1.0, 1.0), at(100.0, 100.0), at(-20.0, 3.0)];
        assert!(stays(&held, &held));
        assert!(stays(
            &held,
            &[at(2.0, 2.0), at(100.0, 100.0), at(-19.0, 3.5)]
        ));
        assert!(!stays(
            &held,
            &[at(9.0, 1.0), at(100.0, 100.0), at(-20.0, 3.0)]
        ));
        assert!(!stays(&held, &held[..2]));
        assert!(!stays(&held, &[at(f32::NAN, 1.0), held[1], held[2]]));
    }
}
