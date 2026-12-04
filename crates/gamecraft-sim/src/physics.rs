//! The physics adapter: the rigid-body library behind one type (AGENTS.md rule 19,
//! `docs/design/physics.md`).
//!
//! This is the only file of the workspace that names the library, `rapier3d_f64`, as only
//! `gamecraft-render` names VisionCraft's renderer. Everything it offers is in the engine's
//! terms: a body belongs to an [`EntityId`], a pose is metres and a unit quaternion, a step is
//! a tick ([`DT`] in [`SUBSTEPS`] substeps), and a refusal is a [`SimError`] sentence. Nothing
//! of the library shows in what this type offers, so a new version of it, or another library,
//! changes this file only.
//!
//! # What it holds
//!
//! - **Dynamic bodies** ([`Physics::add_dynamic`]): a body for an entity, at the entity's pose
//!   (its position is the entity's base, so [`Physics::pose`] hands back what the simulation
//!   writes into the entity), with one collider placed at `at` in the body's own frame and a
//!   mass met by the one density its shape needs.
//! - **Fixed colliders** ([`Physics::add_fixed`], [`Physics::add_fixed_cuboids`]): the terrain
//!   ([`Physics::set_terrain`], the very triangles of the engine's [`HeightField`]) and the
//!   solid shapes and models of a world. They never move; dynamic bodies land on them.
//! - **Grounds** ([`Physics::add_fixed_trimesh`]): a fixed triangle mesh that is nobody's
//!   collider, the physics spike's ground.
//!
//! # The fence
//!
//! The library is not written under the golden rules: a lookup by a stale handle panics, a
//! triangle that names a vertex which does not exist is indexed without a check, and a number
//! that is not finite spreads to whatever the body touches. So nothing reaches it unchecked:
//!
//! - every number is finite before it enters; a rotation is a unit quaternion; a size and a
//!   mass are within their ranges; a speed is at most [`MAX_SPEED_MPS`] and
//!   [`MAX_ANGULAR_SPEED_RADPS`] (the library clamps every substep to them, so a faster
//!   request is refused, not cut: an impulse too, before it is applied);
//! - bodies are kept in a `BTreeMap` keyed by entity and found with `get`: an entity without
//!   a body is [`SimError::NoBody`], never a panic;
//! - a triangle mesh is checked before it is handed over (every triangle names three vertices
//!   that exist), and a world holds at most [`MAX_MESH_TRIANGLES`] triangles in a mesh and
//!   [`MAX_BODIES`] bodies, so nothing is allocated by a count nobody checked.
//!
//! What the fence does not do: a body whose state stops being finite is disabled by the
//! library itself (its `Quarantine`), and [`Physics::pose`] returns what the library then
//! keeps, finite or not. The simulation checks the poses after every step before it writes
//! them into the world, and takes such a body out.

use std::collections::BTreeMap;
use std::fmt;

use gamecraft_math::StateHasher;
use gamecraft_world::EntityId;
use gamecraft_world::HeightField;
use gamecraft_world::limits::{BODY_MASS_MAX_KG, BODY_MASS_MIN_KG, MAX_COORDINATE_M};
use rapier::dynamics::{RigidBody, RigidBodyBuilder, RigidBodyHandle};
use rapier::geometry::{
    Array2, ColliderBuilder, ColliderHandle, Group, HeightField as LibraryHeightField,
    HeightFieldCellStatus, HeightFieldFlags, InteractionGroups, Ray, RayCast, SharedShape,
};
use rapier::math::{Rotation, Vector};
use rapier::pipeline::PhysicsWorld;
use rapier3d_f64 as rapier;

use crate::{DT, GRAVITY_MPS2, SimError, TICK_HZ};

/// Solver substeps a tick: the library's default (four solver iterations, each integrating the
/// positions once), as the physics spike ran them (`docs/design/physics.md`).
pub const SUBSTEPS: usize = 4;

/// Most bodies in one world, fixed and dynamic together; a world that asks for more is
/// refused by name. A start, to be set from the budget of step 9 of the plan.
pub const MAX_BODIES: usize = 65_536;

/// Most triangles in one fixed triangle mesh (a ground).
pub const MAX_MESH_TRIANGLES: usize = 1_000_000;

/// Most vertices in one fixed triangle mesh: three a triangle.
pub const MAX_MESH_VERTICES: usize = 3 * MAX_MESH_TRIANGLES;

/// Fastest a body is given, metres per second. It is the library's own cap (the default of
/// its `normalized_max_linear_velocity`), which it applies to every substep.
pub const MAX_SPEED_MPS: f64 = 400.0;

/// Fastest a body is given, radians per second. The library keeps the rotation of a body
/// under a quarter turn in one tick (its `MAX_ROTATION`, private), and this is that cap.
pub const MAX_ANGULAR_SPEED_RADPS: f64 = core::f64::consts::FRAC_PI_4 * TICK_HZ as f64;

/// How far the squared length of a rotation may be from 1: anything further is not a unit
/// quaternion.
pub const MAX_ROTATION_NORM_ERROR: f64 = 1.0e-6;

/// Most one impulse moves a body with, newton-seconds, either way on an axis.
pub const MAX_IMPULSE_NS: f64 = 1.0e9;

/// Most one torque impulse turns a body with, newton-metres-seconds, either way on an axis.
pub const MAX_TORQUE_IMPULSE_NMS: f64 = 1.0e9;

/// Coulomb friction of the terrain: the library's own default, as the ground of the physics
/// spike.
pub const TERRAIN_FRICTION: f64 = 0.5;

/// A walking character can push bodies up to this mass.
const CHARACTER_PUSH_MASS_KG: f64 = 100.0;
/// Upper bound on the force a blocked walking character applies to a body.
const CHARACTER_PUSH_FORCE_N: f64 = 250.0;
/// Collision groups between the kinematic capsules and bodies they can move.
const CHARACTER_GROUP: Group = Group::GROUP_1;
const PUSHABLE_GROUP: Group = Group::GROUP_2;
const HEAVY_GROUP: Group = Group::GROUP_3;

/// The components of a vector, then a quaternion's `w`, for the sentences.
const COMPONENTS: [&str; 4] = ["x", "y", "z", "w"];

/// Where a body is and how it is turned: its position in metres on the world axes (Y up)
/// and its rotation as a unit quaternion `(x, y, z, w)`.
///
/// A body created by [`Physics::add_dynamic`] stands at its entity's pose: the position is
/// the entity's base and the collider sits at `at` above it, so the pose handed back is the
/// entity's, written into the world as it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// The position, metres.
    pub position: [f64; 3],
    /// The unit rotation `(x, y, z, w)`; `(0, 0, 0, 1)` is no rotation.
    pub rotation: [f64; 4],
}

impl Pose {
    /// Whether every number of the pose is finite.
    pub fn is_finite(&self) -> bool {
        self.position
            .iter()
            .chain(&self.rotation)
            .all(|v| v.is_finite())
    }
}

/// How fast a body moves: linear in metres per second and angular in radians per second, both
/// on the world axes (degrees belong to the command surface, not here).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Velocity {
    /// Metres per second.
    pub linear: [f64; 3],
    /// Radians per second.
    pub angular: [f64; 3],
}

impl Velocity {
    /// A body at rest.
    pub const ZERO: Velocity = Velocity {
        linear: [0.0; 3],
        angular: [0.0; 3],
    };

    /// Whether the body is at rest, to the bit.
    pub fn is_zero(&self) -> bool {
        self.linear.iter().chain(&self.angular).all(|v| *v == 0.0)
    }
}

/// An impulse, the change of motion a blow gives: it changes the velocity at once. Applied at
/// a point off the centre of mass it turns the body as well as moving it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Impulse {
    /// Newton-seconds, on the world axes.
    pub linear: [f64; 3],
    /// A torque impulse, newton-metres-seconds, on the world axes.
    pub torque: [f64; 3],
    /// A world point the impulse is given at (its distance from the centre of mass turns the
    /// body); the centre of mass when left out.
    pub at: Option<[f64; 3]>,
}

/// What makes a body move as it does when it is made: its mass and the velocity it starts
/// with.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Dynamic {
    /// Kilograms.
    pub mass_kg: f64,
    /// Where it starts, metres and radians per second.
    pub velocity: Velocity,
}

/// The surface of a collider: how it grips and how it bounces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    /// Coulomb friction, 0 (no grip) or more; 0.5 is a common value.
    pub friction: f64,
    /// Restitution, from 0 (no bounce) to 1 (bounces back to where it fell from).
    pub restitution: f64,
}

/// What a collider is shaped like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// A box: half its extents along its own x, y and z, metres.
    Cuboid {
        /// Half the extents, metres, each above 0.
        half: [f64; 3],
    },
    /// A ball of this radius.
    Ball {
        /// The radius, metres, above 0.
        radius: f64,
    },
    /// A cylinder standing on its own y axis.
    Cylinder {
        /// Half its height, metres, above 0.
        half_height: f64,
        /// Its radius, metres, above 0.
        radius: f64,
    },
}

impl Shape {
    /// Its volume, cubic metres: the sums of [`gamecraft_world::ShapeCollider`], in its
    /// order (the library's own), the one place a body's default mass comes from: the
    /// document's check of that mass takes it from there too, so they agree to the bit.
    pub fn volume_m3(&self) -> f64 {
        match *self {
            Shape::Cuboid { half } => gamecraft_world::ShapeCollider::Cuboid { half }.volume_m3(),
            Shape::Ball { radius } => gamecraft_world::ShapeCollider::Ball { radius }.volume_m3(),
            Shape::Cylinder {
                half_height,
                radius,
            } => gamecraft_world::ShapeCollider::Cylinder {
                half_height,
                radius,
            }
            .volume_m3(),
        }
    }

    /// The library's collider of this shape, at its own origin.
    fn collider(&self) -> ColliderBuilder {
        match *self {
            Shape::Cuboid { half: [hx, hy, hz] } => ColliderBuilder::cuboid(hx, hy, hz),
            Shape::Ball { radius } => ColliderBuilder::ball(radius),
            Shape::Cylinder {
                half_height,
                radius,
            } => ColliderBuilder::cylinder(half_height, radius),
        }
    }

    /// The sizes of the shape, each checked: finite, within its range and above 0.
    fn check(&self, id: EntityId) -> Result<(), SimError> {
        match *self {
            Shape::Cuboid { half } => check_half_extents(id, half).map(|_| ()),
            Shape::Ball { radius } => check_radius(id, radius).map(|_| ()),
            Shape::Cylinder {
                half_height,
                radius,
            } => {
                check_length(
                    id,
                    "half height",
                    half_height,
                    "half the cylinder's height in metres",
                )?;
                check_radius(id, radius).map(|_| ())
            }
        }
    }
}

/// What an entity has in the physics world: a fixed collider or a dynamic body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Never moves: a solid shape, a solid model's box, the terrain.
    Fixed,
    /// Falls, tumbles, lands and sleeps.
    Dynamic,
}

/// A dynamic body of the physics world as the simulation reads it back.
#[derive(Clone, Debug, PartialEq)]
pub struct Rigid {
    /// The entity.
    pub id: EntityId,
    /// Where its base is: the pose the simulation writes into the entity.
    pub pose: Pose,
    /// How fast it moves.
    pub velocity: Velocity,
    /// At rest, and not stepped until something touches it.
    pub sleeping: bool,
}

/// A rigid-body world: the library's sets behind entity ids.
pub struct Physics {
    world: PhysicsWorld,
    /// Every body, fixed and dynamic, by the entity it belongs to: id order when read.
    bodies: BTreeMap<EntityId, RigidBodyHandle>,
    /// Kinematic body, capsule and its dimensions by character id.
    characters: BTreeMap<EntityId, CharacterCollider>,
    /// Every ground, a fixed triangle mesh that is nobody's collider, by entity.
    grounds: BTreeMap<EntityId, ColliderHandle>,
    /// The terrain, one fixed collider that is nobody's: the ground under everything.
    terrain: Option<ColliderHandle>,
    /// How many of `bodies` are dynamic.
    dynamic: usize,
    /// For the tests of the simulation's fence around the terrain
    /// ([`Physics::refuse_next_terrain`]).
    #[cfg(test)]
    refuse_terrain: bool,
}

