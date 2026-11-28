//! The physics adapter: the rigid-body library behind one type (AGENTS.md rule 19,
//! `docs/design/physics.md`).
//!
//! This is the only file of the workspace that names the library, `rapier3d_f64`, as only
//! `gamecraft-render` names VisionCraft's renderer. Everything it offers is in the engine's
//! terms: a body belongs to an [`EntityId`], a pose is metres and a unit quaternion, a step is
//! a tick ([`DT`] in [`SUBSTEPS`] substeps), and a refusal is a [`SimError`] sentence. Nothing
//! of the simulation uses it yet (step 1 of the migration plan in `design/physics.md`): the
//! physics scenario of `gamecraft-wasmcheck` does, and the steps to come grow it.
//!
//! # The fence
//!
//! The library is not written under the golden rules: a lookup by a stale handle panics, a
//! triangle that names a vertex which does not exist is indexed without a check, and a number
//! that is not finite spreads to whatever the body touches. So nothing reaches it unchecked:
//!
//! - every number is finite before it enters; a rotation is a unit quaternion; a size and a
//!   mass are greater than 0; a speed is at most [`MAX_SPEED_MPS`] and [`MAX_ANGULAR_SPEED_RADPS`]
//!   (the library clamps every substep to them, so a faster request is refused, not cut);
//! - bodies are kept in a `BTreeMap` keyed by entity and found with `get`: an entity without
//!   a body is [`SimError::NoBody`], never a panic;
//! - a triangle mesh is checked before it is handed over (every triangle names three vertices
//!   that exist), and a world holds at most [`MAX_MESH_TRIANGLES`] triangles in a mesh and
//!   [`MAX_BODIES`] bodies, so nothing is allocated by a count nobody checked.
//!
//! What the fence does not do yet: a body whose state stops being finite is disabled by the
//! library itself (its `Quarantine`), and [`Physics::pose`] returns what the library then
//! keeps, finite or not. The step that copies poses into the world (step 4 of the plan) checks
//! them there, as `Sim` never writes a non-finite number into a world.

use std::collections::BTreeMap;

use gamecraft_math::StateHasher;
use gamecraft_world::EntityId;
use gamecraft_world::limits::MAX_COORDINATE_M;
use rapier::dynamics::{RigidBody, RigidBodyBuilder, RigidBodyHandle};
use rapier::geometry::{ColliderBuilder, ColliderHandle};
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

/// The components of a vector, then a quaternion's `w`, for the sentences.
const COMPONENTS: [&str; 4] = ["x", "y", "z", "w"];

/// Where a body is and how it is turned: its position in metres on the world axes (Y up)
/// and its rotation as a unit quaternion `(x, y, z, w)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// The position, metres.
    pub position: [f64; 3],
    /// The unit rotation `(x, y, z, w)`; `(0, 0, 0, 1)` is no rotation.
    pub rotation: [f64; 4],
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
}

/// The surface of a collider: how it grips and how it bounces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    /// Coulomb friction, 0 (no grip) or more; 0.5 is a common value.
    pub friction: f64,
    /// Restitution, from 0 (no bounce) to 1 (bounces back to where it fell from).
    pub restitution: f64,
}

/// A rigid-body world: the library's sets behind entity ids.
///
/// Bodies are created for an [`EntityId`], kept in a `BTreeMap` and read back by it. Nothing
/// of the library shows in what this type offers, so a new version of it, or another library,
/// changes this file only.
pub struct Physics {
    world: PhysicsWorld,
    /// Every body, fixed and dynamic, by the entity it belongs to: id order when read.
    bodies: BTreeMap<EntityId, RigidBodyHandle>,
    /// Every ground, a fixed triangle mesh that is nobody's collider, by entity.
    grounds: BTreeMap<EntityId, ColliderHandle>,
}

