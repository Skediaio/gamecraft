//! The `decomposed` collider of a model: the convex parts the simulation makes of the
//! triangles the host handed over ([`World::set_model_meshes`]) are what a body meets, so a
//! crate with an open top keeps its hollow where the hull of its mesh had a lid. The oracles:
//! a ball dropped into the crate comes to rest on its floor, a ray through the open top meets
//! the floor and not a lid, the parts are the same for the same triangles however they are
//! given, they are in the state hash, and a listed take-over is the whole one to the bit.

// Integration tests are compiled as their own crates, outside `cfg(test)`, so clippy.toml's
// test allowances do not reach their helper functions.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;
use gamecraft_math::Portable;
use gamecraft_sim::{Sim, physics, ray};
use gamecraft_world::{
    Body, Component, ConvexHull, Decompose, EntityDraft, EntityId, Model, ModelBounds,
    ModelCollider, ModelDecomposition, ModelHull, ModelHulls, ModelMesh, ModelMeshes, Scale, Shape,
    ShapeKind, TriMesh, World,
};
use std::collections::BTreeMap;

const CRATE: &str = "models/crate.glb";
const BEAM: &str = "models/beam.glb";
const WALLS: &str = "models/walls.glb";
/// The default grid: 32 voxels along the longest side, so a voxel is a 31st of the longest
/// side of a mesh.
const DEFAULT: Decompose = Decompose::DEFAULT;

/// A flat world.
fn flat() -> World {
    common::flat_world(0.0)
}

/// Triangles being gathered, to make a mesh of boxes and quads.
#[derive(Default)]
struct Mesh {
    positions: Vec<[f64; 3]>,
    indices: Vec<u32>,
}

impl Mesh {
    fn normal(a: [f64; 3], b: [f64; 3], c: [f64; 3]) -> [f64; 3] {
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ]
    }

    fn faces(n: [f64; 3], out: [f64; 3]) -> bool {
        n[0] * out[0] + n[1] * out[1] + n[2] * out[2] > 0.0
    }

    /// The quad `a b c d`, in order round it, wound to face `out`.
    fn quad(&mut self, a: [f64; 3], b: [f64; 3], c: [f64; 3], d: [f64; 3], out: [f64; 3]) {
        let base = self.positions.len() as u32;
        self.positions.extend([a, b, c, d]);
        if Self::faces(Self::normal(a, b, c), out) {
            self.indices
                .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        } else {
            self.indices
                .extend([base, base + 2, base + 1, base, base + 3, base + 2]);
        }
    }

    /// The triangle `a b c`, wound to face `out`.
    fn tri(&mut self, a: [f64; 3], b: [f64; 3], c: [f64; 3], out: [f64; 3]) {
        let base = self.positions.len() as u32;
        self.positions.extend([a, b, c]);
        if Self::faces(Self::normal(a, b, c), out) {
            self.indices.extend([base, base + 1, base + 2]);
        } else {
            self.indices.extend([base, base + 2, base + 1]);
        }
    }

    /// A closed box from `min` to `max`.
    fn box_(&mut self, min: [f64; 3], max: [f64; 3]) {
        let [x0, y0, z0] = min;
        let [x1, y1, z1] = max;
        self.quad(
            [x0, y0, z0],
            [x1, y0, z0],
            [x1, y1, z0],
            [x0, y1, z0],
            [0.0, 0.0, -1.0],
        );
        self.quad(
            [x0, y0, z1],
            [x1, y0, z1],
            [x1, y1, z1],
            [x0, y1, z1],
            [0.0, 0.0, 1.0],
        );
        self.quad(
            [x0, y0, z0],
            [x0, y0, z1],
            [x0, y1, z1],
            [x0, y1, z0],
            [-1.0, 0.0, 0.0],
        );
        self.quad(
            [x1, y0, z0],
            [x1, y0, z1],
            [x1, y1, z1],
            [x1, y1, z0],
            [1.0, 0.0, 0.0],
        );
        self.quad(
            [x0, y0, z0],
            [x1, y0, z0],
            [x1, y0, z1],
            [x0, y0, z1],
            [0.0, -1.0, 0.0],
        );
        self.quad(
            [x0, y1, z0],
            [x1, y1, z0],
            [x1, y1, z1],
            [x0, y1, z1],
            [0.0, 1.0, 0.0],
        );
    }

    fn finish(&self) -> TriMesh {
        TriMesh::new(self.positions.clone(), self.indices.clone())
    }
}

/// A crate 2 m on a side, open on top: walls and a floor a fifth of a metre thick, every
/// face drawn once (closed, so the inside is known from the outside), in the asset's own
/// axes with its origin at a bottom corner.
fn crate_mesh() -> TriMesh {
    let mut mesh = Mesh::default();
    let (t, s) = (0.2, 2.0);
    // The outside: floor and four walls.
    mesh.quad(
        [0.0, 0.0, 0.0],
        [s, 0.0, 0.0],
        [s, 0.0, s],
        [0.0, 0.0, s],
        [0.0, -1.0, 0.0],
    );
    mesh.quad(
        [0.0, 0.0, 0.0],
        [s, 0.0, 0.0],
        [s, s, 0.0],
        [0.0, s, 0.0],
        [0.0, 0.0, -1.0],
    );
    mesh.quad(
        [0.0, 0.0, s],
        [s, 0.0, s],
        [s, s, s],
        [0.0, s, s],
        [0.0, 0.0, 1.0],
    );
    mesh.quad(
        [0.0, 0.0, 0.0],
        [0.0, 0.0, s],
        [0.0, s, s],
        [0.0, s, 0.0],
        [-1.0, 0.0, 0.0],
    );
    mesh.quad(
        [s, 0.0, 0.0],
        [s, 0.0, s],
        [s, s, s],
        [s, s, 0.0],
        [1.0, 0.0, 0.0],
    );
    // The inside: the floor's top and the four walls' inner faces.
    mesh.quad(
        [t, t, t],
        [s - t, t, t],
        [s - t, t, s - t],
        [t, t, s - t],
        [0.0, 1.0, 0.0],
    );
    mesh.quad(
        [t, t, t],
        [t, t, s - t],
        [t, s, s - t],
        [t, s, t],
        [1.0, 0.0, 0.0],
    );
    mesh.quad(
        [s - t, t, t],
        [s - t, t, s - t],
        [s - t, s, s - t],
        [s - t, s, t],
        [-1.0, 0.0, 0.0],
    );
    mesh.quad(
        [t, t, t],
        [s - t, t, t],
        [s - t, s, t],
        [t, s, t],
        [0.0, 0.0, 1.0],
    );
    mesh.quad(
        [t, t, s - t],
        [s - t, t, s - t],
        [s - t, s, s - t],
        [t, s, s - t],
        [0.0, 0.0, -1.0],
    );
    // The rim: the top of each wall.
    for (a, b, c, d) in [
        ([0.0, s, 0.0], [s, s, 0.0], [s, s, t], [0.0, s, t]),
        ([0.0, s, s - t], [s, s, s - t], [s, s, s], [0.0, s, s]),
        ([0.0, s, t], [t, s, t], [t, s, s - t], [0.0, s, s - t]),
        ([s - t, s, t], [s, s, t], [s, s, s - t], [s - t, s, s - t]),
    ] {
        mesh.quad(a, b, c, d, [0.0, 1.0, 0.0]);
    }
    mesh.finish()
}