#[derive(Clone, Copy)]
struct CharacterCollider {
    body: RigidBodyHandle,
    collider: ColliderHandle,
    radius: f64,
    half_segment: f64,
}

impl Default for Physics {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for Physics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Physics")
            .field("bodies", &self.bodies.len())
            .field("dynamic", &self.dynamic)
            .field("grounds", &self.grounds.len())
            .field("terrain", &self.terrain.is_some())
            .finish()
    }
}

// The library's world is not `Clone` as a whole: its pipelines hold workspace that every step
// makes again, and its joint sets are not cloned here (this adapter has no joints). Everything
// the steps read is cloned field by field, so a copy steps exactly as its original.
impl Clone for Physics {
    fn clone(&self) -> Self {
        let from = &self.world;
        let mut world = PhysicsWorld::new();
        world.gravity = from.gravity;
        world.integration_parameters = from.integration_parameters;
        world.islands = from.islands.clone();
        world.broad_phase = from.broad_phase.clone();
        world.narrow_phase = from.narrow_phase.clone();
        world.bodies = from.bodies.clone();
        world.colliders = from.colliders.clone();
        world.multibody_joints = from.multibody_joints.clone();
        world.soft_bodies = from.soft_bodies.clone();
        world.ccd_solver = from.ccd_solver.clone();
        Self {
            world,
            bodies: self.bodies.clone(),
            characters: self.characters.clone(),
            grounds: self.grounds.clone(),
            terrain: self.terrain,
            dynamic: self.dynamic,
            #[cfg(test)]
            refuse_terrain: self.refuse_terrain,
        }
    }
}

impl Physics {
    /// An empty world: gravity [`GRAVITY_MPS2`] down Y, a tick of [`DT`] seconds in
    /// [`SUBSTEPS`] substeps, and the library's default solver settings, untouched.
    pub fn new() -> Self {
        let mut world = PhysicsWorld::new();
        world.gravity = Vector::new(0.0, -GRAVITY_MPS2, 0.0);
        world.integration_parameters.dt = DT;
        world.integration_parameters.num_solver_iterations = SUBSTEPS;
        Self {
            world,
            bodies: BTreeMap::new(),
            characters: BTreeMap::new(),
            grounds: BTreeMap::new(),
            terrain: None,
            dynamic: 0,
            #[cfg(test)]
            refuse_terrain: false,
        }
    }

    /// A fixed cuboid for entity `id`: `half_extents` in metres, centred on `pose`. It never
    /// moves, and dynamic bodies land on it and slide along it.
    pub fn add_fixed_cuboid(
        &mut self,
        id: EntityId,
        pose: Pose,
        half_extents: [f64; 3],
        material: Material,
    ) -> Result<(), SimError> {
        self.add_fixed(
            id,
            pose,
            Shape::Cuboid { half: half_extents },
            [0.0; 3],
            material,
        )
    }

    /// A fixed collider for entity `id`: `shape`, centred on `at` in the frame `pose` puts
    /// (the entity's base, its own axes), never moving.
    pub fn add_fixed(
        &mut self,
        id: EntityId,
        pose: Pose,
        shape: Shape,
        at: [f64; 3],
        material: Material,
    ) -> Result<(), SimError> {
        shape.check(id)?;
        self.add_shape(id, pose, shape, at, None, material)
    }

    /// Fixed cuboids for entity `id`, one per box, each where its pose puts it on the world
    /// axes (a model's collider boxes): together they never move. Nothing is inserted until
    /// every box checked out.
    pub fn add_fixed_cuboids(
        &mut self,
        id: EntityId,
        boxes: &[(Pose, [f64; 3])],
        material: Material,
    ) -> Result<(), SimError> {
        self.check_new(id)?;
        if boxes.is_empty() {
            return Err(SimError::BadInput(format!(
                "entity {id} has no collider boxes; a fixed collider needs at least one"
            )));
        }
        let material = check_material(id, material)?;
        let mut colliders = Vec::with_capacity(boxes.len());
        for (n, (pose, half)) in boxes.iter().enumerate() {
            let half = check_half_extents(id, *half).map_err(|e| at_box(n, e))?;
            let pose = check_pose(id, *pose).map_err(|e| at_box(n, e))?;
            let [hx, hy, hz] = half;
            let mut collider = ColliderBuilder::cuboid(hx, hy, hz)
                .translation(vector(pose.position))
                .friction(material.friction)
                .restitution(material.restitution)
                .build();
            collider.set_rotation(rotation(pose.rotation));
            colliders.push(collider);
        }
        // One fixed body at the origin of the world: each box is where its pose puts it.
        let handle = self.world.insert_body(fixed_body(rest()));
        for collider in colliders {
            self.world.insert_collider(collider, Some(handle));
        }
        self.bodies.insert(id, handle);
        Ok(())
    }

    /// A dynamic cuboid for entity `id`: `half_extents` in metres and a mass in kilograms,
    /// starting at `pose` with `velocity`. It falls, tumbles, lands and sleeps.
    ///
    /// The body is homogeneous: its mass properties are those of its shape at the one
    /// density that gives `mass_kg` (which the library meets to within an ulp).
    pub fn add_dynamic_cuboid(
        &mut self,
        id: EntityId,
        pose: Pose,
        half_extents: [f64; 3],
        mass_kg: f64,
        velocity: Velocity,
        material: Material,
    ) -> Result<(), SimError> {
        self.add_dynamic(
            id,
            pose,
            Shape::Cuboid { half: half_extents },
            [0.0; 3],
            Dynamic { mass_kg, velocity },
            material,
        )
    }

    /// A dynamic ball for entity `id`: a radius in metres and a mass in kilograms, starting
    /// at `pose` with `velocity`. It rolls.
    pub fn add_dynamic_ball(
        &mut self,
        id: EntityId,
        pose: Pose,
        radius: f64,
        mass_kg: f64,
        velocity: Velocity,
        material: Material,
    ) -> Result<(), SimError> {
        self.add_dynamic(
            id,
            pose,
            Shape::Ball { radius },
            [0.0; 3],
            Dynamic { mass_kg, velocity },
            material,
        )
    }

    /// A dynamic body for entity `id`: `shape`, centred on `at` in the frame `pose` puts (an
    /// entity's base and its own axes), of `dynamic.mass_kg` kilograms, starting at `pose`
    /// with `dynamic.velocity`. It falls, tumbles, lands and sleeps, and [`Physics::pose`]
    /// hands back the
    /// pose of that frame: the entity's.
    ///
    /// The body is homogeneous: its mass properties are those of its shape at the one
    /// density that gives `mass_kg` (which the library meets to within an ulp).
    pub fn add_dynamic(
        &mut self,
        id: EntityId,
        pose: Pose,
        shape: Shape,
        at: [f64; 3],
        dynamic: Dynamic,
        material: Material,
    ) -> Result<(), SimError> {
        shape.check(id)?;
        self.add_shape(
            id,
            pose,
            shape,
            at,
            Some((dynamic.mass_kg, dynamic.velocity)),
            material,
        )
    }

    /// A ground for entity `id`: a fixed triangle mesh that is nobody's collider. `vertices`
    /// are in metres; each of `triangles` names three of them by number. Dynamic bodies land
    /// on it. It is not a body, so it is not in the state [`Self::write_state`] writes.
    pub fn add_fixed_trimesh(
        &mut self,
        id: EntityId,
        vertices: &[[f64; 3]],
        triangles: &[[u32; 3]],
        material: Material,
    ) -> Result<(), SimError> {
        self.check_new(id)?;
        let material = check_material(id, material)?;
        if triangles.is_empty() {
            return Err(SimError::BadInput(format!(
                "the triangle mesh of entity {id} has no triangles; a ground needs at least one"
            )));
        }
        if triangles.len() > MAX_MESH_TRIANGLES {
            return Err(SimError::BadInput(format!(
                "the triangle mesh of entity {id} has {} triangles, and the most is {MAX_MESH_TRIANGLES}; give fewer or split the ground into cells",
                triangles.len()
            )));
        }
        if vertices.len() > MAX_MESH_VERTICES {
            return Err(SimError::BadInput(format!(
                "the triangle mesh of entity {id} has {} vertices, and the most is {MAX_MESH_VERTICES}; give fewer",
                vertices.len()
            )));
        }
        if vertices.is_empty() {
            return Err(SimError::BadInput(format!(
                "the triangle mesh of entity {id} has no vertices; a ground needs at least one triangle, so three"
            )));
        }
        for (n, vertex) in vertices.iter().enumerate() {
            for (component, value) in COMPONENTS.into_iter().zip(*vertex) {
                if !value.is_finite() {
                    return Err(SimError::BadInput(format!(
                        "vertex {n} of the triangle mesh of entity {id} is not a finite number ({component} is {value}); give metres"
                    )));
                }
            }
        }
        let last = vertices.len().saturating_sub(1);
        for (n, triangle) in triangles.iter().enumerate() {
            for vertex in triangle {
                // A u32 always fits a usize; the fallback is for a target where it would not.
                let index = usize::try_from(*vertex).unwrap_or(usize::MAX);
                if index > last {
                    return Err(SimError::BadInput(format!(
                        "triangle {n} of the triangle mesh of entity {id} names vertex {vertex}, which does not exist: the mesh has {} vertices, 0 to {last}",
                        vertices.len()
                    )));
                }
            }
        }
        let points: Vec<Vector> = vertices.iter().map(|v| vector(*v)).collect();
        let indices: Vec<[u32; 3]> = triangles.to_vec();
        let collider = ColliderBuilder::trimesh(points, indices)
            .map_err(|e| {
                SimError::BadInput(format!("the triangle mesh of entity {id} was refused: {e}"))
            })?
            .friction(material.friction)
            .restitution(material.restitution);
        let handle = self.world.insert_collider(collider, None);
        self.grounds.insert(id, handle);
        Ok(())
    }

    /// The terrain: one fixed collider with the very triangles of `field`, the engine's own
    /// ground (each cell is split along the diagonal from sample (col, row) to sample (col +
    /// 1, row + 1), as the renderer draws it and `HeightField::height_at` answers), standing
    /// where the field stands. It replaces the terrain the world had. Dynamic bodies land on
    /// the ground that is drawn and that a character's feet are on.
    ///
    /// Its contacts take the triangles' neighbours into account (the library's
    /// `FIX_INTERNAL_EDGES`), so a box sliding over the cells does not catch on their edges.
    pub fn set_terrain(&mut self, field: &HeightField) -> Result<(), SimError> {
        #[cfg(test)]
        if self.refuse_terrain {
            self.refuse_terrain = false;
            return Err(SimError::BadInput(
                "the terrain was refused, as a test of the simulation asked".to_string(),
            ));
        }
        let (rows, cols) = (field.rows(), field.cols());
        if rows < 2 || cols < 2 {
            return Err(SimError::BadInput(format!(
                "the terrain has {cols} samples along x and {rows} along z; a ground needs at \
                 least two on each side"
            )));
        }
        let most = gamecraft_world::limits::TERRAIN_MAX_SAMPLES_PER_SIDE;
        if rows > most || cols > most {
            return Err(SimError::BadInput(format!(
                "the terrain has {cols} samples along x and {rows} along z, and the most is \
                 {most} on a side; a ground cannot be built from it"
            )));
        }
        let cell = field.cell_m();
        let heights = field.heights();
        // The library keeps its samples column by column (a row along z, a column along x).
        let mut data = Vec::with_capacity(rows.saturating_mul(cols));
        for col in 0..cols {
            for row in 0..rows {
                let sample = heights.get(row.saturating_mul(cols).saturating_add(col));
                let Some(sample) = sample else {
                    return Err(SimError::BadInput(format!(
                        "the terrain's height field has no sample ({col}, {row}); a ground \
                         cannot be built from it"
                    )));
                };
                if !sample.is_finite() {
                    return Err(SimError::BadInput(format!(
                        "sample ({col}, {row}) of the terrain's height field is not a finite \
                         number ({sample}); a ground cannot be built from it"
                    )));
                }
                data.push(f64::from(*sample));
            }
        }
        let scale = Vector::new((cols - 1) as f64 * cell, 1.0, (rows - 1) as f64 * cell);
        let mut shape = LibraryHeightField::with_flags(
            Array2::new(rows, cols, data),
            scale,
            HeightFieldFlags::FIX_INTERNAL_EDGES,
        );
        for row in 0..rows - 1 {
            for col in 0..cols - 1 {
                shape.set_cell_status(row, col, HeightFieldCellStatus::ZIGZAG_SUBDIVISION);
            }
        }
        let [x0, z0] = field.min();
        let centre = Vector::new(x0 + scale.x * 0.5, 0.0, z0 + scale.z * 0.5);
        let collider = ColliderBuilder::new(SharedShape::new(shape))
            .translation(centre)
            .friction(TERRAIN_FRICTION)
            .restitution(0.0);
        self.remove_terrain();
        self.terrain = Some(self.world.insert_collider(collider, None));
        Ok(())
    }

