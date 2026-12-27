//! What the parts of a falling body cost, measured before they are built
//! (`docs/design/death.md`, *Cost*): a settling box a tick, a box tested against what is solid,
//! and a mesh wall of 65,536 triangles built, copied and asked; and a fall through the
//! simulation itself: the choice, a tick of falling, of settling and of resting, for a body; and
//! deaths beside mesh walls of 65,522 triangles. A measurement: run it in a release build with
//! `--ignored --nocapture`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::time::Instant;

use crate::common::{self, MeshKind};

use gamecraft_math::Portable;
use gamecraft_sim::collapse::FallStage;
use gamecraft_sim::physics::{
    Physics, mesh_nodes_visited, mesh_triangles_asked, mesh_triangles_looked,
};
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

#[test]
#[ignore = "a measurement: it asserts nothing"]
fn a_settling_box_a_tick() {
    for count in [1u64, 8, 64] {
        let mut physics = Physics::new();
        let (points, triangles) = common::sheet(64, 1.0, 0.3, false);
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
    let (points, triangles) = common::sheet(181, 0.05, 0.1, true);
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
    let (points, triangles) = common::sheet(16, 1.0, 0.3, false);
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
                    Component::Health(common::health(if down { 0.0 } else { 100.0 })),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    world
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
            .set_component(Component::Health(common::health(0.0)));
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

/// Most men that fit in a corridor.
/// What the tick they go down in costs, less a tick of standing, and what it looks at: the
/// median of five worlds (`worlds` takes the seed), as the falls that fit alike are drawn.
/// Every man is shot from behind in the tick.
fn the_death_tick(worlds: impl Fn(u64) -> (World, Vec<(EntityId, EntityId)>)) -> f64 {
    let us = |s: f64| s * 1e6;
    let (world, _) = worlds(0);
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    let mut standing = Vec::new();
    for _ in 0..60 {
        let start = Instant::now();
        sim.step(1);
        standing.push(us(start.elapsed().as_secs_f64()));
    }
    let standing = median_of(&mut standing);
    let mut deaths = Vec::new();
    let mut work = (0u64, 0u64, 0u64, 0u64);
    for seed in 0..5 {
        let (mut world, men) = worlds(seed);
        world.seed = seed;
        let mut sim = Sim::new(world).unwrap();
        sim.step(30);
        for (man, gun) in &men {
            // The way he faces: the gun behind him fires over him.
            let yaw_deg = sim.world().entity(*man).map_or(0.0, |e| e.rotation_y_deg);
            sim.fire(*gun, Some(yaw_deg), Some(0.0)).unwrap();
        }
        let (looked, asked, nodes) = (
            mesh_triangles_looked(),
            mesh_triangles_asked(),
            mesh_nodes_visited(),
        );
        let start = Instant::now();
        sim.step(1);
        deaths.push(us(start.elapsed().as_secs_f64()) - standing);
        work = (
            sim.tick_work().fall_probes,
            mesh_triangles_looked() - looked,
            mesh_triangles_asked() - asked,
            mesh_nodes_visited() - nodes,
        );
    }
    let (probes, looked, asked, nodes) = work;
    let median = median_of(&mut deaths);
    println!(
        "  the tick {median:.0} us over a standing tick of {standing:.0} us (median of 5); at \
         most {probes} probes, {looked} triangles looked at, {asked} of them asked of the \
         library, {nodes} nodes visited"
    );
    median
}

/// A large map for the deaths measured in its middle: 2049 by 2049 samples a metre apart
/// (a heightmap: the most a map may be), flat at 0, with `count` men on a lattice of 1.5 m
/// about the origin, each with a gun behind him.
fn a_large_map(count: u64) -> World {
    use gamecraft_world::Heightmap;
    let mut world = World::new("a large map", 2026_1227);
    let tiles = Heightmap::from_samples(2049, 2049, |_, _| 0.0).unwrap();
    let content = Heightmap::content_text(tiles.content_hash());
    world.terrain = Some(Terrain {
        size_m: 2048.0,
        cell_m: 1.0,
        source: TerrainSource::Heightmap {
            cols: 2049,
            rows: 2049,
            content,
            tiles,
        },
        ..Terrain::default()
    });
    let side = (count as f64).sqrt().ceil() as u64;
    for n in 0..count {
        world
            .add_entity(EntityDraft {
                name: format!("Man {n}"),
                position: [
                    1.5 * (n % side) as f64 - 0.75 * side as f64,
                    0.0,
                    1.5 * (n / side) as f64 - 0.75 * side as f64,
                ],
                components: vec![
                    Component::Character(Character::falling()),
                    Component::Health(common::health(100.0)),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    world
}

/// The deaths measured in the middle of a large map: one and sixty-five, the tick they go
/// down in and a tick of settling, against a tick of standing. The ground is read for the
/// walls at the edge only, so none of it is read here.
#[test]
#[ignore = "a measurement: it asserts nothing"]
fn deaths_in_the_middle_of_a_large_map() {
    for count in [1u64, 65] {
        let us = |s: f64| s * 1e6;
        let mut sim = Sim::new(a_large_map(count)).unwrap();
        sim.step(30);
        let mut standing = Vec::new();
        for _ in 0..30 {
            let start = Instant::now();
            sim.step(1);
            standing.push(us(start.elapsed().as_secs_f64()));
        }
        let standing = median_of(&mut standing);
        let mut deaths = Vec::new();
        let mut settling = Vec::new();
        for seed in 0..5 {
            let mut world = a_large_map(count);
            world.seed = seed;
            let mut sim = Sim::new(world).unwrap();
            sim.step(30);
            kill_all(&mut sim);
            let start = Instant::now();
            sim.step(1);
            deaths.push(us(start.elapsed().as_secs_f64()) - standing);
            for _ in 0..40 {
                let start = Instant::now();
                sim.step(1);
                settling.push(us(start.elapsed().as_secs_f64()) - standing);
            }
        }
        println!(
            "  {count} in the middle of a 2049 by 2049 map: the death tick {:.0} us, a settling \
             tick {:.0} us, over a standing tick of {standing:.0} us (median of 5)",
            median_of(&mut deaths),
            median_of(&mut settling)
        );
    }
}

/// One death beside a mesh of 65,000 triangles: between two great walls (the corridor of
/// [`corridors`]), on the floor of a house facing its front wall, on a step facing up the
/// stairs, and beside a dense statue facing it; and sixty-five at once between the walls. With
/// what the tick looks at.
#[test]
#[ignore = "a measurement: it asserts nothing"]
fn a_death_beside_a_mesh() {
    println!("one death between mesh walls of 65,522 triangles:");
    the_death_tick(|_| common::corridors(1, 1));
    for (what, kind, at, yaw_deg) in [
        ("a house", MeshKind::House, [-2.0, 0.0, 2.0], 180.0),
        ("stairs", MeshKind::Stairs, [0.0, 1.2, 1.05], 180.0),
        ("a dense statue", MeshKind::Statue, [1.4, 0.0, 0.0], 90.0),
    ] {
        println!("one death beside {what} of 65,000 triangles:");
        the_death_tick(|_| common::beside_a_mesh(kind, 65_000, at, yaw_deg));
    }
    println!("65 deaths at once between mesh walls of 65,522 triangles:");
    the_death_tick(|_| common::corridors(8, 65));
}

/// A tick with everybody standing between the walls, and the same men without the walls: what
/// the walls cost a tick in which nobody falls, and how many solids the steps tested.
#[test]
#[ignore = "a measurement: it asserts nothing"]
fn a_standing_tick_between_mesh_walls() {
    let us = |s: f64| s * 1e6;
    for walls in [false, true] {
        let (world, _) = common::corridors(if walls { 8 } else { 0 }, 65);
        let mut sim = Sim::new(world).unwrap();
        sim.step(30);
        let mut ticks = Vec::new();
        for _ in 0..30 {
            let start = Instant::now();
            sim.step(1);
            ticks.push(us(start.elapsed().as_secs_f64()));
        }
        let work = sim.tick_work();
        println!(
            "65 standing {}: {:.0} us a tick (median of 30); solid_tests {}, character_tests {}, \
             held_solid_tests {}",
            if walls {
                "between 16 mesh walls"
            } else {
                "without walls"
            },
            median_of(&mut ticks),
            work.solid_tests,
            work.character_tests,
            work.held_solid_tests
        );
    }
}

/// Half the box of a fall, less its skin (`gamecraft_sim::collapse`): across, sole to crown,
/// back to chest.
const FALL_HALF: [f64; 3] = [0.27, 0.87, 0.095];
/// A turn of `deg` about the axis with component 1 of `axis`, as a quaternion.
fn turned(deg: f64, axis: [f64; 3]) -> [f64; 4] {
    let (half_sin, half_cos) = gamecraft_math::deg_to_rad(deg * 0.5).psin_cos();
    [
        axis[0] * half_sin,
        axis[1] * half_sin,
        axis[2] * half_sin,
        half_cos,
    ]
}

/// Half way through a fall forwards (turned 45 degrees about x): its reach along y and z is
/// then 0.6824 m.
fn leaned() -> [f64; 4] {
    turned(45.0, [1.0, 0.0, 0.0])
}
/// Half way through a fall sideways (turned 45 degrees about z): its reach along x and y is
/// 0.6824 m.
fn leaned_aside() -> [f64; 4] {
    turned(45.0, [0.0, 0.0, 1.0])
}
/// On its side: a body lying, its length along z.
fn lying() -> [f64; 4] {
    turned(90.0, [1.0, 0.0, 0.0])
}
/// Leaning sideways in a doorway 1 m wide (turned 14 degrees about z): its reach along x is
/// 0.47 m.
fn in_a_doorway() -> [f64; 4] {
    turned(14.0, [0.0, 0.0, 1.0])
}
/// How far a box is into what it meets, or off what it nearly meets, metres.
const IN_M: f64 = 0.02;
const OFF_M: f64 = 0.005;
/// The reach of the leaned box along y and z.
const LEAN_M: f64 = 0.6824;

/// Where the box of a fall stands towards a mesh of `kind`: 2 cm into it, 5 mm off it, and
/// clear of it; upright, half way through its fall, lying, and in a doorway.
fn places(kind: MeshKind) -> Vec<(&'static str, Pose)> {
    let upright = |at: [f64; 3]| Pose {
        position: at,
        rotation: [0.0, 0.0, 0.0, 1.0],
    };
    let turned = |at: [f64; 3], rotation: [f64; 4]| Pose {
        position: at,
        rotation,
    };
    match kind {
        MeshKind::Floor => vec![
            ("standing on it, 2 cm in", upright([0.0, 0.095 - IN_M, 0.0])),
            (
                "standing on it, 5 mm off",
                upright([0.0, 0.095 + OFF_M, 0.0]),
            ),
            (
                "half way through its fall, 2 cm in",
                turned([0.0, LEAN_M - IN_M, 0.0], leaned()),
            ),
            (
                "half way through its fall, 5 mm off",
                turned([0.0, LEAN_M + OFF_M, 0.0], leaned()),
            ),
            ("a metre above it", upright([0.0, 1.0, 0.0])),
        ],
        MeshKind::Wall => vec![
            ("2 cm into it", upright([0.0, 1.0, 0.08 - 0.095 + IN_M])),
            ("5 mm from it", upright([0.0, 1.0, 0.08 + 0.095 + OFF_M])),
            (
                "half way through its fall, 2 cm into it",
                turned([0.0, 1.0, 0.08 - LEAN_M + IN_M], leaned()),
            ),
            (
                "half way through its fall, 5 mm from it",
                turned([0.0, 1.0, 0.08 + LEAN_M + OFF_M], leaned()),
            ),
            ("a metre from it", upright([0.0, 1.0, 1.0])),
        ],
        MeshKind::House => vec![
            (
                "at its front wall, 2 cm in",
                upright([-2.0, 1.0, 2.5 - 0.095 + IN_M]),
            ),
            (
                "at its front wall, 5 mm off",
                upright([-2.0, 1.0, 2.5 - 0.095 - OFF_M]),
            ),
            ("in its doorway", upright([0.0, 0.9, 2.5])),
            (
                "in its doorway, leaning sideways",
                turned([0.0, 0.9, 2.5], in_a_doorway()),
            ),
            ("on its floor, 2 cm in", upright([0.0, 0.095 - IN_M, 0.0])),
            (
                "half way through its fall at its front wall, 2 cm in",
                turned([-2.0, LEAN_M + OFF_M, 2.5 - LEAN_M + IN_M], leaned()),
            ),
        ],
        MeshKind::Stairs => vec![
            (
                "on a step, 2 cm in",
                upright([0.0, 1.2 + 0.095 - IN_M, 0.325]),
            ),
            (
                "on a step, 5 mm off",
                upright([0.0, 1.2 + 0.095 + OFF_M, 0.325]),
            ),
            (
                "lying on the steps, 2 cm in",
                turned([0.0, 1.2 + 0.095 - IN_M, 0.325], lying()),
            ),
            (
                "lying on the steps, 5 mm off",
                turned([0.0, 1.2 + 0.095 + OFF_M, 0.325], lying()),
            ),
            (
                "half way through its fall on the steps, 2 cm in",
                turned([0.0, 1.2 + LEAN_M - IN_M, 0.325], leaned()),
            ),
        ],
        MeshKind::Statue => vec![
            ("2 cm into it", upright([0.5 + 0.27 - IN_M, 0.5, 0.0])),
            ("5 mm from it", upright([0.5 + 0.27 + OFF_M, 0.5, 0.0])),
            (
                "half way through its fall, 2 cm into it",
                turned([0.5 + LEAN_M - IN_M, 0.5, 0.0], leaned_aside()),
            ),
            (
                "half way through its fall, 5 mm from it",
                turned([0.5 + LEAN_M + OFF_M, 0.5, 0.0], leaned_aside()),
            ),
            ("a metre from it", upright([1.5, 0.5, 0.0])),
        ],
    }
}

/// What one box test against a mesh looks at, by counting: the triangles whose bounds meet
/// the box's, those asked of the library, the nodes of the tree visited, and the answer; for
/// a flat floor, a wall, a house, stairs and a dense statue of 1,000, 16,000 and 65,000
/// triangles, and the box of a fall 2 cm into it, 5 mm off it and clear of it. With its time.
#[test]
#[ignore = "a measurement: it asserts nothing"]
fn a_box_test_against_meshes_by_count() {
    let probe = Probe::Box { half: FALL_HALF };
    for kind in [
        MeshKind::Floor,
        MeshKind::Wall,
        MeshKind::House,
        MeshKind::Stairs,
        MeshKind::Statue,
    ] {
        for triangles in [1_000u32, 16_000, 65_000] {
            let mesh = kind.mesh(triangles);
            let mut physics = Physics::new();
            let start = Instant::now();
            physics
                .add_fixed_meshes(WALL, std::slice::from_ref(&mesh), &[], MATERIAL)
                .unwrap();
            let built = start.elapsed().as_secs_f64() * 1e3;
            println!(
                "{} of {} triangles is built in {built:.0} ms",
                kind.name(),
                mesh.triangle_count()
            );
            for (what, pose) in places(kind) {
                let (looked, asked, nodes) = (
                    mesh_triangles_looked(),
                    mesh_triangles_asked(),
                    mesh_nodes_visited(),
                );
                let met = physics
                    .overlaps(WALL, &probe, pose, Groups::EVERYWHERE)
                    .unwrap();
                let (looked, asked, nodes) = (
                    mesh_triangles_looked() - looked,
                    mesh_triangles_asked() - asked,
                    mesh_nodes_visited() - nodes,
                );
                let runs = 300;
                let start = Instant::now();
                for _ in 0..runs {
                    let _ = physics.overlaps(WALL, &probe, pose, Groups::EVERYWHERE);
                }
                let us = start.elapsed().as_secs_f64() * 1e6 / f64::from(runs);
                println!(
                    "  {what}: {}; {looked} triangles looked at, {asked} asked, {nodes} nodes; \\
                     {us:.1} us a test",
                    if met { "met" } else { "not met" }
                );
            }
        }
    }
}

/// One box test against the wall of 65,522 triangles, at the poses the choice of a fall uses
/// (turned by a quarter turn about an axis that is itself turned: a body falling at a
/// heading): its count and its time, next to the same box turned by a neat 45 degrees.
#[test]
#[ignore = "a measurement: it asserts nothing"]
fn a_box_test_at_the_poses_of_a_fall() {
    let probe = Probe::Box { half: FALL_HALF };
    let mesh = common::great_wall();
    let mut physics = Physics::new();
    physics
        .add_fixed_meshes(WALL, std::slice::from_ref(&mesh), &[], MATERIAL)
        .unwrap();
    let quarter = std::f64::consts::FRAC_1_SQRT_2;
    for (what, rotation, z) in [
        ("neat 45 about x", leaned(), 0.08 - LEAN_M + IN_M),
        (
            "falling towards the wall, 30 degrees turned",
            [
                quarter * 0.25881904510252074,
                0.0,
                quarter * 0.9659258262890683,
                quarter,
            ],
            0.08 - LEAN_M + IN_M,
        ),
        (
            "falling towards the wall, 60 degrees turned",
            [quarter * 0.5, 0.0, quarter * 0.8660254037844386, quarter],
            0.08 - LEAN_M + IN_M,
        ),
        (
            "falling along it, 30 degrees turned",
            [
                quarter * 0.25881904510252074,
                0.0,
                quarter * 0.9659258262890683,
                quarter,
            ],
            1.0,
        ),
        (
            "falling along it, 60 degrees turned",
            [quarter * 0.5, 0.0, quarter * 0.8660254037844386, quarter],
            1.0,
        ),
    ] {
        let pose = Pose {
            position: [-4.0, 0.7, z],
            rotation,
        };
        let (looked, asked, nodes) = (
            mesh_triangles_looked(),
            mesh_triangles_asked(),
            mesh_nodes_visited(),
        );
        let met = physics
            .overlaps(WALL, &probe, pose, Groups::EVERYWHERE)
            .unwrap();
        let counts = (
            mesh_triangles_looked() - looked,
            mesh_triangles_asked() - asked,
            mesh_nodes_visited() - nodes,
        );
        let runs = 300;
        let start = Instant::now();
        for _ in 0..runs {
            let _ = physics.overlaps(WALL, &probe, pose, Groups::EVERYWHERE);
        }
        let us = start.elapsed().as_secs_f64() * 1e6 / f64::from(runs);
        println!(
            "  {what}: {}; {} triangles, {} asked, {} nodes; {us:.1} us a test ({:.0} ns a node)",
            if met { "met" } else { "not met" },
            counts.0,
            counts.1,
            counts.2,
            us * 1e3 / counts.2.max(1) as f64
        );
    }
}

/// The stages of the tick the men go down in between mesh walls of 65,522 triangles, one and
/// sixty-five at once, by the simulation's own marks (`gamecraft_sim::profile`): where the tick
/// goes.
#[cfg(feature = "profile")]
#[test]
#[ignore = "a measurement: it asserts nothing"]
fn the_stages_of_the_death_tick() {
    println!("sixty-five at once:");
    stages_of(|seed| {
        let (mut world, men) = common::corridors(8, 65);
        world.seed = seed;
        (world, men)
    });
    println!("one:");
    stages_of(|seed| {
        let (mut world, men) = common::corridors(1, 1);
        world.seed = seed;
        (world, men)
    });
}

/// The stages of the tick the men of `worlds(seed)` go down in between great walls, by the
/// simulation's own marks, for three seeds: the whole tick and every stage over 50 µs.
#[cfg(feature = "profile")]
fn stages_of(worlds: impl Fn(u64) -> (World, Vec<(EntityId, EntityId)>)) {
    gamecraft_sim::profile::set_hook(Some(Box::new(|stage| {
        let now = Instant::now();
        let last = STAGE_START.with(|t| t.replace(Some(now)));
        if let Some(start) = last {
            STAGES.with(|stages| stages.borrow_mut().push((stage, now - start)));
        }
    })));
    for seed in 0..3 {
        let (mut world, men) = worlds(seed);
        world.seed = seed;
        let mut sim = Sim::new(world).unwrap();
        sim.step(30);
        for (man, gun) in &men {
            let yaw_deg = sim.world().entity(*man).map_or(0.0, |e| e.rotation_y_deg);
            sim.fire(*gun, Some(yaw_deg), Some(0.0)).unwrap();
        }
        STAGES.with(|stages| stages.borrow_mut().clear());
        STAGE_START.with(|t| t.set(Some(Instant::now())));
        let start = Instant::now();
        sim.step(1);
        let whole = start.elapsed();
        println!("seed {seed}: the tick {:.0} us", whole.as_secs_f64() * 1e6);
        let mut sum = 0.0;
        STAGES.with(|stages| {
            for (stage, took) in stages.borrow().iter() {
                sum += took.as_secs_f64() * 1e6;
                if took.as_secs_f64() * 1e6 > 50.0 {
                    println!("  {stage}: {:.0} us", took.as_secs_f64() * 1e6);
                }
            }
        });
        println!("  (marked: {sum:.0} us)");
    }
    gamecraft_sim::profile::set_hook(None);
}

#[cfg(feature = "profile")]
thread_local! {
    static STAGE_START: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    static STAGES: std::cell::RefCell<Vec<(&'static str, std::time::Duration)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The tick of the shot alone: the same round between the walls, into a man it cannot down
/// (health 1e9), against the same shot without walls and a tick without a shot. The cost of
/// the flight and of the hit beside great meshes, apart from the fall. A fresh world a shot:
/// the launcher reloads.
#[test]
#[ignore = "a measurement: it asserts nothing"]
fn the_tick_of_the_shot_alone() {
    let us = |s: f64| s * 1e6;
    let unkillable = || {
        Component::Health(Health {
            max: 1.0e9,
            current: 1.0e9,
            armor: 0.0,
            blood_volume_ml: None,
            bleed_down_share: None,
            incapacitation: None,
        })
    };
    for walls in [false, true] {
        for shot in [false, true] {
            let mut ticks = Vec::new();
            for run in 0..30 {
                let (mut world, men) = common::corridors(if walls { 1 } else { 0 }, 1);
                if !walls {
                    let man = world.entity_mut(men[0].0).unwrap();
                    man.position = [0.0, 0.0, 0.5];
                    let gun = world.entity_mut(men[0].1).unwrap();
                    gun.position = [0.0, 0.0, 0.86];
                }
                world
                    .entity_mut(men[0].0)
                    .unwrap()
                    .set_component(unkillable());
                world.seed = run;
                let mut sim = Sim::new(world).unwrap();
                sim.step(30);
                if shot {
                    let yaw_deg = sim
                        .world()
                        .entity(men[0].0)
                        .map_or(0.0, |e| e.rotation_y_deg);
                    sim.fire(men[0].1, Some(yaw_deg), Some(0.0)).unwrap();
                }
                let start = Instant::now();
                sim.step(1);
                ticks.push(us(start.elapsed().as_secs_f64()));
            }
            println!(
                "{} {}: {:.0} us (median of 30)",
                if walls {
                    "between the walls"
                } else {
                    "without walls   "
                },
                if shot { "a shot" } else { "no shot" },
                median_of(&mut ticks)
            );
        }
    }
}

/// One ray through the wall of 65,522 triangles, along it (crossing nothing) and into it: the
/// time of `gamecraft_sim::ray::cut_mesh` a call, against the same ray through a wall of
/// 1,000 triangles.
#[test]
#[ignore = "a measurement: it asserts nothing"]
fn a_ray_through_a_great_mesh() {
    let great = common::sheet(181, 0.05, 0.1, true);
    let mesh = TriMesh::new(great.0, great.1.into_iter().flatten().collect());
    let small = common::sheet(22, 0.05, 0.1, true);
    let small = TriMesh::new(small.0, small.1.into_iter().flatten().collect());
    for (what, mesh) in [("968", &small), ("65,522", &mesh)] {
        for (way, dir) in [
            ("along it, crossing nothing", [1.0, 0.0, 0.0]),
            ("into it", [0.0, 0.0, -1.0]),
        ] {
            let runs = 2000;
            let start = Instant::now();
            for _ in 0..runs {
                let _ = gamecraft_sim::ray::cut_mesh([-4.0, 1.0, 0.05], dir, mesh);
            }
            let us = start.elapsed().as_secs_f64() * 1e6 / f64::from(runs);
            println!("  a ray {way} through a wall of {what} triangles: {us:.1} us");
        }
    }
}

/// One round's tick beside two great walls, one death and sixty-five deaths at once: what the
/// tick costs over a tick of standing, the old way (every ray places the mesh again and tests
/// every one of its triangles) and the new way (the placed triangles and their grid); the
/// median of fresh worlds. And what the placed meshes cost to be made once, at a take-over.
/// The aims are 0.3 ms for the tick of one round, 3 ms for one death and 110 ms for
/// sixty-five (`docs/design/death.md`, *Cost*). A measurement: run it in a release build with
/// `--features profile`, `--ignored --nocapture`.
#[cfg(feature = "profile")]
#[test]
#[ignore = "a measurement: it asserts nothing"]
fn a_round_beside_great_meshes_the_old_way_and_the_new() {
    use gamecraft_sim::placed::{PlacedMesh, use_placed_meshes};
    let us = |s: f64| s * 1e6;
    type Shots = Vec<(EntityId, f64, f64)>;
    for (what, walls, make) in [
        (
            "one round's tick through a great room",
            1,
            (|| {
                let (world, gun) = common::a_great_room();
                (world, vec![(gun, 270.0, 0.0)])
            }) as fn() -> (World, Shots),
        ),
        (
            "one death between two great walls",
            2,
            (|| {
                let (world, men) = common::corridors(1, 1);
                (world, vec![(men[0].1, 0.0, 0.0)])
            }) as fn() -> (World, Shots),
        ),
        (
            "sixty-five deaths between great walls",
            16,
            (|| {
                let (world, men) = common::corridors(8, 65);
                (world, men.iter().map(|&(_, gun)| (gun, 0.0, 0.0)).collect())
            }) as fn() -> (World, Shots),
        ),
    ] {
        for old in [true, false] {
            use_placed_meshes(!old);
            let (mut ticks, mut standings, mut builds) = (Vec::new(), Vec::new(), Vec::new());
            let runs = if walls > 2 { 5 } else { 15 };
            for run in 0..runs {
                let (mut world, shots) = make();
                world.seed = run;
                let start = Instant::now();
                let mut sim = Sim::new(world).unwrap();
                builds.push(us(start.elapsed().as_secs_f64()));
                sim.step(30);
                for _ in 0..7 {
                    let start = Instant::now();
                    sim.step(1);
                    standings.push(us(start.elapsed().as_secs_f64()));
                }
                for &(gun, yaw_deg, pitch_deg) in &shots {
                    sim.fire(gun, Some(yaw_deg), Some(pitch_deg)).unwrap();
                }
                let start = Instant::now();
                sim.step(1);
                let whole = us(start.elapsed().as_secs_f64());
                let standing = median_of(&mut standings);
                ticks.push(whole - standing);
            }
            use_placed_meshes(true);
            let standing = median_of(&mut standings);
            println!(
                "{what}, {}: {:.0} us over a standing tick of {:.0} us (median of {runs}); the \
                 world of {} great walls is taken over in {:.0} ms",
                if old {
                    "the old way "
                } else {
                    "the placed meshes"
                },
                median_of(&mut ticks),
                standing,
                walls,
                median_of(&mut builds) / 1e3,
            );
        }
    }
    let wall = common::great_wall();
    let start = Instant::now();
    let placed = PlacedMesh::of(&wall, None);
    let ms = start.elapsed().as_secs_f64() * 1e3;
    let (cells, entries) = placed.grid_shape();
    println!(
        "a great wall of 65,522 triangles is placed with its grid in {ms:.1} ms: {cells} cells, \
         {entries} entries, {} bytes for the grid, {} for the triangles",
        placed.grid_bytes(),
        placed.triangle_count() * std::mem::size_of::<gamecraft_sim::placed::Triangle>(),
    );
}