/// Four walls 2 m on a side, a fifth of a metre thick, open on top and on the bottom: a crate
/// without its floor, as four closed boxes.
fn walls_mesh() -> TriMesh {
    let mut mesh = Mesh::default();
    mesh.box_([0.0, 0.0, 0.0], [2.0, 2.0, 0.2]);
    mesh.box_([0.0, 0.0, 1.8], [2.0, 2.0, 2.0]);
    mesh.box_([0.0, 0.0, 0.2], [0.2, 2.0, 1.8]);
    mesh.box_([1.8, 0.0, 0.2], [2.0, 2.0, 1.8]);
    mesh.finish()
}

/// An L-shaped beam 3 m long: an L a metre on a side with its notch half a metre, in the
/// asset's own axes with its origin at a bottom corner; the notch opens towards +y and +z.
fn beam_mesh() -> TriMesh {
    let mut mesh = Mesh::default();
    // The section, as (y, z), going round the L.
    let section = [
        [0.0, 0.0],
        [1.0, 0.0],
        [1.0, 0.5],
        [0.5, 0.5],
        [0.5, 1.0],
        [0.0, 1.0],
    ];
    let at = |x: f64, p: [f64; 2]| [x, p[0], p[1]];
    // The two ends, each a fan from the first corner (which lies inside the L's angle).
    for (x, out) in [(0.0, [-1.0, 0.0, 0.0]), (3.0, [1.0, 0.0, 0.0])] {
        for edge in section[1..].windows(2) {
            let (a, b) = (edge[0], edge[1]);
            mesh.tri(at(x, section[0]), at(x, a), at(x, b), out);
        }
    }
    // The six faces along the beam: each faces away from a point inside the L's material,
    // in (y, z).
    for (a, b) in section
        .iter()
        .copied()
        .zip(section.iter().cycle().skip(1).copied())
    {
        let edge = [b[0] - a[0], b[1] - a[1]];
        let mut normal = [-edge[1], edge[0]];
        let middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
        let away = [middle[0] - 0.25, middle[1] - 0.25];
        if normal[0] * away[0] + normal[1] * away[1] < 0.0 {
            normal = [-normal[0], -normal[1]];
        }
        mesh.quad(
            at(0.0, a),
            at(0.0, b),
            at(3.0, b),
            at(3.0, a),
            [0.0, normal[0], normal[1]],
        );
    }
    mesh.finish()
}

/// A torus: a ring of radius `ring` round the y axis with a tube of radius `tube` round it,
/// lying flat: `around` by `over` quads, each wound to face away from the ring's circle.
fn torus_mesh(ring: f64, tube: f64, around: usize, over: usize) -> TriMesh {
    let point = |u: f64, v: f64| {
        let (su, cu) = gamecraft_math::deg_to_rad(u).psin_cos();
        let (sv, cv) = gamecraft_math::deg_to_rad(v).psin_cos();
        [(ring + tube * cv) * cu, tube * sv, (ring + tube * cv) * su]
    };
    let mut mesh = Mesh::default();
    for i in 0..around {
        let (u0, u1) = (
            360.0 * i as f64 / around as f64,
            360.0 * (i + 1) as f64 / around as f64,
        );
        for j in 0..over {
            let (v0, v1) = (
                360.0 * j as f64 / over as f64,
                360.0 * (j + 1) as f64 / over as f64,
            );
            let (a, b, c, d) = (point(u0, v0), point(u1, v0), point(u1, v1), point(u0, v1));
            let (s, c_) = gamecraft_math::deg_to_rad((u0 + u1) / 2.0).psin_cos();
            let axis = [ring * c_, 0.0, ring * s];
            let middle = [
                (a[0] + b[0] + c[0] + d[0]) / 4.0,
                (a[1] + b[1] + c[1] + d[1]) / 4.0,
                (a[2] + b[2] + c[2] + d[2]) / 4.0,
            ];
            mesh.quad(
                a,
                b,
                c,
                d,
                [
                    middle[0] - axis[0],
                    middle[1] - axis[1],
                    middle[2] - axis[2],
                ],
            );
        }
    }
    mesh.finish()
}

/// A sheet: a quad 2 m on a side, flat on the ground plane.
fn sheet_mesh() -> TriMesh {
    let mut mesh = Mesh::default();
    mesh.quad(
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 0.0, 2.0],
        [0.0, 0.0, 2.0],
        [0.0, 1.0, 0.0],
    );
    mesh.finish()
}

/// The triangles of both models as the host hands them over, with what each is made of.
fn meshes(collider: &TriMesh, beam: &TriMesh) -> BTreeMap<String, ModelMeshes> {
    BTreeMap::from([
        (
            CRATE.to_string(),
            ModelMeshes {
                meshes: vec![ModelMesh {
                    name: "Crate_collider".into(),
                    material: Some("wood".into()),
                    mesh: collider.clone(),
                }],
                notes: Vec::new(),
            },
        ),
        (
            BEAM.to_string(),
            ModelMeshes {
                meshes: vec![ModelMesh {
                    name: "Beam_collider".into(),
                    material: None,
                    mesh: beam.clone(),
                }],
                notes: Vec::new(),
            },
        ),
    ])
}

/// The boxes the host measured for both models.
fn bounds() -> BTreeMap<String, ModelBounds> {
    BTreeMap::from([
        (
            CRATE.to_string(),
            ModelBounds {
                min: [0.0; 3],
                max: [2.0, 2.0, 2.0],
            },
        ),
        (
            BEAM.to_string(),
            ModelBounds {
                min: [0.0; 3],
                max: [3.0, 1.0, 1.0],
            },
        ),
    ])
}