    /// Takes the terrain out of the world.
    pub fn remove_terrain(&mut self) {
        if let Some(handle) = self.terrain.take() {
            self.world.remove_collider(handle);
        }
    }

    /// Whether the world has a terrain.
    pub fn has_terrain(&self) -> bool {
        self.terrain.is_some()
    }

    /// Takes the body of entity `id` out of the world, fixed or dynamic, with its colliders.
    /// Whether there was one.
    pub fn remove(&mut self, id: EntityId) -> bool {
        if let Some(handle) = self.bodies.remove(&id) {
            let was_dynamic = self
                .world
                .bodies
                .get(handle)
                .is_some_and(RigidBody::is_dynamic);
            self.world.remove_body(handle);
            if was_dynamic {
                self.dynamic = self.dynamic.saturating_sub(1);
            }
            return true;
        }
        if let Some(handle) = self.grounds.remove(&id) {
            self.world.remove_collider(handle);
            return true;
        }
        false
    }

    /// Takes every fixed collider out of the world, the terrain with them: what a world
    /// without a dynamic body keeps of its solids. The dynamic bodies and the grounds handed
    /// over by entity stay.
    pub fn remove_statics(&mut self) {
        let fixed: Vec<EntityId> = self.fixed_ids().collect();
        for id in fixed {
            self.remove(id);
        }
        self.remove_terrain();
    }

    /// Whether entity `id` may get one more body: the world is not full.
    pub fn has_room(&self) -> bool {
        self.bodies.len().saturating_add(self.grounds.len()) + usize::from(self.terrain.is_some())
            < MAX_BODIES
    }

    /// What entity `id` has in the world, `None` when it has nothing.
    pub fn kind(&self, id: EntityId) -> Option<Kind> {
        let handle = self.bodies.get(&id)?;
        let body = self.world.bodies.get(*handle)?;
        Some(if body.is_dynamic() {
            Kind::Dynamic
        } else {
            Kind::Fixed
        })
    }

    /// Whether entity `id` has a dynamic body (`None` when it has none at all).
    pub fn is_dynamic(&self, id: EntityId) -> Option<bool> {
        self.kind(id).map(|k| k == Kind::Dynamic)
    }

    /// Whether the world holds a dynamic body: something the step moves.
    pub fn has_dynamic(&self) -> bool {
        self.dynamic > 0
    }

    /// How many dynamic bodies the world holds.
    pub fn dynamic_count(&self) -> usize {
        self.dynamic
    }

    /// The entities with a dynamic body, in id order.
    pub fn dynamic_ids(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.bodies
            .iter()
            .filter(|(_, handle)| {
                self.world
                    .bodies
                    .get(**handle)
                    .is_some_and(RigidBody::is_dynamic)
            })
            .map(|(id, _)| *id)
    }

    /// The entities with a fixed collider, in id order.
    pub fn fixed_ids(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.bodies
            .iter()
            .filter(|(_, handle)| {
                self.world
                    .bodies
                    .get(**handle)
                    .is_some_and(|body| !body.is_dynamic())
            })
            .map(|(id, _)| *id)
    }

    /// Discard capsules for characters that left the simulation and all capsules when
    /// the world no longer has dynamic bodies.
    pub(crate) fn retain_characters(&mut self, keep: impl Fn(EntityId) -> bool) {
        let world = &mut self.world;
        self.characters.retain(|&id, capsule| {
            if keep(id) {
                true
            } else {
                world.remove_body(capsule.body);
                false
            }
        });
    }

    /// Keep a position-based kinematic capsule at the current character pose. Use the
    /// same posture height as the walker, shrinking the radius when the posture is low.
    pub(crate) fn place_character(
        &mut self,
        id: EntityId,
        feet: [f64; 3],
        radius: f64,
        height: f64,
    ) {
        let radius = radius.min(height * 0.5);
        let half_segment = height * 0.5 - radius;
        let [x, y, z] = feet;
        let translation = Vector::new(x, y + height * 0.5, z);
        if !translation.is_finite() || !radius.is_finite() || radius <= 0.0 {
            return;
        }
        if let Some(capsule) = self.characters.get_mut(&id) {
            if (capsule.radius, capsule.half_segment) != (radius, half_segment)
                && let Some(collider) = self.world.colliders.get_mut(capsule.collider)
            {
                collider.set_shape(SharedShape::capsule_y(half_segment, radius));
                capsule.radius = radius;
                capsule.half_segment = half_segment;
            }
            if let Some(body) = self.world.bodies.get_mut(capsule.body)
                && body.translation() != translation
            {
                body.set_translation(translation, true);
            }
            return;
        }
        if self.characters.len() >= MAX_BODIES {
            return;
        }
        let body = RigidBodyBuilder::kinematic_position_based()
            .translation(translation)
            .build();
        let collider = ColliderBuilder::capsule_y(half_segment, radius)
            .collision_groups(
                InteractionGroups::all()
                    .with_memberships(CHARACTER_GROUP)
                    .with_filter(PUSHABLE_GROUP),
            )
            .friction(0.0)
            .build();
        let (body, collider) = self.world.insert(body, collider);
        self.characters.insert(
            id,
            CharacterCollider {
                body,
                collider,
                radius,
                half_segment,
            },
        );
    }

    /// A blocked character drives a body toward walking speed with a capped impulse.
    pub(crate) fn push_from_character(&mut self, id: EntityId, wanted: [f64; 2]) {
        let Ok(handle) = self.dynamic_handle(id) else {
            return;
        };
        let pushable = self
            .world
            .bodies
            .get(handle)
            .and_then(|body| body.colliders().first())
            .and_then(|&collider| self.world.colliders.get(collider))
            .is_some_and(|collider| collider.collision_groups().memberships == PUSHABLE_GROUP);
        if !pushable {
            return;
        }
        let Some(body) = self.world.bodies.get_mut(handle) else {
            return;
        };
        let [x, z] = wanted;
        let speed = (x * x + z * z).sqrt();
        let mass = body.mass();
        if speed <= 0.0 || !speed.is_finite() {
            return;
        }
        let direction = Vector::new(x / speed, 0.0, z / speed);
        let missing = speed - body.linvel().dot(direction);
        let impulse = (mass * missing).clamp(0.0, CHARACTER_PUSH_FORCE_N * DT);
        if impulse > 0.0 {
            body.apply_impulse(direction * impulse, true);
        }
    }

    /// Advances the world by one tick: [`DT`] seconds in [`SUBSTEPS`] substeps.
    pub fn step(&mut self) {
        self.world.step();
    }

    /// The dynamic body of entity `id`: its pose (the entity's), its velocity and whether it
    /// sleeps.
    pub fn rigid(&self, id: EntityId) -> Result<Rigid, SimError> {
        let body = self.body(id)?;
        if !body.is_dynamic() {
            return Err(not_dynamic(id));
        }
        Ok(Rigid {
            id,
            pose: pose_of(body),
            velocity: velocity_of(body),
            sleeping: body.is_sleeping(),
        })
    }

    /// Where entity `id`'s body is and how it is turned.
    pub fn pose(&self, id: EntityId) -> Result<Pose, SimError> {
        Ok(pose_of(self.body(id)?))
    }

    /// How fast entity `id`'s body moves.
    pub fn velocity(&self, id: EntityId) -> Result<Velocity, SimError> {
        Ok(velocity_of(self.body(id)?))
    }

    /// Whether entity `id`'s body sleeps: at rest, and not stepped until something touches it.
    pub fn is_sleeping(&self, id: EntityId) -> Result<bool, SimError> {
        Ok(self.body(id)?.is_sleeping())
    }

    /// Gives the dynamic body of entity `id` another velocity, waking it. A speed beyond what
    /// a body is given is refused before anything changes.
    pub fn set_velocity(&mut self, id: EntityId, velocity: Velocity) -> Result<(), SimError> {
        let velocity = check_velocity(id, velocity)?;
        let handle = self.dynamic_handle(id)?;
        let Some(body) = self.world.bodies.get_mut(handle) else {
            return Err(SimError::NoBody(id));
        };
        body.set_linvel(vector(velocity.linear), true);
        body.set_angvel(vector(velocity.angular), true);
        Ok(())
    }

    /// Gives the dynamic body of entity `id` an impulse now: what it would make of it is
    /// worked out first, and an impulse that would make the body faster or turn it quicker
    /// than a body is given is refused before anything changes.
    pub fn apply_impulse(&mut self, id: EntityId, impulse: Impulse) -> Result<(), SimError> {
        let linear = within(
            id,
            "impulse",
            "newton-seconds",
            impulse.linear,
            MAX_IMPULSE_NS,
            "give a smaller impulse",
        )?;
        let torque = within(
            id,
            "torque impulse",
            "newton-metres-seconds",
            impulse.torque,
            MAX_TORQUE_IMPULSE_NMS,
            "give a smaller torque impulse",
        )?;
        let at = impulse
            .at
            .map(|at| {
                within(
                    id,
                    "the point the impulse is given at",
                    "m",
                    at,
                    MAX_COORDINATE_M,
                    "give a point within the world",
                )
            })
            .transpose()?;
        if linear == [0.0; 3] && torque == [0.0; 3] {
            return Err(SimError::BadInput(format!(
                "the impulse of entity {id} is 0 on every axis, so it does nothing; give an \
                 impulse or a torque impulse that is not 0"
            )));
        }
        let handle = self.dynamic_handle(id)?;
        let Some(body) = self.world.bodies.get(handle) else {
            return Err(SimError::NoBody(id));
        };
        // What the library will add to the velocity, by its own sums.
        let mprops = body.mass_properties();
        let mut after = velocity_of(body);
        let push = vector(linear) * mprops.effective_inv_mass;
        after.linear = [
            after.linear[0] + push.x,
            after.linear[1] + push.y,
            after.linear[2] + push.z,
        ];
        let mut turn = torque;
        if let Some(at) = at {
            let arm = sub(
                at,
                [mprops.world_com.x, mprops.world_com.y, mprops.world_com.z],
            );
            let extra = cross(arm, linear);
            turn = add(turn, extra);
        }
        let spin = mprops.effective_world_inv_inertia * vector(turn);
        after.angular = [
            after.angular[0] + spin.x,
            after.angular[1] + spin.y,
            after.angular[2] + spin.z,
        ];
        check_velocity(id, after)?;
        let Some(body) = self.world.bodies.get_mut(handle) else {
            return Err(SimError::NoBody(id));
        };
        match at {
            Some(at) => {
                body.apply_impulse_at_point(vector(linear), vector(at), true);
                body.apply_torque_impulse(vector(torque), true);
            }
            None => {
                body.apply_impulse(vector(linear), true);
                body.apply_torque_impulse(vector(torque), true);
            }
        }
        Ok(())
    }

    /// Puts the dynamic body of entity `id` at `pose` at once, waking it; its velocity stays.
    pub fn teleport(&mut self, id: EntityId, pose: Pose) -> Result<(), SimError> {
        let pose = check_pose(id, pose)?;
        let handle = self.dynamic_handle(id)?;
        let Some(body) = self.world.bodies.get_mut(handle) else {
            return Err(SimError::NoBody(id));
        };
        body.set_translation(vector(pose.position), true);
        body.set_rotation(rotation(pose.rotation), true);
        Ok(())
    }

