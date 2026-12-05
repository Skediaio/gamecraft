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
//! - **Collision layers** ([`Groups`]): the layers a collider is on and those it collides
//!   with, one bit a layer; two colliders meet only when each lets the other through. The
//!   character capsules take theirs from the character, and they meet light bodies only
//!   ([`HIGH`]).
//! - **Queries** ([`Physics::ray_against`], [`Physics::sweep_against`], [`Physics::overlaps`]
//!   and the character and terrain versions): the library's own tests of a ray, a swept
//!   shape or a placed shape against one collider at a time; the simulation picks the
//!   candidates and the first hit, in id order. [`Physics::touching`] reads what the last
//!   step's solver saw touching.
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

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;

use gamecraft_math::StateHasher;
use gamecraft_world::EntityId;
use gamecraft_world::HeightField;
use gamecraft_world::limits::{BODY_MASS_MAX_KG, BODY_MASS_MIN_KG, MAX_COORDINATE_M};
use rapier::dynamics::{RigidBody, RigidBodyBuilder, RigidBodyHandle};
use rapier::geometry::InteractionTestMode;
use rapier::geometry::{
    Array2, Collider, ColliderBuilder, ColliderHandle, Group, HeightField as LibraryHeightField,
    HeightFieldCellStatus, HeightFieldFlags, InteractionGroups, Ray, RayCast, SharedShape,
};
use rapier::math::{Pose as LibraryPose, Rotation, Vector};
use rapier::parry::query::{ShapeCastOptions, cast_shapes, contact};
use rapier::parry::shape::Shape as LibraryShape;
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
/// Who may push a body, in its collision groups: a character's capsule (kinematic) meets
/// pushable bodies only. A body too heavy to push is on a second copy of the layer bits, the
/// upper half of the groups ([`HIGH`]), which the capsule's filter never names: the library
/// then forms no pair at all for them, so a heavy body is neither pushed, nor nudged, nor
/// woken by a capsule that walks into it (its own walk stops at the body), to the bit. That
/// copy is why a world has at most 16 layers ([`gamecraft_world::MAX_LAYERS`]): the
/// library's groups are 32 bits wide.
///
/// The layers of the colliders a capsule may meet: the low half of the groups.
const LOW: u32 = 0x0000_FFFF;
/// The layers of the bodies too heavy to push: the high half.
const HIGH: u32 = 0xFFFF_0000;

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

/// The collision layers of one collider: the layers it is on and the layers it collides with,
/// a bit a layer ([`crate::Layers`]). Two colliders meet only when each lets the other
/// through: a bit of one's `on` is in the other's `with`, both ways.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Groups {
    /// The layers it is on, a bit a layer.
    pub on: u32,
    /// The layers it collides with, a bit a layer.
    pub with: u32,
}

impl Groups {
    /// On every layer, colliding with every layer: what a collider has that names none.
    pub const EVERYWHERE: Groups = Groups {
        on: u32::MAX,
        with: u32::MAX,
    };

    /// On one layer (`bit`), colliding with the layers of `with`.
    pub const fn on_bit(bit: u32, with: u32) -> Groups {
        Groups { on: 1 << bit, with }
    }

    /// As the library's groups for a body or a fixed collider: on its layers, or on the
    /// upper copy of them when it is too heavy for a character to push; colliding with its
    /// layers and with their upper copy (so it meets a heavy body on a layer it lets
    /// through).
    fn interaction(self, heavy: bool) -> InteractionGroups {
        let (on, with) = (self.on & LOW, self.with & LOW);
        InteractionGroups::new(
            Group::from_bits_truncate(if heavy { on << 16 } else { on }),
            Group::from_bits_truncate(with | (with << 16)),
            InteractionTestMode::And,
        )
    }

    /// As the library's groups for a character's capsule: on its layer, colliding with its
    /// layers only, so never with the upper copy a heavy body is on.
    fn capsule(self) -> InteractionGroups {
        InteractionGroups::new(
            Group::from_bits_truncate(self.on & LOW),
            Group::from_bits_truncate(self.with & LOW),
            InteractionTestMode::And,
        )
    }
}

/// Whether a collider of `a` meets one of `b`: each lets the other through.
pub fn meet(a: Groups, b: Groups) -> bool {
    a.on & b.with != 0 && b.on & a.with != 0
}

/// Whether a collider of `collider`'s layers is on a layer the query `query` asks for. A
/// query is not a body: it does not ask what the collider lets through, so a collider that
/// collides with nothing is still found on its own layer.
pub fn on_layers(query: Groups, collider: Groups) -> bool {
    collider.on & query.on != 0
}

