//! Solid shapes and solid models as the simulation sees them: footprints, tops, and pushing a
//! character's circle out of them. A solid model is one solid per part of its collider: its
//! bounding box, with the `mesh` collider each part of its own geometry, with the `convex`
//! collider each hull of its mesh and with the `decomposed` collider each convex part of its
//! meshes, met as a tipped box is: by its corners and the triangles
//! between them ([`Facets`]), and with the `trimesh` collider the triangles of each of its
//! collision meshes ([`Mesh`]): a wall's shadow pushes the circle off, a floor is ground where
//! it covers, a low roof stops a rise, and nothing is pushed out of what has no inside.

use std::collections::BTreeMap;
use std::sync::Arc;

use gamecraft_math::{Orientation, Portable, deg_to_rad};
use gamecraft_world::{
    ConvexHull, Entity, EntityId, HeightField, ModelBox, ModelPart, ShapeKind, World,
    prism::{contains, nearest_edge},
};

use crate::STEP_HEIGHT_M;
use crate::derived::Derived;
use crate::index::SpatialIndex;
use crate::placed::{PlacedMesh, Triangle};

/// Below this horizontal distance, metres, two centres count as one point and a push takes the
/// fixed +X axis instead of the (undefined) direction between them.
const MIN_PUSH_DISTANCE_M: f64 = 1e-12;
/// How far into a solid the top of a rising head may already be for the solid to still count
/// as the ceiling that stopped it, metres.
const CEILING_TOLERANCE_M: f64 = 0.01;

/// How far above or below a top, metres, a character's feet may be and still rest on it when
/// its circle overlaps that top ([`Solid::is_ledge`]). The simulation puts feet on a top
/// exactly, so this only tells a top from any other height.
const ON_THE_TOP_M: f64 = 1e-9;

/// How far a character's circle may be in a body and still rest on it, metres: no more than
/// the rounding of a push ([`Solid::body_overlap`]). A push puts the circle a radius from a
/// face, and read back that distance is a radius give or take a rounding of the coordinates
/// (a circle resting on a face at -2 of a body centred on the origin is 0.2999999999999998
/// from it); a few of those are 1e-10 even at the coordinate limit of the world. What a
/// place clear of every solid may still be in one ([`crate::motion`], `after_bodies`).
pub(crate) const RESTING_ON_A_BODY_M: f64 = 1e-9;

/// How far apart, metres, the samples lie that find where a line enters a prism grown by a
/// circle ([`Prism::along`]); halved while the circle is smaller than twice this. A prism's
/// walls are at least a step apart once grown by a character's circle.
const ALONG_STEP_M: f64 = 0.1;

/// How many times the stretch between a sample outside a prism and one inside it is halved
/// to place the entry ([`Prism::along`]).
const ALONG_BISECTIONS: u32 = 24;

/// How many times a circle is pushed off a prism's walls in one go: a corner takes two, a
/// notch between three walls three.
const PRISM_PUSH_PASSES: usize = 8;

/// How many times a circle is pushed off a mesh's triangles in one go: a corner takes two.
const MESH_PUSH_PASSES: usize = 8;

/// Below this share of a triangle's squared area the shadow it throws on the ground plane
/// counts as a line (a wall, or near enough upright): a slope of a million to one.
const VERTICAL_SHARE: f64 = 1e-12;

/// Most cells of the grid a mesh's triangles are filed in along an axis: what a question
/// about a circle looks at is the few triangles whose shadow crosses the cells around it.
const MESH_GRID_CELLS: usize = 64;

/// Smallest side of a cell of that grid, metres.
const MESH_CELL_MIN_M: f64 = 0.25;

/// The horizontal outline of a solid, in its own frame.
#[derive(Clone, Debug, PartialEq)]
enum Footprint {
    /// A box: half extents along its local x and z, and the sine and cosine of its rotation.
    Rect {
        half_x: f64,
        half_z: f64,
        sin: f64,
        cos: f64,
    },
    /// An upright cylinder of this radius.
    Circle { radius: f64 },
    /// A sphere of this radius, centred half way between bottom and top.
    Ball { radius: f64 },
    /// A box tipped by a pitch or a roll: where it is drawn is where it is solid, by its
    /// corners.
    Tilted(Box<Facets>),
    /// A prism standing upright: solid between its outline and its holes, from its bottom to
    /// its top, met as a box is met. One on the terrain has its walls down to the ground
    /// under their corners ([`Prism::on_the_ground`]).
    Prism(Box<Prism>),
    /// The convex hull of a model's mesh, on the world axes: where its corners and triangles
    /// put its surface is where it is solid, met as a tipped box is.
    Convex(Box<Facets>),
    /// The triangles of a model's `trimesh` collider, on the world axes: where they are is
    /// where they meet, with no inside to be pushed out of (the last footprint, so the ones
    /// before keep their number, as a state hash writes it).
    Mesh(Box<Mesh>),
}

/// A triangle mesh on the world axes ([`gamecraft_world::TriMesh`], a model's `trimesh`
/// collider): where its triangles are is where it meets. The shadow a wall throws on the
/// ground plane pushes a character's circle off it, from its foot up to its top; a floor, a
/// ramp or a bridge deck is ground under the point it covers, however it slopes; a surface
/// over the circle between a step above the feet and the head is pushed out of, as a low
/// roof is. The mesh has no inside: a character is never carried out of it, only off the
/// triangles its circle meets, so a courtyard, the far side of a wall drawn once and the
/// space under a bridge are free where they are.
#[derive(Clone, Debug, PartialEq)]
struct Mesh {
    /// The mesh's triangles on the world axes, in the order of its indices: shared with the
    /// placed copy a ray cuts ([`PlacedMesh`]), so a solid model keeps them once. Those that
    /// are nothing (a corner that is not finite, no area) are met by nothing: the grid
    /// leaves them out.
    triangles: Arc<[Triangle]>,
    /// The grid over the box around them: for each cell, in row-major order, the triangles
    /// whose shadow crosses it, in index order.
    grid: Vec<Vec<u32>>,
    /// The columns and the rows of the grid, and the side of a cell, metres.
    cols: usize,
    rows: usize,
    cell: f64,
    /// The corner of the grid with the lowest x and z.
    origin: [f64; 2],
    /// The smallest box around the triangles' corners, world x and z: `(min, max)`.
    bounds: ([f64; 2], [f64; 2]),
    /// How far the farthest corner lies from the centre of the footprint (the entity's
    /// position).
    reach: f64,
}

/// Where a circle touches a triangle of a mesh on the ground plane.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Touch {
    /// The point of the triangle's shadow nearest to the circle's centre.
    point: [f64; 2],
    /// Out of the shadow at `point`: away from the edge of the shadow nearest the centre, or
    /// for a wall the way its front faces.
    outward: [f64; 2],
    /// Whether the centre lies in the shadow (a wall's shadow, a line, holds nothing).
    inside: bool,
    /// The lowest and the highest the triangle's surface reaches within the circle.
    low: f64,
    high: f64,
    /// Whether the triangle is a wall to the ground plane: its shadow is a line.
    wall: bool,
}

/// A prism in the world ([`gamecraft_world::ShapeKind::Prism`]): its rings as world x and z,
/// the outline counter-clockwise as the algebra counts it and each hole clockwise, and what
/// follows from them for the queries. The last footprint: the ones before keep their number,
/// as a state hash writes it.
#[derive(Clone, Debug, PartialEq)]
struct Prism {
    /// The rings: the outline, then each hole.
    rings: Vec<Vec<[f64; 2]>>,
    /// The smallest box around the rings, world x and z: `(min, max)`.
    bounds: ([f64; 2], [f64; 2]),
    /// How far the farthest point of the rings lies from the centre of the footprint.
    reach: f64,
    /// A prism on the terrain (`shape.base` `terrain`): its walls go down to the ground
    /// under their corners, so its bottom is the lowest of them, and it is made again when
    /// the ground is another field ([`Solids::set_ground`]).
    on_the_ground: bool,
}

/// A solid with flat faces on the world axes: a box tipped by a pitch or a roll (a box that
/// is not tipped is a [`Footprint::Rect`], as it always was), or the convex hull of a model's
/// mesh. Its corners and the triangles between them say where its surface is under a point;
/// the outline they leave on the ground plane is what a character's circle is pushed out of.
#[derive(Clone, Debug, PartialEq)]
struct Facets {
    /// The corners. For a tipped box, bit 0 of the index says +x, bit 1 +y and bit 2 +z, in
    /// the box's own frame.
    points: Vec<[f64; 3]>,
    /// The triangles between the corners, each facing out of the solid.
    faces: Vec<[u32; 3]>,
    /// The outline: the corners' x and z that have others inside them left out, in order
    /// round the solid (counter-clockwise in the x, z plane); fewer than three when it is
    /// seen edge-on.
    hull: Vec<[f64; 2]>,
}

/// A tipped box is [`Facets`]: its eight corners and the twelve triangles between them.
type Tilted = Facets;

/// One solid shape of the running world, sized and placed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Solid {
    /// World x and z of the centre of the footprint (the entity's position).
    centre: [f64; 2],
    /// World y of the base.
    bottom: f64,
    /// World y of the top.
    top: f64,
    footprint: Footprint,
}

/// The solids made once at a take-over: the solids of the shapes and models of the world
/// as it was taken over, in id order, each knowing the entity it is on, and the ground they
/// were made from. Shared by every copy of the simulation ([`crate::derived`]): a copy copies
/// a pointer, and a take-over makes them its own again ([`Solids::add`], [`Solids::renew`]).
/// With them, made at the same moments, the placed triangles of the models with a `trimesh`
/// collider that stand still, for a ray to cut ([`Solids::placed_meshes_of`]). The panels of
/// the doors and the solids of the moving bodies are the ticks' and are kept apart, in
/// [`Solids`].
#[derive(Clone, Debug, Default)]
pub(crate) struct Fixed {
    /// The solids, in id order, an entity's shape before its model.
    solids: Vec<Solid>,
    /// The entity of each solid, in the same order: sorted.
    owners: Vec<EntityId>,
    /// The placed triangles of every model with a `trimesh` collider on an entity that is
    /// neither a body nor a character nor a door, by entity in id order and, of one entity,
    /// in the order the world gives its meshes: what a ray cuts instead of placing the
    /// mesh again. Shared with the solids of a solid model.
    meshes: Vec<(EntityId, Arc<PlacedMesh>)>,
    /// The entities with a solid whose ring of places can lie far from it
    /// ([`Solid::rings_wide`]), sorted: few, and found without the index ([`Solids::ringed`]).
    wide: Vec<EntityId>,
    /// The ground the solids of the prisms on it were made from ([`Solids::add`],
    /// [`Solids::set_ground`]).
    ground: Option<Arc<HeightField>>,
}

impl Fixed {
    /// How many elements the fixed solids hold: the solids and their owners.
    pub(crate) fn count(&self) -> usize {
        self.solids.len() + self.owners.len() + self.meshes.len()
    }

    /// Adds the solids and the placed meshes of `e` to a fresh `Fixed`, where [`Solids::add`]
    /// and [`Solids::renew`] read them: `false` when there are none. A door's panel is where
    /// its swing has it ([`Solids::set_door`]), not where the entity was made: a door gets no
    /// fixed solid and no placed mesh, at a whole take-over nor at a listed one.
    fn filling(&mut self, world: &World, e: &Entity) -> bool {
        if e.door().is_some() {
            return false;
        }
        let mut added = false;
        if let Some(solid) = Solid::from_entity(e, self.ground.as_deref()) {
            self.solids.push(solid);
            self.owners.push(e.id);
            added = true;
        }
        let still = e.character().is_none() && e.body().is_none();
        // A solid model's parts are solids; a `trimesh` collider's triangles are kept placed
        // for a ray, whether the model is solid or not.
        let solid_model = still && e.model().is_some_and(|m| m.solid);
        let for_a_ray = still && PlacedMesh::kept_for(world, e);
        let centre = [e.position[0], e.position[2]];
        if solid_model || for_a_ray {
            let mut solids: Vec<Solid> = Vec::new();
            let mut meshes: Vec<Arc<PlacedMesh>> = Vec::new();
            world.model_parts_placed(e, &mut |part, material| match part {
                ModelPart::Box(b) => {
                    if solid_model && let Some(s) = Solid::from_box(&b) {
                        solids.push(s);
                    }
                }
                ModelPart::Hull(hull) => {
                    if solid_model && let Some(s) = Solid::from_hull(&hull) {
                        solids.push(s);
                    }
                }
                ModelPart::Mesh(mesh) => {
                    // Placed once: the ray's copy, which the solid shares.
                    let placed = for_a_ray.then(|| Arc::new(PlacedMesh::of(&mesh, material)));
                    if let Some(placed) = &placed {
                        meshes.push(Arc::clone(placed));
                    }
                    if solid_model
                        && let Some(s) = Solid::from_triangles(
                            placed.map_or_else(
                                || mesh.triangles().filter(Solid::something).collect(),
                                |placed| placed.shared(),
                            ),
                            centre,
                        )
                    {
                        solids.push(s);
                    }
                }
            });
            added |= !solids.is_empty() || !meshes.is_empty();
            self.solids.extend(solids);
            self.meshes
                .extend(meshes.into_iter().map(|mesh| (e.id, mesh)));
            self.owners.extend(std::iter::repeat_n(
                e.id,
                self.solids.len() - self.owners.len(),
            ));
        }
        added
    }
}

/// Every solid shape and solid model of a world, in id order (an entity's shape before its
/// model's boxes), each knowing the entity it is on. Shapes and models on character entities are
/// left out: characters do not collide with each other in M0.
#[derive(Clone, Debug, Default)]
pub(crate) struct Solids {
    /// The solids made once at a take-over ([`Fixed`]).
    fixed: Derived<Fixed>,
    /// The panel of each door, where its swing has it ([`crate::doors`]): written every tick
    /// it moves, so it is kept apart from the solids made once.
    doors: BTreeMap<EntityId, Solid>,
    /// The solids of each moving body, one per convex part of its shape (one for a box, a
    /// ball, a cylinder or the hull of a `convex` model): rewritten where the physics left
    /// the body in every tick it moved.
    moving: BTreeMap<EntityId, Vec<Solid>>,
}

impl Solids {
    /// Adds the solids of `e`: its solid shape, then its model's boxes; and the placed
    /// triangles of its `trimesh` collider, for a ray. Called for the entities of a world in
    /// id order, where the rest is derived from them ([`Sim::replace_world`]).
    pub(crate) fn add(&mut self, world: &World, e: &Entity) {
        let mut now = Fixed {
            ground: self.fixed.ground.clone(),
            ..Fixed::default()
        };
        if !now.filling(world, e) {
            return;
        }
        // Only now are the solids made this simulation's own: an entity without solids or
        // placed meshes copies nothing.
        let fixed = self.fixed.own();
        if now.solids.iter().any(Solid::rings_wide) {
            fixed.wide.push(e.id);
        }
        fixed.solids.extend(now.solids);
        fixed.owners.extend(now.owners);
        fixed.meshes.extend(now.meshes);
    }

    /// The ground the solids are made from: that of the prisms on it is made again when it
    /// is another field than the one they were made from (the same field under a change that
    /// does not touch it, so nothing is made then). A prism on it stands on the entity's base
    /// until the ground is known.
    pub(crate) fn set_ground(&mut self, ground: Option<Arc<HeightField>>, world: &World) {
        let same = match (&self.fixed.ground, &ground) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        let fixed = self.fixed.own();
        for (solid, owner) in fixed.solids.iter_mut().zip(&fixed.owners) {
            if let Footprint::Prism(prism) = &solid.footprint
                && prism.on_the_ground
                && let Some(entity) = world.entity(*owner)
                && let Some(now) = Solid::from_entity(entity, ground.as_deref())
            {
                *solid = now;
            }
        }
        fixed.ground = ground;
    }