    /// Where a ray from `origin` along `direction` (of any length) first meets the terrain,
    /// and how far that is in metres, within `max_m`; `None` without a terrain, for a miss, or
    /// for bad input (a number that is not finite, a direction of 0, `max_m` not above 0).
    /// The library's own test against the triangles of the terrain: what a body lands on.
    pub fn ray_against_terrain(
        &self,
        origin: [f64; 3],
        direction: [f64; 3],
        max_m: f64,
    ) -> Option<f64> {
        let handle = self.terrain?;
        if !origin.iter().chain(&direction).all(|v| v.is_finite()) || !max_m.is_finite() {
            return None;
        }
        let length = (direction[0] * direction[0]
            + direction[1] * direction[1]
            + direction[2] * direction[2])
            .sqrt();
        if !(length.is_finite() && length > 0.0 && max_m > 0.0) {
            return None;
        }
        let unit = [
            direction[0] / length,
            direction[1] / length,
            direction[2] / length,
        ];
        let collider = self.world.colliders.get(handle)?;
        let shape = collider.shape().as_heightfield()?;
        shape.cast_ray(
            collider.position(),
            &Ray::new(vector(origin), vector(unit)),
            max_m,
            true,
        )
    }

    /// For the tests of the simulation's fence around the terrain: the next
    /// [`Self::set_terrain`] is refused, as a field the terrain's own rules never let through
    /// would be (every refusal of a valid document's ground is caught before this adapter).
    #[cfg(test)]
    pub(crate) fn refuse_next_terrain(&mut self) {
        self.refuse_terrain = true;
    }

    /// Puts the dynamic body of entity `id` where the world cannot follow (`position`),
    /// straight into the library's state, as a solver gone wrong would: for the tests of the
    /// simulation's fence around the poses it writes.
    #[cfg(test)]
    pub(crate) fn break_pose(&mut self, id: EntityId, position: [f64; 3]) {
        let Some(handle) = self.bodies.get(&id).copied() else {
            return;
        };
        if let Some(body) = self.world.bodies.get_mut(handle) {
            body.set_translation(vector(position), false);
        }
    }

    /// Feeds the state of every dynamic body to `hasher`, in id order: its id, position,
    /// rotation, linear velocity, angular velocity and sleeping flag. Fixed bodies and grounds
    /// are left out: they are document data. A world without dynamic bodies feeds nothing.
    pub fn write_state(&self, hasher: &mut StateHasher) {
        for (id, handle) in &self.bodies {
            // The map is kept in step with the library's set, so a stale handle cannot happen.
            let Some(body) = self.world.bodies.get(*handle) else {
                continue;
            };
            if !body.is_dynamic() {
                continue;
            }
            hasher.write_u64(id.0);
            let pose = pose_of(body);
            for v in pose.position.into_iter().chain(pose.rotation) {
                hasher.write_f64(v);
            }
            let velocity = velocity_of(body);
            for v in velocity.linear.into_iter().chain(velocity.angular) {
                hasher.write_f64(v);
            }
            hasher.write_bool(body.is_sleeping());
        }
    }

    /// Checks everything about a new body, then inserts `collider` at `at` on a body for
    /// `id` at `pose`: a fixed one, or with `dynamic` a dynamic one of that mass, starting
    /// with that velocity. Nothing is inserted until everything checked out.
    fn add_shape(
        &mut self,
        id: EntityId,
        pose: Pose,
        shape: Shape,
        at: [f64; 3],
        dynamic: Option<(f64, Velocity)>,
        material: Material,
    ) -> Result<(), SimError> {
        self.check_new(id)?;
        let pose = check_pose(id, pose)?;
        let at = within(
            id,
            "the collider's position in the body's frame",
            "m",
            at,
            MAX_COORDINATE_M,
            "give a smaller offset",
        )?;
        let material = check_material(id, material)?;
        let mut collider = shape
            .collider()
            .translation(vector(at))
            .friction(material.friction)
            .restitution(material.restitution);
        let body = match dynamic {
            None => fixed_body(pose),
            Some((mass_kg, velocity)) => {
                let mass_kg = check_mass(id, mass_kg)?;
                let velocity = check_velocity(id, velocity)?;
                let density = mass_kg / shape.volume_m3();
                if !density.is_finite() {
                    return Err(SimError::BadInput(format!(
                        "the mass of entity {id} over the volume of its shape is not a finite density ({mass_kg} kg over {} m3); give a mass the shape can carry",
                        shape.volume_m3()
                    )));
                }
                let group = if mass_kg <= CHARACTER_PUSH_MASS_KG {
                    PUSHABLE_GROUP
                } else {
                    HEAVY_GROUP
                };
                collider = collider
                    .density(density)
                    .collision_groups(InteractionGroups::all().with_memberships(group));
                dynamic_body(pose, velocity)
            }
        };
        let (handle, _) = self.world.insert(body, collider);
        self.bodies.insert(id, handle);
        if dynamic.is_some() {
            self.dynamic += 1;
        }
        Ok(())
    }

    /// Whether entity `id` may get a body: it has none, and the world is not full.
    fn check_new(&self, id: EntityId) -> Result<(), SimError> {
        if self.bodies.contains_key(&id) || self.grounds.contains_key(&id) {
            return Err(SimError::BadInput(format!(
                "entity {id} already has a body in the physics world; give another entity"
            )));
        }
        if !self.has_room() {
            return Err(too_full(id));
        }
        Ok(())
    }

    /// The body of entity `id`.
    fn body(&self, id: EntityId) -> Result<&RigidBody, SimError> {
        let handle = self.bodies.get(&id).ok_or(SimError::NoBody(id))?;
        self.world.bodies.get(*handle).ok_or(SimError::NoBody(id))
    }

    /// The handle of entity `id`'s dynamic body; a fixed collider is not one an impulse, a
    /// velocity or a teleport is for.
    fn dynamic_handle(&self, id: EntityId) -> Result<RigidBodyHandle, SimError> {
        let handle = self.bodies.get(&id).copied().ok_or(SimError::NoBody(id))?;
        match self.kind(id) {
            Some(Kind::Dynamic) => Ok(handle),
            Some(Kind::Fixed) => Err(not_dynamic(id)),
            None => Err(SimError::NoBody(id)),
        }
    }
}

/// The pose of a body, in the engine's terms.
fn pose_of(body: &RigidBody) -> Pose {
    let position = body.translation();
    let rotation = body.rotation();
    Pose {
        position: [position.x, position.y, position.z],
        rotation: [rotation.x, rotation.y, rotation.z, rotation.w],
    }
}

/// The velocity of a body, in the engine's terms.
fn velocity_of(body: &RigidBody) -> Velocity {
    let linear = body.linvel();
    let angular = body.angvel();
    Velocity {
        linear: [linear.x, linear.y, linear.z],
        angular: [angular.x, angular.y, angular.z],
    }
}

/// The sentence for a world too full for entity `id` to get a body: the simulation says it
/// once for a fixed collider left out, and keeps the rest for a world with fewer colliders.
pub(crate) fn too_full(id: EntityId) -> SimError {
    SimError::BadInput(format!(
        "the physics world already holds {MAX_BODIES} bodies, the most it holds, so entity {id} cannot get one; give fewer bodies"
    ))
}

/// The sentence for what only a dynamic body takes.
fn not_dynamic(id: EntityId) -> SimError {
    SimError::BadInput(format!(
        "entity {id} has a fixed collider in the physics world, not a rigid body; a velocity, \
         an impulse or a teleport is for an entity with a `body` component"
    ))
}

/// `e`, saying it is about box `n` of the entity.
fn at_box(n: usize, e: SimError) -> SimError {
    match e {
        SimError::BadInput(why) => SimError::BadInput(format!("collider box {n}: {why}")),
        other => other,
    }
}

/// The pose of `pose` when a body may start there: every number finite, the position within
/// the world's coordinate limit, the rotation a unit quaternion.
fn check_pose(id: EntityId, pose: Pose) -> Result<Pose, SimError> {
    let position = within(
        id,
        "position",
        "m",
        pose.position,
        MAX_COORDINATE_M,
        "move the body closer to the origin",
    )?;
    let rotation = finite(
        id,
        "rotation",
        "the four numbers (x, y, z, w) of a unit quaternion",
        pose.rotation,
    )?;
    let norm_squared: f64 = rotation.into_iter().map(|v| v * v).sum();
    if (norm_squared - 1.0).abs() > MAX_ROTATION_NORM_ERROR {
        return Err(SimError::BadInput(format!(
            "the rotation of entity {id} is not a unit quaternion (the squared length of its (x, y, z, w) is {norm_squared}); give (x, y, z, w) of length 1, such as (0, 0, 0, 1) for no rotation"
        )));
    }
    Ok(Pose { position, rotation })
}

/// The half extents of a box: each greater than 0 m and no larger than the world.
fn check_half_extents(id: EntityId, half_extents: [f64; 3]) -> Result<[f64; 3], SimError> {
    let half_extents = positive(
        id,
        "half extents",
        "m",
        half_extents,
        "give the half of the box's size along each axis",
    )?;
    within(
        id,
        "half extents",
        "m",
        half_extents,
        MAX_COORDINATE_M,
        "give a smaller box",
    )
}

/// The radius of a ball: a finite number of metres, greater than 0 and no larger than the
/// world.
fn check_radius(id: EntityId, radius: f64) -> Result<f64, SimError> {
    check_length(id, "radius", radius, "the ball's radius in metres")
}

/// One length of a shape (`field`): a finite number of metres, greater than 0 and no larger
/// than the world; `give` completes the sentence of one that is not.
fn check_length(id: EntityId, field: &str, value: f64, give: &str) -> Result<f64, SimError> {
    if !value.is_finite() {
        return Err(not_finite(id, field, value, give));
    }
    if value <= 0.0 {
        return Err(SimError::BadInput(format!(
            "the {field} of entity {id} is {value} m, and it must be greater than 0; give {give}"
        )));
    }
    if value > MAX_COORDINATE_M {
        return Err(SimError::BadInput(format!(
            "the {field} of entity {id} is {value} m, and nothing in a world is larger than {MAX_COORDINATE_M} m; give a smaller one"
        )));
    }
    Ok(value)
}

/// The mass of a body: a finite number of kilograms within the range a body has.
fn check_mass(id: EntityId, mass_kg: f64) -> Result<f64, SimError> {
    if !mass_kg.is_finite() {
        return Err(not_finite(
            id,
            "mass",
            mass_kg,
            "the body's mass in kilograms",
        ));
    }
    if !(BODY_MASS_MIN_KG..=BODY_MASS_MAX_KG).contains(&mass_kg) {
        return Err(SimError::BadInput(format!(
            "the mass of entity {id} is {mass_kg} kg, and a body has from {BODY_MASS_MIN_KG} to {BODY_MASS_MAX_KG} kg; give the body's mass in kilograms within that range"
        )));
    }
    Ok(mass_kg)
}

/// The velocity a body may be given: every number finite, and neither speed above what the
/// library would clamp.
fn check_velocity(id: EntityId, velocity: Velocity) -> Result<Velocity, SimError> {
    let linear = finite(id, "linear velocity", "metres per second", velocity.linear)?;
    let angular = finite(
        id,
        "angular velocity",
        "radians per second",
        velocity.angular,
    )?;
    let [lx, ly, lz] = linear;
    let speed = (lx * lx + ly * ly + lz * lz).sqrt();
    if speed > MAX_SPEED_MPS {
        return Err(SimError::BadInput(format!(
            "the linear velocity of entity {id} is {speed} m/s, and nothing goes faster than {MAX_SPEED_MPS} m/s; give at most {MAX_SPEED_MPS} m/s"
        )));
    }
    let [ax, ay, az] = angular;
    let spin = (ax * ax + ay * ay + az * az).sqrt();
    if spin > MAX_ANGULAR_SPEED_RADPS {
        return Err(SimError::BadInput(format!(
            "the angular velocity of entity {id} is {spin} rad/s, and nothing turns faster than {MAX_ANGULAR_SPEED_RADPS} rad/s (a quarter turn in one tick); give at most that"
        )));
    }
    Ok(Velocity { linear, angular })
}