/// A model `asset` at `at`, with `collider`, and what else is given.
fn with_model(
    world: &mut World,
    asset: &str,
    at: [f64; 3],
    collider: ModelCollider,
    extra: Vec<Component>,
) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: asset.trim_start_matches("models/").into(),
            position: at,
            components: {
                let mut components = vec![Component::Model(Model {
                    collider,
                    solid: true,
                    ..Model::of(asset)
                })];
                components.extend(extra);
                components
            },
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A ball of radius `radius` weighing `mass_kg`, its base at `at`.
fn with_ball(world: &mut World, at: [f64; 3], radius: f64, mass_kg: f64) -> EntityId {
    world
        .add_entity(EntityDraft {
            name: "ball".into(),
            position: at,
            components: vec![
                Component::Shape(Shape {
                    kind: ShapeKind::Sphere,
                    size: [2.0 * radius; 3],
                    ..Shape::default()
                }),
                Component::Body(Body::of_mass(mass_kg)),
            ],
            ..EntityDraft::default()
        })
        .unwrap()
}

/// A flat world with the bounds and the triangles of both models handed over, and a model
/// of the crate at the origin with `collider` and `extra`.
fn measured(collider: ModelCollider, extra: Vec<Component>) -> World {
    let mut world = flat();
    world.set_model_bounds(bounds());
    world.set_model_meshes(meshes(&crate_mesh(), &beam_mesh()));
    with_model(&mut world, CRATE, [0.0; 3], collider, extra);
    world
}

/// The box around every part together.
fn around(parts: &[ConvexHull]) -> ModelBounds {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for hull in parts {
        let b = hull.bounds().expect("a hull has corners");
        for k in [0, 1, 2] {
            min[k] = min[k].min(b.min[k]);
            max[k] = max[k].max(b.max[k]);
        }
    }
    ModelBounds { min, max }
}