/// A shape a query sweeps or places: a box, a ball or an upright capsule.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Probe {
    /// A box: half its extents along its own x, y and z, metres.
    Box {
        /// The half extents, metres, each above 0.
        half: [f64; 3],
    },
    /// A ball of this radius.
    Ball {
        /// The radius, metres, above 0.
        radius: f64,
    },
    /// A capsule standing on its own y axis.
    Capsule {
        /// Half the length of its axis segment, metres, above 0.
        half_height: f64,
        /// The radius, metres, above 0.
        radius: f64,
    },
}

impl Probe {
    /// The sizes, each checked: finite, within the world and above 0. A refusal says the
    /// shape and the size, never an entity: a query's shape is nobody's.
    pub(crate) fn check(&self) -> Result<(), SimError> {
        for (field, value) in match *self {
            Probe::Box { half } => [
                ("half extent", Some(half[0])),
                ("half extent", Some(half[1])),
                ("half extent", Some(half[2])),
                ("", None),
            ],
            Probe::Ball { radius } => {
                [("radius", Some(radius)), ("", None), ("", None), ("", None)]
            }
            Probe::Capsule {
                half_height,
                radius,
            } => [
                ("half height", Some(half_height)),
                ("radius", Some(radius)),
                ("", None),
                ("", None),
            ],
        } {
            if let Some(value) = value {
                check_probe_length(field, value)?;
            }
        }
        Ok(())
    }

    /// The library's shape, at its own origin.
    fn shape(&self) -> SharedShape {
        match *self {
            Probe::Box { half: [hx, hy, hz] } => SharedShape::cuboid(hx, hy, hz),
            Probe::Ball { radius } => SharedShape::ball(radius),
            Probe::Capsule {
                half_height,
                radius,
            } => SharedShape::capsule_y(half_height, radius),
        }
    }
}

/// A collider as the queries test it: its shape and the place it stands at.
type Part<'a> = (&'a dyn LibraryShape, LibraryPose);

/// A solid entity's colliders as the document gives them, for a query in a world the physics
/// holds no collider for (nothing moves in it yet): what [`Physics::add_fixed`] and
/// [`Physics::add_fixed_cuboids`] would have inserted, to the bit.
#[derive(Clone, Debug)]
pub(crate) enum Standing {
    /// One shape, and the place it stands at.
    One {
        /// The shape.
        shape: SharedShape,
        /// Where it stands.
        at: LibraryPose,
    },
    /// Cuboids, each with the place it stands at.
    Boxes(Vec<(SharedShape, LibraryPose)>),
}

impl Standing {
    /// The one shape of an entity: the collider standing on the base of its `pose`, its
    /// centre at `at` in that frame.
    pub(crate) fn one(pose: Pose, shape: Shape, at: [f64; 3]) -> Standing {
        Standing::One {
            shape: shape.shared(),
            at: library_pose(pose) * LibraryPose::from_translation(vector(at)),
        }
    }

    /// The cuboids of a model's collider, each with its centre at its `pose` and its half
    /// extents.
    pub(crate) fn boxes(boxes: &[(Pose, [f64; 3])]) -> Standing {
        Standing::Boxes(
            boxes
                .iter()
                .map(|(pose, half)| {
                    (
                        SharedShape::cuboid(half[0], half[1], half[2]),
                        library_pose(*pose),
                    )
                })
                .collect(),
        )
    }

    /// The shapes with the places they stand at.
    fn parts(&self) -> Vec<Part<'_>> {
        match self {
            Standing::One { shape, at } => vec![(&**shape, *at)],
            Standing::Boxes(boxes) => boxes.iter().map(|(shape, at)| (&**shape, *at)).collect(),
        }
    }
}

/// Where a ray or a swept shape first meets a collider.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Strike {
    /// How far along: metres along a ray; for a sweep, the share of the way from 0 (where it
    /// starts) to 1 (where it ends).
    pub at: f64,
    /// The point met, metres on the world axes.
    pub point: [f64; 3],
    /// The surface normal at that point, out of the collider met, a unit vector.
    pub normal: [f64; 3],
    /// The time of impact is 0: the ray or the shape started inside the collider, or on its
    /// surface. The normal then points where its surface is nearest.
    pub inside: bool,
}

