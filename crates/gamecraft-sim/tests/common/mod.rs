//! Small worlds built in code, shared by the integration tests.

#![allow(dead_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::BTreeMap;

use gamecraft_math::yaw_forward;
use gamecraft_math::{Portable, deg_to_rad};
use gamecraft_sim::{Input, Sim};
use gamecraft_world::{
    Body, Character, Component, Entity, EntityDraft, EntityId, Health, Launcher, Material, Model,
    ModelBounds, ModelCollider, ModelMesh, ModelMeshes, RunoffCell, Shape, ShapeKind, Sway,
    Terrain, TerrainSource, TriMesh, World,
};

/// The same character with a sight line that does not wander: its `sway` block all zero, a
/// rifle fixed in a rest. For a test that checks where rounds go in a closed form: the
/// engine's own sway would wander them (`docs/design/ballistics.md`, *The sway of the sight
/// line*).
pub fn at_rest(character: Character) -> Character {
    Character {
        sway: Some(Sway {
            stand_mrad: 0.0,
            crouch_mrad: 0.0,
            prone_mrad: 0.0,
            ..Sway::default()
        }),
        ..character
    }
}

/// A world with flat terrain at `height_m`, 256 m square, cells of 4 m.
pub fn flat_world(height_m: f64) -> World {
    let mut world = World::new("test", 7);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m },
        ..Default::default()
    });
    world
}

/// A flat world `size_m` wide of asphalt, which takes no water, at `rain`: the terrain in
/// samples of 8 m, the layer's cells of the default width, 4 m.
pub fn wide_asphalt(size_m: f64, rain: f64) -> World {
    let mut world = World::new("wide", 1);
    world.terrain = Some(Terrain {
        size_m,
        cell_m: 8.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        material: Some("asphalt".to_owned()),
        ..Terrain::default()
    });
    world.materials.insert("asphalt".to_owned(), material());
    world.environment.rain = rain;
    world
}

/// A material of a world under the name of one of the engine's surfaces.
pub fn material() -> Material {
    Material {
        spall: None,
        effect: None,
        resistance_mpa: 5.0,
        hard: false,
        ricochet_deg: 0.0,
        deflect_mrad_per_m: 0.0,
        density_kg_m3: Some(1600.0),
        wear: None,
    }
}

/// The films of a full layer over a flat world 8 km wide, as a kept run left them: 32,768
/// cells of the layer's 4 m, where the rain's sweep visited first, scattered over the map;
/// 2 to 4.9 mm of water on each, and on one in 256 of them 5 to 15 mm (deep enough to be
/// drawn). `clear` names cells that, with those round them, hold no film. Until the sheet
/// (`docs/design/run-water.md`, *The sheet*) the rain made such a layer within seconds; now
/// the rain stands on the sheet, and the layer is what a pour, a source or a kept run leaves.
pub fn kept_films(clear: &[[i64; 2]]) -> Vec<RunoffCell> {
    let cells = 2048_u64 * 2048;
    let stride = ((cells as f64 * 0.618) as u64).max(1) | 1;
    let mut films = Vec::new();
    for n in 1.. {
        if films.len() == gamecraft_world::limits::RUNOFF_CELLS_MAX {
            break;
        }
        let i = (n * stride) % cells;
        let cell = [-1024 + (i % 2048) as i64, -1024 + (i / 2048) as i64];
        if clear
            .iter()
            .any(|c| (cell[0] - c[0]).abs() <= 1 && (cell[1] - c[1]).abs() <= 1)
        {
            continue;
        }
        let depth_m = if n % 256 == 0 {
            0.005 + 0.01 * ((n / 256 % 11) as f64 / 10.0)
        } else {
            0.002 + 0.0029 * ((n % 16) as f64 / 15.0)
        };
        films.push(RunoffCell {
            cell,
            depth_m,
            wetness: 0.0,
        });
    }
    // The document's cells are in the order of their index.
    films.sort_unstable_by_key(|cell| cell.cell);
    films
}

/// A world with rolling noise terrain, 256 m square, cells of 2 m.
pub fn noise_world(seed: u64, relief_m: f64, feature_m: f64) -> World {
    let mut world = World::new("noise", seed);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Noise {
            seed,
            relief_m,
            feature_m,
            octaves: 3,
            roughness: 0.5,
        },
        ..Default::default()
    });
    world
}