/// The surface of a collider: friction 0 or more, restitution from 0 to 1.
fn check_material(id: EntityId, material: Material) -> Result<Material, SimError> {
    let Material {
        friction,
        restitution,
    } = material;
    if !friction.is_finite() {
        return Err(not_finite(
            id,
            "friction",
            friction,
            "0 (no grip) or a positive number such as 0.5",
        ));
    }
    if friction < 0.0 {
        return Err(SimError::BadInput(format!(
            "the friction of entity {id} is {friction}, and it is 0 (no grip) or more; give 0 or a positive number such as 0.5"
        )));
    }
    if !restitution.is_finite() {
        return Err(not_finite(
            id,
            "restitution",
            restitution,
            "a number from 0 (no bounce) to 1 (bounces back to where it fell from)",
        ));
    }
    if !(0.0..=1.0).contains(&restitution) {
        return Err(SimError::BadInput(format!(
            "the restitution of entity {id} is {restitution}, and it is from 0 (no bounce) to 1 (bounces back to where it fell from); give a number in that range"
        )));
    }
    Ok(Material {
        friction,
        restitution,
    })
}

/// The sentence for a `value` of `field` that is not a finite number.
fn not_finite(id: EntityId, field: &str, value: f64, give: &str) -> SimError {
    SimError::BadInput(format!(
        "the {field} of entity {id} is not a finite number ({value}); give {give}"
    ))
}

/// `values` when they are all finite; else the sentence that names the component that is not.
fn finite<const N: usize>(
    id: EntityId,
    field: &str,
    unit: &str,
    values: [f64; N],
) -> Result<[f64; N], SimError> {
    for (component, value) in COMPONENTS.into_iter().zip(values) {
        if !value.is_finite() {
            return Err(SimError::BadInput(format!(
                "the {field} of entity {id}: {component} is not a finite number ({value}); give {unit}"
            )));
        }
    }
    Ok(values)
}

/// `values` when they are all finite and greater than 0; `give` completes the sentence of
/// one that is not.
fn positive<const N: usize>(
    id: EntityId,
    field: &str,
    unit: &str,
    values: [f64; N],
    give: &str,
) -> Result<[f64; N], SimError> {
    let values = finite(id, field, unit, values)?;
    for (component, value) in COMPONENTS.into_iter().zip(values) {
        if value <= 0.0 {
            return Err(SimError::BadInput(format!(
                "the {field} of entity {id}: {component} is {value} {unit}, and each must be greater than 0; {give}"
            )));
        }
    }
    Ok(values)
}

/// `values` when they are all finite and at most `limit` from 0; `beyond` completes the
/// sentence of one that is not.
fn within<const N: usize>(
    id: EntityId,
    field: &str,
    unit: &str,
    values: [f64; N],
    limit: f64,
    beyond: &str,
) -> Result<[f64; N], SimError> {
    let values = finite(id, field, unit, values)?;
    for (component, value) in COMPONENTS.into_iter().zip(values) {
        if value.abs() > limit {
            return Err(SimError::BadInput(format!(
                "the {field} of entity {id}: {component} is {value} {unit}, and the most is {limit} {unit}; {beyond}"
            )));
        }
    }
    Ok(values)
}

/// An array as the library's vector.
fn vector(v: [f64; 3]) -> Vector {
    let [x, y, z] = v;
    Vector::new(x, y, z)
}

/// A unit quaternion `(x, y, z, w)` as the library's rotation.
fn rotation(q: [f64; 4]) -> Rotation {
    let [x, y, z, w] = q;
    Rotation::from_xyzw(x, y, z, w)
}

/// `a + b`, component by component.
fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// `a - b`, component by component.
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// `a x b`.
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The pose of nothing moved: at the origin, unturned.
fn rest() -> Pose {
    Pose {
        position: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
    }
}

/// A fixed body at `pose`.
fn fixed_body(pose: Pose) -> RigidBody {
    let mut body = RigidBodyBuilder::fixed()
        .translation(vector(pose.position))
        .build();
    body.set_rotation(rotation(pose.rotation), false);
    body
}