/// Two colliders that touch after a step, as the solver saw them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Touch {
    /// The one with the lower id, or the entity when the other is the terrain.
    pub a: EntityId,
    /// The other entity; `None` for the terrain.
    pub b: Option<EntityId>,
    /// How far the two overlap, metres: the deepest contact of the pair (0 for one merely
    /// touching).
    pub depth_m: f64,
    /// The normal impulse the solver applied between the two in that step, over all their
    /// contacts: newton-seconds, 0 or more (the weight of a resting body times the step).
    pub impulse_ns: f64,
    /// Where they meet most, metres on the world axes.
    pub point: [f64; 3],
    /// The direction `a` is pushed there, in the world: away from `b` (a unit vector).
    pub normal: [f64; 3],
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

    /// The library's shape, at its own origin.
    fn shared(&self) -> SharedShape {
        match *self {
            Shape::Cuboid { half: [hx, hy, hz] } => SharedShape::cuboid(hx, hy, hz),
            Shape::Ball { radius } => SharedShape::ball(radius),
            Shape::Cylinder {
                half_height,
                radius,
            } => SharedShape::cylinder(half_height, radius),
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
    /// The character's collision layers, as last set.
    groups: Groups,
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
        let (shape, centre) = terrain_of(field)?;
        let collider = ColliderBuilder::new(shape)
            .translation(centre)
            .friction(TERRAIN_FRICTION)
            .restitution(0.0);
        self.remove_terrain();
        self.terrain = Some(self.world.insert_collider(collider, None));
        Ok(())
    }

    /// The terrain for a query in a world the physics holds no collider for (nothing moves in
    /// it yet): the very shape [`Physics::set_terrain`] would have inserted, where it would
    /// have stood, kept apart from the world so that nothing is inserted behind the
    /// simulation's back.
    pub(crate) fn spare_terrain(field: &HeightField) -> Result<Standing, SimError> {
        let (shape, at) = terrain_of(field)?;
        Ok(Standing::One {
            shape,
            at: LibraryPose::from_translation(at),
        })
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
    /// same posture height as the walker, shrinking the radius when the posture is low. Its
    /// collision layers are the character's `groups`, which let it meet pushable bodies only
    /// ([`HIGH`]).
    pub(crate) fn place_character(
        &mut self,
        id: EntityId,
        feet: [f64; 3],
        radius: f64,
        height: f64,
        groups: Groups,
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
            if capsule.groups != groups
                && let Some(collider) = self.world.colliders.get_mut(capsule.collider)
            {
                collider.set_collision_groups(groups.capsule());
                capsule.groups = groups;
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
            .collision_groups(groups.capsule())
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
                groups,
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
            .is_some_and(|collider| collider.collision_groups().memberships.bits() & LOW != 0);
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

    /// Gives the colliders of entity `id`, fixed or dynamic, their collision layers, from now
    /// on: what they meet is what lets them through, both ways. Called right after the body
    /// is added, or when a running world's layers change.
    pub fn set_groups(&mut self, id: EntityId, groups: Groups) -> Result<(), SimError> {
        let handle = *self.bodies.get(&id).ok_or(SimError::NoBody(id))?;
        let Some(body) = self.world.bodies.get(handle) else {
            return Err(SimError::NoBody(id));
        };
        let is_dynamic = body.is_dynamic();
        let colliders: Vec<ColliderHandle> = body.colliders().to_vec();
        for collider in colliders {
            if let Some(collider) = self.world.colliders.get_mut(collider) {
                // A body too heavy to push stays on the upper copy: [`Physics::add_dynamic`]
                // put it there. A fixed collider never is.
                let heavy =
                    is_dynamic && collider.collision_groups().memberships.bits() & HIGH != 0;
                collider.set_collision_groups(groups.interaction(heavy));
            }
        }
        Ok(())
    }

    /// The collision layers of entity `id`'s first collider, as the library holds them.
    pub fn groups(&self, id: EntityId) -> Result<Groups, SimError> {
        let body = self.body(id)?;
        let collider = body
            .colliders()
            .first()
            .and_then(|handle| self.world.colliders.get(*handle))
            .ok_or(SimError::NoBody(id))?;
        Ok(groups_of(collider))
    }

    /// Whether the capsule of character `id` has the collision layers `groups`.
    pub(crate) fn character_has_groups(&self, id: EntityId, groups: Groups) -> bool {
        self.characters
            .get(&id)
            .is_some_and(|capsule| capsule.groups == groups)
    }

    /// Where a ray from `origin` along `direction` (of any length) first meets the colliders
    /// of entity `id` within `max_m` metres, when the entity's layers and the ray's `groups`
    /// let each other through; `None` for a miss, a body the entity does not have, or bad
    /// input (a number that is not finite, a direction of 0, `max_m` not above 0).
    pub fn ray_against(
        &self,
        id: EntityId,
        origin: [f64; 3],
        direction: [f64; 3],
        max_m: f64,
        groups: Groups,
    ) -> Option<Strike> {
        let (ray, unit) = ray_of(origin, direction, max_m)?;
        let Ok(body) = self.body(id) else {
            return None;
        };
        let colliders: Vec<ColliderHandle> = body.colliders().to_vec();
        self.ray_parts(&self.parts(&colliders, groups), &ray, unit, origin, max_m)
    }

    /// [`Physics::ray_against`] for the capsule of character `id`.
    pub fn ray_against_character(
        &self,
        id: EntityId,
        origin: [f64; 3],
        direction: [f64; 3],
        max_m: f64,
        groups: Groups,
    ) -> Option<Strike> {
        let (ray, unit) = ray_of(origin, direction, max_m)?;
        let capsule = self.characters.get(&id)?;
        self.ray_parts(
            &self.parts(std::slice::from_ref(&capsule.collider), groups),
            &ray,
            unit,
            origin,
            max_m,
        )
    }

    /// Where a collider stands now, in the world: on the pose its body has at this moment
    /// (one moved between two steps included) and its own offset. What the queries read, so
    /// that they answer for the world as it is, not as the last step left it.
    fn standing(&self, collider: &Collider) -> LibraryPose {
        match collider
            .parent()
            .and_then(|parent| self.world.bodies.get(parent))
            .zip(collider.position_wrt_parent())
        {
            Some((body, offset)) => {
                LibraryPose::from_parts(body.translation(), *body.rotation()) * *offset
            }
            None => *collider.position(),
        }
    }

    /// The colliders among `colliders` that are on the layers `groups` asks for, each with
    /// the place it stands at.
    fn parts(&self, colliders: &[ColliderHandle], groups: Groups) -> Vec<Part<'_>> {
        colliders
            .iter()
            .filter_map(|handle| self.world.colliders.get(*handle))
            .filter(|collider| on_layers(groups, groups_of(collider)))
            .map(|collider| (collider.shape(), self.standing(collider)))
            .collect()
    }

    /// The first strike of `ray` among `parts`, in their order: the nearest.
    fn ray_parts(
        &self,
        parts: &[Part<'_>],
        ray: &Ray,
        unit: [f64; 3],
        origin: [f64; 3],
        max_m: f64,
    ) -> Option<Strike> {
        let mut best: Option<Strike> = None;
        for (shape, at) in parts {
            let Some(hit) = shape.cast_ray_and_get_normal(at, ray, max_m, true) else {
                continue;
            };
            let normal = [hit.normal.x, hit.normal.y, hit.normal.z];
            let normal = if normal.iter().all(|v| v.is_finite()) && normal != [0.0; 3] {
                unit_length(normal)
            } else {
                // A ray that starts inside a solid: its surface is behind the ray.
                [-unit[0], -unit[1], -unit[2]]
            };
            let inside = hit.time_of_impact <= 0.0;
            let point = [
                origin[0] + unit[0] * hit.time_of_impact,
                origin[1] + unit[1] * hit.time_of_impact,
                origin[2] + unit[2] * hit.time_of_impact,
            ];
            let strike = Strike {
                at: hit.time_of_impact,
                point,
                normal,
                inside,
            };
            if best.is_none_or(|before| strike.at < before.at) {
                best = Some(strike);
            }
        }
        best
    }

    /// Where the `probe` shape, standing at `pose` and moving straight to `to` (its rotation
    /// stays), first meets the colliders of entity `id`: the share of the way ([`Strike::at`],
    /// 0 where it starts, 1 where it ends), the point and the normal. `Ok(None)` for a miss or
    /// a body the entity does not have; an error for bad input, or for a pair of shapes the
    /// library has no test for.
    pub fn sweep_against(
        &self,
        id: EntityId,
        probe: &Probe,
        pose: Pose,
        to: [f64; 3],
        groups: Groups,
    ) -> Result<Option<Strike>, SimError> {
        let (from, travel) = sweep_of(probe, pose, to)?;
        let body = self.body(id)?;
        let colliders: Vec<ColliderHandle> = body.colliders().to_vec();
        self.sweep_parts(&self.parts(&colliders, groups), probe, &from, travel)
    }

    /// [`Physics::sweep_against`] against the terrain.
    pub fn sweep_against_terrain(
        &self,
        probe: &Probe,
        pose: Pose,
        to: [f64; 3],
        groups: Groups,
    ) -> Result<Option<Strike>, SimError> {
        let (from, travel) = sweep_of(probe, pose, to)?;
        let Some(terrain) = self.terrain else {
            return Ok(None);
        };
        self.sweep_parts(
            &self.parts(std::slice::from_ref(&terrain), groups),
            probe,
            &from,
            travel,
        )
    }

    /// [`Physics::sweep_against`] for the colliders of a solid the physics holds none for.
    pub(crate) fn sweep_standing(
        &self,
        standing: &Standing,
        probe: &Probe,
        pose: Pose,
        to: [f64; 3],
    ) -> Result<Option<Strike>, SimError> {
        let (from, travel) = sweep_of(probe, pose, to)?;
        self.sweep_parts(&standing.parts(), probe, &from, travel)
    }

    /// [`Physics::sweep_against`] for the capsule of character `id`.
    pub fn sweep_against_character(
        &self,
        id: EntityId,
        probe: &Probe,
        pose: Pose,
        to: [f64; 3],
        groups: Groups,
    ) -> Result<Option<Strike>, SimError> {
        let (from, travel) = sweep_of(probe, pose, to)?;
        let capsule = self.characters.get(&id).ok_or(SimError::NoBody(id))?;
        self.sweep_parts(
            &self.parts(std::slice::from_ref(&capsule.collider), groups),
            probe,
            &from,
            travel,
        )
    }

    /// The first strike of the sweep among `parts`, in their order; at a tie the first.
    fn sweep_parts(
        &self,
        parts: &[Part<'_>],
        probe: &Probe,
        from: &LibraryPose,
        travel: Vector,
    ) -> Result<Option<Strike>, SimError> {
        let mut best: Option<Strike> = None;
        for (shape, at) in parts {
            let Some(strike) = sweep_shape(probe, from, travel, *shape, at)? else {
                continue;
            };
            if best.is_none_or(|before| strike.at < before.at) {
                best = Some(strike);
            }
        }
        Ok(best)
    }

    /// Whether the `probe` shape, standing at `pose`, overlaps any collider of entity `id`
    /// whose layers and the probe's `groups` let each other through. An error for a bad
    /// shape, or a pair of shapes the library has no test for.
    pub fn overlaps(
        &self,
        id: EntityId,
        probe: &Probe,
        pose: Pose,
        groups: Groups,
    ) -> Result<bool, SimError> {
        let body = self.body(id)?;
        let colliders: Vec<ColliderHandle> = body.colliders().to_vec();
        self.overlaps_parts(&self.parts(&colliders, groups), probe, pose)
    }

    /// [`Physics::overlaps`] against the terrain; `None` without a terrain.
    pub fn overlaps_terrain(
        &self,
        probe: &Probe,
        pose: Pose,
        groups: Groups,
    ) -> Result<Option<bool>, SimError> {
        let Some(terrain) = self.terrain else {
            return Ok(None);
        };
        self.overlaps_parts(
            &self.parts(std::slice::from_ref(&terrain), groups),
            probe,
            pose,
        )
        .map(Some)
    }

    /// [`Physics::overlaps`] for the colliders of a solid the physics holds none for.
    pub(crate) fn overlaps_standing(
        &self,
        standing: &Standing,
        probe: &Probe,
        pose: Pose,
    ) -> Result<bool, SimError> {
        self.overlaps_parts(&standing.parts(), probe, pose)
    }

    /// [`Physics::overlaps`] for the capsule of character `id`; `None` without a capsule.
    pub fn overlaps_character(
        &self,
        id: EntityId,
        probe: &Probe,
        pose: Pose,
        groups: Groups,
    ) -> Result<Option<bool>, SimError> {
        let Some(capsule) = self.characters.get(&id) else {
            return Ok(None);
        };
        self.overlaps_parts(
            &self.parts(std::slice::from_ref(&capsule.collider), groups),
            probe,
            pose,
        )
        .map(Some)
    }

    /// Whether the probe overlaps any of `parts`.
    fn overlaps_parts(
        &self,
        parts: &[Part<'_>],
        probe: &Probe,
        pose: Pose,
    ) -> Result<bool, SimError> {
        probe.check()?;
        let pose = check_probe_pose(pose)?;
        let shape = probe.shape();
        for (other, at) in parts {
            if overlapping(&library_pose(pose), &*shape, at, *other)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// What the last step's solver saw touching, body against body, against a fixed
    /// collider or against the terrain: per pair how far they overlap (0 for one merely
    /// touching), the whole normal impulse of their contacts in that step, and the point and
    /// the push direction of the deepest. A contact counts when the solver gave it an impulse
    /// or the two overlap; one at a distance without an impulse is only predicted, and left
    /// out, as are the capsules of characters. Sorted by the entities, the terrain after any
    /// entity.
    pub fn touching(&self) -> Vec<Touch> {
        let mut owners: HashMap<RigidBodyHandle, EntityId> = HashMap::new();
        for (id, handle) in &self.bodies {
            owners.insert(*handle, *id);
        }
        let capsules: HashSet<RigidBodyHandle> = self
            .characters
            .values()
            .map(|capsule| capsule.body)
            .collect();
        // `Some(Some(id))`: a collider of entity `id`; `Some(None)`: the terrain;
        // `None`: anything else (a ground, a capsule).
        let owner = |collider: ColliderHandle| -> Option<Option<EntityId>> {
            let found = self.world.colliders.get(collider)?;
            match found.parent() {
                Some(parent) if capsules.contains(&parent) => None,
                Some(parent) => owners.get(&parent).copied().map(Some),
                None if self.terrain == Some(collider) => Some(None),
                None => None,
            }
        };
        let mut out: Vec<Touch> = Vec::new();
        for pair in self.world.narrow_phase.contact_pairs() {
            let (Some(first), Some(second)) = (owner(pair.collider1), owner(pair.collider2)) else {
                continue;
            };
            if first.is_none() && second.is_none() {
                continue;
            }
            let Some(rigid) = pair.rigid() else {
                continue;
            };
            // The deepest of the contacts: where, and the push on the second collider there
            // (the library's manifold normal points from the first collider towards the
            // second, the way the second is pushed out of the first).
            let mut depth: f64 = f64::NEG_INFINITY;
            let mut impulse: f64 = 0.0;
            let mut deepest: Option<([f64; 3], Vector)> = None;
            for manifold in rigid.solver_manifolds() {
                for contact in &manifold.points {
                    // A contact acts when the solver gave it an impulse or the two overlap;
                    // one at a distance without an impulse is only predicted.
                    if !contact.dist.is_finite() || !contact.data.impulse.is_finite() {
                        continue;
                    }
                    let acts = contact.data.impulse > 0.0 || contact.dist <= 0.0;
                    if !acts {
                        continue;
                    }
                    impulse += contact.data.impulse;
                    if -contact.dist >= depth {
                        depth = -contact.dist;
                        deepest = self.world.colliders.get(pair.collider1).map(|collider| {
                            let world = collider.position().transform_point(contact.local_p1);
                            ([world.x, world.y, world.z], manifold.data.normal)
                        });
                    }
                }
            }
            let Some((point, push_on_second)) =
                deepest.filter(|(p, _)| p.iter().all(|v| v.is_finite()))
            else {
                continue;
            };
            // Merely touching, with the solver holding them apart: no overlap.
            let depth = depth.max(0.0);
            // The lower id first, the terrain last; the push on that one.
            let ((a, b), push_on_a) = match (first, second) {
                (Some(first), Some(second)) if first <= second => {
                    ((first, Some(second)), -push_on_second)
                }
                (Some(first), Some(second)) => ((second, Some(first)), push_on_second),
                (Some(entity), None) => ((entity, None), -push_on_second),
                (None, Some(entity)) => ((entity, None), push_on_second),
                (None, None) => continue,
            };
            let normal = unit_length([push_on_a.x, push_on_a.y, push_on_a.z]);
            if let Some(there) = out.iter_mut().find(|touch| touch.a == a && touch.b == b) {
                there.impulse_ns += impulse;
                if depth >= there.depth_m {
                    there.depth_m = depth;
                    there.point = point;
                    there.normal = normal;
                }
            } else {
                out.push(Touch {
                    a,
                    b,
                    depth_m: depth,
                    impulse_ns: impulse,
                    point,
                    normal,
                });
            }
        }
        out.sort_by_key(|touch| (touch.a, touch.b.is_none(), touch.b.map_or(0, |id| id.0)));
        out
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
                // What it meets: every layer, on the upper copy when it is too heavy for a
                // character to push ([`HIGH`]); [`Physics::set_groups`] gives it its own.
                let everywhere = Groups {
                    on: LOW,
                    with: u32::MAX,
                };
                collider = collider
                    .density(density)
                    .collision_groups(everywhere.interaction(mass_kg > CHARACTER_PUSH_MASS_KG));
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

/// A character's capsule where it stands: the shape and the pose the queries give it, from
/// its feet, its radius and the height of its posture (the radius shrinks when the posture is
/// too low to hold it, as [`Physics::place_character`] does).
fn capsule_at(feet: [f64; 3], radius: f64, height: f64) -> Option<(SharedShape, LibraryPose)> {
    let radius = radius.min(height * 0.5);
    let half_segment = height * 0.5 - radius;
    let [x, y, z] = feet;
    if ![x, y, z, radius, half_segment]
        .iter()
        .all(|v| v.is_finite())
        || radius <= 0.0
    {
        return None;
    }
    let pose = LibraryPose::from_translation(vector([x, y + height * 0.5, z]));
    Some((SharedShape::capsule_y(half_segment, radius), pose))
}

/// Where a ray meets the capsule of a character standing with its feet at `feet`, `radius`
/// wide and `height` tall, within `max_m` metres; `None` for a miss or bad input. The
/// character's layers are `groups`' concern: the simulation asks only for a character its
/// layers let a query meet.
pub fn ray_character(
    feet: [f64; 3],
    radius: f64,
    height: f64,
    origin: [f64; 3],
    direction: [f64; 3],
    max_m: f64,
) -> Option<Strike> {
    let (shape, pose) = capsule_at(feet, radius, height)?;
    let (ray, unit) = ray_of(origin, direction, max_m)?;
    let hit = shape.cast_ray_and_get_normal(&pose, &ray, max_m, true)?;
    let inside = hit.time_of_impact <= 0.0;
    Some(Strike {
        at: hit.time_of_impact,
        point: [
            origin[0] + unit[0] * hit.time_of_impact,
            origin[1] + unit[1] * hit.time_of_impact,
            origin[2] + unit[2] * hit.time_of_impact,
        ],
        normal: if inside {
            [-unit[0], -unit[1], -unit[2]]
        } else {
            unit_length([hit.normal.x, hit.normal.y, hit.normal.z])
        },
        inside,
    })
}

/// [`Physics::sweep_against`] for the capsule of a character standing at `feet`.
pub fn sweep_character(
    feet: [f64; 3],
    radius: f64,
    height: f64,
    probe: &Probe,
    pose: Pose,
    to: [f64; 3],
) -> Result<Option<Strike>, SimError> {
    let (capsule, at) = capsule_at(feet, radius, height)
        .ok_or_else(|| SimError::BadInput("the character has no finite place".to_string()))?;
    let (from, travel) = sweep_of(probe, pose, to)?;
    sweep_shape(probe, &from, travel, &*capsule, &at)
}

/// [`Physics::overlaps`] for the capsule of a character standing at `feet`.
pub fn overlaps_character(
    feet: [f64; 3],
    radius: f64,
    height: f64,
    probe: &Probe,
    pose: Pose,
) -> Result<bool, SimError> {
    probe.check()?;
    let pose = check_probe_pose(pose)?;
    let (capsule, at) = capsule_at(feet, radius, height)
        .ok_or_else(|| SimError::BadInput("the character has no finite place".to_string()))?;
    overlapping(&library_pose(pose), &*probe.shape(), &at, &*capsule)
}

/// Whether two shapes overlap: further into each other than merely touching. Asked of the
/// library's contact test, which knows every pair a query meets here (the terrain's
/// triangles included); its plain intersection test does not know the terrain.
fn overlapping(
    first: &LibraryPose,
    shape: &dyn LibraryShape,
    second: &LibraryPose,
    other: &dyn LibraryShape,
) -> Result<bool, SimError> {
    // No prediction: what is at a distance is not overlapping.
    contact(first, shape, second, other, 0.0)
        .map(|contact| contact.is_some_and(|contact| contact.dist < 0.0))
        .map_err(|_| unsupported_cast())
}

/// The first strike of a sweep of `probe` from `from` (travelling `travel`) against one shape
/// at `at`: a probe that starts inside is met at once.
fn sweep_shape(
    probe: &Probe,
    from: &LibraryPose,
    travel: Vector,
    shape: &dyn LibraryShape,
    at: &LibraryPose,
) -> Result<Option<Strike>, SimError> {
    probe.check()?;
    let way = unit_length([travel.x, travel.y, travel.z]);
    // Started inside the collider: met where it stands, at once, and the way back out is
    // the normal (the library's cast is not to be relied on for shapes that overlap).
    if overlapping(from, &*probe.shape(), at, shape)? {
        let centre = from.translation;
        return Ok(Some(Strike {
            at: 0.0,
            point: [centre.x, centre.y, centre.z],
            normal: [-way[0], -way[1], -way[2]],
            inside: true,
        }));
    }
    let options = ShapeCastOptions {
        // The whole way, as one unit of time.
        max_time_of_impact: 1.0,
        // As soon as they touch.
        stop_at_penetration: true,
        ..ShapeCastOptions::default()
    };
    let hit = cast_shapes(
        from,
        travel,
        &*probe.shape(),
        at,
        Vector::ZERO,
        shape,
        options,
    )
    .map_err(|_| unsupported_cast())?;
    let Some(hit) = hit else {
        return Ok(None);
    };
    if !hit.time_of_impact.is_finite() || !(0.0..=1.0).contains(&hit.time_of_impact) {
        return Ok(None);
    }
    // Where, on the surface of the collider it met, and the normal pointing out of it,
    // towards the probe: both in that collider's own frame.
    let point = at * hit.witness2;
    let normal = at.rotation * hit.normal2;
    let point = [point.x, point.y, point.z];
    let normal = [normal.x, normal.y, normal.z];
    if !point.iter().chain(&normal).all(|v| v.is_finite()) {
        return Ok(None);
    }
    Ok(Some(Strike {
        at: hit.time_of_impact,
        point,
        normal: unit_length(normal),
        inside: false,
    }))
}

/// The terrain's collider as [`Physics::set_terrain`] builds it: its shape, and the centre
/// of where it stands.
fn terrain_of(field: &HeightField) -> Result<(SharedShape, Vector), SimError> {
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
    Ok((SharedShape::new(shape), centre))
}

/// The collision layers of a collider: as the library holds them, with a heavy body's upper
/// copy back on the layers themselves.
fn groups_of(collider: &Collider) -> Groups {
    let groups = collider.collision_groups();
    let on = groups.memberships.bits();
    Groups {
        on: if on & LOW != 0 { on & LOW } else { on >> 16 },
        with: groups.filter.bits() & LOW,
    }
}

/// The library's pose of `pose`.
fn library_pose(pose: Pose) -> LibraryPose {
    LibraryPose::from_parts(vector(pose.position), rotation(pose.rotation))
}

/// A unit vector in the direction of `v`, which is finite and not 0.
fn unit_length(v: [f64; 3]) -> [f64; 3] {
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if length.is_finite() && length > 0.0 {
        [v[0] / length, v[1] / length, v[2] / length]
    } else {
        [0.0, 1.0, 0.0]
    }
}

/// The pose of a query's shape: every number finite, the position within the world, the
/// rotation a unit quaternion. The sentence names no entity.
fn check_probe_pose(pose: Pose) -> Result<Pose, SimError> {
    for (component, value) in COMPONENTS.into_iter().zip(pose.rotation) {
        if !value.is_finite() {
            return Err(SimError::BadInput(format!(
                "the rotation of the shape is not a unit quaternion ({component} is {value}); give \
                 (x, y, z, w) of length 1, such as (0, 0, 0, 1) for no rotation"
            )));
        }
    }
    for (axis, value) in ["x", "y", "z"].into_iter().zip(pose.position) {
        if !value.is_finite() || value.abs() > MAX_COORDINATE_M {
            return Err(SimError::BadInput(format!(
                "the position of the shape is {value} m on {axis}, and a point of a world is a \
                 finite number up to {MAX_COORDINATE_M} m from the origin; give a point within the \
                 world"
            )));
        }
    }
    let norm_squared: f64 = pose.rotation.into_iter().map(|v| v * v).sum();
    if !norm_squared.is_finite() || (norm_squared - 1.0).abs() > MAX_ROTATION_NORM_ERROR {
        return Err(SimError::BadInput(format!(
            "the rotation of the shape is not a unit quaternion (the squared length of its (x, y, \
             z, w) is {norm_squared}); give (x, y, z, w) of length 1, such as (0, 0, 0, 1) for no \
             rotation"
        )));
    }
    Ok(pose)
}

/// The library's ray of a query: `origin` along `direction` (of any length), and the unit
/// direction; `None` for bad input (a number that is not finite, a direction of 0, a reach
/// that is not above 0).
fn ray_of(origin: [f64; 3], direction: [f64; 3], max_m: f64) -> Option<(Ray, [f64; 3])> {
    if !origin.iter().chain(&direction).all(|v| v.is_finite()) || !max_m.is_finite() || max_m <= 0.0
    {
        return None;
    }
    let length =
        (direction[0] * direction[0] + direction[1] * direction[1] + direction[2] * direction[2])
            .sqrt();
    if !length.is_finite() || length <= 0.0 {
        return None;
    }
    let unit = [
        direction[0] / length,
        direction[1] / length,
        direction[2] / length,
    ];
    Some((
        Ray::new(vector(origin), Vector::new(unit[0], unit[1], unit[2])),
        unit,
    ))
}

/// The sweep of a query: the pose the probe starts at and the whole way it travels, checked.
fn sweep_of(probe: &Probe, pose: Pose, to: [f64; 3]) -> Result<(LibraryPose, Vector), SimError> {
    probe.check()?;
    let pose = check_probe_pose(pose)?;
    for (axis, value) in ["x", "y", "z"].into_iter().zip(to) {
        if !value.is_finite() || value.abs() > MAX_COORDINATE_M {
            return Err(SimError::BadInput(format!(
                "the end of the sweep is {value} m on {axis}, and a point of a world is a finite \
                 number up to {MAX_COORDINATE_M} m from the origin; give a point within the world"
            )));
        }
    }
    let travel = [
        to[0] - pose.position[0],
        to[1] - pose.position[1],
        to[2] - pose.position[2],
    ];
    let length = (travel[0] * travel[0] + travel[1] * travel[1] + travel[2] * travel[2]).sqrt();
    // A way shorter than this is no way: the shape would stand still.
    if !length.is_finite() || length <= MAX_COORDINATE_M * f64::EPSILON {
        return Err(SimError::BadInput(
            "`from` and `to` are the same point, so the shape would not move; give two different \
             points"
                .to_string(),
        ));
    }
    Ok((library_pose(pose), vector(travel)))
}

/// The sentence for a pair of shapes the library has no test for.
fn unsupported_cast() -> SimError {
    SimError::BadInput(
        "the library has no test for this shape against that collider; give a box, a sphere \
         or a capsule"
            .to_string(),
    )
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

/// One size of a query's shape: a finite number of metres, greater than 0 and no larger than
/// the world. The sentence names no entity.
fn check_probe_length(field: &str, value: f64) -> Result<f64, SimError> {
    if !value.is_finite() {
        return Err(SimError::BadInput(format!(
            "the {field} of the shape is not a finite number ({value}); give metres"
        )));
    }
    if value <= 0.0 {
        return Err(SimError::BadInput(format!(
            "the {field} of the shape is {value} m, and it must be greater than 0"
        )));
    }
    if value > MAX_COORDINATE_M {
        return Err(SimError::BadInput(format!(
            "the {field} of the shape is {value} m, and nothing in a world is larger than {MAX_COORDINATE_M} m; give a smaller one"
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
