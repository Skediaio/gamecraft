//! What the parts of a falling body cost, measured before they are built
//! (`docs/design/death.md`, *Cost*): a settling box a tick, a box tested against what is solid,
//! and a mesh wall of 65,536 triangles built, copied and asked. A measurement: run it in a
//! release build with `--ignored --nocapture`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::time::Instant;

use gamecraft_sim::physics::Physics;
use gamecraft_sim::{Dynamic, Groups, Material, Pose, Probe, Shape, Velocity};
use gamecraft_world::{EntityId, TriMesh};

const GROUND: EntityId = EntityId(1);
const WALL: EntityId = EntityId(2);
const MATERIAL: Material = Material {
    friction: 0.8,
    restitution: 0.0,
};
/// The box of the engine's own fall: half its length, thickness and width.
const HALF: [f64; 3] = [0.9, 0.125, 0.3];

fn upright(position: [f64; 3]) -> Pose {
    Pose {
        position,
        rotation: [0.0, 0.0, 0.0, 1.0],
    }
}

/// A sheet of `side` by `side` cells of `cell_m`, waved by `wave_m`: level, or a wall that faces
/// along Z.
fn sheet(side: u32, cell_m: f64, wave_m: f64, wall: bool) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
    let mut points = Vec::new();
    let mut triangles = Vec::new();
    let middle = f64::from(side) * cell_m * 0.5;
    for r in 0..=side {
        for c in 0..=side {
            let (a, b) = (f64::from(c) * cell_m - middle, f64::from(r) * cell_m);
            let off = wave_m * f64::from((c * 7 + r * 13) % 5) / 5.0;
            points.push(if wall {
                [a, b, off]
            } else {
                [a, off, b - middle]
            });
        }
    }
    for r in 0..side {
        for c in 0..side {
            let at = |c: u32, r: u32| r * (side + 1) + c;
            triangles.push([at(c, r), at(c + 1, r + 1), at(c + 1, r)]);
            triangles.push([at(c, r), at(c, r + 1), at(c + 1, r + 1)]);
        }
    }
    (points, triangles)
}

#[test]
#[ignore = "a measurement: it asserts nothing"]
fn a_settling_box_a_tick() {
    for count in [1u64, 8, 64] {
        let mut physics = Physics::new();
        let (points, triangles) = sheet(64, 1.0, 0.3, false);
        physics
            .add_fixed_trimesh(GROUND, &points, &triangles, MATERIAL)
            .unwrap();
        for n in 0..count {
            let at = [
                (n % 8) as f64 * 3.0 - 12.0,
                1.2,
                (n / 8) as f64 * 3.0 - 12.0,
            ];
            physics
                .add_dynamic(
                    EntityId(100 + n),
                    upright(at),
                    Shape::Cuboid { half: HALF },
                    [0.0; 3],
                    Dynamic {
                        mass_kg: 80.0,
                        velocity: Velocity {
                            linear: [2.0, 0.0, 1.0],
                            angular: [0.0, 0.5, 2.0],
                        },
                    },
                    MATERIAL,
                )
                .unwrap();
        }
        let (mut awake, mut most, mut last) = (0u64, 0.0f64, 0);
        let whole = Instant::now();
        for tick in 0..600 {
            let moving = (0..count)
                .filter(|n| !physics.is_sleeping(EntityId(100 + n)).unwrap())
                .count() as u64;
            if moving == 0 {
                break;
            }
            last = tick;
            awake += moving;
            let start = Instant::now();
            physics.step();
            most = most.max(start.elapsed().as_secs_f64() * 1e6);
        }
        println!(
            "settling {count}: {:.2} us a box a tick over {awake} box ticks, the dearest tick \
             {most:.0} us, all asleep after {last} ticks",
            whole.elapsed().as_secs_f64() * 1e6 / awake as f64
        );
    }
}

#[test]
#[ignore = "a measurement: it asserts nothing"]
fn a_box_test_and_a_mesh_wall() {
    // 181 by 181 cells: 65,522 triangles, the most a model may have.
    let (points, triangles) = sheet(181, 0.05, 0.1, true);
    let mesh = TriMesh::new(points, triangles.into_iter().flatten().collect());
    let start = Instant::now();
    let mut physics = Physics::new();
    physics
        .add_fixed_meshes(WALL, std::slice::from_ref(&mesh), &[], MATERIAL)
        .unwrap();
    println!(
        "a mesh of {} triangles is built in {:.1} ms",
        mesh.triangle_count(),
        start.elapsed().as_secs_f64() * 1e3
    );
    let start = Instant::now();
    let copies: Vec<Physics> = (0..100).map(|_| physics.clone()).collect();
    println!(
        "a world that holds it is copied in {:.1} us",
        start.elapsed().as_secs_f64() * 1e6 / copies.len() as f64
    );
    let (points, triangles) = sheet(16, 1.0, 0.3, false);
    let start = Instant::now();
    physics
        .add_fixed_trimesh(GROUND, &points, &triangles, MATERIAL)
        .unwrap();
    println!(
        "a patch of 16 by 16 cells of ground is built in {:.0} us",
        start.elapsed().as_secs_f64() * 1e6
    );
    physics
        .add_fixed_cuboid(
            EntityId(3),
            upright([20.0, 1.5, 0.0]),
            [2.0, 1.5, 0.1],
            MATERIAL,
        )
        .unwrap();
    let probe = Probe::Box { half: HALF };
    for (name, id, at) in [
        ("a box wall, met", EntityId(3), [20.0, 1.0, 0.2]),
        ("a box wall, missed", EntityId(3), [20.0, 1.0, 1.0]),
        ("the mesh wall, met", WALL, [0.0, 4.0, 0.2]),
        ("the mesh wall, missed", WALL, [0.0, 4.0, 1.0]),
        ("the ground, met", GROUND, [0.0, 0.2, 0.0]),
        ("the ground, missed", GROUND, [0.0, 1.0, 0.0]),
    ] {
        let start = Instant::now();
        let mut met = 0;
        for n in 0..2000 {
            let pose = upright([at[0] + f64::from(n) * 1e-4, at[1], at[2]]);
            met += u32::from(
                physics
                    .overlaps(id, &probe, pose, Groups::EVERYWHERE)
                    .unwrap(),
            );
        }
        println!(
            "{name}: {:.2} us a test, {met} of 2000 met",
            start.elapsed().as_secs_f64() * 1e6 / 2000.0
        );
    }
}
