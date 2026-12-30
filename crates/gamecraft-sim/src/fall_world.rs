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
//!
//! **The edge of the world stands here** as it stands in the walk: a character's centre stays
//! inside the terrain square (`motion::Surroundings::clamp_horizontal`), so a body's whole
//! stays inside it. The choice of a fall and its swing refuse a place any corner of whose
//! box lies beyond the square, and along a border within reach of a body that is not at rest
//! a wall stands just outside the ground ([`FallWorld::lay_walls`]), from a metre under its
//! lowest sample to [`WALL_ABOVE_M`] over its highest, its corners closed: a body cannot go
//! over the edge. Nothing of the ground is read for it before a border is near. Until
//! 2026-12-27 nothing held it: a body whose middle went beyond the last cell fell to
//! [`crate::FALL_FLOOR_M`], a kilometre down, and settled for 857 ticks.
//!
//! **The floor of the world is here too** for a body that is at it (2026-12-28): the people of
//! a vehicle that stopped at the floor under the rim, a character put under the ground. A
//! cuboid as wide as the square with its top on the floor under the body, and the walls below
//! the ground's lowest sample down to it, are laid only within reach of such a body, so the
//! body lands on the floor and lies there, kept inside the square, and a world where nobody is
//! at the floor keeps its fall world as it was. Until then the settling had no floor: a body
//! let go at the floor sank into it until its middle passed [`crate::FALL_FLOOR_M`].

use std::collections::BTreeMap;
use std::sync::Arc;

use gamecraft_world::{Entity, EntityId, HeightField, World};

use crate::felling::trunk_of;
use crate::parts::{PATCH_CELLS, patch};
use crate::physics::{Dynamic, Groups, Kind, Material, Physics, Pose, Probe, Shape, Velocity};
use crate::{PlantSpecies, SimError, SpatialIndex, colliders};