/// A dynamic body at `pose`, moving with `velocity`.
fn dynamic_body(pose: Pose, velocity: Velocity) -> RigidBody {
    let mut body = RigidBodyBuilder::dynamic()
        .translation(vector(pose.position))
        .linvel(vector(velocity.linear))
        .angvel(vector(velocity.angular))
        .build();
    body.set_rotation(rotation(pose.rotation), false);
    body
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DT, GRAVITY_MPS2, SimError};
    use gamecraft_math::StateHasher;

    /// The floor of the tests, and the box that falls onto it.
    const FLOOR: EntityId = EntityId(1);
    const BOX: EntityId = EntityId(2);

    /// The floor is 100 m by 100 m, half a metre thick, its top at y = 0.
    const FLOOR_HALF: [f64; 3] = [50.0, 0.5, 50.0];

    fn material() -> Material {
        Material {
            friction: 0.8,
            restitution: 0.0,
        }
    }

    fn upright(position: [f64; 3]) -> Pose {
        Pose {
            position,
            rotation: [0.0, 0.0, 0.0, 1.0],
        }
    }

    /// A floor and, as `BOX`, a cube of half a metre at rest whose bottom is `bottom_m` above
    /// the floor.
    fn floor_and_cube(bottom_m: f64) -> Physics {
        let mut physics = Physics::new();
        physics
            .add_fixed_cuboid(FLOOR, upright([0.0, -0.5, 0.0]), FLOOR_HALF, material())
            .expect("the floor");
        physics
            .add_dynamic_cuboid(
                BOX,
                upright([0.0, bottom_m + 0.5, 0.0]),
                [0.5; 3],
                1.0,
                Velocity::ZERO,
                material(),
            )
            .expect("the box");
        physics
    }

    /// The state hash of a world.
    fn hash(physics: &Physics) -> u64 {
        let mut hasher = StateHasher::new();
        physics.write_state(&mut hasher);
        hasher.finish()
    }

    #[test]
    fn a_falling_box_follows_half_g_t_squared_until_it_lands() {
        const TICKS: u64 = 30;
        let mut physics = floor_and_cube(9.5);
        for _ in 0..TICKS {
            physics.step();
        }
        let t = DT * TICKS as f64;
        let closed_form = 0.5 * GRAVITY_MPS2 * t * t;
        let y = physics.pose(BOX).expect("the box").position[1];
        let fallen = 10.0 - y;
        // The library integrates in substeps of DT / SUBSTEPS with the velocity first
        // (semi-implicit Euler), which leads the closed form by less than one substep of
        // travel.
        let lead = GRAVITY_MPS2 * t * (DT / SUBSTEPS as f64);
        assert!(
            (fallen - closed_form).abs() <= lead,
            "after {t} s the box fell {fallen} m; the closed form says {closed_form} m, and \
             the integrator may lead it by at most {lead} m"
        );
        assert!(y > 8.0, "the box landed early: y = {y}");
        let speed = physics.velocity(BOX).expect("the box").linear[1].abs();
        let full_speed = GRAVITY_MPS2 * t;
        assert!(
            (speed - full_speed).abs() <= GRAVITY_MPS2 * (DT / SUBSTEPS as f64),
            "after {t} s the box falls at {speed} m/s; the closed form says {full_speed} m/s"
        );
    }

    #[test]
    fn a_box_dropped_on_the_floor_comes_to_rest_and_sleeps() {
        // Stated: within five seconds (300 ticks), with the library's own sleep settings.
        const WITHIN_TICKS: u64 = 300;
        // Falling 2 m takes 0.64 s: the box cannot be asleep before tick 38.
        const EARLIEST_TICK: u64 = 38;
        let mut physics = floor_and_cube(2.0);
        let mut slept_at_tick = None;
        for tick in 1..=WITHIN_TICKS {
            physics.step();
            if physics.is_sleeping(BOX).expect("the box") {
                slept_at_tick = Some(tick);
                break;
            }
        }
        let slept_at_tick = slept_at_tick.unwrap_or_else(|| {
            panic!(
                "the box was still awake after {WITHIN_TICKS} ticks: {:?}",
                physics.velocity(BOX)
            )
        });
        assert!(
            slept_at_tick >= EARLIEST_TICK,
            "asleep at tick {slept_at_tick}"
        );
        // At rest on the floor: its centre is half a metre up, within a centimetre.
        let y = physics.pose(BOX).expect("the box").position[1];
        assert!(
            (y - 0.5).abs() <= 0.01,
            "the box sleeps at y = {y}, not on the floor (0.5)"
        );
        // And it stays there, bit for bit, while nothing touches it.
        let before = hash(&physics);
        for _ in 0..60 {
            physics.step();
        }
        assert_eq!(hash(&physics), before, "a sleeping box moved");
    }

    #[test]
    fn a_number_that_is_not_finite_is_an_error_not_a_panic() {
        let mut physics = Physics::new();
        let at_rest = Velocity::ZERO;
        let mut refused = 0;
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut says = |result: Result<(), SimError>, field: &str| match result {
                Err(e) if e.to_string().contains(field) => refused += 1,
                Err(e) => panic!("the error does not name `{field}`: {e}"),
                Ok(()) => panic!("`{field}` = {bad} was accepted"),
            };
            let above = upright([0.0, 5.0, 0.0]);
            says(
                physics.add_dynamic_cuboid(
                    BOX,
                    Pose {
                        position: [0.0, bad, 0.0],
                        ..above
                    },
                    [0.5; 3],
                    1.0,
                    at_rest,
                    material(),
                ),
                "position",
            );
            says(
                physics.add_dynamic_cuboid(
                    BOX,
                    Pose {
                        rotation: [0.0, bad, 0.0, 1.0],
                        ..above
                    },
                    [0.5; 3],
                    1.0,
                    at_rest,
                    material(),
                ),
                "rotation",
            );
            says(
                physics.add_dynamic_cuboid(BOX, above, [0.5, bad, 0.5], 1.0, at_rest, material()),
                "half extents",
            );
            says(
                physics.add_dynamic_cuboid(BOX, above, [0.5; 3], bad, at_rest, material()),
                "mass",
            );
            says(
                physics.add_dynamic_cuboid(
                    BOX,
                    above,
                    [0.5; 3],
                    1.0,
                    Velocity {
                        linear: [0.0, bad, 0.0],
                        angular: [0.0; 3],
                    },
                    material(),
                ),
                "linear velocity",
            );
            says(
                physics.add_dynamic_cuboid(
                    BOX,
                    above,
                    [0.5; 3],
                    1.0,
                    Velocity {
                        linear: [0.0; 3],
                        angular: [bad, 0.0, 0.0],
                    },
                    material(),
                ),
                "angular velocity",
            );
            says(
                physics.add_dynamic_cuboid(
                    BOX,
                    above,
                    [0.5; 3],
                    1.0,
                    at_rest,
                    Material {
                        friction: bad,
                        restitution: 0.0,
                    },
                ),
                "friction",
            );
            says(
                physics.add_dynamic_cuboid(
                    BOX,
                    above,
                    [0.5; 3],
                    1.0,
                    at_rest,
                    Material {
                        friction: 0.5,
                        restitution: bad,
                    },
                ),
                "restitution",
            );
            says(
                physics.add_fixed_cuboid(
                    BOX,
                    Pose {
                        position: [0.0, 0.0, bad],
                        ..above
                    },
                    [1.0; 3],
                    material(),
                ),
                "position",
            );
            says(
                physics.add_dynamic_ball(BOX, above, bad, 1.0, at_rest, material()),
                "radius",
            );
            says(
                physics.add_fixed_trimesh(
                    BOX,
                    &[[0.0, 0.0, 0.0], [1.0, bad, 0.0], [0.0, 0.0, 1.0]],
                    &[[0, 1, 2]],
                    material(),
                ),
                "vertex 1",
            );
        }
        // Nothing of it entered: the world hashes as an empty one, and `BOX` has no body.
        assert_eq!(refused, 33, "every call above refuses once");
        assert_eq!(hash(&physics), StateHasher::new().finish());
        assert_eq!(physics.pose(BOX), Err(SimError::NoBody(BOX)));
    }

    #[test]
    fn what_the_library_must_not_see_is_refused_with_a_sentence() {
        let mut physics = floor_and_cube(5.0);
        let floor_pose = physics.pose(FLOOR).expect("the floor");
        let sentence = |result: Result<(), SimError>| match result {
            Err(e) => e.to_string(),
            Ok(()) => panic!("it was accepted"),
        };
        // An entity that already has a body.
        let e = sentence(physics.add_fixed_cuboid(BOX, upright([0.0; 3]), [1.0; 3], material()));
        assert!(e.contains("already"), "{e}");
        // An entity without one.
        let nobody = EntityId(99);
        assert_eq!(physics.pose(nobody), Err(SimError::NoBody(nobody)));
        assert_eq!(physics.velocity(nobody), Err(SimError::NoBody(nobody)));
        assert_eq!(physics.is_sleeping(nobody), Err(SimError::NoBody(nobody)));
        assert!(
            SimError::NoBody(nobody)
                .to_string()
                .contains("entity 99 has no"),
            "{}",
            SimError::NoBody(nobody)
        );
        // Rotations that are not unit quaternions.
        for rotation in [
            [0.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 2.0],
            [1.0, 1.0, 0.0, 0.0],
        ] {
            let e = sentence(physics.add_dynamic_ball(
                EntityId(3),
                Pose {
                    rotation,
                    ..upright([0.0, 5.0, 0.0])
                },
                0.5,
                1.0,
                Velocity::ZERO,
                material(),
            ));
            assert!(e.contains("rotation"), "{e}");
        }
        let other = EntityId(3);
        let above = upright([0.0, 5.0, 0.0]);
        for half in [[0.0, 0.5, 0.5], [-1.0, 0.5, 0.5], [f64::MAX, 0.5, 0.5]] {
            let e = sentence(physics.add_dynamic_cuboid(
                other,
                above,
                half,
                1.0,
                Velocity::ZERO,
                material(),
            ));
            assert!(e.contains("half extents"), "{e}");
        }
        for radius in [0.0, -1.0, 2.0e6] {
            let e = sentence(physics.add_dynamic_ball(
                other,
                above,
                radius,
                1.0,
                Velocity::ZERO,
                material(),
            ));
            assert!(e.contains("radius"), "{e}");
        }
        for mass in [0.0, -2.0] {
            let e = sentence(physics.add_dynamic_cuboid(
                other,
                above,
                [0.5; 3],
                mass,
                Velocity::ZERO,
                material(),
            ));
            assert!(e.contains("mass"), "{e}");
        }
        for velocity in [
            Velocity {
                linear: [MAX_SPEED_MPS, 0.0, MAX_SPEED_MPS],
                angular: [0.0; 3],
            },
            Velocity {
                linear: [0.0; 3],
                angular: [0.0, MAX_ANGULAR_SPEED_RADPS * 1.01, 0.0],
            },
            Velocity {
                linear: [0.0, -1.0e9, 0.0],
                angular: [0.0; 3],
            },
        ] {
            let e = sentence(physics.add_dynamic_cuboid(
                other,
                above,
                [0.5; 3],
                1.0,
                velocity,
                material(),
            ));
            assert!(
                e.contains("linear velocity") || e.contains("angular velocity"),
                "{e}"
            );
        }
        let e = sentence(physics.add_dynamic_cuboid(
            other,
            above,
            [0.5; 3],
            1.0,
            Velocity::ZERO,
            Material {
                friction: -0.1,
                restitution: 0.0,
            },
        ));
        assert!(e.contains("friction"), "{e}");
        let e = sentence(physics.add_dynamic_cuboid(
            other,
            above,
            [0.5; 3],
            1.0,
            Velocity::ZERO,
            Material {
                friction: 0.5,
                restitution: 1.5,
            },
        ));
        assert!(e.contains("restitution"), "{e}");
        // A position beyond the world's coordinate limit.
        let e = sentence(physics.add_dynamic_cuboid(
            other,
            upright([gamecraft_world::limits::MAX_COORDINATE_M * 2.0, 0.0, 0.0]),
            [0.5; 3],
            1.0,
            Velocity::ZERO,
            material(),
        ));
        assert!(e.contains("position"), "{e}");
        // The world is as it was.
        assert_eq!(physics.pose(FLOOR), Ok(floor_pose));
        assert_eq!(physics.pose(other), Err(SimError::NoBody(other)));
    }

    #[test]
    fn a_triangle_mesh_is_checked_before_the_library_indexes_it() {
        let mut physics = Physics::new();
        let ground = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 1.0],
        ];
        // No triangles.
        let e = physics
            .add_fixed_trimesh(FLOOR, &ground, &[], material())
            .expect_err("a mesh without triangles");
        assert!(e.to_string().contains("no triangles"), "{e}");
        // A triangle that names a vertex that does not exist.
        let e = physics
            .add_fixed_trimesh(FLOOR, &ground, &[[0, 1, 2], [1, 4, 2]], material())
            .expect_err("a triangle beyond the vertices");
        let e = e.to_string();
        assert!(
            e.contains("triangle 1") && e.contains("vertex 4") && e.contains("0 to 3"),
            "{e}"
        );
        // More triangles than the cap.
        let too_many = vec![[0, 1, 2]; MAX_MESH_TRIANGLES + 1];
        let e = physics
            .add_fixed_trimesh(FLOOR, &ground, &too_many, material())
            .expect_err("too many triangles");
        assert!(
            e.to_string().contains(&MAX_MESH_TRIANGLES.to_string()),
            "{e}"
        );
        // More vertices than the cap.
        let too_many: Vec<[f64; 3]> = vec![[0.0, 0.0, 0.0]; MAX_MESH_VERTICES + 1];
        let e = physics
            .add_fixed_trimesh(FLOOR, &too_many, &[[0, 1, 2]], material())
            .expect_err("too many vertices");
        assert!(
            e.to_string().contains(&MAX_MESH_VERTICES.to_string()),
            "{e}"
        );
        // A good one is a ground: it collides, and it is not a body of the state hash.
        physics
            .add_fixed_trimesh(FLOOR, &ground, &[[0, 2, 1], [1, 2, 3]], material())
            .expect("a ground of two triangles");
        assert_eq!(hash(&physics), StateHasher::new().finish());
        physics
            .add_dynamic_cuboid(
                BOX,
                upright([0.5, 3.5, 0.5]),
                [0.5; 3],
                1.0,
                Velocity::ZERO,
                material(),
            )
            .expect("the box");
        for _ in 0..300 {
            physics.step();
        }
        assert!(
            physics.is_sleeping(BOX).expect("the box"),
            "the box did not come to rest on the ground: {:?}",
            physics.pose(BOX)
        );
    }

    #[test]
    fn the_world_holds_at_most_max_bodies() {
        let mut physics = Physics::new();
        for n in 0..MAX_BODIES {
            let id = EntityId(n as u64);
            let position = [n as f64 * 10.0, 0.0, 0.0];
            physics
                .add_dynamic_ball(id, upright(position), 0.5, 1.0, Velocity::ZERO, material())
                .unwrap_or_else(|e| panic!("body {n} is within the cap: {e}"));
        }
        let one_too_many = EntityId(MAX_BODIES as u64);
        let e = physics
            .add_dynamic_ball(
                one_too_many,
                upright([0.0, 0.0, 0.0]),
                0.5,
                1.0,
                Velocity::ZERO,
                material(),
            )
            .expect_err("one body too many");
        let e = e.to_string();
        assert!(
            e.contains(&MAX_BODIES.to_string()) && e.contains(&one_too_many.to_string()),
            "{e}"
        );
        assert!(physics.pose(one_too_many).is_err(), "{e}");
    }

    #[test]
    fn the_terrain_is_one_body_of_the_cap() {
        // The cap holds bodies, fixed and dynamic together, and the terrain is one of them.
        let mut physics = Physics::new();
        physics.set_terrain(&terrain(3)).expect("a terrain");
        for n in 0..MAX_BODIES - 1 {
            let id = EntityId(n as u64);
            let position = [n as f64 * 10.0, 20.0, 0.0];
            physics
                .add_dynamic_ball(id, upright(position), 0.5, 1.0, Velocity::ZERO, material())
                .unwrap_or_else(|e| panic!("body {n} is within the cap: {e}"));
        }
        assert!(
            !physics.has_room(),
            "the terrain is the {MAX_BODIES}th body"
        );
        let one_too_many = EntityId((MAX_BODIES - 1) as u64);
        let e = physics
            .add_dynamic_ball(
                one_too_many,
                upright([0.0, 20.0, 0.0]),
                0.5,
                1.0,
                Velocity::ZERO,
                material(),
            )
            .expect_err("one body too many, the terrain counted");
        let e = e.to_string();
        assert!(
            e.contains(&MAX_BODIES.to_string()) && e.contains(&one_too_many.to_string()),
            "{e}"
        );
        // The terrain out: room for exactly one.
        physics.remove_terrain();
        assert!(physics.has_room());
        physics
            .add_dynamic_ball(
                one_too_many,
                upright([0.0, 20.0, 0.0]),
                0.5,
                1.0,
                Velocity::ZERO,
                material(),
            )
            .expect("room for one without the terrain");
        assert!(!physics.has_room());
    }

    /// Six boxes of different sizes and turns, pushed and spun, and a ball, over a floor:
    /// a small scene with contacts from the first second.
    fn small_scene() -> Physics {
        // sin(15 degrees) and cos(15 degrees), the nearest f64: a yaw of 30 degrees.
        const SIN_15: f64 = 0.258_819_045_102_520_74;
        const COS_15: f64 = 0.965_925_826_289_068_3;
        let mut physics = Physics::new();
        physics
            .add_fixed_cuboid(FLOOR, upright([0.0, -0.5, 0.0]), FLOOR_HALF, material())
            .expect("the floor");
        let boxes = [
            (
                [0.0, 0.5, 0.0],
                [0.5; 3],
                [0.0, 0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
            ),
            (
                [3.0, 3.0, 0.0],
                [0.4, 0.3, 0.5],
                [0.0, SIN_15, 0.0, COS_15],
                [-2.0, 0.0, 0.5],
            ),
            (
                [3.4, 6.0, 0.2],
                [0.25; 3],
                [SIN_15, 0.0, 0.0, COS_15],
                [0.0, 0.0, 0.0],
            ),
            (
                [-4.0, 2.0, 2.0],
                [0.6, 0.2, 0.6],
                [0.0, COS_15, SIN_15, 0.0],
                [3.0, 0.0, -3.0],
            ),
            (
                [0.0, 1.5, -5.0],
                [0.3, 0.5, 0.3],
                [COS_15, 0.0, SIN_15, 0.0],
                [0.0, 0.0, 0.0],
            ),
            (
                [0.2, 12.0, -4.9],
                [0.5, 0.25, 0.5],
                [0.0, 0.0, SIN_15, COS_15],
                [0.0, -1.0, 0.0],
            ),
        ];
        for (n, (position, half, rotation, push)) in boxes.iter().enumerate() {
            let spin = [0.3 * n as f64, -0.2 * n as f64, 0.1 * n as f64];
            physics
                .add_dynamic_cuboid(
                    EntityId(10 + n as u64),
                    Pose {
                        position: *position,
                        rotation: *rotation,
                    },
                    *half,
                    1.0 + n as f64,
                    Velocity {
                        linear: *push,
                        angular: spin,
                    },
                    Material {
                        friction: 0.5 + 0.05 * n as f64,
                        restitution: 0.1 * n as f64,
                    },
                )
                .expect("a box");
        }
        physics
            .add_dynamic_ball(
                EntityId(20),
                upright([6.0, 0.5, 6.0]),
                0.5,
                2.0,
                Velocity {
                    linear: [-4.0, 0.0, -4.0],
                    angular: [0.0, 0.0, -8.0],
                },
                Material {
                    friction: 0.9,
                    restitution: 0.5,
                },
            )
            .expect("the ball");
        physics
    }

    #[test]
    fn two_runs_of_a_scene_give_the_same_hash_at_every_tick() {
        fn run() -> Vec<u64> {
            let mut physics = small_scene();
            let mut hashes = Vec::new();
            for tick in 0..=240 {
                if tick % 60 == 0 {
                    hashes.push(hash(&physics));
                }
                physics.step();
            }
            hashes
        }
        let first = run();
        assert_eq!(first, run());
        assert_ne!(
            first[0],
            *first.last().expect("five hashes"),
            "nothing moved"
        );
    }

    #[test]
    fn the_state_hash_covers_the_dynamic_bodies_by_id_and_no_fixed_one() {
        // A floor alone hashes as an empty world: a fixed body is document data.
        let mut floor_only = Physics::new();
        floor_only
            .add_fixed_cuboid(FLOOR, upright([0.0, -0.5, 0.0]), FLOOR_HALF, material())
            .expect("the floor");
        assert_eq!(hash(&floor_only), StateHasher::new().finish());
        // The same box under another id is another state.
        let mut physics = floor_and_cube(5.0);
        let mut other = Physics::new();
        other
            .add_fixed_cuboid(FLOOR, upright([0.0, -0.5, 0.0]), FLOOR_HALF, material())
            .expect("the floor");
        other
            .add_dynamic_cuboid(
                EntityId(3),
                upright([0.0, 5.5, 0.0]),
                [0.5; 3],
                1.0,
                Velocity::ZERO,
                material(),
            )
            .expect("the box");
        assert_ne!(hash(&physics), hash(&other));
        // And one step is a new state.
        let before = hash(&physics);
        physics.step();
        assert_ne!(hash(&physics), before);
    }

    /// A noise terrain of 64 m in cells of 2 m, built as the engine builds it.
    fn terrain(seed: u64) -> gamecraft_world::HeightField {
        gamecraft_world::Terrain {
            size_m: 64.0,
            cell_m: 2.0,
            source: gamecraft_world::TerrainSource::Noise {
                seed,
                relief_m: 6.0,
                feature_m: 24.0,
                octaves: 3,
                roughness: 0.5,
            },
            ..gamecraft_world::Terrain::default()
        }
        .build()
        .expect("the terrain builds")
    }

    #[test]
    fn a_shape_has_its_volume_and_its_sizes_are_checked() {
        let cuboid = Shape::Cuboid { half: [0.5; 3] };
        let ball = Shape::Ball { radius: 0.5 };
        let cylinder = Shape::Cylinder {
            half_height: 0.5,
            radius: 0.5,
        };
        assert_eq!(cuboid.volume_m3(), 1.0);
        assert!((ball.volume_m3() - core::f64::consts::PI * 4.0 / 3.0 / 8.0).abs() < 1e-15);
        assert!((cylinder.volume_m3() - core::f64::consts::PI * 0.25).abs() < 1e-15);
        let mut physics = Physics::new();
        let sentence = |r: Result<(), SimError>| match r {
            Ok(()) => panic!("it was accepted"),
            Err(e) => e.to_string(),
        };
        let above = upright([0.0, 5.0, 0.0]);
        let e = sentence(physics.add_dynamic(
            BOX,
            above,
            Shape::Cylinder {
                half_height: 0.0,
                radius: 0.5,
            },
            [0.0; 3],
            Dynamic {
                mass_kg: 1.0,
                velocity: Velocity::ZERO,
            },
            material(),
        ));
        assert!(e.contains("half height"), "{e}");
        let e = sentence(physics.add_dynamic(
            BOX,
            above,
            Shape::Cylinder {
                half_height: 0.5,
                radius: f64::NAN,
            },
            [0.0; 3],
            Dynamic {
                mass_kg: 1.0,
                velocity: Velocity::ZERO,
            },
            material(),
        ));
        assert!(e.contains("radius"), "{e}");
        for mass in [
            gamecraft_world::limits::BODY_MASS_MIN_KG / 2.0,
            BODY_MASS_MAX_KG * 2.0,
        ] {
            let e = sentence(physics.add_dynamic(
                BOX,
                above,
                cuboid,
                [0.0; 3],
                Dynamic {
                    mass_kg: mass,
                    velocity: Velocity::ZERO,
                },
                material(),
            ));
            assert!(e.contains("mass"), "{mass}: {e}");
        }
        let e = sentence(physics.add_dynamic(
            BOX,
            above,
            cuboid,
            [0.0, f64::MAX, 0.0],
            Dynamic {
                mass_kg: 1.0,
                velocity: Velocity::ZERO,
            },
            material(),
        ));
        assert!(e.contains("collider's position"), "{e}");
        // A mass below a gram is refused, a mass of a gram is a body.
        physics
            .add_dynamic(
                BOX,
                above,
                cuboid,
                [0.0; 3],
                Dynamic {
                    mass_kg: gamecraft_world::limits::BODY_MASS_MIN_KG,
                    velocity: Velocity::ZERO,
                },
                material(),
            )
            .expect("a gram");
        assert!(physics.has_dynamic());
        assert_eq!(physics.dynamic_count(), 1);
    }

    /// A cylinder and a ball beside a cuboid: the three shapes of a `shape` component.
    fn shapes() -> [Shape; 3] {
        [
            Shape::Cuboid { half: [0.5; 3] },
            Shape::Cylinder {
                half_height: 0.75,
                radius: 0.4,
            },
            Shape::Ball { radius: 0.3 },
        ]
    }

    #[test]
    fn a_body_stands_at_its_entitys_base_and_reads_back_that_pose() {
        let mut physics = Physics::new();
        physics
            .add_fixed_cuboid(FLOOR, upright([0.0, -0.5, 0.0]), FLOOR_HALF, material())
            .expect("the floor");
        for (n, (shape, top)) in shapes().into_iter().zip([1.0, 1.5, 0.6]).enumerate() {
            let id = EntityId(10 + n as u64);
            physics
                .add_dynamic(
                    id,
                    upright([3.0 * n as f64, 0.0, 0.0]),
                    shape,
                    [0.0, top / 2.0, 0.0],
                    Dynamic {
                        mass_kg: 2.0,
                        velocity: Velocity::ZERO,
                    },
                    material(),
                )
                .expect("a body");
            // Its pose is its entity's: the base on the floor, the shape standing on it.
            let pose = physics.pose(id).expect("the body");
            assert_eq!(pose.position, [3.0 * n as f64, 0.0, 0.0]);
            assert_eq!(pose.rotation, [0.0, 0.0, 0.0, 1.0]);
            assert_eq!(physics.kind(id), Some(Kind::Dynamic));
            assert_eq!(physics.is_dynamic(id), Some(true));
        }
        for _ in 0..120 {
            physics.step();
        }
        for n in 0..3 {
            let id = EntityId(10 + n as u64);
            let base = physics.pose(id).expect("the body").position[1];
            assert!(
                base.abs() < 0.01,
                "shape {n} rests with its base at {base}, not on the floor (0)"
            );
        }
        // What a fixed collider is asked of a dynamic body is refused, and vice versa.
        assert_eq!(physics.kind(FLOOR), Some(Kind::Fixed));
        assert_eq!(physics.is_dynamic(FLOOR), Some(false));
        let e = physics.set_velocity(FLOOR, Velocity::ZERO).unwrap_err();
        assert!(e.to_string().contains("fixed collider"), "{e}");
        let e = physics.rigid(FLOOR).expect_err("not a rigid body");
        assert!(e.to_string().contains("fixed collider"), "{e}");
        assert_eq!(
            physics.rigid(EntityId(99)).err(),
            Some(SimError::NoBody(EntityId(99)))
        );
    }

    #[test]
    fn the_terrain_is_the_engines_own_ground_under_a_ray() {
        let field = terrain(7);
        let mut physics = Physics::new();
        assert!(!physics.has_terrain());
        physics.set_terrain(&field).expect("the terrain");
        assert!(physics.has_terrain());
        // Within a stated tolerance: the library places a sample at a hair of rounding from
        // where the engine's field has it.
        const TOLERANCE_M: f64 = 1.0e-6;
        let [x0, z0] = field.min();
        let hi = field.height_range().1;
        let top = f64::from(hi) + 10.0;
        let (cols, rows) = (field.cols(), field.rows());
        let mut worst = 0.0f64;
        let mut asked = 0usize;
        for row in 0..rows - 1 {
            for col in 0..cols - 1 {
                // The middle of the cell, and a point off the diagonal in each of its halves.
                for (fu, fv) in [(0.5, 0.5), (0.8, 0.2), (0.2, 0.8), (0.0, 0.0), (1.0, 1.0)] {
                    let x = x0 + (col as f64 + fu) * field.cell_m();
                    let z = z0 + (row as f64 + fv) * field.cell_m();
                    let expected = field.height_at(x, z).expect("inside the terrain");
                    let hit = physics
                        .ray_against_terrain([x, top, z], [0.0, -1.0, 0.0], 1000.0)
                        .unwrap_or_else(|| panic!("no ground under ({x}, {z})"));
                    let got = top - hit;
                    worst = worst.max((got - expected).abs());
                    asked += 1;
                }
            }
        }
        assert!(asked >= 5 * 32 * 32, "only {asked} points asked");
        assert!(
            worst <= TOLERANCE_M,
            "the library's ground is {worst} m from the engine's"
        );
        // Outside the terrain, and for bad input, there is nothing.
        assert_eq!(
            physics.ray_against_terrain([500.0, top, 500.0], [0.0, -1.0, 0.0], 1000.0),
            None
        );
        assert_eq!(
            physics.ray_against_terrain([x0, top, z0], [0.0, 0.0, 0.0], 1000.0),
            None
        );
        assert_eq!(
            physics.ray_against_terrain([f64::NAN, top, z0], [0.0, -1.0, 0.0], 1000.0),
            None
        );
        assert_eq!(
            physics.ray_against_terrain([x0, top, z0], [0.0, -1.0, 0.0], f64::INFINITY),
            None
        );
        // A ray that starts under a hill and goes up meets it from below too.
        physics.remove_terrain();
        assert!(!physics.has_terrain());
        assert_eq!(
            physics.ray_against_terrain([x0, top, z0], [0.0, -1.0, 0.0], 1000.0),
            None
        );
    }

    #[test]
    fn a_box_falls_onto_the_terrain_and_comes_to_rest_on_it() {
        // Flat ground 3 m up: a box on it rests with its base at 3 m, where the engine's
        // field says the ground is.
        let field = gamecraft_world::Terrain {
            size_m: 64.0,
            cell_m: 2.0,
            source: gamecraft_world::TerrainSource::Flat { height_m: 3.0 },
            ..gamecraft_world::Terrain::default()
        }
        .build()
        .expect("the terrain builds");
        let mut physics = Physics::new();
        physics.set_terrain(&field).expect("the terrain");
        let [x, z] = [12.3, -7.8];
        let ground = field.height_at(x, z).expect("inside");
        physics
            .add_dynamic(
                BOX,
                upright([x, ground + 2.0, z]),
                Shape::Cuboid { half: [0.5; 3] },
                [0.0, 0.5, 0.0],
                Dynamic {
                    mass_kg: 10.0,
                    velocity: Velocity::ZERO,
                },
                material(),
            )
            .expect("the box");
        const WITHIN_TICKS: u64 = 300;
        let mut slept_at = None;
        for tick in 1..=WITHIN_TICKS {
            physics.step();
            if physics.is_sleeping(BOX).expect("the box") {
                slept_at = Some(tick);
                break;
            }
        }
        let slept_at = slept_at.unwrap_or_else(|| {
            panic!(
                "still awake after {WITHIN_TICKS} ticks: {:?}",
                physics.velocity(BOX)
            )
        });
        assert!(slept_at >= 38, "asleep at tick {slept_at}");
        let base = physics.pose(BOX).expect("the box").position[1];
        // On the ground the engine reports under it, within a centimetre.
        assert_eq!(ground, 3.0);
        assert!(
            (base - ground).abs() <= 0.01,
            "the box rests at {base}; the ground under it is {ground}"
        );
    }

    #[test]
    fn several_boxes_are_one_fixed_collider_and_a_body_lands_on_them() {
        let mut physics = Physics::new();
        // A table: a top on two legs, each a box where its pose puts it on the world axes.
        let top = Pose {
            position: [0.0, 1.0, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
        };
        let legs = [
            Pose {
                position: [-0.8, 0.45, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
            },
            Pose {
                position: [0.8, 0.45, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
            },
        ];
        let table = EntityId(50);
        let e = physics
            .add_fixed_cuboids(table, &[], material())
            .expect_err("no boxes");
        assert!(e.to_string().contains("no collider boxes"), "{e}");
        let e = physics
            .add_fixed_cuboids(
                table,
                &[(top, [1.0, 0.05, 0.6]), (legs[0], [0.05, 0.0, 0.05])],
                material(),
            )
            .expect_err("a flat leg");
        let e = e.to_string();
        assert!(
            e.contains("collider box 1") && e.contains("half extents"),
            "{e}"
        );
        assert_eq!(physics.kind(table), None, "nothing of it entered");
        physics
            .add_fixed_cuboids(
                table,
                &[
                    (top, [1.0, 0.05, 0.6]),
                    (legs[0], [0.05, 0.45, 0.05]),
                    (legs[1], [0.05, 0.45, 0.05]),
                ],
                material(),
            )
            .expect("the table");
        assert_eq!(physics.kind(table), Some(Kind::Fixed));
        assert_eq!(physics.fixed_ids().collect::<Vec<_>>(), [table]);
        assert!(!physics.has_dynamic());
        assert_eq!(hash(&physics), StateHasher::new().finish());
        // A box dropped over the table lands on its top, not on the floor there is none of:
        // its base at 1.05, half a metre above where it would fall to.
        physics
            .add_dynamic(
                BOX,
                upright([0.0, 3.5, 0.0]),
                Shape::Cuboid { half: [0.5; 3] },
                [0.0, 0.5, 0.0],
                Dynamic {
                    mass_kg: 1.0,
                    velocity: Velocity::ZERO,
                },
                material(),
            )
            .expect("the box");
        for _ in 0..300 {
            physics.step();
        }
        assert!(physics.is_sleeping(BOX).expect("the box"));
        let base = physics.pose(BOX).expect("the box").position[1];
        assert!(
            (base - 1.05).abs() < 0.01,
            "the box rests at {base}, not on 1.05"
        );
        // The table out: the box falls until nothing holds it.
        assert!(physics.remove(table));
        assert!(!physics.remove(table));
        assert_eq!(physics.fixed_ids().count(), 0);
        for _ in 0..60 {
            physics.step();
        }
        // A second of falling: nearly 5 m below where the table held it.
        assert!(physics.pose(BOX).expect("the box").position[1] < -3.0);
        // The statics go together: the terrain and every fixed collider, the dynamic bodies
        // and the grounds by entity stay.
        physics.set_terrain(&terrain(3)).expect("a terrain");
        physics
            .add_fixed_cuboid(FLOOR, upright([0.0, -20.5, 0.0]), FLOOR_HALF, material())
            .expect("the floor");
        physics
            .add_fixed_trimesh(
                EntityId(51),
                &[[30.0, 0.0, 30.0], [31.0, 0.0, 30.0], [30.0, 0.0, 31.0]],
                &[[0, 1, 2]],
                material(),
            )
            .expect("a ground");
        physics.remove_statics();
        assert!(!physics.has_terrain());
        assert_eq!(physics.fixed_ids().count(), 0);
        assert_eq!(physics.dynamic_count(), 1, "the dynamic body stayed");
        assert!(physics.has_dynamic());
        assert!(
            physics.remove(EntityId(51)),
            "the ground by entity stayed too"
        );
        assert!(physics.has_room());
    }

    #[test]
    fn a_velocity_an_impulse_and_a_teleport_change_a_body_at_once_and_refuse_what_is_too_much() {
        // Flat ground at y = 0: the box stays where it is put.
        let field = gamecraft_world::Terrain {
            size_m: 64.0,
            cell_m: 2.0,
            source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
            ..gamecraft_world::Terrain::default()
        }
        .build()
        .expect("the terrain builds");
        let mut physics = Physics::new();
        physics.set_terrain(&field).expect("the terrain");
        let at = [4.0, 0.0, 4.0];
        let ground = field.height_at(at[0], at[2]).expect("inside");
        physics
            .add_dynamic(
                BOX,
                upright([at[0], ground + 0.5, at[2]]),
                Shape::Cuboid { half: [0.5; 3] },
                [0.0, 0.5, 0.0],
                Dynamic {
                    mass_kg: 4.0,
                    velocity: Velocity::ZERO,
                },
                material(),
            )
            .expect("the box");
        for _ in 0..240 {
            physics.step();
        }
        assert!(physics.is_sleeping(BOX).expect("the box"), "at rest first");
        let before = hash(&physics);
        let sentence = |r: Result<(), SimError>| match r {
            Ok(()) => panic!("it was accepted"),
            Err(e) => e.to_string(),
        };
        // Refused, and nothing changes: the box stays asleep, bit for bit.
        let e = sentence(physics.set_velocity(
            BOX,
            Velocity {
                linear: [MAX_SPEED_MPS + 1.0, 0.0, 0.0],
                angular: [0.0; 3],
            },
        ));
        assert!(e.contains("linear velocity"), "{e}");
        let e = sentence(physics.set_velocity(
            BOX,
            Velocity {
                linear: [0.0; 3],
                angular: [0.0, MAX_ANGULAR_SPEED_RADPS * 1.01, 0.0],
            },
        ));
        assert!(e.contains("angular velocity"), "{e}");
        let e = sentence(physics.apply_impulse(
            BOX,
            Impulse {
                linear: [0.0; 3],
                torque: [0.0; 3],
                at: None,
            },
        ));
        assert!(e.contains("does nothing"), "{e}");
        let e = sentence(physics.apply_impulse(
            BOX,
            Impulse {
                linear: [f64::NAN, 0.0, 0.0],
                torque: [0.0; 3],
                at: None,
            },
        ));
        assert!(e.contains("impulse"), "{e}");
        let e = sentence(physics.apply_impulse(
            BOX,
            Impulse {
                linear: [MAX_IMPULSE_NS * 2.0, 0.0, 0.0],
                torque: [0.0; 3],
                at: None,
            },
        ));
        assert!(
            e.contains("impulse") && e.contains(&MAX_IMPULSE_NS.to_string()),
            "{e}"
        );
        // A push of 4 N·s on 4 kg is 1 m/s; 1601 N·s would be 400.25 m/s.
        let e = sentence(physics.apply_impulse(
            BOX,
            Impulse {
                linear: [1601.0, 0.0, 0.0],
                torque: [0.0; 3],
                at: None,
            },
        ));
        assert!(e.contains("linear velocity") && e.contains("400"), "{e}");
        // An impulse off the centre turns the body: 800 N·s along x on a side face of the
        // cube is 200 m/s, but its arm turns it at 600 rad/s: refused whole (no push either).
        let e = sentence(physics.apply_impulse(
            BOX,
            Impulse {
                linear: [800.0, 0.0, 0.0],
                torque: [0.0; 3],
                at: Some([at[0], ground + 0.5, at[2] + 0.5]),
            },
        ));
        assert!(e.contains("angular velocity"), "{e}");
        let e = sentence(physics.apply_impulse(
            BOX,
            Impulse {
                linear: [1.0, 0.0, 0.0],
                torque: [0.0; 3],
                at: Some([f64::INFINITY, 0.0, 0.0]),
            },
        ));
        assert!(e.contains("given at"), "{e}");
        assert!(physics.is_sleeping(BOX).expect("the box"));
        assert_eq!(hash(&physics), before, "a refused change changed the box");
        // Given: a velocity wakes it and it moves; an impulse adds to that.
        physics
            .set_velocity(
                BOX,
                Velocity {
                    linear: [2.0, 0.0, 0.0],
                    angular: [0.0, 0.0, 1.0],
                },
            )
            .expect("a velocity");
        assert!(!physics.is_sleeping(BOX).expect("the box"));
        assert_eq!(
            physics.velocity(BOX).expect("the box"),
            Velocity {
                linear: [2.0, 0.0, 0.0],
                angular: [0.0, 0.0, 1.0]
            }
        );
        let rigid = physics.rigid(BOX).expect("the box");
        assert_eq!(rigid.id, BOX);
        let settled = rigid.pose.position;
        assert!(
            (settled[0] - at[0]).abs() < 0.02
                && (settled[1] - ground).abs() < 0.01
                && (settled[2] - at[2]).abs() < 0.02,
            "the box settled with its base at {settled:?}, not on the ground near {at:?}"
        );
        // 4 N·s on 4 kg: exactly 1 m/s more along x, nothing else changed by the impulse
        // itself (friction acts in the ticks). A torque impulse turns it about y.
        let before = physics.velocity(BOX).expect("the box");
        physics
            .apply_impulse(
                BOX,
                Impulse {
                    linear: [4.0, 0.0, 0.0],
                    torque: [0.0, 4.0, 0.0],
                    at: None,
                },
            )
            .expect("a push");
        let pushed = physics.velocity(BOX).expect("the box");
        assert!(
            (pushed.linear[0] - before.linear[0] - 1.0).abs() < 1e-9,
            "{pushed:?}"
        );
        // 4 N·m·s about y on a 4 kg cube of 1 m (its inertia about y is 2/3 kg m2): 6 rad/s.
        assert!(
            (pushed.angular[1] - before.angular[1] - 6.0).abs() < 1e-6,
            "{pushed:?}"
        );
        assert!(
            (pushed.angular[0] - before.angular[0]).abs() < 1e-12,
            "{pushed:?}"
        );
        assert!(
            (pushed.angular[2] - before.angular[2]).abs() < 1e-12,
            "{pushed:?}"
        );
        physics.step();
        assert!(physics.pose(BOX).expect("the box").position[0] > at[0]);
        let moved = physics.velocity(BOX).expect("the box");
        // A teleport puts it somewhere else at once, keeping its velocity.
        let far = [at[0] - 10.0, ground + 3.0, at[2]];
        physics.teleport(BOX, upright(far)).expect("a teleport");
        assert_eq!(physics.pose(BOX).expect("the box").position, far);
        assert_eq!(physics.velocity(BOX).expect("the box"), moved);
        let e = sentence(physics.teleport(
            BOX,
            Pose {
                position: [f64::NAN, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
            },
        ));
        assert!(e.contains("position"), "{e}");
        assert_eq!(physics.pose(BOX).expect("the box").position, far);
        assert_eq!(
            physics.set_velocity(FLOOR, Velocity::ZERO),
            Err(SimError::NoBody(FLOOR))
        );
        assert_eq!(
            physics.teleport(FLOOR, upright([0.0; 3])),
            Err(SimError::NoBody(FLOOR))
        );
        assert_eq!(
            physics.apply_impulse(
                FLOOR,
                Impulse {
                    linear: [1.0, 0.0, 0.0],
                    torque: [0.0; 3],
                    at: None
                }
            ),
            Err(SimError::NoBody(FLOOR))
        );
    }

    #[test]
    fn a_copy_of_the_world_steps_as_its_original() {
        let mut original = small_scene();
        original.set_terrain(&terrain(9)).expect("a terrain");
        for _ in 0..90 {
            original.step();
        }
        let mut copy = original.clone();
        assert_eq!(
            copy.fixed_ids().collect::<Vec<_>>(),
            original.fixed_ids().collect::<Vec<_>>()
        );
        assert!(copy.has_terrain());
        for _ in 0..120 {
            original.step();
            copy.step();
        }
        assert_eq!(hash(&copy), hash(&original));
        assert_eq!(copy.pose(EntityId(12)), original.pose(EntityId(12)));
        assert_eq!(
            copy.is_sleeping(EntityId(20)),
            original.is_sleeping(EntityId(20))
        );
        let _ = format!("{copy:?}");
    }
}