    /// Brings the solids from the entities they were made for to those of `world` for the
    /// entities `ids` (in id order): the solids each had go out and the ones it has now come
    /// in where they belong, and so with the placed meshes of a ray. The same as adding
    /// every entity of `world` in id order, and one pass over the solids whatever the number
    /// of `ids`.
    pub(crate) fn renew(&mut self, world: &World, ids: &[EntityId]) {
        // What each entity has now, and whether any of them had a solid or a placed mesh.
        // When none did and none does (a change that touches characters only) there is
        // nothing to renew: checked before anything is made this simulation's own, so a
        // copy's solids stay shared.
        let mut had = false;
        let mut now: Vec<(EntityId, Vec<Solid>)> = Vec::new();
        let mut now_meshes: Vec<(EntityId, Vec<Arc<PlacedMesh>>)> = Vec::new();
        for &id in ids {
            let from = self.fixed.owners.partition_point(|&owner| owner < id);
            let to = self.fixed.owners.partition_point(|&owner| owner <= id);
            had |= to > from;
            had |= self.has_placed_meshes(id);
            if let Some(entity) = world.entity(id) {
                let mut fixed = Fixed {
                    ground: self.fixed.ground.clone(),
                    ..Fixed::default()
                };
                if fixed.filling(world, entity) {
                    if !fixed.solids.is_empty() {
                        now.push((id, fixed.solids));
                    }
                    if !fixed.meshes.is_empty() {
                        let meshes = fixed
                            .meshes
                            .into_iter()
                            .map(|(_, mesh)| mesh)
                            .collect::<Vec<_>>();
                        now_meshes.push((id, meshes));
                    }
                }
            }
        }
        if !had && now.is_empty() && now_meshes.is_empty() {
            return;
        }
        let fixed = self.fixed.own();
        fixed.wide.retain(|id| ids.binary_search(id).is_err());
        fixed.wide.extend(
            now.iter()
                .filter(|(_, solids)| solids.iter().any(Solid::rings_wide))
                .map(|(id, _)| *id),
        );
        fixed.wide.sort_unstable();
        // The placed meshes as they stand, taken out whole (each is a pointer).
        let mut old_meshes = std::mem::take(&mut fixed.meshes).into_iter().peekable();
        let mut now_meshes = now_meshes.into_iter().peekable();
        let mut meshes: Vec<(EntityId, Arc<PlacedMesh>)> =
            Vec::with_capacity(old_meshes.len() + now_meshes.len());
        for &id in ids {
            while old_meshes.peek().is_some_and(|(owner, _)| *owner < id) {
                if let Some(entry) = old_meshes.next() {
                    meshes.push(entry);
                }
            }
            // What the entity had goes out; what it has now comes in below.
            while old_meshes.peek().is_some_and(|(owner, _)| *owner == id)
                && old_meshes.next().is_some()
            {}
            if let Some((_, added)) = now_meshes.next_if(|&(there, _)| there == id) {
                meshes.extend(added.into_iter().map(|mesh| (id, mesh)));
            }
        }
        meshes.extend(old_meshes);
        fixed.meshes = meshes;
        let mut solids = Vec::with_capacity(fixed.solids.len());
        let mut owners = Vec::with_capacity(fixed.owners.len());
        // The solids as they stand, taken out whole: each that stays is moved, not copied
        // (a tipped box owns what it holds).
        let mut old = std::mem::take(&mut fixed.solids)
            .into_iter()
            .zip(std::mem::take(&mut fixed.owners))
            .peekable();
        let mut now = now.into_iter().peekable();
        for &id in ids {
            while old.peek().is_some_and(|(_, owner)| *owner < id) {
                if let Some((solid, owner)) = old.next() {
                    solids.push(solid);
                    owners.push(owner);
                }
            }
            // The solids the entity had go out; its own come in below.
            while old.peek().is_some_and(|(_, owner)| *owner == id) && old.next().is_some() {}
            if let Some((_, added)) = now.next_if(|&(there, _)| there == id) {
                let count = added.len();
                solids.extend(added);
                owners.extend(std::iter::repeat_n(id, count));
            }
        }
        for (solid, owner) in old {
            solids.push(solid);
            owners.push(owner);
        }
        fixed.solids = solids;
        fixed.owners = owners;
    }

    /// How many elements the fixed solids hold: the solids and their owners.
    #[cfg(test)]
    pub(crate) fn count(&self) -> usize {
        self.fixed.count()
    }

    /// Rebuild the moving colliders of a body that was successfully installed in physics:
    /// one per convex part of its shape, each where the body stands.
    pub(crate) fn update_body(&mut self, world: &World, id: EntityId) {
        let solids = world
            .entity(id)
            .and_then(|entity| Solid::from_body(world, entity))
            .filter(|solids| !solids.is_empty());
        if let Some(solids) = solids {
            self.moving.insert(id, solids);
        } else {
            self.moving.remove(&id);
        }
    }

    pub(crate) fn remove_body(&mut self, id: EntityId) {
        self.moving.remove(&id);
    }

    /// Puts the panel of door `id` where its entity stands in `world`; away when the entity
    /// is no door with a solid box anymore.
    pub(crate) fn set_door(&mut self, world: &World, id: EntityId) {
        let ground = self.fixed.ground.clone();
        match world
            .entity(id)
            .filter(|e| e.door().is_some())
            .and_then(|entity| Solid::from_entity(entity, ground.as_deref()))
        {
            Some(solid) => {
                self.doors.insert(id, solid);
            }
            None => {
                self.doors.remove(&id);
            }
        }
    }

    /// Keeps the panels of the doors among `ids` only.
    pub(crate) fn retain_doors(&mut self, ids: &[EntityId]) {
        self.doors.retain(|id, _| ids.contains(id));
    }

    pub(crate) fn clear_bodies(&mut self) {
        self.moving.clear();
    }

    pub(crate) fn has_bodies(&self) -> bool {
        !self.moving.is_empty()
    }

    /// The moving colliders of the body `id`, one per convex part of its shape, each where
    /// the body stands; nothing for an entity that is no body the physics moves.
    pub(crate) fn moving(&self, id: EntityId) -> impl Iterator<Item = &Solid> {
        self.moving.get(&id).into_iter().flatten()
    }

    /// Whether the body `id` has its colliders where it stands now.
    pub(crate) fn is_moving(&self, id: EntityId) -> bool {
        self.moving.contains_key(&id)
    }

    pub(crate) fn all_including_bodies(&self) -> Vec<&Solid> {
        if self.moving.is_empty() && self.doors.is_empty() {
            return self.fixed.solids.iter().collect();
        }
        let mut owned: Vec<_> = self
            .fixed
            .owners
            .iter()
            .zip(&self.fixed.solids)
            .chain(
                self.moving
                    .iter()
                    .flat_map(|(id, solids)| solids.iter().map(move |solid| (id, solid))),
            )
            .chain(&self.doors)
            .collect();
        owned.sort_by_key(|(id, _)| **id);
        owned.into_iter().map(|(_, solid)| solid).collect()
    }

    /// The solids of the entities `ids`, each with the entity it is on, in the order they
    /// have in [`Solids::all_including_bodies`]: what a walk over every solid would meet among them.
    pub(crate) fn owned_by(&self, ids: &[EntityId]) -> Vec<(EntityId, &Solid)> {
        let mut out = Vec::with_capacity(ids.len());
        for &id in ids {
            let from = self.fixed.owners.partition_point(|&o| o < id);
            let to = self.fixed.owners.partition_point(|&o| o <= id);
            let solids = self.fixed.solids.get(from..to).into_iter().flatten();
            let owners = self.fixed.owners.get(from..to).into_iter().flatten();
            for (solid, owner) in solids.zip(owners) {
                out.push((*owner, solid));
            }
            out.extend(
                self.moving
                    .get(&id)
                    .into_iter()
                    .flatten()
                    .map(|solid| (id, solid)),
            );
            out.extend(self.doors.get(&id).map(|solid| (id, solid)));
        }
        out
    }

    /// The solids of the entities `ids` (sorted, each once), in the order they have in
    /// [`Solids::all_including_bodies`]: what a walk over every solid would meet among them, in that order.
    pub(crate) fn of_ids<'a>(&'a self, ids: &[EntityId]) -> Vec<&'a Solid> {
        let mut out = Vec::with_capacity(ids.len());
        for &id in ids {
            let from = self.fixed.owners.partition_point(|&o| o < id);
            let to = self.fixed.owners.partition_point(|&o| o <= id);
            out.extend(self.fixed.solids.get(from..to).into_iter().flatten());
            out.extend(self.moving.get(&id).into_iter().flatten());
            out.extend(self.doors.get(&id));
        }
        out
    }

    /// The solids of the entities `ids` that stand still: [`Solids::of_ids`] without the
    /// moving bodies, in its order. What a body that is down is pushed out of
    /// ([`crate::motion`], `Surroundings::push_out_of_still`): a vehicle's hull or a crate
    /// that comes onto it passes over it and does not carry it along (2026-12-31).
    pub(crate) fn of_ids_still(&self, ids: &[EntityId]) -> Vec<&Solid> {
        let mut out = Vec::with_capacity(ids.len());
        for &id in ids {
            let from = self.fixed.owners.partition_point(|&o| o < id);
            let to = self.fixed.owners.partition_point(|&o| o <= id);
            out.extend(self.fixed.solids.get(from..to).into_iter().flatten());
            out.extend(self.doors.get(&id));
        }
        out
    }

    /// Every solid that stands still: the fixed ones, then the panels of the doors. What
    /// [`Solids::all_including_bodies`] is for a body that is down
    /// ([`crate::motion`], `Surroundings::push_out_of_still`]).
    pub(crate) fn all_still(&self) -> Vec<&Solid> {
        self.fixed
            .solids
            .iter()
            .chain(self.doors.values())
            .collect()
    }

    /// The shapes and models of the world (not the bodies of characters), each with the
    /// entity it is on, in id order: what a cover query looks around
    /// ([`crate::cover`]).
    pub(crate) fn with_owners(&self) -> impl Iterator<Item = (EntityId, &Solid)> {
        self.fixed.owners.iter().copied().zip(&self.fixed.solids)
    }

    /// Those of [`Solids::with_owners`] on the entity `id`, in the same order.
    pub(crate) fn of_owner(&self, id: EntityId) -> impl Iterator<Item = &Solid> {
        let from = self.fixed.owners.partition_point(|&o| o < id);
        let to = self.fixed.owners.partition_point(|&o| o <= id);
        self.fixed.solids.get(from..to).into_iter().flatten()
    }

    /// The placed triangles of the `trimesh` collider of the model of the entity `id`, in the
    /// order the world gives its meshes, where the entity stands still and has any: what a
    /// ray cuts instead of placing the mesh again ([`crate::placed`]). Empty for a body, a
    /// character, a door, and an entity whose model keeps no placed copy.
    pub(crate) fn placed_meshes_of(&self, id: EntityId) -> impl Iterator<Item = &Arc<PlacedMesh>> {
        let (from, to) = self.placed_range(id);
        self.fixed
            .meshes
            .get(from..to)
            .into_iter()
            .flatten()
            .map(|(_, mesh)| mesh)
    }

    /// Whether the entity `id` has placed meshes ([`Solids::placed_meshes_of`]).
    pub(crate) fn has_placed_meshes(&self, id: EntityId) -> bool {
        let (from, to) = self.placed_range(id);
        to > from
    }

    /// Where the entity `id`'s placed meshes are in [`Fixed::meshes`], sorted as they are.
    fn placed_range(&self, id: EntityId) -> (usize, usize) {
        (
            self.fixed.meshes.partition_point(|(owner, _)| *owner < id),
            self.fixed.meshes.partition_point(|(owner, _)| *owner <= id),
        )
    }

    /// Those of [`Solids::with_owners`] whose ring of places `clearance` metres outside them
    /// ([`Solid::around`]) can come within `reach` metres of `p` (x, z), in the same order:
    /// through `index`, without a walk over every solid. A box's ring hugs it; the ring of any
    /// other solid lies around its centre at its reach, so a long thin one's lies far from its
    /// footprint: up to [`RING_NARROW_M`] the search is that much wider, and the few wider
    /// ones are always among the answer.
    pub(crate) fn ringed(
        &self,
        index: &SpatialIndex,
        p: [f64; 2],
        reach: f64,
        clearance: f64,
    ) -> Vec<(EntityId, &Solid)> {
        let mut ids = index.near(p, reach + 2.0 * (RING_NARROW_M + clearance));
        ids.extend(&self.fixed.wide);
        ids.sort_unstable();
        ids.dedup();
        ids.into_iter()
            .flat_map(|id| self.of_owner(id).map(move |solid| (id, solid)))
            .collect()
    }
}

/// A solid that is no upright box and reaches farther than this from its centre, metres, is
/// one of the wide ones ([`Solids::ringed`]).
const RING_NARROW_M: f64 = 4.0;

impl Solid {
    /// The solids of an entity's body where it stands: one for a box, a ball, a cylinder or
    /// the hull of a `convex` model, and one per convex part of a `decomposed` model. `None`
    /// when there is none that is finite.
    fn from_body(world: &World, entity: &Entity) -> Option<Vec<Solid>> {
        use crate::physics::Shape;

        let spec = crate::colliders::dynamic(world, entity).ok()?;
        let orientation = entity.orientation();
        let center = add(entity.position, orientation.turn(spec.at));
        let [cx, cy, cz] = center;
        let one = match spec.shape {
            Shape::Cuboid { half } => Self::from_box(&ModelBox {
                center,
                half,
                yaw_deg: orientation.yaw_deg,
                pitch_deg: orientation.pitch_deg,
                roll_deg: orientation.roll_deg,
            }),
            // A body of a model's hull: where the entity puts it, as a tipped box is met.
            Shape::Convex { hull } => {
                let placed = hull.placed([1.0; 3], &orientation, entity.position)?;
                return Self::from_hull(&placed).map(|solid| vec![solid]);
            }
            // A body of a decomposed model: one solid per convex part, each where the entity
            // puts it, so a character stands in a crate on its floor and is held by its walls.
            Shape::Decomposed { hulls } => {
                let mut solids = Vec::with_capacity(hulls.len());
                for hull in hulls.iter() {
                    let placed = hull.placed([1.0; 3], &orientation, entity.position)?;
                    solids.extend(Self::from_hull(&placed));
                }
                return (!solids.is_empty()).then_some(solids);
            }
            Shape::Cylinder {
                radius,
                half_height,
            } if !orientation.is_upright() => {
                Self::tipped_at(center, orientation, [radius, half_height, radius])
            }
            Shape::Cylinder {
                radius,
                half_height,
            } => Some(Self {
                centre: [cx, cz],
                bottom: cy - half_height,
                top: cy + half_height,
                footprint: Footprint::Circle { radius },
            }),
            Shape::Ball { radius } => Some(Self {
                centre: [cx, cz],
                bottom: cy - radius,
                top: cy + radius,
                footprint: Footprint::Ball { radius },
            }),
        };
        one.filter(Solid::finite).map(|solid| vec![solid])
    }

    /// The solid of an entity: a solid shape on an entity that is not a character.
    fn from_entity(entity: &Entity, ground: Option<&HeightField>) -> Option<Solid> {
        let shape = entity.shape()?;
        if !shape.solid || entity.character().is_some() || entity.body().is_some() {
            return None;
        }
        // Scaled along the entity's own axes; a round shape, which has one width, takes the
        // middle of the three scales for it, and the y scale for its height.
        let s = entity.scale;
        let [sx, sy, sz] = s.times(shape.size);
        let round = s.middle() * shape.size[0];
        let [px, py, pz] = entity.position;
        let orientation = entity.orientation();
        if shape.kind == ShapeKind::Prism {
            // A prism that stands still is upright (a rigid one is a body, met as the hull
            // of its extrusion is): its walls are met as vertical planes over its outline,
            // scaled along the entity's own axes and turned by its yaw. It reads no size: the
            // height is its own, by the y scale. One on the terrain has its walls down to
            // the ground under their corners ([`gamecraft_world::Shape::bottoms_on`]): its
            // bottom is the lowest of them.
            let bottoms = shape.bottoms_on(entity, ground);
            let lowest = bottoms.iter().flatten().fold(0.0_f64, |low, y| low.min(*y));
            let (sin, cos) = deg_to_rad(entity.rotation_y_deg).psin_cos();
            let rings = shape
                .prism_rings(s)
                .iter()
                .map(|ring| {
                    ring.iter()
                        .map(|&[lx, lz]| {
                            let (wx, wz) = Self::to_world(sin, cos, lx, lz);
                            [px + wx, pz + wz]
                        })
                        .collect()
                })
                .collect();
            let solid = Solid {
                centre: [px, pz],
                bottom: py + lowest,
                top: py + shape.height_m.unwrap_or(0.0) * s.y,
                footprint: Footprint::Prism(Box::new(Prism::new(
                    rings,
                    [px, pz],
                    !shape.base.is_flat(),
                ))),
            };
            return solid.finite().then_some(solid);
        }
        if !orientation.is_upright() {
            return Solid::tipped(entity, orientation, shape.kind, [sx, sy, sz], round);
        }
        let (footprint, height) = match shape.kind {
            ShapeKind::Box => {
                let (sin, cos) = deg_to_rad(entity.rotation_y_deg).psin_cos();
                (
                    Footprint::Rect {
                        half_x: sx / 2.0,
                        half_z: sz / 2.0,
                        sin,
                        cos,
                    },
                    sy,
                )
            }
            ShapeKind::Cylinder => (
                Footprint::Circle {
                    radius: round / 2.0,
                },
                sy,
            ),
            ShapeKind::Sphere => (
                Footprint::Ball {
                    radius: round / 2.0,
                },
                round,
            ),
            // Met above, by its rings.
            ShapeKind::Prism => return None,
        };
        let solid = Solid {
            centre: [px, pz],
            bottom: py,
            top: py + height,
            footprint,
        };
        solid.finite().then_some(solid)
    }

