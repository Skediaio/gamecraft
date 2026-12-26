//! What the parts of a falling body cost, measured before they are built
//! (`docs/design/death.md`, *Cost*): a settling box a tick, a box tested against what is solid,
//! and a mesh wall of 65,536 triangles built, copied and asked; and a fall through the
//! simulation itself: the choice, a tick of falling, of settling and of resting, for a body. A
//! measurement: run it in a release build with `--ignored --nocapture`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::time::Instant;

use gamecraft_sim::collapse::FallStage;
use gamecraft_sim::physics::Physics;
use gamecraft_sim::{Dynamic, Groups, Material, Pose, Probe, Shape, Sim, TICK_HZ, Velocity};
use gamecraft_world::{
    Character, Component, EntityDraft, EntityId, Health, Terrain, TerrainSource, TriMesh, World,
};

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
    let ground = TriMesh::new(points, triangles.into_iter().flatten().collect());
    let start = Instant::now();
    physics
        .add_fixed_meshes(GROUND, std::slice::from_ref(&ground), &[], MATERIAL)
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

/// Most bodies that settle at once, on flat ground a lattice of 1.5 m, with the block or
/// without, standing or down from the start.
fn men(count: u64, falls: bool, down: bool) -> World {
    let mut world = World::new("the dead", 2026_1226);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    let side = (count as f64).sqrt().ceil() as u64;
    for n in 0..count {
        let character = if falls {
            Character::falling()
        } else {
            Character::default()
        };
        world
            .add_entity(EntityDraft {
                name: format!("Man {n}"),
                position: [1.5 * (n % side) as f64, 0.0, 1.5 * (n / side) as f64],
                components: vec![
                    Component::Character(character),
                    Component::Health(health(if down { 0.0 } else { 100.0 })),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    world
}

fn health(current: f64) -> Health {
    Health {
        max: 100.0,
        current,
        armor: 0.0,
        blood_volume_ml: None,
        bleed_down_share: None,
        incapacitation: None,
    }
}

/// Downs everybody at once by a command, as `entity.set_component` does.
fn kill_all(sim: &mut Sim) {
    let mut next = sim.world().clone();
    let men: Vec<EntityId> = next
        .entities()
        .filter(|entity| entity.character().is_some())
        .map(|entity| entity.id)
        .collect();
    for id in men {
        next.entity_mut(id)
            .unwrap()
            .set_component(Component::Health(health(0.0)));
    }
    sim.replace_world(next).unwrap();
}

fn median_of(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(0.0)
}

#[test]
#[ignore = "a measurement: it asserts nothing"]
fn a_fall_through_the_simulation() {
    let count = 64u64;
    let us = |s: f64| s * 1e6;
    // The tick with everybody standing: what everything else is measured against.
    let mut sim = Sim::new(men(count, true, false)).unwrap();
    sim.step(30);
    let mut standing = Vec::new();
    for _ in 0..120 {
        let start = Instant::now();
        sim.step(1);
        standing.push(us(start.elapsed().as_secs_f64()));
    }
    let standing = median_of(&mut standing);
    println!("standing: {standing:.0} us a tick for {count}");

    // The choice: the tick they go down in, less a tick of standing, a body. Five worlds.
    let mut choices = Vec::new();
    let mut probes = 0;
    for seed in 0..5 {
        let mut world = men(count, true, false);
        world.seed = seed;
        let mut sim = Sim::new(world).unwrap();
        sim.step(30);
        kill_all(&mut sim);
        let start = Instant::now();
        sim.step(1);
        let took = us(start.elapsed().as_secs_f64());
        choices.push((took - standing) / count as f64);
        probes = sim.tick_work().fall_probes;
    }
    println!(
        "choosing: {:.0} us a body, at most ({} probes for {count})",
        median_of(&mut choices),
        probes
    );

    // The fall: a tick of falling, of settling and of resting, a body, against standing.
    let mut sim = Sim::new(men(count, true, false)).unwrap();
    sim.step(30);
    kill_all(&mut sim);
    let (mut falling, mut settling) = (Vec::new(), Vec::new());
    for _ in 0..5 * TICK_HZ {
        let start = Instant::now();
        sim.step(1);
        let took = us(start.elapsed().as_secs_f64());
        let mut stages = [0usize; 2];
        for fallen in sim.all_fallen().values() {
            match fallen.stage {
                FallStage::Falling => stages[0] += 1,
                FallStage::Settling => stages[1] += 1,
                FallStage::Resting | FallStage::Floating => {}
            }
        }
        let extra = took - standing;
        if stages[0] == count as usize {
            falling.push(extra / count as f64);
        }
        if stages[1] > 0 {
            settling.push(extra / stages[1] as f64);
        }
        if sim
            .all_fallen()
            .values()
            .all(|f| f.stage == FallStage::Resting)
        {
            break;
        }
    }
    println!(
        "falling: {:.1} us a body a tick over {} ticks",
        median_of(&mut falling),
        falling.len()
    );
    println!(
        "settling: {:.1} us a body a tick over {} ticks",
        median_of(&mut settling),
        settling.len()
    );

    // At rest: against the same dead without the block, and against standing.
    let rest = |falls: bool, down: bool| {
        let mut sim = Sim::new(men(count, falls, down)).unwrap();
        sim.step(120);
        let mut ticks = Vec::new();
        for _ in 0..240 {
            let start = Instant::now();
            sim.step(1);
            ticks.push(us(start.elapsed().as_secs_f64()));
        }
        median_of(&mut ticks)
    };
    let dead = rest(false, true);
    let fallen = rest(true, true);
    println!(
        "at rest: {:.1} us a body a tick ({fallen:.0} for {count}, against {dead:.0} for the same dead without the block)",
        (fallen - dead) / count as f64
    );
    println!(
        "dead without the block: {:.1} us a body a tick against standing",
        (dead - standing) / count as f64
    );
    println!(
        "a record: {} bytes, with room for {} supports",
        std::mem::size_of::<gamecraft_sim::collapse::Fallen>(),
        4
    );
}