impl Default for Physics {
    fn default() -> Self {
        Self::new()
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
            grounds: BTreeMap::new(),
        }
    }

    /// A fixed cuboid for entity `id`: `half_extents` in metres, at `pose`. It never moves,
    /// and dynamic bodies land on it and slide along it.
    pub fn add_fixed_cuboid(
        &mut self,
        id: EntityId,
        pose: Pose,
        half_extents: [f64; 3],
        material: Material,
    ) -> Result<(), SimError> {
        let half_extents = check_half_extents(id, half_extents)?;
        let [hx, hy, hz] = half_extents;
        let collider = ColliderBuilder::cuboid(hx, hy, hz);
        self.add_shape(
            id,
            pose,
            collider,
            cuboid_volume(half_extents),
            None,
            material,
        )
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
        let half_extents = check_half_extents(id, half_extents)?;
        let [hx, hy, hz] = half_extents;
        let collider = ColliderBuilder::cuboid(hx, hy, hz);
        self.add_shape(
            id,
            pose,
            collider,
            cuboid_volume(half_extents),
            Some((mass_kg, velocity)),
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
        let radius = check_radius(id, radius)?;
        let collider = ColliderBuilder::ball(radius);
        self.add_shape(
            id,
            pose,
            collider,
            ball_volume(radius),
            Some((mass_kg, velocity)),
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

    /// Advances the world by one tick: [`DT`] seconds in [`SUBSTEPS`] substeps.
    pub fn step(&mut self) {
        self.world.step();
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

    /// Checks everything about a new body, then inserts `collider` on a body for `id`: a
    /// fixed one, or with `dynamic` a dynamic one of that mass, starting with that velocity.
    /// Nothing is inserted until everything checked out.
    fn add_shape(
        &mut self,
        id: EntityId,
        pose: Pose,
        collider: ColliderBuilder,
        volume_m3: f64,
        dynamic: Option<(f64, Velocity)>,
        material: Material,
    ) -> Result<(), SimError> {
        self.check_new(id)?;
        let pose = check_pose(id, pose)?;
        let material = check_material(id, material)?;
        let mut collider = collider
            .friction(material.friction)
            .restitution(material.restitution);
        let body = match dynamic {
            None => fixed_body(pose),
            Some((mass_kg, velocity)) => {
                let mass_kg = check_mass(id, mass_kg)?;
                let velocity = check_velocity(id, velocity)?;
                let density = mass_kg / volume_m3;
                if !density.is_finite() {
                    return Err(SimError::BadInput(format!(
                        "the mass of entity {id} over the volume of its shape is not a finite density ({mass_kg} kg over {volume_m3} m3); give a mass the shape can carry"
                    )));
                }
                collider = collider.density(density);
                dynamic_body(pose, velocity)
            }
        };
        let (handle, _) = self.world.insert(body, collider);
        self.bodies.insert(id, handle);
        Ok(())
    }

    /// Whether entity `id` may get a body: it has none, and the world is not full.
    fn check_new(&self, id: EntityId) -> Result<(), SimError> {
        if self.bodies.contains_key(&id) || self.grounds.contains_key(&id) {
            return Err(SimError::BadInput(format!(
                "entity {id} already has a body in the physics world; give another entity"
            )));
        }
        if self.bodies.len() + self.grounds.len() >= MAX_BODIES {
            return Err(SimError::BadInput(format!(
                "the physics world already holds {MAX_BODIES} bodies, the most it holds, so entity {id} cannot get one; give fewer bodies"
            )));
        }
        Ok(())
    }

    /// The body of entity `id`.
    fn body(&self, id: EntityId) -> Result<&RigidBody, SimError> {
        let handle = self.bodies.get(&id).ok_or(SimError::NoBody(id))?;
        self.world.bodies.get(*handle).ok_or(SimError::NoBody(id))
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
    if !radius.is_finite() {
        return Err(not_finite(
            id,
            "radius",
            radius,
            "the ball's radius in metres",
        ));
    }
    if radius <= 0.0 {
        return Err(SimError::BadInput(format!(
            "the radius of entity {id} is {radius} m, and it must be greater than 0; give the ball's radius in metres"
        )));
    }
    if radius > MAX_COORDINATE_M {
        return Err(SimError::BadInput(format!(
            "the radius of entity {id} is {radius} m, and nothing in a world is larger than {MAX_COORDINATE_M} m; give a smaller ball"
        )));
    }
    Ok(radius)
}

/// The mass of a body: a finite number of kilograms, greater than 0.
fn check_mass(id: EntityId, mass_kg: f64) -> Result<f64, SimError> {
    if !mass_kg.is_finite() {
        return Err(not_finite(
            id,
            "mass",
            mass_kg,
            "the body's mass in kilograms",
        ));
    }
    if mass_kg <= 0.0 {
        return Err(SimError::BadInput(format!(
            "the mass of entity {id} is {mass_kg} kg, and it must be greater than 0; give the body's mass in kilograms"
        )));
    }
    Ok(mass_kg)
}

/// The velocity a body may start with: every number finite, and neither speed above what the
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

/// The volume of a cuboid of half extents `half`, in cubic metres: the library's own sum, in
/// its order, so that a body of the volume's mass is the body the physics spike stepped.
fn cuboid_volume(half: [f64; 3]) -> f64 {
    let [hx, hy, hz] = half;
    hx * hy * hz * 8.0
}

/// The volume of a ball of `radius`, in cubic metres: the library's own sum, in its order.
fn ball_volume(radius: f64) -> f64 {
    core::f64::consts::PI * radius * radius * radius * 4.0 / 3.0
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
}