    /// The solid of a convex hull on the world axes ([`gamecraft_world::ConvexHull`]): by its
    /// corners and the triangles between them, as a tipped box is, around the mean of its
    /// outline. `None` when a corner is not finite, a triangle names a corner that does not
    /// exist, or the outline is thinner than a triangle.
    fn from_hull(hull: &ConvexHull) -> Option<Solid> {
        let facets = Facets::of_hull(hull.points(), hull.faces())?;
        let outline = facets.outline()?;
        let mut centre = [0.0, 0.0];
        for point in outline {
            centre[0] += point[0] / outline.len() as f64;
            centre[1] += point[1] / outline.len() as f64;
        }
        let solid = Solid {
            centre,
            bottom: 0.0,
            top: 0.0,
            footprint: Footprint::Convex(Box::new(facets)),
        };
        solid.finite().then_some(solid)
    }

    /// The solid of the triangles of a collision mesh on the world axes
    /// ([`gamecraft_world::TriMesh`]), around the entity's position on the ground plane.
    /// `None` when no triangle is something. For the tests of the solids: a simulation's
    /// solids are made with the placed triangles of a ray ([`Fixed::filling`]).
    #[cfg(test)]
    fn from_mesh(mesh: &gamecraft_world::TriMesh, centre: [f64; 2]) -> Option<Solid> {
        Self::from_triangles(mesh.triangles().filter(Self::something).collect(), centre)
    }

    /// Whether the `triangle` is something to meet: every corner finite, and some area. One
    /// that is not is no solid of it, and no crossing of a ray.
    fn something(triangle: &Triangle) -> bool {
        if triangle.iter().flatten().any(|v| !v.is_finite()) {
            return false;
        }
        let [a, b, c] = *triangle;
        let normal = cross3(sub3(b, a), sub3(c, a));
        dot3(normal, normal) > 0.0
    }

    /// The solid of `triangles` on the world axes, a model's collision mesh as the world
    /// placed it (shared with the copy a ray cuts, [`PlacedMesh`]; or only the triangles that
    /// are something, from [`Solid::from_mesh`]), around `centre` on the ground plane. `None`
    /// when no triangle is something.
    fn from_triangles(triangles: Arc<[Triangle]>, centre: [f64; 2]) -> Option<Solid> {
        let mesh = Mesh::of(triangles, centre);
        let (bottom, top) = mesh
            .triangles
            .iter()
            .filter(|triangle| Self::something(triangle))
            .flatten()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), corner| {
                (low.min(corner[1]), high.max(corner[1]))
            });
        let solid = Solid {
            centre,
            bottom,
            top,
            footprint: Footprint::Mesh(Box::new(mesh)),
        };
        (solid.finite() && solid.bottom.is_finite()).then_some(solid)
    }

    /// The solid of one collider box: a turned box standing from its bottom to its top.
    fn from_box(b: &ModelBox) -> Option<Solid> {
        let ModelBox {
            center,
            half,
            yaw_deg,
            ..
        } = *b;
        let orientation = b.orientation();
        if !orientation.is_upright() {
            return Solid::tipped_at(center, orientation, half);
        }
        let (sin, cos) = deg_to_rad(yaw_deg).psin_cos();
        let [cx, cy, cz] = center;
        let [hx, hy, hz] = half;
        let solid = Solid {
            centre: [cx, cz],
            bottom: cy - hy,
            top: cy + hy,
            footprint: Footprint::Rect {
                half_x: hx,
                half_z: hz,
                sin,
                cos,
            },
        };
        solid.finite().then_some(solid)
    }

    /// The solid of a shape on an entity turned by `orientation`, which has a pitch or a
    /// roll: a box by its corners, a cylinder as the box around it is tipped, a sphere as the
    /// ball it stays (its centre turned with the entity). `size` is the shape's size times the
    /// scale along its own axes, `round` its width by the middle scale.
    fn tipped(
        entity: &Entity,
        orientation: Orientation,
        kind: ShapeKind,
        size: [f64; 3],
        round: f64,
    ) -> Option<Solid> {
        if kind == ShapeKind::Sphere {
            // A ball is the same ball wherever its centre is turned.
            let centre = add(entity.position, orientation.turn([0.0, size[1] / 2.0, 0.0]));
            let solid = Solid {
                centre: [centre[0], centre[2]],
                bottom: centre[1] - round / 2.0,
                top: centre[1] + round / 2.0,
                footprint: Footprint::Ball {
                    radius: round / 2.0,
                },
            };
            return solid.finite().then_some(solid);
        }
        // A cylinder is as wide along z as along x.
        let size = if kind == ShapeKind::Cylinder {
            [round, size[1], round]
        } else {
            size
        };
        let corners = Tilted::corners_of(size, orientation, entity.position);
        Tilted::of(corners).map(|tilted| Solid {
            centre: [entity.position[0], entity.position[2]],
            bottom: 0.0,
            top: 0.0,
            footprint: Footprint::Tilted(Box::new(tilted)),
        })
    }

    /// The solid of a collider box of a model on an entity turned by `orientation`, which has
    /// a pitch or a roll: the box by its corners, around `center`.
    fn tipped_at(center: [f64; 3], orientation: Orientation, half: [f64; 3]) -> Option<Solid> {
        let corners = Tilted::corners_around(center, half, orientation);
        Tilted::of(corners).map(|tilted| Solid {
            centre: [center[0], center[2]],
            bottom: 0.0,
            top: 0.0,
            footprint: Footprint::Tilted(Box::new(tilted)),
        })
    }

    /// Whether the solid's numbers are finite.
    fn finite(&self) -> bool {
        self.centre.iter().all(|v| v.is_finite()) && self.bottom.is_finite() && self.top.is_finite()
    }

    /// World offset (x, z) to the solid's local frame: the inverse of its rotation.
    fn to_local(sin: f64, cos: f64, dx: f64, dz: f64) -> (f64, f64) {
        (dx * cos - dz * sin, dx * sin + dz * cos)
    }

    /// Local (x, z) to a world offset: the rotation counter-clockwise seen from above.
    fn to_world(sin: f64, cos: f64, lx: f64, lz: f64) -> (f64, f64) {
        (lx * cos + lz * sin, -lx * sin + lz * cos)
    }

    /// The top of a box or cylinder whose footprint contains world `x`, `z`; `None` for a
    /// sphere or a point outside.
    pub(crate) fn support_top(&self, x: f64, z: f64) -> Option<f64> {
        if let Footprint::Mesh(mesh) = &self.footprint {
            return mesh.support_top([x, z]);
        }
        let [cx, cz] = self.centre;
        let (dx, dz) = (x - cx, z - cz);
        let inside = match &self.footprint {
            Footprint::Rect {
                half_x,
                half_z,
                sin,
                cos,
            } => {
                let (lx, lz) = Self::to_local(*sin, *cos, dx, dz);
                lx.abs() <= *half_x && lz.abs() <= *half_z
            }
            Footprint::Circle { radius } => dx * dx + dz * dz <= radius * radius,
            Footprint::Ball { .. } => false,
            // Solid between the outline and its holes.
            Footprint::Prism(prism) => prism.contains([x, z]),
            // Asked of a mesh above, by its own surfaces.
            Footprint::Mesh(_) => false,
            // What stands on a tipped box is its surface right there, not its highest point.
            Footprint::Tilted(tipped) | Footprint::Convex(tipped) => {
                return tipped.column([x, z]).map(|(_, top)| top);
            }
        };
        inside.then_some(self.top)
    }

    /// The world x and z of the centre of its footprint.
    pub(crate) fn centre(&self) -> [f64; 2] {
        self.centre
    }

    /// How far this solid reaches from the centre of its footprint, metres: the half diagonal
    /// of a box, the radius of a round solid, the farthest corner of a tipped box's outline.
    /// 0 where that is not a number.
    pub(crate) fn reach(&self) -> f64 {
        let reach = match &self.footprint {
            Footprint::Rect { half_x, half_z, .. } => (half_x * half_x + half_z * half_z).sqrt(),
            Footprint::Circle { radius } | Footprint::Ball { radius } => *radius,
            Footprint::Tilted(tipped) | Footprint::Convex(tipped) => tipped
                .outline()
                .into_iter()
                .flatten()
                .map(|p| {
                    let (dx, dz) = (p[0] - self.centre[0], p[1] - self.centre[1]);
                    (dx * dx + dz * dz).sqrt()
                })
                .fold(0.0, f64::max),
            Footprint::Prism(prism) => prism.reach,
            Footprint::Mesh(mesh) => mesh.reach,
        };
        if reach.is_finite() {
            reach.max(0.0)
        } else {
            0.0
        }
    }

    /// Whether the ring of places around it ([`Solid::around`]) can lie more than
    /// [`RING_NARROW_M`] outside its footprint.
    fn rings_wide(&self) -> bool {
        !matches!(self.footprint, Footprint::Rect { .. }) && self.reach() > RING_NARROW_M
    }

    /// Eight points `clearance` metres outside the footprint, world x and z: for a box the
    /// middles of its four sides, then its four corners (pushed out diagonally); for a round
    /// or a tipped solid eight points around its centre at its reach plus the clearance, every
    /// 45 degrees. What a cover query stands a character on around a solid
    /// ([`crate::cover`]).
    pub(crate) fn around(&self, clearance: f64) -> [[f64; 2]; 8] {
        let [cx, cz] = self.centre;
        let local: [(f64, f64); 8] = match &self.footprint {
            Footprint::Rect { half_x, half_z, .. } => {
                let (x, z) = (half_x + clearance, half_z + clearance);
                [
                    (x, 0.0),
                    (0.0, z),
                    (-x, 0.0),
                    (0.0, -z),
                    (x, z),
                    (-x, z),
                    (-x, -z),
                    (x, -z),
                ]
            }
            _ => {
                let r = self.reach() + clearance;
                let d = r * std::f64::consts::FRAC_1_SQRT_2;
                [
                    (r, 0.0),
                    (0.0, r),
                    (-r, 0.0),
                    (0.0, -r),
                    (d, d),
                    (-d, d),
                    (-d, -d),
                    (d, -d),
                ]
            }
        };
        let (sin, cos) = match &self.footprint {
            Footprint::Rect { sin, cos, .. } => (*sin, *cos),
            _ => (0.0, 1.0),
        };
        local.map(|(lx, lz)| {
            let (wx, wz) = Self::to_world(sin, cos, lx, lz);
            [cx + wx, cz + wz]
        })
    }

    /// The bottom and the top of this solid, world metres; `None` for a tipped box, which
    /// is as tall as the box is where one stands.
    pub(crate) fn span(&self) -> Option<(f64, f64)> {
        matches!(
            self.footprint,
            Footprint::Rect { .. }
                | Footprint::Circle { .. }
                | Footprint::Ball { .. }
                | Footprint::Prism { .. }
        )
        .then_some((self.bottom, self.top))
    }

    /// Where a character standing with its feet at `feet` and its head at `head` overlaps
    /// this solid's body: its top is above the feet and its bottom below the head.
    fn spans(&self, feet: f64, head: f64) -> bool {
        self.bottom < head && self.top > feet
    }

    /// Whether a character may stand on this solid: it has a flat top and a footprint.
    pub(crate) fn standable(&self) -> bool {
        matches!(
            self.footprint,
            Footprint::Rect { .. } | Footprint::Circle { .. } | Footprint::Prism { .. }
        )
    }

    /// Where a character's circle (centre `p` as x, z, `radius`) standing with its feet at
    /// `feet` and `height` tall must go to leave this solid's footprint, or `None` when the
    /// solid does not block it: no vertical overlap, a top within [`STEP_HEIGHT_M`] of the
    /// feet (a step, not a wall), or no horizontal overlap. A tipped box is met by its
    /// surface under the circle: where that is a step the circle is not pushed, where it is
    /// a wall it is.
    pub(crate) fn push(
        &self,
        p: [f64; 2],
        radius: f64,
        feet: f64,
        height: f64,
    ) -> Option<[f64; 2]> {
        let head = feet + height;
        if let Footprint::Mesh(mesh) = &self.footprint {
            // A mesh is its surfaces, each where it is over the circle: met one by one.
            return mesh.push_off(p, radius, feet, head);
        }
        let (bottom, top) = self.contact_column(p)?;
        let overlaps = bottom < head && top > feet;
        let is_wall = top > feet + STEP_HEIGHT_M;
        if !overlaps || !is_wall {
            return None;
        }
        self.footprint_push(p, radius, feet, head)
    }

    fn contact_column(&self, p: [f64; 2]) -> Option<(f64, f64)> {
        match &self.footprint {
            // The box under the circle, or where the circle touches it when its centre
            // is outside the outline.
            Footprint::Tilted(tipped) | Footprint::Convex(tipped) => {
                let touching = tipped.nearest(p).0;
                tipped.column(p).or_else(|| tipped.column(touching))
            }
            Footprint::Rect { .. }
            | Footprint::Circle { .. }
            | Footprint::Ball { .. }
            | Footprint::Prism { .. }
            | Footprint::Mesh(_) => Some((self.bottom, self.top)),
        }
    }

    /// The horizontal correction of an actual overlap, including low bodies that
    /// moved into the character after its movement step. The second value is a
    /// reachable ledge height when the character can get clear by stepping up. A circle that
    /// rests on the body, in it by no more than [`RESTING_ON_A_BODY_M`], is not overlapping it:
    /// its correction is the rounding of the push, and leaves it where it is. Until this rule
    /// (2026-12-30) such a circle was one the body had moved into, its correction did not
    /// clear it, and the pass after the bodies moved took the way out by the box's sides: a
    /// character that walked straight into a car's nose was carried 0.8 m to the car's side
    /// in one tick, and back to the nose every few ticks along the side.
    pub(crate) fn body_overlap(
        &self,
        p: [f64; 2],
        radius: f64,
        feet: f64,
        height: f64,
    ) -> Option<([f64; 2], Option<f64>)> {
        let (bottom, top) = self.contact_column(p)?;
        let head = feet + height;
        if top <= feet + ON_THE_TOP_M || bottom >= head {
            return None;
        }
        let clear = self.footprint_push(p, radius, feet, head)?;
        let (dx, dz) = (clear[0] - p[0], clear[1] - p[1]);
        if dx * dx + dz * dz <= RESTING_ON_A_BODY_M * RESTING_ON_A_BODY_M {
            return None;
        }
        let step = (feet >= bottom - ON_THE_TOP_M
            && top <= feet + STEP_HEIGHT_M
            && !matches!(self.footprint, Footprint::Ball { .. }))
        .then_some(top);
        Some((clear, step))
    }

    /// Alternative exits when the nearest correction runs into a world boundary.
    /// Each point is just outside one side of the solid's horizontal bounds.
    pub(crate) fn body_exits(&self, p: [f64; 2], radius: f64) -> [[f64; 2]; 4] {
        let [cx, cz] = self.centre;
        let (lo, hi) = match &self.footprint {
            Footprint::Rect {
                half_x,
                half_z,
                sin,
                cos,
            } => {
                let x = half_x * cos.abs() + half_z * sin.abs();
                let z = half_x * sin.abs() + half_z * cos.abs();
                ([cx - x, cz - z], [cx + x, cz + z])
            }
            Footprint::Circle { radius } | Footprint::Ball { radius } => {
                ([cx - radius, cz - radius], [cx + radius, cz + radius])
            }
            Footprint::Prism(prism) => prism.bounds,
            Footprint::Mesh(mesh) => mesh.bounds,
            Footprint::Tilted(tipped) | Footprint::Convex(tipped) => tipped
                .hull
                .iter()
                .fold(([cx, cz], [cx, cz]), |([x0, z0], [x1, z1]), &[x, z]| {
                    ([x0.min(x), z0.min(z)], [x1.max(x), z1.max(z)])
                }),
        };
        let [x0, z0] = lo;
        let [x1, z1] = hi;
        let [x, z] = p;
        [
            [x0 - radius, z],
            [x1 + radius, z],
            [x, z0 - radius],
            [x, z1 + radius],
        ]
    }

    /// The top of this solid as a step the circle at `p` meets, a character standing with its
    /// feet at `feet` and `height` tall: a box's or a cylinder's that is above the feet and at
    /// most [`STEP_HEIGHT_M`] above them, whose body the character overlaps and whose footprint
    /// its circle does. `None` otherwise (a wall, the top the character stands on, a sphere, or
    /// no overlap).
    pub(crate) fn step_top(&self, p: [f64; 2], radius: f64, feet: f64, height: f64) -> Option<f64> {
        let head = feet + height;
        let step = self.top > feet && self.top <= feet + STEP_HEIGHT_M;
        (self.standable()
            && step
            && self.spans(feet, head)
            && self.footprint_push(p, radius, feet, head).is_some())
        .then_some(self.top)
    }

    /// Whether the circle at `p` rests on this solid's top at `feet`: a box's or a cylinder's
    /// top at the feet ([`ON_THE_TOP_M`]) whose footprint the circle overlaps.
    pub(crate) fn is_ledge(&self, p: [f64; 2], radius: f64, feet: f64) -> bool {
        if let Footprint::Mesh(mesh) = &self.footprint {
            return mesh.is_ledge(p, radius, feet);
        }
        (self.top - feet).abs() <= ON_THE_TOP_M
            && self.standable()
            && self.footprint_push(p, radius, feet, feet).is_some()
    }

    /// Where the circle (centre `p` as x, z, `radius`) leaves this solid's footprint when it
    /// overlaps it, for a character from `feet` to `head` (a ball blocks with its widest
    /// circle between the two, a tipped box by the outline of the box as it lies): `None`
    /// when the circle does not overlap the footprint.
    fn footprint_push(&self, p: [f64; 2], radius: f64, feet: f64, head: f64) -> Option<[f64; 2]> {
        let out = match &self.footprint {
            Footprint::Tilted(tipped) | Footprint::Convex(tipped) => {
                tipped.push_out_of(p, radius)?
            }
            Footprint::Prism(prism) => prism.push_out_of(p, radius)?,
            Footprint::Mesh(mesh) => mesh.push_off(p, radius, feet, head)?,
            upright => {
                let [cx, cz] = self.centre;
                let [px, pz] = p;
                let (dx, dz) = (px - cx, pz - cz);
                match upright {
                    Footprint::Rect {
                        half_x,
                        half_z,
                        sin,
                        cos,
                    } => {
                        let (lx, lz) = Self::to_local(*sin, *cos, dx, dz);
                        let (nx, nz) = push_from_rect(lx, lz, *half_x, *half_z, radius)?;
                        let (wx, wz) = Self::to_world(*sin, *cos, nx, nz);
                        [cx + wx, cz + wz]
                    }
                    Footprint::Circle { radius: r } => {
                        let (wx, wz) = push_from_circle(dx, dz, r + radius)?;
                        [cx + wx, cz + wz]
                    }
                    Footprint::Ball { radius: r } => {
                        let section = self.ball_section(*r, feet, head)?;
                        let (wx, wz) = push_from_circle(dx, dz, section + radius)?;
                        [cx + wx, cz + wz]
                    }
                    Footprint::Tilted(_)
                    | Footprint::Convex(_)
                    | Footprint::Prism(_)
                    | Footprint::Mesh(_) => {
                        return None;
                    }
                }
            }
        };
        out.iter().all(|v| v.is_finite()).then_some(out)
    }

    /// Whether a circle of `radius` at `p` comes within this solid's footprint: as a push
    /// would meet it (a ball by its widest circle, whatever the height).
    pub(crate) fn meets_circle(&self, p: [f64; 2], radius: f64) -> bool {
        let [cx, cz] = self.centre;
        let (dx, dz) = (p[0] - cx, p[1] - cz);
        let (dist, reach) = match &self.footprint {
            Footprint::Rect {
                half_x,
                half_z,
                sin,
                cos,
            } => {
                let (half_x, half_z, sin, cos) = (*half_x, *half_z, *sin, *cos);
                let (lx, lz) = Self::to_local(sin, cos, dx, dz);
                let (ex, ez) = (
                    lx - lx.clamp(-half_x, half_x),
                    lz - lz.clamp(-half_z, half_z),
                );
                ((ex * ex + ez * ez).sqrt(), radius)
            }
            Footprint::Circle { radius: r } | Footprint::Ball { radius: r } => {
                ((dx * dx + dz * dz).sqrt(), *r + radius)
            }
            // A tipped box is met as a push would meet it: by its outline on the ground.
            Footprint::Tilted(tipped) | Footprint::Convex(tipped) => {
                return tipped.push_out_of(p, radius).is_some();
            }
            Footprint::Prism(prism) => return prism.meets(p, radius),
            Footprint::Mesh(mesh) => return mesh.meets(p, radius),
        };
        dist.is_finite() && dist <= reach
    }

    /// Where the line from `from` (x, z) along the horizontal unit direction `dir` (x, z)
    /// enters and leaves this solid's footprint grown by `radius` (a circle of that radius
    /// slid along the line): the distances from `from`, negative when it starts inside. The
    /// entry is at most the exit, and the exit is ahead (`from` is not past it all). `None`
    /// for a tipped box or a ball, a line that misses, or one that starts past it. A prism by
    /// samples along the line within the box around it, the entry and the exit placed by
    /// halving the stretch between the last sample outside and the first inside.
    pub(crate) fn along(&self, from: [f64; 2], dir: [f64; 2], radius: f64) -> Option<(f64, f64)> {
        if let Footprint::Prism(prism) = &self.footprint {
            return prism.along(from, dir, radius);
        }
        let [cx, cz] = self.centre;
        let (ox, oz) = (from[0] - cx, from[1] - cz);
        let (near, far) = match &self.footprint {
            Footprint::Rect {
                half_x,
                half_z,
                sin,
                cos,
            } => {
                let (lx, lz) = Self::to_local(*sin, *cos, ox, oz);
                let (dx, dz) = Self::to_local(*sin, *cos, dir[0], dir[1]);
                let (mut near, mut far) = (f64::NEG_INFINITY, f64::INFINITY);
                for (o, d, half) in [(lx, dx, *half_x + radius), (lz, dz, *half_z + radius)] {
                    if d.abs() <= 1e-12 {
                        // Parallel to these two sides: inside their strip or a miss.
                        if o.abs() > half {
                            return None;
                        }
                        continue;
                    }
                    let (a, b) = ((-half - o) / d, (half - o) / d);
                    near = near.max(a.min(b));
                    far = far.min(a.max(b));
                }
                (near, far)
            }
            Footprint::Circle { radius: r } => {
                let reach = *r + radius;
                let b = 2.0 * (ox * dir[0] + oz * dir[1]);
                let c = ox * ox + oz * oz - reach * reach;
                let disc = b * b - 4.0 * c;
                if disc.is_nan() || disc < 0.0 {
                    return None;
                }
                let root = disc.sqrt();
                ((-b - root) / 2.0, (-b + root) / 2.0)
            }
            Footprint::Ball { .. }
            | Footprint::Tilted(_)
            | Footprint::Convex(_)
            | Footprint::Prism(_)
            | Footprint::Mesh(_) => return None,
        };
        let hit = near.is_finite() && far.is_finite() && near <= far && far > 0.0;
        hit.then_some((near, far))
    }

    /// Whether a head at `eye` (x, z), `eye_y` up, would be inside this solid or within
    /// `radius` of it: the solid spans that height, give or take the radius, and its
    /// footprint comes that close to the eye (a tipped box by the box under the eye, or
    /// under the nearest point of its outline). What stops a lean and a rise
    /// ([`crate::stance::EYE_CLEARANCE_M`]).
    pub(crate) fn head_blocked(&self, eye: [f64; 2], eye_y: f64, radius: f64) -> bool {
        if let Footprint::Mesh(mesh) = &self.footprint {
            // By the distance from the eye to the triangles themselves: the surface a
            // character stands on is under its feet, not at its head.
            return mesh.head_blocked([eye[0], eye_y, eye[1]], radius);
        }
        let spans = |low: f64, high: f64| low < eye_y + radius && high > eye_y - radius;
        match &self.footprint {
            Footprint::Tilted(tipped) | Footprint::Convex(tipped) => {
                if tipped.push_out_of(eye, radius).is_none() {
                    return false;
                }
                let over = match tipped.outline() {
                    Some(hull) if inside(hull, eye) => eye,
                    _ => tipped.nearest(eye).0,
                };
                tipped
                    .column(over)
                    .is_some_and(|(low, high)| spans(low, high))
            }
            Footprint::Rect { .. }
            | Footprint::Circle { .. }
            | Footprint::Ball { .. }
            | Footprint::Prism { .. }
            | Footprint::Mesh(_) => spans(self.bottom, self.top) && self.meets_circle(eye, radius),
        }
    }

    /// Whether this solid is a ceiling over a character whose circle (`p`, `radius`) it
    /// comes within: its whole body lies at or above `head_y`, the top of the character's
    /// collider as it stands. The collider's own look stops a rise under it (the head within
    /// a centimetre of it, the eye lower still), so the eye's look leaves it be. A tipped
    /// box is never one.
    pub(crate) fn over(&self, p: [f64; 2], radius: f64, head_y: f64) -> bool {
        self.bottom.is_finite()
            && matches!(
                self.footprint,
                Footprint::Rect { .. }
                    | Footprint::Circle { .. }
                    | Footprint::Ball { .. }
                    | Footprint::Prism { .. }
            )
            && self.bottom >= head_y
            && self.meets_circle(p, radius)
    }

    /// The bottom of this solid when it is a ceiling to a character whose circle (`p`,
    /// `radius`) it comes within, whose feet are at `feet`, whose body is `now` tall and is
    /// rising to `wanted` tall: a solid that blocks (not a step), whose bottom is at or above
    /// the head as it is (within [`CEILING_TOLERANCE_M`], so it keeps counting once the head
    /// stopped just under it) and below the head as it would be. `None` when it is no ceiling
    /// to that rise.
    pub(crate) fn ceiling(
        &self,
        p: [f64; 2],
        radius: f64,
        feet: f64,
        now: f64,
        wanted: f64,
    ) -> Option<f64> {
        if let Footprint::Tilted(tipped) | Footprint::Convex(tipped) = &self.footprint {
            return tipped.ceiling(p, radius, feet, now, wanted);
        }
        if let Footprint::Mesh(mesh) = &self.footprint {
            return mesh.ceiling(p, radius, feet, now, wanted);
        }
        if self.top <= feet + STEP_HEIGHT_M || self.bottom >= feet + wanted {
            return None;
        }
        if self.bottom < feet + now - CEILING_TOLERANCE_M {
            return None;
        }
        self.meets_circle(p, radius).then_some(self.bottom)
    }

    /// The radius of the widest horizontal circle of a ball of radius `r` between heights
    /// `feet` and `head` (clipped to the ball), `None` when there is none.
    fn ball_section(&self, r: f64, feet: f64, head: f64) -> Option<f64> {
        let lo = feet.max(self.bottom);
        let hi = head.min(self.top);
        if lo > hi {
            return None;
        }
        let cy = (self.bottom + self.top) / 2.0;
        let d = if cy < lo {
            lo - cy
        } else if cy > hi {
            cy - hi
        } else {
            0.0
        };
        let sq = r * r - d * d;
        (sq > 0.0).then(|| sq.sqrt())
    }
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