/// What the parts of a mesh look like, for a message.
fn shown(parts: &[ConvexHull]) -> String {
    parts
        .iter()
        .map(|hull| format!("{:?}", hull.bounds()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The box around the parts reaches half a voxel past the mesh at most on its lower side
/// (the grid starts on the mesh) and one voxel at most on its upper side (where the mesh
/// ends anywhere in a voxel), and comes back to within a voxel of it inside, on every side.
fn hugs(all: &ModelBounds, min: [f64; 3], max: [f64; 3], voxel: f64, what: &str) {
    for k in [0, 1, 2] {
        assert!(
            (min[k] - voxel / 2.0 - 1e-9..=min[k] + 1e-9).contains(&all.min[k]),
            "{what}: the parts reach from {:?}, the mesh from {min:?}",
            all.min
        );
        assert!(
            (max[k] - voxel - 1e-9..=max[k] + voxel + 1e-9).contains(&all.max[k]),
            "{what}: the parts reach up to {:?}, the mesh to {max:?}",
            all.max
        );
    }
}

#[test]
fn a_box_is_one_part_and_hugs_the_box() {
    let mut mesh = Mesh::default();
    mesh.box_([0.0, 0.0, 0.0], [2.0, 1.0, 2.0]);
    let parts = physics::decompose(&mesh.finish(), DEFAULT).unwrap();
    assert_eq!(parts.len(), 1, "{shown}", shown = shown(&parts));
    hugs(
        &around(&parts),
        [0.0; 3],
        [2.0, 1.0, 2.0],
        2.0 / 31.0,
        "the box",
    );
    assert!(parts[0].is_valid());
    // Along the longest side the grid ends where the box does: the part reaches half a voxel
    // past it, and no more.
    let all = around(&parts);
    assert!((all.min[0] + 1.0 / 31.0).abs() < 1e-9, "{all:?}");
    assert!((all.max[0] - (2.0 + 1.0 / 31.0)).abs() < 1e-9, "{all:?}");
    // A finer grid hugs it closer.
    let finer = physics::decompose(
        &mesh.finish(),
        Decompose {
            resolution: Some(64),
            max_parts: None,
        },
    )
    .unwrap();
    assert_eq!(finer.len(), 1);
    let all = around(&finer);
    assert!((all.min[0] + 1.0 / 63.0).abs() < 1e-9, "{all:?}");
}

#[test]
fn a_crate_is_split_and_keeps_its_hollow() {
    let parts = physics::decompose(&crate_mesh(), DEFAULT).unwrap();
    assert!(
        (2..=8).contains(&parts.len()),
        "{} parts:\n{}",
        parts.len(),
        shown(&parts)
    );
    hugs(&around(&parts), [0.0; 3], [2.0; 3], 2.0 / 31.0, "the crate");
    // The hollow stays open: its middle is outside every part, and so are the points a
    // ball's width above its floor and under its rim.
    for p in [[1.0, 1.0, 1.0], [1.0, 0.6, 1.0], [1.0, 1.7, 1.0]] {
        assert!(
            parts
                .iter()
                .all(|hull| hull.signed_distance_m(p).is_some_and(|d| d > 0.0)),
            "{p:?} is inside a part:\n{}",
            shown(&parts)
        );
    }
    // What the walls and the floor are made of is inside a part.
    for p in [
        [1.07, 0.1, 0.63],
        [0.1, 0.63, 1.07],
        [1.9, 0.63, 1.07],
        [1.07, 0.63, 0.1],
        [1.07, 0.63, 1.9],
    ] {
        assert!(
            parts
                .iter()
                .any(|hull| hull.signed_distance_m(p).is_some_and(|d| d < 0.0)),
            "{p:?} is outside every part:\n{}",
            shown(&parts)
        );
    }
    for hull in &parts {
        assert!(hull.is_valid());
        assert!(hull.volume_m3() > 0.0);
    }
}

#[test]
fn an_l_shaped_beam_is_split_and_keeps_its_notch() {
    let parts = physics::decompose(&beam_mesh(), DEFAULT).unwrap();
    assert!(
        (2..=8).contains(&parts.len()),
        "{} parts:\n{}",
        parts.len(),
        shown(&parts)
    );
    hugs(
        &around(&parts),
        [0.0; 3],
        [3.0, 1.0, 1.0],
        3.0 / 31.0,
        "the beam",
    );
    // The notch (y and z both over half a metre) stays free along the whole beam.
    for x in [0.5, 1.5, 2.5] {
        assert!(
            parts.iter().all(|hull| hull
                .signed_distance_m([x, 0.75, 0.75])
                .is_some_and(|d| d > 0.0)),
            "the notch at x = {x} is inside a part:\n{}",
            shown(&parts)
        );
    }
}

#[test]
fn the_parts_are_the_same_for_the_same_triangles_however_they_are_given() {
    for mesh in [crate_mesh(), beam_mesh()] {
        let first = physics::decompose(&mesh, DEFAULT).unwrap();
        let again = physics::decompose(&mesh, DEFAULT).unwrap();
        assert_eq!(first, again);
        // The other way round, each triangle wound the other way, and no corner shared.
        let mut other = TriMesh::new(Vec::new(), Vec::new());
        let mut triangles: Vec<_> = mesh.triangles().collect();
        triangles.reverse();
        for triangle in triangles {
            let base = other.positions.len() as u32;
            other
                .positions
                .extend([triangle[0], triangle[2], triangle[1]]);
            other.indices.extend([base, base + 1, base + 2]);
        }
        assert_eq!(physics::decompose(&other, DEFAULT).unwrap(), first);
    }
}

#[test]
fn the_cap_is_kept_by_merging_what_lies_flat_together() {
    // One part is the hull of the whole crate: with a lid over the hollow.
    let whole = physics::decompose(
        &crate_mesh(),
        Decompose {
            resolution: None,
            max_parts: Some(1),
        },
    )
    .unwrap();
    assert_eq!(whole.len(), 1, "{shown}", shown = shown(&whole));
    // A cap of 0 is no crash and no empty list: the nearest end of the range, one part.
    let none = physics::decompose(
        &crate_mesh(),
        Decompose {
            resolution: None,
            max_parts: Some(0),
        },
    )
    .unwrap();
    assert_eq!(none.len(), 1);
    assert_eq!(none, whole);
    assert!(
        whole[0]
            .signed_distance_m([1.0, 1.0, 1.0])
            .is_some_and(|d| d < 0.0)
    );
    // Two at the most: two.
    let two = physics::decompose(
        &crate_mesh(),
        Decompose {
            resolution: None,
            max_parts: Some(2),
        },
    )
    .unwrap();
    assert_eq!(two.len(), 2, "{shown}", shown = shown(&two));
    // What the parts cover. One, and two, cover the whole box of the crate, hollow and all
    // (8.8 m3 with the half voxel the parts reach past the mesh): too few to tell a wall
    // from the air beside it. The eight of the default cover the walls and the floor and
    // keep the hollow out: about 5 m3, well under the box.
    let volume = |parts: &[ConvexHull]| parts.iter().map(ConvexHull::volume_m3).sum::<f64>();
    let of_eight = volume(&physics::decompose(&crate_mesh(), DEFAULT).unwrap());
    assert!(volume(&whole) > 8.0, "{:?}", volume(&whole));
    // Two parts cover clearly more than eight: something grew into the hollow.
    assert!(
        volume(&two) > of_eight + 1.0,
        "two parts cover {:?}, eight {:?}",
        volume(&two),
        of_eight
    );
    assert!(
        (3.9..6.5).contains(&of_eight),
        "{of_eight} m3 covered by the default parts"
    );
}

#[test]
fn a_torus_is_split_and_keeps_its_hole() {
    // The most triangles a decomposition reads (16 380, two a quad), on the finest grid and
    // with the most parts: the torus is the shape every decomposition is shown with.
    let fine = Decompose {
        resolution: Some(64),
        max_parts: Some(32),
    };
    let torus = torus_mesh(1.0, 0.4, 90, 91);
    assert!(torus.triangle_count() <= gamecraft_world::limits::DECOMPOSE_TRIANGLES_MAX);
    let parts = physics::decompose(&torus, fine).unwrap();
    assert!(
        (2..=32).contains(&parts.len()),
        "{} parts:\n{}",
        parts.len(),
        shown(&parts)
    );
    hugs(
        &around(&parts),
        [-1.4, -0.4, -1.4],
        [1.4, 0.4, 1.4],
        2.8 / 63.0,
        "the torus",
    );
    // The hole through the ring stays open along the axis, and the ring's middle is inside
    // a part.
    for p in [[0.0, 0.0, 0.0], [0.0, 0.3, 0.0], [0.0, -0.3, 0.0]] {
        assert!(
            parts
                .iter()
                .all(|hull| hull.signed_distance_m(p).is_some_and(|d| d > 0.0)),
            "{p:?} is inside a part:\n{}",
            shown(&parts)
        );
    }
    assert!(
        parts.iter().any(|hull| hull
            .signed_distance_m([1.0, 0.0, 0.0])
            .is_some_and(|d| d < 0.0)),
        "the ring's middle is outside every part:\n{}",
        shown(&parts)
    );
}

#[test]
fn zz_diagnostics() {
    fn box_hull(min: [f64; 3], max: [f64; 3]) -> ConvexHull {
        let mut corners = Vec::new();
        for x in [min[0], max[0]] {
            for y in [min[1], max[1]] {
                for z in [min[2], max[2]] {
                    corners.push([x, y, z]);
                }
            }
        }
        ConvexHull::of_mesh(&corners).unwrap()
    }
    fn hand_over(world: &mut World, hulls: Vec<ConvexHull>) {
        let (resolution, max_parts) = DEFAULT.resolved();
        world.set_model_decompositions(BTreeMap::from([(
            CRATE.to_string(),
            vec![ModelDecomposition {
                resolution,
                max_parts,
                meshes: meshes(&crate_mesh(), &beam_mesh())
                    .remove(CRATE)
                    .map(|m| m.meshes)
                    .unwrap_or_default(),
                parts: ModelHulls {
                    hulls: hulls
                        .into_iter()
                        .map(|hull| ModelHull {
                            name: "part".into(),
                            material: None,
                            hull,
                        })
                        .collect(),
                    notes: Vec::new(),
                },
            }],
        )]));
    }
    #[allow(clippy::too_many_arguments)]
    fn scene(
        what: &str,
        settings: Decompose,
        crate_at: [f64; 3],
        ball_at: Option<[f64; 3]>,
        hulls: Option<Vec<ConvexHull>>,
        ticks: usize,
        every: usize,
    ) -> String {
        let mut world = flat();
        world.set_model_bounds(bounds());
        world.set_model_meshes(meshes(&crate_mesh(), &beam_mesh()));
        if let Some(hulls) = hulls {
            hand_over(&mut world, hulls);
        }
        let crate_id = with_model(
            &mut world,
            CRATE,
            crate_at,
            ModelCollider::Decomposed(settings),
            vec![Component::Body(Body::of_mass(500.0))],
        );
        let ball = ball_at.map(|at| with_ball(&mut world, at, 0.3, 1.0));
        let mut sim = Sim::new(world).unwrap();
        let used = sim
            .world()
            .model_decomposition(CRATE, settings)
            .map(|d| d.parts.hulls.len())
            .unwrap_or(0);
        let mut lines = Vec::new();
        for tick in 1..=ticks {
            sim.step(1);
            if tick % every == 0 {
                let c = sim.rigid_body(crate_id).expect("the crate is a body");
                let b = ball.map(|id| {
                    let b = sim.rigid_body(id).expect("the ball is a body");
                    format!(
                        " | ball {:.3} {:.3} {:.3}{}",
                        b.position[0],
                        b.position[1],
                        b.position[2],
                        if b.sleeping { " s" } else { "" }
                    )
                });
                lines.push(format!(
                    "t{tick}: crate {:.3} {:.3} {:.3} p{:.2} r{:.2}{}{}",
                    c.position[0],
                    c.position[1],
                    c.position[2],
                    c.orientation.pitch_deg,
                    c.orientation.roll_deg,
                    if c.sleeping { " s" } else { "" },
                    b.unwrap_or_default()
                ));
            }
        }
        format!("{what} ({used} parts):\n  {}\n", lines.join("\n  "))
    }
    let wide = Decompose::of(32, 32);
    let loose = physics::decompose(&crate_mesh(), wide).unwrap();
    let merged = physics::decompose(&crate_mesh(), DEFAULT).unwrap();
    let counts = |parts: &[ConvexHull]| -> String {
        parts
            .iter()
            .map(|h| format!("{}p/{}f", h.points().len(), h.faces().len(),))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut text = format!(
        "loose: {} parts, points/faces: {}\nmerged: {} parts, points/faces: {}\nmerged parts:\n{}\n",
        loose.len(),
        counts(&loose),
        merged.len(),
        counts(&merged),
        shown(&merged)
    );
    let reboxed: Vec<ConvexHull> = merged
        .iter()
        .map(|h| {
            let b = h.bounds().unwrap();
            box_hull(b.min, b.max)
        })
        .collect();
    // The merged set without the slab that lies under the walls, the floor as its four
    // leaves instead.
    let floor = loose
        .iter()
        .filter(|h| h.bounds().map(|b| b.max[1]) == Some(0.29032258064516125))
        .cloned()
        .collect::<Vec<_>>();
    let mut thin = merged
        .iter()
        .filter(|h| h.bounds().map(|b| b.max[1]) != Some(0.29032258064516125))
        .cloned()
        .collect::<Vec<_>>();
    thin.extend(floor.iter().cloned());
    text += &format!("thin: {} parts\n", thin.len());
    let middle = Some([1.0, 3.0, 1.0]);
    text += &scene(
        "alone, dropped from 0.5",
        DEFAULT,
        [0.0, 0.5, 0.0],
        None,
        None,
        300,
        30,
    );
    text += &scene(
        "cap 8, ball at the middle",
        DEFAULT,
        [0.0; 3],
        middle,
        None,
        300,
        30,
    );
    text += &scene(
        "cap 8, ball misses",
        DEFAULT,
        [0.0; 3],
        Some([5.0, 3.0, 1.0]),
        None,
        300,
        30,
    );
    text += &scene(
        "merged handed over, dropped from 0.5",
        DEFAULT,
        [0.0, 0.5, 0.0],
        None,
        Some(merged.clone()),
        300,
        30,
    );
    text += &scene(
        "merged re-boxed, dropped from 0.5",
        DEFAULT,
        [0.0, 0.5, 0.0],
        None,
        Some(reboxed.clone()),
        300,
        30,
    );
    text += &scene(
        "merged re-boxed, ball at the middle",
        DEFAULT,
        [0.0; 3],
        middle,
        Some(reboxed.clone()),
        300,
        30,
    );
    text += &scene(
        "thin (no slab under the walls), dropped from 0.5",
        DEFAULT,
        [0.0, 0.5, 0.0],
        None,
        Some(thin.clone()),
        300,
        30,
    );
    text += &scene(
        "thin, ball at the middle",
        DEFAULT,
        [0.0; 3],
        middle,
        Some(thin.clone()),
        300,
        30,
    );
    text += &scene(
        "leaves handed over, dropped from 0.5",
        DEFAULT,
        [0.0, 0.5, 0.0],
        None,
        Some(loose.clone()),
        300,
        30,
    );
    let leaves_boxed: Vec<ConvexHull> = loose
        .iter()
        .map(|h| {
            let b = h.bounds().unwrap();
            box_hull(b.min, b.max)
        })
        .collect();
    text += &scene(
        "leaves re-boxed, dropped from 0.5",
        DEFAULT,
        [0.0, 0.5, 0.0],
        None,
        Some(leaves_boxed),
        300,
        30,
    );
    assert!(text.is_empty(), "{text}");
}

#[test]
fn the_cost_of_a_decomposition() {
    // Measured once, to be written down (`design/physics.md`): a crate on the default grid
    // and on the finest, an L-shaped beam, and a torus of as many triangles as are split, on
    // the finest grid with the most parts.
    let torus = torus_mesh(1.0, 0.4, 90, 91);
    let mut noted = Vec::new();
    for (what, mesh, settings) in [
        ("crate, 32", crate_mesh(), DEFAULT),
        (
            "crate, 64",
            crate_mesh(),
            Decompose {
                resolution: Some(64),
                max_parts: None,
            },
        ),
        ("beam, 32", beam_mesh(), DEFAULT),
        (
            "torus, 64, 32 parts",
            torus,
            Decompose {
                resolution: Some(64),
                max_parts: Some(32),
            },
        ),
    ] {
        let started = std::time::Instant::now();
        let parts = physics::decompose(&mesh, settings).unwrap();
        noted.push(format!(
            "{what}: {:?} for {} parts",
            started.elapsed(),
            parts.len()
        ));
    }
    assert!(noted.is_empty(), "{}", noted.join("; "));
}

#[test]
fn a_mesh_that_cannot_be_split_is_refused_by_name() {
    // No triangle at all.
    let empty = TriMesh::new(Vec::new(), Vec::new());
    assert_eq!(
        physics::decompose(&empty, DEFAULT),
        Err(physics::DecomposeError::NotAMesh)
    );
    // A triangle naming a vertex that does not exist, and a corner that is not finite.
    let dangling = TriMesh::new(vec![[0.0; 3], [1.0, 0.0, 0.0]], vec![0, 1, 2]);
    assert_eq!(
        physics::decompose(&dangling, DEFAULT),
        Err(physics::DecomposeError::NotAMesh)
    );
    let mut nan = Mesh::default();
    nan.box_([0.0; 3], [1.0; 3]);
    nan.positions[3] = [f64::NAN, 0.0, 0.0];
    assert_eq!(
        physics::decompose(&nan.finish(), DEFAULT),
        Err(physics::DecomposeError::NotAMesh)
    );
    // A sheet: flat.
    let flat = physics::decompose(&sheet_mesh(), DEFAULT).unwrap_err();
    assert_eq!(flat, physics::DecomposeError::Flat);
    assert!(
        flat.to_string().contains("one plane") && flat.to_string().contains("`convex`"),
        "{flat}"
    );
    // A mesh on one line, with a triangle and a quad.
    let mut line = Mesh::default();
    line.tri(
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
    );
    line.quad(
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [3.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
    );
    assert_eq!(
        physics::decompose(&line.finish(), DEFAULT),
        Err(physics::DecomposeError::Flat)
    );
    // A corner too far from where the mesh stands.
    let mut far = Mesh::default();
    far.box_([0.0; 3], [1.0; 3]);
    far.positions[6] = [2.0e6, 1.0, 1.0];
    assert_eq!(
        physics::decompose(&far.finish(), DEFAULT),
        Err(physics::DecomposeError::TooLarge)
    );
    // More triangles than a decomposition reads: said how many there are, and how many it
    // may.
    let cap = gamecraft_world::limits::DECOMPOSE_TRIANGLES_MAX;
    let mut many = Mesh::default();
    for i in 0..=cap {
        let x = i as f64 * 1e-4;
        many.tri(
            [x, 0.0, 0.0],
            [x, 0.0, 1e-3],
            [x + 1e-3, 1.0, 0.0],
            [1.0, 0.0, 0.0],
        );
    }
    let mesh = many.finish();
    assert_eq!(mesh.triangle_count(), cap + 1);
    let err = physics::decompose(&mesh, DEFAULT).unwrap_err();
    assert_eq!(err, physics::DecomposeError::TooManyTriangles(cap + 1));
    assert!(
        err.to_string().contains(&format!("{}", cap + 1))
            && err.to_string().contains(&cap.to_string()),
        "{err}"
    );
}

#[test]
fn a_ball_dropped_into_a_crate_comes_to_rest_on_its_floor() {
    let mut world = measured(
        ModelCollider::Decomposed(DEFAULT),
        vec![Component::Body(Body::of_mass(500.0))],
    );
    let crate_id = world
        .entities()
        .find(|entity| entity.model().is_some())
        .expect("the crate")
        .id;
    let ball = with_ball(&mut world, [1.0, 3.0, 1.0], 0.3, 1.0);
    let mut sim = Sim::new(world).unwrap();
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    for _ in 0..300 {
        sim.step(1);
    }
    assert!(sim.problems().is_empty(), "{:?}", sim.problems());
    // The parts were made, from the very triangles the host handed over, within the cap.
    let made = sim
        .world()
        .model_decomposition(CRATE, DEFAULT)
        .expect("the crate's parts were made")
        .clone();
    assert_eq!(made.meshes.as_slice(), sim.world().model_meshes_of(CRATE));
    assert!(
        (2..=8).contains(&made.parts.hulls.len()),
        "{:?}",
        made.parts.notes
    );
    assert!(made.parts.notes.is_empty(), "{:?}", made.parts.notes);
    // The crate rests on the ground (the half voxel its parts reach below its floor under
    // it), unturned; the ball on the crate's floor, a fifth of a metre above where the crate
    // stands, in the middle: inside, where the hull of the mesh had its lid.
    let crate_rigid = sim.rigid_body(crate_id).expect("the crate is a body");
    let ball_rigid = sim.rigid_body(ball).expect("the ball is a body");
    assert!(
        (-1e-3..0.05).contains(&crate_rigid.position[1]),
        "{crate_rigid:?}"
    );
    assert!(
        crate_rigid.orientation.pitch_deg.abs() < 1e-3,
        "{crate_rigid:?}"
    );
    let floor = ball_rigid.position[1] - crate_rigid.position[1];
    assert!(
        (floor - 0.2).abs() < 0.04,
        "the ball came to rest at {ball_rigid:?}, the crate at {crate_rigid:?}"
    );
    assert!(
        (ball_rigid.position[0] - 1.0).abs() < 0.05 && (ball_rigid.position[2] - 1.0).abs() < 0.05,
        "{ball_rigid:?}"
    );
    assert!(
        ball_rigid.sleeping,
        "the ball is still moving: {ball_rigid:?}"
    );
    assert!(crate_rigid.sleeping, "{crate_rigid:?}");
}

#[test]
fn a_crate_dropped_over_a_ball_comes_down_around_it() {
    // Four walls, a body of 500 kg, start a metre and a half over a ball of 1 kg lying on
    // the ground in their middle: they come down around the ball and stand on the ground,
    // the ball inside them, where it lay.
    let dropped = |collider: ModelCollider, hulls: Option<ModelHulls>| {
        let mut world = flat();
        world.set_model_bounds(BTreeMap::from([(
            WALLS.to_string(),
            ModelBounds {
                min: [0.0; 3],
                max: [2.0; 3],
            },
        )]));
        world.set_model_meshes(BTreeMap::from([(
            WALLS.to_string(),
            ModelMeshes {
                meshes: vec![ModelMesh {
                    name: "Walls_collider".into(),
                    material: Some("wood".into()),
                    mesh: walls_mesh(),
                }],
                notes: Vec::new(),
            },
        )]));
        if let Some(hulls) = hulls {
            world.set_model_hulls(BTreeMap::from([(WALLS.to_string(), hulls)]));
        }
        let walls = with_model(
            &mut world,
            WALLS,
            [0.0, 1.5, 0.0],
            collider,
            vec![Component::Body(Body::of_mass(500.0))],
        );
        let ball = with_ball(&mut world, [1.0, 0.0, 1.0], 0.3, 1.0);
        let mut sim = Sim::new(world).unwrap();
        for _ in 0..300 {
            sim.step(1);
        }
        assert!(sim.problems().is_empty(), "{:?}", sim.problems());
        (
            sim.rigid_body(walls).expect("the walls are a body"),
            sim.rigid_body(ball).expect("the ball is a body"),
        )
    };
    let (walls, ball) = dropped(ModelCollider::Decomposed(DEFAULT), None);
    assert!(
        (-1e-3..0.05).contains(&walls.position[1]),
        "the walls did not stand on the ground: {walls:?}"
    );
    assert!(
        walls.orientation.pitch_deg.abs() < 1e-3 && walls.orientation.roll_deg.abs() < 1e-3,
        "the walls tipped: {walls:?}"
    );
    // A body's position is its entity's: the base of a ball, its centre a radius up.
    assert!(
        ball.position[1].abs() < 0.01 && (ball.centre_of_mass[1] - 0.3).abs() < 0.02,
        "the ball is not on the ground: {ball:?}"
    );
    assert!(
        (ball.position[0] - 1.0).abs() < 0.05 && (ball.position[2] - 1.0).abs() < 0.05,
        "the ball was moved: {ball:?}"
    );
    assert!(walls.sleeping && ball.sleeping, "{walls:?} {ball:?}");
    // As the hull of the same mesh the walls are a solid box: it cannot stand on the ground
    // with the ball inside it.
    let mut corners = Mesh::default();
    corners.box_([0.0; 3], [2.0; 3]);
    let hulls = ModelHulls {
        hulls: vec![ModelHull {
            name: "Walls_collider".into(),
            material: Some("wood".into()),
            hull: ConvexHull::of_mesh(&corners.positions).unwrap(),
        }],
        notes: Vec::new(),
    };
    let (solid, ball) = dropped(ModelCollider::Convex { from: None }, Some(hulls));
    let on_the_ground = (-1e-3..0.05).contains(&solid.position[1]);
    let in_place = (ball.position[0] - 1.0).abs() < 0.05 && (ball.position[2] - 1.0).abs() < 0.05;
    assert!(
        !(on_the_ground && in_place),
        "the hull stood on the ground around the ball: {solid:?} {ball:?}"
    );
}

#[test]
fn the_same_crate_as_its_hull_has_a_lid_and_the_ball_stays_on_top() {
    // With the `convex` collider the crate is the hull of its mesh: a box with a lid, and
    // the ball rests on top of it.
    let mut world = measured(ModelCollider::Convex { from: None }, Vec::new());
    let mut corners = Mesh::default();
    corners.box_([0.0; 3], [2.0; 3]);
    let hull = ConvexHull::of_mesh(&corners.positions).unwrap();
    world.set_model_hulls(BTreeMap::from([(
        CRATE.to_string(),
        ModelHulls {
            hulls: vec![ModelHull {
                name: "Crate_collider".into(),
                material: Some("wood".into()),
                hull,
            }],
            notes: Vec::new(),
        },
    )]));
    let ball = with_ball(&mut world, [1.0, 3.0, 1.0], 0.3, 1.0);
    let mut sim = Sim::new(world).unwrap();
    for _ in 0..300 {
        sim.step(1);
    }
    let rest = sim.rigid_body(ball).expect("the ball is a body");
    assert!(
        (rest.position[0] - 1.0).abs() < 0.05
            && (rest.position[1] - 2.0).abs() < 5e-3
            && (rest.position[2] - 1.0).abs() < 0.05,
        "the ball came to rest at {rest:?}, not on the lid"
    );
}

#[test]
fn a_ray_through_the_open_top_meets_the_floor_of_a_fixed_crate() {
    // Through the open top, in the middle: the floor, its top a fifth of a metre up and no
    // more than a voxel above it; the box would be met at 3 m.
    let mut sim = Sim::new(measured(ModelCollider::Decomposed(DEFAULT), Vec::new())).unwrap();
    sim.step(1);
    let parts = sim.world();
    let found = ray::cast(
        parts,
        None,
        [1.07, 5.0, 1.07],
        [0.0, -1.0, 0.0],
        100.0,
        |_| false,
    )
    .expect("the ray meets the crate");
    assert!(
        (5.0 - 0.2 - 2.0 * 2.0 / 31.0..=5.0 - 0.2 + 1e-9).contains(&found.hit.distance_m),
        "{found:?}"
    );
    assert!((found.hit.normal[1] - 1.0).abs() < 1e-9, "{found:?}");
    let boxed = measured(ModelCollider::Box, Vec::new());
    let found = ray::cast(
        &boxed,
        None,
        [1.07, 5.0, 1.07],
        [0.0, -1.0, 0.0],
        100.0,
        |_| false,
    )
    .expect("the ray meets the box");
    assert!((found.hit.distance_m - 3.0).abs() < 1e-9, "{found:?}");
    // From the side, under the rim: the wall, where it is.
    let found = ray::cast(
        parts,
        None,
        [5.0, 0.63, 1.07],
        [-1.0, 0.0, 0.0],
        100.0,
        |_| false,
    )
    .expect("the ray meets the wall");
    // The parts reach half a voxel past the wall's face: met there or where the mesh has it.
    assert!(
        (3.0 - 2.0 / 31.0 - 1e-9..3.0 + 1e-9).contains(&found.hit.distance_m),
        "{found:?}"
    );
    assert!((found.hit.normal[0] - 1.0).abs() < 1e-9, "{found:?}");
}

#[test]
fn the_parts_are_in_the_state_hash_once_they_are_made() {
    let hash = |collider: ModelCollider| {
        Sim::new(measured(collider, Vec::new()))
            .unwrap()
            .state_hash()
    };
    let fine = Decompose {
        resolution: Some(48),
        max_parts: None,
    };
    // Twice the same: the same hash, the parts in it and all.
    assert_eq!(
        hash(ModelCollider::Decomposed(DEFAULT)),
        hash(ModelCollider::Decomposed(DEFAULT))
    );
    // Another grid gives other parts: apart.
    assert_ne!(
        hash(ModelCollider::Decomposed(DEFAULT)),
        hash(ModelCollider::Decomposed(fine))
    );
    // A model that waits for its triangles has no parts to hash: apart from the same world
    // once they are handed over (which collides as the parts where it collided as its box).
    let mut waiting = flat();
    waiting.set_model_bounds(bounds());
    with_model(
        &mut waiting,
        CRATE,
        [0.0; 3],
        ModelCollider::Decomposed(DEFAULT),
        Vec::new(),
    );
    let waiting = Sim::new(waiting).unwrap().state_hash();
    assert_ne!(
        waiting,
        hash(ModelCollider::Decomposed(DEFAULT)),
        "the parts are not in the hash"
    );
}

#[test]
fn a_mesh_without_parts_leaves_the_box_and_says_why() {
    // The crate's asset hands over a sheet for its mesh: flat, no parts.
    let mut world = flat();
    world.set_model_bounds(bounds());
    world.set_model_meshes(BTreeMap::from([(
        CRATE.to_string(),
        ModelMeshes {
            meshes: vec![ModelMesh {
                name: "Crate_collider".into(),
                material: Some("wood".into()),
                mesh: sheet_mesh(),
            }],
            notes: Vec::new(),
        },
    )]));
    let sheet = with_model(
        &mut world,
        CRATE,
        [0.0; 3],
        ModelCollider::Decomposed(DEFAULT),
        vec![Component::Body(Body::default())],
    );
    let mut sim = Sim::new(world).unwrap();
    for _ in 0..120 {
        sim.step(1);
    }
    // A sentence that names the collider and the mesh and says what is the matter.
    let problems = sim.problems();
    let said = problems
        .iter()
        .find(|p| p.contains("decomposed") && p.contains("`Crate_collider`"));
    let said = said.unwrap_or_else(|| panic!("no trouble named: {problems:?}"));
    assert!(
        said.contains("one plane") && said.contains("bounding box"),
        "{said}"
    );
    // A body of the box all the same: it rests on the ground.
    let rest = sim
        .rigid_body(sheet)
        .expect("the sheet is a body of its box");
    assert!(rest.position[1].abs() < 1e-3, "{rest:?}");
    assert!(
        sim.world()
            .model_decomposition(CRATE, DEFAULT)
            .is_some_and(|made| !made.parts.notes.is_empty()),
        "the refusal is not kept with the asset"
    );
}

#[test]
fn the_parts_are_kept_over_a_change_and_made_again_when_the_triangles_change() {
    let world = measured(ModelCollider::Decomposed(DEFAULT), Vec::new());
    let crate_id = world
        .entities()
        .find(|entity| entity.model().is_some())
        .expect("the crate")
        .id;
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    let first = sim
        .world()
        .model_decomposition(CRATE, DEFAULT)
        .cloned()
        .expect("made");
    // A change on the running world that touches the crate and nothing of its asset: the
    // parts are kept as they were, not made again.
    let mut running = sim.world().clone();
    running.entity_mut(crate_id).unwrap().scale = Scale::uniform(1.0);
    running.entity_mut(crate_id).unwrap().name = " Crate".into();
    sim.replace_world(running).unwrap();
    assert_eq!(
        sim.world().model_decomposition(CRATE, DEFAULT),
        Some(&first)
    );
    assert_eq!(sim.world().model_decompositions(CRATE).len(), 1);
    // The host hands over other triangles for the same asset: the parts are stale, and are
    // made again from the new ones.
    let mut running = sim.world().clone();
    running.set_model_meshes(meshes(&beam_mesh(), &crate_mesh()));
    sim.replace_world(running).unwrap();
    let again = sim
        .world()
        .model_decomposition(CRATE, DEFAULT)
        .expect("made again");
    assert_eq!(again.meshes.as_slice(), sim.world().model_meshes_of(CRATE));
    let hulls: Vec<ConvexHull> = again
        .parts
        .hulls
        .iter()
        .map(|part| part.hull.clone())
        .collect();
    let all = around(&hulls);
    assert!(
        (all.min[0] + 3.0 / 62.0).abs() < 1e-9 && (all.max[0] - (3.0 + 3.0 / 62.0)).abs() < 1e-9,
        "not the beam's parts: {all:?}"
    );
    assert!(again.parts.hulls != first.parts.hulls);
}

#[test]
fn the_take_over_of_a_change_is_the_whole_take_over_with_decomposed_bodies() {
    let play = |whole: bool| {
        let mut world = measured(ModelCollider::Decomposed(DEFAULT), Vec::new());
        with_ball(&mut world, [1.0, 2.0, 1.0], 0.3, 1.0);
        let mut sim = Sim::new(world).unwrap();
        for _ in 0..90 {
            sim.step(1);
        }
        // A change on the running world: the beam, dropped as a second decomposed body.
        let mut running = sim.world().clone();
        with_model(
            &mut running,
            BEAM,
            [6.0, 0.5, 0.0],
            ModelCollider::Decomposed(DEFAULT),
            vec![Component::Body(Body::default())],
        );
        if whole {
            sim.replace_world_whole(running).unwrap();
        } else {
            sim.replace_world(running).unwrap();
        }
        for _ in 0..240 {
            sim.step(1);
        }
        (sim.state_hash(), sim.problems().to_vec())
    };
    let (listed, listed_problems) = play(false);
    let (whole, whole_problems) = play(true);
    assert_eq!(listed, whole, "the listed take-over is not the whole one");
    assert_eq!(listed_problems, whole_problems);
    assert!(listed_problems.is_empty(), "{listed_problems:?}");
}

#[test]
fn without_triangles_handed_over_the_model_is_its_box_until_they_come() {
    let mut world = flat();
    world.set_model_bounds(bounds());
    let id = with_model(
        &mut world,
        CRATE,
        [0.0; 3],
        ModelCollider::Decomposed(DEFAULT),
        vec![Component::Body(Body::of_mass(500.0))],
    );
    let mut sim = Sim::new(world).unwrap();
    sim.step(1);
    // Said once, naming the entity; the model is its box.
    let problems = sim.problems().to_vec();
    assert!(
        problems
            .iter()
            .any(|p| p.contains("decomposed") && p.contains("not handed over the meshes")),
        "{problems:?}"
    );
    assert!(sim.world().model_decompositions(CRATE).is_empty());
    // The host hands the triangles over on the running world: the parts are made, and the
    // trouble is no longer said.
    let mut running = sim.world().clone();
    running.set_model_meshes(meshes(&crate_mesh(), &beam_mesh()));
    running.entity_mut(id).unwrap().name = " Crate".into();
    sim.replace_world(running).unwrap();
    assert!(
        sim.world().model_decomposition(CRATE, DEFAULT).is_some(),
        "the parts were not made"
    );
    let crate_now = sim.world().entity(id).expect("the crate is there");
    assert!(
        sim.world().model_decomposition_trouble(crate_now).is_none(),
        "still trouble: {:?}",
        sim.world().model_decomposition_trouble(crate_now)
    );
}
