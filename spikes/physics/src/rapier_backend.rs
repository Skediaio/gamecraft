//! Rapier as the backend: `rapier3d` (f32) or `rapier3d-f64`, with or without the
//! `enhanced-determinism` feature, one world of a [`Scene`].

use crate::rapier;
use rapier::dynamics::RigidBodyBuilder;
use rapier::geometry::{ColliderBuilder, PairContacts};
use rapier::math::{Real, Rotation, Vector};
use rapier::pipeline::PhysicsWorld;

use crate::backend::{Backend, BodyState, Penetration};
use crate::scene::{Mesh, Scene};

/// The scalar of the build: `f32` or `f64`, Rapier's `Real`.
trait Scalar: Copy {
    /// Its name.
    const NAME: &'static str;
    /// The nearest scalar to an f64.
    fn from_f64(v: f64) -> Self;
    /// The bit pattern, zero-extended.
    fn bits(self) -> u64;
    /// The same number as an f64.
    fn to_f64(self) -> f64;
}

impl Scalar for f32 {
    const NAME: &'static str = "f32";
    fn from_f64(v: f64) -> Self {
        v as f32
    }
    fn bits(self) -> u64 {
        self.to_bits() as u64
    }
    fn to_f64(self) -> f64 {
        f64::from(self)
    }
}

impl Scalar for f64 {
    const NAME: &'static str = "f64";
    fn from_f64(v: f64) -> Self {
        v
    }
    fn bits(self) -> u64 {
        self.to_bits()
    }
    fn to_f64(self) -> f64 {
        self
    }
}

/// One Rapier world of a scene.
pub struct Rapier {
    world: PhysicsWorld,
}

fn vec3(x: f64, y: f64, z: f64) -> Vector {
    Vector::new(Real::from_f64(x), Real::from_f64(y), Real::from_f64(z))
}

fn rotation(q: [f64; 4]) -> Rotation {
    Rotation::from_xyzw(
        Real::from_f64(q[0]),
        Real::from_f64(q[1]),
        Real::from_f64(q[2]),
        Real::from_f64(q[3]),
    )
}

fn mesh_collider(mesh: &Mesh) -> Result<rapier::geometry::Collider, String> {
    let vertices: Vec<Vector> = mesh
        .vertices
        .iter()
        .map(|v| vec3(v[0], v[1], v[2]))
        .collect();
    let indices: Vec<[u32; 3]> = mesh.triangles.clone();
    ColliderBuilder::trimesh(vertices, indices)
        .map(|builder| builder.build())
        .map_err(|e| format!("the ground trimesh was refused: {e:?}"))
}

impl Backend for Rapier {
    const LIBRARY: &'static str = if cfg!(feature = "rapier-f64") {
        "rapier3d-f64"
    } else {
        "rapier3d"
    };
    const SCALAR: &'static str = Real::NAME;
    /// `enhanced-determinism` (the `strict` feature) or nothing: then the platform's own
    /// transcendental functions serve.
    const DETERMINISM: &'static str = if cfg!(feature = "strict") {
        "enhanced-determinism"
    } else {
        "default"
    };
    /// Rapier's default: four solver iterations, each a substep.
    const SUBSTEPS: u32 = 4;

    fn version() -> &'static str {
        rapier::VERSION
    }

    fn build(scene: &Scene) -> Result<Self, String> {
        let mut world = PhysicsWorld::new();
        world.integration_parameters.dt = Real::from_f64(1.0 / crate::TICK_HZ);
        world.insert_collider(mesh_collider(&scene.ground)?, None);
        for obstacle in &scene.obstacles {
            let mut body = RigidBodyBuilder::fixed()
                .translation(vec3(
                    obstacle.position[0],
                    obstacle.position[1],
                    obstacle.position[2],
                ))
                .build();
            body.set_rotation(rotation(obstacle.rotation), false);
            let [hx, hy, hz] = obstacle.half;
            world.insert(
                body,
                ColliderBuilder::cuboid(Real::from_f64(hx), Real::from_f64(hy), Real::from_f64(hz))
                    .friction(Real::from_f64(obstacle.friction)),
            );
        }
        for spec in &scene.boxes {
            let mut body = RigidBodyBuilder::dynamic()
                .translation(vec3(spec.position[0], spec.position[1], spec.position[2]))
                .linvel(vec3(spec.linvel[0], spec.linvel[1], spec.linvel[2]))
                .angvel(vec3(spec.angvel[0], spec.angvel[1], spec.angvel[2]))
                .build();
            body.set_rotation(rotation(spec.rotation), false);
            let [hx, hy, hz] = spec.half;
            world.insert(
                body,
                ColliderBuilder::cuboid(Real::from_f64(hx), Real::from_f64(hy), Real::from_f64(hz))
                    .friction(Real::from_f64(spec.friction))
                    .restitution(Real::from_f64(spec.restitution)),
            );
        }
        Ok(Rapier { world })
    }

    fn step(&mut self) {
        self.world.step();
    }

    fn bodies(&self) -> Vec<BodyState> {
        let mut rows: Vec<(u64, &rapier::dynamics::RigidBody)> = self
            .world
            .bodies
            .iter()
            .filter(|(_, body)| body.is_dynamic())
            .map(|(handle, body)| (u64::from(handle.into_raw_parts().0), body))
            .collect();
        rows.sort_by_key(|(index, _)| *index);
        rows.iter()
            .map(|(index, body)| {
                let t = body.translation();
                let q = body.rotation();
                let (lin, ang) = (body.linvel(), body.angvel());
                BodyState {
                    index: *index,
                    pose: [t.x, t.y, t.z, q.x, q.y, q.z, q.w].map(Scalar::bits),
                    velocity: [lin.x, lin.y, lin.z, ang.x, ang.y, ang.z].map(Scalar::bits),
                    sleeping: body.is_sleeping(),
                    speed_mps: (lin.x.to_f64() * lin.x.to_f64()
                        + lin.y.to_f64() * lin.y.to_f64()
                        + lin.z.to_f64() * lin.z.to_f64())
                    .sqrt(),
                }
            })
            .collect()
    }

    fn penetration(&self) -> Option<Penetration> {
        let mut out = Penetration {
            pairs: 0,
            contacts: 0,
            max_m: 0.0,
            mean_m: 0.0,
        };
        let (mut sum, mut penetrating) = (0.0, 0u64);
        for pair in self.world.contact_pairs() {
            out.pairs += 1;
            if let PairContacts::Rigid(rigid) = &pair.contacts {
                for manifold in &rigid.manifolds {
                    for point in &manifold.points {
                        out.contacts += 1;
                        let dist = point.dist.to_f64();
                        if dist < 0.0 {
                            sum += -dist;
                            penetrating += 1;
                            out.max_m = out.max_m.max(-dist);
                        }
                    }
                }
            }
        }
        if penetrating > 0 {
            out.mean_m = sum / penetrating as f64;
        }
        Some(out)
    }
}
