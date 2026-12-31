//! The physics adapter: the rigid-body library behind one type (AGENTS.md rule 19,
//! `docs/design/physics.md`).
//!
//! This file, with its submodule `blocks`, is the only one that names the library, `rapier3d_f64`, as only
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
//! - **Convex decomposition** ([`decompose`]): the convex parts of a mesh, found by the
//!   library's own V-HACD (a port of K. Mamou's *Volumetric Hierarchical Approximate Convex
//!   Decomposition*, already inside the pinned `parry3d_f64`, so no dependency is added). A
//!   body of a model with the `decomposed` collider is one rigid body with one collider per
//!   part ([`Shape::Decomposed`]), so a crate keeps its hollow where the hull of its mesh had
//!   a lid over it.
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
//! - **Joints** ([`Physics::set_joint`]): what holds a dynamic body to another, or to the
//!   world. The joint's own entity is the library's second body and the other (or the world)
//!   its first, so the library counts a hinge's angle, a slider's offset and a motor's turn
//!   as the entity's relative to what holds it. A joint is made satisfied where the bodies
//!   stand ([`JointSpec`]); the library has no joint to the world in this version, so the
//!   world is one fixed body at the origin of the physics world, made when a joint to the
//!   world is, that every such joint holds on to. Its limits, its motor and the impulse it
//!   carried are the library's own.
//! - **Vehicles** ([`Physics::sync_vehicle`], [`Physics::step_vehicles`]): the engine's own
//!   wheel model ([`crate::vehicle_dynamics`]), one per vehicle, over a body that exists
//!   already; the library's ray-cast controller was retired on 2026-12-04. The adapter casts
//!   each wheel down from where the component hangs it (a ray for a wheel without a tyre,
//!   the tyre's cylinder for one with), hands the planes it met and the body as it stands to
//!   the model, and the model steps the wheels with a copy of the body; what a driver asks is
//!   [`VehicleInput`], given at every step. The model runs after the library's step of a
//!   tick, so its casts meet a world that is up to date; the force and the torque the wheels
//!   gave on average are held on the body over the next step, and a landing is lent to it
//!   for that step so that it comes out where the copy did ([`crate::vehicle_dynamics::landing`]).
//!   The adapter adds the rolling resistance and the drag of the air, and keeps a body on its
//!   springs awake.
//! - **Water** ([`Physics::drift`]): the flow of a water area carries a rigid body in it, as a
//!   drag towards the flow's velocity: an impulse before the step, in the simulation's order
//!   ([`crate::water`] docs, *Flow*). Nothing floats a body: the water pushes, the bed holds.
//! - **The work** ([`Work`], [`Physics::last_work`]): what the last step did, counted where a
//!   clock cannot be read (AGENTS.md rule 18): the dynamic bodies awake and asleep, the contact
//!   pairs the narrow phase holds and those that touch, the joints solved and the wheel casts
//!   made.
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

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt;

use gamecraft_math::glam::DMat3;
use gamecraft_math::{DQuat, DVec3, Portable, StateHasher, deg_to_rad, rad_to_deg};
use gamecraft_world::Character;
use gamecraft_world::ConvexHull;
use gamecraft_world::Decompose;
use gamecraft_world::Deformation;
use gamecraft_world::Entity;
use gamecraft_world::EntityId;
use gamecraft_world::HeightField;
use gamecraft_world::SoftGround;
use gamecraft_world::Soil;
use gamecraft_world::Surface;
use gamecraft_world::TriMesh;
use gamecraft_world::World;
use gamecraft_world::hull::HULL_PLANE_TOLERANCE;
use gamecraft_world::limits::{
    BODY_CENTRE_BEYOND_BOUNDS_MAX_M, BODY_CENTRE_OFFSET_MAX_M, BODY_MASS_MAX_KG, BODY_MASS_MIN_KG,
    DECOMPOSE_PARTS_MAX, DECOMPOSE_TRIANGLES_MAX, JOINT_AXIS_UNIT_ERROR, MAX_COORDINATE_M,
    VEHICLE_DRAG_MAX, VEHICLE_FORCE_MAX_N, VEHICLE_MAX_STEER_LIMIT_DEG, VEHICLE_WHEELS_MAX,
    WHEEL_DAMPING_MAX, WHEEL_FRICTION_SLIP_MAX, WHEEL_RADIUS_MAX_M, WHEEL_RADIUS_MIN_M,
    WHEEL_STIFFNESS_MAX, WHEEL_SUSPENSION_MAX_M, WHEEL_SUSPENSION_MIN_M,
};
use gamecraft_world::loose_share;
use gamecraft_world::trimesh::MAX_MESH_TRIANGLES as MAX_FIXED_MESH_TRIANGLES;
use gamecraft_world::trimesh::MAX_MODEL_TRIANGLES as MAX_FIXED_MODEL_TRIANGLES;

use crate::compaction::{Compaction, ROLLED_M as COMPACT_ROLLED_M};
use rapier::dynamics::{
    GenericJoint, ImpulseJoint, ImpulseJointHandle, ImpulseJointSet, JointAxesMask, JointAxis,
    MotorModel, RigidBody, RigidBodyActivation, RigidBodyBuilder, RigidBodyHandle, RigidBodySet,
};
use rapier::geometry::InteractionTestMode;
use rapier::geometry::{
    Array2, Collider, ColliderBuilder, ColliderHandle, Group, HeightField as LibraryHeightField,
    HeightFieldCellStatus, HeightFieldFlags, InteractionGroups, Ray, RayCast, SharedShape,
    TriMeshFlags,
};
use rapier::math::{Pose as LibraryPose, Rotation, Vector};
use rapier::parry::bounding_volume::Aabb;
use rapier::parry::bounding_volume::BoundingVolume;
use rapier::parry::partitioning::{BvhNode, TraversalAction};
use rapier::parry::query::{DefaultQueryDispatcher, QueryDispatcher};
use rapier::parry::query::{ShapeCastOptions, cast_shapes, contact};
use rapier::parry::shape::Shape as LibraryShape;
use rapier::parry::shape::{ConvexPolyhedron, TriMesh as LibraryTriMesh, Triangle};
use rapier::parry::transformation::vhacd::{VHACD, VHACDParameters};
use rapier::pipeline::QueryPipeline;
use rapier::pipeline::{PhysicsWorld, QueryFilter};
use rapier3d_f64 as rapier;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub(crate) mod blocks;

use crate::chain::{self, Felt, Freedom};
use crate::drivetrain::DrivetrainTick;
use crate::runoff::Runoff;
use crate::ruts::Ruts;
use crate::seats::BodyPlace;
use crate::stance::Posture;
use crate::vehicle_damage::{
    FLAT_DRAG_SHARE, FLAT_GRIP_SHARE, FLAT_RADIUS_SHARE, VehicleDamage, ZoneCard, ZoneHealth,
    ZoneRead,
};
use crate::vehicle_dynamics::{
    Chassis, ContactPlane, Dynamics, Gives, LOCKED_SLIDE_MIN_MPS, Landing, LooseStand, ModelError,
    Place, STOP_RATIO, SoftStand, SteeringAsk, TyreAsk, TyreModel, VehicleModel, VehicleTick,
    WheelDynamic, WheelFrame, WheelTick, landing, mat_inverse, mat_vec, wheel_frame,
};

use crate::{DT, GRAVITY_MPS2, SimError, TICK_HZ};

/// The mark of what a vehicle's drivetrain keeps, in the state hash.
const HASH_MARK_DRIVETRAIN: u64 = 0xD81E_7A11_D0A1_FF01;
/// The mark of a vehicle's steering angle (`vehicle.steering`), hashed only while it has one.
const HASH_MARK_STEERING: u64 = 0x57EE_2121_5EE2_0001;
/// The mark of what a vehicle's wheels keep of soft ground, in the state hash.
const HASH_MARK_SOFT_GROUND: u64 = 0x50F7_62D0_D15A_1704;
/// The mark of where a vehicle's held tyres reckon it stands ([`Dynamics::place`]), in the
/// state hash.
const HASH_MARK_HELD_TYRES: u64 = 0x8E1D_7B2E_57A7_0001;
/// ... and before how a chassis with jointed bodies went in the last step ([`Went`]).
const HASH_MARK_WENT: u64 = 0x3E27_5A1D_9C04_0001;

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

thread_local! {
    /// Walks over every body of a physics world on this thread.
    static BODY_WALKS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Triangles of meshes the shape tests of this thread looked at since it started
    /// ([`mesh_overlaps`]).
    static MESH_TRIANGLES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Of those, the ones asked of the library's contact test: the others lie clear of the
    /// probe by their bounds or by their plane, and were left out.
    static MESH_ASKS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Nodes of the meshes' trees the shape tests of this thread visited since it started.
    static MESH_NODES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Tests only: the meshes asked as the library asks one for a contact, every triangle
    /// in the probe's bounds for the deepest, as every test did before 2026-12-27. Built
    /// with the tests of the crate and with the `profile` feature, which the tests of a
    /// measurement build with; never in a release.
    #[cfg(any(test, feature = "profile"))]
    static EVERY_TRIANGLE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// How many times something walked over every body of a physics world on this thread since
/// it started: every entity with a collider has a body, fixed or dynamic, so a walk costs in
/// proportion to the world and not to what moves in it. A measure for tests that assert a
/// tick and a state hash cost what moves (AGENTS.md rule 18). It never affects a world and
/// is not part of any state.
pub fn body_walks() -> u64 {
    BODY_WALKS.with(std::cell::Cell::get)
}

/// How many triangles of meshes the shape tests of this thread looked at since it started
/// ([`Physics::overlaps`] and its kin, against a triangle mesh): every triangle whose bounds
/// meet the probe's ([`mesh_overlaps`]). A measure for tests that assert a test costs what it
/// answers and not what stands beside it (AGENTS.md rule 18). It never affects a world and is
/// not part of any state.
pub fn mesh_triangles_looked() -> u64 {
    MESH_TRIANGLES.with(std::cell::Cell::get)
}

/// How many of the triangles the shape tests looked at were asked of the library's contact
/// test ([`mesh_triangles_looked`]): the others were left out, clear of the probe.
pub fn mesh_triangles_asked() -> u64 {
    MESH_ASKS.with(std::cell::Cell::get)
}

/// How many nodes of the meshes' trees the shape tests of this thread visited since it
/// started ([`mesh_triangles_looked`]).
pub fn mesh_nodes_visited() -> u64 {
    MESH_NODES.with(std::cell::Cell::get)
}

/// Tests only: whether from now on a shape test asks a mesh as the library asks one for a
/// contact, every triangle in the probe's bounds for the deepest (`true`), or walks it for
/// the first triangle that overlaps, as the simulation does (`false`). The way of the library
/// is the one every test had before 2026-12-27, kept for the tests that compare the two.
#[cfg(any(test, feature = "profile"))]
pub fn ask_every_triangle(every: bool) {
    EVERY_TRIANGLE.with(|cell| cell.set(every));
}

/// Whether a shape test asks every triangle of a mesh ([`ask_every_triangle`]); never, outside
/// the tests.
#[cfg(any(test, feature = "profile"))]
fn every_triangle() -> bool {
    EVERY_TRIANGLE.with(std::cell::Cell::get)
}

#[cfg(not(any(test, feature = "profile")))]
fn every_triangle() -> bool {
    false
}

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

    /// Whether every number of the velocity is finite.
    pub fn is_finite(&self) -> bool {
        self.linear
            .iter()
            .chain(&self.angular)
            .all(|v| v.is_finite())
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

/// A collider mounted on a body besides its own ([`Physics::add_dynamic_mounted`],
/// [`Physics::add_fixed_cuboids_mounted`]): what an attachment of the entity's model declares
/// ([`gamecraft_world::AttachmentCollider`]), in the entity's frame. It collides as the body
/// does, and on a dynamic body what it weighs is the body's: the library adds the mass
/// properties of every collider to those of the body, so the body's mass and its centre of
/// mass are those of the whole, and a body with a heavy rack on top tips as that rack makes
/// it. A query that meets one says which it met ([`Strike::mounted`]): counted from 0 as
/// they were given.
#[derive(Clone, Debug, PartialEq)]
pub struct Mounted {
    /// Where the box's centre is and how it is turned: in the body's frame, a unit quaternion
    /// `(x, y, z, w)`.
    pub pose: Pose,
    /// Half the box's extents along its own axes, metres.
    pub half: [f64; 3],
    /// How much it weighs, kilograms: from 0 (a box that only collides) to the most a body
    /// weighs. A fixed collider's weighs nothing.
    pub mass_kg: f64,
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

    /// On no layer, colliding with nothing: what a body in a character's hands has while it
    /// is there ([`Physics::hold`]).
    pub const NONE: Groups = Groups { on: 0, with: 0 };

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

/// Most colliders a body carries besides its own ([`Physics::add_dynamic_mounted`]): what a
/// [`Strike`] counts them by fits.
const MAX_MOUNTED: usize = 64;

/// The error of the mounted collider `n` of a body, saying which: counted from 0, as the
/// body was given them.
fn mounted_box(n: usize, e: SimError) -> SimError {
    match e {
        SimError::BadInput(sentence) => {
            SimError::BadInput(format!("mounted collider {n}: {sentence}"))
        }
        other => other,
    }
}

/// The mass of a collider mounted on a body: a finite number of kilograms, 0 (it only
/// collides) up to the most a body weighs.
fn check_mounted_mass(id: EntityId, mass_kg: f64) -> Result<f64, SimError> {
    if !mass_kg.is_finite() {
        return Err(not_finite(
            id,
            "mass",
            mass_kg,
            "the mounted collider's mass in kilograms",
        ));
    }
    if !(0.0..=BODY_MASS_MAX_KG).contains(&mass_kg) {
        return Err(SimError::BadInput(format!(
            "the mass of a collider mounted on entity {id} is {mass_kg} kg, and such a collider has from 0 to {BODY_MASS_MAX_KG} kg; give its mass in kilograms within that range"
        )));
    }
    Ok(mass_kg)
}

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
    /// Shapes, each with the place it stands at: the cuboids of a model's collider, the
    /// convex hulls of one with the `convex` collider, or the triangle meshes of one with the
    /// `trimesh` collider, on the world axes at the origin of the fixed body they share; the
    /// first `own` are the entity's own and the rest those mounted on it ([`Mounted`]).
    Boxes {
        /// The shapes and where they stand.
        boxes: Vec<(SharedShape, LibraryPose)>,
        /// How many of them are the entity's own.
        own: usize,
    },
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

    /// The surface of a prism, the triangles of `mesh` in the frame of `pose`; `None` for a
    /// mesh the library refuses (one without a triangle).
    pub(crate) fn prism(pose: Pose, mesh: &gamecraft_world::prism::PrismMesh) -> Standing {
        Standing::One {
            shape: mesh_shared(mesh),
            at: library_pose(pose),
        }
    }

    /// The hulls of a model's `convex` collider, each where it is on the world axes, and
    /// after them the boxes mounted on it, each where its pose puts it: as
    /// [`Physics::add_fixed_hulls`] inserts them.
    pub(crate) fn hulls(hulls: &[ConvexHull], mounted: &[(Pose, [f64; 3])]) -> Standing {
        Standing::Boxes {
            boxes: hulls
                .iter()
                .map(|hull| (hull_shared(hull), LibraryPose::identity()))
                .chain(mounted.iter().map(|(pose, half)| {
                    (
                        SharedShape::cuboid(half[0], half[1], half[2]),
                        library_pose(*pose),
                    )
                }))
                .collect(),
            own: hulls.len(),
        }
    }

    /// The triangles of a model's `trimesh` collider, each where it is on the world axes, and
    /// after them the boxes mounted on it, each where its pose puts it: as
    /// [`Physics::add_fixed_meshes`] inserts them.
    pub(crate) fn meshes(meshes: &[TriMesh], mounted: &[(Pose, [f64; 3])]) -> Standing {
        Standing::Boxes {
            boxes: meshes
                .iter()
                .map(|mesh| (mesh_shared_of(mesh), LibraryPose::identity()))
                .chain(mounted.iter().map(|(pose, half)| {
                    (
                        SharedShape::cuboid(half[0], half[1], half[2]),
                        library_pose(*pose),
                    )
                }))
                .collect(),
            own: meshes.len(),
        }
    }

    /// The cuboids of a model's collider, each with its centre at its `pose` and its half
    /// extents.
    pub(crate) fn boxes(boxes: &[(Pose, [f64; 3])], own: usize) -> Standing {
        Standing::Boxes {
            boxes: boxes
                .iter()
                .map(|(pose, half)| {
                    (
                        SharedShape::cuboid(half[0], half[1], half[2]),
                        library_pose(*pose),
                    )
                })
                .collect(),
            own: own.min(boxes.len()),
        }
    }

    /// The shapes with the places they stand at, each with the number of the mounted
    /// collider it is ([`Strike::mounted`]), `None` for the entity's own.
    fn parts(&self) -> Vec<(Part<'_>, Option<u16>)> {
        match self {
            Standing::One { shape, at } => vec![((&**shape, *at), None)],
            Standing::Boxes { boxes, own } => boxes
                .iter()
                .enumerate()
                .map(|(n, (shape, at))| {
                    (
                        (&**shape, *at),
                        // Lazy: the difference is not one to take for the entity's own.
                        (n >= *own).then(|| u16::try_from(n - *own).unwrap_or(u16::MAX)),
                    )
                })
                .collect(),
        }
    }
}

/// The library's shape of a prism's surface, at its own origin.
fn mesh_shared(mesh: &gamecraft_world::prism::PrismMesh) -> SharedShape {
    mesh_collider(mesh)
        .map(|collider| collider.shared_shape().clone())
        // The library refused the mesh: a ball of no radius meets nothing.
        .unwrap_or_else(|_| SharedShape::ball(0.0))
}

/// The library's shape of a model's collision mesh (a `trimesh` collider), at its own
/// origin; one the library refuses is a ball of no radius, which meets nothing (the checks
/// before an insertion let none such get here).
fn mesh_shared_of(mesh: &TriMesh) -> SharedShape {
    mended_collider(&mesh.positions, &mesh.indices, "the mesh")
        .map(|collider| collider.shared_shape().clone())
        .unwrap_or_else(|_| SharedShape::ball(0.0))
}

/// How the library takes a model's collision mesh (a `trimesh` collider): met from both sides,
/// and with the edges its triangles share mended (its `FIX_INTERNAL_EDGES_TWO_SIDED`). The
/// contact at such an edge takes both faces into account, so a ball thrown at a wall near the
/// seam of two of its triangles is not deflected up it, and one rolling over a floor of
/// triangles does not catch on their seams. To find those edges the library merges corners at
/// the same place, the first of each in the order of the triangles: the same mesh gives the
/// same collider on every run.
const MODEL_MESH_FLAGS: TriMeshFlags = TriMeshFlags::FIX_INTERNAL_EDGES_TWO_SIDED;

/// The library's collider of the triangles `indices` join in `positions` as a model's
/// collision mesh ([`MODEL_MESH_FLAGS`]); `Err` with the sentence, naming `what` it is, when
/// the library refuses them.
fn mended_collider(
    positions: &[[f64; 3]],
    indices: &[u32],
    what: &str,
) -> Result<Collider, SimError> {
    let points: Vec<Vector> = positions.iter().map(|v| vector(*v)).collect();
    let mut triangles = Vec::with_capacity(indices.len() / 3);
    for [a, b, c] in indices.as_chunks::<3>().0 {
        triangles.push([*a, *b, *c]);
    }
    ColliderBuilder::trimesh_with_flags(points, triangles, MODEL_MESH_FLAGS)
        .map(|collider| collider.build())
        .map_err(|e| SimError::BadInput(format!("{what} was refused: {e}")))
}

/// The library's collider of a prism's surface, at its own origin; `Err` with the sentence
/// when the library refuses it.
fn mesh_collider(mesh: &gamecraft_world::prism::PrismMesh) -> Result<Collider, SimError> {
    triangles_collider(&mesh.positions, &mesh.indices, "the surface")
}

/// The library's collider of the triangles `indices` join in `positions`, three per
/// triangle, at their own origin, as the library's own default triangle mesh (as a prism's
/// surface and the physics spike's ground are: met from both sides); `Err` with the
/// sentence, naming `what` it is, when the library refuses them.
fn triangles_collider(
    positions: &[[f64; 3]],
    indices: &[u32],
    what: &str,
) -> Result<Collider, SimError> {
    let points: Vec<Vector> = positions.iter().map(|v| vector(*v)).collect();
    let mut triangles = Vec::with_capacity(indices.len() / 3);
    for [a, b, c] in indices.as_chunks::<3>().0 {
        triangles.push([*a, *b, *c]);
    }
    ColliderBuilder::trimesh(points, triangles)
        .map(|collider| collider.build())
        .map_err(|e| SimError::BadInput(format!("{what} was refused: {e}")))
}

/// Checks the collision mesh `n` of entity `id` as a fixed collider: at least one triangle and
/// no more than [`gamecraft_world::trimesh::MAX_MESH_TRIANGLES`], every vertex a finite
/// number and every triangle naming three vertices that exist; `Err` with the sentence, naming
/// the entity and the mesh.
fn check_mesh(id: EntityId, n: usize, mesh: &TriMesh) -> Result<(), SimError> {
    let at = |what: String| SimError::BadInput(format!("collision mesh {n} of entity {id} {what}"));
    if mesh.triangle_count() == 0 {
        return Err(at(
            "has no triangles; a fixed collider needs at least one".to_string()
        ));
    }
    if mesh.triangle_count() > MAX_FIXED_MESH_TRIANGLES {
        return Err(at(format!(
            "has {} triangles, and the most is {MAX_FIXED_MESH_TRIANGLES}; give the model \
             a file with fewer triangles in that collision mesh",
            mesh.triangle_count()
        )));
    }
    for (v, vertex) in mesh.positions.iter().enumerate() {
        for (component, value) in COMPONENTS.into_iter().zip(*vertex) {
            if !value.is_finite() {
                return Err(at(format!(
                    "has a vertex {v} that is not a finite number ({component} is {value}); \
                     give metres"
                )));
            }
        }
    }
    let last = mesh.positions.len().saturating_sub(1);
    for (t, triangle) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
        for vertex in triangle {
            if (*vertex as usize) > last {
                return Err(at(format!(
                    "names a vertex {vertex} in triangle {t}, which does not exist: the mesh \
                     has {} vertices, 0 to {last}",
                    mesh.positions.len()
                )));
            }
        }
    }
    Ok(())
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
    /// The collider met was one mounted on the entity besides its own ([`Mounted`]): which
    /// one, counted from 0 as they were given, which is the order of the attachments of the
    /// entity's model that declare a collider ([`crate::Sim::attachment_path`] names it).
    /// `None` for the entity's own collider.
    pub mounted: Option<u16>,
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
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// A box: half its extents along its own x, y and z, metres.
    Cuboid {
        /// Half the extents, metres, each above 0.
        half: [f64; 3],
    },
    /// The convex hull of a model's mesh ([`gamecraft_world::ConvexHull`]): its corners in the
    /// body's frame, its base at the origin, joined by its triangles each facing out. A
    /// body's shape only (a fixed model's hulls are met through [`Physics::add_fixed_hulls`]).
    Convex {
        /// The hull.
        hull: Arc<ConvexHull>,
    },
    /// The convex parts of a model's meshes with the `decomposed` collider
    /// ([`gamecraft_world::ConvexHull`], one per part): their corners in the body's frame,
    /// its base at the origin. A body's shape only; the library holds it as one collider per
    /// part, all on the one rigid body, each of the same density, so the body weighs what it
    /// should and its centre of mass is that of the whole.
    Decomposed {
        /// The parts, in the order the world gives them.
        hulls: Arc<[ConvexHull]>,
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
    /// document's check of that mass takes it from there too, so they agree to the bit. A
    /// hull's is its own ([`ConvexHull::volume_m3`]); a decomposed model's is the sum of its
    /// parts', in their order.
    pub fn volume_m3(&self) -> f64 {
        match self {
            Shape::Convex { hull } => hull.volume_m3(),
            Shape::Decomposed { hulls } => hulls.iter().map(ConvexHull::volume_m3).sum(),
            Shape::Cuboid { half } => {
                gamecraft_world::ShapeCollider::Cuboid { half: *half }.volume_m3()
            }
            Shape::Ball { radius } => {
                gamecraft_world::ShapeCollider::Ball { radius: *radius }.volume_m3()
            }
            Shape::Cylinder {
                half_height,
                radius,
            } => gamecraft_world::ShapeCollider::Cylinder {
                half_height: *half_height,
                radius: *radius,
            }
            .volume_m3(),
        }
    }

    /// The library's shape, at its own origin. A hull the library refuses is a ball of no
    /// radius: [`Self::check`] lets none such get here, so this meets nothing only in a
    /// world that was not checked. Of a decomposed model, which is never one collider, the
    /// first part's.
    fn shared(&self) -> SharedShape {
        match self {
            Shape::Convex { hull } => hull_shared(hull),
            Shape::Decomposed { hulls } => hulls
                .first()
                .map_or_else(|| SharedShape::ball(0.0), hull_shared),
            Shape::Cuboid { half: [hx, hy, hz] } => SharedShape::cuboid(*hx, *hy, *hz),
            Shape::Ball { radius } => SharedShape::ball(*radius),
            Shape::Cylinder {
                half_height,
                radius,
            } => SharedShape::cylinder(*half_height, *radius),
        }
    }

    /// The library's collider of this shape, at its own origin.
    fn collider(&self) -> ColliderBuilder {
        match self {
            Shape::Convex { hull } => hull_collider(hull),
            Shape::Decomposed { hulls } => hulls
                .first()
                .map_or_else(|| ColliderBuilder::ball(0.0), hull_collider),
            Shape::Cuboid { half: [hx, hy, hz] } => ColliderBuilder::cuboid(*hx, *hy, *hz),
            Shape::Ball { radius } => ColliderBuilder::ball(*radius),
            Shape::Cylinder {
                half_height,
                radius,
            } => ColliderBuilder::cylinder(*half_height, *radius),
        }
    }

    /// How many colliders of its own the shape puts on a body: one, or one per convex part
    /// of a decomposed model ([`Self::colliders`]).
    fn own_count(&self) -> usize {
        match self {
            Shape::Decomposed { hulls } => hulls.len(),
            _ => 1,
        }
    }

    /// The library's colliders of this shape, each at `at`: one, or one per convex part of a
    /// decomposed model.
    fn colliders(&self, at: [f64; 3]) -> Vec<ColliderBuilder> {
        match self {
            Shape::Decomposed { hulls } => hulls
                .iter()
                .map(|hull| hull_collider(hull).translation(vector(at)))
                .collect(),
            _ => vec![self.collider().translation(vector(at))],
        }
    }

    /// The sizes of the shape, each checked: finite, within its range and above 0.
    fn check(&self, id: EntityId) -> Result<(), SimError> {
        match self {
            Shape::Convex { hull } => check_hull(id, hull),
            Shape::Decomposed { hulls } => {
                if hulls.is_empty() {
                    return Err(SimError::BadInput(format!(
                        "entity {id} has a decomposed collider without a part; give the model \
                         another collider"
                    )));
                }
                for hull in hulls.iter() {
                    check_hull(id, hull)?;
                }
                Ok(())
            }
            Shape::Cuboid { half } => check_half_extents(id, *half).map(|_| ()),
            Shape::Ball { radius } => check_radius(id, *radius).map(|_| ()),
            Shape::Cylinder {
                half_height,
                radius,
            } => {
                check_length(
                    id,
                    "half height",
                    *half_height,
                    "half the cylinder's height in metres",
                )?;
                check_radius(id, *radius).map(|_| ())
            }
        }
    }
}

/// Whether a hull can be the collider of entity `id` ([`Shape::Convex`],
/// [`Physics::add_fixed_hulls`]): valid ([`ConvexHull::is_valid`]), of a volume, and with
/// every corner within [`MAX_COORDINATE_M`] of where it stands. The sentence says which.
fn check_hull(id: EntityId, hull: &ConvexHull) -> Result<(), SimError> {
    if !hull.is_valid() {
        return Err(SimError::BadInput(format!(
            "entity {id} has a convex hull for its collider that is not one: it needs four \
             corners or more and triangles that close around them; give the model another \
             collider, or give the asset a mesh with a volume"
        )));
    }
    if !hull.volume_m3().is_finite() || hull.volume_m3() <= 0.0 {
        return Err(SimError::BadInput(format!(
            "entity {id} has a convex hull for its collider without a volume ({} m3); give \
             the model another collider, or give the asset a mesh with a volume",
            hull.volume_m3()
        )));
    }
    for (n, point) in hull.points().iter().enumerate() {
        for (component, value) in COMPONENTS.into_iter().zip(*point) {
            if value.abs() > MAX_COORDINATE_M {
                return Err(SimError::BadInput(format!(
                    "corner {n} of the convex hull of entity {id} is at {component} = {value} \
                     m, and the most is {MAX_COORDINATE_M} m from where it stands; give a \
                     smaller mesh"
                )));
            }
        }
    }
    Ok(())
}

/// The library's convex polyhedron of a hull, at its own origin: its corners and its
/// triangles (which are convex and closed, by [`ConvexHull::is_valid`]). The library refuses
/// a mesh it cannot close (a t-junction, two corners of a triangle the same); the hulls here
/// come from one builder that never makes those, so a refusal is a ball of no radius meeting
/// nothing, as [`mesh_shared`] has it.
fn hull_polyhedron(hull: &ConvexHull) -> Option<ConvexPolyhedron> {
    let points: Vec<Vector> = hull.points().iter().map(|v| vector(*v)).collect();
    ConvexPolyhedron::from_convex_mesh(points, hull.faces())
}

/// The library's shape of a hull, at its own origin ([`hull_polyhedron`]).
fn hull_shared(hull: &ConvexHull) -> SharedShape {
    hull_polyhedron(hull).map_or_else(|| SharedShape::ball(0.0), SharedShape::new)
}

/// The library's collider of a hull, at its own origin ([`hull_polyhedron`]).
fn hull_collider(hull: &ConvexHull) -> ColliderBuilder {
    ColliderBuilder::new(hull_shared(hull))
}

/// Why a collision mesh has no convex parts ([`decompose`]): a sentence each, to be joined
/// to the mesh's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecomposeError {
    /// Not a mesh: no triangle, a vertex that is not a finite number, or a triangle naming a
    /// vertex that does not exist.
    NotAMesh,
    /// More triangles than [`DECOMPOSE_TRIANGLES_MAX`]: how many there are.
    TooManyTriangles(usize),
    /// Every corner lies in one plane (a sheet, a quad): it has no inside for a body to be.
    Flat,
    /// A corner farther from where the mesh stands than [`MAX_COORDINATE_M`].
    TooLarge,
    /// No part with a volume came of it.
    NoParts,
    /// The library panicked while splitting it: a bug of the library's, caught here so that
    /// the world goes on and the model collides as its box.
    Refused,
}

impl fmt::Display for DecomposeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DecomposeError::NotAMesh => write!(
                f,
                "it has no triangle, a vertex that is not a finite number, or a triangle \
                 naming a vertex that does not exist"
            ),
            DecomposeError::TooManyTriangles(n) => write!(
                f,
                "it has {n} triangles, and a mesh is split into convex parts only up to \
                 {DECOMPOSE_TRIANGLES_MAX}; give the asset a simpler collision mesh"
            ),
            DecomposeError::Flat => write!(
                f,
                "every corner of it lies in one plane, so it has no inside for a body to be; \
                 give it a thickness, or the model the `convex` or `box` collider"
            ),
            DecomposeError::TooLarge => write!(
                f,
                "a corner of it is farther than {MAX_COORDINATE_M} m from where it stands; \
                 give a smaller mesh"
            ),
            DecomposeError::NoParts | DecomposeError::Refused => write!(
                f,
                "no convex part with a volume came of it; give the model another collider, \
                 such as `convex` or `box`"
            ),
        }
    }
}

/// The eight corners of a voxel, each half a voxel off its centre.
const VOXEL_CORNERS: [[f64; 3]; 8] = [
    [-0.5, -0.5, -0.5],
    [0.5, -0.5, -0.5],
    [0.5, 0.5, -0.5],
    [-0.5, 0.5, -0.5],
    [-0.5, -0.5, 0.5],
    [0.5, -0.5, 0.5],
    [0.5, 0.5, 0.5],
    [-0.5, 0.5, 0.5],
];

/// How many neighbours of the smallest part are tried when parts are merged down to the cap.
const MERGE_NEIGHBOURS: usize = 8;

/// How much more volume than a part's hull its box may have for the part to be given as that
/// box ([`boxed`]): a sixth. The steps and slopes are a voxel on parts of five voxels and
/// more, on two sides at once in a crate's corner piece: a seventh of its box there. A
/// cylinder fills three quarters of its box and an L with a notch a third deep three
/// quarters too: both keep their hull.
const BOX_SLACK: f64 = 1.0 / 6.0;

/// The number of hulls the library is asked for, which only sets how deep it cuts: twice the
/// most parts a model may name, so a tree has at most 128 leaves however few parts are
/// wanted, and a part is left whole only once it is nearly convex.
const TREE_HULLS: u32 = 2 * DECOMPOSE_PARTS_MAX;

/// The convex parts of `mesh`, in its own axes, for the body of a model with the
/// `decomposed` collider. The mesh's triangles are voxelised on a grid of the resolution
/// along the longest side and split by planes until every part is nearly convex, in a tree
/// of at most [`TREE_HULLS`] leaves whatever the cap is (so a crate comes apart into its
/// floor and its walls before anything is merged); then there is one hull per leaf, of the
/// corners of its surface voxels, built by the engine's own quickhull. Over the cap, the
/// smallest part is merged into the neighbour it fits best, the one whose hull with it adds
/// the least volume, until there are `max_parts`: two halves of a wall go back together
/// before a part grows into a hollow. Lastly a part that is a box but for the steps and
/// slopes of a voxel the split leaves between a floor and the walls on it (its box adds at
/// most a sixth to its volume, [`BOX_SLACK`]) is given as its box: the library met a crate
/// of such bevelled hulls with a tilt when it landed, and sank it to one side, where the
/// same parts as boxes land flat ([`boxed`]). Nearly convex is the library's own measure, the hull
/// of a part's voxels against the voxels it holds, taken over every corner: exact for what
/// has flat faces, so a box is one part at once. A rounded surface always stands a little
/// proud of its voxels, so a ball or a tube is cut down the whole tree and merged back to
/// the cap: several parts where one would do, each a little larger than its share.
///
/// The split is the library's V-HACD (its port of Mamou's *Volumetric Hierarchical
/// Approximate Convex Decomposition*), which is why this lives in the adapter. The same mesh
/// and the same settings give the same parts on every run and on every platform: the
/// triangles are sorted before they are handed over and the winding is not read, the
/// decomposition is arithmetic on the grid in a fixed order (no hash map and no thread, and
/// every function beyond the four operations through the library's own `libm`, as the rest
/// of the physics), and each hull is built by a quickhull that sorts its points. A mesh that
/// could not be split is refused by the same arithmetic before anything is computed: not a
/// mesh, more triangles than the cap, flat, or with a corner too far from where it stands
/// ([`DecomposeError`]). The library is not written under the golden rules (its convex hull
/// asserts on a set it did not expect), so a panic of its own is caught and is a
/// [`DecomposeError::Refused`]: the model then collides as its box and `sim.state` says why.
///
/// What it costs (AGENTS.md, rule 18): voxels proportional to the cube of the resolution
/// (66 by 66 by 66 at the most), for every node of a tree of at most seven levels a few
/// passes over the node's voxels per cutting plane tried (about fifty), and one hull per
/// leaf. Found once for an asset and a group of settings, when a model of it first takes the
/// collider.
pub fn decompose(mesh: &TriMesh, settings: Decompose) -> Result<Vec<ConvexHull>, DecomposeError> {
    let (resolution, max_parts) = settings.resolved();
    if !mesh.is_valid() {
        return Err(DecomposeError::NotAMesh);
    }
    let triangles = mesh.triangle_count();
    if triangles > DECOMPOSE_TRIANGLES_MAX {
        return Err(DecomposeError::TooManyTriangles(triangles));
    }
    let Some(bounds) = mesh.bounds() else {
        return Err(DecomposeError::NotAMesh);
    };
    let mut sides = [0.0; 3];
    for (side, (low, high)) in sides.iter_mut().zip(bounds.min.iter().zip(&bounds.max)) {
        *side = high - low;
        if low.abs() > MAX_COORDINATE_M || high.abs() > MAX_COORDINATE_M {
            return Err(DecomposeError::TooLarge);
        }
    }
    let Some(&longest) = sides.iter().max_by(|a, b| a.total_cmp(b)) else {
        return Err(DecomposeError::NotAMesh);
    };
    // Flat on an axis (a sheet, a quad, a single point): no inside for a body to be. The
    // hull's own tolerance: thinner than the rounding of the positions a file holds.
    if sides
        .iter()
        .any(|side| *side <= HULL_PLANE_TOLERANCE * longest)
    {
        return Err(DecomposeError::Flat);
    }
    // The library's mesh: every triangle with an area (one without is skipped, as the rays
    // skip it), its corners as the file gives them.
    let points: Vec<Vector> = mesh.positions.iter().map(|p| vector(*p)).collect();
    let mut sorted: Vec<([[f64; 3]; 3], [u32; 3])> = Vec::with_capacity(triangles);
    for triangle in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = triangle;
        let (Some(pa), Some(pb), Some(pc)) = (
            mesh.positions.get(*a as usize).copied(),
            mesh.positions.get(*b as usize).copied(),
            mesh.positions.get(*c as usize).copied(),
        ) else {
            return Err(DecomposeError::NotAMesh);
        };
        let ([ax, ay, az], [bx, by, bz], [cx, cy, cz]) = (pa, pb, pc);
        let (ux, uy, uz) = (bx - ax, by - ay, bz - az);
        let (vx, vy, vz) = (cx - ax, cy - ay, cz - az);
        let (px, py, pz) = (uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx);
        if px * px + py * py + pz * pz > 0.0 {
            sorted.push(([pa, pb, pc], [*a, *b, *c]));
        }
    }
    // The same triangles in the same order whatever order the file gave them in: by their
    // corners, each triangle's three sorted.
    for (corners, _) in sorted.iter_mut() {
        corners.sort_by(corner_order);
    }
    sorted.sort_by(|(p, i), (q, j)| {
        p.iter()
            .zip(q)
            .map(|(p, q)| corner_order(p, q))
            .find(|order| order.is_ne())
            .unwrap_or_else(|| i.cmp(j))
    });
    let indices: Vec<[u32; 3]> = sorted.into_iter().map(|(_, index)| index).collect();
    // How the tree is cut is the library's own default (a part is left whole once its
    // concavity is a hundredth of the whole, the planes are weighed as Mamou weighs them and
    // the inside is flooded from the triangles); the grid is the model's, and the depth is
    // cut to [`TREE_HULLS`], never to the cap: the cap is kept by merging.
    let params = VHACDParameters {
        resolution,
        max_convex_hulls: TREE_HULLS,
        // Every corner of every part is taken to judge whether it is convex, where the
        // library's default walks one voxel in four: a sample misses a face now and then,
        // and a part whose hull comes out too small is cut again, a box into slabs.
        convex_hull_downsampling: 1,
        ..VHACDParameters::default()
    };
    let split = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let tree = VHACD::decompose(&params, &points, &indices, false);
        // One hull per part: of the corners of its surface voxels, as the library takes them
        // for its own, but by the engine's quickhull, which refuses what it cannot close
        // where the library's asserts.
        let mut hulls = Vec::new();
        for part in tree.voxel_parts() {
            if part.is_empty() {
                continue;
            }
            let mut corners = Vec::new();
            for voxel in part.voxels().iter().filter(|voxel| voxel.is_on_surface) {
                for [sx, sy, sz] in VOXEL_CORNERS {
                    corners.push([
                        part.origin.x + (voxel.coords.x as f64 + sx) * part.scale,
                        part.origin.y + (voxel.coords.y as f64 + sy) * part.scale,
                        part.origin.z + (voxel.coords.z as f64 + sz) * part.scale,
                    ]);
                }
            }
            if let Ok(hull) = ConvexHull::of_mesh(&corners) {
                hulls.push(hull);
            }
        }
        hulls
    }));
    let mut hulls: Vec<ConvexHull> = split.map_err(|_| DecomposeError::Refused)?;
    // Over the cap: the smallest part goes into the neighbour it fits best, the one whose
    // hull with it adds the least volume, until there are `max_parts`.
    let cap = max_parts as usize;
    while hulls.len() > cap {
        let Some((at, smallest)) = hulls
            .iter()
            .enumerate()
            .map(|(n, hull)| (n, hull.clone()))
            .min_by(|(_, a), (_, b)| {
                a.volume_m3().total_cmp(&b.volume_m3()).then_with(|| {
                    part_key(a)
                        .partial_cmp(&part_key(b))
                        .unwrap_or(Ordering::Equal)
                })
            })
        else {
            break;
        };
        hulls.swap_remove(at);
        let centre = centre_of(&smallest);
        let mut near: Vec<(usize, f64)> = hulls
            .iter()
            .enumerate()
            .map(|(n, hull)| (n, distance_squared(centre_of(hull), centre)))
            .collect();
        near.sort_by(|a, b| {
            a.1.partial_cmp(&b.1)
                .unwrap_or(Ordering::Equal)
                .then(a.0.cmp(&b.0))
        });
        near.truncate(MERGE_NEIGHBOURS);
        // The neighbour it is merged into, the merged hull and how much volume that added.
        let mut best: Option<(usize, ConvexHull, f64)> = None;
        for (n, _) in near {
            let Some(other) = hulls.get(n) else {
                continue;
            };
            let mut corners = smallest.points().to_vec();
            corners.extend_from_slice(other.points());
            let Ok(merged) = ConvexHull::of_mesh(&corners) else {
                continue;
            };
            let added = merged.volume_m3() - smallest.volume_m3() - other.volume_m3();
            if best
                .as_ref()
                .is_none_or(|(_, _, added_before)| added < *added_before)
            {
                best = Some((n, merged, added));
            }
        }
        let Some((n, merged, _)) = best else {
            // No two of the rest make a hull: cannot happen, each being a volume.
            break;
        };
        if let Some(slot) = hulls.get_mut(n) {
            *slot = merged;
        }
    }
    // A part of the set is never dropped for the cap alone: the tree gives at most twice
    // the cap, and every merge above takes one away.
    hulls.truncate(cap);
    if hulls.is_empty() {
        return Err(DecomposeError::NoParts);
    }
    for hull in &mut hulls {
        if let Some(rather) = boxed(hull) {
            *hull = rather;
        }
    }
    // The same parts in the same order whatever order the tree and the merges gave them in:
    // from the lowest corner, then the highest, then by volume.
    hulls.sort_by(|a, b| {
        part_key(a)
            .partial_cmp(&part_key(b))
            .unwrap_or(Ordering::Equal)
    });
    Ok(hulls)
}

/// The box of `hull` as a hull of its eight corners, when the hull is that box but for steps
/// and slopes: the box adds at most a sixth to the hull's volume. `None` for a part
/// with a hollow, a notch or a curve worth its name, and for one without a volume.
fn boxed(hull: &ConvexHull) -> Option<ConvexHull> {
    let around = hull.bounds()?;
    let mut sides = [0.0; 3];
    for (side, (low, high)) in sides.iter_mut().zip(around.min.iter().zip(&around.max)) {
        *side = high - low;
    }
    let [wide, tall, deep] = sides;
    let volume = hull.volume_m3();
    if !(volume.is_finite() && volume > 0.0) {
        return None;
    }
    if wide * tall * deep > volume * (1.0 + BOX_SLACK) {
        return None;
    }
    let mut corners = Vec::with_capacity(8);
    for x in [around.min[0], around.max[0]] {
        for y in [around.min[1], around.max[1]] {
            for z in [around.min[2], around.max[2]] {
                corners.push([x, y, z]);
            }
        }
    }
    ConvexHull::of_mesh(&corners).ok()
}

/// How a part is told from another when there may be more than the cap, and the order the
/// parts are given in: its lowest corner, its highest, its volume.
fn part_key(hull: &ConvexHull) -> ([f64; 3], [f64; 3], f64) {
    let Some(around) = hull.bounds() else {
        return ([0.0; 3], [0.0; 3], hull.volume_m3());
    };
    (around.min, around.max, hull.volume_m3())
}

/// A corner before another: by x, then y, then z, every value with its sign.
fn corner_order(p: &[f64; 3], q: &[f64; 3]) -> Ordering {
    p.iter()
        .zip(q)
        .map(|(p, q)| p.total_cmp(q))
        .find(|order| order.is_ne())
        .unwrap_or(Ordering::Equal)
}

/// The middle of a part's corners.
fn centre_of(hull: &ConvexHull) -> [f64; 3] {
    let mut sum = [0.0; 3];
    for point in hull.points() {
        for (total, value) in sum.iter_mut().zip(point) {
            *total += value;
        }
    }
    sum.map(|value| value / hull.points().len() as f64)
}

/// The distance squared between two points.
fn distance_squared(a: [f64; 3], b: [f64; 3]) -> f64 {
    let ([ax, ay, az], [bx, by, bz]) = (a, b);
    let (dx, dy, dz) = (ax - bx, ay - by, az - bz);
    dx * dx + dy * dy + dz * dz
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

/// What a joint lets its two bodies do, in the terms the library takes: radians and metres,
/// counted from the pose the joint was made at (a [`Link`]'s angle, offset and swing are 0
/// there).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Link {
    /// Nothing relative to each other: they keep the pose they had.
    Fixed,
    /// They turn about one axis, a unit vector in the joint entity's own frame, each way as
    /// far as `limits` (radians) say when given; a `motor` turns the entity toward a speed.
    Revolute {
        /// The hinge's axis, in the joint entity's frame.
        axis: [f64; 3],
        /// `[min, max]` in radians; `None` turns freely.
        limits: Option<[f64; 2]>,
        /// Its motor, when it has one.
        motor: Option<Drive>,
        /// Its actuator, driven toward a target by the simulation ([`Actuator`]).
        actuator: Option<Actuator>,
    },
    /// They slide along one axis, a unit vector in the joint entity's own frame, each way as
    /// far as `limits` (metres) say when given.
    Prismatic {
        /// The slider's axis, in the joint entity's frame.
        axis: [f64; 3],
        /// `[min, max]` in metres; `None` slides freely.
        limits: Option<[f64; 2]>,
        /// Its actuator, driven toward a target by the simulation ([`Actuator`]).
        actuator: Option<Actuator>,
    },
    /// They turn freely about the anchors, within `cone` (radians) of `axis` (in the joint
    /// entity's frame, its zero swing) when a cone is given.
    Spherical {
        /// The middle of the cone, in the joint entity's frame.
        axis: [f64; 3],
        /// The cone's half-angle, radians; `None` turns freely.
        cone: Option<f64>,
    },
    /// Their anchors stay `limits` metres apart: `[min, max]`, 0 for `min` a rope.
    Distance {
        /// `[min, max]` in metres.
        limits: [f64; 2],
    },
}

/// The motor of a hinge: it turns the joint entity toward a speed, with at most a torque.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drive {
    /// Radians per second about the hinge's axis, the entity's relative to what holds it.
    pub target_radps: f64,
    /// Newton-metres. The motor pulls with this much at a speed error of a radian per second
    /// or more, and proportionally less near the target.
    pub max_torque_nm: f64,
}

/// How far an actuator's speed sags below what the simulation asks of it under its whole
/// limit, radians per second, by the spring's own numbers: it reaches its commanded speed to
/// within this under no load, and this much short of it under its full torque. Half a degree
/// a second. The solver's own step leaves the spring about eight times softer than that
/// (measured 2026-12-21: a boom asking 6000 N·m to hold 4414 rests with 2.9 degrees a second
/// asked, 4 under the whole limit), which is why the simulation keeps its own estimate of the
/// droop (`actuators.rs`).
pub const ACTUATOR_CREEP_RADPS: f64 = std::f64::consts::PI / 360.0;
/// The same of a slider, metres per second: a millimetre a second.
pub const ACTUATOR_CREEP_MPS: f64 = 0.001;
/// How far the speed the simulation asks of an actuator may differ from what it asked last
/// for the joint to be left as it is, radians per second (metres per second for a slider:
/// [`ACTUATOR_BAND_MPS`]): a quarter of the creep speed. An actuator holding still under a
/// load asks a speed within this of the last one, tick after tick: the joint is not touched,
/// its staging stays and its bodies may sleep. A real order asks a speed far outside it.
pub const ACTUATOR_BAND_RADPS: f64 = ACTUATOR_CREEP_RADPS / 4.0;
/// The same of a slider, metres per second.
pub const ACTUATOR_BAND_MPS: f64 = ACTUATOR_CREEP_MPS / 4.0;

/// A joint driven toward a target by the simulation, as a hydraulic cylinder or a slewing
/// ring is (`docs/design/physics.md`, *Actuators*): the motor of its axis, force-based, whose
/// speed the simulation commands each tick ([`Physics::drive_joint`]) and that pushes with
/// at most `limit`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Actuator {
    /// The most it pushes with: newton-metres about a hinge, newtons along a slider.
    pub limit: f64,
    /// How hard it holds the speed it is asked for against what it drives, newton-metres per
    /// radian per second (newtons per metre per second): the limit over
    /// [`ACTUATOR_CREEP_RADPS`] ([`ACTUATOR_CREEP_MPS`]), so it gives its whole torque at
    /// [`ACTUATOR_CREEP_RADPS`] of speed error and holds still to within a fraction of it.
    pub damping: f64,
}

impl Actuator {
    /// A hinge's, pushing with at most `limit` newton-metres.
    pub fn rotary(limit: f64) -> Actuator {
        Actuator {
            limit,
            damping: limit / ACTUATOR_CREEP_RADPS,
        }
    }

    /// A slider's, pushing with at most `limit` newtons.
    pub fn linear(limit: f64) -> Actuator {
        Actuator {
            limit,
            damping: limit / ACTUATOR_CREEP_MPS,
        }
    }
}

/// A joint as the simulation hands it over: what it lets the bodies do, and where it holds
/// them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JointSpec {
    /// What it lets the two bodies do.
    pub link: Link,
    /// The joint's point in the joint entity's own frame, metres.
    pub anchor: [f64; 3],
    /// The joint's point in the other entity's own frame, or in the world; `None` is the
    /// point that meets `anchor` where the two stand when the joint is made.
    pub other_anchor: Option<[f64; 3]>,
}

/// The two frames a joint was made with: its frame in the holder's own frame (the other
/// entity's, or the world's) and in the joint entity's own. A joint made again with them
/// measures from the same pose as before ([`Physics::set_joint`]); the simulation keeps them
/// from one take-over to the next while the joint's anchors, axis and other stay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frames {
    /// In the holder's frame.
    pub holder: Pose,
    /// In the joint entity's frame.
    pub entity: Pose,
}

/// A joint as the simulation reads it back after a step: where the two bodies are relative to
/// each other, counted from the pose the joint was made at, and what the joint carried in the
/// last substep (a quarter of a tick).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JointState {
    /// A hinge: its angle, degrees, -180 to 180 as the library counts it (one turned past a
    /// half turn reads the short way). 0 for every other kind.
    pub angle_deg: f64,
    /// A slider: its offset along its axis, metres. 0 for every other kind.
    pub offset_m: f64,
    /// A ball joint: its swing from the middle of its cone, degrees. 0 for every other kind.
    pub swing_deg: f64,
    /// How far the two anchors are apart, metres.
    pub length_m: f64,
    /// The force the joint carried in the last substep, newtons: the length of the impulse it
    /// applied over that substep's length. A body hanging at rest from a joint to the world
    /// carries its weight.
    pub force_n: f64,
    /// The torque it carried, newton-metres, the same way.
    pub torque_nm: f64,
}

/// A wheel as the simulation hands it over: the document's wheel, checked at the fence.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WheelSpec {
    /// Where it hangs, in the entity's own frame, metres from its base.
    pub position: [f64; 3],
    /// Its radius, metres.
    pub radius: f64,
    /// The rest length of its spring, metres.
    pub rest_length: f64,
    /// Its stiffness: newtons per metre of compression, per kilogram of the body.
    pub stiffness: f64,
    /// Its damping: newtons per metre per second, per kilogram of the body.
    pub damping: f64,
    /// Its tyre's grip: the most friction impulse for each unit of suspension impulse.
    pub friction_slip: f64,
    /// Whether the engine drives it.
    pub drive: bool,
    /// Whether it steers.
    pub steer: bool,
    /// Its spring in newtons per metre, when the document gives it; else `stiffness` for
    /// each kilogram of the body ([`crate::vehicle_dynamics`]).
    pub spring_n_per_m: Option<f64>,
    /// Its damper's rate in bump in newtons per metre per second, when given; else `damping`
    /// for each kilogram of the body.
    pub bump_n_s_per_m: Option<f64>,
    /// Its damper's rate in rebound, the same way.
    pub rebound_n_s_per_m: Option<f64>,
    /// How far the spring travels from its rest to fully compressed, metres, when given;
    /// else the rest length.
    pub travel_m: Option<f64>,
    /// Over how many metres before full compression the bump stop stiffens the spring.
    pub bump_stop_m: Option<f64>,
    /// The mass of the wheel with its tyre, kilograms; any of the tyre fields gives the
    /// wheel a tyre.
    pub wheel_mass_kg: Option<f64>,
    /// The tyre's inflation pressure, kilopascals.
    pub tyre_pressure_kpa: Option<f64>,
    /// The tyre's section width, metres.
    pub tyre_width_m: Option<f64>,
    /// The tyre's sidewall height, metres.
    pub tyre_sidewall_m: Option<f64>,
    /// The tyre's own damping, newtons per metre per second.
    pub tyre_damping_n_s_per_m: Option<f64>,
    /// The peak of the tyre's friction as a share of its load at the reference load, when
    /// the document gives it; else the default (`crate::vehicle_dynamics`, *Step 2*). Any
    /// wheel's, with a tyre or without.
    pub peak_friction: Option<f64>,
    /// How much of its peak the friction loses for each unit of load over the reference.
    pub load_sensitivity: Option<f64>,
    /// The load the grip numbers are given at, newtons.
    pub reference_load_n: Option<f64>,
    /// The sideways force per radian of slip angle at the reference load, newtons.
    pub cornering_stiffness_n_per_rad: Option<f64>,
    /// The lengthways force for each unit of slip ratio and each newton of load.
    pub slip_stiffness: Option<f64>,
    /// How far the tyre rolls before its sideways force follows a new slip, metres.
    pub relaxation_length_m: Option<f64>,
    /// The shape and the curvature of the sideways force curve.
    pub lateral_shape: Option<f64>,
    pub lateral_curvature: Option<f64>,
    /// The shape and the curvature of the lengthways force curve.
    pub longitudinal_shape: Option<f64>,
    pub longitudinal_curvature: Option<f64>,
    /// How far behind the centre of its contact the tyre's sideways force acts while it
    /// hardly slides, metres, when the document gives it; else a share of the wheel's
    /// radius ([`crate::vehicle_dynamics::PNEUMATIC_TRAIL_SHARE`]).
    pub pneumatic_trail_m: Option<f64>,
}

/// An anti-roll bar of a vehicle as the simulation hands it over: a spring between the
/// travel of two wheels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AntiRollSpec {
    /// The two wheels it joins, by their place in the vehicle's wheels.
    pub wheels: [usize; 2],
    /// How hard it resists a difference in travel, newtons per metre.
    pub n_per_m: f64,
}

/// A vehicle as the simulation hands it over: the document's component, degrees become
/// radians.
#[derive(Clone, Debug, PartialEq)]
pub struct VehicleSpec {
    /// Its wheels, in the order the document lists them.
    pub wheels: Vec<WheelSpec>,
    /// How many steps of the wheels run in each tick.
    pub substeps: u32,
    /// Its anti-roll bars.
    pub anti_roll: Vec<AntiRollSpec>,
    /// How far a steering wheel turns at full lock, radians, within a quarter turn.
    pub max_steer: f64,
    /// The most the engine pushes with at full throttle, newtons, over the driven wheels.
    pub engine_force_n: f64,
    /// The most the brakes hold back with at full brake, newtons, over the wheels.
    pub brake_force_n: f64,
    /// The rolling resistance: the share of the weight that holds the vehicle back while its
    /// wheels are on the ground.
    pub rolling_resistance: f64,
    /// The drag of the air, newtons per (m/s)^2 of speed.
    pub drag: f64,
    /// The drivetrain behind the wheels with `drive` ([`crate::drivetrain`]), when the
    /// component has a `drivetrain` block; then `engine_force_n` is not read. `None` as
    /// before step 3: the engine is `engine_force_n`, a force at the driven wheels' contacts.
    pub drivetrain: Option<DrivetrainSpec>,
    /// The brakes as a torque on each wheel, when the component has a `brakes` block; then
    /// `brake_force_n` is not read. `None`: the brake is `brake_force_n`, a force split
    /// evenly over the wheels, as before.
    pub brakes: Option<gamecraft_world::Brakes>,
    /// How fast the steering wheels move towards the angle asked of them, when the component
    /// has a `steering` block; `None`: they take the asked angle at once, as before.
    pub steering: Option<gamecraft_world::Steering>,
    /// Its hit zones, in the order the document lists them ([`crate::vehicle_damage`]): what
    /// each is for and its health whole. Empty: the vehicle is a wall to a round, as before.
    pub zones: Vec<ZoneCard>,
    /// Its tracks, when the component has a `tracks` block ([`crate::tracks`]): the two bands
    /// and the road wheels they bind. `None`: a vehicle on wheels.
    pub tracks: Option<gamecraft_world::Tracks>,
}

/// The drivetrain as the simulation hands it over ([`VehicleSpec::drivetrain`]).
#[derive(Clone, Debug, PartialEq)]
pub struct DrivetrainSpec {
    /// The component's block.
    pub given: gamecraft_world::Drivetrain,
    /// Its axles as resolved over the wheels: the block's own, or the driven wheels grouped
    /// by their place along the vehicle.
    pub axles: Vec<gamecraft_world::Axle>,
}

/// What a driver asks of a vehicle, until the record is replaced ([`crate::Sim`]'s
/// `sim.input` for an entity with a `vehicle` component): it holds until replaced.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VehicleInput {
    /// -1 (reverse) to 1 (forward): the share of the engine's force.
    pub throttle: f64,
    /// -1 (right) to 1 (left): the share of the steering wheels' lock, as a positive yaw
    /// turns left.
    pub steer: f64,
    /// 0 to 1: the share of the brakes' force.
    pub brake: f64,
    /// 0 to 1: the handbrake, on the wheels the `brakes` block names; on a vehicle without
    /// the block, on the wheels furthest back, by the force of the brakes. Default 0;
    /// written only when on.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub handbrake: f64,
    /// 0 to 1: the clutch pedal; 1 holds the clutch open. A vehicle without a `drivetrain`
    /// block makes nothing of it. Default 0; written only when pressed.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub clutch: f64,
    /// The gear up button of a manual gearbox (an automatic shifts by itself): it shifts
    /// once, when it turns true. Default false.
    #[serde(default, skip_serializing_if = "is_off")]
    pub gear_up: bool,
    /// The gear down button of a manual gearbox, to neutral and to reverse: once when it
    /// turns true. Default false.
    #[serde(default, skip_serializing_if = "is_off")]
    pub gear_down: bool,
    /// Whether each of the three buttons turned on as the stored input was replaced and no
    /// tick has read it yet: a press reaches the next tick even when the input is replaced
    /// again, off, before a tick reads it ([`crate::Sim::set_vehicle_input`]). Not written,
    /// not hashed: it lives from one tick to the next.
    #[serde(skip)]
    pub pressed: [bool; 3],
    /// The differential lock button: it locks and unlocks every differential the `drivetrain`
    /// block marks lockable, once when it turns true. Default false.
    #[serde(default, skip_serializing_if = "is_off")]
    pub diff_lock: bool,
}

/// How fast, metres per second along its facing, a vehicle must go for its brake to win
/// over a throttle asked the other way: [`crate::drivetrain::REVERSE_MPS`], where an
/// automatic changes between reverse and a forward gear.
pub const PEDAL_STOP_MPS: f64 = crate::drivetrain::REVERSE_MPS;

/// What a vehicle asked to brake and to drive at once does while it goes `speed_mps` along
/// its facing (negative in reverse). The back pedal of a window's driving keys is sent as a
/// brake and a reverse throttle together: while the vehicle goes forward faster than
/// [`PEDAL_STOP_MPS`] the brake holds and the engine gives nothing; once it is all but
/// stopped the throttle has its way and the brake lets go, so it reverses, and while it backs
/// the reverse throttle goes on. A forward throttle with the brake is the brake alone,
/// whatever the way it goes and however fast: a brake held is held (2026-12-08; the rule of
/// the sprint let the throttle go under the brake near a standstill, and so a car asked to
/// drive and to brake from speed did not brake). A throttle asked alone keeps its meaning (the
/// engine's drag, then the other way under [`PEDAL_STOP_MPS`]), and the brake alone only
/// brakes.
pub fn pedals(input: VehicleInput, speed_mps: f64) -> VehicleInput {
    let mut out = input;
    if input.brake <= 0.0 || input.throttle == 0.0 {
        return out;
    }
    if input.throttle < 0.0 && speed_mps <= PEDAL_STOP_MPS {
        out.brake = 0.0;
    } else {
        out.throttle = 0.0;
    }
    out
}

/// Whether a number is 0: only another is written.
fn is_zero(value: &f64) -> bool {
    *value == 0.0
}

/// Whether a flag is off: only an on flag is written.
fn is_off(flag: &bool) -> bool {
    !*flag
}

impl VehicleInput {
    /// Nothing asked.
    pub const ZERO: VehicleInput = VehicleInput {
        throttle: 0.0,
        steer: 0.0,
        brake: 0.0,
        handbrake: 0.0,
        clutch: 0.0,
        gear_up: false,
        gear_down: false,
        diff_lock: false,
        pressed: [false; 3],
    };

    /// The three buttons as they stand: gear up, gear down, the differential lock.
    pub fn buttons(&self) -> [bool; 3] {
        [self.gear_up, self.gear_down, self.diff_lock]
    }

    /// Whether anything is asked: a throttle or a brake (a steering angle alone moves
    /// nothing).
    pub fn asks(&self) -> bool {
        self.throttle != 0.0 || self.brake > 0.0
    }

    /// Whether a key was pressed since the tick before: a gear up or down, or any of the
    /// presses made between two ticks.
    pub fn presses(&self) -> bool {
        self.gear_up || self.gear_down || self.pressed.iter().any(|pressed| *pressed)
    }

    /// The input with each share brought back into its range (the fence trusts nothing it
    /// is handed, even though the simulation refused the rest).
    pub fn clamped(self) -> VehicleInput {
        VehicleInput {
            throttle: if self.throttle.is_finite() {
                self.throttle.clamp(-1.0, 1.0)
            } else {
                0.0
            },
            steer: if self.steer.is_finite() {
                self.steer.clamp(-1.0, 1.0)
            } else {
                0.0
            },
            brake: if self.brake.is_finite() {
                self.brake.clamp(0.0, 1.0)
            } else {
                0.0
            },
            handbrake: if self.handbrake.is_finite() {
                self.handbrake.clamp(0.0, 1.0)
            } else {
                0.0
            },
            clutch: if self.clutch.is_finite() {
                self.clutch.clamp(0.0, 1.0)
            } else {
                0.0
            },
            gear_up: self.gear_up,
            gear_down: self.gear_down,
            diff_lock: self.diff_lock,
            pressed: self.pressed,
        }
    }
}

/// How a wheel finds the ground ([`WheelState::cast`]): a wheel without a tyre by a ray
/// from its mount, as long as its spring at rest and its radius, as the library's ray-cast
/// controller cast it (retired on 2026-12-04); a wheel with a tyre by its cylinder, swept
/// along the strut to the end of its travel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cast {
    /// A ray from the mount.
    Ray,
    /// The tyre's cylinder, swept along the strut.
    Cylinder,
}

/// A wheel of a vehicle as the last step left it ([`Physics::vehicle`]).
#[derive(Clone, Debug, PartialEq)]
pub struct WheelState {
    /// How it found the ground.
    pub cast: Cast,
    /// Whether the wheel stood on something at the end of the step.
    pub contact: bool,
    /// The entity whose collider it stood on, `None` for the terrain, for a ground that is
    /// nobody's collider, and in the air.
    pub on: Option<EntityId>,
    /// Where it met the ground, metres in the world; where its cast ended in the air.
    pub point: [f64; 3],
    /// The normal of what it met, out of it (up, on flat ground); straight up in the air.
    pub normal: [f64; 3],
    /// How long the suspension is, metres: its rest length less what it is compressed.
    pub suspension_m: f64,
    /// How far the wheel is turned, degrees: positive to the left.
    pub steer_deg: f64,
    /// The force its spring gave the body in the last step, newtons, never a pull; 0 in the
    /// air. Its parts in the same step: the spring's own, the stops', the anti-roll bar's
    /// and the damper's (which pulls when the spring extends).
    pub force_n: f64,
    pub spring_force_n: f64,
    pub stop_force_n: f64,
    pub bar_force_n: f64,
    pub damper_force_n: f64,
    /// How fast the tyre's contact slides sideways, to the wheel's left, metres per second;
    /// 0 in the air. A tyre that holds is under a few tenths; a tyre that slides is over one.
    pub slip_mps: f64,
    /// How far the wheel has rolled about its axle, degrees within 0 to 360, counted from
    /// where the vehicle was made: for the picture.
    pub spin_deg: f64,
    /// The impulse the wheel gave the body along its rolling direction in the last step,
    /// newton-seconds (the engine's push or the brake's hold).
    pub forward_impulse_ns: f64,
    /// The impulse it gave the body along its axle in the last step, newton-seconds, to the
    /// wheel's left: what keeps it on its path, and what it could not give when it slides.
    pub side_impulse_ns: f64,
    /// What the wheel stands on, as a surface: the name of the material of the entity or the
    /// ground under it when it names one; `None` in the air or over a surface that names none.
    pub surface: Option<String>,
    /// The share of its grip the surface under the wheel leaves the tyre, the rain included:
    /// 1 on dry asphalt, 0.6 on gravel, 0.1 on ice; 1 in the air.
    pub grip: f64,
    /// How fast the wheel spins about its axle, radians per second: its rim's speed over the
    /// ground, over its radius, for a wheel that rolls; less when it slides under the
    /// brakes, more when it spins under the engine. What it keeps from step to step.
    pub spin_rad_s: f64,
    /// The slip ratio of the tyre's contact: how much faster its rim turns than its contact
    /// moves forward, as a share of the contact's speed (0 for a wheel that rolls, negative
    /// under the brakes, positive when it wheelspins).
    pub slip_ratio: f64,
    /// The contact's slip angle, radians: positive when the contact slides to the wheel's
    /// left; in a turn it is negative on the way into the turn and the sideways force points
    /// toward the turn's centre.
    pub slip_angle: f64,
    /// The tyre's force along the wheel's rolling direction in the last step, newtons:
    /// positive drives the vehicle forward, negative brakes it.
    pub longitudinal_force_n: f64,
    /// The tyre's force along the axle in the last step, newtons, to the wheel's left.
    pub lateral_force_n: f64,
    /// How far the strut is compressed from its rest, metres; negative when it is extended
    /// past it. What the wheel keeps from step to step, with its rate.
    pub compression_m: f64,
    /// How fast it is being compressed, metres per second.
    pub rate_mps: f64,
    /// What the wheel gave the ground, newtons: the tyre's force, or for a wheel without a
    /// tyre the spring's; 0 in the air.
    pub ground_force_n: f64,
    /// How far the tyre was squashed, metres; 0 without a tyre.
    pub tyre_deflection_m: f64,
    /// The tyre's pressure, kilopascals; 0 without a tyre.
    pub tyre_pressure_kpa: f64,
    /// The tyre's stiffness at that pressure, newtons per metre; 0 without a tyre.
    pub tyre_stiffness_n_per_m: f64,
    /// How often the tyre has landed on its rim since the vehicle was made.
    pub rim_strikes: u64,
    /// Whether the tyre was on its rim at the end of the step.
    pub on_rim: bool,
    /// The share of what the tyre asked in the last step that it kept: 1 when it holds,
    /// less when it slides.
    pub skid: f64,
    /// The torque the drivetrain put on the wheel about its axle in the last step,
    /// newton-metres, the mean over it; 0 for a wheel it does not drive and for a vehicle
    /// without a `drivetrain` block.
    pub drive_torque_nm: f64,
    /// The torque the brakes put on the wheel about its axle in the last step when the
    /// component has a `brakes` block, newton-metres: the service brake's share of `brake`
    /// with the handbrake's; 0 without the block, as the brake is a force at the contact then.
    pub brake_torque_nm: f64,
    /// How far the wheel has sunk into soft ground, metres; 0 on firm ground (step 4).
    pub sinkage_m: f64,
    /// The depth of the rut under the wheel, metres: what the cell of the deformation layer
    /// there is pressed to; 0 off soft ground.
    pub rut_depth_m: f64,
    /// The resistance of the rut the wheel compacted in the last step, newtons, the mean
    /// over it: 0 in a rut that was already there.
    pub compaction_n: f64,
    /// The pressure the wheel puts on the ground, pascals; 0 off soft ground.
    pub ground_pressure_pa: f64,
    /// What the soil's shear strength leaves of the tyre's grip, as a friction; `None` off
    /// soft ground.
    pub soil_friction: Option<f64>,
    /// The tyre's moment about its steering axis from its pneumatic trail in the last step,
    /// newton-metres: positive to the left, as `steer_deg`, so negative in a turn to the
    /// left. It moves a steering the driver has let go of ([`VehicleState::steer_deg`]).
    pub aligning_torque_nm: f64,
}

/// The drivetrain of a vehicle as the last step left it ([`VehicleState::drivetrain`]).
#[derive(Clone, Debug, PartialEq)]
pub struct DrivetrainStateRead {
    /// How fast the engine turns, revolutions per minute, the mean over the last step.
    pub engine_rpm: f64,
    /// The torque it gave, newton-metres, the mean over the last step: the throttle's share
    /// of its curve, less its braking at a closed throttle.
    pub engine_torque_nm: f64,
    /// The torque the clutch carried, newton-metres, the mean over the last step.
    pub clutch_torque_nm: f64,
    /// How far the clutch was engaged in the last step, 0 to 1.
    pub clutch: f64,
    /// Whether the clutch slipped in the last step.
    pub clutch_slipping: bool,
    /// The gear: -1 reverse, 0 neutral, 1 and up the forward gears.
    pub gear: i8,
    /// How many forward gears the gearbox has.
    pub gears: u8,
    /// Whether the gearbox shifts by itself.
    pub automatic: bool,
    /// The gear a shift under way goes to, and the ticks it still takes; `None` when none is.
    pub shifting: Option<(i8, u32)>,
    /// Whether each differential turns its two sides together now, the axles' in their order
    /// and then the transfer case's: locked by its kind or by the driver.
    pub locked: Vec<bool>,
}

/// A vehicle as the last step left it ([`Physics::vehicle`]).
#[derive(Clone, Debug, PartialEq)]
pub struct VehicleState {
    /// The entity.
    pub id: EntityId,
    /// How fast it goes along its own facing (the entity's -z, turned with it), metres per
    /// second: negative when it reverses.
    pub speed_mps: f64,
    /// How fast it turns about its own up, degrees per second: positive to the left.
    pub yaw_rate_dps: f64,
    /// At rest, and not stepped until something touches it (a vehicle on its wheels is kept
    /// awake, so this is false unless it lies on its side or its roof).
    pub sleeping: bool,
    /// How many steps of the wheels run in each tick.
    pub substeps: u32,
    /// How many casts the last step made: one per wheel, none before the first step and
    /// none when the wheels were not stepped (the work of a tick is counted, rule 18: a
    /// car casts four times a tick whatever its substeps).
    pub casts: u32,
    /// Why its wheels are not stepped, when the model refuses them at run time; `None`
    /// while they are.
    pub problem: Option<String>,
    /// How far its steering wheels are turned, degrees, positive to the left: the angle they
    /// were given this step, the kept one while a `steering` block moves them towards the one
    /// asked, and once the driver asks nothing (`steer` 0) the one the tyres' self-aligning
    /// moment brings back towards straight as the vehicle rolls; 0 for a vehicle without
    /// steering wheels.
    pub steer_deg: f64,
    /// Its wheels, in the order the document lists them.
    pub wheels: Vec<WheelState>,
    /// Its bands, left then right, when the component has a `tracks` block
    /// ([`crate::tracks`]): each one's sprocket speed, slip, load, sinkage and pressure; empty
    /// on wheels.
    pub bands: Vec<crate::vehicle_dynamics::BandTick>,
    /// Its drivetrain, when the component has a `drivetrain` block: the engine, the clutch
    /// and the gear as the last step left them.
    pub drivetrain: Option<DrivetrainStateRead>,
    /// The ring mounts of its seats ([`crate::mounts`] docs), by the seat's index: the state
    /// of each seat that has one, `None` for each seat without one. Filled by
    /// [`crate::Sim::vehicle`].
    pub mounts: Vec<Option<crate::MountState>>,
    /// What rests on it without a joint pushed it with in the last step, newtons in the
    /// world: the force of the contacts between its bodies and the dynamic bodies that touch
    /// them (a crate in its bed pushes down with its weight), which its wheels carry.
    pub load_n: [f64; 3],
}

/// A vehicle of the physics world: the wheel model over the entity's body, with what it
/// keeps from step to step and what the last step read.
#[derive(Clone)]
struct Vehicle {
    /// The chassis: the entity's body.
    chassis: RigidBodyHandle,
    /// What the chassis carries, as the wheel model takes it ([`Physics::carried_of`]): read
    /// again at every tick.
    carried: Carried,
    /// What rests on it without a joint ([`Physics::resting_on`]), as the wheel model took it
    /// at the last tick.
    resting: Resting,
    /// What it was made from: the same spec keeps its wheels' state, another makes it again.
    spec: VehicleSpec,
    /// The wheels, resolved from the spec, counted from the centre of mass.
    model: VehicleModel,
    /// What the wheels keep from step to step.
    state: Dynamics,
    /// What each wheel did in the last step.
    ticks: Vec<WheelTick>,
    /// Where each wheel's strut and axle stood in the world at the last step.
    frames: Vec<WheelFrame>,
    /// What each wheel's cast met: the plane and the collider; `None` in the air.
    planes: Vec<Option<(ContactPlane, ColliderHandle)>>,
    /// Where each wheel's cast ended in the air.
    ends: Vec<[f64; 3]>,
    /// Each steering wheel's angle this step, radians.
    steer: Vec<f64>,
    /// What each wheel asks of its tyre this step.
    asked: Vec<TyreAsk>,
    /// What each wheel's cast met last step, as a surface: the name of the material, `None`
    /// where it names none, and the share of the tyre's grip it leaves (rain included);
    /// `None` for a wheel in the air.
    surfaces: Vec<Option<(Option<String>, f64)>>,
    /// How far each wheel has rolled, radians, and how far it rolled in the last step.
    spin: Vec<f64>,
    spin_step: Vec<f64>,
    /// What it did in the last step and what its wheels held on it, of one with jointed
    /// bodies; `None` before its first step and where it was put somewhere else.
    went: Option<Went>,
    /// What is lent to the body over the step that follows, so that it lands where the
    /// copy of the chassis did.
    landing: Landing,
    /// Where the body's own centre of mass stood before the step it just took, to know how
    /// it moved on average.
    previous: Option<[f64; 3]>,
    /// Why the wheels were not stepped in the last step.
    problem: Option<String>,
    /// What the drivetrain did in the last step, when the vehicle has one.
    drivetrain: Option<DrivetrainTick>,
    /// How far each wheel had sunk into soft ground after the step before, metres.
    sinkage_before: Vec<f64>,
    /// How deep the rut under each wheel was after the step before, metres: a wheel whose
    /// rut is deeper now packs the loose soil it went through ([`crate::compaction`]).
    rut_before: Vec<f64>,
    /// The loose soil each wheel found when it came onto the cell of the ground it is over,
    /// and how deep the soil lay there then ([`LooseSeen`]).
    loose_seen: Vec<Option<LooseSeen>>,
    /// The tick a wheel's sinkage in soft ground last moved at: from then the body has
    /// [`SOFT_SETTLE_TICKS`] to find its rest in the rut before the step holds it still.
    soft_changed_at: Option<u64>,
    /// The driver has let go of the steering this step: with a `steering` block the wheels
    /// are where the tyres' aligning moment left them, and it goes on moving them in the
    /// step ([`VehicleModel::step_driven`] with a released [`SteeringAsk`]).
    released: bool,
    /// For how many ticks in a row the vehicle has rested ([`VEHICLE_REST_TICKS`]): from
    /// that many on it is not kept awake. Not hashed, as the library's own count of how long
    /// a body has been still is not: the bodies' sleep is.
    rest_ticks: u32,
    /// What it was asked at the last step it was looked at: another input wakes it.
    asked_before: Option<VehicleInput>,
    /// How wet the ground was at the last step it took: a ground that wets or dries wakes it.
    wetness_before: f64,
    /// Whether it stood on its parking brake at the last step ([`Physics::step_parked`]).
    parked: bool,
    /// Whether it slept at the last step it was looked at: one that anything woke since (a
    /// push, a touch, a joint) rests anew before it is left to sleep again.
    slept: bool,
}

impl Vehicle {
    /// Hands an input to the wheels: each steering wheel its share of the lock, each driven
    /// wheel its share of the engine's force and each wheel its share of the brakes' force,
    /// as before step 3. With a `drivetrain` block the engine is no force at the contact any
    /// more: the drivetrain gives each driven wheel its torque in the step. With a `brakes`
    /// block the brake is a torque on each wheel, front to rear by the bias, and the
    /// handbrake a torque on its wheels; without it the handbrake holds the wheels furthest
    /// back with the force of the brakes. The tyre turns a force into a torque about the
    /// axle with its moment arm.
    ///
    /// With a `steering` block, nothing asked of the steering (`steer` 0): the driver has
    /// let go, the angle stands with the rate it had, and the step moves it by the tyres'
    /// self-aligning moment while the vehicle rolls
    /// ([`gamecraft_sim::vehicle_dynamics::STEERING_STILL_MPS`] over the ground); under
    /// that it stands, and is still, as a parked car's does. Else the block's rate moves the
    /// wheels towards the angle asked.
    ///
    /// `power` is how much of the engine the throttle has to give
    /// ([`crate::drivetrain::Drive::power`]): without a `drivetrain` block the force at the
    /// driven wheels is the throttle's share of it.
    fn feed(&mut self, input: &VehicleInput, speed_mps: f64, dt: f64, power: f64) {
        // The brake and a throttle the other way: the brake while it still moves ([`pedals`]).
        let asked = pedals(*input, speed_mps);
        let input = &asked;
        let wheels = self.spec.wheels.len();
        // The angle of the steering wheels: the one asked, or with a `steering` block the
        // angle kept, moved towards the one asked at the block's rate, which falls with the
        // forward speed (`speed_mps`). Asked nothing, the steering is released with the rate
        // it had, and the tyres' moment moves it in the step. A step that is not a finite
        // positive time moves it at once.
        let share = if input.steer.is_finite() {
            input.steer.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        // The same, for the steering of a tracked vehicle below (the closure `share` hides
        // it).
        let turning = share;
        let asked = share * self.spec.max_steer;
        self.released = false;
        let angle = match self.spec.steering {
            Some(_) if share == 0.0 => {
                self.released = true;
                self.state.steer_rad
            }
            Some(steering) => {
                let step = if dt.is_finite() && dt > 0.0 {
                    deg_to_rad(steering.rate_dps_at(speed_mps)) * dt
                } else {
                    self.spec.max_steer
                };
                let difference = asked - self.state.steer_rad;
                let moved = if difference.abs() <= step {
                    self.state.steer_rate_rad_s = 0.0;
                    asked
                } else {
                    self.state.steer_rate_rad_s = difference.signum() * step / dt;
                    self.state.steer_rad + difference.signum() * step
                };
                self.state.steer_rad = moved;
                moved
            }
            None => asked,
        };
        let driven = self.spec.wheels.iter().filter(|wheel| wheel.drive).count();
        let share = |force: f64, over: usize| {
            if over == 0 { 0.0 } else { force / over as f64 }
        };
        // What the engine's force is shared over at each wheel, what share of it a band
        // takes, and what the steering brakes. A tracked vehicle steers by its bands, by a
        // speed difference between the two (skid steering): the engine's force goes over the
        // driven bands and each band's driven road wheels, and the steering takes the inner
        // band's share down (the left turning left, the right turning right): `1 - 2 x |steer|`
        // of it, so that at half a steer the inner band is undriven and from there it is
        // driven backwards, until at a full steer the two bands counter-rotate and the vehicle
        // pivots about its centre, as a tank or a skid-steer loader does. With a `drivetrain`
        // block the engine's torque is the drivetrain's to share, and the steering holds the
        // inner band with the service brake instead, by the steer's share: a steering brake.
        let mut drive_over: Vec<usize> = vec![driven; wheels];
        let mut drive_cut: Vec<f64> = vec![1.0; wheels];
        let mut steering_brake: Vec<f64> = vec![0.0; wheels];
        if !self.model.bands.is_empty() {
            let driven_bands = self
                .model
                .bands
                .iter()
                .filter(|band| {
                    band.stations.iter().any(|station| {
                        self.spec
                            .wheels
                            .get(*station)
                            .is_some_and(|wheel| wheel.drive)
                    })
                })
                .count();
            for band in &self.model.bands {
                let inner = turning != 0.0 && (band.name == "left") == (turning > 0.0);
                let driven_here = band
                    .stations
                    .iter()
                    .filter(|station| {
                        self.spec
                            .wheels
                            .get(**station)
                            .is_some_and(|wheel| wheel.drive)
                    })
                    .count();
                for station in &band.stations {
                    let (Some(over), Some(cut), Some(brake)) = (
                        drive_over.get_mut(*station),
                        drive_cut.get_mut(*station),
                        steering_brake.get_mut(*station),
                    ) else {
                        continue;
                    };
                    *over = driven_bands.saturating_mul(driven_here);
                    *cut = if inner {
                        1.0 - 2.0 * turning.abs()
                    } else {
                        1.0
                    };
                    *brake = if inner && self.spec.drivetrain.is_some() {
                        turning.abs()
                    } else {
                        0.0
                    };
                }
            }
        }
        // The wheels furthest back, where a handbrake acts without a `brakes` block.
        let zs: Vec<f64> = self
            .spec
            .wheels
            .iter()
            .map(|wheel| wheel.position[2])
            .collect();
        let back = zs.iter().copied().fold(None::<f64>, |most, z| {
            Some(match most {
                Some(most) if most > z => most,
                _ => z,
            })
        });
        let rearmost = zs
            .iter()
            .filter(|z| back.is_some_and(|most| **z == most))
            .count();
        // With a `brakes` block each wheel's brake torque at a full brake: the front's is the
        // block's torque and the rest share what is left by the bias. The front wheels are
        // those the block names, or those that steer.
        let brake_at: Vec<f64> = match &self.spec.brakes {
            Some(brakes) => {
                let steers: Vec<bool> = self.spec.wheels.iter().map(|wheel| wheel.steer).collect();
                let front = brakes.front_over(&steers);
                (0..wheels)
                    .map(|index| brakes.torque_at(index, wheels, &front))
                    .collect()
            }
            None => Vec::new(),
        };
        let handbrake_at = self
            .spec
            .brakes
            .as_ref()
            .map(|brakes| brakes.handbrake_over(&zs));
        let zipped = self
            .spec
            .wheels
            .iter()
            .enumerate()
            .zip(self.steer.iter_mut())
            .zip(self.asked.iter_mut());
        for (((index, spec), steer), asked) in zipped {
            // A band's road wheel steers for no one: its band is laid straight.
            let on_band = self
                .model
                .wheels
                .get(index)
                .is_some_and(|wheel| wheel.band.is_some());
            *steer = if spec.steer && !on_band { angle } else { 0.0 };
            asked.steer = *steer;
            let held = steering_brake.get(index).copied().unwrap_or(0.0);
            asked.drive_force_n = if spec.drive && self.spec.drivetrain.is_none() {
                input.throttle
                    * power
                    * share(
                        self.spec.engine_force_n,
                        drive_over.get(index).copied().unwrap_or(driven),
                    )
                    * drive_cut.get(index).copied().unwrap_or(1.0)
            } else {
                0.0
            };
            let handbrake = back.is_some_and(|most| spec.position[2] == most);
            let handbrake_block = handbrake_at
                .as_ref()
                .is_some_and(|held| held.contains(&index));
            match &self.spec.brakes {
                Some(brakes) => {
                    asked.brake_force_n = 0.0;
                    asked.brake_torque_nm =
                        input.brake * brake_at.get(index).copied().unwrap_or(0.0);
                    if held > 0.0 {
                        asked.brake_torque_nm += held * brake_at.get(index).copied().unwrap_or(0.0);
                    }
                    if handbrake_block {
                        asked.brake_torque_nm +=
                            input.handbrake * brakes.handbrake_torque_nm_or_default();
                    }
                }
                None => {
                    asked.brake_torque_nm = 0.0;
                    asked.brake_force_n = input.brake * share(self.spec.brake_force_n, wheels);
                    if held > 0.0 {
                        asked.brake_force_n += held * share(self.spec.brake_force_n, wheels);
                    }
                    if handbrake && rearmost > 0 {
                        asked.brake_force_n +=
                            input.handbrake * share(self.spec.brake_force_n, rearmost);
                    }
                }
            }
            // What the handbrake asks of this wheel, where it holds it: a wheel it holds at
            // a standstill slides as a whole.
            asked.handbrake = if handbrake_block || handbrake && self.spec.brakes.is_none() {
                input.handbrake
            } else {
                0.0
            };
        }
    }
}

/// The body as the wheel model takes it: its centre of mass, how it moves, and the inverse
/// of its inertia, with the centre of mass in the body's own frame; `None` for a body
/// without a mass or at places that are not finite.
fn stood_of(body: &RigidBody) -> Option<(Chassis, [f64; 3])> {
    let position = body.center_of_mass();
    let rotation = body.rotation();
    let velocity = body.linvel();
    let angular = body.angvel();
    let mass = body.mass();
    let inertia = body.mass_properties().effective_world_inv_inertia;
    let com = body.mass_properties().local_mprops.local_com;
    let chassis = Chassis {
        position: [position.x, position.y, position.z],
        rotation: [rotation.x, rotation.y, rotation.z, rotation.w],
        velocity: [velocity.x, velocity.y, velocity.z],
        angular: [angular.x, angular.y, angular.z],
        mass,
        inverse_inertia: [
            [inertia.m11, inertia.m12, inertia.m13],
            [inertia.m12, inertia.m22, inertia.m23],
            [inertia.m13, inertia.m23, inertia.m33],
        ],
        offset: [0.0; 3],
        gives: None,
        load: [0.0; 3],
        load_torque: [0.0; 3],
    };
    let com = [com.x, com.y, com.z];
    let finite = chassis
        .position
        .into_iter()
        .chain(chassis.rotation)
        .chain(chassis.velocity)
        .chain(chassis.angular)
        .chain(com)
        .chain(chassis.inverse_inertia.into_iter().flatten())
        .all(f64::is_finite);
    if !(finite && mass.is_finite() && mass > 0.0) {
        return None;
    }
    Some((chassis, com))
}

/// What a vehicle's chassis carries, as the wheel model takes it: the chassis with every
/// dynamic body a joint holds to it ([`Physics::carried_of`]), as one rigid body.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Carried {
    /// Its mass, kilograms.
    mass_kg: f64,
    /// Its centre of mass, metres in the world.
    centre: [f64; 3],
    /// The inverse of its inertia about its centre, in the world, as rows.
    inverse_inertia: [[f64; 3]; 3],
    /// Its inertia about its centre, in the world, as rows; all zero where it has none.
    inertia: [[f64; 3]; 3],
    /// Whether a joint holds a dynamic body to the chassis: only then is this more than the
    /// chassis body itself.
    jointed: bool,
    /// What a push on the chassis moves of it ([`Physics::felt_of`]), about its centre:
    /// `None` where no joint leaves any of it a way to go, and all of it moves as one body.
    felt: Option<Felt>,
}

/// The most contact manifolds between a vehicle's bodies and the bodies resting on them that
/// its wheel model counts in a tick ([`Physics::resting_on`]): a bed full of loose crates is
/// a few dozen; past this the rest are left out, the same ones on every run.
pub const RESTING_MANIFOLDS_MAX: usize = 256;

/// A contact manifold of a vehicle's body with a body resting on it, as
/// [`Physics::resting_on`] orders them: the handles of the vehicle's collider and of the other
/// one, and its place among the pair's manifolds.
type ManifoldKey = ((u32, u32), (u32, u32), usize);

/// What rests on a vehicle without a joint, as the wheel model takes it
/// ([`Physics::resting_on`]): the force of the contacts on its bodies and its moment.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Resting {
    /// The force, newtons in the world.
    force: [f64; 3],
    /// Its moment about the centre of mass of the copy, newton-metres in the world.
    torque: [f64; 3],
}

impl Resting {
    /// Nothing rests on it.
    const NONE: Resting = Resting {
        force: [0.0; 3],
        torque: [0.0; 3],
    };

    /// The mass its weight would be, kilograms: the force along `gravity` over the length of
    /// `gravity`, squared; 0 for a force that lifts, or under no gravity.
    fn weighs_kg(&self, gravity: [f64; 3]) -> f64 {
        let g2 = gravity[0] * gravity[0] + gravity[1] * gravity[1] + gravity[2] * gravity[2];
        let along =
            self.force[0] * gravity[0] + self.force[1] * gravity[1] + self.force[2] * gravity[2];
        let kg = along / g2;
        if kg.is_finite() && kg > 0.0 { kg } else { 0.0 }
    }
}

impl Carried {
    /// The mass, kilograms, that a push on the chassis at `at` along the unit vector `way`
    /// moves: what may size a push that stops the chassis there. What the wheels carry
    /// ([`Carried::mass_kg`]) is more, where a joint lets some of it go its own way.
    fn moved_kg(&self, at: [f64; 3], way: [f64; 3]) -> f64 {
        self.felt
            .and_then(|felt| felt.mass_at(DVec3::from_array(at), DVec3::from_array(way)))
            .map_or(self.mass_kg, |mass_kg| mass_kg.min(self.mass_kg))
    }
}

/// What a vehicle rolls with: what presses its tyres on the ground, and what of it a push on
/// its body moves.
struct Rolls<'a> {
    carried: &'a Carried,
    /// What rests on it without a joint, kilograms.
    rested_kg: f64,
}

impl Rolls<'_> {
    /// What its tyres carry, kilograms.
    fn weighs_kg(&self) -> f64 {
        self.carried.mass_kg + self.rested_kg
    }

    /// The mass, kilograms, that a push through the middle of `body` along the unit vector
    /// `way` moves: the most a push that stops it there may be sized by.
    fn moves_kg(&self, body: &RigidBody, way: Vector) -> f64 {
        let at = vector_to_array(body.center_of_mass());
        self.carried.moved_kg(at, vector_to_array(way)) + self.rested_kg
    }
}

/// What a chassis with jointed bodies did in a step of the library, and what its wheels held
/// on it over that step: together they say how it goes without its wheels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Went {
    /// How its velocity changed at its own centre of mass, metres per second squared.
    going: [f64; 3],
    /// How its turn changed, radians per second squared.
    turning: [f64; 3],
    /// The force the wheels held on it, newtons, through its own centre of mass.
    force: [f64; 3],
    /// The torque the wheels held on it, newton-metres, about its own centre of mass.
    torque: [f64; 3],
}

/// How a chassis answers its wheels, by what it feels (`felt`) of all it carries about
/// `centre`, and how it goes without them. That is what it did in the last step less what its wheels gave
/// it then, by the same answer: the weight of what it carries, what the drives and the ends
/// of the joints pushed with, where its bodies lie on each other and how they move are all in
/// it, and what has not changed since answers itself exactly (a machine at rest stays at
/// rest, on a slope too). Before the first step it falls with all it carries.
fn gives_of(
    felt: &Felt,
    body: &RigidBody,
    centre: [f64; 3],
    went: Option<&Went>,
    gravity: [f64; 3],
) -> Gives {
    let answer = &felt.answer;
    let mut gives = Gives {
        weighs: felt.weighs(),
        turn_of_torque: rows_of(answer.turn_of_torque),
        turn_of_force: rows_of(answer.turn_of_force),
        slide_of_torque: rows_of(answer.turn_of_force.transpose()),
        slide_of_force: rows_of(answer.slide_of_force),
        turning: [0.0; 3],
        going: gravity,
    };
    if let Some(went) = went {
        let arm = sub(centre, vector_to_array(body.center_of_mass()));
        let angular = vector_to_array(body.angvel());
        let round = add(
            cross(went.turning, arm),
            cross(angular, cross(angular, arm)),
        );
        let torque = sub(went.torque, cross(arm, went.force));
        let (going, turning) = gives.of_push(went.force, torque);
        gives.going = sub(add(went.going, round), going);
        gives.turning = sub(went.turning, turning);
    }
    gives
}

/// A matrix as rows.
fn rows_of(matrix: DMat3) -> [[f64; 3]; 3] {
    matrix.transpose().to_cols_array_2d()
}

/// The chassis as the wheel model takes it, with all it carries: [`stood_of`] of the body
/// itself while nothing jointed is carried, to the bit; otherwise the body's turn, with the
/// mass, the centre of mass and the inertia of all it carries, moving as the body makes that
/// centre move. `None` where [`stood_of`] is, and where what is carried is not finite.
fn stood_carried(
    body: &RigidBody,
    carried: &Carried,
    went: Option<&Went>,
    gravity: [f64; 3],
) -> Option<Chassis> {
    let (mut stood, _) = stood_of(body)?;
    if !carried.jointed {
        return Some(stood);
    }
    let arm = sub(carried.centre, stood.position);
    stood.velocity = add(stood.velocity, cross(stood.angular, arm));
    stood.position = carried.centre;
    stood.mass = carried.mass_kg;
    stood.inverse_inertia = carried.inverse_inertia;
    stood.gives = carried
        .felt
        .map(|felt| gives_of(&felt, body, carried.centre, went, gravity));
    // The body's own centre from the carried one, turned into the body's frame.
    let own = body.center_of_mass();
    let back = rotation(stood.rotation)
        .inverse()
        .mul_vec3(vector(sub([own.x, own.y, own.z], carried.centre)));
    stood.offset = [back.x, back.y, back.z];
    let finite = stood
        .position
        .into_iter()
        .chain(stood.velocity)
        .chain([stood.mass])
        .chain(stood.offset)
        .chain(stood.inverse_inertia.into_iter().flatten())
        .all(f64::is_finite);
    if !(finite && stood.mass > 0.0) {
        return None;
    }
    Some(stood)
}

/// The sentence of the wheel model's fence, for an entity.
fn model_refused(id: EntityId, error: ModelError) -> SimError {
    let what = error.message();
    match error.field() {
        Some(field) => SimError::BadInput(format!("the vehicle of entity {id}, {field}: {what}")),
        None => SimError::BadInput(format!("the vehicle of entity {id}: {what}")),
    }
}

/// What holds a vehicle back that the wheels' model does not: the drag of the air against its
/// motion, over the speed squared, and the rolling resistance of its wheels on the ground, a
/// share of its weight against the way it rolls (the entity's facing): the vehicle's own
/// `rolling_resistance`, or the mean of what the surfaces under its wheels name. Each as one
/// impulse at the centre of mass, never more than what stops that motion in this step (so it cannot
/// push the vehicle backwards). `moved` is the velocity the body moved with on average over
/// the step, from where its centre of mass was to where it is: at rest that is nothing, so
/// nothing holds a resting vehicle but its springs. `mass` is what the vehicle rolls with:
/// the body's own with all a joint holds to it ([`Physics::carried_of`]), for the weight on
/// its tyres is the whole of it.
fn resist(
    body: &mut RigidBody,
    spec: &VehicleSpec,
    rolls: &Rolls,
    rolling_resistance: f64,
    on_ground: bool,
    moved: Vector,
    dt: f64,
) {
    let mass = rolls.weighs_kg();
    if !(mass.is_finite() && mass > 0.0) {
        return;
    }
    let speed_squared = moved.dot(moved);
    if speed_squared.is_finite() && speed_squared > 0.0 {
        let speed = speed_squared.sqrt();
        let force = spec.drag * speed_squared;
        if force.is_finite() && force > 0.0 {
            let impulse = (force * dt).min(rolls.moves_kg(body, moved / speed) * speed);
            body.apply_impulse(moved * (-impulse / speed), false);
        }
    }
    if !on_ground || !(rolling_resistance.is_finite() && rolling_resistance > 0.0) {
        return;
    }
    // The way the wheels roll: the entity's -z, its facing, turned into the world.
    let forward = body.rotation() * vector([0.0, 0.0, -1.0]);
    let along = moved.dot(forward);
    if !(along.is_finite() && along != 0.0) {
        return;
    }
    let force = rolling_resistance * mass * GRAVITY_MPS2;
    let impulse = (force * dt).min(rolls.moves_kg(body, forward) * along.abs());
    body.apply_impulse(forward * (-impulse * along.signum()), false);
}

/// What the flat tyres drag a vehicle back with ([`crate::vehicle_damage`]): each wheel
/// whose zone is disabled and that is on the ground holds its share
/// ([`FLAT_DRAG_SHARE`]) of its load against the way the body moves, as one impulse at the
/// wheel's mount (so a wheel on one side turns the vehicle to its side), all together never
/// more than what stops the body in this step: a body at rest is not pushed backwards.
/// `mass` is what it may stop: the body's own with all a joint holds to it
/// ([`Physics::carried_of`]).
fn drag_flats(body: &mut RigidBody, vehicle: &Vehicle, rolls: &Rolls, flats: &[bool], dt: f64) {
    let velocity = body.linvel();
    let along = Vector::new(velocity.x, 0.0, velocity.z);
    let speed = squared(along).sqrt();
    if !(speed.is_finite() && speed > 0.0) {
        return;
    }
    let mass = rolls.moves_kg(body, along / speed);
    if !(mass.is_finite() && mass > 0.0) {
        return;
    }
    let asked: Vec<(usize, f64)> = vehicle
        .ticks
        .iter()
        .enumerate()
        .filter(|(index, wheel)| {
            wheel.contact && flats.get(*index) == Some(&true) && wheel.normal_force_n.is_finite()
        })
        .filter_map(|(index, wheel)| {
            let force = FLAT_DRAG_SHARE * wheel.normal_force_n;
            (force > 0.0).then_some((index, force))
        })
        .collect();
    let whole: f64 = asked.iter().map(|(_, force)| force).sum();
    if !(whole.is_finite() && whole > 0.0 && dt.is_finite() && dt > 0.0) {
        return;
    }
    let impulse = (whole * dt).min(mass * speed);
    let share = impulse / (whole * dt);
    for (index, force) in asked {
        let Some(frame) = vehicle.frames.get(index) else {
            continue;
        };
        let at = frame.mount;
        let held = force * dt * share;
        body.apply_impulse_at_point(along * (-held / speed), vector(at), false);
    }
}

/// Where a wheel stands in soft ground ([`SoftStand`]), for [`step_vehicles`]: the cell of the
/// deformation layer under the wheel's mount and how deep the layer has it; where the ground
/// is firm and no loose soil lies, nowhere (`None`). Over loose soil of the document that lies
/// deep enough (`World::loose_soil_at`, `docs/design/soil.md`, *Loose soil under a wheel*) the
/// wheel stands in that soil, loose ([`Soil::soft`], by the soil's name), with `own` the
/// surface's softness under it where the surface has one, and the loose soil's share of the
/// ground under the wheel (`loose_share`). `heights` is the ground with the soil layer applied,
/// given only where the wheel stands on the ground itself.
/// The loose soil a wheel found when it came onto the cell of the ground it is over: the
/// cell's first sample and how much of the ground the loose soil was then
/// ([`LooseStand::share`]).
#[derive(Clone, Copy, Debug, PartialEq)]
struct LooseSeen {
    cell: [usize; 2],
    share: f64,
}

#[allow(clippy::too_many_arguments)]
fn soft_stand(
    world: &World,
    heights: Option<&HeightField>,
    frame: &WheelFrame,
    plane: &ContactPlane,
    own: Option<SoftGround>,
    ruts: &Ruts,
    compaction: &Compaction,
    at_tick: u64,
    seen: Option<&mut Option<LooseSeen>>,
) -> Option<SoftStand> {
    let cell = Deformation::cell_of(frame.mount[0], frame.mount[2])?;
    let depth_m = ruts.depth_at(cell, at_tick);
    let (field, x, z) = match heights {
        Some(field) => (field, plane.point[0], plane.point[2]),
        None => return own.map(|own| SoftStand::in_ground(own, cell, depth_m)),
    };
    // The loose soil as the run left it: a rut the wheels packed since the layer was written
    // counts as written (`docs/design/soil.md`, *Compaction by wheels*), so the share is of
    // the loose soil no wheel compacted yet and a second pass finds firmer ground.
    let unwritten = |at: [u32; 2]| compaction.depth_at(at);
    let on_own = |own: Option<SoftGround>| own.map(|own| SoftStand::in_ground(own, cell, depth_m));
    let forget = |seen: Option<&mut Option<LooseSeen>>| {
        if let Some(seen) = seen {
            *seen = None;
        }
    };
    let Some(found) = world.loose_soil_under(field, x, z, &unwritten) else {
        forget(seen);
        return on_own(own);
    };
    let share_now = loose_share(found.loose_m);
    if share_now.is_nan() || share_now <= 0.0 {
        forget(seen);
        return on_own(own);
    }
    // The loose soil as the wheel found it when it came onto this cell of the ground, kept
    // while it stays in it (`docs/design/soil.md`, *Compaction by wheels*): what it packs
    // under itself is its own sinking: the wheel sinks to the depth its load asks of the
    // soil it came onto, not less from the moment that is written; the wheel that comes
    // after reads the soil as firmed. Loose soil tipped under it while it stands is felt.
    let ground_cell = field
        .triangle_at(x, z)
        .and_then(|triangle| triangle.first().map(|&([col, row], _)| [col, row]));
    let share = match (seen, ground_cell) {
        (Some(seen), Some(ground_cell)) => {
            let kept = match *seen {
                Some(LooseSeen { cell, share }) if cell == ground_cell => Some(share),
                _ => None,
            };
            let share = kept.unwrap_or(share_now).max(share_now);
            *seen = Some(LooseSeen {
                cell: ground_cell,
                share,
            });
            share
        }
        _ => share_now,
    };
    Some(SoftStand {
        ground: world.soil(found.soil).unwrap_or(Soil::EARTH).soft,
        cell,
        depth_m,
        loose: Some(LooseStand {
            depth_m: found.depth_m,
            share,
        }),
        own,
    })
}

/// The compaction of the ruts ([`crate::vehicle_dynamics::compaction_n`]) as one impulse at
/// the centre of mass, against the way the body rolls forward as the step left it: the
/// wheels climb out of their own ruts all the time, which holds the body back but never
/// pushes it backwards, so together they take at most what stops its forward motion (never
/// a body at rest, whatever it rolled the step before: it would only shiver on its ruts). Nothing from a wheel off soft ground, in the air, or over
/// ground that was already sunk. What the wheels read is what was applied: a body at rest
/// holds still, and its wheels read no resistance. `mass` is what it may stop: the body's
/// own with all a joint holds to it ([`Physics::carried_of`]).
fn compact(
    body: &mut RigidBody,
    rolls: &Rolls,
    stands: &[Option<SoftStand>],
    tick: &mut VehicleTick,
    dt: f64,
) {
    let unapplied = |tick: &mut VehicleTick| {
        for wheel in tick.wheels.iter_mut() {
            wheel.compaction_n = 0.0;
        }
    };
    let forward = body.rotation() * vector([0.0, 0.0, -1.0]);
    let mass = rolls.moves_kg(body, forward);
    if !(mass.is_finite() && mass > 0.0) || !(dt.is_finite() && dt > 0.0) {
        return;
    }
    // What the body rolls forward by now, as the step left it: the impulse may take at most
    // that, so a body at rest stays where it is, whatever it rolled last step.
    let along = body.linvel().dot(forward);
    if !(along.is_finite() && along != 0.0) {
        unapplied(tick);
        return;
    }
    let asked: f64 = tick
        .wheels
        .iter()
        .zip(stands.iter())
        .filter(|(wheel, stand)| wheel.contact && stand.is_some())
        .map(|(wheel, _)| wheel.compaction_n)
        .filter(|force| force.is_finite() && *force > 0.0)
        .sum();
    if !(asked.is_finite() && asked > 0.0) {
        return;
    }
    let impulse = (asked * dt).min(mass * along.abs());
    body.apply_impulse(forward * -impulse * along.signum(), false);
    let share = impulse / (asked * dt);
    if share.is_finite() && share < 1.0 {
        for wheel in tick.wheels.iter_mut() {
            if wheel.compaction_n.is_finite() && wheel.compaction_n > 0.0 {
                wheel.compaction_n *= share.max(0.0);
            }
        }
    }
}

/// How far the face a resting tyre's centre hangs over may lie from the normal its cast
/// gave for the cast to be reading a seam of the ground instead of an edge: 30 degrees.
const RESTING_TYRE_FACE_MIN_COS: f64 = 0.866_025_4;
/// ... and how close, for the cast to be reading that same face already: half a degree. The
/// library's own normal of a face is up to a few parts in a hundred million off, and a tyre
/// whose cast is right keeps its plane to the bit, so a world where no tyre squashes deep
/// keeps its hashes.
const RESTING_TYRE_FACE_SAME_COS: f64 = 0.999_962;

/// The wheels' casts, as the step left the world: for each wheel its frame in the world,
/// the plane its cast met and the collider of it (`None` in the air), and where its cast
/// ended. A wheel without a tyre is a ray from its mount, as long as its spring at rest and
/// its radius, as the library's controller cast it; a wheel with a tyre is its cylinder,
/// swept along the strut from the mount to the end of its travel, and it meets the ground
/// where the cylinder first touches it.
fn cast_wheels(
    vehicle: &mut Vehicle,
    stood: &Chassis,
    queries: &QueryPipeline<'_>,
    frames: &mut Vec<WheelFrame>,
    planes: &mut Vec<Option<(ContactPlane, ColliderHandle)>>,
    ends: &mut Vec<[f64; 3]>,
) {
    let count = vehicle.spec.wheels.len().min(vehicle.model.wheels.len());
    for i in 0..count {
        let (_spec, Some(wheel), Some(steer)) = (
            vehicle.spec.wheels.get(i),
            vehicle.model.wheels.get(i),
            vehicle.steer.get(i).copied(),
        ) else {
            continue;
        };
        let frame = wheel_frame(stood, wheel.position, steer);
        let axis = vector(frame.axis);
        // What the cast met: the collider, how far along the cast, the normal of the ground
        // out of it (in the world), and a point of the ground it touched when the cast
        // gives one.
        type Found = (ColliderHandle, f64, Vector, Option<Vector>);
        let found: Option<Found> = match &wheel.tyre {
            None => {
                // The library's ray: from the mount, as long as the spring at rest and the
                // radius; solid, so a ray that starts inside what it meets meets it at once.
                let length = wheel.strut.rest_length_m + wheel.radius_m;
                let ray = Ray::new(vector(frame.mount), axis * length);
                queries
                    .cast_ray_and_get_normal(&ray, 1.0, true)
                    .map(|(collider, hit)| {
                        let mut normal = hit.normal;
                        if hit.time_of_impact == 0.0 {
                            // A ray that starts inside what it meets: the library takes the
                            // normal from a ray back up out of it.
                            let end = vector(frame.mount) + axis * length;
                            if let Some(up) = queries.colliders.get(collider).and_then(|collider| {
                                let up = Ray::new(end, -axis);
                                collider.shape().cast_ray_and_get_normal(
                                    collider.position(),
                                    &up,
                                    1.0,
                                    false,
                                )
                            }) {
                                normal = -up.normal;
                            }
                            if normal == Vector::ZERO {
                                normal = -axis;
                            }
                        }
                        (collider, hit.time_of_impact * length, normal, None)
                    })
            }
            Some(tyre) => {
                // The tyre's cylinder, its axis along the axle, swept from the mount to the
                // end of the travel: where it first touches, the wheel's centre hangs over
                // the ground by its radius. The library casts the world's part as its first
                // shape and the cylinder as its second, so the first normal is the ground's,
                // in the world, and the first witness a point of the ground.
                let sweep = wheel.strut.rest_length_m + wheel.strut.travel_m;
                let shape = SharedShape::cylinder(tyre.width_m * 0.5, wheel.radius_m);
                let at = LibraryPose::from_parts(
                    vector(frame.mount),
                    Rotation::from_rotation_arc(Vector::Y, vector(frame.axle)),
                );
                let options = ShapeCastOptions {
                    max_time_of_impact: 1.0,
                    target_distance: 0.0,
                    stop_at_penetration: false,
                    compute_impact_geometry_on_penetration: true,
                };
                queries
                    .cast_shape(&at, axis * sweep, &*shape, options)
                    .map(|(collider, hit)| {
                        let touched = [hit.witness1.x, hit.witness1.y, hit.witness1.z];
                        let mut normal = hit.normal1;
                        let mut witness = touched
                            .iter()
                            .all(|c| c.is_finite())
                            .then_some(hit.witness1);
                        // A tyre that already rests on the ground meets it with the whole of its
                        // tread near its rim, over several triangles at once, and the cast
                        // answers with the normal of an edge or a vertex between two of them: on
                        // flat ground a tilt of degrees, to one side at one tick and to the
                        // other at the next, and a wheel that loses and regains its load each
                        // time (`tests/it/ramp_climb.rs`). A ray down the strut, through the
                        // wheel's centre, meets a triangle inside it and reads its face.
                        if hit.time_of_impact == 0.0
                            && let Some((point, face)) = face_under(
                                queries.colliders.get(collider),
                                frame.mount,
                                axis,
                                sweep + wheel.radius_m,
                                normal,
                            )
                        {
                            normal = face;
                            witness = Some(point);
                        }
                        (collider, hit.time_of_impact * sweep, normal, witness)
                    })
            }
        };
        let reach = wheel.strut.rest_length_m
            + if wheel.tyre.is_some() {
                wheel.strut.travel_m + wheel.radius_m
            } else {
                wheel.radius_m
            };
        ends.push(add(frame.mount, scale(vector_to_array(axis), reach)));
        frames.push(frame);
        let met = found.and_then(|(collider, along, normal, witness)| {
            let centre = add(frame.mount, scale(vector_to_array(axis), along));
            let normal = if normal.length_squared() > 1.0e-24 {
                normal.normalize()
            } else {
                -axis
            };
            let normal = [normal.x, normal.y, normal.z];
            if !normal.iter().all(|c| c.is_finite()) || !centre.iter().all(|c| c.is_finite()) {
                return None;
            }
            // The ray ends on the ground: that is its point. The cylinder's centre hangs over
            // the ground by its radius, unless the cast said where it touched.
            let point = match (&wheel.tyre, witness) {
                (None, _) => centre,
                (Some(_), Some(witness)) => [witness.x, witness.y, witness.z],
                (Some(_), None) => sub(centre, scale(normal, wheel.radius_m)),
            };
            if !point.iter().all(|c| c.is_finite()) {
                return None;
            }
            Some((ContactPlane { point, normal }, collider))
        });
        planes.push(met);
    }
}

/// The face of the ground a resting tyre's centre hangs over: a ray from the mount down the
/// strut, as far as the cylinder's sweep and its radius, into the collider the cylinder met;
/// where it lands and the normal of the face it lands on. `None` when the ray meets nothing
/// (the mount is under the ground, or the ground the cylinder met is not under the strut),
/// or when that face lies further from the normal the cast gave than
/// [`RESTING_TYRE_FACE_MIN_COS`]: an edge or a wall the centre is not over, which the ray
/// does not see, and the cast's answer stands for. Also `None` when the two lie within
/// [`RESTING_TYRE_FACE_SAME_COS`] of each other: the cast read that face, and keeps it.
fn face_under(
    collider: Option<&Collider>,
    mount: [f64; 3],
    axis: Vector,
    length: f64,
    cast_normal: Vector,
) -> Option<(Vector, Vector)> {
    let collider = collider?;
    let ray = Ray::new(vector(mount), axis);
    let hit = collider
        .shape()
        .cast_ray_and_get_normal(collider.position(), &ray, length, false)?;
    let normal = hit.normal;
    let same = normal.dot(cast_normal);
    if !(normal.x.is_finite() && normal.y.is_finite() && normal.z.is_finite())
        || !(hit.time_of_impact.is_finite() && hit.time_of_impact >= 0.0)
        || same < RESTING_TYRE_FACE_MIN_COS
        || same > RESTING_TYRE_FACE_SAME_COS
    {
        return None;
    }
    Some((vector(mount) + axis * hit.time_of_impact, normal))
}

/// A library vector as an array.
fn vector_to_array(v: Vector) -> [f64; 3] {
    [v.x, v.y, v.z]
}

/// The world as a joint to the world holds on to: a fixed body at the origin, without a
/// collider, standing for the world's frame.
fn world_anchor(world: &mut PhysicsWorld) -> RigidBodyHandle {
    world.insert_body(fixed_body(rest()))
}

/// The handle of entity `id`'s body for a joint of its own: a dynamic one. A fixed body is
/// held to, not jointed.
fn jointed_handle(physics: &Physics, id: EntityId) -> Result<RigidBodyHandle, SimError> {
    moved_handle(physics, id, "a joint")
}

/// The handle of entity `id`'s body for something that moves it (a joint, a vehicle): a
/// dynamic one. A fixed body is held to and stood on, not moved.
fn moved_handle(physics: &Physics, id: EntityId, what: &str) -> Result<RigidBodyHandle, SimError> {
    match physics.kind(id) {
        Some(Kind::Dynamic) => physics.bodies.get(&id).copied().ok_or(SimError::NoBody(id)),
        Some(Kind::Fixed) => Err(SimError::BadInput(format!(
            "entity {id} has a fixed body in the physics world, and {what} moves a dynamic one: \
             give the entity a `body` component (body.add), or name another entity"
        ))),
        None => Err(SimError::NoBody(id)),
    }
}

/// The length of one substep of a step, seconds: the library runs its solver iterations as
/// substeps of the step's `dt`, and a joint's impulses are those of the last substep.
fn substep_dt(world: &PhysicsWorld) -> f64 {
    let substeps = world.integration_parameters.num_solver_iterations.max(1);
    world.integration_parameters.dt / substeps as f64
}

/// The library's joint of `link` between `frame1` (in the first body's frame: the other
/// entity's, or the world's) and `frame2` (in the joint entity's frame). Everything it does
/// not limit or drive is the library's default.
fn library_joint(link: &Link, frame1: LibraryPose, frame2: LibraryPose) -> GenericJoint {
    // The axes whose limits are one measure: the two at right angles to a cone's middle (one
    // limit is the swing, a true cone), or the three of a distance.
    let coupled = match *link {
        Link::Spherical { cone: Some(_), .. } => JointAxesMask::ANG_X | JointAxesMask::ANG_Y,
        Link::Distance { .. } => JointAxesMask::LIN_AXES,
        _ => JointAxesMask::empty(),
    };
    let mut data = GenericJoint {
        coupled_axes: coupled,
        ..GenericJoint::default()
    };
    data.set_local_frame1(frame1);
    data.set_local_frame2(frame2);
    match *link {
        Link::Fixed => {
            data.lock_axes(JointAxesMask::LOCKED_FIXED_AXES);
        }
        Link::Revolute {
            limits,
            motor,
            actuator,
            ..
        } => {
            data.lock_axes(JointAxesMask::LOCKED_REVOLUTE_AXES);
            if let Some([min, max]) = limits {
                data.set_limits(JointAxis::AngX, [min, max]);
            }
            if let Some(drive) = motor {
                // A force-based motor: its damping and its maximum are in newton-metres, the
                // document's units, whatever the mass it drives.
                data.set_motor_model(JointAxis::AngX, MotorModel::ForceBased);
                data.set_motor_velocity(JointAxis::AngX, drive.target_radps, drive.max_torque_nm);
                data.set_motor_max_force(JointAxis::AngX, drive.max_torque_nm);
            }
            // An actuator is the same motor, standing still until the simulation commands
            // its speed each tick, and stiff: its whole torque at half a degree a second of
            // speed error, so it holds where it is put.
            if let Some(actuator) = actuator {
                configure_actuator(&mut data, JointAxis::AngX, actuator);
            }
        }
        Link::Prismatic {
            limits, actuator, ..
        } => {
            data.lock_axes(JointAxesMask::LOCKED_PRISMATIC_AXES);
            if let Some([min, max]) = limits {
                data.set_limits(JointAxis::LinX, [min, max]);
            }
            if let Some(actuator) = actuator {
                configure_actuator(&mut data, JointAxis::LinX, actuator);
            }
        }
        Link::Spherical { cone, .. } => {
            data.lock_axes(JointAxesMask::LOCKED_SPHERICAL_AXES);
            if let Some(cone) = cone {
                data.set_limits(JointAxis::AngX, [0.0, cone]);
            }
        }
        Link::Distance { limits } => {
            data.set_limits(JointAxis::LinX, limits);
        }
    }
    data
}

/// The motor of an actuator on a joint being made: force-based, standing still until
/// the simulation commands its speed ([`Physics::drive_joint`]), giving its whole limit at
/// [`Actuator::damping`]'s worth of speed error and never more than the limit.
fn configure_actuator(data: &mut GenericJoint, axis: JointAxis, actuator: Actuator) {
    data.set_motor_model(axis, MotorModel::ForceBased);
    data.set_motor_velocity(axis, 0.0, actuator.damping);
    data.set_motor_max_force(axis, actuator.limit);
}

/// The axis an actuator of `link` drives: the turn of a hinge, the slide of a slider. `None`
/// for a link without one (a `motor` turns toward a speed of the document and is no actuator:
/// the simulation never commands it).
fn actuator_axis(link: &Link) -> Option<JointAxis> {
    match *link {
        Link::Revolute {
            actuator: Some(_), ..
        } => Some(JointAxis::AngX),
        Link::Prismatic {
            actuator: Some(_), ..
        } => Some(JointAxis::LinX),
        _ => None,
    }
}

/// An actuator as the simulation hands it over, checked at the fence: its limit and its
/// damping finite and above 0.
fn check_actuator(id: EntityId, actuator: Actuator) -> Result<(), SimError> {
    if !actuator.limit.is_finite() || actuator.limit <= 0.0 {
        return Err(SimError::BadInput(format!(
            "the actuator limit of entity {id}'s joint is {}; give a number above 0, in \
             newton-metres or newtons",
            actuator.limit
        )));
    }
    if !actuator.damping.is_finite() || actuator.damping <= 0.0 {
        return Err(SimError::BadInput(format!(
            "the actuator damping of entity {id}'s joint is {}; give a number above 0",
            actuator.damping
        )));
    }
    Ok(())
}

/// The joint's frame in the joint entity's own frame, turned so that what the link measures
/// lies along the axis the library measures it on: a hinge turns about the frame's x, a slider
/// slides along it, and a ball's cone is about the frame's z. The frame is the smallest
/// rotation taking that axis to the link's own (the library's own completion, by sums and
/// square roots only).
fn entity_frame(link: &Link, anchor: [f64; 3]) -> LibraryPose {
    let rotation = match *link {
        Link::Revolute { axis, .. } | Link::Prismatic { axis, .. } => {
            Rotation::from_rotation_arc(Vector::X, vector(axis).normalize())
        }
        Link::Spherical {
            cone: Some(_),
            axis,
        } => Rotation::from_rotation_arc(Vector::Z, vector(axis).normalize()),
        Link::Spherical { .. } | Link::Fixed | Link::Distance { .. } => Rotation::IDENTITY,
    };
    LibraryPose::from_parts(vector(anchor), rotation)
}

/// A hinge's angle from the two joint frames in the world, radians in -pi to pi, as the
/// library counts it ([`GenericJoint`]'s own measure): twice the arcsine of the x of the
/// rotation taking the first frame to the second, its sign turned where the two quaternions
/// are more than a half turn apart.
fn hinge_angle(world1: LibraryPose, world2: LibraryPose) -> f64 {
    let between = world1.rotation.inverse() * world2.rotation;
    let x = if world1.rotation.dot(world2.rotation) < 0.0 {
        -between.x
    } else {
        between.x
    };
    2.0 * x.clamp(-1.0, 1.0).pasin()
}

/// The work of one step of the physics, counted (AGENTS.md rule 18): what a tick cost the
/// library and the wheel model, as numbers a machine can check on every target, since the
/// simulation reads no clock. [`Physics::last_work`] holds the step's own; the simulation sums
/// them ([`Sim::physics_work`](crate::Sim::physics_work)) and lists the last in `sim.state`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Work {
    /// Dynamic bodies awake when the step was over: the ones the next step moves. As many as
    /// the bodies `sim.state` lists without `sleeping`.
    pub awake_bodies: u64,
    /// Dynamic bodies asleep when the step was over: the library leaves them alone until
    /// something touches them, and they cost the next step nothing.
    pub sleeping_bodies: u64,
    /// Contact pairs the narrow phase holds after the step: every pair it keeps a manifold
    /// for, touching or within its prediction distance, the capsules of characters included.
    pub contact_pairs: u64,
    /// Of those, the pairs with a contact that touches: the ones the solver worked on.
    pub touching_pairs: u64,
    /// Joints the step solved: one per entity with a `joint` component.
    pub joints: u64,
    /// Wheel casts the vehicles' step made ([`Physics::step_vehicles`]): one per wheel of
    /// every vehicle it stepped.
    pub wheel_casts: u64,
}

impl Work {
    /// The work of a world that stepped nothing.
    pub const ZERO: Work = Work {
        awake_bodies: 0,
        sleeping_bodies: 0,
        contact_pairs: 0,
        touching_pairs: 0,
        joints: 0,
        wheel_casts: 0,
    };

    /// This and `other` added, count by count (saturating): the work of two steps together.
    pub fn plus(self, other: Work) -> Work {
        Work {
            awake_bodies: self.awake_bodies.saturating_add(other.awake_bodies),
            sleeping_bodies: self.sleeping_bodies.saturating_add(other.sleeping_bodies),
            contact_pairs: self.contact_pairs.saturating_add(other.contact_pairs),
            touching_pairs: self.touching_pairs.saturating_add(other.touching_pairs),
            joints: self.joints.saturating_add(other.joints),
            wheel_casts: self.wheel_casts.saturating_add(other.wheel_casts),
        }
    }
}

/// A tyre that ran out of air in a step of the vehicles ([`Physics::step_vehicles`]): the
/// simulation says it once, as a `vehicle_tyre_flat` event, in the tick it happened. Which
/// tyres had air before the tick and none after it is all it keeps: a tyre that stays flat
/// is not in it again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TyreFlat {
    /// The vehicle.
    pub vehicle: EntityId,
    /// The zone, by its name.
    pub zone: String,
    /// The wheel whose tyre it is, by its place in the vehicle's wheels.
    pub wheel: usize,
}

/// A rigid-body world: the library's sets behind entity ids.
pub struct Physics {
    world: PhysicsWorld,
    /// Every body, fixed and dynamic, by the entity it belongs to: id order when read.
    bodies: BTreeMap<EntityId, RigidBodyHandle>,
    /// How many of each body's colliders are the entity's own: those after them are the
    /// colliders mounted on it, in the order they were given, and a [`Strike`] counts them
    /// from there ([`Strike::mounted`]).
    own_colliders: BTreeMap<EntityId, usize>,
    /// Kinematic body, capsule and its dimensions by character id, and whether the body lies
    /// (a character that is down): nothing to a wheel's cast ([`Physics::step_vehicles`]).
    characters: BTreeMap<EntityId, CharacterCollider>,
    /// Every ground, a fixed triangle mesh that is nobody's collider, by entity.
    grounds: BTreeMap<EntityId, ColliderHandle>,
    /// The terrain, one fixed collider that is nobody's: the ground under everything.
    terrain: Option<ColliderHandle>,
    /// Every joint by the entity whose it is: the library's second body of it.
    joints: BTreeMap<EntityId, ImpulseJointHandle>,
    /// Every actuator by the entity whose joint it is on, with the axis it drives: a subset of
    /// `joints` ([`Physics::drive_joint`]).
    actuated: BTreeMap<EntityId, JointAxis>,
    /// The world, as a joint to the world holds on to: a fixed body at the origin with no
    /// collider, made when the first such joint is ([`Physics::world_anchor`]).
    anchor: Option<RigidBodyHandle>,
    /// Every vehicle by the entity whose it is, in id order when read
    /// ([`Physics::sync_vehicle`]).
    vehicles: BTreeMap<EntityId, Vehicle>,
    /// What the vehicles whose body was taken out with its entity's change keep for the
    /// vehicle made again on the new body: the state of their wheels, when that has as many,
    /// and the cards of their zones, so that a set saying else of a zone's `health_now`,
    /// `fuel_l` or `tyre_pressure_kpa` than it did is heard ([`Physics::sync_vehicle`]).
    parked: BTreeMap<EntityId, (Dynamics, Vec<f64>, Vec<ZoneCard>)>,
    /// What the vehicles with hit zones keep from tick to tick, by entity
    /// ([`crate::vehicle_damage`]): each zone's health and each tank's litres. It belongs to
    /// the entity's vehicle, not to its body: it outlives a body made again and goes when the
    /// component does.
    damage: BTreeMap<EntityId, VehicleDamage>,
    /// The tyres that ran out of air in the last step of the vehicles, in the order the
    /// vehicles were stepped and their zones come ([`Physics::take_flat_tyres`]): handed out
    /// with the step, so each is said once.
    flat_tyres: Vec<TyreFlat>,
    /// The vehicles that stood on all their wheels before this tick's step and were still
    /// when it ended: where each body was, to be put back exactly by the wheel step of the
    /// tick ([`REST_SPEED_MPS`]).
    held: Vec<Held>,
    /// What a tool's edge met in the ground this tick ([`Physics::resist_at`]), on the
    /// body and at the point given: over the next step only.
    drags: Vec<Drag>,
    /// What each dynamic body was given with [`Physics::weigh`], kilograms: a body that
    /// carries nothing is never touched (the library makes a body's mass properties whole
    /// again when they are set, and a world of bodies that roll is not bit for bit the
    /// same after it; 2026-12-21).
    weighed: BTreeMap<EntityId, f64>,
    /// The entities of `bodies` whose body is dynamic, in id order: what a tick settles and
    /// a state hash reads, without a walk of the fixed ones. A body is dynamic or fixed from
    /// the day it is made to the day it is taken out.
    dynamic: BTreeSet<EntityId>,
    /// The work of the last step ([`Physics::last_work`]): counted when the step is over.
    work: Work,
    /// How many height samples the terrain's shape was built from since the physics was
    /// made ([`Physics::terrain_samples_built`]): the whole field at each making.
    terrain_samples: u64,
    /// For the tests of the simulation's fence around the terrain
    /// ([`Physics::refuse_next_terrain`]).
    #[cfg(test)]
    refuse_terrain: bool,
}

#[derive(Clone, Copy)]
struct CharacterCollider {
    body: RigidBodyHandle,
    collider: ColliderHandle,
    /// The shape it has now: the ways to the ends of its segment and its radius.
    half: [f64; 3],
    radius: f64,
    /// The character's collision layers, as last set.
    groups: Groups,
    /// The character is down and its capsule lies where it does: a wheel's cast passes over
    /// it (2026-12-31).
    lying: bool,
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
            .field("dynamic", &self.dynamic.len())
            .field("mounted", &self.mounted_count())
            .field("grounds", &self.grounds.len())
            .field("terrain", &self.terrain.is_some())
            .field("joints", &self.joints.len())
            .field("vehicles", &self.vehicles.len())
            .finish()
    }
}

/// A vehicle at rest: under this speed, in metres per second, and under [`REST_TURN_RAD_S`],
/// with every wheel on the ground, its body is put back where the step found it. What the
/// wheels give never cancels gravity to the last bit, so a body stepped forever creeps by a
/// tenth of a nanometre a tick and its state never holds still; the creep measured on the
/// default car is under a nanometre a second. A touch, a command or a real motion is
/// thousands of times over these bounds and passes untouched.
const REST_SPEED_MPS: f64 = 1e-6;
/// The turn a body at rest may have, radians per second ([`REST_SPEED_MPS`]).
const REST_TURN_RAD_S: f64 = 1e-5;
/// How many ticks a body on soft ground has to find its rest after one of its wheels sank
/// further or a rut sprang back ([`Physics::step_vehicles`]): two seconds, several times the
/// slowest roll of a car on its springs, before the step holds it still as it holds a body
/// on firm ground ([`REST_SPEED_MPS`]).
pub const SOFT_SETTLE_TICKS: u64 = 120;

/// How fast a vehicle may go, metres per second, and still be taken to rest
/// ([`VEHICLE_REST_TICKS`]; `docs/design/physics.md`, *Bodies that rest*): two centimetres a
/// second. What the solver leaves a machine that stands (its springs, its joints and the
/// actuators that hold its parts answer each other tick after tick) was measured at under a
/// centimetre and a half a second on the heaviest of them; a vehicle that rolls off down a
/// slope is over this within a tick or two, and one that coasts to a stop goes through it
/// in a fraction of the time the rest takes.
pub const VEHICLE_REST_SPEED_MPS: f64 = 0.02;
/// How fast a vehicle may turn, radians per second, and still be taken to rest
/// ([`VEHICLE_REST_SPEED_MPS`]).
pub const VEHICLE_REST_TURN_RAD_S: f64 = 0.02;
/// For how many ticks in a row a vehicle must rest before it is no longer kept awake: half a
/// second, the time the library asks of a body under its own thresholds before it lets it
/// sleep. A vehicle rests in a tick in which nothing is asked of it that was not asked the
/// tick before (no throttle, no brake pedal, no gear), every wheel that stands on anything
/// stands on something that does not move, on firm ground (a wheel may hang in the air, as
/// one of a machine across a hollow does), nothing of it leaks, its engine holds its speed
/// ([`ENGINE_REST_RAD_S_A_TICK`]), and its body is slower than
/// [`VEHICLE_REST_SPEED_MPS`] and [`VEHICLE_REST_TURN_RAD_S`]. From then on the library
/// decides, as for any body: the vehicle and everything jointed to it sleep together once
/// each has been under the library's thresholds for its time, and wake together.
pub const VEHICLE_REST_TICKS: u32 = 30;
/// By how much a vehicle's engine may change its speed in a tick, radians per second, and
/// the vehicle still rest ([`VEHICLE_REST_TICKS`]): an engine that spins down to its idle
/// after the throttle closed, or a gearbox in the middle of a shift, keeps its vehicle awake,
/// for asleep its drivetrain is not stepped. 0.005 rad/s a tick is three revolutions a minute
/// in a second: the engine is at its idle to the ear.
pub const ENGINE_REST_RAD_S_A_TICK: f64 = 0.005;
/// How far around the point a sleeping vehicle's wheel stands on a change of the terrain is
/// looked for, metres ([`Physics::wake_vehicles_where`]): half a metre, a tyre's footprint
/// and some.
pub const VEHICLE_WAKE_REACH_M: f64 = 0.5;

/// A vehicle at rest over a step ([`REST_SPEED_MPS`]): its chassis, where the library had it
/// before the step, and what its wheels kept (how far each spring is compressed, how fast
/// each spins and the slip each tyre has stored).
struct Held {
    chassis: RigidBodyHandle,
    pose: LibraryPose,
    wheels: Vec<WheelDynamic>,
    /// On its parking brake and at rest for as long as the library waits before a body
    /// sleeps ([`parked_long_enough_to_sleep`]).
    rested: bool,
}

/// Whether a vehicle creeps no faster over the ground than a locked tyre may and still hold
/// ([`LOCKED_SLIDE_MIN_MPS`]), and turns no faster than that at the wheel furthest from its
/// centre ([`VehicleModel::reach_m`]).
fn creeping(vehicle: &Vehicle, body: &RigidBody) -> bool {
    let reach_m = vehicle.model.reach_m();
    let turn_rad_s = if reach_m.is_finite() && reach_m > 0.0 {
        LOCKED_SLIDE_MIN_MPS / reach_m
    } else {
        0.0
    };
    squared(body.linvel()) < LOCKED_SLIDE_MIN_MPS * LOCKED_SLIDE_MIN_MPS
        && squared(body.angvel()) < turn_rad_s * turn_rad_s
}

/// Whether a vehicle its parking brake holds has rested ([`VEHICLE_REST_TICKS`]) and then
/// waited as long as the library has any body wait before it sleeps. The library cannot
/// count that by itself for a tyred vehicle on a slope: its held wheels do not balance the
/// slope to the bit, so each step it is put back where it stood, and a body that is put
/// somewhere begins its wait anew.
fn parked_long_enough_to_sleep(vehicle: &Vehicle) -> bool {
    let waited = vehicle.rest_ticks.saturating_sub(VEHICLE_REST_TICKS);
    f64::from(waited) * DT >= RigidBodyActivation::default_time_until_sleep()
}

/// Whether `vehicle`, on its parking brake this step, is a vehicle the brake holds: its
/// component has a `brakes` block that says it has one.
fn has_parking_brake(vehicle: &Vehicle) -> bool {
    vehicle
        .spec
        .brakes
        .as_ref()
        .is_some_and(|brakes| brakes.has_parking_brake())
}

/// Where a wheel of a vehicle on its parking brake stands, as its last step read it, for
/// [`locked_tyres_hold`] ([`tyres_hold`]).
#[derive(Clone, Copy)]
struct Footing {
    /// The load its wheel gave the ground, newtons; nothing in the air.
    load_n: f64,
    /// The normal of the plane it stands on, out of the ground, of length 1.
    normal: [f64; 3],
    /// The friction of its tyre on the ground under it at that load.
    friction: f64,
}

/// Whether the locked tyres of a vehicle on its parking brake hold it against what pulls it
/// along the ground (Coulomb's rule; `docs/design/vehicle-dynamics.md`, *The parking
/// brake*): the pull is no more than what they give. `pull`, newtons on the world axes, is
/// what the step knows works on the vehicle besides the ground and its own wheels: gravity
/// on it and on all that is jointed to it, and what rests on it. The ground is the planes its
/// wheels stand on (`standing`), each by the load its wheel carries; where no wheel carries
/// anything yet, `up` (the body's own) stands for it. What the tyres give is each wheel's
/// load times the friction of its tyre where it stands, and a wheel that carries nothing
/// gives nothing. So a vehicle stands on a slope under the angle whose tangent is its
/// tyres' friction, and slides on a steeper one, whatever its brakes. What is not finite
/// holds nothing.
fn locked_tyres_hold(pull: [f64; 3], standing: &[Footing], up: [f64; 3]) -> bool {
    let mut ground = [0.0; 3];
    let mut hold_n = 0.0;
    for wheel in standing {
        let load_n = wheel.load_n;
        if !(load_n.is_finite() && load_n > 0.0) {
            continue;
        }
        ground = add(ground, scale(wheel.normal, load_n));
        hold_n += wheel.friction * load_n;
    }
    let Some(normal) = unit(ground).or_else(|| unit(up)) else {
        return false;
    };
    let along = sub(pull, scale(normal, dot(pull, normal)));
    let pull_n = length(along);
    pull_n.is_finite() && hold_n.is_finite() && pull_n <= hold_n
}

/// Whether the locked tyres of `vehicle`, whose chassis is `body`, hold it where it stands,
/// as its last step read it ([`locked_tyres_hold`]): what pulls it is its weight and what
/// rests on it, and the friction of each tyre is the one the wheel model's curves have on the ground under it ([`GripModel::on_surface`]: the surface's share, the
/// rain and a flat tyre included) at the load its wheel gave the ground
/// ([`WheelTick::normal_force_n`]), and on soft ground no more than the soil's shear
/// strength ([`WheelTick::soil_friction`]). A band's road wheel has the friction of its band
/// ([`crate::tracks`]).
fn tyres_hold(gravity: [f64; 3], body: &RigidBody, vehicle: &Vehicle) -> bool {
    // Its wheels carry the chassis with all that is jointed to it and what rests on it, so
    // the slope pulls all of that too.
    let pull = add(
        scale(gravity, vehicle.carried.mass_kg),
        vehicle.resting.force,
    );
    let up = vector_to_array(body.rotation().mul_vec3(vector([0.0, 1.0, 0.0])));
    let standing: Vec<Footing> = vehicle
        .ticks
        .iter()
        .enumerate()
        .map(|(i, tick)| {
            let normal = vehicle
                .planes
                .get(i)
                .and_then(|found| found.as_ref())
                .map_or([0.0, 1.0, 0.0], |(plane, _)| plane.normal);
            let friction = vehicle
                .model
                .wheels
                .get(i)
                .zip(vehicle.asked.get(i))
                .map_or(0.0, |(wheel, asked)| {
                    let share = asked.grip_friction;
                    match wheel.band.and_then(|band| vehicle.model.bands.get(band)) {
                        Some(band) => band.grip.on_surface(share).peak_friction,
                        None => wheel.grip.on_surface(share).friction(tick.normal_force_n),
                    }
                });
            Footing {
                load_n: tick.normal_force_n,
                normal,
                friction: tick
                    .soil_friction
                    .map_or(friction, |soil| friction.min(soil)),
            }
        })
        .collect();
    locked_tyres_hold(pull, &standing, up)
}

/// What holds a point of a body back along a way, over one step ([`Physics::resist_at`]).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drag {
    body: EntityId,
    /// The way it holds the point along, of length 1, on the world axes.
    way: [f64; 3],
    /// The most it holds with, newtons; none for ground that carries the point and leaves its
    /// way up free ([`Physics::bear_at`]).
    most_n: Option<f64>,
    /// The world point it acts at.
    at: [f64; 3],
}

/// The speed at which a drag ([`Physics::resist_at`]) holds with all it has, metres per
/// second: under it the point is as good as stopped, and is held with that share of it.
const DRAG_FULL_MPS: f64 = 0.002;

/// The way up a point that is borne has free over one step, metres: more than a body moves.
const BORNE_FREE_M: f64 = 1.0e3;

/// The joint a drag is to the library for one step, between the world and the point: a motor
/// to rest along the way with at most the drag's force, or, of a point that is borne, a stop
/// it cannot go back over.
fn drag_joint(drag: &Drag, body: &RigidBody) -> GenericJoint {
    let turn = DQuat::from_rotation_arc(DVec3::X, DVec3::from_array(drag.way));
    let point =
        LibraryPose::from_parts(vector(drag.at), rotation([turn.x, turn.y, turn.z, turn.w]));
    let mut data = GenericJoint {
        local_frame1: point,
        local_frame2: library_pose(pose_of(body)).inverse() * point,
        ..GenericJoint::default()
    };
    if let Some(most_n) = drag.most_n {
        data.set_motor_model(JointAxis::LinX, MotorModel::ForceBased);
        data.set_motor_velocity(JointAxis::LinX, 0.0, most_n / DRAG_FULL_MPS);
        data.set_motor_max_force(JointAxis::LinX, most_n);
    } else {
        data.set_limits(JointAxis::LinX, [0.0, BORNE_FREE_M]);
    }
    data
}

/// A vector's squared length.
fn squared(v: Vector) -> f64 {
    v.x * v.x + v.y * v.y + v.z * v.z
}

/// A count of the library's sets as the work counts it: saturating, since a `usize` beyond
/// `u64` is not a count anything had.
fn counted(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// Whether a body is slow enough for its vehicle to rest ([`VEHICLE_REST_SPEED_MPS`],
/// [`VEHICLE_REST_TURN_RAD_S`]).
fn slow(body: &RigidBody) -> bool {
    squared(body.linvel()) < VEHICLE_REST_SPEED_MPS * VEHICLE_REST_SPEED_MPS
        && squared(body.angvel()) < VEHICLE_REST_TURN_RAD_S * VEHICLE_REST_TURN_RAD_S
}

/// Whether a body is at rest by [`REST_SPEED_MPS`] and [`REST_TURN_RAD_S`].
fn at_rest(body: &RigidBody) -> bool {
    let linear = body.linvel();
    let angular = body.angvel();
    squared(linear) < REST_SPEED_MPS * REST_SPEED_MPS
        && squared(angular) < REST_TURN_RAD_S * REST_TURN_RAD_S
}

// The library's world is not `Clone` as a whole: its pipelines hold workspace that every step
// makes again. Everything the steps read is cloned field by field, joints and all, so a copy
// steps exactly as its original.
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
        world.impulse_joints = from.impulse_joints.clone();
        world.multibody_joints = from.multibody_joints.clone();
        world.soft_bodies = from.soft_bodies.clone();
        world.ccd_solver = from.ccd_solver.clone();
        Self {
            world,
            bodies: self.bodies.clone(),
            own_colliders: self.own_colliders.clone(),
            characters: self.characters.clone(),
            grounds: self.grounds.clone(),
            terrain: self.terrain,
            joints: self.joints.clone(),
            actuated: self.actuated.clone(),
            anchor: self.anchor,
            vehicles: self.vehicles.clone(),
            parked: self.parked.clone(),
            damage: self.damage.clone(),
            flat_tyres: Vec::new(),
            held: Vec::new(),
            drags: Vec::new(),
            weighed: BTreeMap::new(),
            dynamic: self.dynamic.clone(),
            work: self.work,
            terrain_samples: self.terrain_samples,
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
            own_colliders: BTreeMap::new(),
            characters: BTreeMap::new(),
            grounds: BTreeMap::new(),
            terrain: None,
            joints: BTreeMap::new(),
            actuated: BTreeMap::new(),
            anchor: None,
            vehicles: BTreeMap::new(),
            parked: BTreeMap::new(),
            damage: BTreeMap::new(),
            flat_tyres: Vec::new(),
            held: Vec::new(),
            drags: Vec::new(),
            weighed: BTreeMap::new(),
            dynamic: BTreeSet::new(),
            work: Work::ZERO,
            terrain_samples: 0,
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
        self.add_shape(id, pose, shape, at, None, false, material)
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
        let own = boxes.len();
        self.add_fixed_cuboids_mounted(id, boxes, own, material)
    }

    /// [`Physics::add_fixed_cuboids`] where the first `own` boxes are the entity's own and
    /// the rest the colliders mounted on it ([`Mounted`]): a query that meets one of those
    /// says which ([`Strike::mounted`], counted from 0).
    pub fn add_fixed_cuboids_mounted(
        &mut self,
        id: EntityId,
        boxes: &[(Pose, [f64; 3])],
        own: usize,
        material: Material,
    ) -> Result<(), SimError> {
        self.check_new(id)?;
        if own > boxes.len() {
            return Err(SimError::BadInput(format!(
                "entity {id} has {} collider boxes and {own} of its own; the entity's own \
                 boxes cannot be more than all of them",
                boxes.len()
            )));
        }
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
        let handle = self.world.insert_body(owned(fixed_body(rest()), id));
        for collider in colliders {
            self.world.insert_collider(collider, Some(handle));
        }
        self.bodies.insert(id, handle);
        self.own_colliders.insert(id, own);
        Ok(())
    }

    /// Fixed convex hulls for entity `id`, each where it is on the world axes (the hulls of a
    /// model's `convex` collider), and after them the colliders mounted on it
    /// ([`Mounted`]), one box each where its pose puts it: together they never move, and a
    /// body, a ray and a swept shape meet their faces as they meet a box's. A query that
    /// meets a mounted box says which ([`Strike::mounted`], counted from 0). Nothing is
    /// inserted until every hull and every box checked out.
    pub fn add_fixed_hulls(
        &mut self,
        id: EntityId,
        hulls: &[ConvexHull],
        mounted: &[(Pose, [f64; 3])],
        material: Material,
    ) -> Result<(), SimError> {
        self.check_new(id)?;
        if hulls.is_empty() {
            return Err(SimError::BadInput(format!(
                "entity {id} has no convex hulls; a fixed collider needs at least one"
            )));
        }
        if mounted.len() > MAX_MOUNTED {
            return Err(SimError::BadInput(format!(
                "entity {id} has {} colliders mounted on it, and an entity carries at most \
                 {MAX_MOUNTED}; give the entity a model with fewer attachments that declare a \
                 collider",
                mounted.len()
            )));
        }
        let material = check_material(id, material)?;
        let mut colliders = Vec::with_capacity(hulls.len() + mounted.len());
        for (n, hull) in hulls.iter().enumerate() {
            check_hull(id, hull).map_err(|e| at_hull(n, e))?;
            let collider = hull_collider(hull)
                .friction(material.friction)
                .restitution(material.restitution)
                .build();
            colliders.push(collider);
        }
        for (n, (pose, half)) in mounted.iter().enumerate() {
            let half = check_half_extents(id, *half).map_err(|e| mounted_box(n, e))?;
            let pose = check_pose(id, *pose).map_err(|e| mounted_box(n, e))?;
            let [hx, hy, hz] = half;
            let mut collider = ColliderBuilder::cuboid(hx, hy, hz)
                .translation(vector(pose.position))
                .friction(material.friction)
                .restitution(material.restitution)
                .build();
            collider.set_rotation(rotation(pose.rotation));
            colliders.push(collider);
        }
        // One fixed body at the origin of the world: each hull is where the world axes put
        // it, each box where its pose does.
        let handle = self.world.insert_body(owned(fixed_body(rest()), id));
        for collider in colliders {
            self.world.insert_collider(collider, Some(handle));
        }
        self.bodies.insert(id, handle);
        self.own_colliders.insert(id, hulls.len());
        Ok(())
    }

    /// Fixed triangle meshes for entity `id`, each where it is on the world axes (the
    /// collision meshes of a model's `trimesh` collider), and after them the colliders
    /// mounted on it ([`Mounted`]), one box each where its pose puts it: together they never
    /// move, and a body, a ray and a swept shape meet their triangles as they meet a prism's
    /// surface. A query that meets a mounted box says which ([`Strike::mounted`], counted
    /// from 0). Nothing is inserted until every mesh and every box checked out; a mesh is
    /// checked as [`check_mesh`] says.
    pub fn add_fixed_meshes(
        &mut self,
        id: EntityId,
        meshes: &[TriMesh],
        mounted: &[(Pose, [f64; 3])],
        material: Material,
    ) -> Result<(), SimError> {
        self.check_new(id)?;
        if meshes.is_empty() {
            return Err(SimError::BadInput(format!(
                "entity {id} has no collision meshes; a fixed collider needs at least one"
            )));
        }
        if mounted.len() > MAX_MOUNTED {
            return Err(SimError::BadInput(format!(
                "entity {id} has {} colliders mounted on it, and an entity carries at most \
                 {MAX_MOUNTED}; give the entity a model with fewer attachments that declare a \
                 collider",
                mounted.len()
            )));
        }
        let material = check_material(id, material)?;
        let mut triangles = 0usize;
        for (n, mesh) in meshes.iter().enumerate() {
            check_mesh(id, n, mesh)?;
            triangles = triangles.saturating_add(mesh.triangle_count());
        }
        if triangles > MAX_FIXED_MODEL_TRIANGLES {
            return Err(SimError::BadInput(format!(
                "entity {id} has {} triangles in {} collision meshes, and the most one model \
                 has is {MAX_FIXED_MODEL_TRIANGLES}; give the model a file with fewer or \
                 smaller collision meshes",
                triangles,
                meshes.len()
            )));
        }
        let mut colliders = Vec::with_capacity(meshes.len() + mounted.len());
        for (n, mesh) in meshes.iter().enumerate() {
            let mut collider = mended_collider(
                &mesh.positions,
                &mesh.indices,
                &format!("the collision mesh {n} of entity {id}"),
            )?;
            collider.set_friction(material.friction);
            collider.set_restitution(material.restitution);
            colliders.push(collider);
        }
        for (n, (pose, half)) in mounted.iter().enumerate() {
            let half = check_half_extents(id, *half).map_err(|e| mounted_box(n, e))?;
            let pose = check_pose(id, *pose).map_err(|e| mounted_box(n, e))?;
            let [hx, hy, hz] = half;
            let mut collider = ColliderBuilder::cuboid(hx, hy, hz)
                .translation(vector(pose.position))
                .friction(material.friction)
                .restitution(material.restitution)
                .build();
            collider.set_rotation(rotation(pose.rotation));
            colliders.push(collider);
        }
        // One fixed body at the origin of the world: each mesh is where the world axes put
        // it, each box where its pose does.
        let handle = self.world.insert_body(owned(fixed_body(rest()), id));
        for collider in colliders {
            self.world.insert_collider(collider, Some(handle));
        }
        self.bodies.insert(id, handle);
        self.own_colliders.insert(id, meshes.len());
        Ok(())
    }

    /// A fixed triangle mesh for entity `id` in the frame `pose` puts: the surface of a
    /// prism, its walls, roof and floor, standing on the base of the pose. Never moves; a
    /// body, a ray and a swept shape meet its triangles as they meet a box's faces. Nothing
    /// is inserted until the mesh checked out.
    pub fn add_fixed_prism(
        &mut self,
        id: EntityId,
        pose: Pose,
        mesh: &gamecraft_world::prism::PrismMesh,
        material: Material,
    ) -> Result<(), SimError> {
        self.check_new(id)?;
        let material = check_material(id, material)?;
        let pose = check_pose(id, pose)?;
        if mesh.triangle_count() == 0 {
            return Err(SimError::BadInput(format!(
                "the surface of entity {id} has no triangles; a prism needs at least one"
            )));
        }
        if mesh.triangle_count() > MAX_MESH_TRIANGLES {
            return Err(SimError::BadInput(format!(
                "the surface of entity {id} has {} triangles, and the most is \
                 {MAX_MESH_TRIANGLES}; give the prism fewer points or fewer holes",
                mesh.triangle_count()
            )));
        }
        if mesh.positions.len() > MAX_MESH_VERTICES {
            return Err(SimError::BadInput(format!(
                "the surface of entity {id} has {} vertices, and the most is \
                 {MAX_MESH_VERTICES}; give the prism fewer points or fewer holes",
                mesh.positions.len()
            )));
        }
        for (n, vertex) in mesh.positions.iter().enumerate() {
            for (component, value) in COMPONENTS.into_iter().zip(*vertex) {
                if !value.is_finite() {
                    return Err(SimError::BadInput(format!(
                        "vertex {n} of the surface of entity {id} is not a finite number \
                         ({component} is {value}); give metres"
                    )));
                }
            }
        }
        let last = u32::try_from(mesh.positions.len().saturating_sub(1)).unwrap_or(u32::MAX);
        for (n, triangle) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
            for vertex in triangle {
                if *vertex > last {
                    return Err(SimError::BadInput(format!(
                        "triangle {n} of the surface of entity {id} names vertex {vertex}, \
                         which does not exist: the surface has {} vertices, 0 to {last}",
                        mesh.positions.len()
                    )));
                }
            }
        }
        let mut collider = mesh_collider(mesh).map_err(|e| match e {
            SimError::BadInput(why) => {
                SimError::BadInput(format!("the surface of entity {id} {why}"))
            }
            other => other,
        })?;
        collider.set_translation(vector(pose.position));
        collider.set_rotation(rotation(pose.rotation));
        collider.set_friction(material.friction);
        collider.set_restitution(material.restitution);
        // One fixed body at the origin of the world: the surface is where its pose puts it.
        let handle = self.world.insert_body(owned(fixed_body(rest()), id));
        self.world.insert_collider(collider, Some(handle));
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
        self.add_dynamic_mounted(id, pose, shape, at, dynamic, material, &[])
    }

    /// The mass of a body and all it carries, kilograms: [`Physics::add_dynamic_mounted`].
    pub(crate) fn carried(mass_kg: f64, mounted: &[Mounted]) -> f64 {
        mounted.iter().fold(mass_kg, |total, m| total + m.mass_kg)
    }

    /// How many colliders are mounted on a body besides its own.
    fn mounted_count(&self) -> usize {
        self.every_body()
            .filter_map(|(id, handle)| {
                let colliders = self.world.bodies.get(*handle)?.colliders().len();
                let own = self.own_colliders.get(id).copied().unwrap_or(colliders);
                colliders.checked_sub(own)
            })
            .sum()
    }

    /// [`Physics::add_dynamic`] with colliders `mounted` on the body besides its own: one box
    /// each, where its `pose` puts it in the body's frame, colliding as the body does. The
    /// body weighs `dynamic.mass_kg` and what the boxes weigh: the library adds the mass
    /// properties of every collider to the body's, so its centre of mass is that of the whole
    /// and it tips, rolls and is pushed as what it carries makes it. A box that weighs 0 only
    /// collides. The body is heavy for a character to push ([`CHARACTER_PUSH_MASS_KG`]) when
    /// the whole of it is. Nothing is inserted until every box checked out.
    #[allow(clippy::too_many_arguments)]
    pub fn add_dynamic_mounted(
        &mut self,
        id: EntityId,
        pose: Pose,
        shape: Shape,
        at: [f64; 3],
        dynamic: Dynamic,
        material: Material,
        mounted: &[Mounted],
    ) -> Result<(), SimError> {
        shape.check(id)?;
        if mounted.len() > MAX_MOUNTED {
            return Err(SimError::BadInput(format!(
                "entity {id} has {} colliders mounted on its body, and a body carries at most \
                 {MAX_MOUNTED}; give the entity a model with fewer attachments that declare a \
                 collider",
                mounted.len()
            )));
        }
        let material = check_material(id, material)?;
        let mut boxes = Vec::with_capacity(mounted.len());
        for (n, m) in mounted.iter().enumerate() {
            let half = check_half_extents(id, m.half).map_err(|e| mounted_box(n, e))?;
            let pose = check_pose(id, m.pose).map_err(|e| mounted_box(n, e))?;
            let mass_kg = check_mounted_mass(id, m.mass_kg).map_err(|e| mounted_box(n, e))?;
            boxes.push((pose, half, mass_kg));
        }
        let heavy = Self::carried(dynamic.mass_kg, mounted) > CHARACTER_PUSH_MASS_KG;
        // How many colliders of its own the shape puts on the body, before the shape is
        // given away.
        let own = shape.own_count();
        self.add_shape(
            id,
            pose,
            shape,
            at,
            Some((dynamic.mass_kg, dynamic.velocity)),
            heavy,
            material,
        )?;
        let Some(&handle) = self.bodies.get(&id) else {
            return Err(SimError::NoBody(id));
        };
        self.own_colliders.insert(id, own);
        for ((pose, half, mass_kg), _) in boxes.into_iter().zip(mounted) {
            let [hx, hy, hz] = half;
            // What it meets: every layer, on the upper copy when the whole body is too heavy
            // for a character to push ([`HIGH`]); [`Physics::set_groups`] gives it its own.
            let everywhere = Groups {
                on: LOW,
                with: u32::MAX,
            };
            let mut collider = ColliderBuilder::cuboid(hx, hy, hz)
                .translation(vector(pose.position))
                .friction(material.friction)
                .restitution(material.restitution)
                .mass(mass_kg)
                .collision_groups(everywhere.interaction(heavy))
                .build();
            collider.set_rotation(rotation(pose.rotation));
            self.world.insert_collider(collider, Some(handle));
        }
        Ok(())
    }

    /// What the body of entity `id` weighs with all it carries, kilograms, and where its
    /// centre of mass is, metres on the world axes: the library's own, after the last step
    /// (a body at rest, exactly where it stands).
    pub fn mass_properties(&self, id: EntityId) -> Result<(f64, [f64; 3]), SimError> {
        let body = self.body(id)?;
        let mass = body.mass();
        let centre = body.center_of_mass();
        let centre = [centre.x, centre.y, centre.z];
        Ok((mass, centre))
    }

    /// What the brakes of the vehicle `id` can do now, metres per second squared at full
    /// brake: over every wheel that stood on something in its last step, the lesser of its
    /// brake's force at its tyre and of what its tyre may hold where it stands (its load, the
    /// share the surface under it leaves of its grip, the soil's strength on soft ground),
    /// over the mass they stop ([`Physics::stopped_mass_kg`]). A wheel in the air brakes
    /// nothing; a vehicle that has not stepped yet is read from its data alone, every wheel
    /// counted and nothing capping it. Infinite, more than any stop asks, for what is no
    /// vehicle here or weighs nothing.
    pub(crate) fn braking_mps2(&self, id: EntityId) -> f64 {
        let Some(vehicle) = self.vehicles.get(&id) else {
            return f64::INFINITY;
        };
        let spec = &vehicle.spec;
        let count = spec.wheels.len();
        let mass_kg = self.stopped_mass_kg(vehicle.chassis);
        if count == 0 || !(mass_kg.is_finite() && mass_kg > 0.0) {
            return f64::INFINITY;
        }
        let stepped = vehicle.ticks.len() == count;
        let steers: Vec<bool> = spec.wheels.iter().map(|wheel| wheel.steer).collect();
        let named = spec
            .brakes
            .as_ref()
            .map(|brakes| brakes.front_over(&steers));
        let front = named.as_deref().unwrap_or(&[]);
        let mut force_n = 0.0;
        for (index, wheel) in spec.wheels.iter().enumerate() {
            let tick = vehicle.ticks.get(index);
            if stepped && tick.is_none_or(|tick| !tick.contact) {
                continue;
            }
            let by_brake_n = match &spec.brakes {
                Some(brakes) if wheel.radius > 0.0 => {
                    brakes.torque_at(index, count, front) / wheel.radius
                }
                Some(_) => 0.0,
                None => spec.brake_force_n / count as f64,
            };
            let mut hold_n = by_brake_n;
            if stepped
                && let (Some(tick), Some(model)) = (tick, vehicle.model.wheels.get(index))
                && model.grip.reference_load_n > 0.0
                && tick.tyre_peak_force_n.is_finite()
                && tick.tyre_peak_force_n > 0.0
            {
                let load_n = tick.tyre_peak_force_n;
                let surface = vehicle
                    .surfaces
                    .get(index)
                    .and_then(|on| on.as_ref())
                    .map_or(1.0, |(_, share)| *share);
                let friction = model.grip.friction(load_n) * surface;
                let friction = tick
                    .soil_friction
                    .map_or(friction, |soil| friction.min(soil));
                hold_n = hold_n.min(friction * load_n);
            }
            if hold_n.is_finite() && hold_n > 0.0 {
                force_n += hold_n;
            }
        }
        force_n / mass_kg
    }

    /// The bodies a vehicle's chassis takes along, itself first: every dynamic body a joint
    /// holds to it, along the joints, as far as
    /// [`gamecraft_world::limits::ACTUATOR_CHAIN_MAX`] joints away; each once, so a cycle
    /// ends where it closes; not past the chassis of another vehicle, which carries itself
    /// with its own wheels. The body alone, and no walk at all, where no joint holds anything
    /// to the chassis.
    fn carried_bodies(&self, chassis: RigidBodyHandle) -> Vec<RigidBodyHandle> {
        let joints = &self.world.impulse_joints;
        if joints.is_empty() || joints.attached_enabled_joints(chassis).next().is_none() {
            return vec![chassis];
        }
        let stops = self
            .vehicles
            .values()
            .map(|vehicle| vehicle.chassis)
            .filter(|handle| *handle != chassis)
            .collect();
        Self::walked(chassis, joints, &self.world.bodies, &stops)
    }

    /// The walk of [`Physics::carried_bodies`], from what it needs of the library: a joint
    /// further each round, from the chassis; a body in `stops` ends the walk, as one without
    /// a dynamic body does. The others follow the chassis in the order of the library's
    /// handles, so the sums over them come out with the same bits on every run.
    fn walked(
        chassis: RigidBodyHandle,
        joints: &ImpulseJointSet,
        bodies: &RigidBodySet,
        stops: &HashSet<RigidBodyHandle>,
    ) -> Vec<RigidBodyHandle> {
        let mut members = vec![chassis];
        let mut seen = HashSet::from([chassis]);
        let mut frontier = vec![chassis];
        for _ in 0..gamecraft_world::limits::ACTUATOR_CHAIN_MAX {
            let mut next = Vec::new();
            for handle in &frontier {
                for (a, b, _, _) in joints.attached_enabled_joints(*handle) {
                    let other = if a == *handle { b } else { a };
                    if seen.contains(&other) || stops.contains(&other) {
                        continue;
                    }
                    if !bodies.get(other).is_some_and(RigidBody::is_dynamic) {
                        continue;
                    }
                    seen.insert(other);
                    next.push(other);
                }
            }
            if next.is_empty() {
                break;
            }
            frontier.clone_from(&next);
            members.append(&mut next);
        }
        if let Some((_, rest)) = members.split_first_mut() {
            rest.sort_unstable_by_key(|handle| handle.0.into_raw_parts());
        }
        members
    }

    /// What the chassis of a vehicle takes along ([`Carried`]), as the world stands: its own
    /// mass, centre of mass and inertia while no joint holds a dynamic body to it, to the
    /// bit; otherwise those of all it carries together ([`Physics::carried_bodies`]), each
    /// with the inertia about its own centre and what its mass at its distance adds, about
    /// the centre of all of them. `None` without such a body. Where a body carried cannot be
    /// turned about some axis (an inertia without an inverse) or the sum is not finite, the
    /// chassis is carried alone: what the wheels had before anything was counted.
    fn carried_of(&self, chassis: RigidBodyHandle) -> Option<Carried> {
        let body = self.world.bodies.get(chassis)?;
        let props = body.mass_properties();
        let inertia = props.effective_world_inv_inertia;
        let rows = [
            [inertia.m11, inertia.m12, inertia.m13],
            [inertia.m12, inertia.m22, inertia.m23],
            [inertia.m13, inertia.m23, inertia.m33],
        ];
        let centre = body.center_of_mass();
        let mut carried = Carried {
            mass_kg: body.mass(),
            centre: [centre.x, centre.y, centre.z],
            inverse_inertia: rows,
            inertia: mat_inverse(rows).unwrap_or([[0.0; 3]; 3]),
            jointed: false,
            felt: None,
        };
        let members = self.carried_bodies(chassis);
        if members.len() == 1 {
            return Some(carried);
        }
        // The centre of all of them.
        let mut mass_kg = 0.0;
        let mut moment = [0.0; 3];
        for handle in &members {
            let Some(body) = self.world.bodies.get(*handle) else {
                continue;
            };
            let (mass, centre) = (body.mass(), body.center_of_mass());
            if !(mass.is_finite() && mass > 0.0) {
                continue;
            }
            mass_kg += mass;
            moment = add(moment, scale([centre.x, centre.y, centre.z], mass));
        }
        if !(mass_kg.is_finite() && mass_kg > 0.0) {
            return Some(carried);
        }
        let centre = scale(moment, 1.0 / mass_kg);
        // The inertia of all of them about that centre.
        let mut about = [[0.0; 3]; 3];
        for handle in &members {
            let Some(body) = self.world.bodies.get(*handle) else {
                continue;
            };
            let (mass, at) = (body.mass(), body.center_of_mass());
            if !(mass.is_finite() && mass > 0.0) {
                continue;
            }
            let inertia = body.mass_properties().effective_world_inv_inertia;
            let rows = [
                [inertia.m11, inertia.m12, inertia.m13],
                [inertia.m12, inertia.m22, inertia.m23],
                [inertia.m13, inertia.m23, inertia.m33],
            ];
            let Some(own) = mat_inverse(rows) else {
                return Some(carried);
            };
            // Its arm from the common centre adds its mass times the square of the arm
            // less the product of its components (`m (|d|^2 E - d d^T)`).
            let arm = sub([at.x, at.y, at.z], centre);
            let square = arm[0] * arm[0] + arm[1] * arm[1] + arm[2] * arm[2];
            for (r, (row, own_row)) in about.iter_mut().zip(own).enumerate() {
                for (c, (cell, own)) in row.iter_mut().zip(own_row).enumerate() {
                    let along = if r == c { square } else { 0.0 };
                    let arm_r = arm.get(r).copied().unwrap_or(0.0);
                    let arm_c = arm.get(c).copied().unwrap_or(0.0);
                    *cell += own + mass * (along - arm_r * arm_c);
                }
            }
        }
        let Some(inertia) = mat_inverse(about) else {
            return Some(carried);
        };
        if !(mass_kg.is_finite()
            && centre.into_iter().all(f64::is_finite)
            && about.into_iter().flatten().all(f64::is_finite)
            && inertia.into_iter().flatten().all(f64::is_finite))
        {
            return Some(carried);
        }
        carried.mass_kg = mass_kg;
        carried.centre = centre;
        carried.inertia = about;
        carried.inverse_inertia = inertia;
        carried.jointed = true;
        carried.felt = self.felt_of(&members, centre);
        Some(carried)
    }

    /// What rests on the vehicle whose chassis is `chassis` without a joint
    /// ([`Resting`]): the force the library's last step gave its bodies (the chassis and
    /// every body it carries, [`Physics::carried_bodies`]) through their contacts with
    /// dynamic bodies that are not among them (a crate in the bed, a loose body on a
    /// flatbed, the machine it is pushed by), and the moment of that force about `centre`,
    /// the copy's centre of mass. The ground, fixed bodies and characters (whose bodies the
    /// engine moves itself) are not loads; what a joint holds is carried as mass instead.
    ///
    /// The library keeps, for each contact point, the normal impulse of the whole step
    /// (over its substeps) and, for each manifold, the friction impulse of its last substep
    /// in the world (the simplified friction the engine's world solves with): the friction
    /// of the step is that one scaled as the normal impulse of the step is to that of its
    /// last substep, at most [`SUBSTEPS`] times it. Both act at the point the normal impulses
    /// weigh to. The manifolds are summed in the order of their colliders' handles, at most
    /// [`RESTING_MANIFOLDS_MAX`] of them; a manifold whose numbers are not finite is left out.
    fn resting_on(&self, chassis: RigidBodyHandle, centre: [f64; 3]) -> Resting {
        let dt = self.world.integration_parameters.dt;
        if !(dt.is_finite() && dt > 0.0) || self.world.narrow_phase.contact_pairs().next().is_none()
        {
            return Resting::NONE;
        }
        let members = self.carried_bodies(chassis);
        // Per manifold: the colliders' handles (the vehicle's first), its order in the pair,
        // the force on the vehicle's body and where it acts.
        let mut found: Vec<(ManifoldKey, [f64; 3], [f64; 3])> = Vec::new();
        'members: for member in &members {
            let Some(body) = self.world.bodies.get(*member) else {
                continue;
            };
            for own in body.colliders() {
                for pair in self.world.narrow_phase.contact_pairs_with(*own) {
                    let (first, other) = if pair.collider1 == *own {
                        (true, pair.collider2)
                    } else {
                        (false, pair.collider1)
                    };
                    let Some(parent) = self.world.colliders.get(other).and_then(Collider::parent)
                    else {
                        continue;
                    };
                    if members.contains(&parent)
                        || !self
                            .world
                            .bodies
                            .get(parent)
                            .is_some_and(RigidBody::is_dynamic)
                    {
                        continue;
                    }
                    let (Some(rigid), Some(placed)) =
                        (pair.rigid(), self.world.colliders.get(pair.collider1))
                    else {
                        continue;
                    };
                    let placed = placed.position();
                    for (index, manifold) in rigid.solver_manifolds().iter().enumerate() {
                        let mut total = 0.0;
                        let mut last = 0.0;
                        let mut weighed = [0.0; 3];
                        let mut friction: Option<Vector> = None;
                        for contact in &manifold.points {
                            let impulse = contact.data.impulse;
                            if !(impulse.is_finite() && impulse > 0.0) {
                                continue;
                            }
                            let at = placed.transform_point(contact.local_p1);
                            total += impulse;
                            if contact.data.warmstart_impulse.is_finite()
                                && contact.data.warmstart_impulse > 0.0
                            {
                                last += contact.data.warmstart_impulse;
                            }
                            weighed = add(weighed, scale([at.x, at.y, at.z], impulse));
                            if friction.is_none() {
                                friction = Some(contact.data.warmstart_tangent_world);
                            }
                        }
                        if !(total.is_finite() && total > 0.0) {
                            continue;
                        }
                        let at = scale(weighed, 1.0 / total);
                        // The library's normal points from the first collider to the second;
                        // the first body is pushed against it.
                        let n = manifold.data.normal;
                        let mut on_first = scale([n.x, n.y, n.z], -total);
                        let share = if last > 0.0 {
                            (total / last).min(SUBSTEPS as f64)
                        } else {
                            0.0
                        };
                        if let Some(t) = friction
                            && share > 0.0
                        {
                            on_first = add(on_first, scale([t.x, t.y, t.z], share));
                        }
                        let force = scale(on_first, if first { 1.0 / dt } else { -1.0 / dt });
                        if !(force.into_iter().chain(at).all(f64::is_finite)) {
                            continue;
                        }
                        let key = |handle: ColliderHandle| handle.0.into_raw_parts();
                        found.push(((key(*own), key(other), index), force, at));
                        if found.len() >= RESTING_MANIFOLDS_MAX {
                            break 'members;
                        }
                    }
                }
            }
        }
        if found.is_empty() {
            return Resting::NONE;
        }
        found.sort_unstable_by_key(|(key, _, _)| *key);
        let mut resting = Resting::NONE;
        for (_, force, at) in found {
            resting.force = add(resting.force, force);
            resting.torque = add(resting.torque, cross(sub(at, centre), force));
        }
        if !(resting
            .force
            .into_iter()
            .chain(resting.torque)
            .all(f64::is_finite))
        {
            return Resting::NONE;
        }
        resting
    }

    /// What the drive of entity `id`'s actuator turns about its axis, kg m2 (moves along it,
    /// kilograms): all that hangs from the joint on the entity's side, as it stands, as one
    /// body, at most [`gamecraft_world::limits::ACTUATOR_CHAIN_MAX`] joints away. `None`
    /// without an actuator, and where the joints lead round to its other body.
    pub(crate) fn driven_inertia(&self, id: EntityId) -> Option<f64> {
        let axis = self.actuated.get(&id).copied()?;
        let joint = self.joints.get(&id).copied()?;
        let from = self.bodies.get(&id).copied()?;
        let joints = &self.world.impulse_joints;
        let driven = joints.get(joint)?;
        let other = if driven.body1() == from {
            driven.body2()
        } else {
            driven.body1()
        };
        let frame = *self.world.bodies.get(driven.body1())?.position() * driven.data.local_frame1;
        let (way, rotary) = match axis {
            JointAxis::LinX => (Vector::X, false),
            JointAxis::LinY => (Vector::Y, false),
            JointAxis::LinZ => (Vector::Z, false),
            JointAxis::AngX => (Vector::X, true),
            JointAxis::AngY => (Vector::Y, true),
            JointAxis::AngZ => (Vector::Z, true),
        };
        let way = frame.rotation.mul_vec3(way);
        let mut hangs = vec![from];
        let mut reached = 0;
        for _ in 0..gamecraft_world::limits::ACTUATOR_CHAIN_MAX {
            let holders = hangs.get(reached..).unwrap_or_default().to_vec();
            if holders.is_empty() {
                break;
            }
            reached = hangs.len();
            for holder in holders {
                for (a, b, handle, _) in joints.attached_enabled_joints(holder) {
                    let there = if a == holder { b } else { a };
                    let dynamic = self.world.bodies.get(there).is_some_and(|b| b.is_dynamic());
                    if handle == joint || !dynamic || hangs.contains(&there) {
                        continue;
                    }
                    if there == other {
                        return None;
                    }
                    hangs.push(there);
                }
            }
        }
        let mut total = 0.0;
        for handle in hangs {
            let body = self.world.bodies.get(handle)?;
            let from_axis = body.center_of_mass() - frame.translation;
            total += if rotary {
                let arm = from_axis.cross(way);
                let own = body.mass_properties().effective_angular_inertia();
                way.dot(own.mul_vec(way)) + body.mass() * squared(arm)
            } else {
                body.mass()
            };
        }
        (total.is_finite() && total > 0.0).then_some(total)
    }

    /// What a push on the chassis, the first of `members` ([`Physics::carried_bodies`]),
    /// moves of them, about `centre` ([`chain::felt`]): a body that a joint leaves a way to go
    /// is moved only in the ways the joint holds it, whatever drives the joint. What the
    /// drives, the ends of the limits and the bodies' own touch give is in how the chassis
    /// goes without the push ([`Went`]). Of joints that close a ring the first way to a body
    /// counts. `None` where every joint holds its body fast.
    fn felt_of(&self, members: &[RigidBodyHandle], centre: [f64; 3]) -> Option<Felt> {
        let link = |handle: RigidBodyHandle, holder: Option<usize>, freedoms: Vec<Freedom>| {
            let body = self.world.bodies.get(handle)?;
            let inertia = body.mass_properties().effective_angular_inertia();
            Some(chain::Link {
                holder,
                mass: body.mass(),
                centre: DVec3::from_array(vector_to_array(body.center_of_mass())),
                inertia: DMat3::from_cols_array_2d(
                    &[Vector::X, Vector::Y, Vector::Z]
                        .map(|axis| vector_to_array(inertia.mul_vec(axis))),
                ),
                freedoms,
            })
        };
        let chassis = *members.first()?;
        let mut placed = vec![chassis];
        let mut links = vec![link(chassis, None, Vec::new())?];
        let mut next = 0;
        while let Some(&holder) = placed.get(next) {
            let mut found: Vec<(RigidBodyHandle, Vec<Freedom>)> = Vec::new();
            for (a, b, _, joint) in self.world.impulse_joints.attached_enabled_joints(holder) {
                let other = if a == holder { b } else { a };
                if members.contains(&other)
                    && !placed.contains(&other)
                    && !found.iter().any(|(handle, _)| *handle == other)
                {
                    found.push((other, self.freedoms_of(joint)));
                }
            }
            found.sort_unstable_by_key(|(handle, _)| handle.0.into_raw_parts());
            for (handle, freedoms) in found {
                links.push(link(handle, Some(next), freedoms)?);
                placed.push(handle);
            }
            next += 1;
        }
        if links.iter().all(|link| link.freedoms.is_empty()) {
            return None;
        }
        chain::felt(&links, DVec3::from_array(centre))
    }

    /// The ways `joint` leaves its two bodies to go against each other, on the axes of its
    /// frame as they stand.
    fn freedoms_of(&self, joint: &ImpulseJoint) -> Vec<Freedom> {
        let Some(first) = self.world.bodies.get(joint.body1()) else {
            return Vec::new();
        };
        let frame = *first.position() * joint.data.local_frame1;
        let point = DVec3::from_array(vector_to_array(frame.translation));
        [
            (JointAxesMask::LIN_X, Vector::X, false),
            (JointAxesMask::LIN_Y, Vector::Y, false),
            (JointAxesMask::LIN_Z, Vector::Z, false),
            (JointAxesMask::ANG_X, Vector::X, true),
            (JointAxesMask::ANG_Y, Vector::Y, true),
            (JointAxesMask::ANG_Z, Vector::Z, true),
        ]
        .into_iter()
        .filter(|(way, _, _)| !joint.data.locked_axes.contains(*way))
        .map(|(_, axis, rotary)| Freedom {
            axis: DVec3::from_array(vector_to_array(frame.rotation.mul_vec3(axis))),
            point,
            rotary,
        })
        .collect()
    }

    /// The mass the brakes of the body `chassis` stop, kilograms: its own with all it
    /// carries, and that of every dynamic body a joint holds to it, along the joints, as far
    /// as [`gamecraft_world::limits::ACTUATOR_CHAIN_MAX`] joints away (a bed that hinges on a
    /// machine, what it carries, a trailer). Each once, summed in id order of the entities:
    /// the same bits on every run.
    fn stopped_mass_kg(&self, chassis: RigidBodyHandle) -> f64 {
        let mut joined = HashSet::from([chassis]);
        for _ in 0..gamecraft_world::limits::ACTUATOR_CHAIN_MAX {
            let mut more = HashSet::new();
            for (_, joint) in self.world.impulse_joints.iter() {
                let (a, b) = (joint.body1(), joint.body2());
                if joined.contains(&a) && !joined.contains(&b) {
                    more.insert(b);
                } else if joined.contains(&b) && !joined.contains(&a) {
                    more.insert(a);
                }
            }
            if more.is_empty() {
                break;
            }
            joined.extend(more);
        }
        let mut mass_kg = 0.0;
        for id in &self.dynamic {
            if let Some(handle) = self.bodies.get(id)
                && joined.contains(handle)
                && let Some(body) = self.world.bodies.get(*handle)
            {
                mass_kg += body.mass();
            }
        }
        mass_kg
    }

    /// Moves the centre of mass of the dynamic body of entity `id` by `offset_m`, metres along
    /// the body's own axes, from where its colliders put it (a `body` component's
    /// `centre_of_mass_offset_m`): once, on a body just made. Every collider that weighs
    /// keeps its mass and its inertia and has its own centre moved by the offset, so the
    /// library's sum of them, the body's, has the same mass, the same inertia about its
    /// centre and that centre `offset_m` further: the same body, weighing somewhere else.
    /// It stays so when the library adds the colliders up again.
    ///
    /// Refused, naming the field, when a number is not finite or beyond
    /// [`BODY_CENTRE_OFFSET_MAX_M`], and when the centre asked for lies more than
    /// [`BODY_CENTRE_BEYOND_BOUNDS_MAX_M`] outside the box around the body's colliders;
    /// nothing changes then. An offset of zero changes nothing at all.
    pub fn shift_centre_of_mass(
        &mut self,
        id: EntityId,
        offset_m: [f64; 3],
    ) -> Result<(), SimError> {
        const FIELD: &str = "body.centre_of_mass_offset_m";
        let [ox, oy, oz] = offset_m;
        for (axis, value) in COMPONENTS.into_iter().zip(offset_m) {
            if !value.is_finite() || value.abs() > BODY_CENTRE_OFFSET_MAX_M {
                return Err(SimError::BadInput(format!(
                    "the `{FIELD}` of entity {id}: {axis} is {value} m, and it must be a finite \
                     number from -{BODY_CENTRE_OFFSET_MAX_M} to {BODY_CENTRE_OFFSET_MAX_M} m; \
                     give [0, 0, 0] for the centre the body's shape has"
                )));
            }
        }
        if offset_m == [0.0; 3] {
            return Ok(());
        }
        let handle = self.dynamic_handle(id)?;
        let Some(body) = self.world.bodies.get_mut(handle) else {
            return Err(SimError::NoBody(id));
        };
        let handles: Vec<ColliderHandle> = body.colliders().to_vec();
        // The box around the body's colliders, in the body's own frame.
        let mut low = [f64::INFINITY; 3];
        let mut high = [f64::NEG_INFINITY; 3];
        for collider in handles.iter().filter_map(|h| self.world.colliders.get(*h)) {
            let Some(at) = collider.position_wrt_parent() else {
                continue;
            };
            let aabb = collider.shape().compute_aabb(at);
            let mins = [aabb.mins.x, aabb.mins.y, aabb.mins.z];
            let maxs = [aabb.maxs.x, aabb.maxs.y, aabb.maxs.z];
            for ((low, high), (min, max)) in low
                .iter_mut()
                .zip(&mut high)
                .zip(mins.into_iter().zip(maxs))
            {
                *low = (*low).min(min);
                *high = (*high).max(max);
            }
        }
        let centre = body.mass_properties().local_mprops.local_com;
        let centre = [centre.x, centre.y, centre.z];
        for (((axis, offset), centre), (low, high)) in COMPONENTS
            .into_iter()
            .zip(offset_m)
            .zip(centre)
            .zip(low.into_iter().zip(high))
        {
            let (least, most) = (
                low - BODY_CENTRE_BEYOND_BOUNDS_MAX_M,
                high + BODY_CENTRE_BEYOND_BOUNDS_MAX_M,
            );
            let asked = centre + offset;
            // Also what a body without a box to measure against answers: nothing is within
            // no bounds.
            if !(least..=most).contains(&asked) {
                let nearest = if least <= most {
                    asked.clamp(least, most) - centre
                } else {
                    0.0
                };
                return Err(SimError::BadInput(format!(
                    "the `{FIELD}` of entity {id}: {axis} is {offset} m, which puts the centre \
                     of mass at {asked} m on the body's own {axis} axis, and its colliders \
                     reach from {low} to {high} m there; the centre may lie at most \
                     {BODY_CENTRE_BEYOND_BOUNDS_MAX_M} m outside them, so the nearest offset \
                     is {nearest} m. The body is left out until the offset is one it can have"
                )));
            }
        }
        let shift = Vector::new(ox, oy, oz);
        for handle in handles {
            let Some(collider) = self.world.colliders.get_mut(handle) else {
                continue;
            };
            let Some(turned) = collider.position_wrt_parent().map(|at| at.rotation) else {
                continue;
            };
            let mut own = collider.mass_properties();
            // A collider that weighs nothing has no centre to move.
            if own.inv_mass == 0.0 {
                continue;
            }
            // Its mass properties are in its own frame: the offset as that frame sees it.
            own.local_com += turned.inverse() * shift;
            collider.set_mass_properties(own);
        }
        body.recompute_mass_properties_from_colliders(&self.world.colliders);
        Ok(())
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
        let (shape, centre, samples) = terrain_of(field)?;
        let collider = ColliderBuilder::new(shape)
            .translation(centre)
            .friction(TERRAIN_FRICTION)
            .restitution(0.0);
        self.remove_terrain();
        self.terrain = Some(self.world.insert_collider(collider, None));
        self.terrain_samples = self.terrain_samples.saturating_add(samples);
        Ok(())
    }

    /// The terrain for a query in a world the physics holds no collider for (nothing moves in
    /// it yet): the very shape [`Physics::set_terrain`] would have inserted, where it would
    /// have stood, kept apart from the world so that nothing is inserted behind the
    /// simulation's back.
    pub(crate) fn spare_terrain(field: &HeightField) -> Result<Standing, SimError> {
        let (shape, at, _) = terrain_of(field)?;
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
            // A vehicle asleep on the body wakes: what it stood on goes.
            let colliders: Vec<ColliderHandle> = self
                .world
                .bodies
                .get(handle)
                .map(|body| body.colliders().to_vec())
                .unwrap_or_default();
            self.wake_vehicles_on(&colliders);
            // The library takes the joints of the body along, this entity's own and those
            // that held another to it: their handles go from the map.
            self.world.remove_body(handle);
            self.weighed.remove(&id);
            self.joints
                .retain(|_, joint| self.world.impulse_joints.contains(*joint));
            self.actuated.retain(|id, _| self.joints.contains_key(id));
            self.own_colliders.remove(&id);
            // A vehicle is the body: it goes with it, and how far its wheels have compressed
            // waits for the vehicle the next take-over makes on the body's successor.
            if let Some(vehicle) = self.vehicles.remove(&id) {
                self.parked
                    .insert(id, (vehicle.state, vehicle.spin, vehicle.spec.zones));
            }
            if was_dynamic {
                self.dynamic.remove(&id);
            }
            return true;
        }
        if let Some(handle) = self.grounds.remove(&id) {
            self.wake_vehicles_on(&[handle]);
            self.world.remove_collider(handle);
            return true;
        }
        false
    }

    /// Whether entity `id` has a ground in the world, a fixed triangle mesh that is nobody's
    /// collider ([`Self::add_fixed_trimesh`]).
    #[cfg(test)]
    pub(crate) fn has_ground(&self, id: EntityId) -> bool {
        self.grounds.contains_key(&id)
    }

    /// Takes the ground of entity `id` out of the world, a fixed triangle mesh that is
    /// nobody's collider ([`Self::add_fixed_trimesh`]); whether there was one. A body of the
    /// same entity stays.
    pub fn remove_ground(&mut self, id: EntityId) -> bool {
        if let Some(handle) = self.grounds.remove(&id) {
            self.wake_vehicles_on(&[handle]);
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
        self.bodies.len().saturating_add(self.grounds.len())
            + usize::from(self.terrain.is_some())
            + usize::from(self.anchor.is_some())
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

    /// Every body of an entity, fixed or dynamic, in id order: a walk of all of them,
    /// counted ([`body_walks`]). A town's fixed colliders are bodies too, so nothing a tick
    /// or a state hash does goes through here.
    fn every_body(&self) -> impl Iterator<Item = (&EntityId, &RigidBodyHandle)> {
        BODY_WALKS.with(|walks| walks.set(walks.get().saturating_add(1)));
        self.bodies.iter()
    }

    /// Puts the colliders `from` holds for entity `id` here as a fixed body where they stand
    /// there, whatever moves them there: their shapes are shared, not copied, so a mesh costs
    /// nothing twice. [`Physics::move_fixed`] puts it where it stands later.
    pub(crate) fn mirror(&mut self, from: &Physics, id: EntityId) -> Result<(), SimError> {
        self.check_new(id)?;
        let body = from.body(id)?;
        let mut copies = Vec::with_capacity(body.colliders().len());
        for handle in body.colliders() {
            let Some(collider) = from.world.colliders.get(*handle) else {
                continue;
            };
            let mut copy = ColliderBuilder::new(collider.shared_shape().clone())
                // No mass: the body is fixed here, and the library would else take the
                // collider's mass from its shape each time a body takes it on, which for a
                // mesh is a walk over every triangle (4.5 ms for 65,000 of them).
                .density(0.0)
                .friction(collider.friction())
                .restitution(collider.restitution())
                .collision_groups(collider.collision_groups())
                .build();
            if let Some(at) = collider.position_wrt_parent() {
                copy.set_position(*at);
            }
            copies.push(copy);
        }
        if copies.is_empty() {
            return Err(SimError::NoBody(id));
        }
        let own = copies.len();
        let handle = self.world.insert_body(owned(fixed_body(pose_of(body)), id));
        for copy in copies {
            self.world.insert_collider(copy, Some(handle));
        }
        self.bodies.insert(id, handle);
        self.own_colliders.insert(id, own);
        Ok(())
    }

    /// Lets the body of entity `id` pass every other body this was said of: they meet
    /// everything else, each other never.
    pub(crate) fn pass_others(&mut self, id: EntityId) -> Result<(), SimError> {
        let handles = self.body(id)?.colliders().to_vec();
        let passing = InteractionGroups::new(
            Group::GROUP_1,
            Group::ALL.difference(Group::GROUP_1),
            InteractionTestMode::And,
        );
        for handle in handles {
            if let Some(collider) = self.world.colliders.get_mut(handle) {
                collider.set_solver_groups(passing);
            }
        }
        Ok(())
    }

    /// Whether the world holds a dynamic body: something the step moves.
    pub fn has_dynamic(&self) -> bool {
        !self.dynamic.is_empty()
    }

    /// How many dynamic bodies the world holds.
    pub fn dynamic_count(&self) -> usize {
        self.dynamic.len()
    }

    /// The entities with a dynamic body, in id order.
    pub fn dynamic_ids(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.dynamic.iter().copied()
    }

    /// The entities with a fixed collider, in id order.
    pub fn fixed_ids(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.every_body()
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

    /// Keep a position-based kinematic capsule where the character's body is
    /// ([`CharacterCapsule::of`]). Its collision layers are the character's `groups`, which
    /// let it meet pushable bodies only ([`HIGH`]). `lying`: the character is down, and a
    /// wheel's cast does not meet its capsule ([`Physics::step_vehicles`]). A capsule that
    /// cannot be built (`None`, or one that is not finite) leaves the last one in place.
    pub(crate) fn place_character(
        &mut self,
        id: EntityId,
        capsule: Option<CharacterCapsule>,
        groups: Groups,
        lying: bool,
    ) {
        let Some(CharacterCapsule {
            centre,
            half,
            radius,
        }) = capsule
        else {
            // The last one stays where it is; whether the body lies is still said of it.
            if let Some(held) = self.characters.get_mut(&id) {
                held.lying = lying;
            }
            return;
        };
        let translation = vector(centre);
        if let Some(held) = self.characters.get_mut(&id) {
            if (held.radius, held.half) != (radius, half)
                && let Some(collider) = self.world.colliders.get_mut(held.collider)
            {
                collider.set_shape(segment_capsule(half, radius));
                held.radius = radius;
                held.half = half;
            }
            if held.groups != groups
                && let Some(collider) = self.world.colliders.get_mut(held.collider)
            {
                collider.set_collision_groups(groups.capsule());
                held.groups = groups;
            }
            held.lying = lying;
            if let Some(body) = self.world.bodies.get_mut(held.body)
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
        let collider = ColliderBuilder::new(segment_capsule(half, radius))
            .collision_groups(groups.capsule())
            .friction(0.0)
            .build();
        let (body, collider) = self.world.insert(body, collider);
        self.characters.insert(
            id,
            CharacterCollider {
                body,
                collider,
                half,
                radius,
                groups,
                lying,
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

    /// Advances the world by one tick: [`DT`] seconds in [`SUBSTEPS`] substeps. What was
    /// lent to a vehicle's body so that it lands where the copy of its chassis did
    /// ([`Physics::step_vehicles`]) is on it for the step and off again after it, so nothing
    /// else sees it. The force and the torque the wheels gave are held over the step, as the
    /// library keeps a force until it is reset, and cleared after it. Without parking brakes:
    /// the simulation steps with them by [`Physics::step_parked`].
    pub fn step(&mut self) {
        self.step_parked(&BTreeSet::new());
    }

    /// [`Physics::step`] with `parked` the vehicles on their parking brake this tick. Their
    /// tyres hold them, as those of any vehicle on its brakes do; what the parking brake adds
    /// is that such a vehicle may sleep, as long as its locked tyres give no less than what
    /// pulls it along the ground ([`tyres_hold`]; `docs/design/vehicle-dynamics.md`, *The
    /// parking brake*).
    pub fn step_parked(&mut self, parked: &BTreeSet<EntityId>) {
        for (id, vehicle) in &mut self.vehicles {
            vehicle.parked = parked.contains(id);
        }
        // What is lent to a chassis with jointed bodies goes to all of them, as one body: no
        // joint feels it.
        let world = &self.world;
        let together: Vec<(RigidBodyHandle, Vector, Vector)> = self
            .vehicles
            .values()
            .filter(|vehicle| {
                vehicle.carried.jointed
                    && !vehicle.landing.is_none()
                    && self
                        .world
                        .bodies
                        .get(vehicle.chassis)
                        .is_some_and(|body| !body.is_sleeping())
            })
            .flat_map(|vehicle| {
                let (linear, angular) = (vehicle.landing.linear, vehicle.landing.angular);
                let centre = vehicle.carried.centre;
                let members = self.carried_bodies(vehicle.chassis);
                members.into_iter().filter_map(move |handle| {
                    let body = world.bodies.get(handle)?;
                    let arm = sub(vector_to_array(body.center_of_mass()), centre);
                    let linear = add(linear, cross(angular, arm));
                    Some((handle, vector(linear), vector(angular)))
                })
            })
            .collect();
        // How the chassis go that feel what is jointed to them give way, before the step, and
        // what their wheels hold on them over it ([`Went`]).
        let going: Vec<(EntityId, Went)> = self
            .vehicles
            .iter()
            .filter(|(_, vehicle)| vehicle.carried.felt.is_some())
            .filter_map(|(id, vehicle)| {
                let body = self.world.bodies.get(vehicle.chassis)?;
                let went = Went {
                    going: vector_to_array(body.linvel()),
                    turning: vector_to_array(body.angvel()),
                    force: vector_to_array(body.user_force()),
                    torque: vector_to_array(body.user_torque()),
                };
                Some((*id, went))
            })
            .collect();
        let lent: Vec<(RigidBodyHandle, Vector, Vector)> = self
            .vehicles
            .values()
            .filter(|vehicle| !vehicle.landing.is_none())
            .filter_map(|vehicle| {
                // Nothing is lent to a body that sleeps: it is not stepped.
                let body = self
                    .world
                    .bodies
                    .get(vehicle.chassis)
                    .filter(|body| !body.is_sleeping())?;
                // The body moves by the miss: an impulse. It turns by its miss: the inertia
                // times the angular velocity lent.
                (!vehicle.carried.jointed).then(|| {
                    let inertia = body.mass_properties().effective_world_inv_inertia;
                    let rows = [
                        [inertia.m11, inertia.m12, inertia.m13],
                        [inertia.m12, inertia.m22, inertia.m23],
                        [inertia.m13, inertia.m23, inertia.m33],
                    ];
                    let impulse = vector(vehicle.landing.linear) * body.mass();
                    let torque = mat_inverse(rows)
                        .map(|inertia| vector(mat_vec(inertia, vehicle.landing.angular)))
                        .unwrap_or(Vector::ZERO);
                    (vehicle.chassis, impulse, torque)
                })
            })
            .collect();
        for (handle, linear, angular) in &together {
            if let Some(body) = self.world.bodies.get_mut(*handle) {
                body.set_linvel(body.linvel() + *linear, false);
                body.set_angvel(body.angvel() + *angular, false);
            }
        }
        for (chassis, impulse, torque) in &lent {
            if let Some(body) = self.world.bodies.get_mut(*chassis) {
                body.apply_impulse(*impulse, false);
                body.apply_torque_impulse(*torque, false);
            }
        }
        // What the vehicles that stand on all their wheels and are still had before the step:
        // those still after it are held there ([`Physics::step_vehicles`]). A vehicle on its
        // brakes is held by its tyres, which the wheel step steps, and rests as any other does.
        self.held = self
            .vehicles
            .iter()
            .filter(|(_, vehicle)| vehicle.ticks.iter().all(|tick| tick.contact))
            .filter_map(|(id, vehicle)| {
                let body = self.world.bodies.get(vehicle.chassis)?;
                at_rest(body).then(|| Held {
                    chassis: vehicle.chassis,
                    pose: *body.position(),
                    wheels: vehicle.state.wheels.clone(),
                    rested: vehicle.parked
                        && has_parking_brake(vehicle)
                        && !body.is_sleeping()
                        && !self.drags.iter().any(|drag| drag.body == *id)
                        && parked_long_enough_to_sleep(vehicle),
                })
            })
            .collect();
        let mut held_back = Vec::new();
        for drag in std::mem::take(&mut self.drags) {
            if let Some(handle) = self.bodies.get(&drag.body).copied()
                && let Some(anchor) = self.anchor
                && let Some(body) = self.world.bodies.get(handle)
            {
                let data = drag_joint(&drag, body);
                let joint = self.world.impulse_joints.insert(anchor, handle, data, true);
                held_back.push(joint);
            }
        }
        self.set_rested_wait(0.0);
        self.world.step();
        // What held a point back was over this step alone.
        for joint in held_back {
            self.world.impulse_joints.remove(joint, false);
        }
        self.set_rested_wait(RigidBodyActivation::default_time_until_sleep());
        // What the wheels gave was over this step. A vehicle that sleeps keeps it: whatever
        // wakes it within a step (a touch, a joint) finds the body held up as its last step
        // left it, and not falling a tick's worth before its wheels are stepped again.
        for vehicle in self.vehicles.values() {
            let Some(body) = self
                .world
                .bodies
                .get_mut(vehicle.chassis)
                .filter(|body| !body.is_sleeping())
            else {
                continue;
            };
            body.reset_forces(false);
            body.reset_torques(false);
        }
        for (handle, linear, angular) in &together {
            if let Some(body) = self.world.bodies.get_mut(*handle)
                && !body.is_sleeping()
            {
                body.set_linvel(body.linvel() - *linear, false);
                body.set_angvel(body.angvel() - *angular, false);
            }
        }
        let dt = self.world.integration_parameters.dt;
        for (id, before) in going {
            let Some(vehicle) = self.vehicles.get_mut(&id) else {
                continue;
            };
            vehicle.went = self.world.bodies.get(vehicle.chassis).and_then(|body| {
                let rate = |after: Vector, before: [f64; 3]| {
                    scale(sub(vector_to_array(after), before), 1.0 / dt)
                };
                let went = Went {
                    going: rate(body.linvel(), before.going),
                    turning: rate(body.angvel(), before.turning),
                    ..before
                };
                let finite = went.going.into_iter().chain(went.turning);
                finite
                    .chain(went.force)
                    .chain(went.torque)
                    .all(f64::is_finite)
                    .then_some(went)
            });
        }
        // What was lent is taken back, but not from a body the step put to sleep: it is
        // still, and stays so.
        for (chassis, impulse, torque) in &lent {
            if let Some(body) = self
                .world
                .bodies
                .get_mut(*chassis)
                .filter(|body| !body.is_sleeping())
            {
                body.apply_impulse(-*impulse, false);
                body.apply_torque_impulse(-*torque, false);
            }
        }
        // A vehicle still after the step, that stood on all its wheels and was still before
        // it, is at rest: the wheel step of the tick puts its body back where it was.
        self.held
            .retain(|held| self.world.bodies.get(held.chassis).is_some_and(at_rest));
        // What the step did, counted ([`Work`]); the wheel casts of the tick add themselves in
        // `step_vehicles`.
        self.work = self.counted();
    }

    /// The work of the last step ([`Physics::step`] and the wheel casts of
    /// [`Physics::step_vehicles`] after it): the work of nothing before the first step.
    pub fn last_work(&self) -> Work {
        self.work
    }

    /// How many height samples the terrain collider was built from since the physics was
    /// made (AGENTS.md rule 18): the whole field each time it was made again. The library's
    /// height field cannot be changed in place, so a change of the ground costs every sample
    /// (`docs/design/soil.md`, *What is not here yet*).
    pub fn terrain_samples_built(&self) -> u64 {
        self.terrain_samples
    }

    /// A tick that stepped nothing (a world without a dynamic body): the work of the physics
    /// is none from now on, whatever the last step it made did.
    pub(crate) fn stepped_nothing(&mut self) {
        self.work = Work::ZERO;
    }

    /// Counts the work of the step just made: the dynamic bodies awake and asleep as the
    /// library's islands left them, the contact pairs its narrow phase holds and those that
    /// touch, and the joints it solved. One look at each awake body and each pair; a world of
    /// sleeping bodies costs nothing to count.
    fn counted(&self) -> Work {
        let (islands, bodies) = (&self.world.islands, &self.world.bodies);
        let awake = islands
            .active_bodies()
            .filter(|handle| bodies.get(*handle).is_some_and(RigidBody::is_dynamic))
            .count();
        let (mut pairs, mut touching) = (0usize, 0usize);
        for pair in self.world.narrow_phase.contact_pairs() {
            pairs = pairs.saturating_add(1);
            touching = touching.saturating_add(usize::from(pair.has_any_active_contact()));
        }
        Work {
            awake_bodies: counted(awake),
            sleeping_bodies: counted(self.dynamic.len().saturating_sub(awake)),
            contact_pairs: counted(pairs),
            touching_pairs: counted(touching),
            joints: counted(self.joints.len()),
            // The wheel casts of this tick are made after the step, in `step_vehicles`.
            wheel_casts: 0,
        }
    }

    /// Whether the body of the vehicle `id` creeps: no faster than a locked tyre's slow creep
    /// and turning no faster than that at the wheel furthest from its centre
    /// ([`creeping`]), the speed a vehicle may have when the last driver gets out of it
    /// and its parking brake still comes on (`Sim::park_after`). `None` when the physics
    /// holds no body for it.
    pub fn creeps(&self, id: EntityId) -> Option<bool> {
        let vehicle = self.vehicles.get(&id)?;
        let body = self.world.bodies.get(vehicle.chassis)?;
        Some(creeping(vehicle, body))
    }

    /// How long the library waits, seconds, before the vehicles that rested long enough on
    /// their parking brake ([`Held::rested`]) sleep: 0 over its step, which lets them sleep
    /// there. What is jointed to one still decides with it: they sleep together or not at all.
    fn set_rested_wait(&mut self, wait_s: f64) {
        for held in self.held.iter().filter(|held| held.rested) {
            if let Some(body) = self.world.bodies.get_mut(held.chassis) {
                body.activation_mut().time_until_sleep = wait_s;
            }
        }
    }

    /// Steps every vehicle's wheels ([`Physics::sync_vehicle`]) with the input its entity
    /// has in `inputs` (nothing, for one without), to run after the library's step of the
    /// tick ([`Physics::step`]): the casts of the wheels meet the world as the step left
    /// it, and what the wheels give moves the bodies in the next step. Each wheel is cast
    /// down from where the component hangs it; the model steps the wheels, with a copy of
    /// the body, `substeps` times over the tick and hands back the force and the torque they
    /// gave on average, which are held on the body over the next step, and where the copy
    /// ended: the difference from where the library lands the body under the held force is
    /// lent to it for that step. The tyres' grip of today, the rolling resistance and the
    /// drag of the air are impulses, as before. On soft ground (step 4) each wheel finds the
    /// rut the deformation layer `ruts` keeps under it, presses it to the depth it stands in,
    /// and its compaction of new ground is an impulse too: at the body's centre of mass,
    /// against the way it moved forward, never more than what stops it. A body on its wheels
    /// is kept awake: asleep, it would not be stepped until something touched it; one at rest
    /// on all its wheels ([`REST_SPEED_MPS`]) is put back where the step found it, to the bit,
    /// so that the state holds still, unless a wheel is still sinking. Nothing in a world
    /// without a vehicle. `tick` is the simulation's, for the layer. `heights` is the ground's
    /// height field, for what its painted layers are made of under each wheel
    /// ([`World::ground_material_at`]). `runoff` is the water on the ground: a wheel on the
    /// terrain reads the cell under it (`docs/design/run-water.md`, *Grip and footing*).
    /// Over loose soil of the document a wheel that sank further or rolled on notes how deep
    /// its rut is at the samples under it in `compaction` (`crate::compaction`): the ground
    /// its wheels packed, written into the document at the simulation's pace.
    #[allow(clippy::too_many_arguments)] // the ground's layers, each by name
    pub fn step_vehicles(
        &mut self,
        inputs: &BTreeMap<EntityId, VehicleInput>,
        world: &World,
        heights: Option<&HeightField>,
        ruts: &mut Ruts,
        runoff: &Runoff,
        compaction: &mut Compaction,
        at_tick: u64,
    ) {
        if self.vehicles.is_empty() {
            return;
        }
        // The capsules of the characters that are down: nothing to a wheel's cast
        // (2026-12-31, `docs/design/death.md`, *A body that is down and a vehicle*). A body
        // that lies is under the tyre, not a kerb: a wheel that met one read the ground
        // where the capsule's top is, 0.6 m up, and a car with the wheels of one side over a
        // body across the road rolled onto its roof. A body on its feet is met as it was.
        let lying: HashSet<ColliderHandle> = self
            .characters
            .values()
            .filter(|held| held.lying)
            .map(|held| held.collider)
            .collect();
        let dt = self.world.integration_parameters.dt;
        let gravity = self.world.gravity;
        let gravity_xyz = [gravity.x, gravity.y, gravity.z];
        let ids: Vec<EntityId> = self.vehicles.keys().copied().collect();
        let mut gone: Vec<EntityId> = Vec::new();
        // The tyres that ran out of air over this tick ([`Physics::take_flat_tyres`]).
        let mut ran_out: Vec<TyreFlat> = Vec::new();
        for id in ids {
            // A chassis that is not there gets nothing this tick and goes; the simulation
            // takes such a body out, and the next take-over the vehicle. One that is not
            // finite gets nothing this tick.
            let Some(vehicle) = self.vehicles.get(&id) else {
                continue;
            };
            let chassis = vehicle.chassis;
            let Some(carried) = self.carried_of(chassis) else {
                if self.world.bodies.get(chassis).is_none() {
                    gone.push(id);
                }
                continue;
            };
            // The chassis with all it carries, as the wheel model takes it.
            let Some(mut stood) =
                self.world.bodies.get(chassis).and_then(|body| {
                    stood_carried(body, &carried, vehicle.went.as_ref(), gravity_xyz)
                })
            else {
                if self.world.bodies.get(chassis).is_none() {
                    gone.push(id);
                }
                continue;
            };
            // And what rests on it without a joint: the copy is pushed as the body is.
            let resting = self.resting_on(chassis, stood.position);
            stood.load = resting.force;
            stood.load_torque = resting.torque;
            let input = inputs
                .get(&id)
                .copied()
                .unwrap_or(VehicleInput::ZERO)
                .clamped();
            // A vehicle that sleeps is not stepped: no cast, no wheel, nothing of it changes
            // (`docs/design/physics.md`, *Bodies that rest*). What wakes it here: another
            // input than the one it fell asleep with, an input that asks, and a ground that
            // wets or dries or has water running over it. What touches it, a joint driven, a
            // push, a load and a change to its entity wake its body, and the ground moved
            // under a wheel wakes it by [`Physics::wake_vehicles_where`]; then it is stepped
            // here as any vehicle.
            let wetness_now = world.environment.ground_wetness();
            // The parking brake is no foot on the pedal: a vehicle it holds may sleep.
            let on_parking_brake = vehicle.parked;
            let asks = input.asks() && !(on_parking_brake && input.throttle == 0.0);
            let quiet = !asks
                && !input.presses()
                && vehicle.asked_before == Some(input)
                && vehicle.wetness_before == wetness_now;
            let asleep = self
                .world
                .bodies
                .get(chassis)
                .is_some_and(RigidBody::is_sleeping);
            if asleep {
                let [x, _, z] = stood.position;
                let flooded = runoff.depth_at(x, z) > 0.0;
                if quiet && !flooded {
                    if let Some(vehicle) = self.vehicles.get_mut(&id) {
                        vehicle.slept = true;
                    }
                    continue;
                }
                // What its wheels gave when it fell asleep was kept on the body while it
                // slept ([`Physics::step`]): this step gives it again.
                if let Some(body) = self.world.bodies.get_mut(chassis) {
                    body.reset_forces(false);
                    body.reset_torques(false);
                }
                self.wake_vehicle(id);
            }
            // The engine as the step before left it: one that still spins up or down is not
            // at rest ([`ENGINE_REST_RAD_S_A_TICK`]).
            let mut engine_before = None;
            if let Some(vehicle) = self.vehicles.get_mut(&id) {
                vehicle.asked_before = Some(input);
                vehicle.wetness_before = wetness_now;
                // Awake where it slept at the last look: something woke it, and it rests
                // anew.
                if vehicle.slept {
                    vehicle.slept = false;
                    vehicle.rest_ticks = 0;
                }
                engine_before = vehicle
                    .state
                    .drivetrain
                    .as_ref()
                    .map(|drivetrain| drivetrain.engine_rad_s);
            }
            if asks && let Some(body) = self.world.bodies.get_mut(chassis) {
                body.wake_up(true);
            }
            // What hurt zones do ([`crate::vehicle_damage`]): the tanks that leak lose their
            // litres over the tick and a punctured tyre its air, an engine at no health or an
            // empty one gives no torque and a hurt one the share of it its curve leaves it,
            // and a wheel at no health or with no air is flat. A tyre that had air before the
            // tick and none after it ran out in it: said once. Nothing of it where the vehicle
            // has no zones.
            let (runs, power, flats, pressures, leaked) = {
                let Some(vehicle) = self.vehicles.get(&id) else {
                    continue;
                };
                let count = vehicle.spec.wheels.len();
                match self.damage.get_mut(&id) {
                    Some(damage) if !vehicle.spec.zones.is_empty() => {
                        let with_air: Vec<usize> = (0..vehicle.spec.zones.len())
                            .filter(|&zone| damage.has_air(zone) == Some(true))
                            .collect();
                        let leaked = damage.step(&vehicle.spec.zones, dt);
                        for zone in with_air {
                            if damage.has_air(zone) == Some(false)
                                && let Some(card) = vehicle.spec.zones.get(zone)
                                && let Some(wheel) = card.wheel
                            {
                                ran_out.push(TyreFlat {
                                    vehicle: id,
                                    zone: card.name.clone(),
                                    wheel,
                                });
                            }
                        }
                        let flats: Vec<bool> = (0..count)
                            .map(|wheel| damage.flat(&vehicle.spec.zones, wheel))
                            .collect();
                        let pressures: Vec<Option<f64>> = (0..count)
                            .map(|wheel| damage.pressure_of_wheel(&vehicle.spec.zones, wheel))
                            .collect();
                        (
                            damage.engine_runs(&vehicle.spec.zones),
                            damage.engine_power(&vehicle.spec.zones),
                            flats,
                            pressures,
                            leaked,
                        )
                    }
                    _ => (true, 1.0, Vec::new(), Vec::new(), false),
                }
            };
            let asked_of = VehicleInput {
                throttle: if runs { input.throttle } else { 0.0 },
                ..input
            };
            // The casts meet everything but the chassis itself: a cast that starts on its
            // own collider must not find it, and nothing of a body that is down.
            let not_lying = |collider: ColliderHandle, _: &Collider| !lying.contains(&collider);
            let filter = QueryFilter::default()
                .exclude_rigid_body(chassis)
                .predicate(&not_lying);
            let (mut frames, mut planes, mut ends) = (Vec::new(), Vec::new(), Vec::new());
            {
                let queries = self.world.broad_phase.as_query_pipeline_mut(
                    self.world.narrow_phase.query_dispatcher(),
                    &mut self.world.bodies,
                    &mut self.world.colliders,
                    filter,
                );
                let Some(vehicle) = self.vehicles.get_mut(&id) else {
                    continue;
                };
                let facing = rotation(stood.rotation).mul_vec3(vector([0.0, 0.0, -1.0]));
                let speed = facing.x * stood.velocity[0]
                    + facing.y * stood.velocity[1]
                    + facing.z * stood.velocity[2];
                vehicle.feed(&asked_of, speed, dt, power);
                wear_wheels(&mut vehicle.model, &vehicle.spec, &flats, &pressures);
                cast_wheels(
                    vehicle,
                    &stood,
                    &queries.as_ref(),
                    &mut frames,
                    &mut planes,
                    &mut ends,
                );
            }
            // One cast a wheel, this tick: the work of the vehicles ([`Work`]).
            self.work.wheel_casts = self.work.wheel_casts.saturating_add(counted(frames.len()));
            // A wheel may stand on a body that moves: the grip is relative to it.
            let grounds: Vec<Option<Chassis>> = planes
                .iter()
                .map(|found| {
                    found
                        .and_then(|(_, collider)| self.world.colliders.get(collider))
                        .and_then(Collider::parent)
                        .and_then(|parent| self.world.bodies.get(parent))
                        .filter(|body| body.is_dynamic())
                        .and_then(stood_of)
                        .map(|(stood, _)| stood)
                })
                .collect();
            let ground: Vec<Option<ContactPlane>> = planes
                .iter()
                .map(|found| found.map(|(plane, _)| plane))
                .collect();
            // What a tyre finds under each wheel: the material of the entity it stands on
            // (its `material` component), else the ground's where the wheel stands, by the
            // layer painted there since 2026-12-07 (`World::ground_material_at`), as the
            // world's `surfaces` and the wetness of the ground give it (the rain in a world of
            // steady rain; less while a shower wets it, more while it dries: `wetness`). The
            // soft ground under each wheel and the rut it finds there (step 4) is found in
            // the pass after it (`soft_stand`): the cell under the wheel's mount, how deep the
            // layer has it, and where loose soil of the document lies deep enough on the
            // ground (`docs/design/soil.md`, *Loose soil under a wheel*), that soil, loose,
            // with the surface's own softness under it where the surface has one.
            let wetness = world.environment.ground_wetness();
            let terrain = self.terrain;
            let surfaces: Vec<Option<(Option<String>, Surface)>> = planes
                .iter()
                .map(|found| {
                    found.and_then(|(plane, collider)| {
                        let on_the_ground = terrain == Some(collider);
                        let material = self
                            .entity_of_collider(collider)
                            .and_then(|id| world.entity(id))
                            .and_then(|entity| entity.made_of())
                            .map(|made_of| made_of.material.as_str())
                            .or_else(|| {
                                if on_the_ground {
                                    heights.and_then(|field| {
                                        world.ground_material_at(
                                            field,
                                            plane.point[0],
                                            plane.point[2],
                                        )
                                    })
                                } else {
                                    world.ground_material_name()
                                }
                            });
                        let under = world.surface(material);
                        let under = if on_the_ground && !runoff.is_empty() {
                            let (x, z) = (plane.point[0], plane.point[2]);
                            under.in_runoff(runoff.wetness_at(x, z), wetness, runoff.depth_at(x, z))
                        } else {
                            under.wet(wetness)
                        };
                        Some((material.map(str::to_owned), under))
                    })
                })
                .collect();
            // What each wheel found of loose soil when it came onto the ground's cell it is
            // over, kept while it stays in it.
            let mut loose_seen: Vec<Option<LooseSeen>> = self
                .vehicles
                .get_mut(&id)
                .map_or_else(Vec::new, |vehicle| std::mem::take(&mut vehicle.loose_seen));
            loose_seen.resize(frames.len(), None);
            // The soft ground under each wheel and the rut it finds there (step 4): the cell
            // under the wheel's mount, how deep the layer has it, and where loose soil of the
            // document lies deep enough on the ground (`soft_stand`).
            let stands: Vec<Option<SoftStand>> = frames
                .iter()
                .zip(planes.iter())
                .zip(surfaces.iter())
                .enumerate()
                .map(|(cell, ((frame, found), surface))| {
                    let Some((plane, collider)) = found else {
                        return None;
                    };
                    soft_stand(
                        world,
                        heights.filter(|_| terrain == Some(*collider)),
                        frame,
                        plane,
                        surface.as_ref().and_then(|(_, under)| under.soft),
                        ruts,
                        compaction,
                        at_tick,
                        loose_seen.get_mut(cell),
                    )
                })
                .collect();
            let Some(vehicle) = self.vehicles.get_mut(&id) else {
                continue;
            };
            vehicle.loose_seen = loose_seen;
            vehicle.carried = carried;
            vehicle.resting = resting;
            let count = vehicle.model.wheels.len();
            // The grip is relative to a body a wheel stands on, when it moves, and it is
            // what the surface under the wheel leaves of it.
            for (i, (((asked, on), surface), stand)) in vehicle
                .asked
                .iter_mut()
                .zip(grounds.iter())
                .zip(surfaces.iter())
                .zip(stands.iter())
                .enumerate()
            {
                asked.on = *on;
                asked.grip_friction = surface.as_ref().map_or(1.0, |(_, under)| under.friction);
                // A flat tyre keeps the smaller share of what the surface leaves it.
                if flats.get(i) == Some(&true) {
                    asked.grip_friction *= FLAT_GRIP_SHARE;
                }
                asked.soft = *stand;
                if let Some(read) = vehicle.surfaces.get_mut(i) {
                    *read = surface
                        .as_ref()
                        .map(|(name, under)| (name.clone(), under.friction));
                }
            }
            let drive = crate::drivetrain::Drive {
                throttle: asked_of.throttle,
                power,
                clutch: input.clutch,
                gear_up: input.gear_up,
                gear_down: input.gear_down,
                diff_lock: input.diff_lock,
                pressed: input.pressed,
            };
            let released = vehicle.released;
            let steering_ask = if released {
                SteeringAsk::RELEASED
            } else {
                SteeringAsk::HELD
            };
            let mut tick = match vehicle.model.step_driven(
                &mut vehicle.state,
                &stood,
                &ground,
                &vehicle.asked,
                &drive,
                steering_ask,
                gravity_xyz,
                dt,
            ) {
                Ok(tick) => tick,
                Err(error) => {
                    vehicle.problem =
                        Some(format!("the wheels were not stepped this tick: {error}"));
                    vehicle.landing = Landing::NONE;
                    vehicle.went = None;
                    vehicle.ticks = vec![WheelTick::quiet(); count];
                    vehicle.frames = frames;
                    vehicle.planes = planes;
                    vehicle.ends = ends;
                    vehicle.drivetrain = None;
                    continue;
                }
            };
            vehicle.problem = None;
            vehicle.drivetrain = tick.drivetrain.clone();
            // A released steering moved in the step: its wheels are read where it left them.
            if released {
                let angle = vehicle.state.steer_rad;
                for ((wheel, shown), asked) in vehicle
                    .spec
                    .wheels
                    .iter()
                    .zip(vehicle.steer.iter_mut())
                    .zip(vehicle.asked.iter_mut())
                {
                    if wheel.steer {
                        *shown = angle;
                        asked.steer = angle;
                    }
                }
            }
            // How far each wheel rolled: by its own spin, the mean over the tick.
            for i in 0..count {
                let (Some(spin), Some(step), Some(wheel)) = (
                    vehicle.spin.get_mut(i),
                    vehicle.spin_step.get_mut(i),
                    tick.wheels.get(i),
                ) else {
                    continue;
                };
                *step = wheel.spin_rad_s * dt;
                *spin += *step;
            }
            vehicle.landing = landing(&stood, &tick, gravity_xyz, SUBSTEPS as u32, dt);
            let on_ground = tick.wheels.iter().any(|wheel| wheel.contact);
            // The rolling resistance: what the surfaces under the wheels on the ground
            // name, the mean of it with the vehicle's own for a wheel whose surface names
            // none; the vehicle's own, exactly, where no surface names one.
            let own = vehicle.spec.rolling_resistance;
            let down: Vec<Option<&Surface>> = tick
                .wheels
                .iter()
                .zip(surfaces.iter())
                .filter(|(wheel, _)| wheel.contact)
                .map(|(_, surface)| surface.as_ref().map(|(_, surface)| surface))
                .collect();
            let named: Vec<f64> = down
                .iter()
                .filter_map(|surface| surface.and_then(|surface| surface.rolling_resistance))
                .collect();
            let mut rolling = own;
            if !named.is_empty() {
                let count = down.len() as f64;
                let mean = (named.iter().sum::<f64>() + own * (count - named.len() as f64)) / count;
                if mean.is_finite() {
                    rolling = mean;
                }
            }
            // The body's own centre of mass: the way it travelled is its own, whatever a
            // body jointed to it does.
            let mut own_centre = stood.position;
            if let Some(body) = self.world.bodies.get_mut(chassis) {
                body.add_force(vector(tick.force), false);
                // What the wheels gave acts about the centre of all the chassis carries: on
                // the body itself, whose centre is an arm away, it is that torque and the
                // push of the force at the end of the arm.
                let own = body.center_of_mass();
                own_centre = [own.x, own.y, own.z];
                let mut torque = tick.torque;
                if carried.jointed {
                    let arm = sub(carried.centre, own_centre);
                    torque = add(torque, cross(arm, tick.force));
                }
                body.add_torque(vector(torque), false);
                // How the body moved on average over the step it just took.
                let moved = vehicle
                    .previous
                    .map(|previous| {
                        let by = sub(own_centre, previous);
                        vector([by[0] / dt, by[1] / dt, by[2] / dt])
                    })
                    .filter(|moved: &Vector| moved.is_finite())
                    .unwrap_or(Vector::ZERO);
                // The tyres roll under what rests on it too: its weight is that much more mass
                // on them.
                let rolls = Rolls {
                    carried: &carried,
                    rested_kg: resting.weighs_kg(gravity_xyz).max(0.0),
                };
                resist(body, &vehicle.spec, &rolls, rolling, on_ground, moved, dt);
                drag_flats(body, vehicle, &rolls, &flats, dt);
                compact(body, &rolls, &stands, &mut tick, dt);
            }
            // The layer: each wheel presses the cell under it to the depth it stands in. A
            // press that sinks no further than the cell has changes nothing. Over loose soil
            // of the document the rut packs what it went through (`crate::compaction`): noted
            // where the wheel sank further this step or rolled on, over the samples under its
            // contact, and written into the document at the simulation's pace.
            let soil = world.soil.as_ref();
            for (i, (stand, wheel)) in stands.iter().zip(tick.wheels.iter()).enumerate() {
                let Some(stand) = stand else {
                    continue;
                };
                if wheel.contact {
                    ruts.press(
                        stand.cell,
                        wheel.rut_depth_m,
                        wheel.ground_pressure_pa,
                        stand.recovery_mps(),
                        at_tick,
                    );
                }
                if stand.loose.is_none()
                    || !(wheel.rut_depth_m.is_finite() && wheel.rut_depth_m > 0.0)
                {
                    continue;
                }
                let sank = vehicle
                    .rut_before
                    .get(i)
                    .is_none_or(|before| wheel.rut_depth_m > *before);
                let rolled = vehicle
                    .spin_step
                    .get(i)
                    .is_some_and(|step| step.is_finite() && step.abs() >= COMPACT_ROLLED_M);
                if (sank || rolled)
                    && let (Some(frame), Some(field)) = (frames.get(i), heights)
                {
                    compaction.reach(
                        field,
                        frame.mount[0],
                        frame.mount[2],
                        wheel.rut_depth_m,
                        soil,
                        &|name| world.packed_volume_share(name),
                    );
                }
            }
            vehicle.previous = Some(own_centre);
            vehicle.ticks = tick.wheels;
            vehicle.frames = frames;
            vehicle.planes = planes;
            vehicle.ends = ends;
            // At rest ([`Physics::step`]): the body goes back to where it was, to the bit, and
            // its wheels keep what they had, so the state holds still.
            // Only when what this step gave it (the tyres' grip, the engine, the brakes) leaves
            // it at rest too. Soft ground: a wheel that sank further this step leaves the body to find its rest in the rut for a
            // while ([`SOFT_SETTLE_TICKS`]) before it is held still.
            let sinkage_moved = vehicle
                .ticks
                .iter()
                .zip(&vehicle.sinkage_before)
                .any(|(wheel, before)| wheel.soil_friction.is_some() && wheel.sinkage_m != *before);
            if sinkage_moved {
                vehicle.soft_changed_at = Some(at_tick);
            }
            vehicle.sinkage_before = vehicle.ticks.iter().map(|wheel| wheel.sinkage_m).collect();
            vehicle.rut_before = vehicle
                .ticks
                .iter()
                .map(|wheel| wheel.rut_depth_m)
                .collect();
            let settling = vehicle
                .soft_changed_at
                .is_some_and(|at| at_tick.saturating_sub(at) <= SOFT_SETTLE_TICKS);
            // A wheel that stands on a body that moves carries the vehicle with it: a
            // vehicle on its parking brake is not held back from that.
            let carried = grounds.iter().any(Option::is_some);
            if let Some(held) = self.held.iter().find(|held| held.chassis == chassis)
                && !settling
                && !carried
                && self.world.bodies.get(chassis).is_some_and(at_rest)
                && let Some(body) = self.world.bodies.get_mut(chassis)
            {
                body.set_translation(held.pose.translation, false);
                body.set_rotation(held.pose.rotation, false);
                body.set_linvel(Vector::ZERO, false);
                body.set_angvel(Vector::ZERO, false);
                for (wheel, before) in vehicle.state.wheels.iter_mut().zip(&held.wheels) {
                    // What this step learned of the ground stays while the wheel has nothing
                    // of soft ground yet: the load its tyre gave it, which the soil answers at
                    // the next (step 4). Held back with the rest, a car at rest never noticed
                    // that the ground under it turned soft (`surface.set` while it stands): the
                    // load was nought at every step, the soil answered nothing, and nothing
                    // moved (2026-12-07). Once the wheel has sunk, the load is held with the
                    // rest: kept on, it went on following the tyre's load at its rate while
                    // the car stood still, the soil answered each step another sinkage, and
                    // a car parked in its ruts in mud never held still to the bit
                    // (2026-12-08). Neither is hashed while the wheel sank nowhere
                    // ([`SoftState::is_kept`]).
                    let load_n = wheel.soft.load_n;
                    *wheel = *before;
                    if !before.soft.is_kept() {
                        wheel.soft.load_n = load_n;
                    }
                }
                // What the tick read of a tyred wheel says the same (a tyre-less wheel's sag is
                // read from the ground each tick and is right as it is).
                for i in 0..vehicle.ticks.len() {
                    let tyred = vehicle
                        .model
                        .wheels
                        .get(i)
                        .is_some_and(|wheel| wheel.tyre.is_some());
                    if let (Some(tick), Some(before), true) =
                        (vehicle.ticks.get_mut(i), held.wheels.get(i), tyred)
                    {
                        tick.compression_m = before.compression_m;
                        tick.rate_mps = 0.0;
                    }
                }
                vehicle.landing = Landing::NONE;
                vehicle.went = None;
                if let Some(place) = &mut vehicle.state.place {
                    let own = body.center_of_mass();
                    let q = body.rotation();
                    *place = Place {
                        position: [own.x, own.y, own.z],
                        rotation: [q.x, q.y, q.z, q.w],
                    };
                }
            }
            // A body on its springs is kept awake while its wheels have anything to do:
            // asleep, it is not stepped. One that rests ([`VEHICLE_REST_TICKS`]) is not kept
            // awake any longer, and sleeps when the library finds it and what is jointed to
            // it still. On its parking brake it rests only while its tyres hold it: one past
            // their grip slides, however slowly it sets off, and never sleeps.
            let resting = quiet
                && !leaked
                && !settling
                && grounds.iter().all(Option::is_none)
                && vehicle
                    .ticks
                    .iter()
                    .all(|wheel| wheel.soil_friction.is_none())
                && !vehicle
                    .state
                    .wheels
                    .iter()
                    .any(|wheel| wheel.soft.is_kept())
                && vehicle.state.drivetrain.as_ref().is_none_or(|drivetrain| {
                    drivetrain.shift_left == 0
                        && engine_before.is_some_and(|before| {
                            (drivetrain.engine_rad_s - before).abs() < ENGINE_REST_RAD_S_A_TICK
                        })
                })
                && self.world.bodies.get(chassis).is_some_and(|body| {
                    slow(body)
                        && (!on_parking_brake
                            || has_parking_brake(vehicle) && tyres_hold(gravity_xyz, body, vehicle))
                });
            vehicle.rest_ticks = if resting {
                vehicle.rest_ticks.saturating_add(1)
            } else {
                0
            };
            if on_ground
                && vehicle.rest_ticks < VEHICLE_REST_TICKS
                && let Some(body) = self.world.bodies.get_mut(chassis)
            {
                body.wake_up(true);
            }
        }
        self.held.clear();
        for id in gone {
            self.vehicles.remove(&id);
        }
        self.flat_tyres.extend(ran_out);
    }

    /// For how many ticks in a row the vehicle of entity `id` has rested, as its last step
    /// counted them ([`VEHICLE_REST_TICKS`]): from that many on it is not kept awake, and
    /// sleeps when the library finds it and what is jointed to it still. `None` for an entity
    /// without a vehicle.
    pub fn vehicle_rest_ticks(&self, id: EntityId) -> Option<u32> {
        self.vehicles.get(&id).map(|vehicle| vehicle.rest_ticks)
    }

    /// Entity `id` is pushed, loaded or given a speed: if it is a vehicle it rests anew
    /// before it is left to sleep ([`VEHICLE_REST_TICKS`]), however slowly it moves.
    fn disturb(&mut self, id: EntityId) {
        if let Some(vehicle) = self.vehicles.get_mut(&id) {
            vehicle.rest_ticks = 0;
        }
    }

    /// Wakes the vehicle of entity `id` if it sleeps, with everything jointed to it: its
    /// wheels are stepped again from the next step of the vehicles on, and it rests anew
    /// before it sleeps again ([`VEHICLE_REST_TICKS`]). What its wheels gave when it fell
    /// asleep stays on the body ([`Physics::step`]): it holds it up over the step that comes
    /// before its wheels are stepped again. Nothing for an entity without a vehicle, and
    /// nothing changes for one that is awake but its count of rest.
    pub fn wake_vehicle(&mut self, id: EntityId) {
        let Some(vehicle) = self.vehicles.get_mut(&id) else {
            return;
        };
        vehicle.rest_ticks = 0;
        let Some(body) = self.world.bodies.get_mut(vehicle.chassis) else {
            return;
        };
        if body.is_sleeping() {
            body.wake_up(true);
        }
    }

    /// Wakes every vehicle that sleeps and for which `moved` says so of a point one of its
    /// wheels stands on (where its strut hangs from, for a wheel in the air): what the
    /// simulation calls when the ground changed, with a look at the ground around the point
    /// ([`VEHICLE_WAKE_REACH_M`]). A vehicle stands on its wheels' casts, not on contacts,
    /// so the library does not know that the ground under it moved.
    pub fn wake_vehicles_where(&mut self, moved: impl Fn([f64; 3]) -> bool) {
        let woken: Vec<EntityId> = self
            .vehicles
            .iter()
            .filter(|(_, vehicle)| {
                self.world
                    .bodies
                    .get(vehicle.chassis)
                    .is_some_and(RigidBody::is_sleeping)
            })
            .filter(|(_, vehicle)| {
                vehicle
                    .planes
                    .iter()
                    .zip(&vehicle.frames)
                    .any(|(plane, frame)| {
                        moved(plane.as_ref().map_or(frame.mount, |(plane, _)| plane.point))
                    })
            })
            .map(|(id, _)| *id)
            .collect();
        for id in woken {
            self.wake_vehicle(id);
        }
    }

    /// Wakes every vehicle that sleeps with a wheel on one of `colliders`: what it stood on
    /// goes or is made again.
    fn wake_vehicles_on(&mut self, colliders: &[ColliderHandle]) {
        let woken: Vec<EntityId> = self
            .vehicles
            .iter()
            .filter(|(_, vehicle)| {
                vehicle
                    .planes
                    .iter()
                    .flatten()
                    .any(|(_, collider)| colliders.contains(collider))
            })
            .map(|(id, _)| *id)
            .collect();
        for id in woken {
            self.wake_vehicle(id);
        }
    }

    /// The tyres that ran out of air in the last step of the vehicles, in the order the
    /// vehicles were stepped and their zones come, and hands them over: the simulation says
    /// each once, as a `vehicle_tyre_flat` event ([`Physics::step_vehicles`]). A step of no
    /// vehicles says none, and a copy of the physics says none of what its original had not
    /// handed out.
    pub fn take_flat_tyres(&mut self) -> Vec<TyreFlat> {
        std::mem::take(&mut self.flat_tyres)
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

    /// How far the lowest point of the dynamic body of entity `id` lies under its middle in
    /// the world, metres (the box around its colliders, turned as the body is): what puts a
    /// body's underside on a floor. `None` for a body that is not here.
    pub fn lowest_under(&self, id: EntityId) -> Option<f64> {
        let middle = self.pose(id).ok()?.position[1];
        let mut lowest = f64::INFINITY;
        for &handle in self.body(id).ok()?.colliders() {
            let collider = self.world.colliders.get(handle)?;
            let aabb = collider.shape().compute_aabb(&self.standing(collider));
            lowest = lowest.min(aabb.mins.y);
        }
        lowest.is_finite().then_some(middle - lowest)
    }

    /// Holds the world point `at` of the dynamic body of entity `id` back along `way`, over
    /// the next step alone ([`Physics::step`]), with at most `most_n` newtons: what a tool's
    /// edge meets in the ground (`crate::tools`). It is dry resistance: against the way the
    /// point moves, and never more than stops it. The library solves it with the joints and
    /// contacts of the body, for how much a push moves the point depends on the whole chain:
    /// a bucket free on its pin gives way to a push that hardly slows the machine it hangs
    /// from. Wakes the body. A way without a length, a force that is not a finite number
    /// above zero or a point outside the world is refused before anything changes.
    pub fn resist_at(
        &mut self,
        id: EntityId,
        way: [f64; 3],
        most_n: f64,
        at: [f64; 3],
    ) -> Result<(), SimError> {
        self.disturb(id);
        let Some(unit) = DVec3::from_array(way).try_normalize() else {
            return Err(SimError::BadInput(format!(
                "the way entity {id} is held back along is {way:?}; give a finite vector with \
                 a length"
            )));
        };
        if !(most_n.is_finite() && most_n > 0.0) {
            return Err(SimError::BadInput(format!(
                "entity {id} is held back with at most {most_n} N; give a finite force above 0"
            )));
        }
        self.drag(id, unit.to_array(), Some(most_n), at)
    }

    /// Carries the world point `at` of the dynamic body of entity `id` from below, over the
    /// next step alone: it goes no lower and is free to rise, as a tool that stands in ground
    /// it cannot cut. The library solves it as [`Physics::resist_at`]'s hold. Wakes the body.
    /// A point outside the world is refused before anything changes.
    pub fn bear_at(&mut self, id: EntityId, at: [f64; 3]) -> Result<(), SimError> {
        self.disturb(id);
        self.drag(id, DVec3::Y.to_array(), None, at)
    }

    fn drag(
        &mut self,
        id: EntityId,
        way: [f64; 3],
        most_n: Option<f64>,
        at: [f64; 3],
    ) -> Result<(), SimError> {
        within(
            id,
            "the point the body is held back at",
            "m",
            at,
            MAX_COORDINATE_M,
            "give a point within the world",
        )?;
        self.dynamic_handle(id)?;
        self.world_anchor_for(id)?;
        self.drags.push(Drag {
            body: id,
            way,
            most_n,
            at,
        });
        Ok(())
    }

    /// The body that stands for the world's frame, made when entity `id` is the first to
    /// need it.
    fn world_anchor_for(&mut self, id: EntityId) -> Result<RigidBodyHandle, SimError> {
        if let Some(anchor) = self.anchor {
            return Ok(anchor);
        }
        if !self.has_room() {
            return Err(too_full(id));
        }
        let anchor = world_anchor(&mut self.world);
        self.anchor = Some(anchor);
        Ok(anchor)
    }

    /// Adds `mass_kg` to what the dynamic body of entity `id` weighs, on top of what its
    /// colliders weigh: what it carries (a load of soil, `gamecraft_world::SoilLoad`). The
    /// body's inertia is scaled with it by the library. `0` takes what was added off. Wakes
    /// the body; what [`Physics::mass_properties`] and the step see is the sum.
    pub fn weigh(&mut self, id: EntityId, mass_kg: f64) -> Result<(), SimError> {
        if !(0.0..=BODY_MASS_MAX_KG).contains(&mass_kg) {
            return Err(SimError::BadInput(format!(
                "the mass added to entity {id} is {mass_kg}; give a finite mass from 0 to \
                 {BODY_MASS_MAX_KG} kilograms"
            )));
        }
        let was = self.weighed.get(&id).copied().unwrap_or(0.0);
        if was == mass_kg {
            return Ok(());
        }
        self.disturb(id);
        let handle = self.dynamic_handle(id)?;
        let Some(body) = self.world.bodies.get_mut(handle) else {
            return Err(SimError::NoBody(id));
        };
        if mass_kg > 0.0 {
            body.set_additional_mass(mass_kg, true);
            self.weighed.insert(id, mass_kg);
        } else {
            body.set_additional_mass(0.0, true);
            self.weighed.remove(&id);
        }
        Ok(())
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
        self.disturb(id);
        let velocity = check_velocity(id, velocity)?;
        let handle = self.dynamic_handle(id)?;
        let Some(body) = self.world.bodies.get_mut(handle) else {
            return Err(SimError::NoBody(id));
        };
        body.set_linvel(vector(velocity.linear), true);
        body.set_angvel(vector(velocity.angular), true);
        Ok(())
    }

    /// Gives the dynamic body of entity `id` another velocity without waking it or setting
    /// its sleep back: for what only slows a body (a damping), applied tick after tick. A
    /// body that sleeps is left asleep as it is. A speed beyond what a body is given is
    /// refused before anything changes.
    pub fn slow_down(&mut self, id: EntityId, velocity: Velocity) -> Result<(), SimError> {
        let velocity = check_velocity(id, velocity)?;
        let handle = self.dynamic_handle(id)?;
        let Some(body) = self.world.bodies.get_mut(handle) else {
            return Err(SimError::NoBody(id));
        };
        if body.is_sleeping() {
            return Ok(());
        }
        body.set_linvel(vector(velocity.linear), false);
        body.set_angvel(vector(velocity.angular), false);
        Ok(())
    }

    /// Gives the dynamic body of entity `id` an impulse now: what it would make of it is
    /// worked out first, and an impulse that would make the body faster or turn it quicker
    /// than a body is given is refused before anything changes.
    pub fn apply_impulse(&mut self, id: EntityId, impulse: Impulse) -> Result<(), SimError> {
        self.disturb(id);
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

    /// Carries the dynamic body of `id` towards the horizontal velocity `flow` (metres per
    /// second on the world axes, x and z: the flow of the water it is in) with a drag of `per_s`
    /// per second: an impulse at its centre of mass that closes `per_s * DT` of what is left
    /// between the body's own horizontal velocity and the flow's, never more than all of it, so
    /// the body never overshoots the flow. Its vertical velocity and its spin are not touched,
    /// and a sleeping body is woken: flowing water does not let what is in it lie still. A
    /// flow that is not two finite numbers, or a drag that is not a finite number above 0, is
    /// refused before anything changes; a body is given no speed beyond [`MAX_SPEED_MPS`], so
    /// the impulse that would give one is left out (the body goes faster than any water could
    /// carry it).
    pub fn drift(&mut self, id: EntityId, flow: [f64; 2], per_s: f64) -> Result<(), SimError> {
        for (axis, v) in ["x", "z"].into_iter().zip(flow) {
            if !v.is_finite() {
                return Err(SimError::BadInput(format!(
                    "the flow of the water on entity {id}: {axis} is not a finite number ({v}); \
                     give [x, z] in metres per second"
                )));
            }
        }
        if !(per_s.is_finite() && per_s > 0.0) {
            return Err(SimError::BadInput(format!(
                "the drag of the water on entity {id} is {per_s} per second; it must be a finite \
                 number above 0"
            )));
        }
        let share = (per_s * DT).min(1.0);
        let [fx, fz] = flow;
        let handle = self.dynamic_handle(id)?;
        let Some(body) = self.world.bodies.get(handle) else {
            return Err(SimError::NoBody(id));
        };
        let v = body.linvel();
        let mass = body.mass();
        // The impulse that closes `share` of the difference: the mass times the velocity it
        // adds.
        let impulse = vector([mass * (fx - v.x) * share, 0.0, mass * (fz - v.z) * share]);
        let after = [v.x + impulse.x / mass, v.y, v.z + impulse.z / mass];
        let speed = (after[0] * after[0] + after[1] * after[1] + after[2] * after[2]).sqrt();
        if !(mass.is_finite() && mass > 0.0) || speed > MAX_SPEED_MPS {
            return Ok(());
        }
        let Some(body) = self.world.bodies.get_mut(handle) else {
            return Err(SimError::NoBody(id));
        };
        body.apply_impulse(impulse, true);
        Ok(())
    }

    /// Puts the fixed body of entity `id` (with its collider) at `pose` at once: a door's
    /// panel where its swing has it. It stays fixed; nothing wakes. [`SimError::NoBody`]
    /// when the entity has no fixed body.
    pub fn move_fixed(&mut self, id: EntityId, pose: Pose) -> Result<(), SimError> {
        let pose = check_pose(id, pose)?;
        let Some(&handle) = self.bodies.get(&id) else {
            return Err(SimError::NoBody(id));
        };
        let Some(body) = self.world.bodies.get_mut(handle) else {
            return Err(SimError::NoBody(id));
        };
        if body.is_dynamic() {
            return Err(SimError::NoBody(id));
        }
        body.set_translation(vector(pose.position), false);
        body.set_rotation(rotation(pose.rotation), false);
        Ok(())
    }

    /// Puts the dynamic body of entity `id` at `pose` at once, waking it; its velocity stays.
    pub fn teleport(&mut self, id: EntityId, pose: Pose) -> Result<(), SimError> {
        self.teleport_still(id, pose, false)
    }

    /// [`Physics::teleport`]; with `still`, the body arrives at rest: its velocity and its
    /// turn are nought, and a vehicle's wheels stop spinning, forget the slip each tyre
    /// stored, the ground they sank in and what was lent to the body for its landing (a
    /// reset after a roll, 2026-12-07). The ruts it left stay in the ground.
    pub fn teleport_still(
        &mut self,
        id: EntityId,
        pose: Pose,
        still: bool,
    ) -> Result<(), SimError> {
        let pose = check_pose(id, pose)?;
        let handle = self.dynamic_handle(id)?;
        let Some(body) = self.world.bodies.get_mut(handle) else {
            return Err(SimError::NoBody(id));
        };
        body.set_translation(vector(pose.position), true);
        body.set_rotation(rotation(pose.rotation), true);
        // Its tyres stand somewhere else now: the way there wound none of them.
        if let Some(vehicle) = self.vehicles.get_mut(&id) {
            vehicle.state.place = None;
        }
        if !still {
            return Ok(());
        }
        body.set_linvel(Vector::ZERO, true);
        body.set_angvel(Vector::ZERO, true);
        body.reset_forces(false);
        body.reset_torques(false);
        self.held.retain(|held| held.chassis != handle);
        self.parked.remove(&id);
        let Some(vehicle) = self.vehicles.get_mut(&id) else {
            return Ok(());
        };
        let count = vehicle.model.wheels.len();
        vehicle.state = vehicle.model.new_state();
        vehicle.ticks = vec![WheelTick::quiet(); count];
        vehicle.spin = vec![0.0; count];
        vehicle.spin_step = vec![0.0; count];
        vehicle.landing = Landing::NONE;
        vehicle.went = None;
        vehicle.previous = None;
        vehicle.sinkage_before = Vec::new();
        vehicle.rut_before = Vec::new();
        vehicle.loose_seen = Vec::new();
        vehicle.soft_changed_at = None;
        Ok(())
    }

    /// Where the centre of mass of entity `id`'s body is, metres on the world axes.
    pub(crate) fn centre_of_mass(&self, id: EntityId) -> Result<[f64; 3], SimError> {
        Ok(vector_to_array(self.body(id)?.center_of_mass()))
    }

    /// How high the nearest fixed collider under `from` is, metres: a deck, a floor, a
    /// ground; `None` over nothing but the terrain, which is not one of them.
    pub(crate) fn deck_below(&self, from: [f64; 3]) -> Option<f64> {
        let (ray, _) = ray_of(from, [0.0, -1.0, 0.0], MAX_COORDINATE_M)?;
        let capsules: HashSet<ColliderHandle> = self
            .characters
            .values()
            .map(|capsule| capsule.collider)
            .collect();
        self.world
            .colliders
            .iter()
            .filter(|(handle, collider)| {
                self.terrain != Some(*handle)
                    && !capsules.contains(handle)
                    && !collider
                        .parent()
                        .and_then(|parent| self.world.bodies.get(parent))
                        .is_some_and(RigidBody::is_dynamic)
            })
            .filter_map(|(_, collider)| {
                collider
                    .shape()
                    .cast_ray(&self.standing(collider), &ray, MAX_COORDINATE_M, true)
            })
            .filter(|way| way.is_finite())
            .min_by(f64::total_cmp)
            .map(|way| from[1] - way)
    }

    /// Whether the bodies of `placed`, each at the pose given with it, would overlap
    /// anything they collide with that is none of them: the terrain, a solid, a body, a
    /// character.
    pub(crate) fn would_meet(&self, placed: &[(EntityId, Pose)]) -> Result<bool, SimError> {
        let mut own = HashSet::new();
        let mut parts = Vec::new();
        for (id, pose) in placed {
            let pose = library_pose(check_pose(*id, *pose)?);
            for &handle in self.body(*id)?.colliders() {
                own.insert(handle);
                let Some(collider) = self.world.colliders.get(handle) else {
                    continue;
                };
                let Some(offset) = collider.position_wrt_parent() else {
                    continue;
                };
                let at = pose * *offset;
                parts.push((collider, at, collider.shape().compute_aabb(&at)));
            }
        }
        for (handle, other) in self.world.colliders.iter() {
            if own.contains(&handle) {
                continue;
            }
            let there = self.standing(other);
            let bounds = other.shape().compute_aabb(&there);
            for (collider, at, around) in &parts {
                if collider.collision_groups().test(other.collision_groups())
                    && bounds.intersects(around)
                    && overlapping(at, collider.shape(), &there, other.shape())?
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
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
    /// is added, or when a running world's layers change. A body kept from characters
    /// ([`Physics::keep_from_characters`]) stays so.
    pub fn set_groups(&mut self, id: EntityId, groups: Groups) -> Result<(), SimError> {
        let kept = self.kept_from_characters(id)?;
        self.set_groups_as(id, groups, kept)
    }

    /// Puts the colliders of the dynamic body `id` on the upper copy of its layers
    /// ([`HIGH`]), where a character's capsule never meets it, or back on the layers
    /// themselves; it goes on meeting the world and the other bodies as before. What a loose
    /// item light enough to be passed over has ([`crate::loose`]), as a body too heavy to push
    /// has by its mass. [`SimError::NoBody`] without a dynamic body.
    pub fn keep_from_characters(&mut self, id: EntityId, keep: bool) -> Result<(), SimError> {
        let groups = self.groups(id)?;
        self.set_groups_as(id, groups, keep)
    }

    /// Whether the colliders of entity `id` are on the upper copy of their layers.
    fn kept_from_characters(&self, id: EntityId) -> Result<bool, SimError> {
        let is_dynamic = self.kind(id) == Some(Kind::Dynamic);
        let handle = *self.bodies.get(&id).ok_or(SimError::NoBody(id))?;
        let Some(body) = self.world.bodies.get(handle) else {
            return Err(SimError::NoBody(id));
        };
        let on_upper = body
            .colliders()
            .first()
            .and_then(|c| self.world.colliders.get(*c))
            .is_some_and(|c| c.collision_groups().memberships.bits() & HIGH != 0);
        Ok(is_dynamic && on_upper)
    }

    /// [`Physics::set_groups`] with the upper copy decided by the caller: a body on it stays
    /// there, a fixed collider never is.
    fn set_groups_as(&mut self, id: EntityId, groups: Groups, upper: bool) -> Result<(), SimError> {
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
                collider.set_collision_groups(groups.interaction(upper && is_dynamic));
            }
        }
        Ok(())
    }

    /// Takes the dynamic body of entity `id` into a character's hands: from now on its
    /// colliders are on no layer and collide with nothing, so nothing meets it, not the
    /// ground, not a body, not a query; nothing moves it but [`Physics::teleport`] and
    /// gravity on its own, and the simulation puts it back in front of its holder every tick
    /// (`crate::throw` docs). The collision layers it had, to give back with
    /// [`Physics::set_groups`] when it leaves the hands. [`SimError::NoBody`] without a
    /// dynamic body.
    pub fn hold(&mut self, id: EntityId) -> Result<Groups, SimError> {
        let groups = self.groups(id)?;
        self.set_groups(id, Groups::NONE)?;
        Ok(groups)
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
        self.ray_parts(
            &self.body_parts(id, &colliders, groups),
            &ray,
            unit,
            origin,
            max_m,
        )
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
            &self.plain_parts(self.parts(std::slice::from_ref(&capsule.collider), groups)),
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

    /// [`Physics::parts`] for the colliders of entity `id`, each with the number of the
    /// mounted collider it is ([`Strike::mounted`]), `None` for the entity's own: the ones
    /// the body holds after its own, in their order.
    fn body_parts(
        &self,
        id: EntityId,
        colliders: &[ColliderHandle],
        groups: Groups,
    ) -> Vec<(Part<'_>, Option<u16>)> {
        let own = self
            .own_colliders
            .get(&id)
            .copied()
            .unwrap_or(colliders.len());
        colliders
            .iter()
            .enumerate()
            .filter_map(|(n, handle)| {
                let collider = self.world.colliders.get(*handle)?;
                on_layers(groups, groups_of(collider)).then(|| {
                    (
                        (collider.shape(), self.standing(collider)),
                        // Lazy: the difference is not one to take for the entity's own.
                        (n >= own).then(|| u16::try_from(n - own).unwrap_or(u16::MAX)),
                    )
                })
            })
            .collect()
    }

    /// [`Physics::parts`] for colliders nobody mounted: none of them is numbered.
    fn plain_parts<'a>(&self, parts: Vec<Part<'a>>) -> Vec<(Part<'a>, Option<u16>)> {
        parts.into_iter().map(|part| (part, None)).collect()
    }

    /// The first strike of `ray` among `parts`, in their order: the nearest.
    fn ray_parts(
        &self,
        parts: &[(Part<'_>, Option<u16>)],
        ray: &Ray,
        unit: [f64; 3],
        origin: [f64; 3],
        max_m: f64,
    ) -> Option<Strike> {
        let mut best: Option<Strike> = None;
        for ((shape, at), mounted) in parts {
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
                mounted: *mounted,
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
        self.sweep_parts(
            &self.body_parts(id, &colliders, groups),
            probe,
            &from,
            travel,
        )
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
            &self.plain_parts(self.parts(std::slice::from_ref(&terrain), groups)),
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
            &self.plain_parts(self.parts(std::slice::from_ref(&capsule.collider), groups)),
            probe,
            &from,
            travel,
        )
    }

    /// The first strike of the sweep among `parts`, in their order; at a tie the first.
    fn sweep_parts(
        &self,
        parts: &[(Part<'_>, Option<u16>)],
        probe: &Probe,
        from: &LibraryPose,
        travel: Vector,
    ) -> Result<Option<Strike>, SimError> {
        let mut best: Option<Strike> = None;
        for ((shape, at), mounted) in parts {
            let Some(mut strike) = sweep_shape(probe, from, travel, *shape, at)? else {
                continue;
            };
            strike.mounted = *mounted;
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
        self.overlaps_parts(&self.body_parts(id, &colliders, groups), probe, pose)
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
            &self.plain_parts(self.parts(std::slice::from_ref(&terrain), groups)),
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
            &self.plain_parts(self.parts(std::slice::from_ref(&capsule.collider), groups)),
            probe,
            pose,
        )
        .map(Some)
    }

    /// Whether the probe overlaps any of `parts`.
    fn overlaps_parts(
        &self,
        parts: &[(Part<'_>, Option<u16>)],
        probe: &Probe,
        pose: Pose,
    ) -> Result<bool, SimError> {
        probe.check()?;
        let pose = check_probe_pose(pose)?;
        let shape = probe.shape();
        for ((other, at), _) in parts {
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
                Some(parent) => self.world.bodies.get(parent).and_then(owner).map(Some),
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
        for id in &self.dynamic {
            // The list and the map are kept in step with the library's set, so a stale
            // handle cannot happen.
            let Some(body) = self
                .bodies
                .get(id)
                .and_then(|handle| self.world.bodies.get(*handle))
            else {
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
            // What a vehicle's wheels keep: two runs that agree on the bodies must agree on
            // the springs and on each wheel's spin and stored slip too, or they part at the
            // next bump.
            if let Some(vehicle) = self.vehicles.get(id) {
                hasher.write_u32(vehicle.model.substeps);
                for wheel in &vehicle.state.wheels {
                    hasher.write_f64(wheel.compression_m);
                    hasher.write_f64(wheel.rate_mps);
                    hasher.write_u64(wheel.rim_strikes);
                    hasher.write_f64(wheel.spin_rad_s);
                    hasher.write_f64(wheel.slip_longitudinal);
                    hasher.write_f64(wheel.slip_lateral);
                }
                // What its wheels keep of soft ground, under a mark of its own, only while any
                // does: a world on firm ground hashes as before step 4.
                if vehicle
                    .state
                    .wheels
                    .iter()
                    .any(|wheel| wheel.soft.is_kept())
                {
                    hasher.write_u64(HASH_MARK_SOFT_GROUND);
                    for wheel in &vehicle.state.wheels {
                        hasher.write_f64(wheel.soft.sinkage_m);
                        match wheel.soft.rut {
                            Some(([x, z], entry)) => {
                                hasher.write_bool(true);
                                hasher.write_i64(x);
                                hasher.write_i64(z);
                                hasher.write_f64(entry);
                            }
                            None => hasher.write_bool(false),
                        }
                        hasher.write_f64(wheel.soft.fresh_m);
                        hasher.write_f64(wheel.soft.load_n);
                    }
                }
                // Where a braked vehicle's tyres reckon it stands, under a mark of its own,
                // only while a brake holds one of them.
                if let Some(place) = vehicle.state.place {
                    hasher.write_u64(HASH_MARK_HELD_TYRES);
                    for v in place.position.into_iter().chain(place.rotation) {
                        hasher.write_f64(v);
                    }
                }
                // How a chassis with jointed bodies went in the last step, under a mark of its
                // own: its wheels reckon from it how it goes without them. A vehicle nothing
                // is jointed to has none and hashes as before.
                if let Some(went) = &vehicle.went {
                    hasher.write_u64(HASH_MARK_WENT);
                    let Went {
                        going,
                        turning,
                        force,
                        torque,
                    } = went;
                    for v in [going, turning, force, torque].into_iter().flatten() {
                        hasher.write_f64(*v);
                    }
                }
                // What its steering keeps, under a mark of its own, only while it has a
                // `steering` block: two runs that agree on the bodies must agree on where
                // the wheels point too, or they part at the next tick. A world without the
                // block hashes as before.
                if vehicle.spec.steering.is_some() {
                    hasher.write_u64(HASH_MARK_STEERING);
                    hasher.write_f64(vehicle.state.steer_rad);
                    // How fast it turns, only while it does: a steering that stands still
                    // hashes as it did before the self-aligning moment moved it.
                    if vehicle.state.steer_rate_rad_s != 0.0 {
                        hasher.write_f64(vehicle.state.steer_rate_rad_s);
                    }
                }
                // What its drivetrain keeps, under a mark of its own, only while it has one:
                // two runs that agree on the wheels must agree on the engine, the gear and
                // the locks too, or they part at the next shift. A world without a drivetrain
                // hashes as before.
                if let Some(drivetrain) = &vehicle.state.drivetrain {
                    hasher.write_u64(HASH_MARK_DRIVETRAIN);
                    hasher.write_f64(drivetrain.engine_rad_s);
                    hasher.write_u64(drivetrain.gear as u64);
                    hasher.write_u32(drivetrain.shift_left);
                    hasher.write_u64(drivetrain.shift_to as u64);
                    for held in drivetrain.held {
                        hasher.write_bool(held);
                    }
                    for lock in &drivetrain.locks {
                        hasher.write_bool(*lock);
                    }
                }
            }
        }
    }

    /// Makes the joint of entity `id`: it holds the entity's dynamic body to the body of
    /// `other` (dynamic or fixed), or to the world when `other` is `None`, as `spec` says. The joint is
    /// the library's second body the entity and its first the other (or the world), so what
    /// it measures is the entity's relative to what holds it.
    ///
    /// Where the bodies stand when this runs is where the joint is satisfied: its point is
    /// `spec.anchor` in the entity's frame and `spec.other_anchor` in the other's (or the
    /// world's), or when that is left out the point that meets the first; its frames are
    /// turned so that a hinge's angle, a slider's offset and a cone's swing are 0 there. With
    /// `keep_frame`, a joint the entity already has keeps the frames it was made with (what
    /// it measures stays counted from where it was made) and takes only the link's limits and
    /// motor; without, a joint it had is replaced. With `frames` (what [`Physics::joint_frames`]
    /// gave for a joint of the same anchors, axis and other) the joint is made with those
    /// frames, so what it measures goes on counted from where it was first made. Both bodies
    /// wake. Every number is checked before anything changes: an entity without a body, or
    /// a joint entity without a dynamic one, is [`SimError::NoBody`].
    pub fn set_joint(
        &mut self,
        id: EntityId,
        other: Option<EntityId>,
        spec: JointSpec,
        frames: Option<Frames>,
    ) -> Result<(), SimError> {
        check_joint(id, &spec)?;
        let frames =
            frames.map(|frames| (library_pose(frames.holder), library_pose(frames.entity)));
        let (holder, entity) = match other {
            Some(other) => {
                let holder = self
                    .bodies
                    .get(&other)
                    .copied()
                    .ok_or(SimError::NoBody(other))?;
                (holder, jointed_handle(self, id)?)
            }
            None => {
                let entity = jointed_handle(self, id)?;
                (self.world_anchor_for(id)?, entity)
            }
        };
        let (frame1, frame2) = match frames {
            Some(frames) => frames,
            None => {
                let frame2 = entity_frame(&spec.link, spec.anchor);
                let of_entity = library_pose(pose_of(self.body(id)?));
                let of_holder = match other {
                    Some(other) => library_pose(pose_of(self.body(other)?)),
                    None => library_pose(rest()),
                };
                let made = of_holder.inverse() * of_entity * frame2;
                let frame1 = match spec.other_anchor {
                    Some(at) => LibraryPose::from_parts(vector(at), made.rotation),
                    None => made,
                };
                (frame1, frame2)
            }
        };
        let data = library_joint(&spec.link, frame1, frame2);
        self.remove_joint(id);
        let handle = self.world.impulse_joints.insert(holder, entity, data, true);
        self.joints.insert(id, handle);
        match actuator_axis(&spec.link) {
            Some(axis) => {
                self.actuated.insert(id, axis);
            }
            None => {
                self.actuated.remove(&id);
            }
        }
        Ok(())
    }

    /// The frames the joint of entity `id` was made with ([`Frames`]); `None` without a
    /// joint.
    pub fn joint_frames(&self, id: EntityId) -> Option<Frames> {
        let handle = self.joints.get(&id).copied()?;
        let joint = self.world.impulse_joints.get(handle)?;
        let first = joint.data.local_frame1;
        let second = joint.data.local_frame2;
        Some(Frames {
            holder: Pose {
                position: [
                    first.translation.x,
                    first.translation.y,
                    first.translation.z,
                ],
                rotation: [
                    first.rotation.x,
                    first.rotation.y,
                    first.rotation.z,
                    first.rotation.w,
                ],
            },
            entity: Pose {
                position: [
                    second.translation.x,
                    second.translation.y,
                    second.translation.z,
                ],
                rotation: [
                    second.rotation.x,
                    second.rotation.y,
                    second.rotation.z,
                    second.rotation.w,
                ],
            },
        })
    }

    /// Takes the joint of entity `id` out of the world, waking what it held. Whether there
    /// was one.
    pub fn remove_joint(&mut self, id: EntityId) -> bool {
        let Some(handle) = self.joints.remove(&id) else {
            return false;
        };
        if !self.world.impulse_joints.contains(handle) {
            return false;
        }
        self.world.impulse_joints.remove(handle, true);
        self.actuated.remove(&id);
        true
    }

    /// The entities with a joint in the world, in id order.
    pub fn joint_ids(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.joints
            .iter()
            .filter(|(_, handle)| self.world.impulse_joints.contains(**handle))
            .map(|(id, _)| *id)
    }

    /// Whether entity `id` has a joint in the world.
    pub fn has_joint(&self, id: EntityId) -> bool {
        self.joints
            .get(&id)
            .is_some_and(|handle| self.world.impulse_joints.contains(*handle))
    }

    /// Whether the dynamic body of `id` may fall asleep. It may by default; kept awake, it
    /// never sleeps until it may again, however still it lies: for a trunk the simulation
    /// hinges to its stump while it falls ([`crate::felling`]), which starts slower than the
    /// library's sleep threshold and would else lie asleep on its lean forever. The setting
    /// is the body's, so a body made again may sleep until this is asked again. Wakes the
    /// body. An entity without a dynamic body is [`SimError::NoBody`].
    pub fn set_may_sleep(&mut self, id: EntityId, may_sleep: bool) -> Result<(), SimError> {
        let handle = moved_handle(self, id, "a sleep setting")?;
        let Some(body) = self.world.bodies.get_mut(handle) else {
            return Err(SimError::NoBody(id));
        };
        *body.activation_mut() = if may_sleep {
            RigidBodyActivation::default()
        } else {
            RigidBodyActivation::cannot_sleep()
        };
        body.wake_up(true);
        Ok(())
    }

    /// Commands the speed of entity `id`'s actuator for the next step: `speed` radians per
    /// second about a hinge's axis, metres per second along a slider's, the joint entity's
    /// relative to what holds it. The motor reaches it while what it drives takes less than
    /// its limit ([`JointSpec`]'s `actuator`), and holds still at 0 under less. With `wake`
    /// the two bodies are woken. The joint counts as modified: its staging is made again, so
    /// the simulation asks only when the speed moved by more than [`ACTUATOR_BAND_RADPS`].
    /// Refused for an entity without a joint, for a joint without an actuator, and for a
    /// speed that is not finite: nothing changes then.
    pub fn drive_joint(&mut self, id: EntityId, speed: f64, wake: bool) -> Result<(), SimError> {
        let Some(axis) = self.actuated.get(&id).copied() else {
            return if self.has_joint(id) {
                Err(SimError::BadInput(format!(
                    "entity {id}'s joint has no actuator to drive; give it one with joint.set"
                )))
            } else {
                Err(SimError::NoJoint(id))
            };
        };
        if !speed.is_finite() {
            return Err(SimError::BadInput(format!(
                "the speed asked of entity {id}'s actuator is {speed}; give a finite number"
            )));
        }
        let handle = self.joints.get(&id).copied().ok_or(SimError::NoJoint(id))?;
        if wake {
            self.wake_joined(handle);
        }
        let Some(joint) = self.world.impulse_joints.get_mut(handle, wake) else {
            return Err(SimError::NoJoint(id));
        };
        let damping = joint.data.motor(axis).map_or(0.0, |motor| motor.damping);
        joint.data.set_motor_velocity(axis, speed, damping);
        Ok(())
    }

    /// Wakes the two bodies of joint `handle` and every body jointed to them, along the
    /// joints, as far as [`ACTUATOR_CHAIN_MAX`] joints away. The library's own waking covers
    /// the two bodies of the joint commanded only; a body asleep behind a second joint (a
    /// blade bolted to an arm) takes no impulse and so holds the first rigid, as if the arm
    /// were bolted to the world: its actuator pushes without moving it.
    fn wake_joined(&mut self, handle: ImpulseJointHandle) {
        let Some(joint) = self.world.impulse_joints.get(handle) else {
            return;
        };
        let mut joined = HashSet::from([joint.body1(), joint.body2()]);
        for _ in 0..gamecraft_world::limits::ACTUATOR_CHAIN_MAX {
            let mut more = HashSet::new();
            for (_, other) in self.world.impulse_joints.iter() {
                let (a, b) = (other.body1(), other.body2());
                if joined.contains(&a) && !joined.contains(&b) {
                    more.insert(b);
                } else if joined.contains(&b) && !joined.contains(&a) {
                    more.insert(a);
                }
            }
            if more.is_empty() {
                break;
            }
            joined.extend(more);
        }
        // `get_mut` wakes the body it gives.
        for body in joined {
            self.world.bodies.get_mut(body);
        }
    }

    /// What entity `id`'s actuator did in the last substep: the force it pushed with along
    /// its axis (newton-metres of a hinge, newtons of a slider; the impulse the motor applied
    /// over that substep, positive the way a positive speed turns or slides), and whether that
    /// was its limit (it is then as strong as it can be: what it drives takes all it has).
    /// [`SimError::NoJoint`] without a joint in the world.
    pub fn actuation(&self, id: EntityId) -> Result<(f64, bool), SimError> {
        let handle = self.joints.get(&id).copied().ok_or(SimError::NoJoint(id))?;
        let Some(joint) = self.world.impulse_joints.get(handle) else {
            return Err(SimError::NoJoint(id));
        };
        let axis = self
            .actuated
            .get(&id)
            .copied()
            .ok_or(SimError::NoJoint(id))?;
        let motor = joint.data.motor(axis).ok_or(SimError::NoJoint(id))?;
        let dt = substep_dt(&self.world);
        if dt <= 0.0 {
            return Ok((0.0, false));
        }
        let most = motor.max_force * dt;
        // The library counts a motor's impulse the other way round from a locked axis's: it
        // is negative when the motor turns the joint's entity the positive way about (along)
        // the axis, so it is read back negated to say what the entity is pushed with.
        Ok((
            -motor.impulse / dt,
            motor.impulse.abs() >= most * (1.0 - 1.0e-9),
        ))
    }

    /// The joint of entity `id` as the last substep left it: what it measures and what it
    /// carried ([`JointState`]). Before the first step it carried nothing.
    pub fn joint(&self, id: EntityId) -> Result<JointState, SimError> {
        let handle = self.joints.get(&id).copied().ok_or(SimError::NoJoint(id))?;
        let Some(joint) = self.world.impulse_joints.get(handle) else {
            return Err(SimError::NoJoint(id));
        };
        let (Some(first), Some(second)) = (
            self.world.bodies.get(joint.body1()),
            self.world.bodies.get(joint.body2()),
        ) else {
            return Err(SimError::NoJoint(id));
        };
        let world1 = library_pose(pose_of(first)) * joint.data.local_frame1;
        let world2 = library_pose(pose_of(second)) * joint.data.local_frame2;
        let between = world2.translation - world1.translation;
        // The library's impulses are those of the last substep it took.
        let dt = substep_dt(&self.world);
        let carried = |from: usize| {
            joint
                .impulses
                .iter()
                .skip(from)
                .take(3)
                .map(|v| v * v)
                .sum::<f64>()
                .sqrt()
                / dt
        };
        let state = JointState {
            angle_deg: rad_to_deg(hinge_angle(world1, world2)),
            offset_m: between.dot(world1.rotation.mul_vec3(Vector::X)),
            swing_deg: rad_to_deg(
                world1
                    .rotation
                    .mul_vec3(Vector::Z)
                    .dot(world2.rotation.mul_vec3(Vector::Z))
                    .clamp(-1.0, 1.0)
                    .pacos(),
            ),
            length_m: between.length(),
            force_n: carried(0),
            torque_nm: carried(3),
        };
        let finite = [
            state.angle_deg,
            state.offset_m,
            state.swing_deg,
            state.length_m,
            state.force_n,
            state.torque_nm,
        ];
        if finite.iter().all(|v| v.is_finite()) {
            Ok(state)
        } else {
            Err(SimError::BadInput(format!(
                "the joint of entity {id} is not at finite places; nothing can be read from it"
            )))
        }
    }

    /// Brings the vehicle of entity `id` in line with `spec`: made when the physics holds
    /// none for it, made again when its body is another than the one it was made on (a body
    /// that starts again at rest, as after a change to its entity) or when the spec changed
    /// (the wheels, the lock, the forces), kept otherwise. Made again on the same body with
    /// as many wheels as before, it keeps the state of its wheels (how far each has
    /// compressed, how fast, how often its tyre struck its rim, how far it has rolled), so a
    /// tyre's pressure changes while the vehicle is driven without a jolt. Whether
    /// it was made. The entity needs a dynamic body ([`SimError::NoBody`]); the spec is
    /// checked before anything changes, and its wheels by the wheel model's fence, which
    /// refuses a spring, a damper, a bar or a wheel mass too strong for the mass it acts on
    /// at the vehicle's substeps, naming the field and the nearest valid value.
    pub fn sync_vehicle(&mut self, id: EntityId, spec: VehicleSpec) -> Result<bool, SimError> {
        check_vehicle(id, &spec)?;
        let chassis = moved_handle(self, id, "a vehicle")?;
        if let Some(vehicle) = self.vehicles.get(&id)
            && vehicle.chassis == chassis
            && vehicle.spec == spec
        {
            return Ok(false);
        }
        let body = self.world.bodies.get(chassis).ok_or(SimError::NoBody(id))?;
        let Some((_, com)) = stood_of(body) else {
            return Err(SimError::NoBody(id));
        };
        let mass = body.mass();
        // The model counts the wheels from the centre of mass.
        let from_com = VehicleSpec {
            wheels: spec
                .wheels
                .iter()
                .map(|wheel| WheelSpec {
                    position: sub(wheel.position, com),
                    ..*wheel
                })
                .collect(),
            ..spec.clone()
        };
        let model = VehicleModel::resolve(&from_com, mass).map_err(|e| model_refused(id, e))?;
        let dt = self.world.integration_parameters.dt;
        let gravity_xyz = {
            let gravity = self.world.gravity;
            (gravity.x * gravity.x + gravity.y * gravity.y + gravity.z * gravity.z).sqrt()
        };
        model
            .check(mass, gravity_xyz, dt)
            .map_err(|e| model_refused(id, e))?;
        let count = spec.wheels.len();
        // What the zones keep: as the run left it while the zones are the same and the
        // document says of them what it said, as the document says where it says else of a
        // zone's health, fuel or pressure than it did ([`VehicleDamage::reseed`]) or where
        // the zones are not the same, and nothing while the vehicle has no zones.
        let before = self
            .vehicles
            .get(&id)
            .map(|previous| previous.spec.zones.clone())
            .or_else(|| self.parked.get(&id).map(|(_, _, zones)| zones.clone()));
        if spec.zones.is_empty() {
            self.damage.remove(&id);
        } else if let Some(damage) = self
            .damage
            .get_mut(&id)
            .filter(|damage| damage.fits(&spec.zones))
        {
            if let Some(before) = before {
                damage.reseed(&before, &spec.zones);
            }
        } else {
            self.damage.insert(id, VehicleDamage::of(&spec.zones));
        }
        // What the wheels keep: their state, when the vehicle is made again on its body with
        // as many wheels as before.
        let as_many = |state: &Dynamics| state.wheels.len() == model.wheels.len();
        let kept = match self.vehicles.get(&id) {
            Some(previous) if previous.chassis == chassis && as_many(&previous.state) => {
                Some((previous.state.clone(), previous.spin.clone()))
            }
            // The body was made again: what its wheels kept waits for it.
            _ => self
                .parked
                .remove(&id)
                .filter(|(state, _, _)| as_many(state))
                .map(|(state, spin, _)| (state, spin)),
        };
        let went = self
            .vehicles
            .get(&id)
            .filter(|previous| previous.chassis == chassis)
            .and_then(|previous| previous.went);
        let Some(carried) = self.carried_of(chassis) else {
            return Err(SimError::NoBody(id));
        };
        let stood = stood_carried(body, &carried, None, [0.0; 3]);
        let frames: Vec<WheelFrame> = spec
            .wheels
            .iter()
            .zip(model.wheels.iter())
            .map(|(_, wheel)| match &stood {
                Some(stood) => wheel_frame(stood, wheel.position, 0.0),
                None => WheelFrame {
                    mount: wheel.position,
                    axis: [0.0, -1.0, 0.0],
                    axle: [1.0, 0.0, 0.0],
                },
            })
            .collect();
        self.vehicles.insert(
            id,
            Vehicle {
                chassis,
                carried,
                resting: Resting::NONE,
                spec,
                model,
                state: Dynamics {
                    wheels: Vec::new(),
                    drivetrain: None,
                    steer_rad: 0.0,
                    steer_rate_rad_s: 0.0,
                    place: None,
                },
                ticks: vec![WheelTick::quiet(); count],
                frames,
                planes: vec![None; count],
                ends: vec![[0.0; 3]; count],
                steer: vec![0.0; count],
                asked: vec![TyreAsk::FREE; count],
                surfaces: vec![None; count],
                spin: vec![0.0; count],
                spin_step: vec![0.0; count],
                landing: Landing::NONE,
                went,
                previous: None,
                sinkage_before: Vec::new(),
                rut_before: Vec::new(),
                loose_seen: Vec::new(),
                soft_changed_at: None,
                released: false,
                rest_ticks: 0,
                asked_before: None,
                wetness_before: 0.0,
                slept: false,
                parked: false,
                problem: None,
                drivetrain: None,
            },
        );
        // A tyre the document says has less air is that tyre from the first step, and as it
        // is read before any.
        self.wear_wheels_of(id);
        let Some(vehicle) = self.vehicles.get_mut(&id) else {
            return Ok(true);
        };
        vehicle.state = vehicle.model.new_state();
        if let Some((state, spin)) = kept {
            // The drivetrain's state goes with the wheels' when the vehicle keeps its
            // drivetrain; one that gained or lost the block starts over.
            let drivetrain = match (&vehicle.state.drivetrain, &state.drivetrain) {
                (Some(fresh), Some(kept)) if fresh.locks.len() == kept.locks.len() => {
                    Some(kept.clone())
                }
                _ => vehicle.state.drivetrain.clone(),
            };
            vehicle.state = state;
            vehicle.state.drivetrain = drivetrain;
            vehicle.spin = spin;
        }
        Ok(true)
    }

    /// Takes the vehicle of entity `id` out of the world; its body goes on as any body.
    /// Whether there was one.
    pub fn remove_vehicle(&mut self, id: EntityId) -> bool {
        // What the wheels still hold on the body goes with it, and what waited for a vehicle
        // to come is not waited for any more.
        self.parked.remove(&id);
        self.damage.remove(&id);
        match self.vehicles.remove(&id) {
            Some(vehicle) => {
                if let Some(body) = self.world.bodies.get_mut(vehicle.chassis) {
                    body.reset_forces(false);
                    body.reset_torques(false);
                }
                true
            }
            None => false,
        }
    }

    /// Forgets the wheel state that waited for the vehicles `keep` says are none: an entity
    /// that is no vehicle any more, or has no body for one.
    pub fn forget_parked(&mut self, keep: impl Fn(EntityId) -> bool) {
        self.parked.retain(|id, _| keep(*id));
    }

    /// The entities with a vehicle in the world, in id order.
    pub fn vehicle_ids(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.vehicles.keys().copied()
    }

    /// The vehicles with hit zones, in id order ([`crate::vehicle_damage`]).
    pub fn zoned(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.vehicles
            .iter()
            .filter(|(_, vehicle)| !vehicle.spec.zones.is_empty())
            .map(|(id, _)| *id)
    }

    /// The hit zones of the vehicle `id` as they are: each zone's health and each tank's
    /// litres ([`ZoneRead`]); `None` where the physics holds no vehicle with zones for it.
    pub fn vehicle_zones(&self, id: EntityId) -> Option<Vec<ZoneRead>> {
        let vehicle = self.vehicles.get(&id)?;
        let damage = self.damage.get(&id)?;
        Some(damage.read(&vehicle.spec.zones))
    }

    /// Whether the engine of the vehicle `id` gives torque: `None` where the physics holds no
    /// vehicle with zones for it (then nothing stops it).
    pub fn engine_runs(&self, id: EntityId) -> Option<bool> {
        let vehicle = self.vehicles.get(&id)?;
        let damage = self.damage.get(&id)?;
        Some(damage.engine_runs(&vehicle.spec.zones))
    }

    /// The names of the zones of the vehicle `id`.
    pub(crate) fn zone_names(&self, id: EntityId) -> Vec<&str> {
        self.vehicles
            .get(&id)
            .map(|vehicle| {
                vehicle
                    .spec
                    .zones
                    .iter()
                    .map(|card| card.name.as_str())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Mends the zones of the vehicle `id` ([`VehicleDamage::repair`]): the zone at `zone` of
    /// its list, or every zone; the names of the ones it mended.
    /// [`SimError::NoVehicle`] where the physics holds no vehicle with zones for it.
    pub fn repair_vehicle(
        &mut self,
        id: EntityId,
        zone: Option<usize>,
    ) -> Result<Vec<String>, SimError> {
        let vehicle = self
            .vehicles
            .get(&id)
            .filter(|vehicle| !vehicle.spec.zones.is_empty());
        let damage = self.damage.get_mut(&id);
        let (Some(vehicle), Some(damage)) = (vehicle, damage) else {
            return Err(SimError::NoVehicle(id));
        };
        if zone.is_some_and(|zone| zone >= vehicle.spec.zones.len()) {
            return Err(SimError::NoVehicle(id));
        }
        let repaired: Vec<String> = damage
            .repair(&vehicle.spec.zones, zone)
            .into_iter()
            .filter_map(|index| vehicle.spec.zones.get(index).map(|card| card.name.clone()))
            .collect();
        // A tyre mended is the whole one from now, not from the next tick: as it is read.
        self.wear_wheels_of(id);
        Ok(repaired)
    }

    /// The wheels of vehicle `id` as its zones have them now ([`wear_wheels`]): what a start
    /// reads of the document and a repair leaves, without a step in between.
    fn wear_wheels_of(&mut self, id: EntityId) {
        let Some(vehicle) = self.vehicles.get_mut(&id) else {
            return;
        };
        let Some(damage) = self.damage.get(&id) else {
            return;
        };
        let count = vehicle.spec.wheels.len();
        let flats: Vec<bool> = (0..count)
            .map(|wheel| damage.flat(&vehicle.spec.zones, wheel))
            .collect();
        let pressures: Vec<Option<f64>> = (0..count)
            .map(|wheel| damage.pressure_of_wheel(&vehicle.spec.zones, wheel))
            .collect();
        wear_wheels(&mut vehicle.model, &vehicle.spec, &flats, &pressures);
    }

    /// Every vehicle with zones, in id order, with what they keep and their cards: whole or
    /// hurt, as a session that keeps the run writes them into the document
    /// ([`VehicleDamage::document`]).
    pub fn with_zones(&self) -> impl Iterator<Item = (EntityId, &VehicleDamage, &[ZoneCard])> {
        self.damage.iter().filter_map(|(id, damage)| {
            let vehicle = self.vehicles.get(id)?;
            (!vehicle.spec.zones.is_empty()).then_some((*id, damage, &vehicle.spec.zones[..]))
        })
    }

    /// The vehicles whose zones are hurt, whose tanks are not full or whose tyres are not at
    /// their pressure, in id order, with what they keep: what the state's hash writes
    /// ([`VehicleDamage::write`]).
    pub fn damaged(&self) -> impl Iterator<Item = (EntityId, &VehicleDamage, &[ZoneCard])> {
        self.with_zones()
            .filter(|(_, damage, cards)| !damage.is_whole(cards))
    }

    /// Whether the world holds a vehicle: something the step drives.
    pub fn has_vehicle(&self) -> bool {
        !self.vehicles.is_empty()
    }

    /// Whether entity `id` has a vehicle in the world.
    pub fn has_vehicle_for(&self, id: EntityId) -> bool {
        self.vehicles.contains_key(&id)
    }

    /// The vehicle of entity `id` as the last step left it ([`VehicleState`]): its speed,
    /// how fast it turns, and each wheel's contact, suspension, steering angle, forces,
    /// slip and tyre. Before the first step nothing has touched anything.
    pub fn vehicle(&self, id: EntityId) -> Result<VehicleState, SimError> {
        let vehicle = self.vehicles.get(&id).ok_or(SimError::NoVehicle(id))?;
        let chassis = self
            .world
            .bodies
            .get(vehicle.chassis)
            .ok_or(SimError::NoVehicle(id))?;
        let pose = pose_of(chassis);
        let velocity = velocity_of(chassis);
        // The entity's facing and up, in the world.
        let turn = rotation(pose.rotation);
        let facing = turn.mul_vec3(Vector::new(0.0, 0.0, -1.0));
        let speed: f64 = [facing.x, facing.y, facing.z]
            .iter()
            .zip(velocity.linear)
            .map(|(a, b)| a * b)
            .sum();
        let wheels = vehicle
            .spec
            .wheels
            .iter()
            .enumerate()
            .map(|(i, spec)| {
                let tick = vehicle
                    .ticks
                    .get(i)
                    .copied()
                    .unwrap_or_else(WheelTick::quiet);
                let wheel = vehicle.model.wheels.get(i);
                let found = vehicle.planes.get(i).and_then(Option::as_ref);
                let (point, normal) = match found {
                    Some((plane, _)) => (plane.point, plane.normal),
                    None => (
                        vehicle.ends.get(i).copied().unwrap_or_default(),
                        [0.0, 1.0, 0.0],
                    ),
                };
                let tyre = wheel.and_then(|wheel| wheel.tyre.as_ref());
                let rest = wheel.map_or(spec.rest_length, |wheel| wheel.strut.rest_length_m);
                WheelState {
                    cast: if spec.has_tyre() {
                        Cast::Cylinder
                    } else {
                        Cast::Ray
                    },
                    contact: tick.contact,
                    on: found.and_then(|(_, collider)| self.entity_of_collider(*collider)),
                    point,
                    normal,
                    suspension_m: rest - tick.compression_m,
                    steer_deg: rad_to_deg(vehicle.steer.get(i).copied().unwrap_or(0.0)),
                    force_n: tick.strut_force_n.max(0.0),
                    spring_force_n: tick.spring_force_n,
                    stop_force_n: tick.stop_force_n,
                    bar_force_n: tick.bar_force_n,
                    damper_force_n: tick.damper_force_n,
                    slip_mps: tick.side_speed_mps,
                    spin_deg: rad_to_deg(
                        vehicle
                            .spin
                            .get(i)
                            .copied()
                            .unwrap_or(0.0)
                            .rem_euclid(core::f64::consts::TAU),
                    ),
                    forward_impulse_ns: tick.longitudinal_force_n * DT,
                    side_impulse_ns: tick.lateral_force_n * DT,
                    surface: vehicle
                        .surfaces
                        .get(i)
                        .and_then(Option::as_ref)
                        .and_then(|(name, _)| name.clone()),
                    grip: vehicle
                        .surfaces
                        .get(i)
                        .and_then(Option::as_ref)
                        .map_or(1.0, |(_, grip)| *grip),
                    spin_rad_s: tick.spin_rad_s,
                    slip_ratio: tick.slip_ratio,
                    slip_angle: tick.slip_angle,
                    longitudinal_force_n: tick.longitudinal_force_n,
                    lateral_force_n: tick.lateral_force_n,
                    compression_m: tick.compression_m,
                    rate_mps: tick.rate_mps,
                    ground_force_n: tick.normal_force_n,
                    tyre_deflection_m: tick.tyre_deflection_m,
                    tyre_pressure_kpa: tyre.map_or(0.0, |tyre| tyre.pressure_kpa),
                    tyre_stiffness_n_per_m: tyre.map_or(0.0, |tyre| tyre.stiffness_n_per_m),
                    rim_strikes: tick.rim_strikes,
                    on_rim: tick.on_rim,
                    skid: tick.skid,
                    drive_torque_nm: tick.drive_torque_nm,
                    brake_torque_nm: tick.brake_torque_nm,
                    sinkage_m: tick.sinkage_m,
                    rut_depth_m: tick.rut_depth_m,
                    compaction_n: tick.compaction_n,
                    ground_pressure_pa: tick.ground_pressure_pa,
                    soil_friction: tick.soil_friction,
                    aligning_torque_nm: tick.aligning_torque_nm,
                }
            })
            .collect();
        // The drivetrain: the engine, the clutch and the gear as the last step left them,
        // with every differential's lock; nothing read before the first step but the state.
        let drivetrain = vehicle.state.drivetrain.as_ref().map(|kept| {
            let fresh = vehicle.drivetrain.as_ref();
            let state = vehicle.model.drivetrain.as_ref();
            let gear = kept.gear;
            let forward = state.map_or(0, |model| model.forward_gears());
            DrivetrainStateRead {
                engine_rpm: fresh.map_or(kept.engine_rad_s, |read| read.engine_rad_s) * 60.0
                    / core::f64::consts::TAU,
                engine_torque_nm: fresh.map_or(0.0, |read| read.engine_torque_nm),
                clutch_torque_nm: fresh.map_or(0.0, |read| read.clutch_torque_nm),
                clutch: fresh.map_or(0.0, |read| read.engagement),
                clutch_slipping: fresh.is_some_and(|read| read.slipping),
                gear,
                gears: u8::try_from(forward).unwrap_or(u8::MAX),
                automatic: state.is_some_and(|model| model.is_automatic()),
                shifting: (kept.shift_left > 0).then_some((kept.shift_to, kept.shift_left)),
                locked: state.map_or_else(Vec::new, |model| model.locked_now(kept)),
            }
        });
        let state = VehicleState {
            id,
            speed_mps: speed,
            yaw_rate_dps: rad_to_deg(velocity.angular[1]),
            sleeping: chassis.is_sleeping(),
            substeps: vehicle.model.substeps,
            casts: u32::try_from(vehicle.ticks.len()).unwrap_or(u32::MAX),
            problem: vehicle.problem.clone(),
            // The angle of the steering wheels: the first steering wheel's (they all take
            // the same), else 0.
            steer_deg: vehicle
                .spec
                .wheels
                .iter()
                .position(|wheel| wheel.steer)
                .and_then(|index| vehicle.steer.get(index).copied())
                .map_or(0.0, rad_to_deg),
            wheels,
            bands: vehicle
                .model
                .bands
                .iter()
                .map(|band| band.read(&vehicle.ticks))
                .collect(),
            drivetrain,
            mounts: Vec::new(),
            load_n: vehicle.resting.force,
        };
        let finite = state.speed_mps.is_finite()
            && state.yaw_rate_dps.is_finite()
            && state.drivetrain.as_ref().is_none_or(|drivetrain| {
                [
                    drivetrain.engine_rpm,
                    drivetrain.engine_torque_nm,
                    drivetrain.clutch_torque_nm,
                    drivetrain.clutch,
                ]
                .into_iter()
                .all(|v| v.is_finite())
            })
            && state.wheels.iter().all(|wheel| {
                [
                    wheel.suspension_m,
                    wheel.steer_deg,
                    wheel.force_n,
                    wheel.spring_force_n,
                    wheel.stop_force_n,
                    wheel.bar_force_n,
                    wheel.damper_force_n,
                    wheel.slip_mps,
                    wheel.spin_deg,
                    wheel.forward_impulse_ns,
                    wheel.side_impulse_ns,
                    wheel.spin_rad_s,
                    wheel.slip_ratio,
                    wheel.slip_angle,
                    wheel.longitudinal_force_n,
                    wheel.lateral_force_n,
                    wheel.compression_m,
                    wheel.rate_mps,
                    wheel.ground_force_n,
                    wheel.tyre_deflection_m,
                    wheel.tyre_pressure_kpa,
                    wheel.tyre_stiffness_n_per_m,
                    wheel.skid,
                    wheel.drive_torque_nm,
                    wheel.brake_torque_nm,
                    wheel.sinkage_m,
                    wheel.rut_depth_m,
                    wheel.compaction_n,
                    wheel.ground_pressure_pa,
                    wheel.aligning_torque_nm,
                ]
                .into_iter()
                .chain(wheel.point)
                .chain(wheel.normal)
                .chain(wheel.soil_friction)
                .all(|v| v.is_finite())
            });
        if finite {
            Ok(state)
        } else {
            Err(SimError::BadInput(format!(
                "the vehicle of entity {id} is not at finite places; nothing can be read from it"
            )))
        }
    }

    /// The entity a collider of the physics world belongs to: a body's, a character's
    /// capsule's; `None` for the terrain, for a ground that is nobody's collider, and for a
    /// collider that is not there.
    fn entity_of_collider(&self, collider: ColliderHandle) -> Option<EntityId> {
        let parent = self
            .world
            .colliders
            .get(collider)
            .and_then(Collider::parent)?;
        self.world.bodies.get(parent).and_then(owner).or_else(|| {
            self.characters
                .iter()
                .find(|(_, capsule)| capsule.body == parent)
                .map(|(id, _)| *id)
        })
    }

    /// Checks everything about a new body, then inserts `collider` at `at` on a body for
    /// `id` at `pose`: a fixed one, or with `dynamic` a dynamic one of that mass, starting
    /// with that velocity. Nothing is inserted until everything checked out.
    #[allow(clippy::too_many_arguments)]
    fn add_shape(
        &mut self,
        id: EntityId,
        pose: Pose,
        shape: Shape,
        at: [f64; 3],
        dynamic: Option<(f64, Velocity)>,
        heavy: bool,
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
        // What the entity's own collider is in the library: one, or one per convex part of a
        // decomposed model ([`Shape::colliders`]), each at `at` in the body's frame.
        let mut own: Vec<ColliderBuilder> = shape
            .colliders(at)
            .into_iter()
            .map(|collider| {
                collider
                    .friction(material.friction)
                    .restitution(material.restitution)
            })
            .collect();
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
                // Every part of a decomposed model at the same density: each weighs what its
                // volume deserves, and together the body weighs `mass_kg`.
                own = own
                    .into_iter()
                    .map(|collider| {
                        collider
                            .density(density)
                            .collision_groups(everywhere.interaction(heavy))
                    })
                    .collect();
                dynamic_body(pose, velocity)
            }
        };
        let mut own = own.into_iter();
        let Some(first) = own.next() else {
            return Err(SimError::BadInput(format!(
                "entity {id} has a shape without a collider; a body needs one"
            )));
        };
        let (handle, _) = self.world.insert(owned(body, id), first);
        for collider in own {
            self.world.insert_collider(collider, Some(handle));
        }
        self.bodies.insert(id, handle);
        if dynamic.is_some() {
            self.dynamic.insert(id);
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

/// A character's capsule as the physics and the queries hold it: where its middle is, the way
/// from there to the centre of its upper end (the lower end is as far the other way), and its
/// radius. Always finite, its radius above 0.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharacterCapsule {
    centre: [f64; 3],
    half: [f64; 3],
    radius: f64,
}

impl CharacterCapsule {
    /// The capsule of the character `entity` as `posture` has its body: upright over its feet,
    /// as tall as the posture makes it (the radius shrinks when that is too low to hold it);
    /// and of a character that is down its body where it lies on its side
    /// ([`Posture::body_capsule`]); of one in a seat the seated capsule
    /// ([`CharacterCapsule::in_place`]). `None` for a place that is not finite, or no capsule.
    pub fn of(
        entity: &Entity,
        character: &Character,
        posture: &Posture,
    ) -> Option<CharacterCapsule> {
        Self::in_place(
            entity,
            character,
            posture,
            BodyPlace::on_foot(entity.is_down()),
        )
    }

    /// The capsule the queries and a round meet of a character: [`CharacterCapsule::of`] for a
    /// body that stands or is down, and of one prone by will its capsule where it lies along
    /// its facing ([`crate::Posture::body_capsule`], 2026-12-28): what was the upright capsule
    /// at its feet before. In a seat ([`BodyPlace::Seated`]), the seated capsule, up or down
    /// (2026-12-28: until then a body in a seat was met as one standing on it, and one down in
    /// a seat as one lying on its side from the seat, through the wall of the car). `None`
    /// where `of` is.
    pub fn met(
        entity: &gamecraft_world::Entity,
        character: &Character,
        posture: &Posture,
        place: BodyPlace,
    ) -> Option<CharacterCapsule> {
        match place {
            BodyPlace::Seated(seat) => Self::of_ends(seat.capsule(character)),
            BodyPlace::OnFoot { down: false } if posture.reach(character) > 0.0 => Self::of_ends(
                posture.body_capsule(entity.position, entity.rotation_y_deg, character, place),
            ),
            BodyPlace::OnFoot { .. } => Self::in_place(entity, character, posture, place),
        }
    }

    /// The capsule of the character `entity` where `place` has its body: [`CharacterCapsule::met`]
    /// with a body on foot that is not prone by will (the physics' own: a seated character
    /// gets no collider, [`Sim::place_character_colliders`]).
    pub fn in_place(
        entity: &Entity,
        character: &Character,
        posture: &Posture,
        place: BodyPlace,
    ) -> Option<CharacterCapsule> {
        match place {
            BodyPlace::Seated(seat) => Self::of_ends(seat.capsule(character)),
            BodyPlace::OnFoot { down: true } => Self::of_ends(posture.body_capsule(
                entity.position,
                entity.rotation_y_deg,
                character,
                place,
            )),
            BodyPlace::OnFoot { down: false } => CharacterCapsule::standing(
                entity.position,
                character.radius_m,
                posture.collider_height(character),
            ),
        }
    }

    /// The capsule between the centres `a` and `b` of its end spheres, `radius` wide.
    fn of_ends((a, b, radius): ([f64; 3], [f64; 3], f64)) -> Option<CharacterCapsule> {
        let middle = |i: usize| Some(0.5 * (a.get(i)? + b.get(i)?));
        let way = |i: usize| Some(0.5 * (b.get(i)? - a.get(i)?));
        CharacterCapsule {
            centre: [middle(0)?, middle(1)?, middle(2)?],
            half: [way(0)?, way(1)?, way(2)?],
            radius,
        }
        .sound()
    }

    /// The capsule that stands with its feet at `feet`, `radius` wide and `height` tall.
    pub fn standing(feet: [f64; 3], radius: f64, height: f64) -> Option<CharacterCapsule> {
        let radius = radius.min(height * 0.5);
        let [x, y, z] = feet;
        CharacterCapsule {
            centre: [x, y + height * 0.5, z],
            half: [0.0, height * 0.5 - radius, 0.0],
            radius,
        }
        .sound()
    }

    /// This capsule when it is one: finite, its radius above 0.
    fn sound(self) -> Option<CharacterCapsule> {
        let finite = self.centre.iter().chain(&self.half).all(|v| v.is_finite());
        (finite && self.radius.is_finite() && self.radius > 0.0).then_some(self)
    }

    /// The library's shape and the place it is at.
    fn placed(&self) -> (SharedShape, LibraryPose) {
        (
            segment_capsule(self.half, self.radius),
            LibraryPose::from_translation(vector(self.centre)),
        )
    }
}

/// The capsule about the origin whose segment ends at `half` and as far the other way.
fn segment_capsule(half: [f64; 3], radius: f64) -> SharedShape {
    let half = vector(half);
    SharedShape::capsule(-half, half, radius)
}

/// Where a ray meets the `capsule` of a character within `max_m` metres; `None` for a miss or bad input. The
/// character's layers are `groups`' concern: the simulation asks only for a character its
/// layers let a query meet.
pub fn ray_character(
    capsule: &CharacterCapsule,
    origin: [f64; 3],
    direction: [f64; 3],
    max_m: f64,
) -> Option<Strike> {
    let (shape, pose) = capsule.placed();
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
        mounted: None,
    })
}

/// [`Physics::sweep_against`] for the `character`'s capsule.
pub fn sweep_character(
    character: &CharacterCapsule,
    probe: &Probe,
    pose: Pose,
    to: [f64; 3],
) -> Result<Option<Strike>, SimError> {
    let (capsule, at) = character.placed();
    let (from, travel) = sweep_of(probe, pose, to)?;
    sweep_shape(probe, &from, travel, &*capsule, &at)
}

/// [`Physics::overlaps`] for the `character`'s capsule.
pub fn overlaps_character(
    character: &CharacterCapsule,
    probe: &Probe,
    pose: Pose,
) -> Result<bool, SimError> {
    probe.check()?;
    let pose = check_probe_pose(pose)?;
    let (capsule, at) = character.placed();
    overlapping(&library_pose(pose), &*probe.shape(), &at, &*capsule)
}

/// Whether two shapes overlap: further into each other than merely touching. Asked of the
/// library's contact test, which knows every pair a query meets here (the terrain's
/// triangles included); its plain intersection test does not know the terrain. A triangle
/// mesh is walked by its own tree instead, triangle by triangle, and the walk stops at the
/// first that overlaps ([`mesh_overlaps`]): the library's test walks every triangle in the
/// probe's bounds to find the deepest contact, where a yes or a no is all that is asked
/// here, and beside a mesh of 65,000 triangles that was a test of a millisecond and a half.
fn overlapping(
    first: &LibraryPose,
    shape: &dyn LibraryShape,
    second: &LibraryPose,
    other: &dyn LibraryShape,
) -> Result<bool, SimError> {
    if let Some(mesh) = other.as_shape::<LibraryTriMesh>() {
        let pos12 = first.inv_mul(second);
        return Ok(mesh_overlaps(&pos12.inverse(), mesh, shape));
    }
    if let Some(mesh) = shape.as_shape::<LibraryTriMesh>() {
        return Ok(mesh_overlaps(&first.inv_mul(second), mesh, other));
    }
    // No prediction: what is at a distance is not overlapping.
    contact(first, shape, second, other, 0.0)
        .map(|contact| contact.is_some_and(|contact| contact.dist < 0.0))
        .map_err(|_| unsupported_cast())
}

/// Whether the `probe` at `pose12`, its pose in the frame of the `mesh`, overlaps any of the
/// mesh's triangles: further into it than merely touching. The mesh's tree is walked as the
/// library walks it for a contact with a composite shape (its
/// `contact_composite_shape_shape`): every node whose bounds meet the probe's, and so every
/// triangle whose bounds do, in the tree's order; each is asked of the library's contact test
/// with the pose the library gives it, so the answer is the one the library gives when it
/// walks them all for the deepest contact, to the bit. A yes or a no is all that is asked
/// here, so the walk stops at the first triangle that overlaps, and a triangle the probe
/// cannot reach, by its bounds or by its plane, is not asked of the library at all
/// ([`Skip`]). What was looked at is counted ([`mesh_triangles_looked`]).
fn mesh_overlaps(pose12: &LibraryPose, mesh: &LibraryTriMesh, probe: &dyn LibraryShape) -> bool {
    // The query as the library makes it: the probe's bounds, met inclusively.
    let bounds = probe.compute_aabb(pose12).loosened(0.0);
    let query = BvhNode::leaf(bounds, 0);
    let skip = Skip {
        probe,
        pose: pose12,
    };
    let every = every_triangle();
    let mut met = false;
    mesh.bvh().traverse(|node| {
        if !node.intersects(&query) {
            return TraversalAction::Prune;
        }
        MESH_NODES.with(|nodes| nodes.set(nodes.get().saturating_add(1)));
        if !node.is_leaf() {
            return TraversalAction::Continue;
        }
        let Some(n) = node.leaf_data() else {
            return TraversalAction::Prune;
        };
        MESH_TRIANGLES.with(|seen| seen.set(seen.get().saturating_add(1)));
        if !every && skip.by_bounds(&node.aabb()) {
            return TraversalAction::Continue;
        }
        let triangle = mesh.triangle(n);
        if !every && skip.whole(&triangle) {
            return TraversalAction::Continue;
        }
        MESH_ASKS.with(|asks| asks.set(asks.get().saturating_add(1)));
        let overlaps = matches!(
            DefaultQueryDispatcher.contact(pose12, &triangle, probe, 0.0),
            Ok(Some(c)) if c.dist < 0.0
        );
        met |= overlaps;
        if overlaps && !every {
            TraversalAction::EarlyExit
        } else {
            TraversalAction::Continue
        }
    });
    met
}

/// A gap wider than this, metres, between a probe and a triangle's bounds or its plane is
/// one no rounding of either test closes: the triangle cannot overlap the probe, and the
/// library's contact test cannot call it overlapping either.
const SKIP_CLEAR_M: f64 = 1.0e-7;

/// What a shape test of a triangle mesh need not ask the library: the probe as a box, a ball
/// or a capsule at its pose in the mesh's frame, and how far it reaches from its middle along
/// a direction. A triangle is left out only when the probe lies wholly clear of it by more
/// than [`SKIP_CLEAR_M`], so none the library calls overlapping is ever left out, and the
/// answer stays the library's.
struct Skip<'a> {
    probe: &'a dyn LibraryShape,
    pose: &'a LibraryPose,
}

impl Skip<'_> {
    /// The probe's three axes in the mesh's frame, from its turn.
    fn axes(&self) -> [Vector; 3] {
        [Vector::X, Vector::Y, Vector::Z].map(|axis| self.pose.rotation * axis)
    }

    /// How far the probe reaches from its middle along `way`; `None` for a shape that is none
    /// of a box, a ball and a capsule, for which nothing is left out.
    fn reach(&self, way: Vector) -> Option<f64> {
        if let Some(cuboid) = self.probe.as_cuboid() {
            let half = cuboid.half_extents;
            let [x, y, z] = self.axes();
            return Some(
                half.x * x.dot(way).abs() + half.y * y.dot(way).abs() + half.z * z.dot(way).abs(),
            );
        }
        let (along, radius) = match (self.probe.as_ball(), self.probe.as_capsule()) {
            (Some(ball), _) => (0.0, ball.radius),
            (None, Some(capsule)) => {
                let [_, y, _] = self.axes();
                (capsule.half_height() * y.dot(way).abs(), capsule.radius)
            }
            (None, None) => return None,
        };
        Some(along + radius * way.length())
    }

    /// Whether the bounds `of` of a triangle, in the mesh's frame, lie wholly clear of the
    /// probe: a box by its three axes, a ball by the nearest point of the bounds to its
    /// middle; never for another shape.
    fn by_bounds(&self, of: &Aabb) -> bool {
        let middle = (of.mins + of.maxs) * 0.5;
        let extent = (of.maxs - of.mins) * 0.5;
        let apart = middle - self.pose.translation;
        if let Some(cuboid) = self.probe.as_cuboid() {
            let half = cuboid.half_extents;
            let [ax, ay, az] = self.axes();
            // Clear along an axis when the gap between the box and the bounds is wider than
            // the margin there.
            let clear = |half: f64, axis: Vector| {
                apart.dot(axis).abs() > half + extent.dot(axis.abs()) + SKIP_CLEAR_M
            };
            return clear(half.x, ax) || clear(half.y, ay) || clear(half.z, az);
        }
        if let Some(ball) = self.probe.as_ball() {
            let t = self.pose.translation;
            let nearest = Vector::new(
                t.x.clamp(of.mins.x, of.maxs.x),
                t.y.clamp(of.mins.y, of.maxs.y),
                t.z.clamp(of.mins.z, of.maxs.z),
            );
            return (nearest - t).length() > ball.radius + SKIP_CLEAR_M;
        }
        false
    }

    /// Whether the `triangle` lies wholly clear of the probe: a box by every axis of the two
    /// ([`box_clear_of_triangle`]), a ball or a capsule by its plane.
    fn whole(&self, triangle: &Triangle) -> bool {
        if let Some(cuboid) = self.probe.as_cuboid() {
            return box_clear_of_triangle(self.pose, &cuboid.half_extents, triangle);
        }
        self.by_plane(triangle)
    }

    /// Whether the `triangle` lies wholly clear of the probe: its plane does not cut it.
    fn by_plane(&self, triangle: &Triangle) -> bool {
        let normal = (triangle.b - triangle.a).cross(triangle.c - triangle.a);
        let Some(reach) = self.reach(normal) else {
            return false;
        };
        let off = (self.pose.translation - triangle.a).dot(normal);
        off.abs() > reach + SKIP_CLEAR_M * normal.length()
    }
}

/// Whether the box of half extents `half` at `pose` lies wholly clear of the `triangle`, by
/// more than [`SKIP_CLEAR_M`] on some axis of the two: the box's three, the triangle's own
/// normal, and the nine between its edges and the box's axes. The separating axis test of a
/// box against a triangle, exact: a triangle that overlaps the box has no such axis, and
/// none the library calls overlapping is ever called clear here.
fn box_clear_of_triangle(pose: &LibraryPose, half: &Vector, triangle: &Triangle) -> bool {
    // The triangle in the box's frame.
    let local = |p: &Vector| pose.inverse_transform_vector(*p - pose.translation);
    let (a, b, c) = (local(&triangle.a), local(&triangle.b), local(&triangle.c));
    let edges = [b - a, c - b, a - c];
    // Clear along an axis when the triangle's reach on it lies beyond the box's, past the
    // margin; `scale` is the axis's length, the projections' and the margin's.
    let clear = |reach: f64, low: f64, high: f64, scale: f64| {
        let margin = SKIP_CLEAR_M * scale;
        low > reach + margin || high < -reach - margin
    };
    // The box's axes.
    for (h, axis) in [
        (half.x, Vector::X),
        (half.y, Vector::Y),
        (half.z, Vector::Z),
    ] {
        let (p, q, r) = (a.dot(axis), b.dot(axis), c.dot(axis));
        if clear(h, p.min(q).min(r), p.max(q).max(r), 1.0) {
            return true;
        }
    }
    // The triangle's plane: its normal through `a`, and how far the box reaches along it.
    let normal = edges[0].cross(edges[1]);
    let reach = half.x * normal.x.abs() + half.y * normal.y.abs() + half.z * normal.z.abs();
    if clear(reach, normal.dot(a), normal.dot(a), normal.length()) {
        return true;
    }
    // Its edges against the box's axes.
    for edge in edges {
        for axis in [Vector::X, Vector::Y, Vector::Z] {
            let between = axis.cross(edge);
            let reach =
                half.x * between.x.abs() + half.y * between.y.abs() + half.z * between.z.abs();
            let (p, q, r) = (between.dot(a), between.dot(b), between.dot(c));
            if clear(reach, p.min(q).min(r), p.max(q).max(r), between.length()) {
                return true;
            }
        }
    }
    false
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
            mounted: None,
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
        mounted: None,
    }))
}

/// The terrain's collider as [`Physics::set_terrain`] builds it: its shape, the centre of
/// where it stands, and how many samples it was built from (AGENTS.md rule 18).
fn terrain_of(field: &HeightField) -> Result<(SharedShape, Vector, u64), SimError> {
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
    let samples = u64::try_from(rows.saturating_mul(cols)).unwrap_or(u64::MAX);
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
    Ok((SharedShape::new(shape), centre, samples))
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

/// `e`, saying it is about hull `n` of the entity.
fn at_hull(n: usize, e: SimError) -> SimError {
    match e {
        SimError::BadInput(why) => SimError::BadInput(format!("collider hull {n}: {why}")),
        other => other,
    }
}

/// `e`, saying it is about box `n` of the entity.
fn at_box(n: usize, e: SimError) -> SimError {
    match e {
        SimError::BadInput(why) => SimError::BadInput(format!("collider box {n}: {why}")),
        other => other,
    }
}

/// A joint as the simulation hands it over, checked: its anchors finite and within the
/// world, its axes unit vectors, its limits finite with the second above the first, its
/// motor's speed finite and its torque above 0. The document checked the same; the fence
/// trusts nothing it is handed.
fn check_joint(id: EntityId, spec: &JointSpec) -> Result<(), SimError> {
    within(
        id,
        "joint anchor",
        "m",
        spec.anchor,
        MAX_COORDINATE_M,
        "give a smaller offset",
    )?;
    if let Some(at) = spec.other_anchor {
        within(
            id,
            "joint other anchor",
            "m",
            at,
            MAX_COORDINATE_M,
            "give a smaller offset",
        )?;
    }
    let axis = |field: &str, axis: [f64; 3]| -> Result<(), SimError> {
        finite(id, field, "a unit vector", axis)?;
        let length = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
        if (length - 1.0).abs() > JOINT_AXIS_UNIT_ERROR {
            return Err(SimError::BadInput(format!(
                "the {field} of entity {id} is not a unit vector (its length is {length}); give \
                 [x, y, z] of length 1"
            )));
        }
        Ok(())
    };
    let pair = |field: &str, pair: [f64; 2]| -> Result<(), SimError> {
        finite(id, field, "two numbers, the least then the most", pair)?;
        let [least, most] = pair;
        if least >= most {
            return Err(SimError::BadInput(format!(
                "the {field} of entity {id}'s joint are [{least}, {most}], and the second must \
                 be above the first"
            )));
        }
        Ok(())
    };
    match spec.link {
        Link::Fixed => {}
        Link::Revolute {
            axis: of_axis,
            limits,
            motor,
            actuator,
        } => {
            axis("joint axis", of_axis)?;
            if let Some(limits) = limits {
                pair("limits", limits)?;
            }
            if let Some(drive) = motor {
                finite(
                    id,
                    "motor target speed",
                    "radians per second",
                    [drive.target_radps, 0.0, 0.0],
                )?;
                finite(
                    id,
                    "motor max torque",
                    "newton-metres above 0",
                    [drive.max_torque_nm, 0.0, 0.0],
                )?;
                if drive.max_torque_nm <= 0.0 {
                    return Err(SimError::BadInput(format!(
                        "the motor max torque of entity {id}'s joint is {}; give a number \
                         above 0, in newton-metres",
                        drive.max_torque_nm
                    )));
                }
            }
            if let Some(actuator) = actuator {
                check_actuator(id, actuator)?;
            }
        }
        Link::Prismatic {
            axis: of_axis,
            limits,
            actuator,
        } => {
            axis("joint axis", of_axis)?;
            if let Some(limits) = limits {
                pair("limits", limits)?;
            }
            if let Some(actuator) = actuator {
                check_actuator(id, actuator)?;
            }
        }
        Link::Spherical {
            axis: of_axis,
            cone,
        } => {
            axis("joint axis", of_axis)?;
            if let Some(cone) = cone {
                finite(
                    id,
                    "joint cone",
                    "radians, at least 0 and under a half turn",
                    [cone, 0.0, 0.0],
                )?;
            }
        }
        Link::Distance { limits } => pair("limits", limits)?,
    }
    Ok(())
}

/// The pose of `pose` when a body may start there: every number finite, the position within
/// the world's coordinate limit, the rotation a unit quaternion.
pub(crate) fn check_pose(id: EntityId, pose: Pose) -> Result<Pose, SimError> {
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

/// A vehicle as the simulation hands it over, checked: at least one wheel and at most
/// [`VEHICLE_WHEELS_MAX`]; each wheel's place finite and within the world, its radius and
/// its rest length within their ranges, its stiffness and its grip above 0, its damping
/// from 0; the lock within a quarter turn, the forces from 0, the rolling resistance a
/// share. The document checked the same; the fence trusts nothing it is handed.
fn check_vehicle(id: EntityId, spec: &VehicleSpec) -> Result<(), SimError> {
    if spec.wheels.is_empty() {
        return Err(SimError::BadInput(format!(
            "the vehicle of entity {id} has no wheels; a vehicle needs at least one"
        )));
    }
    if spec.wheels.len() > VEHICLE_WHEELS_MAX {
        return Err(SimError::BadInput(format!(
            "the vehicle of entity {id} has {} wheels, and the most is {VEHICLE_WHEELS_MAX}",
            spec.wheels.len()
        )));
    }
    for (n, wheel) in spec.wheels.iter().enumerate() {
        within(
            id,
            &format!("position of wheel {n} of the vehicle of"),
            "m",
            wheel.position,
            MAX_COORDINATE_M,
            "give a smaller offset",
        )?;
        check_between(
            id,
            &format!("radius of wheel {n} of the vehicle of"),
            wheel.radius,
            WHEEL_RADIUS_MIN_M,
            WHEEL_RADIUS_MAX_M,
            "metres",
        )?;
        check_between(
            id,
            &format!("suspension of wheel {n} of the vehicle of"),
            wheel.rest_length,
            WHEEL_SUSPENSION_MIN_M,
            WHEEL_SUSPENSION_MAX_M,
            "metres",
        )?;
        check_between(
            id,
            &format!("stiffness of wheel {n} of the vehicle of"),
            wheel.stiffness,
            0.0,
            WHEEL_STIFFNESS_MAX,
            "newtons per kilogram per metre",
        )?;
        check_between(
            id,
            &format!("damping of wheel {n} of the vehicle of"),
            wheel.damping,
            0.0,
            WHEEL_DAMPING_MAX,
            "newtons per kilogram per metre per second",
        )?;
        check_between(
            id,
            &format!("friction slip of wheel {n} of the vehicle of"),
            wheel.friction_slip,
            0.0,
            WHEEL_FRICTION_SLIP_MAX,
            "a share",
        )?;
    }
    check_between(
        id,
        "max steer of the vehicle of",
        spec.max_steer,
        0.0,
        deg_to_rad(VEHICLE_MAX_STEER_LIMIT_DEG),
        "radians",
    )?;
    check_between(
        id,
        "engine force of the vehicle of",
        spec.engine_force_n,
        0.0,
        VEHICLE_FORCE_MAX_N,
        "newtons",
    )?;
    check_between(
        id,
        "brake force of the vehicle of",
        spec.brake_force_n,
        0.0,
        VEHICLE_FORCE_MAX_N,
        "newtons",
    )?;
    check_between(
        id,
        "rolling resistance of the vehicle of",
        spec.rolling_resistance,
        0.0,
        1.0,
        "a share of the weight",
    )?;
    check_between(
        id,
        "drag of the vehicle of",
        spec.drag,
        0.0,
        VEHICLE_DRAG_MAX,
        "newtons per (m/s)^2",
    )?;
    if let Some(brakes) = &spec.brakes {
        check_brakes(id, brakes, &spec.wheels)?;
    }
    Ok(())
}

/// The brakes of a vehicle as the simulation hands them over, checked again whatever the
/// document says: a torque, a bias and wheels that are there.
fn check_brakes(
    id: EntityId,
    brakes: &gamecraft_world::Brakes,
    wheels: &[WheelSpec],
) -> Result<(), SimError> {
    let steers: Vec<bool> = wheels.iter().map(|wheel| wheel.steer).collect();
    let wheels = wheels.len();
    use gamecraft_world::limits::{
        BRAKE_BIAS_MAX, BRAKE_BIAS_MIN, BRAKE_TORQUE_MAX_NM, BRAKE_TORQUE_MIN_NM,
    };
    check_between(
        id,
        "brake torque of the vehicle of",
        brakes.torque_nm_or_default(),
        BRAKE_TORQUE_MIN_NM,
        BRAKE_TORQUE_MAX_NM,
        "newton-metres",
    )?;
    check_between(
        id,
        "brake bias of the vehicle of",
        brakes.bias_or_default(),
        BRAKE_BIAS_MIN,
        BRAKE_BIAS_MAX,
        "a share",
    )?;
    check_between(
        id,
        "handbrake torque of the vehicle of",
        brakes.handbrake_torque_nm_or_default(),
        0.0,
        BRAKE_TORQUE_MAX_NM,
        "newton-metres",
    )?;
    let front = brakes.front_over(&steers);
    let front = front.len();
    if front >= wheels {
        return Err(SimError::BadInput(format!(
            "the vehicle of entity {id} names {front} front wheels in its brakes and has \
             {wheels} wheels"
        )));
    }
    if front == 0 && (brakes.bias_or_default() - 0.5).abs() > 1.0e-9 {
        return Err(SimError::BadInput(format!(
            "the brakes of the vehicle of entity {id} split their torque {} to the front and \
             have no front wheels to go by: give front_wheels or steer the front wheels, or \
             give a bias of 0.5",
            brakes.bias_or_default()
        )));
    }
    for (named, wheels_at) in [
        ("front", brakes.front_wheels.as_slice()),
        ("handbrake", brakes.handbrake_wheels.as_slice()),
    ] {
        for (n, &wheel) in wheels_at.iter().enumerate() {
            if wheel >= wheels {
                return Err(SimError::BadInput(format!(
                    "the {named} wheels of the brakes of the vehicle of entity {id} name wheel \
                     {n} at place {wheel}, and the vehicle has {wheels} wheels"
                )));
            }
            if wheels_at.iter().take(n).any(|other| *other == wheel) {
                return Err(SimError::BadInput(format!(
                    "the {named} wheels of the brakes of the vehicle of entity {id} name \
                         wheel {wheel} twice"
                )));
            }
        }
    }
    Ok(())
}

/// One number of a vehicle (`field`, which ends in "of entity {id}" when the sentence is
/// made): a finite number within `low..=high`; `unit` names what it is in.
fn check_between(
    id: EntityId,
    field: &str,
    value: f64,
    low: f64,
    high: f64,
    unit: &str,
) -> Result<f64, SimError> {
    if !value.is_finite() {
        return Err(not_finite(
            id,
            field,
            value,
            &format!("a number from {low} to {high} {unit}"),
        ));
    }
    if value < low || value > high {
        return Err(SimError::BadInput(format!(
            "the {field} entity {id} is {value} {unit}, and it must be from {low} to {high}"
        )));
    }
    Ok(value)
}

/// A vehicle's input as the simulation stores it, checked: each share finite and within its
/// range (the simulation refuses the rest before anything changes).
pub(crate) fn check_vehicle_input(
    id: EntityId,
    input: VehicleInput,
) -> Result<VehicleInput, SimError> {
    for (field, value, low, high, range) in [
        (
            "throttle",
            input.throttle,
            -1.0,
            1.0,
            "-1 (reverse) to 1 (forward)",
        ),
        ("steer", input.steer, -1.0, 1.0, "-1 (right) to 1 (left)"),
        ("brake", input.brake, 0.0, 1.0, "0 to 1"),
        ("handbrake", input.handbrake, 0.0, 1.0, "0 to 1"),
        ("clutch", input.clutch, 0.0, 1.0, "0 to 1"),
    ] {
        if !(value.is_finite() && value >= low && value <= high) {
            return Err(SimError::BadInput(format!(
                "`{field}` of the input for entity {id} is {value}; it must be a finite number \
                 from {range}"
            )));
        }
    }
    Ok(input)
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

/// `a` times `s`, component by component.
fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

/// `a + b`, component by component.
fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// `a - b`, component by component.
fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// `a . b`.
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The length of `a`: not finite when a part of it is not.
fn length(a: [f64; 3]) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

/// `a` of length 1; `None` when it has no length (or none that is finite).
fn unit(a: [f64; 3]) -> Option<[f64; 3]> {
    let length = length(a);
    if length.is_finite() && length > 0.0 {
        Some(scale(a, 1.0 / length))
    } else {
        None
    }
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

/// `body` as the body of entity `id`: the entity is written on it (the library keeps a
/// number of the user's on every body and reads it nowhere), so that what a contact or a
/// cast found is known by its entity without a search of every body ([`owner`]).
fn owned(mut body: RigidBody, id: EntityId) -> RigidBody {
    body.user_data = u128::from(id.0).saturating_add(1);
    body
}

/// The entity `body` is the body of ([`owned`]): `None` for a body that is no entity's (a
/// character's capsule, the anchor of the joints).
fn owner(body: &RigidBody) -> Option<EntityId> {
    let id = body.user_data.checked_sub(1)?;
    u64::try_from(id).ok().map(EntityId)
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

/// The wheels of a vehicle's model as the run has them: a flat one (its zone at no health,
/// or its tyre without air) stands lower, at the share of its radius the rule gives, and a
/// tyre that lost air is a softer spring: its stiffness and its rim's stop follow its
/// pressure, of the tyre's own radius, as the wheel was resolved.
fn wear_wheels(
    model: &mut VehicleModel,
    spec: &VehicleSpec,
    flats: &[bool],
    pressures: &[Option<f64>],
) {
    for (index, wheel) in model.wheels.iter_mut().enumerate() {
        let Some(wheel_spec) = spec.wheels.get(index) else {
            continue;
        };
        wheel.radius_m = if flats.get(index) == Some(&true) {
            wheel_spec.radius * FLAT_RADIUS_SHARE
        } else {
            wheel_spec.radius
        };
        let Some(tyre) = wheel.tyre.as_mut() else {
            continue;
        };
        let Some(pressure) = pressures.get(index).copied().flatten() else {
            continue;
        };
        if tyre.pressure_kpa == pressure {
            continue;
        }
        tyre.stiffness_n_per_m = TyreModel::stiffness_n_per_m(
            pressure,
            tyre.width_m,
            tyre.sidewall_m,
            wheel_spec.radius,
        );
        tyre.rim_n_per_m = STOP_RATIO * tyre.stiffness_n_per_m;
        tyre.pressure_kpa = pressure;
    }
}

impl ZoneHealth for Physics {
    fn hurt_zone(&mut self, vehicle: EntityId, zone: usize, damage: f64) -> Option<(f64, f64)> {
        let hurt = self.damage.get_mut(&vehicle)?.hurt(zone, damage);
        // A tank that leaks and a tyre that loses its air are the step's to count: a vehicle
        // that sleeps is woken by what hurts it.
        self.wake_vehicle(vehicle);
        hurt
    }

    fn zone_disabled(&self, vehicle: EntityId, zone: usize) -> bool {
        self.damage
            .get(&vehicle)
            .is_some_and(|damage| damage.disabled(zone))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DT, GRAVITY_MPS2, SimError};
    use gamecraft_math::{StateHasher, deg_to_rad};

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
                cuboid.clone(),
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
            cuboid.clone(),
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
                cuboid.clone(),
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

    // ---- Joints -------------------------------------------------------------

    /// A door in the joint tests: 1 m wide, 2 m high, 4 cm thick, 20 kg, its base (the body's
    /// pose) at its centre. Hinged to the world about Y at its left edge, `x = -0.5`, which
    /// stands at `[0, 0, 0]` in the world; `spin_radps` about the hinge is its start: the door
    /// swings about the edge, so its centre moves with it (a body spun about its own centre
    /// while it is pinned at its edge loses most of its spin in the first step, as a real pin
    /// takes it).
    const DOOR: EntityId = EntityId(7);
    /// A door frame in the joint tests: a fixed body the door can be hinged to.
    const FRAME: EntityId = EntityId(8);

    fn door(
        physics: &mut Physics,
        other: Option<EntityId>,
        limits_deg: Option<[f64; 2]>,
        spin_radps: f64,
    ) {
        physics
            .add_dynamic_cuboid(
                DOOR,
                upright([0.5, 1.0, 0.0]),
                [0.5, 1.0, 0.02],
                20.0,
                Velocity {
                    linear: [0.0, 0.0, -0.5 * spin_radps],
                    angular: [0.0, spin_radps, 0.0],
                },
                material(),
            )
            .expect("the door");
        physics
            .set_joint(
                DOOR,
                other,
                JointSpec {
                    link: Link::Revolute {
                        axis: [0.0, 1.0, 0.0],
                        limits: limits_deg
                            .map(|[least, most]| [deg_to_rad(least), deg_to_rad(most)]),
                        motor: None,
                        actuator: None,
                    },
                    anchor: [-0.5, -1.0, 0.0],
                    other_anchor: Some([0.0, 0.0, 0.0]),
                },
                None,
            )
            .expect("the hinge");
    }

    fn ticks(physics: &mut Physics, n: usize) {
        for _ in 0..n {
            physics.step();
        }
    }

    #[test]
    fn a_door_on_a_hinge_turns_to_its_limit_and_stops_there() {
        let mut physics = Physics::new();
        door(&mut physics, None, Some([0.0, 90.0]), 3.0);
        assert_eq!(physics.joint_ids().collect::<Vec<_>>(), vec![DOOR]);
        let start = physics.joint(DOOR).expect("the hinge");
        assert!(start.angle_deg.abs() < 1e-6, "{}", start.angle_deg);
        let mut widest: f64 = 0.0;
        for _ in 0..100 {
            physics.step();
            let now = physics.joint(DOOR).expect("the hinge");
            widest = widest.max(now.angle_deg);
        }
        let now = physics.joint(DOOR).expect("the hinge");
        // 3 rad/s is 172 deg/s: the door reaches 90 degrees in 0.52 s and stops there.
        assert!(now.angle_deg > 85.0 && now.angle_deg <= 90.5, "{now:?}");
        assert!(widest <= 90.5, "never past its limit: {widest}");
        assert!(now.offset_m.abs() < 1e-3 && now.length_m < 1e-3, "{now:?}");
        // The hinge carries the door's weight: 20 kg at 9.81 m/s2.
        assert!((now.force_n - 20.0 * GRAVITY_MPS2).abs() < 2.0, "{now:?}");
        assert!(now.torque_nm < 1.0, "{now:?}");
    }

    #[test]
    fn a_motor_turns_a_hinge_toward_its_speed() {
        let mut physics = Physics::new();
        physics
            .add_dynamic_cuboid(
                DOOR,
                upright([0.5, 1.0, 0.0]),
                [0.5, 1.0, 0.02],
                20.0,
                Velocity::ZERO,
                material(),
            )
            .expect("the door");
        physics
            .set_joint(
                DOOR,
                None,
                JointSpec {
                    link: Link::Revolute {
                        axis: [0.0, 1.0, 0.0],
                        limits: None,
                        motor: Some(Drive {
                            target_radps: deg_to_rad(90.0),
                            max_torque_nm: 50.0,
                        }),
                        actuator: None,
                    },
                    anchor: [-0.5, -1.0, 0.0],
                    other_anchor: Some([0.0, 0.0, 0.0]),
                },
                None,
            )
            .expect("the hinge");
        let seconds = 75.0 * DT;
        ticks(&mut physics, 75);
        let velocity = physics.velocity(DOOR).expect("the door");
        // The closed form. The motor pulls with 50 N·m per rad/s of error, at most 50 N·m;
        // the door's inertia about the hinge is its own about Y (m/12 times width squared
        // plus thickness squared) plus m times the half width squared: 6.67 kg·m2. So it
        // accelerates at 7.5 rad/s2 while the error is more than 1 rad/s (0.076 s), then
        // closes on the target with a time constant of 6.67 / 50 = 0.133 s.
        let target = deg_to_rad(90.0);
        let torque = 50.0;
        let (mass, width, thickness, half_width) = (20.0, 1.0, 0.04, 0.5);
        let inertia =
            mass / 12.0 * (width * width + thickness * thickness) + mass * half_width * half_width;
        let acceleration = torque / inertia;
        let t1 = (target - 1.0) / acceleration;
        let theta1 = 0.5 * acceleration * t1 * t1;
        let tau = inertia / torque;
        let t2 = seconds - t1;
        let closed_form = theta1 + target * t2 - 1.0 * tau * (1.0 - (-t2 / tau).pexp());
        let now = physics.joint(DOOR).expect("the hinge");
        assert!(
            (rad_to_deg(closed_form) - now.angle_deg).abs() < 1.0,
            "after {seconds} s the door turned {} degrees, the closed form says {}",
            now.angle_deg,
            rad_to_deg(closed_form)
        );
        assert!((target - velocity.angular[1]).abs() < 0.01, "{velocity:?}");
        // Nothing resists the motor at a steady speed.
        assert!(now.torque_nm < 5.0, "{now:?}");
    }

    // ---- Actuators -----------------------------------------------------------

    /// A boom in the actuator tests: 2 m along x, 0.2 m thick, 100 kg, its base (the body's
    /// pose) at its centre, so it stands from the origin to `[2, 0, 0]`; hinged to the world
    /// at its left end (`x = -1`), which is the origin, about `axis`. About z it starts
    /// horizontal and its weight turns it down with `100 x 9.81 x 1` newton-metres (less as
    /// it hangs): a positive angle is the tip raised. About y its weight turns it none: the
    /// actuator moves it free of any load.
    const BOOM: EntityId = EntityId(9);

    fn boom(
        physics: &mut Physics,
        actuator: Actuator,
        limits_deg: Option<[f64; 2]>,
        axis: [f64; 3],
    ) {
        physics
            .add_dynamic_cuboid(
                BOOM,
                upright([1.0, 0.0, 0.0]),
                [1.0, 0.1, 0.1],
                100.0,
                Velocity::ZERO,
                material(),
            )
            .expect("the boom");
        physics
            .set_joint(
                BOOM,
                None,
                JointSpec {
                    link: Link::Revolute {
                        axis,
                        limits: limits_deg
                            .map(|[least, most]| [deg_to_rad(least), deg_to_rad(most)]),
                        motor: None,
                        actuator: Some(actuator),
                    },
                    anchor: [-1.0, 0.0, 0.0],
                    other_anchor: Some([0.0, 0.0, 0.0]),
                },
                None,
            )
            .expect("the hinge");
    }

    /// What the simulation asks of an actuator each tick before the step
    /// (`gamecraft_sim`'s `actuators`): the speed that closes on the target in a tick, at most
    /// its speed.
    fn commanded(error_rad: f64, speed_radps: f64) -> f64 {
        (error_rad / DT).clamp(-speed_radps, speed_radps)
    }

    #[test]
    fn an_actuator_turns_at_its_speed_toward_its_target_and_stops_there() {
        // About y the boom carries no load: it turns at its speed, and no faster.
        let mut physics = Physics::new();
        boom(
            &mut physics,
            Actuator::rotary(2000.0),
            Some([-80.0, 60.0]),
            [0.0, 1.0, 0.0],
        );
        let speed = deg_to_rad(30.0);
        let target = deg_to_rad(30.0);
        let mut reached = None;
        let mut fastest = 0.0f64;
        let mut was = 0.0f64;
        for tick in 0..90 {
            let now = physics.joint(BOOM).expect("the hinge");
            physics
                .drive_joint(
                    BOOM,
                    commanded(target - deg_to_rad(now.angle_deg), speed),
                    true,
                )
                .expect("driven");
            physics.step();
            let after = physics.joint(BOOM).expect("the hinge").angle_deg;
            fastest = fastest.max(after - was);
            was = after;
            if reached.is_none() && after >= 29.9 {
                reached = Some(tick + 1);
            }
        }
        let reached = reached.expect("it reaches its target");
        // The closed form: 30 degrees at 30 a second is a second, 60 ticks, less what the
        // start takes. The boom's inertia about the hinge is m/12 (L^2 + t^2) + m (L/2)^2 =
        // 134 kg·m2; under the whole 2000 N·m it reaches its speed in 0.035 s, covering
        // half a degree of the way, so it is there at about tick 60, give or take the tick
        // it lands on.
        assert!((56..=63).contains(&reached), "reached at tick {reached}");
        // Never faster than its speed: half a degree a tick, a hair over on the first one.
        assert!(fastest <= 0.55, "{fastest} degrees in a tick");
        let held = physics.joint(BOOM).expect("the hinge").angle_deg;
        for _ in 0..60 {
            let now = physics.joint(BOOM).expect("the hinge");
            physics
                .drive_joint(
                    BOOM,
                    commanded(target - deg_to_rad(now.angle_deg), speed),
                    true,
                )
                .expect("driven");
            physics.step();
        }
        let after = physics.joint(BOOM).expect("the hinge").angle_deg;
        assert!(
            (after - held).abs() < 0.05 && (after - 30.0).abs() < 0.1,
            "{after}"
        );
    }

    #[test]
    fn an_actuator_holds_its_target_under_its_load() {
        // About z, 2000 N·m over a load of 981 N·m at the start: it raises the boom and holds
        // it. The adapter alone: the simulation adds its estimate of the droop (see
        // `gamecraft_sim::actuators`), this loop does not, so the boom rests a little short.
        let mut physics = Physics::new();
        boom(
            &mut physics,
            Actuator::rotary(2000.0),
            Some([-80.0, 60.0]),
            [0.0, 0.0, 1.0],
        );
        let speed = deg_to_rad(30.0);
        let target = deg_to_rad(30.0);
        let mut reached = None;
        for tick in 0..150 {
            let now = physics.joint(BOOM).expect("the hinge");
            physics
                .drive_joint(
                    BOOM,
                    commanded(target - deg_to_rad(now.angle_deg), speed),
                    true,
                )
                .expect("driven");
            physics.step();
            let after = physics.joint(BOOM).expect("the hinge").angle_deg;
            if reached.is_none() && after >= 29.5 {
                reached = Some(tick + 1);
            }
        }
        // Under its load the motor, a spring on the speed error, trails the speed it is
        // asked: about 4 degrees a second of 30 here, so the 30 degrees take a fifth longer
        // than the closed form's 62 ticks.
        let reached = reached.expect("it reaches its target");
        assert!((62..=80).contains(&reached), "reached at tick {reached}");
        // Held under its load for three seconds: no drift, and the motor carries the load
        // (981 cos 30 = 850 N·m) without saturating.
        let held = physics.joint(BOOM).expect("the hinge").angle_deg;
        let mut widest = 0.0f64;
        for _ in 0..180 {
            let now = physics.joint(BOOM).expect("the hinge");
            widest = widest.max((now.angle_deg - held).abs());
            physics
                .drive_joint(
                    BOOM,
                    commanded(target - deg_to_rad(now.angle_deg), speed),
                    true,
                )
                .expect("driven");
            physics.step();
        }
        let now = physics.joint(BOOM).expect("the hinge");
        let (torque, saturated) = physics.actuation(BOOM).expect("driven");
        assert!(widest < 0.1, "drifted {} degrees", widest);
        assert!(
            now.angle_deg > 29.5 && now.angle_deg <= 30.1,
            "{}",
            now.angle_deg
        );
        assert!(!saturated, "it holds under its limit");
        assert!(
            (torque - 100.0 * GRAVITY_MPS2 * 0.866).abs() < 100.0,
            "carried {torque} N·m"
        );
    }

    #[test]
    fn an_actuator_stalls_under_more_than_its_limit() {
        let mut physics = Physics::new();
        // 500 N·m under a load of 981 N·m: the boom cannot be raised.
        boom(
            &mut physics,
            Actuator::rotary(500.0),
            Some([-80.0, 60.0]),
            [0.0, 0.0, 1.0],
        );
        let speed = deg_to_rad(30.0);
        let target = deg_to_rad(30.0);
        for _ in 0..60 {
            let now = physics.joint(BOOM).expect("the hinge");
            physics
                .drive_joint(
                    BOOM,
                    commanded(target - deg_to_rad(now.angle_deg), speed),
                    true,
                )
                .expect("driven");
            physics.step();
        }
        let now = physics.joint(BOOM).expect("the hinge");
        let (torque, saturated) = physics.actuation(BOOM).expect("driven");
        assert!(saturated, "at its limit");
        assert!((torque - 500.0).abs() < 1.0, "pushing with {torque} N·m");
        // It never rose: the load had its way, and the boom hangs down towards its lower
        // limit, held back by what the actuator gives.
        assert!(now.angle_deg < 1.0, "{}", now.angle_deg);
        assert!(now.angle_deg > -80.5, "{}", now.angle_deg);
    }

    #[test]
    fn an_actuator_stops_at_its_limits() {
        let mut physics = Physics::new();
        boom(
            &mut physics,
            Actuator::rotary(2000.0),
            Some([-10.0, 20.0]),
            [0.0, 0.0, 1.0],
        );
        let speed = deg_to_rad(30.0);
        let mut widest = f64::NEG_INFINITY;
        for _ in 0..90 {
            physics.drive_joint(BOOM, speed, true).expect("driven");
            physics.step();
            widest = widest.max(physics.joint(BOOM).expect("the hinge").angle_deg);
        }
        let now = physics.joint(BOOM).expect("the hinge").angle_deg;
        assert!(now > 19.5 && now <= 20.5, "{now}");
        assert!(widest <= 20.5, "never past its limit: {widest}");
    }

    #[test]
    fn an_actuator_lifts_a_wide_blade_arm_off_the_ground() {
        // A dozer: a 3 t body on the floor, an arm of 550 kg and 2.4 m wide (a blade welded to
        // it: one body) hinged to its front top edge with 20 000 N·m at 20 degrees a second,
        // limits 0 to 30, standing on the floor at its far end. It lifts its end off the
        // floor and reaches 25 degrees at its speed. (A blade bolted to a lighter arm with a
        // fixed joint would hold it: the library's motor counts the two bodies of its own
        // joint only, and what is bolted behind a second joint resists it; `docs/design/
        // physics.md`, *Actuators*, Open.)
        const DOZER: EntityId = EntityId(21);
        const ARM: EntityId = EntityId(22);
        let mut physics = Physics::new();
        physics
            .add_fixed_cuboid(FLOOR, upright([0.0, -0.5, 0.0]), FLOOR_HALF, material())
            .expect("the floor");
        physics
            .add_dynamic_cuboid(
                DOZER,
                upright([0.0, 0.5, 0.0]),
                [1.0, 0.5, 1.2],
                3000.0,
                Velocity::ZERO,
                material(),
            )
            .expect("the dozer");
        physics
            .add_dynamic_cuboid(
                ARM,
                upright([1.75, 1.1, 0.0]),
                [0.75, 0.1, 1.2],
                550.0,
                Velocity::ZERO,
                material(),
            )
            .expect("the arm");
        physics
            .set_joint(
                ARM,
                Some(DOZER),
                JointSpec {
                    link: Link::Revolute {
                        axis: [0.0, 0.0, 1.0],
                        limits: Some([0.0, deg_to_rad(30.0)]),
                        motor: None,
                        actuator: Some(Actuator::rotary(20_000.0)),
                    },
                    anchor: [-0.75, 0.0, 0.0],
                    other_anchor: Some([1.0, 0.6, 0.0]),
                },
                None,
            )
            .expect("the arm's hinge");
        // Its far end reaches the floor: a block of the floor's own under it.
        physics
            .add_fixed_cuboid(
                EntityId(24),
                upright([2.4, -0.05, 0.0]),
                [0.1, 0.05, 1.2],
                material(),
            )
            .expect("the step");
        for _ in 0..60 {
            physics.step();
        }
        let speed = deg_to_rad(20.0);
        let target = deg_to_rad(25.0);
        let mut reached = None;
        let (before, _) = (physics.pose(ARM).expect("the arm"), ());
        for tick in 0..180 {
            let now = physics.joint(ARM).expect("the hinge").angle_deg;
            physics
                .drive_joint(ARM, commanded(target - deg_to_rad(now), speed), true)
                .expect("driven");
            physics.step();
            let after = physics.joint(ARM).expect("the hinge").angle_deg;
            if reached.is_none() && after >= 24.5 {
                reached = Some(tick + 1);
            }
        }
        let now = physics.joint(ARM).expect("the hinge").angle_deg;
        let lifted = physics.pose(ARM).expect("the arm").position[1] - before.position[1];
        // The closed form: 25 degrees at 20 a second is 1.25 s, 75 ticks, and the start and
        // the curve of the arrival on top.
        let reached = reached.expect("it reaches its target");
        // (98 ticks measured: the start, the floor's hold on the end, the dozer's rocking
        // under the reaction and the curve.)
        assert!((85..=108).contains(&reached), "reached at tick {reached}");
        assert!((now - 25.0).abs() < 0.5, "{now}");
        // Its centre rises by 0.75 sin 25 = 0.32 m.
        assert!(lifted > 0.25 && lifted < 0.4, "{lifted}");
    }

    #[test]
    fn an_actuator_of_a_slider_lifts_a_weight_and_stalls_under_one_over_its_limit() {
        fn lift(physics: &mut Physics, actuator: Actuator) -> f64 {
            physics
                .add_dynamic_cuboid(
                    DOOR,
                    upright([0.0; 3]),
                    [0.2; 3],
                    100.0,
                    Velocity::ZERO,
                    material(),
                )
                .expect("the weight");
            physics
                .set_joint(
                    DOOR,
                    None,
                    JointSpec {
                        link: Link::Prismatic {
                            axis: [0.0, 1.0, 0.0],
                            limits: Some([-0.5, 0.5]),
                            actuator: Some(actuator),
                        },
                        anchor: [0.0; 3],
                        other_anchor: Some([0.0; 3]),
                    },
                    None,
                )
                .expect("the slider");
            let speed = 0.3;
            for _ in 0..90 {
                let now = physics.joint(DOOR).expect("the slider");
                physics
                    .drive_joint(DOOR, commanded(0.3 - now.offset_m, speed), true)
                    .expect("driven");
                physics.step();
            }
            physics.joint(DOOR).expect("the slider").offset_m
        }
        // 981 N of weight under 2000 N: lifted to 0.3 m (0.3 m at 0.3 m/s is a second, 60
        // ticks, and it holds there), and under 500 N: never lifted, on its lower limit.
        let mut physics = Physics::new();
        let lifted = lift(&mut physics, Actuator::linear(2000.0));
        assert!((lifted - 0.3).abs() < 0.005, "{lifted}");
        let (force, saturated) = physics.actuation(DOOR).expect("driven");
        assert!(!saturated && (force - 981.0).abs() < 20.0, "{force} N");
        let mut physics = Physics::new();
        let stalled = lift(&mut physics, Actuator::linear(500.0));
        assert!(stalled < -0.49, "{stalled}");
        let (force, saturated) = physics.actuation(DOOR).expect("driven");
        assert!(saturated && (force - 500.0).abs() < 1.0, "{force} N");
        // A joint without an actuator is not driven, and the refusal says so.
        let mut physics = Physics::new();
        door(&mut physics, None, None, 0.0);
        let why = physics.drive_joint(DOOR, 1.0, true).unwrap_err();
        assert!(why.to_string().contains("no actuator"), "{why}");
    }

    #[test]
    fn a_pendulum_on_a_rope_stays_on_its_circle_and_swings_to_the_other_side() {
        let length = 2.0;
        let pivot = [0.0, 2.0, 0.0];
        // 30 degrees from the vertical: x = L sin(30), y = pivot - L cos(30).
        let at = [1.0, 2.0 - 3.0f64.sqrt(), 0.0];
        let mut physics = Physics::new();
        physics
            .add_dynamic_ball(DOOR, upright(at), 0.1, 1.0, Velocity::ZERO, material())
            .expect("the ball");
        physics
            .set_joint(
                DOOR,
                None,
                JointSpec {
                    link: Link::Distance {
                        limits: [0.0, length],
                    },
                    anchor: [0.0; 3],
                    other_anchor: Some(pivot),
                },
                None,
            )
            .expect("the rope");
        let mut longest: f64 = 0.0;
        let mut lowest = f64::MAX;
        for _ in 0..72 {
            physics.step();
            let now = physics.joint(DOOR).expect("the rope");
            longest = longest.max(now.length_m);
            lowest = lowest.min(now.length_m);
        }
        // A half period of a 2 m pendulum is 1.42 s (a little longer at 30 degrees): the
        // ball is at the other side, as high as it started, and never left the circle.
        let end = physics.pose(DOOR).expect("the ball").position;
        assert!(end[0] < -0.8, "{end:?}");
        assert!(end[1] > at[1] - 0.15, "{end:?} from {at:?}");
        assert!(longest <= length + 0.03, "never past its length: {longest}");
        assert!(
            lowest > length - 0.5,
            "a rope taut from 30 degrees: {lowest}"
        );
        let now = physics.joint(DOOR).expect("the rope");
        assert!(now.angle_deg.abs() < 1e-6, "{now:?}");
    }

    #[test]
    fn a_chain_of_three_boxes_swings_as_one() {
        const A: EntityId = EntityId(11);
        const B: EntityId = EntityId(12);
        const C: EntityId = EntityId(13);
        fn distance(physics: &Physics, a: EntityId, b: EntityId) -> f64 {
            let a = physics.pose(a).expect("a box").position;
            let b = physics.pose(b).expect("a box").position;
            let between = sub(a, b);
            between.iter().map(|v| v * v).sum::<f64>().sqrt()
        }
        let mut physics = Physics::new();
        for (id, y) in [(A, -0.2), (B, -0.6), (C, -1.0)] {
            physics
                .add_dynamic_cuboid(
                    id,
                    upright([0.0, y, 0.0]),
                    [0.2; 3],
                    1.0,
                    Velocity::ZERO,
                    material(),
                )
                .expect("a box");
        }
        // A hangs from the pivot by a hinge about Z; B and C are fixed to the one above.
        physics
            .set_joint(
                A,
                None,
                JointSpec {
                    link: Link::Revolute {
                        axis: [0.0, 0.0, 1.0],
                        limits: None,
                        motor: None,
                        actuator: None,
                    },
                    anchor: [0.0, 0.2, 0.0],
                    other_anchor: Some([0.0, 0.0, 0.0]),
                },
                None,
            )
            .expect("the pivot");
        for (below, above) in [(B, A), (C, B)] {
            physics
                .set_joint(
                    below,
                    Some(above),
                    JointSpec {
                        link: Link::Fixed,
                        anchor: [0.0, 0.2, 0.0],
                        other_anchor: Some([0.0, -0.2, 0.0]),
                    },
                    None,
                )
                .expect("a link");
        }
        assert_eq!(physics.joint_ids().collect::<Vec<_>>(), vec![A, B, C]);
        physics
            .apply_impulse(
                C,
                Impulse {
                    linear: [0.5, 0.0, 0.0],
                    torque: [0.0; 3],
                    at: None,
                },
            )
            .expect("a push on C");
        let mut swung = 0.0f64;
        for _ in 0..60 {
            physics.step();
            assert!((distance(&physics, A, B) - 0.4).abs() < 0.01, "A to B");
            assert!((distance(&physics, B, C) - 0.4).abs() < 0.01, "B to C");
            swung = swung.max(physics.pose(C).expect("a box").position[0].abs());
        }
        let a = physics.pose(A).expect("a box").position;
        assert!(
            (a[1] + 0.2).abs() < 0.02 && a[0].abs() < 0.02,
            "A's top stays at the pivot: {a:?}"
        );
        // 0.5 N·s a metre below the pivot is 0.34 rad/s: a swing of a few degrees, back
        // and forth in under 2 s.
        assert!(swung > 0.03 && swung < 0.2, "the chain's swing: {swung}");
        let _ = physics.joint(A).expect("the pivot");
        // A body out takes its joints along, its own and those that held others to it.
        assert!(physics.remove(A));
        assert_eq!(
            physics.joint_ids().collect::<Vec<_>>(),
            vec![C],
            "C on B stays; B's joint to A went with A"
        );
        assert!(!physics.remove_joint(B), "B's joint went with A already");
        assert!(physics.has_joint(C));
        assert!(physics.remove_joint(C));
        assert_eq!(physics.joint_ids().count(), 0);
        assert_eq!(
            physics.joint(C),
            Err(SimError::NoJoint(C)),
            "nothing to read from a joint that is gone"
        );
    }

    #[test]
    fn a_ball_joint_holds_its_cone() {
        let mut physics = Physics::new();
        physics
            .add_dynamic_cuboid(
                DOOR,
                upright([0.0, 3.0, 0.0]),
                [0.2; 3],
                1.0,
                Velocity {
                    linear: [0.0; 3],
                    angular: [5.0, 0.0, 0.0],
                },
                material(),
            )
            .expect("the box");
        physics
            .set_joint(
                DOOR,
                None,
                JointSpec {
                    link: Link::Spherical {
                        axis: [0.0, 1.0, 0.0],
                        cone: Some(deg_to_rad(30.0)),
                    },
                    anchor: [0.0; 3],
                    other_anchor: Some([0.0, 3.0, 0.0]),
                },
                None,
            )
            .expect("the ball joint");
        let mut widest: f64 = 0.0;
        for _ in 0..60 {
            physics.step();
            let now = physics.joint(DOOR).expect("the ball joint");
            widest = widest.max(now.swing_deg);
            assert!(now.length_m < 1e-3, "held at its anchor: {now:?}");
        }
        assert!(widest > 25.0 && widest <= 30.5, "the cone: {widest}");
        let position = physics.pose(DOOR).expect("the box").position;
        assert!(
            position[0].abs() < 1e-3 && (position[1] - 3.0).abs() < 1e-3,
            "{position:?}"
        );
    }

    #[test]
    fn a_slider_stops_at_its_limit_and_carries_the_weight() {
        let mut physics = Physics::new();
        physics
            .add_dynamic_cuboid(
                DOOR,
                upright([0.0, 2.0, 0.0]),
                [0.2; 3],
                1.0,
                Velocity {
                    linear: [5.0, 0.0, 0.0],
                    angular: [0.0; 3],
                },
                material(),
            )
            .expect("the box");
        physics
            .set_joint(
                DOOR,
                None,
                JointSpec {
                    link: Link::Prismatic {
                        axis: [1.0, 0.0, 0.0],
                        limits: Some([-0.5, 0.5]),
                        actuator: None,
                    },
                    anchor: [0.0; 3],
                    other_anchor: Some([0.0, 2.0, 0.0]),
                },
                None,
            )
            .expect("the slider");
        ticks(&mut physics, 30);
        let now = physics.joint(DOOR).expect("the slider");
        assert!((now.offset_m - 0.5).abs() < 0.01, "{now:?}");
        assert!(
            (now.force_n - GRAVITY_MPS2).abs() < 0.5,
            "1 kg on the slider: {now:?}"
        );
        let position = physics.pose(DOOR).expect("the box").position;
        assert!(
            (position[1] - 2.0).abs() < 1e-3 && position[2].abs() < 1e-3,
            "the slider holds its height: {position:?}"
        );
    }

    #[test]
    fn a_joint_is_refused_with_a_sentence_for_what_the_library_must_not_see() {
        let mut physics = floor_and_cube(1.0);
        let hinge = |axis, limits| JointSpec {
            link: Link::Revolute {
                axis,
                limits,
                motor: None,
                actuator: None,
            },
            anchor: [0.0; 3],
            other_anchor: None,
        };
        let sentence = |r: Result<(), SimError>| match r {
            Err(SimError::BadInput(why)) => why,
            Err(other) => panic!("not the sentence: {other}"),
            Ok(()) => panic!("refused nothing"),
        };
        let why = sentence(physics.set_joint(FLOOR, None, hinge([0.0, 1.0, 0.0], None), None));
        assert!(
            why.contains("fixed body"),
            "a fixed body is held to, not jointed: {why}"
        );
        assert_eq!(
            physics.set_joint(BOX, Some(EntityId(99)), hinge([0.0, 1.0, 0.0], None), None),
            Err(SimError::NoBody(EntityId(99)))
        );
        let why = sentence(physics.set_joint(BOX, None, hinge([0.0, 1.0, 2.0], None), None));
        assert!(
            why.contains("joint axis") && why.contains("unit vector"),
            "{why}"
        );
        let why =
            sentence(physics.set_joint(BOX, None, hinge([0.0, 1.0, 0.0], Some([1.0, 0.0])), None));
        assert!(why.contains("second must be above the first"), "{why}");
        let why = sentence(physics.set_joint(
            BOX,
            None,
            JointSpec {
                link: Link::Revolute {
                    axis: [0.0, 1.0, 0.0],
                    limits: None,
                    motor: Some(Drive {
                        target_radps: 1.0,
                        max_torque_nm: 0.0,
                    }),
                    actuator: None,
                },
                anchor: [0.0; 3],
                other_anchor: None,
            },
            None,
        ));
        assert!(why.contains("above 0"), "{why}");
        let why = sentence(physics.set_joint(
            BOX,
            None,
            JointSpec {
                link: Link::Fixed,
                anchor: [f64::NAN, 0.0, 0.0],
                other_anchor: None,
            },
            None,
        ));
        assert!(why.contains("not a finite number"), "{why}");
        assert!(!physics.has_joint(BOX), "nothing was made");
        assert_eq!(physics.joint_ids().count(), 0);
        assert!(!physics.remove_joint(BOX));
    }

    #[test]
    fn a_joint_made_again_with_its_frames_measures_from_the_same_pose() {
        let mut physics = Physics::new();
        door(&mut physics, None, None, 1.0);
        ticks(&mut physics, 20);
        let swung = physics.joint(DOOR).expect("the hinge").angle_deg;
        assert!(swung > 15.0, "{swung}");
        let frames = physics.joint_frames(DOOR).expect("the frames");
        let again = JointSpec {
            link: Link::Revolute {
                axis: [0.0, 1.0, 0.0],
                limits: Some([deg_to_rad(-90.0), deg_to_rad(90.0)]),
                motor: None,
                actuator: None,
            },
            anchor: [-0.5, -1.0, 0.0],
            other_anchor: Some([0.0, 0.0, 0.0]),
        };
        physics
            .set_joint(DOOR, None, again, Some(frames))
            .expect("the hinge again");
        let kept = physics.joint(DOOR).expect("the hinge").angle_deg;
        assert!((kept - swung).abs() < 0.5, "{kept} against {swung}");
        physics
            .set_joint(DOOR, None, again, None)
            .expect("the hinge anew");
        let fresh = physics.joint(DOOR).expect("the hinge").angle_deg;
        assert!(fresh.abs() < 0.5, "made where it stands: {fresh}");
        let shown = format!("{physics:?}");
        assert!(shown.contains("joints: 1"), "{shown}");
    }

    #[test]
    fn two_runs_of_a_jointed_scene_give_the_same_hash_and_the_same_readings() {
        let run = |copy: bool| {
            let mut physics = Physics::new();
            door(&mut physics, None, Some([0.0, 90.0]), 3.0);
            physics
                .add_dynamic_ball(
                    FRAME,
                    upright([1.0, 0.2679, 0.0]),
                    0.1,
                    1.0,
                    Velocity::ZERO,
                    material(),
                )
                .expect("the ball");
            physics
                .set_joint(
                    FRAME,
                    None,
                    JointSpec {
                        link: Link::Distance { limits: [0.0, 2.0] },
                        anchor: [0.0; 3],
                        other_anchor: Some([0.0, 2.0, 0.0]),
                    },
                    None,
                )
                .expect("the rope");
            let mut copy = copy.then(|| physics.clone());
            let mut readings = Vec::new();
            let mut hashes = Vec::new();
            for _ in 0..100 {
                physics.step();
                if let Some(copy) = copy.as_mut() {
                    copy.step();
                    assert_eq!(hash(copy), hash(&physics), "the copy steps as its original");
                }
                readings.push((
                    physics.joint(DOOR).expect("the hinge"),
                    physics.joint(FRAME).expect("the rope"),
                ));
                let mut hasher = StateHasher::new();
                physics.write_state(&mut hasher);
                hashes.push(hasher.finish());
            }
            (readings, hashes)
        };
        assert_eq!(run(false), run(true));
    }

    #[test]
    fn a_centre_of_mass_is_moved_by_its_offset_with_the_same_mass_and_bad_offsets_are_refused() {
        const FIELD: &str = "body.centre_of_mass_offset_m";
        // A cube of 1 kg on the floor, its middle at (0, 0.5, 0).
        let untouched = floor_and_cube(0.0);
        let (mass, centre) = untouched.mass_properties(BOX).expect("the cube");
        assert!((mass - 1.0).abs() < 1e-12, "{mass}");
        assert_eq!(centre, [0.0, 0.5, 0.0]);
        let sentence = |result: Result<(), SimError>| match result {
            Err(e) => e.to_string(),
            Ok(()) => panic!("it was accepted"),
        };
        // Refused, naming the field, and nothing changed: not finite, beyond the most an
        // offset is, and a centre more than a metre outside the cube (it reaches to y = 1).
        let mut physics = floor_and_cube(0.0);
        for bad in [
            [f64::NAN, 0.0, 0.0],
            [0.0, f64::INFINITY, 0.0],
            [0.0, 0.0, f64::NEG_INFINITY],
            [BODY_CENTRE_OFFSET_MAX_M + 0.5, 0.0, 0.0],
            [0.0, 1.6, 0.0],
            [-1.6, 0.0, 0.0],
        ] {
            let e = sentence(physics.shift_centre_of_mass(BOX, bad));
            assert!(e.contains(FIELD), "{bad:?}: {e}");
            assert_eq!(hash(&physics), hash(&untouched), "{bad:?}");
            assert_eq!(
                physics.mass_properties(BOX).expect("the cube"),
                (mass, centre)
            );
        }
        let e = sentence(physics.shift_centre_of_mass(BOX, [0.0, 1.6, 0.0]));
        assert!(
            e.contains("y is 1.6 m") && e.contains("nearest offset is 1.5 m"),
            "{e}"
        );
        // The floor is no rigid body, and an entity without one has none.
        let e = sentence(physics.shift_centre_of_mass(FLOOR, [0.1, 0.0, 0.0]));
        assert!(e.contains("fixed collider"), "{e}");
        assert!(
            physics
                .shift_centre_of_mass(EntityId(77), [0.1, 0.0, 0.0])
                .is_err()
        );
        // No offset changes nothing at all, to the bit.
        physics
            .shift_centre_of_mass(BOX, [0.0; 3])
            .expect("no offset");
        assert_eq!(hash(&physics), hash(&untouched));
        assert_eq!(
            physics.mass_properties(BOX).expect("the cube"),
            (mass, centre)
        );
        // An offset moves the centre by itself and leaves the mass; the edge of what is
        // allowed (a metre outside the cube) is accepted.
        physics
            .shift_centre_of_mass(BOX, [0.2, -0.3, 0.1])
            .expect("an offset");
        let (shifted_mass, shifted) = physics.mass_properties(BOX).expect("the cube");
        assert!((shifted_mass - mass).abs() < 1e-12, "{shifted_mass}");
        for (got, expected) in shifted.into_iter().zip([0.2, 0.2, 0.1]) {
            assert!((got - expected).abs() < 1e-12, "{shifted:?}");
        }
        let mut edge = floor_and_cube(0.0);
        edge.shift_centre_of_mass(BOX, [0.0, 1.49, 0.0])
            .expect("nearly a metre above the cube");
        // It stays there when the library adds the colliders up again in a step.
        physics.step();
        let (_, after) = physics.mass_properties(BOX).expect("the cube");
        for (got, expected) in after.into_iter().zip([0.2, 0.2, 0.1]) {
            assert!((got - expected).abs() < 5e-3, "{after:?}");
        }
        // A body that carries a box turned a quarter about Y, three times its own weight:
        // the offset is along the body's axes, not the box's, and is added to the centre of
        // the whole.
        let carrying = || {
            let mut physics = Physics::new();
            let quarter = std::f64::consts::FRAC_1_SQRT_2;
            physics
                .add_dynamic_mounted(
                    BOX,
                    upright([0.0, 5.0, 0.0]),
                    Shape::Cuboid { half: [0.5; 3] },
                    [0.0, 0.5, 0.0],
                    Dynamic {
                        mass_kg: 1.0,
                        velocity: Velocity::ZERO,
                    },
                    material(),
                    &[Mounted {
                        pose: Pose {
                            position: [0.3, 1.2, 0.0],
                            rotation: [0.0, quarter, 0.0, quarter],
                        },
                        half: [0.4, 0.1, 0.2],
                        mass_kg: 3.0,
                    }],
                )
                .expect("the body and its box");
            physics
        };
        let (whole_mass, whole) = carrying().mass_properties(BOX).expect("the body");
        assert!((whole_mass - 4.0).abs() < 1e-9, "{whole_mass}");
        let mut moved = carrying();
        let offset = [0.25, -0.5, -0.125];
        moved
            .shift_centre_of_mass(BOX, offset)
            .expect("an offset on the whole");
        let (moved_mass, at) = moved.mass_properties(BOX).expect("the body");
        assert!((moved_mass - whole_mass).abs() < 1e-9, "{moved_mass}");
        for ((got, from), by) in at.into_iter().zip(whole).zip(offset) {
            assert!((got - from - by).abs() < 1e-9, "{at:?} from {whole:?}");
        }
    }

    // ---------------------------------------------------------------- what a chassis carries

    /// A cube of half a metre of `mass` kilograms, its centre at `at`, moving as `velocity`.
    fn cube(physics: &mut Physics, id: EntityId, at: [f64; 3], mass: f64, velocity: Velocity) {
        physics
            .add_dynamic_cuboid(id, upright(at), [0.5; 3], mass, velocity, material())
            .expect("the cube");
    }

    /// `bed` bolted to `other` (the world when `None`) at the frames `anchor`, in the bed's
    /// own, and `other_anchor`, in the other's own or the world's.
    fn bolted(
        physics: &mut Physics,
        bed: EntityId,
        other: Option<EntityId>,
        anchor: [f64; 3],
        other_anchor: Option<[f64; 3]>,
    ) {
        physics
            .set_joint(
                bed,
                other,
                JointSpec {
                    link: Link::Fixed,
                    anchor,
                    other_anchor,
                },
                None,
            )
            .expect("the joint");
    }

    /// Two cubes of half a metre, as `BOX` a chassis of 10 kg moving as `velocity`, and
    /// `bed` of 30 kg bolted behind it: `gap` metres between their centres along z. The
    /// physics, and the bed's id.
    fn chassis_and_bed(gap: f64, velocity: Velocity) -> (Physics, EntityId) {
        let bed = EntityId(3);
        let mut physics = Physics::new();
        cube(&mut physics, BOX, [0.0, 5.0, 0.0], 10.0, velocity);
        cube(&mut physics, bed, [0.0, 5.0, gap], 30.0, Velocity::ZERO);
        bolted(
            &mut physics,
            bed,
            Some(BOX),
            [0.0, 0.0, -0.5],
            Some([0.0, 0.0, gap - 0.5]),
        );
        (physics, bed)
    }

    /// The library's handle of entity `id`'s body.
    fn handle_of(physics: &Physics, id: EntityId) -> RigidBodyHandle {
        physics.bodies.get(&id).copied().expect("the body")
    }

    /// Whether two numbers agree to nine significant digits.
    fn near(got: f64, want: f64) -> bool {
        (got - want).abs() <= 1e-9 * want.abs().max(1.0)
    }

    #[test]
    fn what_rests_on_a_body_pushes_it_with_its_weight_where_it_rests() {
        // A cube of 20 kg rests on `BOX` 0.3 m off its middle; `BOX` rests on the floor. What
        // rests on `BOX` is the cube's weight, down, at the cube's place: the floor holds it
        // up, but the floor is not a load. The cube itself is pushed up by `BOX`, which
        // weighs nothing.
        const ON_TOP: EntityId = EntityId(7);
        const TOP_KG: f64 = 20.0;
        // The box under it is ten times heavier, as a vehicle is than its load: a stack whose
        // bottom is the lighter is not what is measured here.
        let mut physics = Physics::new();
        physics
            .add_fixed_cuboid(FLOOR, upright([0.0, -0.5, 0.0]), FLOOR_HALF, material())
            .expect("the floor");
        cube(
            &mut physics,
            BOX,
            [0.0, 0.5, 0.0],
            10.0 * TOP_KG,
            Velocity::ZERO,
        );
        cube(
            &mut physics,
            ON_TOP,
            [0.3, 1.5, 0.0],
            TOP_KG,
            Velocity::ZERO,
        );
        let quiet = Resting::NONE;
        let (under, top) = (handle_of(&physics, BOX), handle_of(&physics, ON_TOP));
        assert_eq!(physics.resting_on(under, [0.0; 3]), quiet, "before a step");
        for _ in 0..120 {
            physics.step();
        }
        let centre = physics
            .world
            .bodies
            .get(under)
            .map(|body| body.center_of_mass())
            .expect("the box");
        let centre = [centre.x, centre.y, centre.z];
        let resting = physics.resting_on(under, centre);
        let weight = TOP_KG * GRAVITY_MPS2;
        assert!(
            (resting.force[1] + weight).abs() < 0.01 * weight,
            "{resting:?}"
        );
        assert!(
            resting.force[0].abs() < 0.01 * weight && resting.force[2].abs() < 0.01 * weight,
            "{resting:?}"
        );
        // Its moment about the box's centre: the arm of 0.3 m along x under the weight.
        let moment = -0.3 * weight;
        assert!(
            (resting.torque[2] - moment).abs() < 0.02 * moment.abs(),
            "{resting:?}"
        );
        let gravity = [0.0, -GRAVITY_MPS2, 0.0];
        assert!((resting.weighs_kg(gravity) - TOP_KG).abs() < 0.01 * TOP_KG);
        // The same on every run, to the bit.
        assert_eq!(physics.resting_on(under, centre), resting);
        // The cube on top is held up by the box: a force that lifts weighs nothing.
        let lifted = physics.resting_on(top, [0.3, 1.5, 0.0]);
        assert!(lifted.force[1] > 0.99 * weight, "{lifted:?}");
        assert_eq!(lifted.weighs_kg(gravity), 0.0);
        assert_eq!(lifted.weighs_kg([0.0; 3]), 0.0, "no gravity, no weight");
        // Bolted on, the cube is carried as mass, not as a load.
        bolted(
            &mut physics,
            ON_TOP,
            Some(BOX),
            [-0.3, -0.5, 0.0],
            Some([0.0, 0.5, 0.0]),
        );
        assert_eq!(physics.resting_on(under, centre), quiet);
    }

    #[test]
    fn a_chassis_carries_itself_alone_while_no_joint_holds_a_body_to_it() {
        // A cube moving and turning, a free cube beside it and a third held to the world:
        // each is carried as it stands, to the bit, with nothing jointed to it.
        let other = EntityId(3);
        let to_the_world = EntityId(4);
        let mut physics = Physics::new();
        cube(
            &mut physics,
            BOX,
            [0.0, 5.0, 0.0],
            10.0,
            Velocity {
                linear: [1.0, 0.0, 0.0],
                angular: [0.0, 0.5, 0.0],
            },
        );
        cube(&mut physics, other, [0.0, 5.0, 3.0], 30.0, Velocity::ZERO);
        cube(
            &mut physics,
            to_the_world,
            [0.0, 5.0, -3.0],
            5.0,
            Velocity::ZERO,
        );
        bolted(
            &mut physics,
            to_the_world,
            None,
            [0.5, 0.5, 0.0],
            Some([0.5, 5.5, -3.0]),
        );
        for id in [BOX, other, to_the_world] {
            let handle = handle_of(&physics, id);
            let carried = physics.carried_of(handle).expect("carried");
            assert!(!carried.jointed, "{id}");
            assert_eq!(
                physics.carried_bodies(handle),
                vec![handle],
                "{id}: nothing to walk"
            );
            let body = physics.world.bodies.get(handle).expect("the body");
            let stood = stood_of(body).expect("stood").0;
            assert_eq!(
                stood_carried(body, &carried, None, [0.0; 3]),
                Some(stood),
                "{id}"
            );
            assert_eq!(carried.mass_kg, body.mass(), "{id}");
            let centre = body.center_of_mass();
            assert_eq!(carried.centre, [centre.x, centre.y, centre.z], "{id}");
            assert_eq!(stood.offset, [0.0; 3], "{id}");
            // Its inertia is the inverse of its own inverse, and its inverse that again.
            let own = body.mass_properties().effective_world_inv_inertia;
            assert_eq!(
                carried.inverse_inertia,
                [
                    [own.m11, own.m12, own.m13],
                    [own.m12, own.m22, own.m23],
                    [own.m13, own.m23, own.m33]
                ],
                "{id}"
            );
            for r in 0..3 {
                for c in 0..3 {
                    let product: f64 = (0..3)
                        .map(|k| carried.inertia[r][k] * carried.inverse_inertia[k][c])
                        .sum();
                    assert!(
                        near(product, f64::from(u8::from(r == c))),
                        "{id}: ({r}, {c})"
                    );
                }
            }
        }
    }

    #[test]
    fn a_chassis_carries_the_body_jointed_to_it_with_its_mass_its_centre_and_its_inertia() {
        // A chassis of 10 kg moving along x and turning about y, a bed of 30 kg bolted 3 m
        // behind it. Together: 40 kg, a quarter of the way from the chassis to the bed; the
        // inertia of each cube about its own centre (a metre cube: a sixth of its mass) and
        // its mass at its arm from the centre of both.
        let (physics, bed) = chassis_and_bed(
            3.0,
            Velocity {
                linear: [1.0, 0.0, 0.0],
                angular: [0.0, 0.5, 0.0],
            },
        );
        let handle = handle_of(&physics, BOX);
        let members = physics.carried_bodies(handle);
        assert_eq!(members.len(), 2, "the chassis and the bed");
        assert!(members.contains(&handle_of(&physics, bed)));
        let carried = physics.carried_of(handle).expect("carried");
        assert!(carried.jointed);
        assert!(near(carried.mass_kg, 40.0), "{}", carried.mass_kg);
        for (got, want) in carried.centre.into_iter().zip([0.0, 5.0, 2.25]) {
            assert!(near(got, want), "{:?} against [0, 5, 2.25]", carried.centre);
        }
        let pitch = 10.0 / 6.0 + 10.0 * (2.25 * 2.25) + 30.0 / 6.0 + 30.0 * (0.75 * 0.75);
        let yaw = 40.0 / 6.0;
        let want = [[pitch, 0.0, 0.0], [0.0, pitch, 0.0], [0.0, 0.0, yaw]];
        for (got, want) in carried
            .inertia
            .into_iter()
            .flatten()
            .zip(want.into_iter().flatten())
        {
            assert!(near(got, want), "{:?} against {want:?}", carried.inertia);
        }
        for r in 0..3 {
            for c in 0..3 {
                let product: f64 = (0..3)
                    .map(|k| carried.inertia[r][k] * carried.inverse_inertia[k][c])
                    .sum();
                assert!(
                    near(product, f64::from(u8::from(r == c))),
                    "({r}, {c}): {product}"
                );
            }
        }
        // What the wheel model takes: all of that, moving as the chassis makes the carried
        // centre move, `v + w x r`: (1, 0, 0) + (0, 0.5, 0) x (0, 0, 2.25) = (2.125, 0, 0);
        // and the body's own centre from the copy's, in the body's frame: 2.25 m ahead.
        let body = physics.world.bodies.get(handle).expect("the chassis");
        let stood = stood_carried(body, &carried, None, [0.0; 3]).expect("stood");
        assert_eq!(stood.position, carried.centre);
        assert_eq!(stood.mass, carried.mass_kg);
        assert_eq!(stood.inverse_inertia, carried.inverse_inertia);
        for (got, want) in stood.velocity.into_iter().zip([2.125, 0.0, 0.0]) {
            assert!(
                near(got, want),
                "{:?} against [2.125, 0, 0]",
                stood.velocity
            );
        }
        for (got, want) in stood.offset.into_iter().zip([0.0, 0.0, -2.25]) {
            assert!(near(got, want), "{:?} against [0, 0, -2.25]", stood.offset);
        }
        for (got, want) in stood.rotation.into_iter().zip([0.0, 0.0, 0.0, 1.0]) {
            assert!(near(got, want), "{:?}", stood.rotation);
        }
        for (got, want) in stood.angular.into_iter().zip([0.0, 0.5, 0.0]) {
            assert!(near(got, want), "{:?}", stood.angular);
        }
    }

    #[test]
    fn how_a_chassis_with_a_jointed_body_went_is_in_the_hash_and_in_a_copy() {
        // A cart with a mast on a hinge: once stepped it knows how it went.
        let mut document: serde_json::Value = serde_json::from_str(
            &gamecraft_world::World::new("cart", 1)
                .to_json()
                .expect("a document"),
        )
        .expect("JSON");
        document["next_entity_id"] = serde_json::json!(3);
        document["terrain"] = serde_json::json!({"size_m": 16.0, "cell_m": 2.0,
            "source": {"kind": "flat", "height_m": 0.0}});
        let wheels: Vec<serde_json::Value> = [[-1.0, -1.0], [1.0, -1.0], [-1.0, 1.0], [1.0, 1.0]]
            .map(|[x, z]| serde_json::json!({"position": [x, 0.3, z], "radius_m": 0.4}))
            .to_vec();
        document["entities"] = serde_json::json!([
            {"id": 1, "name": "Cart", "position": [0.0, 0.5, 0.0], "components": [
                {"type": "shape", "kind": "box", "size": [1.6, 0.6, 2.4]},
                {"type": "body", "mass_kg": 1000.0},
                {"type": "vehicle", "wheels": wheels}]},
            {"id": 2, "name": "Mast", "position": [0.0, 1.2, 0.0], "components": [
                {"type": "shape", "kind": "box", "size": [0.2, 2.0, 0.2]},
                {"type": "body", "mass_kg": 100.0},
                {"type": "joint", "kind": "revolute", "other": 1, "axis": [1.0, 0.0, 0.0],
                 "anchor": [0.0, 0.0, 0.0], "other_anchor": [0.0, 0.7, 0.0]}]}
        ]);
        let world =
            gamecraft_world::World::from_json(&document.to_string()).expect("a valid world");
        let mut sim = crate::Sim::new(world).expect("a simulation");
        sim.step(2);
        let mut physics = sim.physics().clone();
        let cart = EntityId(1);
        let went = physics.vehicles[&cart].went.expect("how the cart went");
        let hash = |physics: &Physics| {
            let mut hasher = StateHasher::new();
            physics.write_state(&mut hasher);
            hasher.finish()
        };
        let mut seen = vec![hash(&physics)];
        for part in 0..4 {
            let mut other = went;
            let vector = match part {
                0 => &mut other.going,
                1 => &mut other.turning,
                2 => &mut other.force,
                _ => &mut other.torque,
            };
            vector[2] += 1.0;
            physics.vehicles.get_mut(&cart).expect("the cart").went = Some(other);
            let now = hash(&physics);
            assert!(!seen.contains(&now), "part {part} is not in the hash");
            assert_eq!(hash(&physics.clone()), now, "part {part} is not in a copy");
            seen.push(now);
        }
    }

    #[test]
    fn the_walk_follows_a_chain_to_its_cap_counts_each_body_once_and_stops_where_told() {
        // Forty cubes of a kilogram in a row along x, each bolted to the one before. The
        // first carries the next ACTUATOR_CHAIN_MAX, and no further.
        let mut physics = Physics::new();
        for n in 0u64..40 {
            let id = EntityId(10 + n);
            cube(&mut physics, id, [n as f64, 5.0, 0.0], 1.0, Velocity::ZERO);
            if n > 0 {
                bolted(
                    &mut physics,
                    id,
                    Some(EntityId(9 + n)),
                    [-0.5, 0.0, 0.0],
                    Some([0.5, 0.0, 0.0]),
                );
            }
        }
        let first = handle_of(&physics, EntityId(10));
        let cap = gamecraft_world::limits::ACTUATOR_CHAIN_MAX;
        let chain = physics.carried_of(first).expect("carried");
        assert!(chain.jointed);
        assert!(near(chain.mass_kg, 1.0 + cap as f64), "{}", chain.mass_kg);
        let count = cap as f64 + 1.0;
        let mean = (0..=cap).map(|n| n as f64).sum::<f64>() / count;
        assert!(
            near(chain.centre[0], mean),
            "{} against {mean}",
            chain.centre[0]
        );
        assert_eq!(physics.carried_bodies(first).len(), cap + 1);
        // The walk itself, told where to stop: the fourth cube ends it, and is not carried.
        let fourth = handle_of(&physics, EntityId(13));
        let joints = &physics.world.impulse_joints;
        let bodies = &physics.world.bodies;
        let stopped = Physics::walked(first, joints, bodies, &HashSet::from([fourth]));
        assert_eq!(stopped.len(), 3, "{stopped:?}");
        for (got, n) in stopped.iter().zip(10..13) {
            assert_eq!(*got, handle_of(&physics, EntityId(n)), "{stopped:?}");
        }
        // Nothing stopped: the whole reach.
        let all = Physics::walked(first, joints, bodies, &HashSet::new());
        assert_eq!(all.len(), cap + 1, "{all:?}");
        // The row closed into a ring: a cycle, and every body still once. No cube is further
        // from the first than twenty joints now, so all forty are carried.
        bolted(
            &mut physics,
            EntityId(10),
            Some(EntityId(49)),
            [-0.5, 0.0, 0.0],
            Some([0.5, 0.0, 0.0]),
        );
        let ring = physics.carried_of(first).expect("carried");
        assert!(near(ring.mass_kg, 40.0), "{}", ring.mass_kg);
        assert_eq!(physics.carried_bodies(first).len(), 40);
    }

    #[test]
    fn a_joint_that_is_switched_off_carries_nothing() {
        let (mut physics, bed) = chassis_and_bed(3.0, Velocity::ZERO);
        let first = handle_of(&physics, BOX);
        assert!(physics.carried_of(first).expect("carried").jointed);
        let joint = physics.joints.get(&bed).copied().expect("the joint");
        physics
            .world
            .impulse_joints
            .get_mut(joint, false)
            .expect("the joint in the library")
            .data
            .set_enabled(false);
        let carried = physics.carried_of(first).expect("carried");
        assert!(!carried.jointed);
        assert!(near(carried.mass_kg, 10.0), "{}", carried.mass_kg);
        assert_eq!(physics.carried_bodies(first), vec![first]);
    }

    /// A car of 1200 kg on four wheels that each carry a quarter of its weight on a slope of
    /// `slope_deg`, on ground that leaves its tyres `friction`: where its wheels stand, and
    /// what pulls it (its weight).
    fn on_a_slope(slope_deg: f64, friction: f64) -> (Vec<Footing>, [f64; 3]) {
        use gamecraft_math::Portable;
        let angle = deg_to_rad(slope_deg);
        let normal = [0.0, angle.pcos(), angle.psin()];
        let load_n = 1200.0 * GRAVITY_MPS2 * angle.pcos() / 4.0;
        let standing = vec![
            Footing {
                load_n,
                normal,
                friction,
            };
            4
        ];
        let pull = scale([0.0, -GRAVITY_MPS2, 0.0], 1200.0);
        (standing, pull)
    }

    #[test]
    fn locked_tyres_hold_while_what_pulls_is_no_more_than_what_they_give() {
        use gamecraft_math::{Portable, rad_to_deg};
        let up = [0.0, 1.0, 0.0];
        // On the flat nothing pulls along the ground, whatever the tyres.
        let (standing, pull) = on_a_slope(0.0, 0.1);
        assert!(locked_tyres_hold(pull, &standing, up));
        // Under the angle whose tangent is the tyres' friction a slope holds, just under it
        // too; just over it, on dry ground, on gravel and on ice alike, it does not.
        for friction in [1.0, 0.6, 0.1] {
            let angle = rad_to_deg(friction.patan());
            let (standing, pull) = on_a_slope(0.99 * angle, friction);
            assert!(
                locked_tyres_hold(pull, &standing, up),
                "{friction} at {} degrees",
                0.99 * angle
            );
            let (standing, pull) = on_a_slope(1.01 * angle, friction);
            assert!(
                !locked_tyres_hold(pull, &standing, up),
                "{friction} at {} degrees",
                1.01 * angle
            );
        }
        // Two wheels on ice and two on dry ground: what the four give together.
        for slope_deg in [20.0, 35.0] {
            let (mut standing, pull) = on_a_slope(slope_deg, 1.0);
            for wheel in &mut standing[..2] {
                wheel.friction = 0.1;
            }
            assert_eq!(
                locked_tyres_hold(pull, &standing, up),
                slope_deg < 28.8,
                "half on ice at {slope_deg} degrees"
            );
        }
        // A wheel that carries nothing gives nothing: on a slope a fourth of the grip is
        // the difference for tyres of 0.2.
        let (standing, pull) = on_a_slope(10.0, 0.2);
        assert!(locked_tyres_hold(pull, &standing, up));
        let (mut standing, pull) = on_a_slope(10.0, 0.2);
        standing[3].load_n = 0.0;
        assert!(!locked_tyres_hold(pull, &standing, up));
        // A push along the ground pulls with gravity, and one into the ground does not.
        let (standing, _) = on_a_slope(0.0, 1.0);
        let push = |force: [f64; 3]| {
            locked_tyres_hold(
                add([0.0, -1200.0 * GRAVITY_MPS2, 0.0], force),
                &standing,
                up,
            )
        };
        assert!(push([10_000.0, 0.0, 0.0]), "under the tyres' grip");
        assert!(!push([13_000.0, 0.0, 0.0]), "over it");
        assert!(push([0.0, -50_000.0, 0.0]), "pressed into the ground");
        // Nothing carried yet: the body's own up stands for the ground.
        let (mut standing, pull) = on_a_slope(10.0, 1.0);
        for wheel in &mut standing {
            wheel.load_n = 0.0;
        }
        assert!(!locked_tyres_hold(pull, &standing, standing[0].normal));
        assert!(locked_tyres_hold(pull, &standing, up));
        // What is not finite holds nothing.
        let (standing, _) = on_a_slope(0.0, 1.0);
        assert!(!locked_tyres_hold([f64::NAN, 0.0, 0.0], &standing, up));
        let (mut standing, pull) = on_a_slope(0.0, 1.0);
        standing[0].friction = f64::NAN;
        assert!(!locked_tyres_hold(pull, &standing, up));
        assert!(!locked_tyres_hold(pull, &[], [0.0; 3]));
    }

    #[test]
    fn what_holds_a_point_back_slows_it_and_never_turns_it_round() {
        // A cube of 1 kg in the air at 2 m/s along x, held back at its middle: with 6 N it
        // loses 0.1 m/s a tick; with far more than stops it, it stops and stays so.
        let held = |most_n: f64| -> Vec<f64> {
            let mut physics = floor_and_cube(49.5);
            let thrown = Velocity {
                linear: [2.0, 0.0, 0.0],
                angular: [0.0; 3],
            };
            physics.set_velocity(BOX, thrown).expect("a velocity");
            (0..5)
                .map(|_| {
                    let middle = physics.pose(BOX).expect("the box").position;
                    physics
                        .resist_at(BOX, [3.0, 0.0, 0.0], most_n, middle)
                        .expect("a hold");
                    physics.step();
                    physics.velocity(BOX).expect("the box").linear[0]
                })
                .collect()
        };
        for (tick, speed) in (1..).zip(held(6.0)) {
            assert!(
                (speed - (2.0 - 0.1 * f64::from(tick))).abs() < 1e-6,
                "{speed}"
            );
        }
        for speed in held(1.0e9) {
            assert!(speed.abs() < 1e-3, "{speed}");
        }
        let mut physics = floor_and_cube(49.5);
        let at = [0.0, 50.0, 0.0];
        for (way, most_n, point) in [
            ([0.0; 3], 1.0, at),
            ([f64::NAN, 0.0, 0.0], 1.0, at),
            ([1.0, 0.0, 0.0], 0.0, at),
            ([1.0, 0.0, 0.0], f64::INFINITY, at),
            ([1.0, 0.0, 0.0], 1.0, [f64::NAN, 0.0, 0.0]),
        ] {
            assert!(physics.resist_at(BOX, way, most_n, point).is_err());
        }
    }

    #[test]
    fn a_point_that_is_borne_goes_no_lower_and_is_free_to_rise() {
        // The cube in the air, let go at rest, thrown down and thrown up, for a second.
        for (thrown, rises) in [(0.0, false), (-3.0, false), (3.0, true)] {
            let mut physics = floor_and_cube(49.5);
            let velocity = Velocity {
                linear: [0.0, thrown, 0.0],
                angular: [0.0; 3],
            };
            physics.set_velocity(BOX, velocity).expect("a velocity");
            let from = physics.pose(BOX).expect("the box").position[1];
            let mut highest = from;
            for _ in 0..60 {
                let middle = physics.pose(BOX).expect("the box").position;
                physics.bear_at(BOX, middle).expect("a hold");
                physics.step();
                let y = physics.pose(BOX).expect("the box").position[1];
                assert!(y > middle[1] - 1e-3, "it sank from {} to {y}", middle[1]);
                highest = highest.max(y);
            }
            // Thrown up at 3 m/s it rises 3 squared over twice gravity, and stays there.
            let rise = if rises { 9.0 / (2.0 * 9.81) } else { 0.0 };
            assert!((highest - from - rise).abs() < 0.03, "{thrown}: {highest}");
            let end = physics.pose(BOX).expect("the box").position[1];
            assert!((end - highest).abs() < 0.01, "{thrown}: {end}");
        }
        let mut physics = floor_and_cube(49.5);
        assert!(physics.bear_at(BOX, [f64::NAN, 0.0, 0.0]).is_err());
    }
}
