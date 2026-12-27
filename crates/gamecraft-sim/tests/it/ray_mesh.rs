//! A ray beside a triangle mesh of 65,000 triangles looks at the triangles it leads through
//! and not at every one of the mesh.
//!
//! Every ray that met a `trimesh` collider placed the mesh again from the document and tested
//! every triangle: a round's ray on each of its eight substeps a tick, a line of sight, a
//! sound's way. Now the simulation keeps the placed triangles of every model that stands
//! still once (`gamecraft_sim::placed`), with a grid a ray walks. What a ray looked at is
//! counted (`gamecraft_sim::placed`), and these tests hold the simulation to a count and not
//! a time:
//!
//! - the tick a round flies beside two great walls tests a counted few triangles and places
//!   no mesh ([`a_round_beside_a_great_wall_looks_at_a_few_triangles`]);
//! - the placed meshes follow the world: a change to the entity, a dig, cells that stream in
//!   and out ([`the_placed_meshes_follow_the_world`]), and a copy of a simulation shares
//!   them ([`a_copy_of_a_simulation_shares_the_placed_meshes`]);
//! - a cut through the grid is the one the whole scan gave, to the bit, over seeded rays
//!   beside every kind of mesh ([`the_cut_through_the_grid_is_the_one_the_whole_scan_gave`]);
//! - a death and a flight beside great meshes come to the same state the old way and the new
//!   ([`the_death_and_the_flight_are_the_same_the_old_way`]).
//!
//! The last two are built with the `profile` feature, like the old way they compare with:
//! `placed::use_placed_meshes(false)` makes every ray place and scan a mesh again, as every
//! ray did before 2026-12-27, and `ray::cut_mesh_the_old_way` is that old scan itself.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_sim::Sim;
use gamecraft_sim::placed::{ray_mesh_cells_visited, ray_mesh_triangles_tested, ray_meshes_placed};

use crate::common;

/// Most triangles the rays of the tick a round flies beside two great walls may test. Before
/// 2026-12-27 every ray tested every triangle of every great mesh near it: 65,522 for the
/// one cast of this tick, eight casts of as many for a round that flew a whole tick along a
/// wall.
pub const RAY_MESH_LOOKED_A_ROUND_MAX: u64 = 256;

/// One round beside two great walls, in the tick it flies: the rays test at most
/// [`RAY_MESH_LOOKED_A_ROUND_MAX`] triangles and place no mesh.
#[test]
fn a_round_beside_a_great_wall_looks_at_a_few_triangles() {
    let (mut world, men) = common::corridors(1, 1);
    world.seed = 7;
    let mut sim = Sim::new(world).unwrap();
    sim.step(30);
    let (man, gun) = men[0];
    let (placed_before, tested_before, cells_before) = (
        ray_meshes_placed(),
        ray_mesh_triangles_tested(),
        ray_mesh_cells_visited(),
    );
    let yaw_deg = sim.world().entity(man).map_or(0.0, |e| e.rotation_y_deg);
    sim.fire(gun, Some(yaw_deg), Some(0.0)).unwrap();
    sim.step(1);
    assert!(sim.fallen(man).is_some(), "the man went down");
    let placed = ray_meshes_placed() - placed_before;
    let tested = ray_mesh_triangles_tested() - tested_before;
    let cells = ray_mesh_cells_visited() - cells_before;
    println!(
        "one round beside two great walls, the tick it flies: {placed} meshes placed again, \
         {tested} triangles tested, {cells} cells of grids visited"
    );
    assert!(
        tested <= RAY_MESH_LOOKED_A_ROUND_MAX,
        "the rays of the tick tested {tested} triangles of meshes, at most \
         {RAY_MESH_LOOKED_A_ROUND_MAX}"
    );
    assert_eq!(
        placed, 0,
        "a ray beside a model that stands still places no mesh"
    );
}

/// The old way against the new, built with the `profile` feature: the whole scan as it was
/// before 2026-12-27 (`ray::cut_mesh_the_old_way`, `placed::use_placed_meshes(false)`)
/// against the placed meshes and their grid.
#[cfg(feature = "profile")]
mod sweeps {
    use std::time::Instant;

    use gamecraft_math::Rng;
    use gamecraft_sim::placed::{Caster, PlacedMesh, casts_by, use_placed_meshes};
    use gamecraft_sim::ray::{self, Cut, RayHit};
    use gamecraft_sim::{Event, Sim};
    use gamecraft_world::{
        Behaviour, BehaviourMode, Character, Component, EntityDraft, EntityId, Health, Launcher,
        Terrain, TerrainSource, TriMesh, World,
    };

    use super::{ray_mesh_cells_visited, ray_mesh_triangles_tested, ray_meshes_placed};
    use crate::common::{self, MeshKind};

    /// Most triangles a mesh may have, as the tests here build them: the most a `trimesh`
    /// collider ever holds.
    const GREAT: u32 = 65_000;

    /// The families of rays a sweep casts, by their number.
    const FAMILIES: [&str; 10] = [
        "aimed through the box from around it",
        "any way from around it",
        "at a point of a triangle, from either side",
        "through a corner",
        "along a shared edge",
        "grazing, nearly in a triangle's plane",
        "from a point on the surface, any way",
        "scan lines along x",
        "scan lines along y",
        "scan lines along z",
    ];