/// Adds a default character standing at `position`.
pub fn add_character(world: &mut World, position: [f64; 3]) -> EntityId {
    add_character_with(world, position, Character::default())
}

/// Adds a character with the given parameters at `position`.
pub fn add_character_with(world: &mut World, position: [f64; 3], character: Character) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "hero".to_string(),
            position,
            components: vec![Component::Character(character)],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// Adds a shape entity.
pub fn add_shape(
    world: &mut World,
    kind: ShapeKind,
    size: [f64; 3],
    position: [f64; 3],
    rotation_y_deg: f64,
    solid: bool,
) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: kind.name().to_string(),
            position,
            rotation_y_deg,
            components: vec![Component::Shape(Shape {
                visible: true,
                kind,
                size,
                color: [0.5, 0.5, 0.5],
                solid,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// Adds a solid prism: `outline` and `holes` in the entity's own frame (x, z), `height_m`
/// high, standing on `position`, turned by `rotation_y_deg`.
pub fn add_prism(
    world: &mut World,
    outline: Vec<[f64; 2]>,
    holes: Vec<Vec<[f64; 2]>>,
    height_m: f64,
    position: [f64; 3],
    rotation_y_deg: f64,
) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "prism".to_string(),
            position,
            rotation_y_deg,
            components: vec![Component::Shape(Shape {
                kind: ShapeKind::Prism,
                outline,
                holes,
                height_m: Some(height_m),
                solid: true,
                visible: true,
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// The rings of `entity`'s prism on the world axes, turned by its yaw and placed at its
/// position.
pub fn world_rings(entity: &Entity) -> Vec<Vec<[f64; 2]>> {
    let orientation = entity.orientation();
    entity
        .shape()
        .expect("a prism")
        .prism_rings(entity.scale)
        .iter()
        .map(|ring| {
            ring.iter()
                .map(|&[lx, lz]| {
                    let c = orientation.turn([lx, 0.0, lz]);
                    [entity.position[0] + c[0], entity.position[2] + c[2]]
                })
                .collect()
        })
        .collect()
}

/// Horizontal distance from point `p` (x, z) to the walls of a prism's `rings` on the world
/// axes; negative inside the solid.
pub fn prism_distance(p: [f64; 2], rings: &[Vec<[f64; 2]>]) -> f64 {
    use gamecraft_world::prism::{contains, nearest_on_rings};
    let distance = nearest_on_rings(rings, p).map_or(f64::NAN, |(_, d2)| d2.sqrt());
    if contains(rings, p) {
        -distance
    } else {
        distance
    }
}

/// An input walking along the facing `yaw_deg`.
pub fn walk(yaw_deg: f64) -> Input {
    Input {
        forward: 1.0,
        yaw_deg,
        ..Input::default()
    }
}

/// The position of an entity in the running world.
pub fn pos(sim: &Sim, id: EntityId) -> [f64; 3] {
    sim.world().entity(id).unwrap().position
}

/// Horizontal distance from point `p` (x, z) to the footprint of a box centred on `c` with half
/// extents `half` (x, z), rotated by `rotation_y_deg`. Negative inside.
pub fn box_distance(p: [f64; 2], c: [f64; 2], half: [f64; 2], rotation_y_deg: f64) -> f64 {
    let (s, co) = deg_to_rad(rotation_y_deg).psin_cos();
    let dx = p[0] - c[0];
    let dz = p[1] - c[1];
    // World to local: the inverse of the rotation counter-clockwise seen from above.
    let lx = dx * co - dz * s;
    let lz = dx * s + dz * co;
    let qx = lx.abs() - half[0];
    let qz = lz.abs() - half[1];
    if qx <= 0.0 && qz <= 0.0 {
        qx.max(qz)
    } else {
        let ox = qx.max(0.0);
        let oz = qz.max(0.0);
        (ox * ox + oz * oz).sqrt()
    }
}

/// Lets new bodies settle on the ground: one tick without input.
pub fn settle(sim: &mut Sim) {
    sim.step(1);
}

/// Health of 100 at `current`.
pub fn health(current: f64) -> Health {
    Health {
        max: 100.0,
        current,
        armor: 0.0,
        blood_volume_ml: None,
        bleed_down_share: None,
        incapacitation: None,
    }
}

/// A gun right by the body at `at`, on the side `from_deg` of it (its muzzle 1.1 m up), that
/// kills a character with one round when it fires back along `from_deg`.
pub fn gun(world: &mut World, at: [f64; 3], from_deg: f64) -> EntityId {
    let f = yaw_forward(from_deg);
    world
        .add_entity(EntityDraft {
            name: "gun".to_string(),
            position: [at[0] + 0.36 * f.x, at[1], at[2] + 0.36 * f.z],
            components: vec![Component::Launcher(Launcher {
                muzzle_velocity_mps: 922.0,
                mass_kg: 0.00402,
                dispersion_mrad: 0.0,
                damage_per_joule: 1.0,
                muzzle_height_m: 1.1,
                sound_range_m: 0.0,
                ..Launcher::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A sheet of `side` by `side` cells of `cell_m`, waved by `wave_m`: level (its far edge at
/// +z), or a wall that faces along z (its base at y = 0). Both span `side * cell_m` across,
/// from `-side * cell_m / 2`.
pub fn sheet(side: u32, cell_m: f64, wave_m: f64, wall: bool) -> (Vec<[f64; 3]>, Vec<[u32; 3]>) {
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

/// The measured models of a test's world, handed to it at once ([`Measured::give`]): a world
/// takes every model's bounds and every model's meshes in one go, and a later call replaces an
/// earlier one, so they are collected here first.
#[derive(Default)]
pub struct Measured {
    bounds: BTreeMap<String, ModelBounds>,
    meshes: BTreeMap<String, ModelMeshes>,
}

impl Measured {
    /// A model `asset` whose `trimesh` collider is the one collision mesh `mesh` of `name`, as
    /// the host measures it: in the axes of the model. Its bounds are the box around the mesh.
    pub fn mesh(&mut self, asset: &str, name: &str, mesh: TriMesh) {
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for point in &mesh.positions {
            for ((lo, hi), v) in min.iter_mut().zip(max.iter_mut()).zip(point) {
                *lo = lo.min(*v);
                *hi = hi.max(*v);
            }
        }
        self.bounds
            .insert(asset.to_string(), ModelBounds { min, max });
        self.meshes.insert(
            asset.to_string(),
            ModelMeshes {
                meshes: vec![ModelMesh {
                    name: name.to_string(),
                    material: None,
                    mesh,
                }],
                notes: Vec::new(),
            },
        );
    }

    /// Hands what was collected to `world`.
    pub fn give(self, world: &mut World) {
        world.set_model_bounds(self.bounds);
        world.set_model_meshes(self.meshes);
    }
}

/// The mesh of a great wall: 181 by 181 cells (65,522 triangles, the most a model may have),
/// 9.05 m wide and 9.05 m high, its faces along z and waved 0.1 m, its base at the origin.
pub fn great_wall() -> TriMesh {
    let (points, triangles) = sheet(181, 0.05, 0.1, true);
    TriMesh::new(points, triangles.into_iter().flatten().collect())
}

/// The mesh of a great room: 36 m long, 3 m wide and 3 m high, its floor at y = 0, from
/// x = -4.5 to 31.5 and z = 0 to 3: six faces of 73 by 73 cells (63,948 triangles). A round
/// fired along it from end to end passes through the room's box for two ticks and a half, and
/// every substep of that is a cast at the mesh.
pub fn great_room() -> TriMesh {
    let (lo, hi) = (-4.5, 31.5);
    let n = 73;
    joined(&[
        quad(
            [lo, 0.0, 0.0],
            [hi, 0.0, 0.0],
            [hi, 0.0, 3.0],
            [lo, 0.0, 3.0],
            n,
        ),
        quad(
            [lo, 3.0, 0.0],
            [hi, 3.0, 0.0],
            [hi, 3.0, 3.0],
            [lo, 3.0, 3.0],
            n,
        ),
        quad(
            [lo, 0.0, 0.0],
            [hi, 0.0, 0.0],
            [hi, 3.0, 0.0],
            [lo, 3.0, 0.0],
            n,
        ),
        quad(
            [lo, 0.0, 3.0],
            [hi, 0.0, 3.0],
            [hi, 3.0, 3.0],
            [lo, 3.0, 3.0],
            n,
        ),
        quad(
            [lo, 0.0, 0.0],
            [lo, 0.0, 3.0],
            [lo, 3.0, 3.0],
            [lo, 3.0, 0.0],
            n,
        ),
        quad(
            [hi, 0.0, 0.0],
            [hi, 0.0, 3.0],
            [hi, 3.0, 3.0],
            [hi, 3.0, 0.0],
            n,
        ),
    ])
}

/// A world of flat ground whose one solid entity is a great room ([`great_room`]), a crate far
/// off ([`a_crate_far_off`]) and a gun at the room's west end, a hand's width from its floor
/// ([`gun`]): a round it fires east (yaw 270) flies through the room's box to its far end. The
/// world and the gun.
pub fn a_great_room() -> (World, EntityId) {
    let mut world = World::new("a round through a great room", 2026_1227);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    let mut measured = Measured::default();
    measured.mesh("models/room.glb", "room_collider", great_room());
    mesh_entity(&mut world, "the room", "models/room.glb", [0.0; 3]);
    measured.give(&mut world);
    a_crate_far_off(&mut world);
    let gun = gun(&mut world, [-4.0, 0.0, 1.5], 0.0);
    (world, gun)
}

/// A model entity `name` that shows `asset` with the `trimesh` collider, solid, at `at`.
pub fn mesh_entity(world: &mut World, name: &str, asset: &str, at: [f64; 3]) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: name.to_string(),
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

/// Triangles as a mesh takes them: the points, and the three corners of each triangle.
pub type Triangles = (Vec<[f64; 3]>, Vec<u32>);

/// A surface of `cells` by `cells` cells, each split in two triangles: the point where column
/// `c` (0 to `cells`) meets row `r` is `at(c, r, cells)`.
pub fn grid(cells: u32, at: impl Fn(u32, u32, u32) -> [f64; 3]) -> Triangles {
    let side = cells + 1;
    let mut points = Vec::with_capacity((side * side) as usize);
    for r in 0..=cells {
        for c in 0..=cells {
            points.push(at(c, r, cells));
        }
    }
    let mut indices = Vec::new();
    for r in 0..cells {
        for c in 0..cells {
            let a = r * side + c;
            indices.extend_from_slice(&[a, a + side + 1, a + 1, a, a + side, a + side + 1]);
        }
    }
    (points, indices)
}

/// A flat quad with its corners in order round it: from `a` along to `b`, and from `a`
/// along to `d`.
pub fn quad(a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3], cells: u32) -> Triangles {
    let mix = |p: [f64; 3], q: [f64; 3], t: f64| std::array::from_fn(|i| p[i] + (q[i] - p[i]) * t);
    grid(cells, |col, row, cells| {
        let (u, v) = (
            f64::from(col) / f64::from(cells),
            f64::from(row) / f64::from(cells),
        );
        let ab = mix(a, b, u);
        let dc = mix(d, c, u);
        mix(ab, dc, v)
    })
}

/// Several surfaces as one mesh.
pub fn joined(parts: &[Triangles]) -> TriMesh {
    let mut points = Vec::new();
    let mut indices = Vec::new();
    for (part_points, part_indices) in parts {
        let first = points.len() as u32;
        points.extend_from_slice(part_points);
        indices.extend(part_indices.iter().map(|&i| first + i));
    }
    TriMesh::new(points, indices)
}

/// What a mesh is, for the measurements and the tests of a body that falls beside one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeshKind {
    /// A flat floor, 6 m by 6 m, its top at y = 0.
    Floor,
    /// A wall 9 m wide and 9 m high facing along z, waved 0.08 m, its base at y = 0.
    Wall,
    /// A house 6 m by 5 m, 3 m to the walls and 4 m to the ridge, a door 1 m by 2 m in its
    /// front wall (z = 2.5), its floor at y = 0.
    House,
    /// Eight steps 2 m wide rising towards +z, 0.3 m a step.
    Stairs,
    /// A dense ball of a statue: a sphere of 0.5 m standing on the ground.
    Statue,
}

impl MeshKind {
    /// Its name.
    pub fn name(self) -> &'static str {
        match self {
            MeshKind::Floor => "a flat floor",
            MeshKind::Wall => "a wall",
            MeshKind::House => "a house",
            MeshKind::Stairs => "stairs",
            MeshKind::Statue => "a dense statue",
        }
    }

    /// The mesh with about `triangles` triangles: every surface of it gets its share of cells.
    pub fn mesh(self, triangles: u32) -> TriMesh {
        // Cells along a side of each of `surfaces` quads for `triangles` triangles in all.
        let cells = |surfaces: u32| {
            ((f64::from(triangles) / f64::from(2 * surfaces))
                .sqrt()
                .floor() as u32)
                .max(1)
        };
        match self {
            MeshKind::Floor => joined(&[quad(
                [-3.0, 0.0, -3.0],
                [3.0, 0.0, -3.0],
                [3.0, 0.0, 3.0],
                [-3.0, 0.0, 3.0],
                cells(1),
            )]),
            MeshKind::Wall => joined(&[grid(cells(1), |c, r, n| {
                let over = |v: u32| f64::from(v) / f64::from(n);
                [
                    -4.5 + 9.0 * over(c),
                    9.0 * over(r),
                    0.02 * f64::from((c * 7 + r * 13) % 5),
                ]
            })]),
            MeshKind::House => {
                let n = cells(9);
                joined(&[
                    quad(
                        [-3.0, 0.0, -2.5],
                        [3.0, 0.0, -2.5],
                        [3.0, 0.0, 2.5],
                        [-3.0, 0.0, 2.5],
                        n,
                    ),
                    quad(
                        [-3.0, 0.0, -2.5],
                        [3.0, 0.0, -2.5],
                        [3.0, 3.0, -2.5],
                        [-3.0, 3.0, -2.5],
                        n,
                    ),
                    quad(
                        [-3.0, 0.0, -2.5],
                        [-3.0, 0.0, 2.5],
                        [-3.0, 3.0, 2.5],
                        [-3.0, 3.0, -2.5],
                        n,
                    ),
                    quad(
                        [3.0, 0.0, -2.5],
                        [3.0, 0.0, 2.5],
                        [3.0, 3.0, 2.5],
                        [3.0, 3.0, -2.5],
                        n,
                    ),
                    quad(
                        [-3.0, 0.0, 2.5],
                        [-0.5, 0.0, 2.5],
                        [-0.5, 3.0, 2.5],
                        [-3.0, 3.0, 2.5],
                        n,
                    ),
                    quad(
                        [0.5, 0.0, 2.5],
                        [3.0, 0.0, 2.5],
                        [3.0, 3.0, 2.5],
                        [0.5, 3.0, 2.5],
                        n,
                    ),
                    quad(
                        [-0.5, 2.0, 2.5],
                        [0.5, 2.0, 2.5],
                        [0.5, 3.0, 2.5],
                        [-0.5, 3.0, 2.5],
                        n,
                    ),
                    quad(
                        [-3.0, 3.0, -2.5],
                        [3.0, 3.0, -2.5],
                        [3.0, 4.0, 0.0],
                        [-3.0, 4.0, 0.0],
                        n,
                    ),
                    quad(
                        [-3.0, 4.0, 0.0],
                        [3.0, 4.0, 0.0],
                        [3.0, 3.0, 2.5],
                        [-3.0, 3.0, 2.5],
                        n,
                    ),
                ])
            }
            MeshKind::Stairs => {
                let n = cells(16);
                let mut parts = Vec::new();
                for step in 0..8 {
                    let (y, z) = (0.3 * f64::from(step + 1), 0.3 * f64::from(step));
                    parts.push(quad(
                        [-1.0, y, z],
                        [1.0, y, z],
                        [1.0, y, z + 0.3],
                        [-1.0, y, z + 0.3],
                        n,
                    ));
                    parts.push(quad(
                        [-1.0, y - 0.3, z],
                        [1.0, y - 0.3, z],
                        [1.0, y, z],
                        [-1.0, y, z],
                        n,
                    ));
                }
                joined(&parts)
            }
            MeshKind::Statue => {
                let n = cells(1);
                joined(&[grid(n, |c, r, n| {
                    let over = |v: u32| f64::from(v) / f64::from(n);
                    // Poles left open a little: a triangle of no area is no triangle.
                    let theta = 0.05 + (std::f64::consts::PI - 0.1) * over(r);
                    let phi = 2.0 * std::f64::consts::PI * over(c);
                    [
                        0.5 * theta.psin() * phi.pcos(),
                        0.5 + 0.5 * theta.pcos(),
                        0.5 * theta.psin() * phi.psin(),
                    ]
                })])
            }
        }
    }
}

/// A crate far off, so that the physics of a world holds every fixed collider from the start
/// (a world whose physics holds a body holds every fixed collider, as a town's does).
pub fn a_crate_far_off(world: &mut World) {
    world
        .add_entity(EntityDraft {
            name: "crate".into(),
            position: [200.0, 0.5, 200.0],
            components: vec![
                Component::Shape(gamecraft_world::Shape {
                    kind: gamecraft_world::ShapeKind::Box,
                    size: [1.0; 3],
                    ..gamecraft_world::Shape::default()
                }),
                Component::Body(Body::default()),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
}

/// A man that falls at `at`, facing `yaw_deg` (yaw 0 looks along -z), with a gun behind him
/// ([`gun`]) that fires over him, so that he goes down by a round from behind him and the
/// falls towards where he faces are looked at first. The man and his gun.
pub fn a_man_shot_from_behind(
    world: &mut World,
    at: [f64; 3],
    yaw_deg: f64,
) -> (EntityId, EntityId) {
    let man = world
        .add_entity(EntityDraft {
            name: "man".into(),
            position: at,
            rotation_y_deg: yaw_deg,
            components: vec![
                Component::Character(Character::falling()),
                Component::Health(health(100.0)),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let gun = gun(world, at, yaw_deg + 180.0);
    (man, gun)
}

/// A world of flat ground whose one solid entity is the mesh `kind` of about `triangles`
/// triangles at the origin ([`MeshKind::mesh`], as a model's `trimesh` collider), a crate far
/// off ([`a_crate_far_off`]) and one man shot from behind at `at`, facing `yaw_deg`. The world
/// and the man with his gun.
pub fn beside_a_mesh(
    kind: MeshKind,
    triangles: u32,
    at: [f64; 3],
    yaw_deg: f64,
) -> (World, Vec<(EntityId, EntityId)>) {
    let mut world = World::new("a death beside a mesh", 2026_1227);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    let asset = format!("models/{}.glb", kind.name().replace(' ', "-"));
    let mut measured = Measured::default();
    measured.mesh(&asset, "collider", kind.mesh(triangles));
    mesh_entity(&mut world, "the mesh", &asset, [0.0; 3]);
    measured.give(&mut world);
    a_crate_far_off(&mut world);
    let pair = a_man_shot_from_behind(&mut world, at, yaw_deg);
    (world, vec![pair])
}

/// Men to a corridor.
pub const A_CORRIDOR: u64 = 9;

/// A world with `lanes` corridors 1 m wide between two great mesh walls each
/// ([`great_wall`]), 9 m long along x and 3 m from the next; a crate far off, so that
/// the physics holds the walls' colliders from the start (a world whose physics holds a body
/// holds every fixed collider, as a town's does); and `count` men that fall, nine to a
/// corridor, 1 m apart in its middle, each facing the wall before it with a gun behind it
/// ([`gun`]). The men and their guns.
pub fn corridors(lanes: u64, count: u64) -> (World, Vec<(EntityId, EntityId)>) {
    let mut world = World::new("the dead by walls", 2026_1227);
    world.terrain = Some(Terrain {
        size_m: 256.0,
        cell_m: 4.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        ..Terrain::default()
    });
    let mut measured = Measured::default();
    for lane in 0..lanes {
        for n in [2 * lane, 2 * lane + 1] {
            let asset = format!("models/wall-{n}.glb");
            measured.mesh(&asset, "wall_collider", great_wall());
            mesh_entity(
                &mut world,
                &format!("wall {n}"),
                &asset,
                [0.0, 0.0, 3.0 * lane as f64 + (n % 2) as f64],
            );
        }
    }
    measured.give(&mut world);
    a_crate_far_off(&mut world);
    let mut men = Vec::new();
    for n in 0..count {
        let (lane, along) = (n / A_CORRIDOR, n % A_CORRIDOR);
        // He faces the wall before him (yaw 0 looks along -z); the gun stands behind him.
        let pair = a_man_shot_from_behind(
            &mut world,
            [-4.0 + along as f64, 0.0, 3.0 * lane as f64 + 0.5],
            0.0,
        );
        men.push(pair);
    }
    (world, men)
}
