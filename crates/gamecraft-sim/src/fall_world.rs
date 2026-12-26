//! The small physics world the falling bodies meet (`docs/design/death.md`, *The corpses'
//! world*): the solids near a body that is not at rest, the ground under it, and a dynamic box
//! for each body that settles. It exists only while a body falls or settles, and all of it is
//! derived but the boxes, whose place, speed and sleep the records keep ([`crate::collapse`]).
//!
//! Contact goes one way: what stands here stands still or is put where it is again every tick,
//! so a crate, a car and a door move a body and a body moves none of them. Bodies pass each
//! other.
//!
//! A collider the main physics holds is shared with it, never built twice: the shape of a mesh
//! wall is one piece of memory in both. In a world whose physics holds none (nothing moves in
//! it) the shape is built here, once for each solid while it is near.

use std::collections::BTreeMap;
use std::sync::Arc;

use gamecraft_world::{Entity, EntityId, HeightField, World};

use crate::felling::trunk_of;
use crate::parts::{PATCH_CELLS, patch};
use crate::physics::{Dynamic, Groups, Kind, Material, Physics, Pose, Probe, Shape, Velocity};
use crate::{PlantSpecies, SpatialIndex, colliders};

/// How far around a body that is not at rest the solids are in its world, metres.
pub(crate) const FALL_REACH_M: f64 = 4.0;
/// Coulomb friction of a body: cloth on the ground.
const BODY_FRICTION: f64 = 0.8;
/// The lightest rigid body that moves a fallen one, kilograms: what weighs less passes through
/// it, for a body here has no weight to push back with.
const MOVES_A_BODY_KG: f64 = 40.0;
/// The bit of the body numbers of the ground's tiles: no entity has such an id.
const TILE_BIT: u64 = 1 << 61;
/// Most tiles of the ground along one side of the reach of a body: past it the ground there is
/// not in this world (cells of a few centimetres).
const MAX_TILES_ACROSS: i64 = 8;
/// How a body feels what it stands on: a box of these half extents (metres) about its sole.
const UNDER_FOOT_HALF: [f64; 3] = [0.05, 0.07, 0.05];
/// How far the middle of that box is under the sole: from 12 cm under it to 2 cm over it, so
/// that a body held a little above what it stands on is felt too.
const UNDER_FOOT_BELOW_M: f64 = 0.05;

/// What the falling bodies read of the running world.
#[derive(Clone, Copy)]
pub(crate) struct Around<'a> {
    pub(crate) world: &'a World,
    pub(crate) heights: Option<&'a Arc<HeightField>>,
    pub(crate) index: &'a SpatialIndex,
    pub(crate) plants: &'a BTreeMap<String, PlantSpecies>,
    /// The physics of the running world, whose colliders are shared.
    pub(crate) physics: &'a Physics,
    /// Its rigid bodies, in id order.
    pub(crate) rigids: &'a [EntityId],
    /// The layers an entity's colliders are on.
    pub(crate) groups_of: &'a dyn Fn(&Entity) -> Groups,
}

/// Where a solid stood when it was put here: put again when it stands elsewhere.
type Stood = ([f64; 3], [f64; 3]);

/// Where `entity` stands and how it is turned.
pub(crate) fn stood(entity: &Entity) -> Stood {
    let turn = entity.orientation();
    (
        entity.position,
        [turn.yaw_deg, turn.pitch_deg, turn.roll_deg],
    )
}

/// The physics world of the falling bodies: nothing at all while none falls.
#[derive(Clone, Debug, Default)]
pub(crate) struct FallWorld {
    physics: Option<Physics>,
    /// The solids that are colliders here, with where they stood; `None` for one that has no
    /// collider (looked at once).
    solids: BTreeMap<EntityId, (Stood, bool)>,
    /// The tiles of the ground that are here, with the number of each one's collider.
    tiles: BTreeMap<(i64, i64), EntityId>,
    next_tile: u64,
    /// The ground the tiles were made from.
    ground: Option<Arc<HeightField>>,
}

impl FallWorld {
    /// Forgets everything: nobody falls.
    pub(crate) fn clear(&mut self) {
        *self = FallWorld::default();
    }

    /// Takes the solid `id` out, to be read of the document again when a body is near it.
    pub(crate) fn forget(&mut self, id: EntityId) {
        if let Some((_, true)) = self.solids.remove(&id)
            && let Some(physics) = self.physics.as_mut()
        {
            physics.remove(id);
        }
    }

    /// Takes every solid out ([`FallWorld::forget`]).
    pub(crate) fn forget_all(&mut self) {
        let ids: Vec<EntityId> = self.solids.keys().copied().collect();
        for id in ids {
            self.forget(id);
        }
    }