    /// Distances a ray starts from a surface, metres.
    const DISTANCES: [f64; 9] = [1e-5, 1e-3, 1e-2, 0.05, 0.1, 0.5, 2.0, 10.0, 300.0];
    /// How far a grazing ray is off a triangle's plane, metres.
    const OFF_THE_PLANE: [f64; 8] = [1e-12, 1e-10, 1e-8, 1e-7, 1e-6, 1e-5, 1e-4, 1e-3];
    /// The tilts of a ray out of its line, as a share of its way.
    const TILTS: [f64; 4] = [0.0, 1e-12, 1e-9, 1e-6];
    /// How far aside a scan line is put from where it was aimed, metres.
    const HAIRS: [f64; 5] = [0.0, 0.0, 1e-9, 1e-7, 1e-5];
    /// Lengths the direction vectors come in: the old scan and the grid each make them unit.
    const LENGTHS: [f64; 5] = [1e-3, 0.5, 1.0, 7.0, 1e4];

    /// A ray of a sweep: its family, where it starts and its direction (not always unit).
    struct Ray {
        family: usize,
        origin: [f64; 3],
        direction: [f64; 3],
    }

    fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|k| a[k] + b[k])
    }

    fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|k| a[k] - b[k])
    }

    fn scaled(a: [f64; 3], s: f64) -> [f64; 3] {
        std::array::from_fn(|k| a[k] * s)
    }

    fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    }

    /// The direction `v` made unit; the +x axis when it has no length.
    fn unit(v: [f64; 3]) -> [f64; 3] {
        ray::normalize(v).unwrap_or([1.0, 0.0, 0.0])
    }

    /// A random item of `items`.
    fn pick<'a, T>(rng: &mut Rng, items: &'a [T]) -> &'a T {
        &items[rng.below(items.len() as u64) as usize]
    }

    /// Plus or minus, at random.
    fn sign(rng: &mut Rng) -> f64 {
        if rng.unit() < 0.5 { 1.0 } else { -1.0 }
    }

    /// A random unit vector, Marsaglia's way; the +x axis if none came in 32 tries.
    fn any_way(rng: &mut Rng) -> [f64; 3] {
        for _ in 0..32 {
            let v = [
                rng.range(-1.0, 1.0),
                rng.range(-1.0, 1.0),
                rng.range(-1.0, 1.0),
            ];
            let d2 = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
            if d2 > 1e-3 && d2 <= 1.0 {
                return scaled(v, 1.0 / d2.sqrt());
            }
        }
        [1.0, 0.0, 0.0]
    }

    /// A random point in the box `lo` to `hi` grown by `grow` on every side.
    fn around(rng: &mut Rng, lo: [f64; 3], hi: [f64; 3], grow: f64) -> [f64; 3] {
        std::array::from_fn(|k| rng.range(lo[k] - grow, hi[k] + grow))
    }

    /// A point in a random triangle of `triangles`: which triangle, the point, and the
    /// triangle's unit normal (the +x axis for one without area).
    fn on_surface(rng: &mut Rng, triangles: &[[[f64; 3]; 3]]) -> (usize, [f64; 3], [f64; 3]) {
        let n = rng.below(triangles.len() as u64) as usize;
        let [a, b, c] = triangles[n];
        let (mut u, mut v) = (rng.unit(), rng.unit());
        if u + v > 1.0 {
            u = 1.0 - u;
            v = 1.0 - v;
        }
        let point = add(a, add(scaled(sub(b, a), u), scaled(sub(c, a), v)));
        (n, point, unit(cross(sub(b, a), sub(c, a))))
    }

    /// The rays of a sweep over `mesh`, `per` in every family: seeded, the same for the same
    /// mesh. The families are where a ray meets a mesh amiss: aimed through it and any way
    /// from around it; at a point of a triangle from either side and from near and far;
    /// through a corner; along an edge two triangles share; grazing, nearly in a triangle's
    /// plane; from a point on the surface; and scan lines along each axis, half of them
    /// exactly over a line of the mesh's own grid and half a hair aside.
    fn seeded_rays(mesh: &TriMesh, per: u64) -> Vec<Ray> {
        let triangles: Vec<[[f64; 3]; 3]> = mesh.triangles().collect();
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for corner in triangles.iter().flatten() {
            for k in 0..3 {
                lo[k] = lo[k].min(corner[k]);
                hi[k] = hi[k].max(corner[k]);
            }
        }
        let mut out = Vec::new();
        for family in 0..FAMILIES.len() {
            let mut rng =
                Rng::new(0x5EED_0000 ^ (family as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
            for _ in 0..per {
                let (origin, direction) = match family {
                    0 => {
                        let origin = around(&mut rng, lo, hi, 2.0);
                        let to = around(&mut rng, lo, hi, 0.0);
                        (origin, scaled(sub(to, origin), *pick(&mut rng, &LENGTHS)))
                    }
                    1 => (
                        around(&mut rng, lo, hi, 2.0),
                        scaled(any_way(&mut rng), *pick(&mut rng, &LENGTHS)),
                    ),
                    2 => {
                        let (_, point, normal) = on_surface(&mut rng, &triangles);
                        let side = sign(&mut rng);
                        let origin = add(point, scaled(normal, side * pick(&mut rng, &DISTANCES)));
                        (origin, sub(point, origin))
                    }
                    3 => {
                        let t = pick(&mut rng, &triangles);
                        let point = t[rng.below(3) as usize];
                        let middle = scaled(add(add(t[0], t[1]), t[2]), 1.0 / 3.0);
                        let origin = add(
                            point,
                            scaled(sub(point, middle), *pick(&mut rng, &DISTANCES)),
                        );
                        (origin, sub(point, origin))
                    }
                    4 => {
                        let t = pick(&mut rng, &triangles);
                        let k = rng.below(3) as usize;
                        let (a, b) = (t[k], t[(k + 1) % 3]);
                        let origin = add(a, scaled(sub(a, b), *pick(&mut rng, &DISTANCES)));
                        (origin, sub(b, origin))
                    }
                    5 => {
                        let t = pick(&mut rng, &triangles);
                        let normal = unit(cross(sub(t[1], t[0]), sub(t[2], t[0])));
                        let along = unit(sub(t[1], t[0]));
                        let off = *pick(&mut rng, &OFF_THE_PLANE) * sign(&mut rng);
                        let origin = add(sub(t[0], scaled(along, 0.05)), scaled(normal, off));
                        let direction = add(
                            along,
                            scaled(normal, pick(&mut rng, &TILTS) * sign(&mut rng)),
                        );
                        (origin, direction)
                    }
                    6 => {
                        let (_, point, _) = on_surface(&mut rng, &triangles);
                        (point, scaled(any_way(&mut rng), *pick(&mut rng, &LENGTHS)))
                    }
                    _ => {
                        let axis = family - 7;
                        let (other, third) = ((axis + 1) % 3, (axis + 2) % 3);
                        let mut origin = [0.0; 3];
                        if rng.unit() < 0.5 {
                            // Over a line of the mesh's own grid: through a corner.
                            let corner = pick(&mut rng, &triangles)[rng.below(3) as usize];
                            origin[other] = corner[other];
                            origin[third] = corner[third];
                        } else {
                            origin[other] = rng.range(lo[other] - 0.5, hi[other] + 0.5);
                            origin[third] = rng.range(lo[third] - 0.5, hi[third] + 0.5);
                        }
                        // A hair aside now and then, so the line is not exactly on a grid line.
                        origin[other] += pick(&mut rng, &HAIRS) * sign(&mut rng);
                        origin[axis] = lo[axis] - 0.5;
                        let mut direction = [0.0; 3];
                        direction[axis] = 1.0;
                        direction[third] = pick(&mut rng, &TILTS) * sign(&mut rng);
                        (origin, direction)
                    }
                };
                out.push(Ray {
                    family,
                    origin,
                    direction,
                });
            }
        }
        out
    }

    /// A hit as bits: compared to the bit, where `-0.0` and `0.0` are two numbers too.
    fn bits(hit: RayHit) -> [u64; 4] {
        [
            hit.distance_m.to_bits(),
            hit.normal[0].to_bits(),
            hit.normal[1].to_bits(),
            hit.normal[2].to_bits(),
        ]
    }

    /// Whether two cuts are the same to the bit, the entry and the exit.
    fn same(a: Option<Cut>, b: Option<Cut>) -> bool {
        match (a, b) {
            (None, None) => true,
            (Some(a), Some(b)) => bits(a.hit) == bits(b.hit) && bits(a.exit) == bits(b.exit),
            _ => false,
        }
    }

    /// The cut of a ray through a mesh is the same the old way (every triangle tested, the
    /// crossings sorted by their distance) and the new, through the grid over the placed
    /// triangles and through the whole scan of today: to the bit, the entry and the exit in
    /// the same order, for rays that graze, that run along a thin wall, and that go through
    /// shared edges and corners.
    #[test]
    fn the_cut_through_the_grid_is_the_one_the_whole_scan_gave() {
        let kinds = [
            MeshKind::Floor,
            MeshKind::Wall,
            MeshKind::House,
            MeshKind::Stairs,
            MeshKind::Statue,
        ];
        let mut meshes: Vec<(String, TriMesh)> = kinds
            .iter()
            .map(|kind| {
                (
                    format!("{} of {GREAT} triangles", kind.name()),
                    kind.mesh(GREAT),
                )
            })
            .collect();
        meshes.push((
            "a great wall of 65,522 triangles".to_string(),
            common::great_wall(),
        ));
        meshes.extend(kinds.iter().map(|kind| {
            (
                format!("{} of 1,000 triangles", kind.name()),
                kind.mesh(1_000),
            )
        }));
        let mut compared = 0u64;
        let mut met = 0u64;
        let mut per_family = vec![(0u64, 0u64); FAMILIES.len()];
        let mut grid_bytes = 0usize;
        let (tested_before, cells_before) = (ray_mesh_triangles_tested(), ray_mesh_cells_visited());
        let (mut tested_by_grids, mut tested_by_scans) = (0u64, 0u64);
        let mut tested_all = 0u64;
        for (name, mesh) in &meshes {
            let placed = PlacedMesh::of(mesh, None);
            let (cells, entries) = placed.grid_shape();
            grid_bytes += placed.grid_bytes();
            println!(
                "{name}: grid of {cells} cells over {} triangles, {entries} entries, {} bytes",
                mesh.triangle_count(),
                placed.grid_bytes()
            );
            // Fewer rays over a great mesh: every whole scan of it costs its triangles.
            let great = mesh.triangle_count() >= 10_000;
            let per = if great { 500 } else { 2_000 };
            let (tested0, cells0) = (ray_mesh_triangles_tested(), ray_mesh_cells_visited());
            for ray in seeded_rays(mesh, per) {
                let old = ray::cut_mesh_the_old_way(ray.origin, ray.direction, mesh);
                let whole = ray::cut_mesh(ray.origin, ray.direction, mesh);
                let grid = placed.cut(ray.origin, ray.direction);
                let said = format!(
                    "{} at {:?} along {:?} ({}): the old scan {:?}, the whole scan {:?}, the \
                     grid {:?}",
                    name, ray.origin, ray.direction, FAMILIES[ray.family], old, whole, grid
                );
                assert!(same(old, whole), "{}: the whole scan changed", said);
                assert!(same(old, grid), "{}: the grid answers another cut", said);
                for max_m in [0.0, 0.05, 1.0, 10.0, f64::INFINITY] {
                    // Asked only up to `max_m`: the same cut when its entry lies that near.
                    let old_within = old.filter(|cut| cut.hit.distance_m <= max_m);
                    assert!(
                        same(
                            old_within,
                            placed.cut_within(ray.origin, ray.direction, max_m)
                        ),
                        "{}: the cut within {max_m} m",
                        said
                    );
                    assert_eq!(
                        placed
                            .hit_within(ray.origin, ray.direction, max_m)
                            .is_some(),
                        old_within.is_some(),
                        "{}: whether anything is met within {max_m} m",
                        said
                    );
                }
                compared += 1;
                let hit = u64::from(old.is_some());
                met += hit;
                per_family[ray.family].0 += 1;
                per_family[ray.family].1 += hit;
            }
            let (tested, cells) = (
                ray_mesh_triangles_tested() - tested0,
                ray_mesh_cells_visited() - cells0,
            );
            tested_all += tested;
            if great {
                tested_by_grids += tested;
                tested_by_scans += FAMILIES.len() as u64 * per * mesh.triangle_count() as u64;
            }
            println!(
                "  {} rays: the grid tested {} triangles and visited {} cells ({:.1} a ray); \
                 the old way would test {}",
                FAMILIES.len() as u64 * per,
                tested,
                cells,
                tested as f64 / (FAMILIES.len() as u64 * per) as f64,
                (FAMILIES.len() as u64 * per) * mesh.triangle_count() as u64
            );
        }
        println!(
            "{compared} rays over {} meshes, {met} of them through a triangle; the grid tested \
             {tested_by_grids} triangles in all, {} cells; the grids take {grid_bytes} bytes",
            meshes.len(),
            ray_mesh_cells_visited() - cells_before
        );
        for ((rays, hits), family) in per_family.iter().zip(FAMILIES) {
            println!("  {family}: {hits} of {rays} rays through a triangle");
        }
        assert!(compared >= 50_000, "{compared} rays compared");
        assert!(
            met >= 10_000,
            "only {met} of {compared} rays met a mesh: the sweep says little"
        );
        // Every family but the grazing ones meets the mesh often: else it says nothing.
        for family in [0, 2, 3, 4, 6, 7, 8, 9] {
            assert!(
                per_family[family].1 >= 400,
                "{}: only {} of {} rays met the mesh",
                FAMILIES[family],
                per_family[family].1,
                per_family[family].0
            );
        }
        // Over the great meshes the grid tests a twentieth of what the whole scans did at
        // most, over rays chosen to be hard (a grazing ray or a scan line that runs along a
        // surface leads through many cells). A small mesh has little to gain and is not
        // counted.
        println!(
            "over the great meshes the grid tested {tested_by_grids} triangles where the whole \
             scans tested {tested_by_scans}"
        );
        assert!(
            tested_by_grids * 20 < tested_by_scans,
            "the grid tested {tested_by_grids} triangles where the whole scans tested \
             {tested_by_scans}: more than a twentieth"
        );
        assert_eq!(
            ray_mesh_triangles_tested() - tested_before,
            tested_all,
            "a ray outside the sweep tested a mesh"
        );
    }

    /// What a scene came to, a tick at a time, and what its rays looked at.
    struct Ran {
        hashes: Vec<u64>,
        events: Vec<Event>,
        casts: [u64; 6],
        placed: u64,
        tested: u64,
        cells: u64,
    }

    /// The scene `world`, stepped to rest, then `shots` fired and `ticks` stepped: the state
    /// hash after each tick and every event. Every ray places and scans a mesh again when
    /// `old` is set, as before 2026-12-27.
    fn run(world: World, shots: &[(EntityId, f64, f64)], ticks: u64, old: bool) -> Ran {
        use_placed_meshes(!old);
        let mut sim = Sim::new(world).unwrap();
        sim.step(30);
        let _ = sim.take_events();
        let casts0 = Caster::EVERY.map(casts_by);
        let (placed0, tested0, cells0) = (
            ray_meshes_placed(),
            ray_mesh_triangles_tested(),
            ray_mesh_cells_visited(),
        );
        for &(gun, yaw_deg, pitch_deg) in shots {
            sim.fire(gun, Some(yaw_deg), Some(pitch_deg)).unwrap();
        }
        let mut hashes = Vec::new();
        let mut events = Vec::new();
        for _ in 0..ticks {
            sim.step(1);
            hashes.push(sim.state_hash());
            events.extend(sim.take_events());
        }
        let ran = Ran {
            hashes,
            events,
            casts: std::array::from_fn(|k| casts_by(Caster::EVERY[k]) - casts0[k]),
            placed: ray_meshes_placed() - placed0,
            tested: ray_mesh_triangles_tested() - tested0,
            cells: ray_mesh_cells_visited() - cells0,
        };
        use_placed_meshes(true);
        ran
    }

    /// A death and a flight beside great meshes come to the same state the old way and the
    /// new: the state hash after every tick and every event, for a death between two great
    /// walls, for a round that flies through a great room for two ticks and a half (a cast at
    /// the mesh every substep), for sixty-five deaths at once, and beside a floor, a wall, a
    /// house, stairs and a statue.
    #[test]
    fn the_death_and_the_flight_are_the_same_the_old_way() {
        let (mut compared, mut casts_all) = (0u64, 0u64);
        let mut scenes: Vec<(String, World, Vec<(EntityId, f64, f64)>, u64)> = Vec::new();
        let (world, men) = common::corridors(1, 1);
        scenes.push((
            "one death between two great walls".to_string(),
            world,
            vec![(men[0].1, 0.0, 0.0)],
            150,
        ));
        // East is yaw 270 (`gamecraft_math::yaw_forward`); a hair off it meets a wall of
        // the room on the way, a hair down its floor.
        for (yaw_deg, pitch_deg) in [
            (270.0, 0.0),
            (270.3, 0.0),
            (269.7, 0.0),
            (270.0, -0.05),
            (270.0, 0.05),
            (270.05, 0.02),
        ] {
            let (world, gun) = common::a_great_room();
            scenes.push((
                format!("one round through a great room, yaw {yaw_deg}, pitch {pitch_deg}"),
                world,
                vec![(gun, yaw_deg, pitch_deg)],
                12,
            ));
        }
        let (world, men) = common::corridors(8, 65);
        scenes.push((
            "sixty-five deaths at once between great walls".to_string(),
            world,
            men.iter().map(|&(_, gun)| (gun, 0.0, 0.0)).collect(),
            90,
        ));
        for (kind, at, yaw_deg) in [
            (MeshKind::Wall, [0.0, 0.0, 0.5], 0.0),
            (MeshKind::House, [-2.0, 0.0, 2.0], 180.0),
            (MeshKind::Stairs, [0.0, 1.2, 1.05], 180.0),
            (MeshKind::Statue, [1.4, 0.0, 0.0], 90.0),
            (MeshKind::Floor, [0.0, 0.0, 0.5], 0.0),
        ] {
            let (world, men) = common::beside_a_mesh(kind, 65_000, at, yaw_deg);
            scenes.push((
                format!("one death beside {} of 65,000 triangles", kind.name()),
                world,
                vec![(men[0].1, yaw_deg, 0.0)],
                150,
            ));
        }
        for (name, world, shots, ticks) in scenes {
            let old = run(world.clone(), &shots, ticks, true);
            let new = run(world, &shots, ticks, false);
            compared += ticks;
            for (tick, (a, b)) in old.hashes.iter().zip(&new.hashes).enumerate() {
                assert_eq!(a, b, "{name}: the state after tick {}", tick + 1);
            }
            assert_eq!(old.events, new.events, "{name}: the events");
            assert_eq!(
                old.casts, new.casts,
                "{name}: the rays cast at a mesh, by who casts them"
            );
            let casts: u64 = new.casts.iter().sum();
            casts_all += casts;
            println!(
                "{name}: {ticks} ticks the same, {} casts at a mesh; the old way placed {} \
                 meshes and tested {} triangles; the grid tested {} triangles in {} cells",
                casts, old.placed, old.tested, new.tested, new.cells
            );
            assert_eq!(new.placed, 0, "{name}: a ray placed a mesh again");
        }
        println!(
            "{compared} ticks of scenes compared, the old way and the new, {casts_all} casts at \
             a mesh"
        );
        assert!(
            casts_all >= 150,
            "only {casts_all} rays met a mesh in the scenes: they say little"
        );
    }

    /// A rifle with a spread of 2 mrad that fires five rounds a second.
    fn rifle() -> Launcher {
        Launcher {
            muzzle_velocity_mps: 800.0,
            mass_kg: 0.0109,
            ballistic_coefficient: 200.0,
            dispersion_mrad: 2.0,
            rate_s: 0.2,
            magazine: 30,
            reload_s: 2.0,
            damage_per_joule: 0.05,
            muzzle_height_m: 1.5,
            max_flight_s: 60.0,
            sound_range_m: 400.0,
            ..Launcher::default()
        }
    }

    /// A soldier of `team` at `at`, facing `yaw_deg`, with a health of 100 and a rifle, who
    /// spots an enemy in a second and reacts in three tenths of one.
    fn soldier(w: &mut World, name: &str, at: [f64; 3], yaw_deg: f64, team: &str) -> EntityId {
        w.add_entity(EntityDraft {
            name: name.into(),
            position: at,
            rotation_y_deg: yaw_deg,
            components: vec![
                Component::Character(Character::default()),
                Component::Health(Health::default()),
                Component::Launcher(rifle()),
                Component::Behaviour(Behaviour {
                    mode: BehaviourMode::Guard,
                    team: team.into(),
                    view_range_m: 160.0,
                    spot_time_s: 1.0,
                    reaction_s: 0.3,
                    ..Behaviour::default()
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
    }

    /// A street of 120 m: eleven great mesh walls along its middle, 9 m wide and 3 m apart,
    /// each a model of its own; sixty soldiers 4 m apart. Across the street (`along` false):
    /// thirty in red 3 m south of the walls facing north and thirty in blue 3 m north facing
    /// south, who see each other through the gaps and whose rounds cross the street in a tick.
    /// Along it (`along` true): thirty in red on the south side facing east from the west end
    /// and thirty in blue on the same side facing west from the east end, 12 to 116 m from
    /// each other, a quarter of a metre from the faces of the walls, whose lines and rounds
    /// run the street beside every wall without meeting one: the spatial index offers a ray
    /// only the entities whose box (and a centimetre) its way passes through, so a great wall
    /// beside a ray costs nothing in either way, and only the lines a wall blocks and the
    /// rounds that meet one cast at it.
    fn the_street(along: bool) -> World {
        let mut world = World::new("a street of great walls", 2026_1227);
        world.terrain = Some(Terrain {
            size_m: 512.0,
            cell_m: 4.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Terrain::default()
        });
        world.environment.time_of_day_h = 12.0;
        world.environment.wind_speed_mps = 0.0;
        let mut measured = common::Measured::default();
        for k in -5i64..=5 {
            let asset = format!("models/wall-{k}.glb");
            measured.mesh(&asset, "wall_collider", common::great_wall());
            common::mesh_entity(
                &mut world,
                &format!("wall {k}"),
                &asset,
                [12.0 * k as f64, 0.0, 0.0],
            );
        }
        measured.give(&mut world);
        for n in 0..30 {
            let x = -58.0 + 4.0 * f64::from(n);
            if along {
                // East is yaw 270 and west 90 (`gamecraft_math::yaw_forward`).
                soldier(&mut world, &format!("red {n}"), [x, 0.0, 0.3], 270.0, "red");
                soldier(
                    &mut world,
                    &format!("blue {n}"),
                    [x + 64.0, 0.0, 0.3],
                    90.0,
                    "blue",
                );
            } else {
                soldier(&mut world, &format!("red {n}"), [x, 0.0, 3.0], 0.0, "red");
                soldier(
                    &mut world,
                    &format!("blue {n}"),
                    [x + 2.0, 0.0, -3.0],
                    180.0,
                    "blue",
                );
            }
        }
        world
    }

    /// What the fight came to a tick at a time: the state hash, the rays cast at a mesh by
    /// each caller, the triangles tested, the cells visited, the meshes placed again, the
    /// rounds in flight, and how long the world took to be taken over.
    struct Fight {
        hashes: Vec<u64>,
        casts: Vec<[u64; 6]>,
        tested: Vec<u64>,
        cells: Vec<u64>,
        placed: Vec<u64>,
        rounds: Vec<u64>,
        names: std::collections::BTreeMap<String, u64>,
        taken_over_ms: f64,
    }

    /// The fight of the street for `ticks`, every ray placing and scanning a mesh again when
    /// `old` is set.
    fn fight(along: bool, old: bool, ticks: u64) -> Fight {
        use_placed_meshes(!old);
        let mut world = the_street(along);
        world.seed = 2026_1227;
        let start = Instant::now();
        let mut sim = Sim::new(world).unwrap();
        let taken_over_ms = start.elapsed().as_secs_f64() * 1e3;
        sim.step(30);
        let _ = sim.take_events();
        let mut out = Fight {
            hashes: Vec::new(),
            casts: Vec::new(),
            tested: Vec::new(),
            cells: Vec::new(),
            placed: Vec::new(),
            rounds: Vec::new(),
            names: std::collections::BTreeMap::new(),
            taken_over_ms,
        };
        for _ in 0..ticks {
            let casts0 = Caster::EVERY.map(casts_by);
            let (placed0, tested0, cells0) = (
                ray_meshes_placed(),
                ray_mesh_triangles_tested(),
                ray_mesh_cells_visited(),
            );
            sim.step(1);
            out.hashes.push(sim.state_hash());
            out.casts.push(std::array::from_fn(|k| {
                casts_by(Caster::EVERY[k]) - casts0[k]
            }));
            out.placed.push(ray_meshes_placed() - placed0);
            out.tested.push(ray_mesh_triangles_tested() - tested0);
            out.cells.push(ray_mesh_cells_visited() - cells0);
            out.rounds.push(sim.projectiles().len() as u64);
            for event in sim.take_events() {
                *out.names.entry(event.kind.name().to_string()).or_default() += 1;
            }
        }
        use_placed_meshes(true);
        out
    }

    /// What the rays of a tick look at in a fight of thirty against thirty in a street of
    /// great mesh walls, by who casts them: counted, not timed, and the old way and the new
    /// come to the same state for as long as both run. A measurement: run it in a release
    /// build with `--features profile`, `--ignored --nocapture`.
    #[test]
    #[ignore = "a measurement: it asserts the state only where both ways ran"]
    fn a_fight_of_thirty_against_thirty_in_a_street_of_great_walls() {
        for along in [false, true] {
            the_fight(along);
        }
    }

    /// The measurement of the fight in the street, along it or across it.
    fn the_fight(along: bool) {
        let (short, long) = (60u64, 600u64);
        let old = fight(along, true, short);
        let new = fight(along, false, long);
        for (tick, (a, b)) in old.hashes.iter().zip(&new.hashes).enumerate() {
            assert_eq!(a, b, "the state of the fight after tick {}", tick + 1);
        }
        let mean = |of: &[u64]| of.iter().sum::<u64>() as f64 / of.len() as f64;
        let most = |of: &[u64]| of.iter().copied().max().unwrap_or(0);
        println!(
            "a fight of 30 against 30 in a street of eleven great walls, {}: the world is taken \
             over in {:.0} ms with the placed meshes ({:.0} ms the old way); rounds in flight: \
             {:.0} a tick at most, {:.1} at mean; fired {:?}, down {:?}",
            if along { "along it" } else { "across it" },
            new.taken_over_ms,
            old.taken_over_ms,
            most(&new.rounds),
            mean(&new.rounds),
            new.names.get("fired"),
            new.names.get("down").or(new.names.get("collapse"))
        );
        println!("events: {:?}", new.names);
        for (what, of) in [("the old way", &old), ("the placed meshes", &new)] {
            let ticks = of.hashes.len() as f64;
            let casts: Vec<u64> = (0..6)
                .map(|k| of.casts.iter().map(|casts| casts[k]).sum())
                .collect();
            let all: u64 = casts.iter().sum();
            println!(
                "{what}, {} ticks: {} rays cast at a mesh ({:.0} a tick); meshes placed again \
                 {} a tick at most; triangles tested {:.0} a tick at mean, {} at most; cells \
                 visited {:.0} a tick at mean, {} at most",
                of.hashes.len(),
                all,
                all as f64 / ticks,
                most(&of.placed),
                mean(&of.tested),
                most(&of.tested),
                mean(&of.cells),
                most(&of.cells),
            );
            for (caster, casts) in Caster::EVERY.into_iter().zip(casts) {
                println!(
                    "  {:<7} {:>9} casts, {:>9.1} a tick",
                    caster.name(),
                    casts,
                    casts as f64 / ticks
                );
            }
        }
        let rounds: f64 = new.rounds.iter().map(|&n| n as f64).sum();
        let round_casts: u64 = new
            .casts
            .iter()
            .map(|casts| casts[Caster::Rounds as usize])
            .sum();
        println!(
            "{} rounds a tick in flight made {} casts: {:.2} casts a round a tick",
            rounds / new.hashes.len() as f64,
            round_casts,
            round_casts as f64 / rounds.max(1.0)
        );
    }
}
use std::collections::BTreeMap;

use gamecraft_sim::{copied_elements, sim_copies};
use gamecraft_world::{
    Component, EntityDraft, EntityId, Model, ModelBounds, ModelCollider, ModelMesh, ModelMeshes,
    Scale, Terrain, TerrainEdit, TerrainSource, World,
};

use crate::common::MeshKind;

/// Nobody: an id no entity has, for a question that skips nobody.
const NOBODY: EntityId = EntityId(2_000_000_000);

/// What the floors of these tests are made of, as their meshes name it.
const STONE: &str = "stone";

/// The height of the top of a floor placed at `at`: the mesh's own top is at 0.
const FLOOR_Y: f64 = 0.3;

fn stone() -> Option<String> {
    Some(STONE.to_string())
}

/// The measured models of a test's world, each mesh naming what it is made of.
#[derive(Default)]
struct Made {
    bounds: BTreeMap<String, ModelBounds>,
    meshes: BTreeMap<String, ModelMeshes>,
}

impl Made {
    /// A model `asset` whose `trimesh` collider is the flat floor of 2,000 triangles, made
    /// of [`STONE`].
    fn floor(&mut self, asset: &str) {
        let mesh = MeshKind::Floor.mesh(2_000);
        let (mut min, mut max) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for point in &mesh.positions {
            for k in 0..3 {
                min[k] = min[k].min(point[k]);
                max[k] = max[k].max(point[k]);
            }
        }
        self.bounds
            .insert(asset.to_string(), ModelBounds { min, max });
        self.meshes.insert(
            asset.to_string(),
            ModelMeshes {
                meshes: vec![ModelMesh {
                    name: "floor_collider".to_string(),
                    material: Some(STONE.to_string()),
                    mesh,
                }],
                notes: Vec::new(),
            },
        );
    }

    /// Hands what was collected to `world`.
    fn give(self, world: &mut World) {
        world.set_model_bounds(self.bounds);
        world.set_model_meshes(self.meshes);
    }
}

/// A world of flat ground.
fn flat() -> World {
    let mut world = World::new("the placed meshes", 2026_1227);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    world
}

/// A model entity `name` that shows `asset` with the `trimesh` collider, solid, at `at`.
fn floor_entity(world: &mut World, asset: &str, at: [f64; 3]) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "floor".to_string(),
            position: at,
            components: vec![Component::Model(Model {
                asset: asset.to_string(),
                scale: 1.0,
                solid: true,
                collider: ModelCollider::Trimesh,
                visible: true,
                lod_distances_m: None,
                draw_distance_m: None,
                attachments: Vec::new(),
                wears: Vec::new(),
                emissive: None,
            })],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// What lies under `(x, z)` where a floor's top would be: a ray straight down, as the
/// simulation asks it for the ground under a character's feet ([`Sim::surface_under`]).
fn under(sim: &Sim, x: f64, z: f64) -> Option<String> {
    sim.surface_under(NOBODY, [x, FLOOR_Y, z])
}

/// The placed meshes follow the world: a change to the entity (`entity.set`: moved, scaled),
/// a dig, and cells that stream in and out of it all leave a ray meeting what stands there
/// now, and nothing where it stood before.
#[test]
fn the_placed_meshes_follow_the_world() {
    let mut world = flat();
    let mut made = Made::default();
    made.floor("models/floor-a.glb");
    made.floor("models/floor-b.glb");
    let a = floor_entity(&mut world, "models/floor-a.glb", [0.0, FLOOR_Y, 0.0]);
    made.give(&mut world);
    let mut sim = Sim::new(world).unwrap();
    sim.step(5);
    assert_eq!(
        under(&sim, 0.0, 0.0),
        stone(),
        "the floor is under the origin"
    );
    assert_eq!(under(&sim, 5.5, 0.0), None, "the floor is 6 m wide");
    assert_eq!(under(&sim, 20.0, 0.0), None, "nothing at 20 m");

    // entity.set: the floor is moved.
    let mut moved = sim.world().clone();
    moved.entity_mut(a).unwrap().position = [20.0, FLOOR_Y, 0.0];
    sim.replace_world(moved).unwrap();
    sim.step(2);
    assert_eq!(
        under(&sim, 0.0, 0.0),
        None,
        "the floor is no longer under the origin"
    );
    assert_eq!(
        under(&sim, 20.0, 0.0),
        stone(),
        "it is where it was moved to"
    );

    // entity.set: the floor is made twice as wide.
    let mut scaled = sim.world().clone();
    scaled.entity_mut(a).unwrap().scale = Scale {
        x: 2.0,
        y: 1.0,
        z: 2.0,
    };
    sim.replace_world(scaled).unwrap();
    sim.step(2);
    assert_eq!(
        under(&sim, 25.5, 0.0),
        stone(),
        "twice as wide, it reaches 6 m from where it stands"
    );
    assert_eq!(under(&sim, 26.5, 0.0), None, "and no further");

    // A dig under it: the ground is taken from under the floor, which stays where it is.
    let mut dug = sim.world().clone();
    dug.terrain
        .as_mut()
        .unwrap()
        .edits
        .push(TerrainEdit::Lower {
            center: [20.0, 0.0],
            radius_m: 4.0,
            strength_m: 0.5,
            falloff: 0.5,
        });
    sim.replace_world(dug).unwrap();
    sim.step(5);
    assert_eq!(under(&sim, 25.5, 0.0), stone(), "the floor stayed");
    assert_eq!(
        under(&sim, 0.0, 0.0),
        None,
        "and nothing came to the origin"
    );

    // A cell streams in with a floor of its own, and streams out again.
    let mut streamed = sim.world().clone();
    let b = floor_entity(&mut streamed, "models/floor-b.glb", [-20.0, FLOOR_Y, 0.0]);
    sim.replace_world(streamed).unwrap();
    sim.step(2);
    assert_eq!(
        under(&sim, -20.0, 0.0),
        stone(),
        "the cell that came in brings its floor"
    );
    assert_eq!(under(&sim, 25.5, 0.0), stone(), "and leaves the first");
    let mut left = sim.world().clone();
    left.remove_entity(b);
    sim.replace_world(left).unwrap();
    sim.step(2);
    assert_eq!(
        under(&sim, -20.0, 0.0),
        None,
        "the cell that went out took its floor"
    );
    assert_eq!(under(&sim, 25.5, 0.0), stone(), "and leaves the first");
}

/// A copy of a simulation shares the placed meshes of its world with the one it copies: it
/// copies no triangle and no cell of theirs.
#[test]
fn a_copy_of_a_simulation_shares_the_placed_meshes() {
    let copied = |lanes: u64| {
        let (world, _) = common::corridors(lanes, 1);
        let mut sim = Sim::new(world).unwrap();
        sim.step(2);
        let (before, copies) = (copied_elements(), sim_copies());
        drop(sim.clone());
        (copied_elements() - before, sim_copies() - copies)
    };
    let (without, copies) = copied(0);
    let (with, copies_again) = copied(1);
    assert_eq!((copies, copies_again), (1, 1));
    println!(
        "a copy copies {without} elements without the walls and {with} between two great \
         walls of 65,522 triangles"
    );
    assert!(
        with <= without + 64,
        "a copy between two great walls copied {with} elements against {without} without \
         them: it copied of the placed meshes"
    );
}