impl Tilted {
    /// The corners, in the world, of a box of full `size` standing on `position` (its base in
    /// the centre), turned by `orientation`.
    fn corners_of(size: [f64; 3], orientation: Orientation, position: [f64; 3]) -> [[f64; 3]; 8] {
        let mut corners = [[0.0; 3]; 8];
        for (i, corner) in corners.iter_mut().enumerate() {
            let sign = |bit: usize| if i & bit == 0 { -0.5 } else { 0.5 };
            let local = [
                sign(1) * size[0],
                if i & 2 == 0 { 0.0 } else { size[1] },
                sign(4) * size[2],
            ];
            *corner = add(position, orientation.turn(local));
        }
        corners
    }

    /// The corners of a box of half extents `half` centred on `center`, turned by
    /// `orientation`.
    fn corners_around(center: [f64; 3], half: [f64; 3], orientation: Orientation) -> [[f64; 3]; 8] {
        let mut corners = [[0.0; 3]; 8];
        for (i, corner) in corners.iter_mut().enumerate() {
            let sign = |bit: usize| if i & bit == 0 { -1.0 } else { 1.0 };
            let local = [sign(1) * half[0], sign(2) * half[1], sign(4) * half[2]];
            *corner = add(center, orientation.turn(local));
        }
        corners
    }

    /// The tipped box of `corners` on the ground plane: its triangles are the six faces
    /// each cut in two, in the order of [`FACES`]. `None` when a corner is not finite.
    fn of(corners: [[f64; 3]; 8]) -> Option<Tilted> {
        let mut faces = Vec::with_capacity(2 * FACES.len());
        for face in &FACES {
            faces.push([face[0] as u32, face[1] as u32, face[2] as u32]);
            faces.push([face[0] as u32, face[2] as u32, face[3] as u32]);
        }
        Facets::of_hull(&corners, &faces)
    }

    /// The solid of `points` joined by the triangles `faces`, each facing out of it; `None`
    /// when a point is not finite or a triangle names a point that does not exist.
    fn of_hull(points: &[[f64; 3]], faces: &[[u32; 3]]) -> Option<Facets> {
        let finite = points.iter().flatten().all(|v| v.is_finite())
            && faces
                .iter()
                .flatten()
                .all(|vertex| (*vertex as usize) < points.len());
        if !finite {
            return None;
        }
        Some(Facets {
            points: points.to_vec(),
            faces: faces.to_vec(),
            hull: hull(points),
        })
    }

    /// The lowest and the highest point of the solid over ground point `p`: `None` outside its
    /// outline. Found over the triangles of its faces that are not vertical: the plane of
    /// each at `p`, where `p` lies within the triangle; kept within the corners' own range,
    /// since a face that is nearly vertical gives a plane height far outside it for a point
    /// a rounding off its sliver.
    fn column(&self, p: [f64; 2]) -> Option<(f64, f64)> {
        let hull = self.outline()?;
        if !inside(hull, p) {
            return None;
        }
        let ys = self.points.iter().map(|c| c[1]);
        let (low, high) = (
            ys.clone().fold(f64::INFINITY, f64::min),
            ys.fold(f64::NEG_INFINITY, f64::max),
        );
        let mut column: Option<(f64, f64)> = None;
        {
            for triangle in &self.faces {
                let (Some(a), Some(b), Some(c)) = (
                    self.points.get(triangle[0] as usize).copied(),
                    self.points.get(triangle[1] as usize).copied(),
                    self.points.get(triangle[2] as usize).copied(),
                ) else {
                    continue;
                };
                let (ab, ac) = (sub3(b, a), sub3(c, a));
                // The normal of the plane.
                let n = [
                    ab[1] * ac[2] - ab[2] * ac[1],
                    ab[2] * ac[0] - ab[0] * ac[2],
                    ab[0] * ac[1] - ab[1] * ac[0],
                ];
                // A vertical plane shows nothing from above.
                if n[1] == 0.0 || !inside(&[[a[0], a[2]], [b[0], b[2]], [c[0], c[2]]], p) {
                    continue;
                }
                let y = a[1] - (n[0] * (p[0] - a[0]) + n[2] * (p[1] - a[2])) / n[1];
                let y = y.clamp(low, high);
                if y.is_finite() {
                    column = Some(match column {
                        Some((lo, hi)) => (lo.min(y), hi.max(y)),
                        None => (y, y),
                    });
                }
            }
        }
        column
    }

    /// The outline of the box on the ground plane: `None` when it is thinner than a
    /// triangle (a box of a size of 0 seen edge-on).
    fn outline(&self) -> Option<&[[f64; 2]]> {
        (self.hull.len() >= 3).then_some(self.hull.as_slice())
    }

    /// The point of the outline nearest to `p`: `(point, whether p is inside, the outward
    /// direction of the nearest edge)`. A point outside gets the nearest point of the
    /// outline and that edge's outward direction, a point inside the same, to leave by.
    fn nearest(&self, p: [f64; 2]) -> ([f64; 2], bool, (f64, f64)) {
        let Some(hull) = self.outline() else {
            return (p, false, (1.0, 0.0));
        };
        let inside = inside(hull, p);
        let mut best: Option<(f64, [f64; 2], (f64, f64))> = None;
        for (i, &a) in hull.iter().enumerate() {
            let Some(&b) = hull.get((i + 1) % hull.len()) else {
                continue;
            };
            let q = closest_on_segment(a, b, p);
            let (dx, dz) = (p[0] - q[0], p[1] - q[1]);
            let d = dx * dx + dz * dz;
            if best.as_ref().is_none_or(|(bd, _, _)| d < *bd) {
                // The outward normal of the edge a -> b of a counter-clockwise outline.
                let (ex, ez) = (b[0] - a[0], b[1] - a[1]);
                let length = (ex * ex + ez * ez).sqrt();
                let outward = if length > 0.0 {
                    (ez / length, -ex / length)
                } else {
                    (1.0, 0.0)
                };
                best = Some((d, q, outward));
            }
        }
        best.map_or((p, inside, (1.0, 0.0)), |(_, q, outward)| {
            (q, inside, outward)
        })
    }

    /// The bottom of the box over the circle of `radius` at `p` when it is a ceiling to a
    /// rise of a body at `feet`, now `now` tall, to `wanted` tall, as [`Solid::ceiling`] says of
    /// an upright solid: the column of the box over the circle's centre, or over the nearest
    /// point of its outline when the centre is outside it. A wall (the column from the feet
    /// up by more than a step) is no ceiling, nor is what the head as it is already touches.
    fn ceiling(&self, p: [f64; 2], radius: f64, feet: f64, now: f64, wanted: f64) -> Option<f64> {
        self.push_out_of(p, radius)?;
        let q = if inside(self.outline()?, p) {
            p
        } else {
            self.nearest(p).0
        };
        let (low, high) = self.column(q)?;
        (high > feet + STEP_HEIGHT_M
            && low >= feet + now - CEILING_TOLERANCE_M
            && low < feet + wanted)
            .then_some(low)
    }

