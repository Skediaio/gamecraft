//! Box3D as the backend: `box3d-rust`, the pure-Rust port of Erin Catto's Box3D, in f32 or in
//! its large-world mode (`double-precision`: positions in f64, the rest in f32).
//!
//! The crate is a direct mirror of the C API: free functions, defs filled in by hand.

use box3d_rust::body::{
    body_get_angular_velocity, body_get_linear_velocity, body_get_transform, body_is_awake,
    create_body,
};
use box3d_rust::hull::make_box_hull;
use box3d_rust::id::BodyId;
use box3d_rust::math_functions::{Pos, Quat, VEC3_ONE, Vec3};
use box3d_rust::mesh::{MeshDef, create_mesh};
use box3d_rust::shape::{create_hull_shape, create_mesh_shape};
use box3d_rust::types::{BodyType, default_body_def, default_shape_def, default_world_def};
use box3d_rust::world::World;

use crate::backend::{Backend, BodyState, Penetration};
use crate::scene::Scene;

/// The bits of a position: f32, or f64 in the large-world mode.
trait Bits: Copy {
    fn bits(self) -> u64;
}

impl Bits for f32 {
    fn bits(self) -> u64 {
        self.to_bits() as u64
    }
}

impl Bits for f64 {
    fn bits(self) -> u64 {
        self.to_bits()
    }
}

/// One Box3D world of a scene.
pub struct Box3d {
    world: World,
    ids: Vec<BodyId>,
}

fn vec3(v: [f64; 3]) -> Vec3 {
    Vec3 {
        x: v[0] as f32,
        y: v[1] as f32,
        z: v[2] as f32,
    }
}

#[cfg(not(feature = "double"))]
fn pos(v: [f64; 3]) -> Pos {
    vec3(v)
}

#[cfg(feature = "double")]
fn pos(v: [f64; 3]) -> Pos {
    Pos {
        x: v[0],
        y: v[1],
        z: v[2],
    }
}

fn rotation(q: [f64; 4]) -> Quat {
    Quat {
        v: vec3([q[0], q[1], q[2]]),
        s: q[3] as f32,
    }
}

/// A body def of the scene's conventions: the given type, position, rotation and velocities,
/// awake, with sleeping allowed.
fn body_def(
    kind: BodyType,
    position: [f64; 3],
    q: [f64; 4],
    linvel: [f64; 3],
    angvel: [f64; 3],
) -> box3d_rust::types::BodyDef {
    let mut def = default_body_def();
    def.type_ = kind;
    def.position = pos(position);
    def.rotation = rotation(q);
    def.linear_velocity = vec3(linvel);
    def.angular_velocity = vec3(angvel);
    def.enable_sleep = true;
    def.is_awake = true;
    def
}

fn shape_def(friction: f64, restitution: f64) -> box3d_rust::types::ShapeDef {
    let mut def = default_shape_def();
    // Rapier's default density, so a box has the same mass in both backends.
    def.density = 1.0;
    def.base_material.friction = friction as f32;
    def.base_material.restitution = restitution as f32;
    def
}

fn add_box(
    world: &mut World,
    def: &box3d_rust::types::BodyDef,
    shape: &box3d_rust::types::ShapeDef,
    half: [f64; 3],
) -> BodyId {
    let id = create_body(world, def);
    let hull = make_box_hull(half[0] as f32, half[1] as f32, half[2] as f32);
    create_hull_shape(world, id, shape, &hull.base);
    id
}

impl Backend for Box3d {
    const LIBRARY: &'static str = "box3d-rust";
    #[cfg(not(feature = "double"))]
    const SCALAR: &'static str = "f32";
    #[cfg(feature = "double")]
    const SCALAR: &'static str = "f64 positions, f32 rest";
    /// What Box3D's own determinism scenes step with.
    const SUBSTEPS: u32 = 4;
    /// Box3D computes its sines and cosines with its own fixed polynomial approximations, on
    /// every target alike: nothing to switch on.
    const DETERMINISM: &'static str = "own trigonometry";

    fn version() -> &'static str {
        "0.5.0"
    }

    fn build(scene: &Scene) -> Result<Self, String> {
        let mut world_def = default_world_def();
        world_def.gravity = Vec3 {
            x: 0.0,
            y: -9.81,
            z: 0.0,
        };
        let mut world = World::new(&world_def);
        let mut ids = Vec::new();

        let ground = create_body(
            &mut world,
            &body_def(
                BodyType::Static,
                [0.0; 3],
                [0.0, 0.0, 0.0, 1.0],
                [0.0; 3],
                [0.0; 3],
            ),
        );
        let mesh_def = MeshDef {
            vertices: scene.ground.vertices.iter().map(|v| vec3(*v)).collect(),
            indices: scene
                .ground
                .triangles
                .iter()
                .flat_map(|t| t.iter().map(|&i| i as i32))
                .collect(),
            ..Default::default()
        };
        let mesh = create_mesh(&mesh_def, None).ok_or("the ground mesh was refused")?;
        create_mesh_shape(&mut world, ground, &shape_def(0.7, 0.0), &mesh, VEC3_ONE);

        for obstacle in &scene.obstacles {
            let def = body_def(
                BodyType::Static,
                obstacle.position,
                obstacle.rotation,
                [0.0; 3],
                [0.0; 3],
            );
            let shape = shape_def(obstacle.friction, 0.0);
            add_box(&mut world, &def, &shape, obstacle.half);
        }
        for spec in &scene.boxes {
            let def = body_def(
                BodyType::Dynamic,
                spec.position,
                spec.rotation,
                spec.linvel,
                spec.angvel,
            );
            let shape = shape_def(spec.friction, spec.restitution);
            ids.push(add_box(&mut world, &def, &shape, spec.half));
        }
        Ok(Box3d { world, ids })
    }

    fn step(&mut self) {
        self.world.step(
            1.0 / crate::TICK_HZ as f32,
            i32::try_from(Self::SUBSTEPS).unwrap_or(1),
        );
    }

    fn bodies(&self) -> Vec<BodyState> {
        self.ids
            .iter()
            .map(|id| {
                let xf = body_get_transform(&self.world, *id);
                let (lin, ang) = (
                    body_get_linear_velocity(&self.world, *id),
                    body_get_angular_velocity(&self.world, *id),
                );
                BodyState {
                    index: u64::try_from(id.index1.max(1)).unwrap_or(u64::MAX),
                    pose: [
                        xf.p.x.bits(),
                        xf.p.y.bits(),
                        xf.p.z.bits(),
                        xf.q.v.x.bits(),
                        xf.q.v.y.bits(),
                        xf.q.v.z.bits(),
                        xf.q.s.bits(),
                    ],
                    velocity: [
                        lin.x.bits(),
                        lin.y.bits(),
                        lin.z.bits(),
                        ang.x.bits(),
                        ang.y.bits(),
                        ang.z.bits(),
                    ],
                    sleeping: !body_is_awake(&self.world, *id),
                    speed_mps: (f64::from(lin.x) * f64::from(lin.x)
                        + f64::from(lin.y) * f64::from(lin.y)
                        + f64::from(lin.z) * f64::from(lin.z))
                    .sqrt(),
                }
            })
            .collect()
    }

    fn penetration(&self) -> Option<Penetration> {
        None
    }
}