    /// Brings what is within reach of `at` here, where it stands now: the solids that are
    /// colliders here among them, in id order.
    pub(crate) fn gather(&mut self, around: &Around<'_>, at: [f64; 3]) -> Vec<EntityId> {
        self.lay_ground(around, at);
        let mut ids = around.index.near([at[0], at[2]], FALL_REACH_M);
        ids.extend(around.rigids.iter().copied().filter(|id| {
            around.world.entity(*id).is_some_and(|e| {
                (e.position[0] - at[0]).abs() <= FALL_REACH_M
                    && (e.position[2] - at[2]).abs() <= FALL_REACH_M
            })
        }));
        ids.sort_unstable();
        ids.dedup();
        ids.retain(|id| self.stand(around, *id));
        ids
    }

    /// Puts the solid `id` here where it stands now: whether it has a collider.
    pub(crate) fn stand(&mut self, around: &Around<'_>, id: EntityId) -> bool {
        let Some(entity) = around.world.entity(id) else {
            self.forget(id);
            return false;
        };
        let now = stood(entity);
        match self.solids.get(&id) {
            Some((before, has)) if *before == now => return *has,
            Some((_, true)) => {
                // It moved: a collider of the main physics is put where that has it.
                if let (Some(physics), Ok(pose)) = (self.physics.as_mut(), around.physics.pose(id))
                    && physics.move_fixed(id, pose).is_ok()
                {
                    self.solids.insert(id, (now, true));
                    return true;
                }
                self.forget(id);
            }
            _ => {}
        }
        let physics = self.physics.get_or_insert_with(Physics::new);
        let has = put(physics, around, id, entity);
        self.solids.insert(id, (now, has));
        has
    }

    /// Brings the tiles of the ground within reach of `at` here; a ground that is another field
    /// than the tiles were made from takes them all out first.
    fn lay_ground(&mut self, around: &Around<'_>, at: [f64; 3]) {
        let same = match (&self.ground, around.heights) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same {
            if let Some(physics) = self.physics.as_mut() {
                for tile in self.tiles.values() {
                    physics.remove_ground(*tile);
                }
            }
            self.tiles.clear();
            self.ground = around.heights.cloned();
        }
        let Some(field) = around.heights else {
            return;
        };
        let side = field.cell_m() * (2 * PATCH_CELLS) as f64;
        let [x0, z0] = field.min();
        let tile = |v: f64, from: f64| ((v - from) / side).floor();
        let (lo, hi) = (
            [
                tile(at[0] - FALL_REACH_M, x0),
                tile(at[2] - FALL_REACH_M, z0),
            ],
            [
                tile(at[0] + FALL_REACH_M, x0),
                tile(at[2] + FALL_REACH_M, z0),
            ],
        );
        if !lo.iter().chain(&hi).all(|v| v.is_finite()) {
            return;
        }
        let (lo, hi) = (lo.map(|v| v as i64), hi.map(|v| v as i64));
        for i in lo[0]..=hi[0].min(lo[0].saturating_add(MAX_TILES_ACROSS)) {
            for j in lo[1]..=hi[1].min(lo[1].saturating_add(MAX_TILES_ACROSS)) {
                if self.tiles.contains_key(&(i, j)) {
                    continue;
                }
                let (vertices, triangles) = patch(field, middle_of((i, j)));
                if triangles.is_empty() {
                    continue;
                }
                let id = EntityId(TILE_BIT | self.next_tile);
                let physics = self.physics.get_or_insert_with(Physics::new);
                if physics
                    .add_fixed_trimesh(id, &vertices, &triangles, material())
                    .is_ok()
                {
                    self.next_tile = self.next_tile.saturating_add(1);
                    self.tiles.insert((i, j), id);
                }
            }
        }
    }

    /// The first of `near` that a box of `half` extents at `pose` overlaps, of those the layers
    /// `groups` let it meet.
    pub(crate) fn met(
        &self,
        near: &[EntityId],
        half: [f64; 3],
        pose: Pose,
        groups: Groups,
    ) -> Option<EntityId> {
        let physics = self.physics.as_ref()?;
        let probe = Probe::Box { half };
        near.iter()
            .copied()
            .find(|id| physics.overlaps(*id, &probe, pose, groups) == Ok(true))
    }

    /// The first of `near` that stands in the way of a box of `half` extents at `pose`
    /// ([`Self::met`]), but not the solid a body whose sole is `sole` stands on
    /// ([`Self::under_foot`]): to the choice of a fall, what is under its feet is the ground,
    /// and the edge of that ground is for the settling to find. The swing itself asks
    /// [`Self::met`].
    pub(crate) fn blocked(
        &self,
        near: &[EntityId],
        half: [f64; 3],
        pose: Pose,
        sole: [f64; 3],
        groups: Groups,
    ) -> Option<EntityId> {
        let physics = self.physics.as_ref()?;
        let probe = Probe::Box { half };
        near.iter().copied().find(|id| {
            physics.overlaps(*id, &probe, pose, groups) == Ok(true)
                && !self.under_foot(*id, sole, groups)
        })
    }