    /// Where a character's circle of `radius` centred at `p` must go to leave the outline:
    /// `None` when its centre is outside and too far to touch it.
    fn push_out_of(&self, p: [f64; 2], radius: f64) -> Option<[f64; 2]> {
        let (q, inside, outward) = self.nearest(p);
        let (dx, dz) = (p[0] - q[0], p[1] - q[1]);
        let d = (dx * dx + dz * dz).sqrt();
        if !inside && d >= radius {
            return None;
        }
        // From outside, away from the nearest point; from inside, towards it and on; on the
        // outline itself, straight out of the nearest edge.
        let (nx, nz) = if d < MIN_PUSH_DISTANCE_M {
            outward
        } else {
            let k = if inside { -1.0 / d } else { 1.0 / d };
            (dx * k, dz * k)
        };
        let out = [q[0] + nx * radius, q[1] + nz * radius];
        out.iter().all(|v| v.is_finite()).then_some(out)
    }
}

impl Prism {
    /// The prism of world `rings` whose footprint is centred on `centre` (the entity's
    /// position): its box around them, its reach, and whether it is one on the terrain.
    fn new(rings: Vec<Vec<[f64; 2]>>, centre: [f64; 2], on_the_ground: bool) -> Prism {
        let mut bounds: Option<([f64; 2], [f64; 2])> = None;
        let mut reach = 0.0f64;
        for p in rings.iter().flatten() {
            if !p.iter().all(|v| v.is_finite()) {
                continue;
            }
            bounds = Some(match bounds {
                Some((lo, hi)) => (
                    [lo[0].min(p[0]), lo[1].min(p[1])],
                    [hi[0].max(p[0]), hi[1].max(p[1])],
                ),
                None => (*p, *p),
            });
            let (dx, dz) = (p[0] - centre[0], p[1] - centre[1]);
            reach = reach.max((dx * dx + dz * dz).sqrt());
        }
        Prism {
            rings,
            bounds: bounds.unwrap_or((centre, centre)),
            reach,
            on_the_ground,
        }
    }

    /// Whether world `p` lies in the solid: within the outline and outside every hole.
    fn contains(&self, p: [f64; 2]) -> bool {
        contains(&self.rings, p)
    }

    /// Whether the circle of `radius` at `p` comes within the footprint: its centre in the
    /// solid, or within the radius of a wall. The box around the rings, grown by the radius,
    /// ends most questions at once.
    fn meets(&self, p: [f64; 2], radius: f64) -> bool {
        let (lo, hi) = self.bounds;
        if p.iter().any(|v| !v.is_finite())
            || p[0] < lo[0] - radius
            || p[0] > hi[0] + radius
            || p[1] < lo[1] - radius
            || p[1] > hi[1] + radius
        {
            return false;
        }
        self.contains(p)
            || nearest_edge(&self.rings, p).is_some_and(|(_, d2, _)| d2 <= radius * radius)
    }

    /// Where a character's circle of `radius` centred at `p` must go to leave the prism:
    /// from outside, away from the nearest point of a wall up to the radius; from inside, to
    /// that point and on by the radius (into a courtyard when the nearest wall is a hole's).
    /// A corner takes a push a wall: off one, the circle still overlaps the other, so the
    /// push is taken again, at most [`PRISM_PUSH_PASSES`] times. `None` when the circle is
    /// clear of it.
    fn push_out_of(&self, p: [f64; 2], radius: f64) -> Option<[f64; 2]> {
        let mut at = p;
        let mut pushed = false;
        for _ in 0..PRISM_PUSH_PASSES {
            let Some(next) = self.push_once(at, radius) else {
                break;
            };
            if next == at {
                break;
            }
            at = next;
            pushed = true;
        }
        pushed.then_some(at)
    }

    /// One push of the circle at `p`, off the nearest wall ([`Prism::push_out_of`]).
    fn push_once(&self, p: [f64; 2], radius: f64) -> Option<[f64; 2]> {
        let inside = self.contains(p);
        let (q, _, outward) = nearest_edge(&self.rings, p)?;
        let (dx, dz) = (p[0] - q[0], p[1] - q[1]);
        let d = (dx * dx + dz * dz).sqrt();
        if !inside && (d.is_nan() || d >= radius) {
            return None;
        }
        // From outside, away from the nearest point; from inside, towards it and on; on a
        // wall itself, straight out of it.
        let [nx, nz] = if d < MIN_PUSH_DISTANCE_M {
            outward
        } else {
            let k = if inside { -1.0 / d } else { 1.0 / d };
            [dx * k, dz * k]
        };
        let out = [q[0] + nx * radius, q[1] + nz * radius];
        out.iter().all(|v| v.is_finite()).then_some(out)
    }

    /// [`Solid::along`] for the prism: the stretch of the line within the box around the
    /// rings grown by `radius` is walked in steps of at most [`ALONG_STEP_M`], the radius
    /// over two, whatever is smaller; the entry and the exit are placed where the circle
    /// first meets a wall and last does, each halved down [`ALONG_BISECTIONS`] times. A
    /// stretch that begins behind `from` has its entry found backwards from there.
    fn along(&self, from: [f64; 2], dir: [f64; 2], radius: f64) -> Option<(f64, f64)> {
        let ([lox, loz], [hix, hiz]) = self.bounds;
        let mut near = f64::NEG_INFINITY;
        let mut far = f64::INFINITY;
        for (o, d, low, high) in [
            (from[0], dir[0], lox - radius, hix + radius),
            (from[1], dir[1], loz - radius, hiz + radius),
        ] {
            if d.abs() <= 1e-12 {
                // Along this axis the line stays within the strip or misses for good.
                if !(low <= o && o <= high) {
                    return None;
                }
                continue;
            }
            let (a, b) = ((low - o) / d, (high - o) / d);
            near = near.max(a.min(b));
            far = far.min(a.max(b));
        }
        // A line without a direction, a miss, or one that starts past it all.
        if !(near.is_finite() && far.is_finite() && near <= far) || far <= 0.0 {
            return None;
        }
        let at = |s: f64| [from[0] + dir[0] * s, from[1] + dir[1] * s];
        let meets = |s: f64| self.meets(at(s), radius);
        let step = ALONG_STEP_M.min(radius / 2.0).max(1e-3);
        let place = |mut outside: f64, mut inside: f64| {
            for _ in 0..ALONG_BISECTIONS {
                let middle = outside + (inside - outside) / 2.0;
                if meets(middle) {
                    inside = middle;
                } else {
                    outside = middle;
                }
            }
            inside
        };
        // The entry: from the start of the stretch forwards, or backwards when `from` is in.
        let mut entry = near.max(0.0);
        if meets(entry) {
            if entry > near {
                let mut s = entry;
                while s - step > near && meets(s - step) {
                    s -= step;
                }
                entry = if s - step <= near {
                    near
                } else {
                    place(s - step, s)
                };
            }
        } else {
            let mut s = entry;
            while s + step < far && !meets(s + step) {
                s += step;
            }
            // A graze shorter than a step may be stepped over; what lasts to the end is found.
            if s + step >= far {
                return meets(far).then(|| (place(s, far), far));
            }
            entry = place(s, s + step);
        }
        // The exit: from the entry forwards to the last sample that meets.
        let mut s = entry.max(0.0);
        while s + step < far && meets(s + step) {
            s += step;
        }
        let exit = if s + step >= far {
            if meets(far) { far } else { place(far, s) }
        } else {
            place(s + step, s)
        };
        Some((entry, exit))
    }
}

impl Mesh {
    /// The mesh of the `triangles` of a model's collision mesh on the world axes (kept as
    /// they are, in the order of the mesh's indices), its grid over the box around those that
    /// are something and its reach from `centre` (the entity's position). A triangle with a
    /// corner that is not finite or without area ([`Solid::something`]) is left out of the
    /// grid: nothing meets it.
    fn of(triangles: Arc<[Triangle]>, centre: [f64; 2]) -> Mesh {
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        let mut reach = 0.0f64;
        let mut kept: Vec<u32> = Vec::with_capacity(triangles.len());
        for (n, triangle) in triangles.iter().enumerate() {
            if !Solid::something(triangle) {
                continue;
            }
            if let Ok(n) = u32::try_from(n) {
                kept.push(n);
            }
            for corner in triangle {
                for (k, value) in [(0usize, corner[0]), (1, corner[2])] {
                    if let (Some(low), Some(high)) = (lo.get_mut(k), hi.get_mut(k)) {
                        *low = low.min(value);
                        *high = high.max(value);
                    }
                }
                reach = reach.max(distance([corner[0], corner[2]], centre).sqrt());
            }
        }
        let bounds = if kept.is_empty() {
            (centre, centre)
        } else {
            (lo, hi)
        };
        let extent = (bounds.1[0] - bounds.0[0]).max(bounds.1[1] - bounds.0[1]);
        let cell = if extent.is_finite() && extent > 0.0 {
            (extent / MESH_GRID_CELLS as f64).max(MESH_CELL_MIN_M)
        } else {
            1.0
        };
        let along = |span: f64| {
            usize::try_from((span / cell).ceil() as i64)
                .unwrap_or(1)
                .clamp(1, MESH_GRID_CELLS + 1)
        };
        let cols = along(bounds.1[0] - bounds.0[0]);
        let rows = along(bounds.1[1] - bounds.0[1]);
        let mut grid: Vec<Vec<u32>> = vec![Vec::new(); cols.saturating_mul(rows)];
        for n in kept {
            let Some(triangle) = triangles.get(n as usize) else {
                continue;
            };
            let [a, b, c] = *triangle;
            let x0 = a[0].min(b[0]).min(c[0]);
            let x1 = a[0].max(b[0]).max(c[0]);
            let z0 = a[2].min(b[2]).min(c[2]);
            let z1 = a[2].max(b[2]).max(c[2]);
            let (c0, c1) = (
                Self::column(x0 - bounds.0[0], cell, cols),
                Self::column(x1 - bounds.0[0], cell, cols),
            );
            let (r0, r1) = (
                Self::column(z0 - bounds.0[1], cell, rows),
                Self::column(z1 - bounds.0[1], cell, rows),
            );
            for row in r0..=r1 {
                for col in c0..=c1 {
                    if let Some(slot) = grid.get_mut(row.saturating_mul(cols).saturating_add(col)) {
                        slot.push(n);
                    }
                }
            }
        }
        Mesh {
            triangles,
            grid,
            cols,
            rows,
            cell,
            origin: bounds.0,
            bounds,
            reach,
        }
    }

    /// The column (or the row) of the grid a point `along` an axis of the origin lies in.
    fn column(along: f64, cell: f64, count: usize) -> usize {
        let at = if along.is_finite() && cell > 0.0 {
            (along / cell).floor()
        } else {
            0.0
        };
        usize::try_from(at.max(0.0) as i64)
            .unwrap_or(0)
            .min(count.saturating_sub(1))
    }

    /// Whether `p`, grown by `radius`, lies over the box around the triangles at all.
    fn near(&self, p: [f64; 2], radius: f64) -> bool {
        let (lo, hi) = self.bounds;
        p.iter().all(|v| v.is_finite())
            && p[0] >= lo[0] - radius
            && p[0] <= hi[0] + radius
            && p[1] >= lo[1] - radius
            && p[1] <= hi[1] + radius
    }

    /// Every triangle whose shadow crosses a cell over the box of `radius` around `p` (some
    /// more than once, over the cells it crosses).
    fn around(&self, p: [f64; 2], radius: f64, mut visit: impl FnMut(u32)) {
        let x = p[0] - self.origin[0];
        let z = p[1] - self.origin[1];
        let c0 = Self::column(x - radius, self.cell, self.cols);
        let c1 = Self::column(x + radius, self.cell, self.cols);
        let r0 = Self::column(z - radius, self.cell, self.rows);
        let r1 = Self::column(z + radius, self.cell, self.rows);
        for row in r0..=r1 {
            for col in c0..=c1 {
                if let Some(cell) = self
                    .grid
                    .get(row.saturating_mul(self.cols).saturating_add(col))
                {
                    for &n in cell {
                        visit(n);
                    }
                }
            }
        }
    }

    /// The touch of the triangle `n` and the circle of `radius` at `p`, when the circle comes
    /// within the triangle's shadow. A circle that does not reach the box around the shadow
    /// touches nothing: its centre is outside the shadow and its outline is farther than the
    /// radius, so the triangle is asked nothing more. The cells of a dense mesh hold many
    /// triangles, and beside a wall of 65,000 that was the whole cost of a question.
    fn touch(&self, n: u32, p: [f64; 2], radius: f64) -> Option<Touch> {
        let triangle = self.triangles.get(n as usize)?;
        let [[ax, _, az], [bx, _, bz], [cx, _, cz]] = *triangle;
        let (x0, x1) = (ax.min(bx).min(cx), ax.max(bx).max(cx));
        let (z0, z1) = (az.min(bz).min(cz), az.max(bz).max(cz));
        if p[0] + radius < x0 || p[0] - radius > x1 || p[1] + radius < z0 || p[1] - radius > z1 {
            return None;
        }
        let touch = Touch::of(triangle, p, radius)?;
        let near = touch.inside || distance(touch.point, p) < radius * radius;
        near.then_some(touch)
    }

    /// [`Solid::push`] for the mesh: the circle off the nearest surface that stands between
    /// a step above the feet and the head, again off the next, at most [`MESH_PUSH_PASSES`]
    /// times (an inner corner takes two). `None` when nothing of it is in the character's way.
    fn push_off(&self, p: [f64; 2], radius: f64, feet: f64, head: f64) -> Option<[f64; 2]> {
        let mut at = p;
        let mut pushed = false;
        for _ in 0..MESH_PUSH_PASSES {
            let Some(next) = self.push_once(at, radius, feet, head) else {
                break;
            };
            if next == at {
                break;
            }
            at = next;
            pushed = true;
        }
        pushed.then_some(at)
    }

    /// One push of the circle at `p` ([`Mesh::push_off`]): off the surface nearest to it,
    /// the lowest in index of two as near; `None` when none is in the way.
    fn push_once(&self, p: [f64; 2], radius: f64, feet: f64, head: f64) -> Option<[f64; 2]> {
        if !self.near(p, radius) {
            return None;
        }
        let mut best: Option<(f64, u32, [f64; 2])> = None;
        self.around(p, radius, |n| {
            let Some(touch) = self.touch(n, p, radius) else {
                return;
            };
            // A surface between a step above the feet and the head of the body is a wall to
            // it; what is under the feet or over the head is not.
            if touch.high <= feet + STEP_HEIGHT_M || touch.low >= head {
                return;
            }
            let (dx, dz) = (p[0] - touch.point[0], p[1] - touch.point[1]);
            let dist = distance(p, touch.point);
            // Off the shadow itself, straight out of it; from within, to its nearest edge
            // and on by the radius; from without, away from it up to the radius.
            let out = if dist < MIN_PUSH_DISTANCE_M {
                [
                    touch.point[0] + touch.outward[0] * radius,
                    touch.point[1] + touch.outward[1] * radius,
                ]
            } else {
                let d = dist.sqrt();
                let way = if touch.inside { -radius } else { radius };
                [touch.point[0] + dx / d * way, touch.point[1] + dz / d * way]
            };
            if out.iter().any(|v| !v.is_finite()) {
                return;
            }
            if best
                .as_ref()
                .is_none_or(|(b, index, _)| dist < *b || (dist == *b && n < *index))
            {
                best = Some((dist, n, out));
            }
        });
        best.map(|(_, _, out)| out)
    }

    /// [`Solid::is_ledge`] for the mesh: a surface (not a wall) at the `feet` the circle
    /// comes within, so a character stays on a deck until its circle leaves it.
    fn is_ledge(&self, p: [f64; 2], radius: f64, feet: f64) -> bool {
        if !self.near(p, radius) {
            return false;
        }
        let mut on = false;
        self.around(p, radius, |n| {
            if !on
                && let Some(touch) = self.touch(n, p, radius)
                && !touch.wall
                && feet >= touch.low - ON_THE_TOP_M
                && feet <= touch.high + ON_THE_TOP_M
            {
                on = true;
            }
        });
        on
    }

    /// [`Solid::meets_circle`] for the mesh: the circle's centre in a triangle's shadow, or
    /// within the radius of one.
    fn meets(&self, p: [f64; 2], radius: f64) -> bool {
        if !self.near(p, radius) {
            return false;
        }
        let mut met = false;
        self.around(p, radius, |n| {
            if !met && self.touch(n, p, radius).is_some() {
                met = true;
            }
        });
        met
    }