/// How far around a body that is not at rest the solids are in its world, metres.
pub(crate) const FALL_REACH_M: f64 = 4.0;
/// Coulomb friction of a body: cloth on the ground.
const BODY_FRICTION: f64 = 0.8;
/// The lightest rigid body that moves a fallen one, kilograms: what weighs less passes through
/// it, for a body here has no weight to push back with.
const MOVES_A_BODY_KG: f64 = 40.0;
/// The bit of the body numbers of the ground's tiles: no entity has such an id.
const TILE_BIT: u64 = 1 << 61;
/// The bit of the body numbers of the four walls at the borders of the terrain.
const WALL_BIT: u64 = 1 << 60;
/// The numbers, under [`WALL_BIT`], of the four walls below the ground and of the floor of the
/// world (the walls at the borders are 0 to 3).
const DEEP_WALL_FIRST: u64 = 4;
const FLOOR_NUMBER: u64 = 8;
/// How thick the floor of the world is, metres: its top is the floor. Thick enough that a
/// body let go in the air above it (one that died falling) cannot pass through it in a
/// substep: the fastest fall, 134 m/s, is 0.56 m a substep.
const FLOOR_THICK_M: f64 = 100.0;
/// How thick a wall at a border is, metres: it stands just outside the ground.
const WALL_THICK_M: f64 = 0.1;
/// How far a wall reaches over the highest sample of the terrain, metres: more than a body
/// stood on its end is tall, so nothing tips over it.
const WALL_ABOVE_M: f64 = 2.0;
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
    /// The walls at the four borders of the ground (west, east, north, south), where they stand.
    walls: [Option<EntityId>; 4],
    /// The floor of the world under a body at it ([`FallWorld::lay_the_floor`]), where it
    /// stands.
    floor: Option<EntityId>,
    /// The walls below the ground (west, east, north, south), down to the floor of the world,
    /// where they stand: for a body at the floor only.
    deep_walls: [Option<EntityId>; 4],
    /// The lowest and highest sample of the ground the walls were made from, and whether that
    /// is the ground here now (`false` after a change: read again at the next wall).
    walls_range: Option<(f64, f64, bool)>,
    /// How often the ground's range was read (tests only).
    #[cfg(test)]
    range_reads: std::cell::Cell<u64>,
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
                for wall in self.walls.into_iter().flatten() {
                    physics.remove(wall);
                }
                for deep in self.deep_walls.iter().flatten() {
                    physics.remove(*deep);
                }
                if let Some(floor) = self.floor.take() {
                    physics.remove(floor);
                }
            }
            self.tiles.clear();
            self.walls = [None; 4];
            self.deep_walls = [None; 4];
            if let Some((_, _, same)) = self.walls_range.as_mut() {
                *same = false;
            }
            self.ground = around.heights.cloned();
        }
        let Some(field) = around.heights else {
            return;
        };
        self.lay_walls(field, at);
        self.lay_the_floor(field, at);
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

    /// Puts a wall just outside every border of `field` that lies within reach of `at` and
    /// stands here yet ([module docs](self)): one cuboid a border, its inner face on the
    /// border, from a metre under the ground's lowest sample to [`WALL_ABOVE_M`] over its
    /// highest. West, east, north, south; in a corner two at once, whichever border the body's
    /// centre is nearer: a body hangs over either.
    ///
    /// Nothing of the ground is read before it is known that a border is near
    /// ([`FallWorld::borders_near`]): a body in the middle of a map of 2049 by 2049 samples
    /// reads none, where the whole range once cost four million reads a gather. The range
    /// itself is read once a ground ([`FallWorld::range`]) and kept, as the tiles are.
    fn lay_walls(&mut self, field: &Arc<HeightField>, at: [f64; 3]) {
        let near = Self::borders_near(field, at);
        if near.iter().all(|side| !side) {
            return;
        }
        let (low, high) = self.range(field);
        let (low, high) = (low - 1.0, high + WALL_ABOVE_M);
        if !(low.is_finite() && high.is_finite() && high > low) {
            return;
        }
        let [x0, z0] = field.min();
        let [x1, z1] = field.max();
        let t = WALL_THICK_M;
        let half_high = 0.5 * (high - low);
        let middle_y = 0.5 * (low + high);
        let (middle_x, middle_z) = (0.5 * (x0 + x1), 0.5 * (z0 + z1));
        // Each wall runs on to the outer face of the two it meets, so the corners are closed.
        let (half_x, half_z) = (0.5 * (x1 - x0) + 2.0 * t, 0.5 * (z1 - z0) + 2.0 * t);
        let walls = [
            (
                [x0 - 0.5 * t, middle_y, middle_z],
                [0.5 * t, half_high, half_z],
            ),
            (
                [x1 + 0.5 * t, middle_y, middle_z],
                [0.5 * t, half_high, half_z],
            ),
            (
                [middle_x, middle_y, z0 - 0.5 * t],
                [half_x, half_high, 0.5 * t],
            ),
            (
                [middle_x, middle_y, z1 + 0.5 * t],
                [half_x, half_high, 0.5 * t],
            ),
        ];
        for (side, (centre, half)) in walls.into_iter().enumerate() {
            let Some(wanted) = near.get(side).copied() else {
                continue;
            };
            let Some(slot) = self.walls.get_mut(side) else {
                continue;
            };
            if slot.is_some() || !wanted {
                continue;
            }
            let physics = self.physics.get_or_insert_with(Physics::new);
            let id = EntityId(WALL_BIT | side as u64);
            let pose = Pose {
                position: centre,
                rotation: [0.0, 0.0, 0.0, 1.0],
            };
            if physics.add_fixed_cuboid(id, pose, half, material()).is_ok() {
                *slot = Some(id);
            }
        }
    }

    /// Puts the floor of the world here, and the walls below the ground, for a body within
    /// reach of that floor ([module docs](self)): a cuboid as wide as the square, its top on
    /// the floor under the body ([`crate::floor_of_the_world`]: a terrain that lies lower than
    /// [`crate::FALL_FLOOR_M`] has its floor 1,000 m under its ground), and along a border
    /// within reach a wall from the floor to the foot of the wall that stands there, so a body
    /// at the rim is kept inside as a body on the ground is. Nothing is laid for a body higher
    /// than a reach over the floor: a world where nobody is at the floor keeps its fall world
    /// as it was, to the bit.
    fn lay_the_floor(&mut self, field: &Arc<HeightField>, at: [f64; 3]) {
        if !at.iter().all(|v| v.is_finite()) {
            return;
        }
        let floor = crate::floor_of_the_world(Some(field.as_ref()), at);
        if !(floor.is_finite() && at[1] <= floor + FALL_REACH_M) {
            return;
        }
        let [x0, z0] = field.min();
        let [x1, z1] = field.max();
        if !(x0 <= x1 && z0 <= z1) {
            return;
        }
        let t = WALL_THICK_M;
        let (half_x, half_z) = (0.5 * (x1 - x0) + 2.0 * t, 0.5 * (z1 - z0) + 2.0 * t);
        let (middle_x, middle_z) = (0.5 * (x0 + x1), 0.5 * (z0 + z1));
        // The walls below the ground, where a border is near: from a metre under the floor to
        // the foot of the wall of that border. The range of the ground is read only once a
        // border is near, as for the walls above.
        let near = Self::borders_near(field, at);
        let deep = near
            .iter()
            .any(|side| *side)
            .then(|| {
                let (low, _) = self.range(field);
                let (deep_low, deep_high) = (floor - 1.0, low - 1.0);
                (deep_low.is_finite() && deep_high.is_finite() && deep_high > deep_low)
                    .then_some((0.5 * (deep_high - deep_low), 0.5 * (deep_high + deep_low)))
            })
            .flatten();
        let walls = deep.map(|(half_high, middle_y)| {
            [
                (
                    [x0 - 0.5 * t, middle_y, middle_z],
                    [0.5 * t, half_high, half_z],
                ),
                (
                    [x1 + 0.5 * t, middle_y, middle_z],
                    [0.5 * t, half_high, half_z],
                ),
                (
                    [middle_x, middle_y, z0 - 0.5 * t],
                    [half_x, half_high, 0.5 * t],
                ),
                (
                    [middle_x, middle_y, z1 + 0.5 * t],
                    [half_x, half_high, 0.5 * t],
                ),
            ]
        });
        let floor_wanted = self.floor.is_none();
        let mut walls_wanted: Vec<(usize, [f64; 3], [f64; 3])> = Vec::new();
        for (side, (centre, half)) in walls.into_iter().flatten().enumerate() {
            let border_near = near.get(side).copied().unwrap_or(false);
            let stands = self.deep_walls.get(side).copied().flatten().is_some();
            if border_near && !stands {
                walls_wanted.push((side, centre, half));
            }
        }
        if !floor_wanted && walls_wanted.is_empty() {
            return;
        }
        let physics = self.physics.get_or_insert_with(Physics::new);
        if floor_wanted {
            let id = EntityId(WALL_BIT | FLOOR_NUMBER);
            let pose = Pose {
                position: [middle_x, floor - 0.5 * FLOOR_THICK_M, middle_z],
                rotation: [0.0, 0.0, 0.0, 1.0],
            };
            let half = [half_x, 0.5 * FLOOR_THICK_M, half_z];
            if physics.add_fixed_cuboid(id, pose, half, material()).is_ok() {
                self.floor = Some(id);
            }
        }
        for (side, centre, half) in walls_wanted {
            let Some(slot) = self.deep_walls.get_mut(side) else {
                continue;
            };
            let id = EntityId(WALL_BIT | (DEEP_WALL_FIRST + side as u64));
            let pose = Pose {
                position: centre,
                rotation: [0.0, 0.0, 0.0, 1.0],
            };
            if physics.add_fixed_cuboid(id, pose, half, material()).is_ok() {
                *slot = Some(id);
            }
        }
    }

    /// Which borders of `field` lie within reach of `at`: west, east, north, south. In a
    /// corner two are near, and both walls stand, whichever border the centre is nearer:
    /// a body 1.8 m long with its centre 0.9 m from one border and 1.0 m from the other
    /// hangs over either. Reads nothing of the ground but its square.
    fn borders_near(field: &HeightField, at: [f64; 3]) -> [bool; 4] {
        if !at.iter().all(|v| v.is_finite()) {
            return [false; 4];
        }
        let [x0, z0] = field.min();
        let [x1, z1] = field.max();
        if !(x0 <= x1 && z0 <= z1) {
            return [false; 4];
        }
        let reach = FALL_REACH_M + 1.0;
        let (dx, dz) = (at[0] - x0, at[2] - z0);
        let (wide, deep) = (x1 - x0, z1 - z0);
        let beside_x = dz >= -reach && dz <= deep + reach;
        let beside_z = dx >= -reach && dx <= wide + reach;
        [
            beside_x && dx <= reach,
            beside_x && wide - dx <= reach,
            beside_z && dz <= reach,
            beside_z && deep - dz <= reach,
        ]
    }

    /// The lowest and highest sample of `field`, read once a ground and kept until the ground
    /// changes: the whole range is a walk over every sample.
    fn range(&mut self, field: &Arc<HeightField>) -> (f64, f64) {
        if let Some((low, high, same)) = self.walls_range
            && same
        {
            return (low, high);
        }
        let (low, high) = field.height_range();
        let range = (f64::from(low), f64::from(high));
        #[cfg(test)]
        self.range_reads
            .set(self.range_reads.get().saturating_add(1));
        self.walls_range = Some((range.0, range.1, true));
        range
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
    #[allow(clippy::too_many_arguments)]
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

    /// Puts the box of `id` at `pose`, at rest: where a drag left its record
    /// ([`crate::Sim::drag_fallen`]), so the settling goes on from there.
    pub(crate) fn teleport_still(&mut self, id: EntityId, pose: Pose) -> Result<(), SimError> {
        let Some(physics) = self.physics.as_mut() else {
            return Ok(());
        };
        physics.teleport_still(id, pose, true)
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

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    /// A field of `cols` by `rows` samples, `cell` metres apart, every sample `high` but the
    /// first, which is `low`: as a terrain is built. A grid holds at most 513 nodes, so a
    /// larger one is a heightmap.
    fn field(cols: u32, rows: u32, cell: f64, low: f32, high: f32) -> Arc<HeightField> {
        use gamecraft_world::{Heightmap, Terrain, TerrainSource};
        let mut world = World::new("the edge", 7);
        let source = if cols <= 513 && rows <= 513 {
            TerrainSource::Grid {
                cols,
                rows,
                heights: (0..cols * rows)
                    .map(|i| f64::from(if i == 0 { low } else { high }))
                    .collect::<Vec<f64>>()
                    .into(),
            }
        } else {
            let tiles = Heightmap::from_samples(cols, rows, |c, r| {
                f64::from(if c == 0 && r == 0 { low } else { high })
            })
            .unwrap_or_default();
            TerrainSource::Heightmap {
                cols,
                rows,
                content: Heightmap::content_text(tiles.content_hash()),
                tiles,
            }
        };
        world.terrain = Some(Terrain {
            size_m: cell * f64::from(cols - 1),
            cell_m: cell,
            source,
            ..Terrain::default()
        });
        Arc::new(world.terrain.as_ref().unwrap().build().unwrap())
    }

    /// The ground read for the walls: none for a body in the middle of a large map, however
    /// often it is gathered; once a ground at the edge, however many bodies.
    #[test]
    fn the_walls_read_the_ground_once_at_the_edge_and_never_in_the_middle() {
        // 2049 by 2049 samples a metre apart: a large map, 2048 m across, its middle at the
        // origin and its east edge at x = 1024.
        let field = field(2049, 2049, 1.0, -3.0, 40.0);
        let mut world = FallWorld::default();
        let middle = [0.0, 0.0, 0.0];
        let start = Instant::now();
        for _ in 0..50 {
            world.lay_walls(&field, middle);
        }
        println!(
            "50 gathers in the middle of a 2049 by 2049 map: {:.0} us",
            start.elapsed().as_secs_f64() * 1e6
        );
        assert_eq!(
            world.range_reads.get(),
            0,
            "no border is near: nothing is read"
        );
        assert!(world.walls.iter().all(|wall| wall.is_none()));

        let edge = [1023.0, 0.0, 0.0];
        for _ in 0..50 {
            world.lay_walls(&field, edge);
        }
        assert_eq!(world.range_reads.get(), 1, "once a ground, for 50 gathers");
        assert_eq!(
            world.walls.iter().filter(|wall| wall.is_some()).count(),
            1,
            "the east wall"
        );
    }

    /// Near two borders, in each of the four corners, both walls stand after the first
    /// gather: a body in a corner hangs over either border, whichever its centre is nearer.
    #[test]
    fn both_walls_of_a_corner_stand_at_the_first_gather() {
        let field = field(129, 129, 1.0, -3.0, 40.0);
        let [x0, z0] = field.min();
        let [x1, z1] = field.max();
        for (corner, x, z) in [
            ("south-west", x0 + 0.9, z0 + 1.0),
            ("south-east", x1 - 0.9, z0 + 1.0),
            ("north-west", x0 + 0.9, z1 - 1.0),
            ("north-east", x1 - 0.9, z1 - 1.0),
        ] {
            let mut world = FallWorld::default();
            world.lay_walls(&field, [x, 0.0, z]);
            let made: Vec<usize> = world
                .walls
                .iter()
                .enumerate()
                .filter(|(_, wall)| wall.is_some())
                .map(|(side, _)| side)
                .collect();
            println!("{corner}: walls {made:?} after one gather");
            assert_eq!(
                made.len(),
                2,
                "{corner}: both borders, not the nearest alone"
            );
            assert_eq!(world.range_reads.get(), 1, "{corner}: the range once");
        }
    }
}