    /// Whether the solid `id` is right under the sole `sole` of a body: the one it stands on.
    pub(crate) fn under_foot(&self, id: EntityId, sole: [f64; 3], groups: Groups) -> bool {
        if !sole.iter().all(|v| v.is_finite()) {
            return false;
        }
        let Some(physics) = self.physics.as_ref() else {
            return false;
        };
        let pose = Pose {
            position: [sole[0], sole[1] - UNDER_FOOT_BELOW_M, sole[2]],
            rotation: [0.0, 0.0, 0.0, 1.0],
        };
        physics
            .overlaps(
                id,
                &Probe::Box {
                    half: UNDER_FOOT_HALF,
                },
                pose,
                groups,
            )
            .unwrap_or(false)
    }

    /// Puts the body of `id` here as a dynamic box.
    pub(crate) fn let_go(
        &mut self,
        id: EntityId,
        pose: Pose,
        size: [f64; 3],
        mass_kg: f64,
        velocity: Velocity,
        groups: Groups,
    ) -> bool {
        let physics = self.physics.get_or_insert_with(Physics::new);
        physics.remove(id);
        let half = size.map(|v| 0.5 * v);
        physics
            .add_dynamic(
                id,
                pose,
                Shape::Cuboid { half },
                [0.0; 3],
                Dynamic { mass_kg, velocity },
                material(),
            )
            .and_then(|()| physics.set_groups(id, groups))
            .and_then(|()| physics.pass_others(id))
            .is_ok()
    }

    /// Whether the body of `id` is a box here.
    pub(crate) fn has(&self, id: EntityId) -> bool {
        self.physics
            .as_ref()
            .is_some_and(|p| p.is_dynamic(id) == Some(true))
    }

    /// Turns the box of `id` with `angular`, radians a second, and wakes it.
    pub(crate) fn tip(&mut self, id: EntityId, velocity: Velocity) {
        if let Some(physics) = self.physics.as_mut() {
            let _ = physics.set_velocity(id, velocity);
        }
    }

    /// Takes the box of `id` out.
    pub(crate) fn take(&mut self, id: EntityId) {
        if let Some(physics) = self.physics.as_mut() {
            physics.remove(id);
        }
    }

    /// Steps the boxes one tick.
    pub(crate) fn step(&mut self) {
        if let Some(physics) = self.physics.as_mut().filter(|p| p.has_dynamic()) {
            physics.step();
        }
    }

    /// Where the box of `id` is, how it moves and whether it sleeps.
    pub(crate) fn read(&self, id: EntityId) -> Option<(Pose, Velocity, bool)> {
        let physics = self.physics.as_ref()?;
        Some((
            physics.pose(id).ok()?,
            physics.velocity(id).ok()?,
            physics.is_sleeping(id).ok()?,
        ))
    }
}

/// The cell in the middle of a tile, as [`patch`] takes it.
fn middle_of(tile: (i64, i64)) -> (isize, isize) {
    let of = |v: i64| {
        let cells = 2 * PATCH_CELLS as i64;
        isize::try_from(v.saturating_mul(cells).saturating_add(PATCH_CELLS as i64))
            .unwrap_or(isize::MAX / 2)
    };
    (of(tile.0), of(tile.1))
}

/// How a body and the ground under it grip.
fn material() -> Material {
    Material {
        friction: BODY_FRICTION,
        restitution: 0.0,
    }
}

/// Puts the colliders of `entity` into `physics`: whether it has any a body meets.
fn put(physics: &mut Physics, around: &Around<'_>, id: EntityId, entity: &Entity) -> bool {
    if entity.character().is_some() {
        return false;
    }
    match around.physics.kind(id) {
        Some(Kind::Dynamic) => {
            let heavy = around
                .physics
                .mass_properties(id)
                .is_ok_and(|(mass_kg, _)| mass_kg >= MOVES_A_BODY_KG);
            return heavy && physics.mirror(around.physics, id).is_ok();
        }
        Some(Kind::Fixed) => return physics.mirror(around.physics, id).is_ok(),
        None => {}
    }
    let fixed = Material {
        friction: colliders::FIXED_FRICTION,
        restitution: 0.0,
    };
    let made = match colliders::fixed(around.world, entity, around.heights.map(|h| &**h)) {
        Some(found) => colliders::insert(physics, id, found, fixed).is_ok(),
        None => trunk_of(entity, around.plants).is_ok_and(|trunk| {
            let pose = Pose {
                position: entity.position,
                rotation: [0.0, 0.0, 0.0, 1.0],
            };
            let half_height = 0.5 * trunk.length_m;
            physics
                .add_fixed(
                    id,
                    pose,
                    Shape::Cylinder {
                        half_height,
                        radius: trunk.radius_m,
                    },
                    [0.0, half_height, 0.0],
                    fixed,
                )
                .is_ok()
        }),
    };
    if made {
        let _ = physics.set_groups(id, (around.groups_of)(entity));
    }
    made
}