    /// The highest surface of the mesh over `p`: of the triangles whose shadow holds it, the
    /// top of the highest ([`Touch::high`] there is its surface). `None` under nothing.
    fn support_top(&self, p: [f64; 2]) -> Option<f64> {
        if !self.near(p, 0.0) {
            return None;
        }
        let mut top: Option<f64> = None;
        self.around(p, 0.0, |n| {
            if let Some(touch) = self.touch(n, p, 0.0)
                && touch.inside
            {
                top = Some(top.map_or(touch.high, |t| t.max(touch.high)));
            }
        });
        top
    }

    /// [`Solid::ceiling`] for the mesh: the lowest surface over the circle that is more than
    /// a step above the feet, at or above the head as it is and below it as it would be.
    fn ceiling(&self, p: [f64; 2], radius: f64, feet: f64, now: f64, wanted: f64) -> Option<f64> {
        if !self.near(p, radius) {
            return None;
        }
        let mut low: Option<f64> = None;
        self.around(p, radius, |n| {
            if let Some(touch) = self.touch(n, p, radius)
                && touch.high > feet + STEP_HEIGHT_M
                && touch.low >= feet + now - CEILING_TOLERANCE_M
                && touch.low < feet + wanted
            {
                low = Some(low.map_or(touch.low, |l| l.min(touch.low)));
            }
        });
        low
    }

    /// [`Solid::head_blocked`] for the mesh: a triangle within `radius` of the `eye`.
    fn head_blocked(&self, eye: [f64; 3], radius: f64) -> bool {
        if !self.near([eye[0], eye[2]], radius) {
            return false;
        }
        let mut blocked = false;
        self.around([eye[0], eye[2]], radius, |n| {
            if !blocked
                && let Some(triangle) = self.triangles.get(n as usize)
                && distance_to_triangle(eye, *triangle).is_some_and(|d| d <= radius * radius)
            {
                blocked = true;
            }
        });
        blocked
    }
}

impl Touch {
    /// The touch of the circle of `radius` at `p` and the `triangle`, on the ground plane;
    /// `None` for a triangle with a corner that is not finite or without area. A wall's
    /// shadow is a line and holds nothing; a floor's, a ramp's or a roof's is a triangle.
    fn of(triangle: &[[f64; 3]; 3], p: [f64; 2], radius: f64) -> Option<Touch> {
        let [a, b, c] = *triangle;
        if [a, b, c].iter().flatten().any(|v| !v.is_finite()) {
            return None;
        }
        let normal = cross3(sub3(b, a), sub3(c, a));
        let norm_sq = dot3(normal, normal);
        if norm_sq <= 0.0 {
            return None;
        }
        let low = a[1].min(b[1]).min(c[1]);
        let high = a[1].max(b[1]).max(c[1]);
        let shadow = [[a[0], a[2]], [b[0], b[2]], [c[0], c[2]]];
        let upright = (normal[0] * normal[0] + normal[2] * normal[2]).sqrt();
        if normal[1] * normal[1] <= VERTICAL_SHARE * norm_sq {
            // A wall: over the farthest two of its corners on the ground plane, so a
            // triangle with a corner stacked over another covers the whole of its length.
            let [s0, s1, s2] = shadow;
            let (d01, d02, d12) = (distance(s0, s1), distance(s0, s2), distance(s1, s2));
            let (from, to) = if d01 >= d02 && d01 >= d12 {
                (s0, s1)
            } else if d02 >= d12 {
                (s0, s2)
            } else {
                (s1, s2)
            };
            let facing = if upright > 0.0 {
                [normal[0] / upright, normal[2] / upright]
            } else {
                [1.0, 0.0]
            };
            return Some(Touch {
                point: closest_on_segment(from, to, p),
                outward: facing,
                inside: false,
                low,
                high,
                wall: true,
            });
        }
        let inside = inside(&shadow, p);
        let (point, outward) = nearest_outline_edge(&shadow, p);
        let height =
            a[1] - (normal[0] * (point[0] - a[0]) + normal[2] * (point[1] - a[2])) / normal[1];
        if !height.is_finite() {
            return None;
        }
        // Over the centre the surface is at one height; beside the circle, it slopes on
        // within reach by twice the radius along its steepest way.
        let (low, high) = if inside {
            (height, height)
        } else {
            let spread = 2.0 * (upright / normal[1].abs()) * radius;
            ((height - spread).max(low), (height + spread).min(high))
        };
        Some(Touch {
            point,
            outward,
            inside,
            low,
            high,
            wall: false,
        })
    }
}

/// The point of the outline `shadow` (a triangle on the ground plane, wound either way)
/// nearest to `p`, and the outward direction of the edge it lies on: away from the third
/// corner. A point on the outline counts as in it ([`inside`]), so a push goes by that edge.
fn nearest_outline_edge(shadow: &[[f64; 2]; 3], p: [f64; 2]) -> ([f64; 2], [f64; 2]) {
    let mut best: Option<(f64, [f64; 2], [f64; 2])> = None;
    for (i, &a) in shadow.iter().enumerate() {
        let (Some(&b), Some(&third)) = (shadow.get((i + 1) % 3), shadow.get((i + 2) % 3)) else {
            continue;
        };
        let q = closest_on_segment(a, b, p);
        let d = distance(q, p);
        if best.as_ref().is_some_and(|(bd, _, _)| d >= *bd) {
            continue;
        }
        let (ex, ez) = (b[0] - a[0], b[1] - a[1]);
        let length = (ex * ex + ez * ez).sqrt();
        let mut outward = if length > 0.0 {
            [ez / length, -ex / length]
        } else {
            [1.0, 0.0]
        };
        if outward[0] * (third[0] - a[0]) + outward[1] * (third[1] - a[1]) > 0.0 {
            outward = [-outward[0], -outward[1]];
        }
        best = Some((d, q, outward));
    }
    best.map_or((p, [1.0, 0.0]), |(_, q, outward)| (q, outward))
}

/// The square of the distance between two points on the ground plane.
fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]) * (a[0] - b[0]) + (a[1] - b[1]) * (a[1] - b[1])
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The cross product of two vectors.
fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The square of the distance from `p` to the triangle (`a`, `b`, `c`), by the Voronoi
/// regions of its corners, its edges and its face; `None` for a triangle without area or a
/// number that is not finite.
fn distance_to_triangle(p: [f64; 3], [a, b, c]: [[f64; 3]; 3]) -> Option<f64> {
    let (ab, ac, ap) = (sub3(b, a), sub3(c, a), sub3(p, a));
    let (d1, d2) = (dot3(ab, ap), dot3(ac, ap));
    let of = |q: [f64; 3]| distance3(p, q);
    // The corner a.
    if d1 <= 0.0 && d2 <= 0.0 {
        return Some(of(a));
    }
    let bp = sub3(p, b);
    let (d3, d4) = (dot3(ab, bp), dot3(ac, bp));
    // The corner b.
    if d3 >= 0.0 && d4 <= d3 {
        return Some(of(b));
    }
    // The edge a to b.
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return (d1 - d3 > 0.0).then(|| of(add3(a, scale3(ab, d1 / (d1 - d3)))));
    }
    let cp = sub3(p, c);
    let (d5, d6) = (dot3(ab, cp), dot3(ac, cp));
    // The corner c.
    if d6 >= 0.0 && d5 <= d6 {
        return Some(of(c));
    }
    // The edge a to c.
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return (d2 - d6 > 0.0).then(|| of(add3(a, scale3(ac, d2 / (d2 - d6)))));
    }
    // The edge b to c.
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let den = (d4 - d3) + (d5 - d6);
        return (den > 0.0).then(|| of(add3(b, scale3(sub3(c, b), (d4 - d3) / den))));
    }
    // The face.
    let den = va + vb + vc;
    let (v, w) = (vb / den, vc / den);
    (den > 0.0 && v.is_finite() && w.is_finite())
        .then(|| of(add3(a, add3(scale3(ab, v), scale3(ac, w)))))
}

/// The square of the distance between two points.
fn distance3(a: [f64; 3], b: [f64; 3]) -> f64 {
    dot3(sub3(a, b), sub3(a, b))
}

fn scale3(v: [f64; 3], k: f64) -> [f64; 3] {
    [v[0] * k, v[1] * k, v[2] * k]
}

fn add3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// The six faces of a box by the corners of [`Tilted::corners_of`] (bit 1 of a corner's
/// index says +x, bit 2 +y, bit 4 +z), each the four corners round the face.
const FACES: [[usize; 4]; 6] = [
    [0, 2, 6, 4],
    [1, 3, 7, 5],
    [0, 1, 5, 4],
    [2, 3, 7, 6],
    [0, 1, 3, 2],
    [4, 5, 7, 6],
];

fn sub3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// The turning from `o` to `a` to `b` on the ground plane, by its sign: positive when `b`
/// lies to the left of the line `o` to `a`.
fn cross(o: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

/// Whether `p` is inside the convex outline `hull` or on it, whatever its winding. A point
/// within a rounding's width outside counts as on it (a point put on the outline by
/// [`closest_on_segment`] is a rounding off it).
fn inside(hull: &[[f64; 2]], p: [f64; 2]) -> bool {
    let n = hull.len();
    let far = hull
        .iter()
        .fold(1.0f64, |far, q| far.max(q[0].abs()).max(q[1].abs()))
        .max(p[0].abs())
        .max(p[1].abs());
    let tolerance = 1e-12 * far * far;
    let mut positive = false;
    let mut negative = false;
    for (i, &a) in hull.iter().enumerate() {
        let c = match hull.get((i + 1) % n) {
            Some(&b) => cross(a, b, p),
            None => continue,
        };
        positive = positive || c > tolerance;
        negative = negative || c < -tolerance;
    }
    !(positive && negative)
}

/// The point of the segment `a` to `b` nearest to `p`.
fn closest_on_segment(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> [f64; 2] {
    let (abx, abz) = (b[0] - a[0], b[1] - a[1]);
    let length_sq = abx * abx + abz * abz;
    if !length_sq.is_finite() || length_sq <= 0.0 {
        return a;
    }
    let t = (((p[0] - a[0]) * abx + (p[1] - a[1]) * abz) / length_sq).clamp(0.0, 1.0);
    [a[0] + abx * t, a[1] + abz * t]
}

/// The last two points of `hull`.
fn last_two(hull: &[[f64; 2]]) -> Option<([f64; 2], [f64; 2])> {
    match hull {
        [.., a, b] => Some((*a, *b)),
        _ => None,
    }
}

/// The outline of the corners' points on the ground plane: the convex hull, counter-clockwise,
/// without points that lie on an edge of it.
fn hull(corners: &[[f64; 3]]) -> Vec<[f64; 2]> {
    let mut points: Vec<[f64; 2]> = corners.iter().map(|c| [c[0], c[2]]).collect();
    points.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    points.dedup();
    let mut lower: Vec<[f64; 2]> = Vec::new();
    for &p in &points {
        // The last two points do not turn left (or turn back): the middle one is no corner.
        while last_two(&lower).is_some_and(|(a, b)| cross(a, b, p) <= 0.0) {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<[f64; 2]> = Vec::new();
    for &p in points.iter().rev() {
        while last_two(&upper).is_some_and(|(a, b)| cross(a, b, p) <= 0.0) {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Pushes a point at offset (`dx`, `dz`) from a circle's centre out to distance `reach`;
/// `None` when it is already that far. Two coinciding centres push along +X.
fn push_from_circle(dx: f64, dz: f64, reach: f64) -> Option<(f64, f64)> {
    let dist = (dx * dx + dz * dz).sqrt();
    if !dist.is_finite() || dist >= reach {
        return None;
    }
    if dist < MIN_PUSH_DISTANCE_M {
        return Some((reach, 0.0));
    }
    let k = reach / dist;
    Some((dx * k, dz * k))
}

/// Pushes a circle of `radius` centred at local (`lx`, `lz`) out of the rectangle of half
/// extents `hx`, `hz` centred on the origin; `None` when they do not overlap.
fn push_from_rect(lx: f64, lz: f64, hx: f64, hz: f64, radius: f64) -> Option<(f64, f64)> {
    let qx = lx.clamp(-hx, hx);
    let qz = lz.clamp(-hz, hz);
    let (ex, ez) = (lx - qx, lz - qz);
    let dist = (ex * ex + ez * ez).sqrt();
    if dist > 0.0 {
        if !dist.is_finite() || dist >= radius {
            return None;
        }
        let k = radius / dist;
        return Some((qx + ex * k, qz + ez * k));
    }
    // The centre is inside: leave by the nearest side.
    let pen_x = hx - lx.abs();
    let pen_z = hz - lz.abs();
    if pen_x <= pen_z {
        let side = if lx < 0.0 { -1.0 } else { 1.0 };
        Some((side * (hx + radius), lz))
    } else {
        let side = if lz < 0.0 { -1.0 } else { 1.0 };
        Some((lx, side * (hz + radius)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{Component, Door, EntityDraft, Shape, TriMesh};

    #[test]
    fn rect_push_from_a_face_and_a_corner() {
        assert_eq!(push_from_rect(1.2, 0.0, 1.0, 1.0, 0.3), Some((1.3, 0.0)));
        assert_eq!(push_from_rect(1.4, 0.0, 1.0, 1.0, 0.3), None);
        let (x, z) = push_from_rect(1.1, 1.1, 1.0, 1.0, 0.3).unwrap();
        let d = ((x - 1.0) * (x - 1.0) + (z - 1.0) * (z - 1.0)).sqrt();
        assert!((d - 0.3).abs() < 1e-12);
    }

    #[test]
    fn rect_push_from_inside_takes_the_nearest_side() {
        assert_eq!(push_from_rect(0.0, 0.0, 1.0, 1.0, 0.5), Some((1.5, 0.0)));
        assert_eq!(push_from_rect(-0.1, 0.9, 1.0, 1.0, 0.5), Some((-0.1, 1.5)));
        assert_eq!(push_from_rect(-0.9, 0.1, 1.0, 1.0, 0.5), Some((-1.5, 0.1)));
    }

    /// The solid of a box of `size` (x, y, z) with its bottom at `bottom`, its centre on
    /// (`x`, `z`), turned by `yaw`.
    fn turned_box(x: f64, z: f64, bottom: f64, size: [f64; 3], yaw: f64) -> Solid {
        Solid::from_box(&ModelBox {
            center: [x, bottom + size[1] / 2.0, z],
            half: [size[0] / 2.0, size[1] / 2.0, size[2] / 2.0],
            yaw_deg: yaw,
            pitch_deg: 0.0,
            roll_deg: 0.0,
        })
        .unwrap()
    }

    /// How far the circle of `radius` at `p` reads in the upright box `body`, with no rule
    /// but the push's own: the radius less its distance from the footprint (0 when clear).
    fn raw_depth(body: &Solid, p: [f64; 2], radius: f64) -> f64 {
        let Footprint::Rect {
            half_x,
            half_z,
            sin,
            cos,
        } = body.footprint
        else {
            return 0.0;
        };
        let [cx, cz] = body.centre;
        let (lx, lz) = Solid::to_local(sin, cos, p[0] - cx, p[1] - cz);
        let (qx, qz) = (lx.clamp(-half_x, half_x), lz.clamp(-half_z, half_z));
        let dist = ((lx - qx) * (lx - qx) + (lz - qz) * (lz - qz)).sqrt();
        (radius - dist).max(0.0)
    }

    /// A circle pushed off a body rests on it. Read back, the pushed place is the radius
    /// from the body give or take the rounding of the push: without the resting rule the
    /// push saw the place it had just cleared as in the body again, by that rounding, and
    /// the pass after the bodies moved carried the character off to a side of the box
    /// (2026-12-30). The rounding is an ulp of the coordinates, 4e-12 at 20 km, a few of
    /// those on a turned box: under [`RESTING_ON_A_BODY_M`] everywhere the world reaches.
    #[test]
    fn a_circle_pushed_off_a_body_rests_on_it_however_turned_and_far_the_body_is() {
        let (radius, feet, height) = (0.3, 0.0, 1.8);
        let mut worst = 0.0_f64;
        let mut pushed = 0;
        for (x, z) in [(0.0, 0.0), (20000.0, 20000.0)] {
            for yaw in [0.0, 30.0, 45.0, 137.0] {
                let body = turned_box(x, z, 0.6, [1.8, 0.6, 4.0], yaw);
                for step in 0..720 {
                    let (sin, cos) = deg_to_rad(f64::from(step) * 0.5).psin_cos();
                    for reach in [0.0, 0.5, 1.0, 1.5, 2.0, 2.2, 2.2999, 2.4, 2.6] {
                        let p = [x + sin * reach, z + cos * reach];
                        let Some((clear, _)) = body.body_overlap(p, radius, feet, height) else {
                            continue;
                        };
                        pushed += 1;
                        worst = worst.max(raw_depth(&body, clear, radius));
                        assert!(
                            body.body_overlap(clear, radius, feet, height).is_none(),
                            "the push of {p:?} rests at {clear:?}, read {:.3e} m in",
                            raw_depth(&body, clear, radius)
                        );
                    }
                }
            }
        }
        assert!(pushed > 1000, "{pushed} places were pushed");
        eprintln!(
            "the worst rounding that reads as in: {worst:.3e} m, over {pushed} pushed places"
        );
        assert!(
            worst > 0.0 && worst < RESTING_ON_A_BODY_M,
            "the worst rounding that reads as in: {worst:.3e} m"
        );
    }

    #[test]
    fn circle_push_with_coinciding_centres_is_finite() {
        assert_eq!(push_from_circle(0.0, 0.0, 1.0), Some((1.0, 0.0)));
        assert_eq!(push_from_circle(0.0, 2.0, 1.0), None);
        assert_eq!(push_from_circle(f64::NAN, 0.0, 1.0), None);
    }

    #[test]
    fn a_box_tipped_by_the_quarter_turns_of_its_corners() {
        // A slab 2 x 4 x 1 (x, y, z) on the origin, pitched 90 degrees: it lies along +Z,
        // from y = -0.5 to 0.5.
        let size = [2.0, 4.0, 1.0];
        let corners = Tilted::corners_of(
            size,
            Orientation {
                yaw_deg: 0.0,
                pitch_deg: 90.0,
                roll_deg: 0.0,
            },
            [0.0; 3],
        );
        let tipped = Tilted::of(corners).unwrap();
        let xs: Vec<f64> = corners.iter().map(|c| c[0]).collect();
        let ys: Vec<f64> = corners.iter().map(|c| c[1]).collect();
        let zs: Vec<f64> = corners.iter().map(|c| c[2]).collect();
        assert!(xs.iter().all(|x| x.abs() == 1.0));
        assert!((ys.iter().cloned().fold(f64::MAX, f64::min) + 0.5).abs() < 1e-12);
        assert!((ys.iter().cloned().fold(f64::MIN, f64::max) - 0.5).abs() < 1e-12);
        assert!((zs.iter().cloned().fold(f64::MIN, f64::max) - 4.0).abs() < 1e-12);
        assert_eq!(tipped.hull.len(), 4, "{:?}", tipped.hull);
        // Over a point of its outline the column is the box there; outside it is nothing.
        let (lo, hi) = tipped.column([0.3, 2.0]).unwrap();
        assert!((lo + 0.5).abs() < 1e-9 && (hi - 0.5).abs() < 1e-9);
        assert_eq!(tipped.column([0.3, 4.5]), None);
        assert_eq!(tipped.column([1.5, 2.0]), None);
        // A circle is pushed out of the outline, to its radius from the nearest point.
        let p = tipped.push_out_of([0.0, 4.1], 0.3).unwrap();
        assert!((p[1] - 4.3).abs() < 1e-9 && p[0].abs() < 1e-9, "{p:?}");
        assert_eq!(tipped.push_out_of([0.0, 5.0], 0.3), None);
        let p = tipped.push_out_of([1.05, 2.0], 0.3).unwrap();
        assert!((p[0] - 1.3).abs() < 1e-9, "{p:?}");
        // From inside, out of the nearest side.
        let p = tipped.push_out_of([0.9, 2.0], 0.3).unwrap();
        assert!((p[0] - 1.3).abs() < 1e-9, "{p:?}");
        let p = tipped.push_out_of([0.0, 0.1], 0.3).unwrap();
        assert!((p[1] + 0.3).abs() < 1e-9, "{p:?}");
        // Rolled 45 degrees it leans; its outline reaches x = -4.5 on a crate 4 high.
        let corners = Tilted::corners_of(
            [1.0, 4.0, 1.0],
            Orientation {
                yaw_deg: 0.0,
                pitch_deg: 0.0,
                roll_deg: 45.0,
            },
            [0.0; 3],
        );
        let tipped = Tilted::of(corners).unwrap();
        // A roll alone leans it in one plane: a rectangle, four corners.
        assert_eq!(tipped.hull.len(), 4, "{:?}", tipped.hull);
        let min_x = tipped.hull.iter().map(|p| p[0]).fold(f64::MAX, f64::min);
        assert!((min_x + 4.5 * 0.5f64.sqrt()).abs() < 1e-9, "{min_x}");
        // Over a line across the leaning crate (x = -1.5) the box runs from where the line
        // enters its west face to where it leaves its east face: 1.5 - sqrt(2)/2 to
        // 1.5 + sqrt(2)/2 up; near its foot (x = 0.3) only a hand's height is above it.
        let (lo, hi) = tipped.column([-1.5, 0.0]).unwrap();
        assert!(
            (lo - (1.5 - 0.5f64.sqrt())).abs() < 1e-9 && (hi - (1.5 + 0.5f64.sqrt())).abs() < 1e-9,
            "{lo} {hi}"
        );
        let (_, hi) = tipped.column([0.3, 0.0]).unwrap();
        assert!(hi < 0.6, "{hi}");
        // Tipped both ways, its outline is the hexagon all three edges show.
        let corners = Tilted::corners_of(
            [1.0, 4.0, 1.0],
            Orientation {
                yaw_deg: 30.0,
                pitch_deg: 45.0,
                roll_deg: 45.0,
            },
            [2.0, 1.0, -3.0],
        );
        let tipped = Tilted::of(corners).unwrap();
        assert_eq!(tipped.hull.len(), 6, "{:?}", tipped.hull);
        let projected: Vec<[f64; 2]> = corners.iter().map(|c| [c[0], c[2]]).collect();
        for p in &tipped.hull {
            assert!(projected.contains(p), "{p:?} is a corner");
        }
        // The base is on (2, 1, -3): nothing of the box is below that corner, and the
        // column through it leaves the box through a side.
        let (lo, hi) = tipped.column([2.0, -3.0]).unwrap();
        assert!((lo - 1.0).abs() < 1e-9 && hi > lo + 0.5, "{lo} {hi}");
    }

    #[test]
    fn a_ceiling_is_what_the_head_would_hit_rising() {
        let slab = Solid::from_box(&ModelBox {
            center: [0.0, 1.5, 0.0],
            half: [2.0, 0.1, 2.0],
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: 0.0,
        })
        .unwrap();
        // Lying under it (0.36 tall), rising to standing (1.8): the ceiling is its bottom.
        assert_eq!(slab.ceiling([0.0, 0.0], 0.3, 0.0, 0.36, 1.8), Some(1.4));
        // The head just under it, or a centimetre into it: still the ceiling.
        assert_eq!(slab.ceiling([0.0, 0.0], 0.3, 0.0, 1.399, 1.8), Some(1.4));
        assert_eq!(slab.ceiling([0.0, 0.0], 0.3, 0.0, 1.405, 1.8), Some(1.4));
        // Raising to less than its bottom, beside it, or through it: no ceiling.
        assert_eq!(slab.ceiling([0.0, 0.0], 0.3, 0.0, 0.36, 1.4), None);
        assert_eq!(slab.ceiling([2.5, 0.0], 0.3, 0.0, 0.36, 1.8), None);
        assert_eq!(slab.ceiling([0.0, 0.0], 0.3, 0.0, 1.5, 1.8), None);
        // The circle's edge under the slab counts.
        assert_eq!(slab.ceiling([2.2, 0.0], 0.3, 0.0, 0.36, 1.8), Some(1.4));
        // A wall from the ground up is not a ceiling: the push sees to it.
        let wall = Solid::from_box(&ModelBox {
            center: [0.0, 1.25, 0.0],
            half: [2.0, 1.25, 0.1],
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: 0.0,
        })
        .unwrap();
        assert_eq!(wall.ceiling([0.0, 0.0], 0.3, 0.0, 0.36, 1.8), None);
        // A step is none either.
        let step = Solid::from_box(&ModelBox {
            center: [0.0, 0.15, 0.0],
            half: [2.0, 0.15, 2.0],
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: 0.0,
        })
        .unwrap();
        assert_eq!(step.ceiling([0.0, 0.0], 0.3, 0.0, 0.36, 1.8), None);
        // The same slab tipped by a quarter turn about its own x lies as flat as before, 4 by
        // 4 m and 0.2 m thick: a ceiling over its outline, of a circle whose centre is off it
        // but touches it (the column over the nearest point of the outline), and of none that
        // is further away than its radius.
        let tipped = Solid::from_box(&ModelBox {
            center: [0.0, 1.5, 0.0],
            half: [2.0, 2.0, 0.1],
            yaw_deg: 0.0,
            pitch_deg: 90.0,
            roll_deg: 0.0,
        })
        .unwrap();
        assert!(matches!(tipped.footprint, Footprint::Tilted(_)));
        let close = |a: Option<f64>, b: f64| a.is_some_and(|x| (x - b).abs() < 1e-9);
        assert!(close(tipped.ceiling([0.0, 0.0], 0.3, 0.0, 0.36, 1.8), 1.4));
        assert!(close(tipped.ceiling([2.2, 0.0], 0.3, 0.0, 0.36, 1.8), 1.4));
        assert_eq!(tipped.ceiling([2.4, 0.0], 0.3, 0.0, 0.36, 1.8), None);
        assert_eq!(tipped.ceiling([0.0, 0.0], 0.3, 0.0, 0.36, 1.4), None);
        // On edge (a quarter turn about z: 0.2 m wide and 4 m tall) it is a wall, not a ceiling.
        let edge = Solid::from_box(&ModelBox {
            center: [0.0, 1.5, 0.0],
            half: [2.0, 2.0, 0.1],
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: 90.0,
        })
        .unwrap();
        assert_eq!(edge.ceiling([0.0, 0.0], 0.3, 0.0, 0.36, 1.8), None);
    }

    #[test]
    fn local_and_world_frames_are_inverse() {
        let (s, c) = deg_to_rad(30.0).psin_cos();
        let (lx, lz) = Solid::to_local(s, c, 0.7, -1.3);
        let (wx, wz) = Solid::to_world(s, c, lx, lz);
        assert!((wx - 0.7).abs() < 1e-12 && (wz + 1.3).abs() < 1e-12);
        // Local -Z (an entity's front) turns like `yaw_forward`.
        let (fx, fz) = Solid::to_world(s, c, 0.0, -1.0);
        let f = gamecraft_math::yaw_forward(30.0);
        assert!((fx - f.x).abs() < 1e-12 && (fz - f.z).abs() < 1e-12);
    }

    /// An axis-aligned box of half extents 1 m and 1 m about the origin, from `bottom` to
    /// `top`.
    fn slab(bottom: f64, top: f64) -> Solid {
        Solid::from_box(&ModelBox {
            center: [0.0, (bottom + top) / 2.0, 0.0],
            half: [1.0, (top - bottom) / 2.0, 1.0],
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: 0.0,
        })
        .unwrap()
    }

    /// The solid of an L-shaped prism 3 m high standing on the origin: its long arm along x
    /// from z = 0 to 2, its short one along z from x = 0 to 2, its missing quadrant at
    /// x > 2 and z > 2; `yaw` turns it about its `at`.
    fn ell_solid(at: [f64; 3], yaw: f64) -> Solid {
        let mut world = gamecraft_world::World::new("prism", 7);
        let id = world
            .add_entity(gamecraft_world::EntityDraft {
                name: "ell".to_owned(),
                position: at,
                rotation_y_deg: yaw,
                components: vec![gamecraft_world::Component::Shape(gamecraft_world::Shape {
                    kind: gamecraft_world::ShapeKind::Prism,
                    solid: true,
                    height_m: Some(3.0),
                    outline: vec![
                        [0.0, 0.0],
                        [4.0, 0.0],
                        [4.0, 2.0],
                        [2.0, 2.0],
                        [2.0, 4.0],
                        [0.0, 4.0],
                    ],
                    ..gamecraft_world::Shape::default()
                })],
                ..gamecraft_world::EntityDraft::default()
            })
            .expect("a prism the document takes");
        Solid::from_entity(world.entity(id).expect("added"), None).expect("a solid prism")
    }

    #[test]
    fn a_prism_is_met_by_its_rings_not_by_the_box_around_them() {
        let ell = ell_solid([0.0; 3], 0.0);
        assert_eq!(ell.span(), Some((0.0, 3.0)));
        assert!(ell.standable());
        assert!(ell.meets_circle([1.0, 1.0], 0.3), "in the long arm");
        // The missing quadrant of the box around the prism meets nothing.
        assert!(!ell.meets_circle([3.5, 3.5], 0.3), "{ell:?}");
        assert!(
            ell.meets_circle([3.0, 2.1], 0.3),
            "within the radius of a wall"
        );
        assert!(!ell.meets_circle([3.0, 2.4], 0.3));
        assert!(!ell.meets_circle([f64::NAN, 1.0], 0.3));
        // The roof is where the rings are, the ground is not.
        assert_eq!(ell.support_top(1.0, 1.0), Some(3.0));
        assert_eq!(ell.support_top(3.5, 3.5), None);
        assert_eq!(ell.support_top(1.0, 3.5), Some(3.0), "the short arm");
    }

    #[test]
    fn a_circle_is_pushed_out_of_a_prism_to_its_walls_and_its_inner_corner() {
        let ell = ell_solid([0.0; 3], 0.0);
        // Into the long arm's south wall: out to the radius.
        assert_eq!(ell.push([3.0, 0.1], 0.3, 0.0, 1.7), Some([3.0, -0.3]));
        // Into the wall of the missing quadrant.
        assert_eq!(ell.push([3.0, 2.1], 0.3, 0.0, 1.7), Some([3.0, 2.3]));
        // Round the inner corner: off both walls about the corner.
        let [x, z] = ell.push([2.1, 2.1], 0.3, 0.0, 1.7).expect("pushed");
        assert!((x - 2.3).abs() < 1e-9 && (z - 2.3).abs() < 1e-9, "{x} {z}");
        // From inside: out through the nearest wall.
        assert_eq!(ell.push([1.0, 0.2], 0.3, 0.0, 1.7), Some([1.0, -0.3]));
        assert_eq!(ell.push([1.0, 3.8], 0.3, 0.0, 1.7), Some([1.0, 4.3]));
        // A low prism is a step, not a wall; clear of it, nothing.
        let mut low = ell_solid([0.0; 3], 0.0);
        low.top = 0.2;
        assert_eq!(low.push([2.0, 1.9], 0.3, 0.0, 1.7), None);
        assert_eq!(ell.push([3.5, 3.5], 0.3, 0.0, 1.7), None);
        // Turned by a quarter: the long arm now lies along z, west of `at`.
        let turned = ell_solid([10.0, 0.0, -5.0], 90.0);
        assert!(turned.meets_circle([11.0, -7.0], 0.0), "the long arm");
        assert!(
            !turned.meets_circle([13.0, -8.0], 0.0),
            "the missing quadrant"
        );
        assert!(turned.meets_circle([13.0, -6.0], 0.0), "the short arm");
        assert_eq!(turned.push([11.0, -5.1], 0.3, 0.0, 1.7), Some([11.0, -4.7]));
    }

    #[test]
    fn a_line_along_a_prism_is_met_where_its_rings_are() {
        let ell = ell_solid([0.0; 3], 0.0);
        // East along z = 1 from x = -5: in at x = -0.3, out at x = 4.3 (the radius counted).
        let (near, far) = ell
            .along([-5.0, 1.0], [1.0, 0.0], 0.3)
            .expect("through the long arm");
        assert!(
            (near - 4.7).abs() < 1e-6 && (far - 9.3).abs() < 1e-6,
            "{near} {far}"
        );
        // Along z = 3: the long arm is not there; the short one ends at x = 2.
        let (near, far) = ell
            .along([-5.0, 3.0], [1.0, 0.0], 0.3)
            .expect("through the short arm");
        assert!(
            (near - 4.7).abs() < 1e-6 && (far - 7.3).abs() < 1e-6,
            "{near} {far}"
        );
        // South over the missing quadrant, on into the long arm: in at z = 2, out at z = 0.
        let (near, far) = ell
            .along([3.5, 10.0], [0.0, -1.0], 0.0)
            .expect("over the missing quadrant into the arm");
        assert!(
            (near - 8.0).abs() < 1e-5 && (far - 10.0).abs() < 1e-5,
            "{near} {far}"
        );
        // East through the missing quadrant: nothing.
        assert_eq!(ell.along([3.0, 3.5], [1.0, 0.0], 0.0), None);
        // From inside, negative to the wall it leaves through.
        // The entry 3.3 m behind, the exit 1.3 m ahead.
        let (near, far) = ell
            .along([1.0, 1.0], [-1.0, 0.0], 0.3)
            .expect("from inside");
        assert!(
            (near - (-3.3)).abs() < 1e-5 && (far - 1.3).abs() < 1e-5,
            "{near} {far}"
        );
    }

    #[test]
    fn a_step_is_a_top_above_the_feet_within_the_step_height_that_the_circle_meets() {
        let step = slab(0.125, 0.25);
        // A circle of 0.3 m at the face: its edge reaches 0.1 m into the footprint.
        assert_eq!(step.step_top([0.0, 1.2], 0.3, 0.0, 1.8), Some(0.25));
        // The top the character stands on, a wall, a rise over the step height, a circle that
        // misses it: no step.
        assert_eq!(step.step_top([0.0, 1.2], 0.3, 0.25, 1.8), None);
        assert_eq!(slab(0.0, 3.0).step_top([0.0, 1.2], 0.3, 0.0, 1.8), None);
        assert_eq!(slab(0.0, 0.375).step_top([0.0, 1.2], 0.3, 0.0, 1.8), None);
        assert_eq!(step.step_top([0.0, 1.5], 0.3, 0.0, 1.8), None);
        // A body above the head of a character 0.125 m tall is not met.
        assert_eq!(
            slab(0.1875, 0.25).step_top([0.0, 1.2], 0.3, 0.0, 0.125),
            None
        );
        assert_eq!(
            slab(0.1875, 0.25).step_top([0.0, 1.2], 0.3, 0.0, 1.8),
            Some(0.25)
        );
    }

    #[test]
    fn a_ledge_is_the_top_under_the_circle_at_the_feet() {
        let step = slab(0.125, 0.25);
        assert!(step.is_ledge([0.0, 1.2], 0.3, 0.25));
        // Not at another height, and not when the circle has left the top.
        assert!(!step.is_ledge([0.0, 1.2], 0.3, 0.2));
        assert!(!step.is_ledge([0.0, 1.5], 0.3, 0.25));
    }

    /// The triangles of a quad `a b c d` in order round it, two, wound as its corners are.
    fn quad(a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3]) -> Vec<[[f64; 3]; 3]> {
        vec![[a, b, c], [a, c, d]]
    }

    /// The mesh of `triangles` as a solid about the origin.
    fn mesh_solid(triangles: &[[[f64; 3]; 3]]) -> Solid {
        let mesh = TriMesh::new(
            triangles.iter().flatten().copied().collect(),
            (0..triangles.len() * 3).map(|i| i as u32).collect(),
        );
        Solid::from_mesh(&mesh, [0.0, 0.0]).expect("a mesh is a solid")
    }

    /// An L-shaped wall 3 m high: an arm 6 m along x, 2 m wide, and one 6 m along z, 2 m
    /// wide; the eight faces of its shell, two triangles each. Its inner corner is at
    /// (2, 0, 2); the missing quadrant is x > 2 and z > 2.
    fn ell_triangles() -> Vec<[[f64; 3]; 3]> {
        let h = 3.0;
        let mut out = Vec::new();
        for [a, b, c, d] in [
            [
                [0.0, 0.0, 0.0],
                [6.0, 0.0, 0.0],
                [6.0, h, 0.0],
                [0.0, h, 0.0],
            ],
            [
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 6.0],
                [0.0, h, 6.0],
                [0.0, h, 0.0],
            ],
            [
                [2.0, 0.0, 2.0],
                [6.0, 0.0, 2.0],
                [6.0, h, 2.0],
                [2.0, h, 2.0],
            ],
            [
                [2.0, 0.0, 2.0],
                [2.0, 0.0, 6.0],
                [2.0, h, 6.0],
                [2.0, h, 2.0],
            ],
            [
                [6.0, 0.0, 0.0],
                [6.0, 0.0, 2.0],
                [6.0, h, 2.0],
                [6.0, h, 0.0],
            ],
            [
                [0.0, 0.0, 6.0],
                [2.0, 0.0, 6.0],
                [2.0, h, 6.0],
                [0.0, h, 6.0],
            ],
            [[0.0, h, 0.0], [6.0, h, 0.0], [6.0, h, 2.0], [0.0, h, 2.0]],
            [[0.0, h, 0.0], [2.0, h, 0.0], [2.0, h, 6.0], [0.0, h, 6.0]],
        ] {
            out.extend(quad(a, b, c, d));
        }
        out
    }

    #[test]
    fn a_circle_is_pushed_off_the_triangles_of_a_mesh_and_never_out_of_its_inside() {
        let ell = mesh_solid(&ell_triangles());
        assert_eq!(ell.span(), None);
        assert!(!ell.standable());
        assert_eq!(ell.along([-5.0, 1.0], [1.0, 0.0], 0.3), None);
        // The south face from outside, and from within the shell: off it, to the side the
        // circle is on. Nothing carries a character out of what has no inside.
        let close = |got: Option<[f64; 2]>, want: [f64; 2]| {
            got.is_some_and(|g| (g[0] - want[0]).abs() < 1e-9 && (g[1] - want[1]).abs() < 1e-9)
        };
        assert!(close(ell.push([3.0, -0.1], 0.3, 0.0, 1.7), [3.0, -0.3]));
        assert!(close(ell.push([3.0, 0.1], 0.3, 0.0, 1.7), [3.0, 0.3]));
        // On the plane of a wall itself: straight out of it, one side or the other.
        let out = ell.push([3.0, 0.0], 0.3, 0.0, 1.7).expect("off the wall");
        assert!(
            (out[0] - 3.0).abs() < 1e-9 && (out[1].abs() - 0.3).abs() < 1e-9,
            "{out:?}"
        );
        // Round the inner corner, where the two inner faces end: a circle inside the corner
        // is set a radius from each of the two walls; one round the corner's end, a radius
        // from it, on the side the circle came from.
        let k = 0.3 * std::f64::consts::FRAC_1_SQRT_2;
        assert!(close(ell.push([2.1, 2.1], 0.3, 0.0, 1.7), [2.3, 2.3]));
        assert!(close(
            ell.push([1.9, 1.9], 0.3, 0.0, 1.7),
            [2.0 - k, 2.0 - k]
        ));
        // The missing quadrant of the box around the wall meets nothing; a wall is met
        // within the radius.
        assert_eq!(ell.push([2.5, 2.5], 0.3, 0.0, 1.7), None);
        assert_eq!(ell.push([3.5, 3.5], 0.3, 0.0, 1.7), None);
        assert!(ell.meets_circle([3.0, 2.1], 0.3));
        assert!(!ell.meets_circle([3.0, 2.4], 0.3));
        assert!(!ell.meets_circle([f64::NAN, 1.0], 0.3));
        // Above the wall: nothing.
        assert_eq!(ell.push([3.0, -0.1], 0.3, 3.0, 1.7), None);
        // The roof is where its triangles are: ground for one standing on it.
        assert_eq!(ell.support_top(1.0, 1.0), Some(3.0));
        assert_eq!(ell.support_top(3.0, 1.0), Some(3.0));
        assert_eq!(ell.support_top(3.5, 3.5), None);
        assert_eq!(ell.support_top(3.0, 3.0), None);
        assert_eq!(ell.support_top(6.5, 1.0), None);
        let farthest = ell_triangles()
            .iter()
            .flatten()
            .map(|c| (c[0] * c[0] + c[2] * c[2]).sqrt())
            .fold(0.0, f64::max);
        assert!((ell.reach() - farthest).abs() < 1e-9);
        // The head, under the roof and clear of the walls: free. Against a wall, or at the
        // roof: blocked.
        assert!(!ell.head_blocked([1.0, 1.5], 1.5, 0.05));
        assert!(ell.head_blocked([1.0, 0.02], 1.5, 0.05));
        assert!(!ell.head_blocked([1.0, 0.1], 1.5, 0.05));
        assert!(ell.head_blocked([1.0, 1.0], 2.95, 0.05));
        assert!(!ell.head_blocked([1.0, 1.0], 2.9, 0.05));
        assert!(!ell.head_blocked([3.5, 3.5], 1.5, 0.05));
        // Lying under the roof, rising: it stops the rise of a body that would be tall
        // under it, not one that stays below it.
        assert_eq!(ell.ceiling([1.0, 1.0], 0.3, 0.0, 0.36, 2.5), None);
        assert_eq!(ell.ceiling([1.0, 1.0], 0.3, 0.0, 0.36, 3.5), Some(3.0));
        // A wall beside the circle is no ceiling of its own: where the roof is not over it,
        // none; the roof over a point by a wall is.
        assert_eq!(ell.ceiling([3.0, 2.4], 0.3, 0.0, 0.36, 3.5), None);
        assert_eq!(ell.ceiling([3.0, 1.9], 0.3, 0.0, 0.36, 3.5), Some(3.0));
        assert!(!ell.over([1.0, 1.0], 0.3, 1.8));
    }

    #[test]
    fn a_bridge_deck_is_ground_on_top_and_nothing_under_it() {
        let deck = mesh_solid(&quad(
            [0.0, 3.0, 0.0],
            [4.0, 3.0, 0.0],
            [4.0, 3.0, 4.0],
            [0.0, 3.0, 4.0],
        ));
        assert_eq!(deck.support_top(2.0, 2.0), Some(3.0));
        assert_eq!(deck.support_top(5.0, 2.0), None);
        // Under it, and on it: nothing pushes; a rise under it stops at it, a body that
        // would stay under it rises free.
        assert_eq!(deck.push([2.0, 2.0], 0.3, 0.0, 1.7), None);
        assert_eq!(deck.push([2.0, 2.0], 0.3, 3.0, 1.7), None);
        assert_eq!(deck.ceiling([2.0, 2.0], 0.3, 0.0, 0.36, 2.5), None);
        assert_eq!(deck.ceiling([2.0, 2.0], 0.3, 0.0, 0.36, 3.5), Some(3.0));
        // A deck too low to stand under: pushed out from under it, to its edge and on by
        // the radius; clear of it, nothing; crouched, free.
        let low = mesh_solid(&quad(
            [0.0, 1.2, 0.0],
            [4.0, 1.2, 0.0],
            [4.0, 1.2, 4.0],
            [0.0, 1.2, 4.0],
        ));
        let out = low.push([2.0, 3.8], 0.3, 0.0, 1.7).expect("pushed out");
        assert!(
            (out[1] - 4.3).abs() < 1e-9 && (out[0] - 2.0).abs() < 1e-9,
            "{out:?}"
        );
        assert_eq!(low.push([2.0, 4.5], 0.3, 0.0, 1.7), None);
        assert_eq!(low.push([2.0, 2.0], 0.3, 0.0, 1.1), None);
        // A low one is a step, walked onto: nothing pushes at its edge.
        let step = mesh_solid(&quad(
            [0.0, 0.3, 0.0],
            [4.0, 0.3, 0.0],
            [4.0, 0.3, 4.0],
            [0.0, 0.3, 4.0],
        ));
        assert_eq!(step.push([2.0, 3.9], 0.3, 0.0, 1.7), None);
        assert_eq!(step.support_top(2.0, 3.9), Some(0.3));
        // A deck that is no step: pushed off its edge.
        let high = mesh_solid(&quad(
            [0.0, 0.6, 0.0],
            [4.0, 0.6, 0.0],
            [4.0, 0.6, 4.0],
            [0.0, 0.6, 4.0],
        ));
        assert!(high.push([2.0, 3.9], 0.3, 0.0, 1.7).is_some());
        // A mesh far off meets nothing.
        assert!(!deck.meets_circle([100.0, 100.0], 0.3));
    }

    #[test]
    fn a_ramp_is_ground_however_it_slopes_and_its_side_is_a_wall_where_it_is_high() {
        // Rising from x = 0 to x = 4, where it is 2 m up.
        let ramp = mesh_solid(&quad(
            [0.0, 0.0, 0.0],
            [4.0, 2.0, 0.0],
            [4.0, 2.0, 4.0],
            [0.0, 0.0, 4.0],
        ));
        assert_eq!(ramp.support_top(2.0, 2.0), Some(1.0));
        assert_eq!(ramp.support_top(3.0, 3.0), Some(1.5));
        assert_eq!(ramp.support_top(5.0, 2.0), None);
        // On it: nothing pushes, at its own height, nor with the feet a little below it.
        assert_eq!(ramp.push([2.0, 2.0], 0.3, 1.0, 1.7), None);
        assert_eq!(ramp.push([2.0, 2.0], 0.3, 0.7, 1.7), None);
        // Beside it, where it is 1.5 m up: a wall.
        let out = ramp.push([3.0, -0.2], 0.3, 0.0, 1.7).expect("pushed");
        assert!(
            (out[0] - 3.0).abs() < 1e-9 && (out[1] + 0.3).abs() < 1e-9,
            "{out:?}"
        );
        // At its foot, where it is at the feet: a step onto it.
        assert_eq!(ramp.push([-0.2, 2.0], 0.3, 0.0, 1.7), None);
        // Beside its high end, the head by the surface is blocked, a step away not.
        assert!(ramp.head_blocked([3.0, -0.02], 1.5, 0.05));
        assert!(!ramp.head_blocked([3.0, -0.2], 1.5, 0.05));
        // On the ramp itself, the ground under the head is no wall to it.
        assert!(!ramp.head_blocked([2.0, 2.0], 1.6, 0.05));
    }

    #[test]
    fn what_is_no_triangle_is_no_solid_of_it() {
        assert!(Solid::from_mesh(&TriMesh::default(), [0.0, 0.0]).is_none());
        // A corner that is not finite, three corners on a line, an index past the corners:
        // left out; the one floor triangle is the solid.
        let bad = TriMesh::new(
            vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [2.0, 0.0, 0.0],
                [f64::NAN, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                [2.0, 0.0, 0.0],
                [0.0, 0.0, 2.0],
            ],
            vec![0, 1, 2, 3, 4, 5, 0, 4, 9, 0, 6, 7],
        );
        let solid = Solid::from_mesh(&bad, [0.0, 0.0]).expect("one triangle is something");
        assert_eq!(solid.support_top(0.5, 0.5), Some(0.0));
        assert_eq!(solid.support_top(1.5, 1.5), None);
        assert_eq!(solid.push([0.5, 0.5], 0.3, 0.0, 1.7), None);
        // A centre that is not a number gives no solid.
        let flat = TriMesh::new(
            vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            vec![0, 1, 2],
        );
        assert!(Solid::from_mesh(&flat, [f64::NAN, 0.0]).is_none());
        // The square of the distance to a triangle, by the region the point lies in.
        let tri = [[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 0.0, 2.0]];
        assert_eq!(distance_to_triangle([0.5, 3.0, 0.5], tri), Some(9.0));
        assert_eq!(distance_to_triangle([-1.0, 0.0, 0.0], tri), Some(1.0));
        assert_eq!(distance_to_triangle([3.0, 1.0, 0.0], tri), Some(2.0));
        assert_eq!(distance_to_triangle([1.0, 4.0, 1.0], tri), Some(16.0));
        // By its corner at (0, 0, 2), two up and aside, one up: 2 + 1.
        assert_eq!(distance_to_triangle([1.0, 1.0, 3.0], tri), Some(3.0));
        assert_eq!(distance_to_triangle([0.0, 0.0, -2.0], tri), Some(4.0));
        assert_eq!(distance_to_triangle([f64::NAN, 0.0, 0.0], tri), None);
        // A triangle that is no triangle is never asked of (the mesh left it out); asked
        // anyway, it answers for what its corners are: the point lies on them.
        let line = [[0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]];
        assert_eq!(distance_to_triangle([1.0, 0.0, 0.0], line), Some(0.0));
    }

    /// A door's panel is no fixed solid, at a whole take-over nor at a listed one: both
    /// leave its entity out ([`Fixed::filling`]), so an open door stays open for a walker
    /// after a change. A listed take-over that gave it one blocked every open door.
    #[test]
    fn a_door_gets_no_fixed_solid_at_a_whole_take_over_nor_at_a_listed_one() {
        let mut world = World::new("door", 1);
        let door = world
            .add_entity(EntityDraft {
                name: "Door".into(),
                components: vec![
                    Component::Shape(Shape {
                        kind: ShapeKind::Box,
                        size: [0.9, 2.0, 0.04],
                        ..Shape::default()
                    }),
                    Component::Door(Door::default()),
                ],
                ..EntityDraft::default()
            })
            .expect("a valid door");
        let wall = world
            .add_entity(EntityDraft {
                name: "Wall".into(),
                position: [3.45, 0.0, 0.0],
                components: vec![Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [6.0, 3.0, 0.3],
                    ..Shape::default()
                })],
                ..EntityDraft::default()
            })
            .expect("a valid wall");
        let mut solids = Solids::default();
        for entity in world.entities() {
            solids.add(&world, entity);
        }
        assert_eq!(
            solids.owned_by(&[wall]).len(),
            1,
            "the wall is a fixed solid"
        );
        assert!(
            solids.of_ids(&[door]).is_empty(),
            "a door's panel is where its swing has it, not a fixed solid"
        );
        for ids in [&[door][..], &[door, wall][..]] {
            solids.renew(&world, ids);
            let owners: Vec<EntityId> = solids.with_owners().map(|(owner, _)| owner).collect();
            assert_eq!(owners, vec![wall], "a listed take-over of {ids:?}");
        }
    }
}
