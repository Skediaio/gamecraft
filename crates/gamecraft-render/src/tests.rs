//! GPU-free tests: meshes, cameras, requests, PNG, the light and wind mappings.

use crate::mesh::{self, MeshData};
use crate::{
    Camera, PictureRequest, Quality, RenderError, encode_png, light, plants, wind_towards,
};
use gamecraft_math::{DVec3, Rng, yaw_forward};
use gamecraft_world::{
    Character, Component, EntityDraft, HeightField, Light, Shape, ShapeKind, Terrain,
    TerrainSource, World,
};
use std::collections::BTreeMap;

fn noise_terrain(size_m: f64, cell_m: f64) -> Terrain {
    Terrain {
        size_m,
        cell_m,
        source: TerrainSource::Noise {
            seed: 7,
            relief_m: 30.0,
            feature_m: 40.0,
            octaves: 4,
            roughness: 0.5,
        },
        ..Default::default()
    }
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f64; 3] {
    [0, 1, 2].map(|k| f64::from(a[k]) - f64::from(b[k]))
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The height at (x, z) of the mesh triangle whose xz projection holds the point, if any.
fn height_on_triangle(p: [[f32; 3]; 3], x: f64, z: f64) -> Option<f64> {
    let [a, b, c] = p.map(|v| v.map(f64::from));
    let det = (b[0] - a[0]) * (c[2] - a[2]) - (c[0] - a[0]) * (b[2] - a[2]);
    if det.abs() < 1e-12 {
        return None;
    }
    let u = ((x - a[0]) * (c[2] - a[2]) - (c[0] - a[0]) * (z - a[2])) / det;
    let v = ((b[0] - a[0]) * (z - a[2]) - (x - a[0]) * (b[2] - a[2])) / det;
    let eps = 1e-9;
    (u >= -eps && v >= -eps && u + v <= 1.0 + eps)
        .then(|| a[1] + u * (b[1] - a[1]) + v * (c[1] - a[1]))
}

#[test]
fn terrain_mesh_agrees_with_the_height_field() {
    // 130 cells per side: chunks of 64, 64 and 2 cells, so there are borders and a thin edge.
    let hf = noise_terrain(130.0, 1.0).build().unwrap();
    let chunks = mesh::terrain_chunks(&hf);
    assert_eq!(chunks.len(), 9);
    let [x0, z0] = hf.min();
    let [x1, z1] = hf.max();

    // Indices in range, triangles facing up, weights summing to 255.
    for chunk in &chunks {
        let m = &chunk.mesh;
        assert_eq!(m.positions.len(), m.normals.len());
        assert_eq!(m.positions.len(), chunk.weights.len());
        for w in &chunk.weights {
            assert_eq!(w.iter().map(|&v| u32::from(v)).sum::<u32>(), 255);
        }
        for [a, b, c] in m.triangles() {
            for i in [a, b, c] {
                assert!((i as usize) < m.positions.len(), "index {i} out of range");
            }
            let (pa, pb, pc) = (
                m.positions[a as usize],
                m.positions[b as usize],
                m.positions[c as usize],
            );
            let n = cross(sub(pb, pa), sub(pc, pa));
            assert!(n[1] > 0.0, "a triangle faces down: {n:?}");
        }
        for n in &m.normals {
            let len = n.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>().sqrt();
            assert!((len - 1.0).abs() < 1e-5 && n[1] > 0.0);
        }
    }

    // Every sample is a vertex, and every position shared by chunks has one normal and one
    // set of weights there (the borders match).
    let mut seen: BTreeMap<[u32; 3], ([u32; 3], [u8; 8])> = BTreeMap::new();
    for chunk in &chunks {
        for ((p, n), w) in chunk
            .mesh
            .positions
            .iter()
            .zip(&chunk.mesh.normals)
            .zip(&chunk.weights)
        {
            let entry = (n.map(f32::to_bits), *w);
            let previous = seen.insert(p.map(f32::to_bits), entry);
            if let Some(previous) = previous {
                assert_eq!(previous, entry, "chunks disagree at {p:?}");
            }
        }
    }
    assert_eq!(seen.len(), hf.cols() * hf.rows());
    for row in 0..hf.rows() {
        for col in 0..hf.cols() {
            let p = [
                (x0 + col as f64 * hf.cell_m()) as f32,
                hf.sample(col, row).unwrap(),
                (z0 + row as f64 * hf.cell_m()) as f32,
            ];
            assert!(
                seen.contains_key(&p.map(f32::to_bits)),
                "sample ({col}, {row}) is no vertex"
            );
        }
    }
    let total: usize = chunks.iter().map(|c| c.mesh.positions.len()).sum();
    assert!(
        total > seen.len(),
        "neighbouring chunks share their borders"
    );

    // The mesh under 1000 random points has the height field's height.
    let mut rng = Rng::new(42);
    for _ in 0..1000 {
        let (x, z) = (rng.range(x0, x1), rng.range(z0, z1));
        let expected = hf.height_at(x, z).unwrap();
        let mut found = None;
        'chunks: for chunk in &chunks {
            let (lo, hi) = chunk.mesh.bounds().unwrap();
            if x < f64::from(lo[0]) - 1e-6
                || x > f64::from(hi[0]) + 1e-6
                || z < f64::from(lo[2]) - 1e-6
                || z > f64::from(hi[2]) + 1e-6
            {
                continue;
            }
            for [a, b, c] in chunk.mesh.triangles() {
                let m = &chunk.mesh.positions;
                if let Some(h) =
                    height_on_triangle([m[a as usize], m[b as usize], m[c as usize]], x, z)
                {
                    found = Some(h);
                    break 'chunks;
                }
            }
        }
        let h = found.unwrap_or_else(|| panic!("no triangle under ({x}, {z})"));
        assert!(
            (h - expected).abs() < 1e-4,
            "at ({x}, {z}) the mesh is at {h}, height_at says {expected}"
        );
    }
}

#[test]
fn layer_weights_follow_the_slope() {
    let flat = mesh::layer_weights(1.0);
    assert_eq!(flat[mesh::LAYER_GRASS], 255);
    let steep = mesh::layer_weights(60f64.to_radians().cos());
    assert_eq!(steep[mesh::LAYER_ROCK], 255);
    let middle = mesh::layer_weights(32f64.to_radians().cos());
    assert!(middle[mesh::LAYER_EARTH] > 0);
    for deg in 0..=90 {
        let w = mesh::layer_weights(f64::from(deg).to_radians().cos());
        assert_eq!(w.iter().map(|&v| u32::from(v)).sum::<u32>(), 255, "{deg}");
    }
}

/// Every undirected edge (by position) is used by exactly two triangles, once each way.
fn assert_closed(m: &MeshData, what: &str) {
    let key = |i: u32| m.positions[i as usize].map(|v| (v * 1e5).round() as i64);
    let mut directed: BTreeMap<([i64; 3], [i64; 3]), usize> = BTreeMap::new();
    for [a, b, c] in m.triangles() {
        for (p, q) in [(a, b), (b, c), (c, a)] {
            *directed.entry((key(p), key(q))).or_default() += 1;
        }
    }
    for ((p, q), n) in &directed {
        assert_eq!(*n, 1, "{what}: edge {p:?}->{q:?} used {n} times one way");
        assert_eq!(
            directed.get(&(*q, *p)),
            Some(&1),
            "{what}: edge {p:?}-{q:?} is not shared by two triangles"
        );
    }
}

/// Unit normals pointing away from `centre`, triangles wound outward.
fn assert_outward(m: &MeshData, centre: [f64; 3], what: &str) {
    for (p, n) in m.positions.iter().zip(&m.normals) {
        let len = n.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>().sqrt();
        assert!((len - 1.0).abs() < 1e-5, "{what}: normal {n:?} not unit");
        let out = [0, 1, 2].map(|k| f64::from(p[k]) - centre[k]);
        let dot: f64 = (0..3).map(|k| out[k] * f64::from(n[k])).sum();
        assert!(dot > 0.0, "{what}: normal {n:?} at {p:?} points inwards");
    }
    for [a, b, c] in m.triangles() {
        let (pa, pb, pc) = (
            m.positions[a as usize],
            m.positions[b as usize],
            m.positions[c as usize],
        );
        let n = cross(sub(pb, pa), sub(pc, pa));
        let mid = [0, 1, 2]
            .map(|k| (f64::from(pa[k]) + f64::from(pb[k]) + f64::from(pc[k])) / 3.0 - centre[k]);
        let dot: f64 = (0..3).map(|k| n[k] * mid[k]).sum();
        assert!(dot > 0.0, "{what}: a triangle is wound inwards");
    }
}

fn assert_bounds(m: &MeshData, lo: [f32; 3], hi: [f32; 3], what: &str) {
    let (l, h) = m.bounds().unwrap();
    for k in 0..3 {
        assert!(
            (l[k] - lo[k]).abs() < 1e-5,
            "{what}: min {l:?}, want {lo:?}"
        );
        assert!(
            (h[k] - hi[k]).abs() < 1e-5,
            "{what}: max {h:?}, want {hi:?}"
        );
    }
}

#[test]
fn shape_meshes_are_closed_outward_and_unit_sized_on_the_ground() {
    let centre = [0.0, 0.5, 0.0];
    let (lo, hi) = ([-0.5, 0.0, -0.5], [0.5, 1.0, 0.5]);
    for (what, m) in [
        ("box", mesh::unit_box()),
        ("cylinder", mesh::unit_cylinder()),
        ("sphere", mesh::unit_sphere()),
    ] {
        assert_closed(&m, what);
        assert_outward(&m, centre, what);
        assert_bounds(&m, lo, hi, what);
        assert_eq!(m.bounds().unwrap().0[1], 0.0, "{what}: base at y = 0");
    }
    assert_eq!(mesh::unit_box().triangle_count(), 12);
}

#[test]
fn a_shape_draws_to_its_scaled_size_on_every_axis() {
    use crate::hlod::Merged;
    use crate::renderer::{model_size, placement_of, shape_size};
    use gamecraft_world::{Model, Scale};
    let close = |got: [f64; 3], want: [f64; 3], what: &str| {
        assert!(
            got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-9),
            "{what}: {got:?} is not {want:?}"
        );
    };
    let mut world = World::new("s", 1);
    let add = |world: &mut World, kind: ShapeKind, size: [f64; 3], scale: Scale| {
        world
            .add_entity(EntityDraft {
                position: [10.0, 0.0, 5.0],
                rotation_y_deg: 90.0,
                scale,
                components: vec![Component::Shape(Shape {
                    visible: true,
                    kind,
                    size,
                    ..Shape::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap()
    };
    // A box takes the scale along each of its own axes.
    let id = add(
        &mut world,
        ShapeKind::Box,
        [2.0, 1.0, 10.0],
        Scale::per_axis(3.0, 2.0, 0.5),
    );
    let e = world.entity(id).unwrap();
    close(shape_size(e, e.shape().unwrap()), [6.0, 2.0, 5.0], "box");
    // A cylinder and a sphere have one width: the middle of the three scales.
    let id = add(
        &mut world,
        ShapeKind::Cylinder,
        [1.0, 2.0, 1.0],
        Scale::per_axis(1.0, 3.0, 10.0),
    );
    let e = world.entity(id).unwrap();
    close(
        shape_size(e, e.shape().unwrap()),
        [3.0, 6.0, 3.0],
        "cylinder",
    );
    let id = add(
        &mut world,
        ShapeKind::Sphere,
        [2.0, 2.0, 2.0],
        Scale::per_axis(1.0, 1.0, 10.0),
    );
    let e = world.entity(id).unwrap();
    close(shape_size(e, e.shape().unwrap()), [2.0, 2.0, 2.0], "sphere");
    // A model takes it along each axis, with the model's own scale.
    let id = world
        .add_entity(EntityDraft {
            position: [0.0; 3],
            scale: Scale::per_axis(2.0, 1.0, 4.0),
            components: vec![Component::Model(Model {
                scale: 0.5,
                ..Model::of("models/crate.glb")
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let e = world.entity(id).unwrap();
    close(model_size(e, e.model().unwrap()), [1.0, 0.5, 2.0], "model");
    // And that is where the vertices go: the box above, turned 90 degrees at (10, 0, 5),
    // covers 5 m along x, 2 m in height and 6 m along z (inside the merged copy's inset).
    let e = world.entities().next().unwrap();
    let m = placement_of(e, shape_size(e, e.shape().unwrap()));
    let mut merged = Merged::default();
    assert!(merged.push_mesh(&mesh::unit_box(), m));
    let (lo, hi) = merged.bounds().unwrap();
    let within = |got: f32, want: f64| (f64::from(got) - want).abs() <= 0.025;
    assert!(
        within(lo.x, 7.5) && within(hi.x, 12.5) && lo.x > 7.5 && hi.x < 12.5,
        "{lo:?} {hi:?}"
    );
    assert!(within(lo.y, 0.0) && within(hi.y, 2.0), "{lo:?} {hi:?}");
    assert!(
        within(lo.z, 2.0) && within(hi.z, 8.0) && lo.z > 2.0 && hi.z < 8.0,
        "{lo:?} {hi:?}"
    );
}

#[test]
fn a_character_is_as_tall_as_its_component_and_faces_north() {
    let c = Character::default();
    let m = mesh::character(&c);
    let (lo, hi) = m.body.bounds().unwrap();
    assert!(lo[1].abs() < 1e-5 && (f64::from(hi[1]) - c.height_m).abs() < 1e-5);
    assert!((f64::from(hi[0]) - c.radius_m).abs() < 1e-5);
    let (vlo, vhi) = m.visor.bounds().unwrap();
    let eye = c.eye_height_m as f32;
    assert!(
        vlo[1] < eye && vhi[1] > eye,
        "the visor spans the eye height"
    );
    assert!(
        vlo[2] < -(c.radius_m as f32) * 0.5,
        "the visor is on the -Z side"
    );
    assert!(vhi[2] < 0.0);
}

fn valley() -> (World, HeightField) {
    let mut world = World::new("valley", 3);
    let terrain = Terrain {
        size_m: 512.0,
        cell_m: 4.0,
        source: TerrainSource::Noise {
            seed: 3,
            relief_m: 60.0,
            feature_m: 200.0,
            octaves: 5,
            roughness: 0.5,
        },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    (world, hf)
}

fn assert_frames(camera: &Camera, lo: [f64; 3], hi: [f64; 3]) {
    for aspect in [16.0 / 9.0, 21.0 / 9.0] {
        for k in 0..8 {
            let corner = [
                if k & 1 == 0 { lo[0] } else { hi[0] },
                if k & 2 == 0 { lo[1] } else { hi[1] },
                if k & 4 == 0 { lo[2] } else { hi[2] },
            ];
            let [x, y] = camera
                .project(corner, aspect)
                .unwrap_or_else(|| panic!("corner {corner:?} behind the camera"));
            assert!(
                x.abs() <= 1.0 && y.abs() <= 1.0,
                "corner {corner:?} at {x}, {y} is outside the frame (aspect {aspect})"
            );
        }
    }
}

#[test]
fn framing_sees_every_corner_of_the_terrain() {
    let (world, hf) = valley();
    let (y0, y1) = hf.height_range();
    let [x0, z0] = hf.min();
    let [x1, z1] = hf.max();
    let camera = Camera::framing(&world, Some(&hf), 16.0 / 9.0);
    camera.validate().unwrap();
    assert_frames(&camera, [x0, f64::from(y0), z0], [x1, f64::from(y1), z1]);
    for aspect in [1.0, 16.0 / 9.0, 21.0 / 9.0] {
        let camera = Camera::framing(&world, Some(&hf), aspect);
        let mut xs = Vec::new();
        for k in 0..8 {
            let corner = [
                if k & 1 == 0 { x0 } else { x1 },
                f64::from(if k & 2 == 0 { y0 } else { y1 }),
                if k & 4 == 0 { z0 } else { z1 },
            ];
            let [x, y] = camera.project(corner, aspect).unwrap();
            assert!(
                x.abs() <= 1.0 && y.abs() <= 1.0,
                "{corner:?} {x} {y} at {aspect}"
            );
            xs.push(x);
        }
        if (aspect - 16.0 / 9.0).abs() < 1e-9 {
            let span = xs.iter().fold(f64::MIN, |a, b| a.max(*b))
                - xs.iter().fold(f64::MAX, |a, b| a.min(*b));
            assert!(
                span / 2.0 >= 0.70,
                "terrain spans {span} of 2 at 16:9: {xs:?}"
            );
        }
    }
    // A bad aspect falls back to 16:9.
    assert_eq!(
        Camera::framing(&world, Some(&hf), f64::NAN),
        Camera::framing(&world, Some(&hf), 16.0 / 9.0)
    );
    assert_eq!(
        Camera::framing(&world, Some(&hf), -2.0),
        Camera::framing(&world, Some(&hf), 16.0 / 9.0)
    );
    // From above, to the south-east of the centre.
    let [cx, cy, cz] = camera.position;
    assert!(
        cx > 0.0 && cz > 0.0 && cy > f64::from(y1),
        "{:?}",
        camera.position
    );
    // Not absurdly far: the terrain fills a good share of the frame.
    let distance = (cx * cx + cz * cz).sqrt();
    assert!(distance < 1000.0, "{distance}");

    // Without the height field the recipe's box is framed.
    let camera = Camera::framing(&world, None, 16.0 / 9.0);
    assert_frames(&camera, [-256.0, -30.0, -256.0], [256.0, 30.0, 256.0]);

    // An empty world frames the origin; a world of entities frames them.
    let mut empty = World::new("empty", 0);
    let camera = Camera::framing(&empty, None, 16.0 / 9.0);
    assert_frames(&camera, [-10.0, 0.0, -10.0], [10.0, 2.0, 10.0]);
    empty
        .add_entity(EntityDraft {
            position: [100.0, 0.0, -40.0],
            components: vec![Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [2.0, 6.0, 2.0],
                color: [1.0, 0.0, 0.0],
                solid: true,
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    let camera = Camera::framing(&empty, None, 16.0 / 9.0);
    assert_frames(&camera, [100.0, 0.0, -40.0], [100.0, 6.0, -40.0]);
}

#[test]
fn first_person_sits_at_eye_height_and_looks_along_the_facing() {
    let mut world = World::new("walk", 0);
    for yaw in [0.0, 90.0, -135.0, 33.0] {
        let id = world
            .add_entity(EntityDraft {
                position: [3.0, 2.0, -7.0],
                rotation_y_deg: yaw,
                components: vec![Component::Character(Character::default())],
                ..EntityDraft::default()
            })
            .unwrap();
        let e = world.entity(id).unwrap();
        let cam = Camera::first_person(e).unwrap();
        assert!((cam.position[1] - (2.0 + Character::default().eye_height_m)).abs() < 1e-12);
        assert_eq!([cam.position[0], cam.position[2]], [3.0, -7.0]);
        let d = [0, 1, 2].map(|k| cam.target[k] - cam.position[k]);
        let len = d.iter().map(|v| v * v).sum::<f64>().sqrt();
        let f = yaw_forward(yaw);
        assert!((d[0] / len - f.x).abs() < 1e-12 && d[1].abs() < 1e-12);
        assert!((d[2] / len - f.z).abs() < 1e-12);

        let third = Camera::third_person(e, 6.0);
        third.validate().unwrap();
        let back = [0, 1, 2].map(|k| third.position[k] - third.target[k]);
        assert!(
            back[0] * f.x + back[2] * f.z < 0.0,
            "third person is behind"
        );
        assert!(back[1] > 0.0, "third person is above");
        let len = back.iter().map(|v| v * v).sum::<f64>().sqrt();
        assert!((len - 6.0).abs() < 1e-9);
    }
    let id = world.add_entity(EntityDraft::default()).unwrap();
    assert_eq!(Camera::first_person(world.entity(id).unwrap()), None);
}

#[test]
fn a_camera_component_gives_the_view_its_entity_aims() {
    let mut world = World::new("cams", 0);
    let mut last = None;
    for (yaw, pitch, fov) in [
        (0.0, 0.0, 60.0),
        (90.0, 30.0, 45.0),
        (-135.0, -20.0, 90.0),
        (33.0, 85.0, 5.0),
    ] {
        let id = world
            .add_entity(EntityDraft {
                name: "Cam".into(),
                position: [3.0, 2.0, -7.0],
                rotation_y_deg: yaw,
                components: vec![Component::Camera(gamecraft_world::Camera {
                    fov_y_deg: fov,
                    pitch_deg: pitch,
                    exposure: Some(1.0),
                })],
                ..EntityDraft::default()
            })
            .unwrap();
        let e = world.entity(id).unwrap();
        let cam = Camera::of_entity(e).unwrap();
        cam.validate().unwrap();
        assert_eq!(cam.position, [3.0, 2.0, -7.0]);
        assert_eq!(cam.fov_y_deg, fov, "the component's field of view");
        let d = [0, 1, 2].map(|k| cam.target[k] - cam.position[k]);
        let len = d.iter().map(|v| v * v).sum::<f64>().sqrt();
        assert!((len - 10.0).abs() < 1e-9, "ten metres ahead");
        // Closed form: the facing, brought level, times the cosine of the pitch, plus up
        // times its sine: a positive pitch looks up.
        let (sin, cos) = pitch.to_radians().sin_cos();
        let f = yaw_forward(yaw) * cos + DVec3::Y * sin;
        for k in 0..3 {
            assert!(
                (d[k] / len - f[k]).abs() < 1e-12,
                "axis {k}, yaw {yaw}, pitch {pitch}"
            );
        }
        last = Some((cam, yaw, pitch, fov));
    }
    // The same view as the parameters of view.render give: position, target and field of
    // view, number for number.
    let (stored, yaw, pitch, fov) = last.unwrap();
    let (sin, cos) = pitch.to_radians().sin_cos();
    let target = DVec3::new(3.0, 2.0, -7.0) + (yaw_forward(yaw) * cos + DVec3::Y * sin) * 10.0;
    assert_eq!(
        stored,
        Camera {
            position: [3.0, 2.0, -7.0],
            target: target.to_array(),
            fov_y_deg: fov,
        }
    );
    // Without a camera component there is no view; a camera's exposure does not move it.
    let bare = world.add_entity(EntityDraft::default()).unwrap();
    assert_eq!(Camera::of_entity(world.entity(bare).unwrap()), None);
    let e = world.entity_mut(bare).unwrap();
    e.set_component(Component::Camera(gamecraft_world::Camera::default()));
    let level = Camera::of_entity(e).unwrap();
    e.set_component(Component::Camera(gamecraft_world::Camera {
        exposure: Some(-2.0),
        ..gamecraft_world::Camera::default()
    }));
    assert_eq!(Camera::of_entity(e).unwrap(), level);
}

#[test]
fn a_point_of_the_picture_gives_the_ray_a_click_sends() {
    let aspect = 16.0 / 9.0;
    for camera in [
        Camera {
            position: [0.0, 5.0, 20.0],
            target: [0.0, 0.0, 0.0],
            fov_y_deg: 60.0,
        },
        Camera {
            position: [3.0, 2.0, -7.0],
            target: [-40.0, 12.0, 80.0],
            fov_y_deg: 90.0,
        },
    ] {
        camera.validate().unwrap();
        let forward =
            (DVec3::from_array(camera.target) - DVec3::from_array(camera.position)).normalize();
        // The centre of the picture looks at the target.
        let dir = camera.direction([0.0, 0.0], aspect).unwrap();
        assert!((dir - forward).length() < 1e-12, "{dir}");
        for ndc in [[0.5, -0.25], [-1.0, 1.0], [0.9, 0.1]] {
            let dir = camera.direction(ndc, aspect).unwrap();
            assert!((dir.length() - 1.0).abs() < 1e-12, "a unit vector: {dir}");
            // A point far along the ray projects back onto the same point of the picture.
            let far = DVec3::from_array(camera.position) + dir * 500.0;
            let back = camera.project(far.to_array(), aspect).unwrap();
            assert!(
                (back[0] - ndc[0]).abs() < 1e-9 && (back[1] - ndc[1]).abs() < 1e-9,
                "{ndc:?} came back as {back:?}"
            );
        }
        // x grows to the right, y upwards: a point right of the centre looks right of it,
        // and a point above the centre looks higher.
        let centre = camera.direction([0.0, 0.0], aspect).unwrap();
        let right = camera.direction([0.5, 0.0], aspect).unwrap();
        let up = camera.direction([0.0, 0.5], aspect).unwrap();
        let to_the_right = forward.cross(DVec3::Y).normalize();
        assert!(
            right.dot(to_the_right) > centre.dot(to_the_right) && up.y > centre.y,
            "{centre} {right} {up}"
        );
        // Not a number, no aspect, or a camera that is not valid: nothing.
        assert!(camera.direction([f64::NAN, 0.0], aspect).is_none());
        assert!(camera.direction([0.0, 0.0], 0.0).is_none());
        let bad = Camera {
            position: [1.0, 1.0, 1.0],
            target: [1.0, 1.0, 1.0],
            fov_y_deg: 60.0,
        };
        assert!(bad.direction([0.0, 0.0], aspect).is_none());
    }
}

fn request() -> PictureRequest {
    PictureRequest {
        width: 640,
        height: 360,
        camera: Camera {
            position: [0.0, 10.0, 20.0],
            target: [0.0, 0.0, 0.0],
            fov_y_deg: 60.0,
        },
        time_s: 0.0,
        shadow_filter: None,
        exposure: None,
    }
}

fn refused(r: PictureRequest, field: &str) {
    match r.validate() {
        Err(RenderError::BadRequest(m)) => {
            assert!(m.contains(field), "{m:?} should name {field}");
            assert!(RenderError::BadRequest(m).to_string().ends_with('.'));
        }
        other => panic!("{field}: expected a bad request, got {other:?}"),
    }
}

#[test]
fn bad_requests_are_refused_with_the_field_named() {
    request().validate().unwrap();
    let mut r = request();
    r.width = 15;
    refused(r, "request.width");
    r.width = 3841;
    refused(r, "request.width");
    let mut r = request();
    r.height = 2161;
    refused(r, "request.height");
    let mut r = request();
    r.time_s = f64::NAN;
    refused(r, "request.time_s");
    let mut r = request();
    r.camera.position[1] = f64::NAN;
    refused(r, "camera.position[1]");
    let mut r = request();
    r.camera.target[2] = f64::INFINITY;
    refused(r, "camera.target[2]");
    for fov in [4.9, 150.1, f64::NAN] {
        let mut r = request();
        r.camera.fov_y_deg = fov;
        refused(r, "camera.fov_y_deg");
    }
    let mut r = request();
    r.camera.target = r.camera.position;
    refused(r, "camera.position");
    // The limits themselves are allowed.
    let mut r = request();
    (r.width, r.height, r.camera.fov_y_deg) = (16, 2160, 150.0);
    r.validate().unwrap();
    (r.width, r.height, r.camera.fov_y_deg) = (3840, 16, 5.0);
    r.validate().unwrap();
    // A picture's own exposure is within the stops the environment's takes.
    for stops in [-8.0, -1.0, 0.0, 2.5, 8.0] {
        let mut r = request();
        r.exposure = Some(stops);
        r.validate().unwrap();
    }
    for stops in [-8.5, 8.5, f64::NAN, f64::INFINITY] {
        let mut r = request();
        r.exposure = Some(stops);
        refused(r, "request.exposure");
    }
}

#[test]
fn encode_png_round_trips_and_refuses_a_wrong_length() {
    let (w, h) = (7u32, 5u32);
    let rgba: Vec<u8> = (0..w * h * 4).map(|i| (i * 37 % 256) as u8).collect();
    let file = encode_png(&rgba, w, h).unwrap();
    let decoder = png::Decoder::new(file.as_slice());
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).unwrap();
    assert_eq!((info.width, info.height), (w, h));
    assert_eq!(info.color_type, png::ColorType::Rgba);
    assert_eq!(&buf[..info.buffer_size()], rgba.as_slice());

    for (len, w, h) in [(rgba.len() - 1, 7, 5), (rgba.len(), 5, 7 + 1), (0, 0, 0)] {
        match encode_png(&rgba[..len], w, h) {
            Err(RenderError::BadRequest(m)) => assert!(m.contains("bytes"), "{m}"),
            other => panic!("expected a bad request, got {other:?}"),
        }
    }
}

#[test]
fn wind_from_the_north_blows_south_and_from_the_east_blows_west() {
    let close = |a: [f64; 3], b: [f64; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-12);
    assert!(
        close(wind_towards(0.0), [0.0, 0.0, 1.0]),
        "{:?}",
        wind_towards(0.0)
    );
    assert!(
        close(wind_towards(90.0), [-1.0, 0.0, 0.0]),
        "{:?}",
        wind_towards(90.0)
    );
    assert!(close(wind_towards(180.0), [0.0, 0.0, -1.0]));
    assert!(close(wind_towards(270.0), [1.0, 0.0, 0.0]));
}

#[test]
fn exposure_follows_the_light() {
    assert_eq!(light::auto_ev(60.0), 15.0);
    assert!((light::auto_ev(10.0) - 13.5).abs() < 1e-9);
    // Continuous where the day curve meets the metered one, and falling into the night.
    assert!(
        (light::auto_ev(9.999) - 13.5).abs() < 0.2,
        "{}",
        light::auto_ev(9.999)
    );
    let mut previous = f64::INFINITY;
    for e in (-30..=60).rev() {
        let ev = light::auto_ev(f64::from(e));
        assert!(ev <= previous + 1e-9, "EV rises as the sun sinks at {e}");
        assert!(ev >= -2.5);
        previous = ev;
    }
    assert!(light::auto_ev(-30.0) < 0.0);
    assert!((light::daylight_lux(0.0) - 760.0).abs() < 60.0);

    let mut env = gamecraft_world::Environment {
        time_of_day_h: 12.0,
        ..Default::default()
    };
    let noon = light::exposure_ev(&env, false);
    env.time_of_day_h = 0.0;
    let midnight = light::exposure_ev(&env, false);
    assert!(
        noon > 12.0 && midnight < 2.0,
        "noon {noon}, midnight {midnight}"
    );
    env.time_of_day_h = 12.0;
    env.mist = 1.0;
    assert!(light::exposure_ev(&env, false) < noon);

    // The environment's `exposure`, in stops on top of the automatic one: +1 is a stop
    // brighter, so an EV lower; a picture's own stops take its place.
    env.mist = 0.0;
    let automatic = light::exposure_ev(&env, false);
    for stops in [-8.0, -1.5, 1.0, 8.0] {
        env.exposure = stops;
        let ev = light::exposure_ev(&env, false);
        assert!(
            (ev - (automatic - stops)).abs() < 1e-9,
            "{stops} stops: {ev} against {automatic}"
        );
    }
    env.exposure = 2.0;
    assert!(
        (light::exposure_ev_for(&env, false, -1.0) - (automatic + 1.0)).abs() < 1e-9,
        "a picture's own exposure replaces the environment's"
    );
}

#[test]
fn an_unknown_species_has_a_nearest_known_id() {
    assert!(plants::known("quercus-robur"));
    assert!(!plants::known("quercus-robr"));
    assert_eq!(
        plants::nearest_species("quercus-robr"),
        Some("quercus-robur")
    );
    assert_eq!(
        plants::nearest_species("Betula Pendula"),
        Some("betula-pendula")
    );
    assert_eq!(plants::edit_distance("kitten", "sitting"), 3);
    assert_eq!(plants::edit_distance("", "abc"), 3);
    assert!(plants::mature_height_m("quercus-robur").unwrap() > 5.0);
}

#[test]
fn a_plant_generates_parts_with_wind_weights() {
    let plant = plants::generate("betula-pendula", 1, 1.0).unwrap();
    assert!(!plant.parts.is_empty());
    for p in &plant.parts {
        assert_eq!(p.positions.len(), p.wind.len());
        assert_eq!(p.positions.len(), p.uvs.len());
        assert!(p.indices.iter().all(|&i| (i as usize) < p.positions.len()));
    }
    assert!(plants::generate("no-such-plant", 1, 1.0).is_none());
}

#[test]
fn the_apron_joins_the_terrain_and_ends_at_the_plane() {
    let (_world, hf) = valley();
    let plane = 3.5;
    let apron = mesh::terrain_apron(&hf, plane);
    let width = mesh::apron_width_m(&hf);
    assert_eq!(width, 76.8);
    let [x0, z0] = hf.min();
    let [x1, z1] = hf.max();
    let (lc, lr) = (hf.cols() - 1, hf.rows() - 1);
    let per = 2 * (lc + lr);
    let m = &apron.mesh;
    assert_eq!(m.positions.len(), per * (mesh::APRON_RINGS + 1));
    assert_eq!(m.normals.len(), m.positions.len());
    assert_eq!(apron.weights.len(), m.positions.len());
    // Inner ring: the terrain's border vertices, bit for bit.
    let terrain: Vec<[f32; 3]> = mesh::terrain_chunks(&hf)
        .into_iter()
        .flat_map(|c| c.mesh.positions)
        .collect();
    for p in m.positions.iter().take(per) {
        assert!(terrain.contains(p), "{p:?} is not a terrain vertex");
    }
    // Outer ring at the plane height and the full width away.
    for p in m.positions.iter().skip(per * mesh::APRON_RINGS) {
        assert_eq!(p[1], plane as f32);
        let (x, z) = (f64::from(p[0]), f64::from(p[2]));
        let outside = (x0 - x).max(x - x1).max(z0 - z).max(z - z1);
        assert!((outside - width).abs() < 1e-3, "{p:?}");
    }
    // Beyond the inner ring nothing lies inside or on the square.
    for p in m.positions.iter().skip(per) {
        let (x, z) = (f64::from(p[0]), f64::from(p[2]));
        assert!(
            x < x0 || x > x1 || z < z0 || z > z1,
            "{p:?} is over the terrain"
        );
    }
    for p in m.positions.iter() {
        let (x, z) = (f64::from(p[0]), f64::from(p[2]));
        assert!(
            !(x > x0 && x < x1 && z > z0 && z < z1),
            "{p:?} is inside the square"
        );
    }
    // Indices in range, triangles face up, normals unit and upward, weights sum to 255.
    assert!(m.indices.iter().all(|&i| (i as usize) < m.positions.len()));
    assert_eq!(m.triangle_count(), 2 * per * mesh::APRON_RINGS);
    for [a, b, c] in m.triangles() {
        let p = [a, b, c].map(|i| m.positions[i as usize]);
        let n = cross(sub(p[1], p[0]), sub(p[2], p[0]));
        assert!(n[1] > 0.0, "triangle {p:?} faces down");
    }
    for n in &m.normals {
        let len = n.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>().sqrt();
        assert!((len - 1.0).abs() < 1e-5 && n[1] > 0.0, "{n:?}");
    }
    for w in &apron.weights {
        assert_eq!(w.iter().map(|v| u32::from(*v)).sum::<u32>(), 255);
    }
    let outer = apron.weights.iter().skip(per * mesh::APRON_RINGS);
    for w in outer {
        assert_eq!(w[mesh::LAYER_GRASS], 255);
    }
}

#[test]
fn lamps_keep_the_blue_hour_and_the_night_darker() {
    // VisionCraft's studio: with lamps the blue hour is exposed 2 EV darker, the night 0.8 EV,
    // the day not at all.
    for e in [20.0, 10.0] {
        assert_eq!(light::lamp_ev(e), 0.0, "no lamp allowance by day at {e}");
    }
    assert!(
        (light::lamp_ev(-2.0) - 2.0).abs() < 1e-9,
        "{}",
        light::lamp_ev(-2.0)
    );
    assert!(
        (light::lamp_ev(-20.0) - 0.8).abs() < 1e-9,
        "{}",
        light::lamp_ev(-20.0)
    );
    for e in -30..2 {
        assert!(
            light::lamp_ev(f64::from(e)) > 0.0,
            "a lamp allowance at {e}"
        );
    }
    let env = gamecraft_world::Environment {
        time_of_day_h: 0.0,
        ..Default::default()
    };
    let without = light::exposure_ev(&env, false);
    let with = light::exposure_ev(&env, true);
    assert!(with > without && with - without < 1.0, "{without} {with}");
}

fn lit_world() -> World {
    let mut world = World::new("lights", 1);
    let mut add = |position: [f64; 3], yaw: f64, components: Vec<Component>| {
        world
            .add_entity(EntityDraft {
                position,
                rotation_y_deg: yaw,
                components,
                ..EntityDraft::default()
            })
            .unwrap()
    };
    let lantern = Light {
        color: [1.0, 0.8, 0.5],
        intensity_cd: 50.0,
        range_m: 8.0,
        on: true,
    };
    // 1: a character carrying a lantern, facing east (yaw -90).
    add(
        [10.0, 2.0, 0.0],
        -90.0,
        vec![
            Component::Character(Character::default()),
            Component::Light(lantern.clone()),
        ],
    );
    // 2: a box of 1 x 3 x 1 standing at a height of 1, with a light on top.
    add(
        [0.0, 1.0, 5.0],
        0.0,
        vec![
            Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [1.0, 3.0, 1.0],
                color: [0.5; 3],
                solid: true,
            }),
            Component::Light(Light::default()),
        ],
    );
    // 3: a light that is off.
    add(
        [-5.0, 0.0, 0.0],
        0.0,
        vec![Component::Light(Light {
            on: false,
            ..Light::default()
        })],
    );
    // 4: a light on its own.
    add([-9.0, 0.5, 3.0], 0.0, vec![Component::Light(lantern)]);
    // 5: a box without a light.
    add(
        [3.0, 0.0, 3.0],
        0.0,
        vec![Component::Shape(Shape {
            visible: true,
            kind: ShapeKind::Sphere,
            size: [1.0; 3],
            color: [0.5; 3],
            solid: false,
        })],
    );
    world
}

#[test]
fn every_light_that_is_on_becomes_a_spot_at_a_sensible_height() {
    let mut world = lit_world();
    let spots = light::spots(&world);
    assert_eq!(spots.len(), 3, "{spots:?}");
    let [carried, beacon, alone] = [&spots[0], &spots[1], &spots[2]];

    // A lantern at hand height, beside the body (outside its radius), on its right hand side:
    // facing east, right is south (+Z).
    let c = Character::default();
    let [x, y, z] = carried.position;
    assert!(
        (y - (2.0 + c.height_m * light::HAND_HEIGHT_SHARE)).abs() < 1e-9,
        "{y}"
    );
    let side = ((x - 10.0).powi(2) + z.powi(2)).sqrt();
    assert!(side > c.radius_m, "the lantern is outside the body: {side}");
    assert!(z > 0.0 && (x - 10.0).abs() < 1e-9, "{:?}", carried.position);
    assert_eq!(carried.color, [1.0, 0.8, 0.5]);
    assert!((carried.lumens - 50.0 * 4.0 * std::f64::consts::PI).abs() < 1e-9);
    assert_eq!(carried.range_m, 8.0);

    // On a box: over its top (base 1, 3 m tall).
    assert_eq!(beacon.position[0], 0.0);
    assert_eq!(beacon.position[2], 5.0);
    let top = 1.0 + 3.0 * world.entities().nth(1).unwrap().scale.y;
    assert!(
        beacon.position[1] > top && beacon.position[1] < top + 0.5,
        "{:?} over the top {top}",
        beacon.position
    );
    // On its own: a little over its base.
    assert!(alone.position[1] > 0.5 && alone.position[1] <= 0.5 + 1.5);

    // The carried light moves with its character.
    let id = world.entities().next().unwrap().id;
    world.entity_mut(id).unwrap().position = [20.0, 2.0, 0.0];
    let moved = light::spots(&world);
    assert!((moved[0].position[0] - 20.0).abs() < 1e-9);
}

#[test]
fn quality_names_parse_and_a_wrong_one_names_the_choices() {
    assert_eq!(Quality::parse("low"), Ok(Quality::Low));
    assert_eq!(Quality::parse("medium"), Ok(Quality::Medium));
    assert_eq!(Quality::parse("high"), Ok(Quality::High));
    assert_eq!(Quality::default(), Quality::Medium);
    for q in [Quality::Low, Quality::Medium, Quality::High] {
        assert_eq!(Quality::parse(q.name()), Ok(q));
    }
    let e = Quality::parse("ultra").unwrap_err();
    assert!(
        e.contains("ultra") && e.contains("low, medium, high"),
        "{e}"
    );
}

// ---- combat effects ----

mod combat {
    use crate::Camera;
    use crate::effects::{
        self, CROSSHAIR_INNER_PX, CROSSHAIR_OUTER_PX, IMPACT_LIFE_S, IMPACT_RADIUS_M, Impact,
        Tracer,
    };

    fn tracer(age_s: f64) -> Tracer {
        Tracer {
            from: [0.0, 1.0, 0.0],
            to: [0.0, 1.0, -20.0],
            age_s,
        }
    }

    #[test]
    fn a_tracer_is_a_wide_dim_glow_under_a_thin_bright_core() {
        let segments = effects::tracer_segments(&tracer(0.0));
        assert_eq!(segments.len(), 2);
        let (glow, core) = (segments[0], segments[1]);
        assert!(glow.width_px > core.width_px, "the glow is wider");
        assert!(glow.rgba[3] < core.rgba[3], "the glow is dimmer");
        assert_eq!((core.from, core.to), ([0.0, 1.0, 0.0], [0.0, 1.0, -20.0]));
        let old = effects::tracer_segments(&tracer(10.0));
        assert!(old[1].rgba[3] < core.rgba[3], "an old tracer is dimmer");
        assert!(old[1].rgba[3] > 0, "but still there");
    }

    #[test]
    fn a_tracer_that_is_not_finite_is_left_out() {
        let mut t = tracer(0.0);
        t.to[1] = f64::NAN;
        assert!(effects::tracer_segments(&t).is_empty());
    }

    fn impact(age_s: f64) -> Impact {
        Impact {
            point: [1.0, 2.0, 3.0],
            normal: [0.0, 1.0, 0.0],
            age_s,
        }
    }

    #[test]
    fn a_puff_swells_then_shrinks_and_is_gone_after_a_second() {
        let radius = |age| effects::impact_puff(&impact(age)).map(|(_, r)| r);
        assert_eq!(radius(0.0), Some(0.0));
        let swelling = radius(0.06).unwrap();
        let full = radius(0.12).unwrap();
        let fading = radius(0.6).unwrap();
        assert!(swelling < full && fading < full && fading > 0.0);
        assert!((full - IMPACT_RADIUS_M).abs() < 1e-9);
        assert_eq!(radius(IMPACT_LIFE_S), None);
        assert_eq!(radius(-0.1), None);
        assert_eq!(radius(f64::NAN), None);
    }

    #[test]
    fn a_puff_rises_off_the_surface_along_its_normal() {
        let (centre, radius) = effects::impact_puff(&impact(0.12)).unwrap();
        assert_eq!((centre[0], centre[2]), (1.0, 3.0));
        assert!((centre[1] - (2.0 + radius * 0.5)).abs() < 1e-9);
    }

    #[test]
    fn the_crosshair_is_four_arms_of_a_fixed_pixel_length_round_the_view_centre() {
        let camera = Camera {
            position: [0.0, 1.6, 0.0],
            target: [0.0, 1.6, -10.0],
            fov_y_deg: 70.0,
        };
        let height = 720;
        let segments = effects::crosshair_segments(&camera, height);
        assert_eq!(segments.len(), 8, "four outlines and four arms");
        let metres_per_px = 2.0 * (35.0_f64).to_radians().tan() / f64::from(height);
        for s in &segments[4..] {
            // One metre ahead of the eye, along the view.
            assert!((s.from[2] + 1.0).abs() < 1e-9 && (s.to[2] + 1.0).abs() < 1e-9);
            let d = ((s.to[0] - s.from[0]).powi(2) + (s.to[1] - s.from[1]).powi(2)).sqrt();
            let want = (CROSSHAIR_OUTER_PX - CROSSHAIR_INNER_PX) * metres_per_px;
            assert!((d - want).abs() < 1e-9, "{d} against {want}");
        }
        assert!(
            segments[..4].iter().all(|s| s.rgba[0] == 0),
            "dark outlines first"
        );
        assert!(effects::crosshair_segments(&camera, 0).is_empty());
        let degenerate = Camera {
            target: camera.position,
            ..camera
        };
        assert!(effects::crosshair_segments(&degenerate, height).is_empty());
    }
}

#[test]
fn painted_layers_reach_the_chunks_and_the_apron() {
    let mut t = noise_terrain(256.0, 2.0);
    t.layers = ["grass", "rock", "road"]
        .iter()
        .map(|n| gamecraft_world::TerrainLayer {
            name: (*n).into(),
            color: [0.2, 0.2, 0.2],
            roughness: 0.9,
        })
        .collect();
    t.edits = vec![gamecraft_world::TerrainEdit::Paint {
        layer: "road".into(),
        center: [0.0, 0.0],
        radius_m: 20.0,
        strength: 1.0,
        falloff: 0.2,
    }]
    .into();
    let h = t.build().unwrap();
    // Every vertex carries its sample's weights from the height field.
    for chunk in mesh::terrain_chunks(&h) {
        let nx = chunk.mesh.positions.len();
        assert_eq!(chunk.weights.len(), nx);
        let cols = 1 + (h.cols() - 1 - chunk.first_col).min(mesh::TERRAIN_CHUNK_CELLS);
        for (i, w) in chunk.weights.iter().enumerate() {
            let (c, r) = (chunk.first_col + i % cols, chunk.first_row + i / cols);
            assert_eq!(Some(*w), h.weight(c, r), "({c}, {r})");
        }
    }
    let centre = mesh::terrain_chunks(&h)
        .into_iter()
        .flat_map(|c| c.mesh.positions.into_iter().zip(c.weights))
        .find(|(p, _)| p[0] == 0.0 && p[2] == 0.0)
        .unwrap();
    assert_eq!(centre.1[2], 255);
    // The apron's border ring is the terrain's weights; its outer ring the first layer.
    let apron = mesh::terrain_apron(&h, 0.0);
    let per = apron.weights.len() / (mesh::APRON_RINGS + 1);
    assert_eq!(apron.weights[0], h.weight(0, 0).unwrap());
    for w in apron.weights.iter().skip(per * mesh::APRON_RINGS) {
        assert_eq!(w[0], 255, "{w:?}");
    }
    for w in &apron.weights {
        assert_eq!(w.iter().map(|v| u32::from(*v)).sum::<u32>(), 255);
    }
}

// ---- the sun's shadow filter ----

#[test]
fn shadow_filters_are_named_parsed_and_given_a_radius() {
    use crate::{ShadowFilter, ShadowFilterKind};
    use visioncraft_render as vc;
    for (name, kind) in [
        ("hard", ShadowFilterKind::Hard),
        ("pcf4", ShadowFilterKind::Pcf4),
        ("pcf9", ShadowFilterKind::Pcf9),
        ("pcf16", ShadowFilterKind::Pcf16),
        ("pcss", ShadowFilterKind::Pcss),
    ] {
        let filter = ShadowFilter::parse(name, None).unwrap();
        assert_eq!((filter.kind, filter.name()), (kind, name));
    }
    // The 16-tap filters spread over a radius: VisionCraft's default when none is given.
    assert_eq!(
        ShadowFilter::parse("pcf16", None).unwrap().radius_m,
        Some(0.03)
    );
    assert_eq!(
        ShadowFilter::parse("pcss", None).unwrap().radius_m,
        Some(0.15)
    );
    assert_eq!(ShadowFilter::parse("pcf4", None).unwrap().radius_m, None);
    assert_eq!(ShadowFilter::parse("hard", None).unwrap().radius_m, None);
    assert_eq!(
        ShadowFilter::parse("pcss", Some(0.2)).unwrap().radius_m,
        Some(0.2)
    );
    // Refusals that name the parameter and the way out.
    let e = ShadowFilter::parse("soft", None).unwrap_err();
    assert!(e.contains("shadow_filter") && e.contains("pcss"), "{e}");
    let e = ShadowFilter::parse("pcf9", Some(0.2)).unwrap_err();
    assert!(
        e.contains("shadow_radius_m") && e.contains("pcf16") && e.contains("pcss"),
        "{e}"
    );
    for bad in [-0.1, 1.5, f64::NAN] {
        let e = ShadowFilter::parse("pcf16", Some(bad)).unwrap_err();
        assert!(
            e.contains("shadow_radius_m") && e.contains("0 to 1"),
            "{bad}: {e}"
        );
    }
    // The presets: what they were (4 taps at low and medium), and high with 16 taps over
    // 3 cm; an override replaces the preset's filter. Never fast shading (holes on Intel's Mesa).
    let taps = |q: &vc::Quality| match q.shadow_filter {
        vc::ShadowFilter::Hard => 1,
        vc::ShadowFilter::Pcf { taps, .. } => taps,
        vc::ShadowFilter::Pcss { .. } => 100,
        // The enum is not exhaustive: a filter to come is none of these.
        _ => u32::MAX,
    };
    for quality in [Quality::Low, Quality::Medium] {
        let live = crate::renderer::live_quality(quality, None);
        assert_eq!(taps(&live), 4, "{quality:?}");
        assert!(!live.fast_shading);
    }
    let high = crate::renderer::live_quality(Quality::High, None);
    assert_eq!(
        high.shadow_filter,
        vc::ShadowFilter::Pcf {
            taps: 16,
            radius_m: 0.03
        }
    );
    assert!(!high.fast_shading);
    let pcss = ShadowFilter::parse("pcss", Some(0.2)).unwrap();
    let live = crate::renderer::live_quality(Quality::Low, Some(pcss));
    assert_eq!(
        live.shadow_filter,
        vc::ShadowFilter::Pcss { max_radius_m: 0.2 }
    );
    assert_eq!(
        live.lod_distance_percent,
        vc::Quality::LOW.lod_distance_percent
    );
    assert!(!live.fast_shading, "the full shaders compile PCSS");
    // A picture with a filter of its own is drawn at the highest quality with that filter.
    let still = crate::renderer::still_quality(ShadowFilter::parse("pcf9", None).unwrap());
    assert_eq!(taps(&still), 9);
    assert_eq!(still.render_scale, vc::Quality::HIGH.render_scale);
}

// ---- water surfaces as meshes ----

/// The area of a flat mesh and whether every triangle faces up.
fn flat(mesh: &MeshData) -> (f64, bool) {
    let mut area = 0.0;
    let mut up = true;
    for t in mesh.triangles() {
        let p: Vec<[f64; 3]> = t
            .iter()
            .map(|&i| {
                mesh.positions
                    .get(i as usize)
                    .copied()
                    .unwrap_or_default()
                    .map(f64::from)
            })
            .collect();
        let (a, b, c) = (p[0], p[1], p[2]);
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        up &= n[1] > 0.0;
        area += 0.5 * (n[1] * n[1] + n[0] * n[0] + n[2] * n[2]).sqrt();
    }
    (area, up)
}

#[test]
fn a_water_outline_becomes_a_flat_mesh_facing_up() {
    let square = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
    let mesh = mesh::water_polygon(&square, 2.5).unwrap();
    assert_eq!(mesh.triangle_count(), 2, "a square is two triangles");
    assert_eq!(flat(&mesh), (4.0, true));
    assert!(
        mesh.positions.iter().all(|p| p[1] == 2.5),
        "flat at its level"
    );
    // The same square wound the other way, with its first point repeated at the end and a
    // point doubled: the same mesh.
    let mut cw = square;
    cw.reverse();
    let mut ragged: Vec<[f64; 2]> = cw.to_vec();
    ragged.extend([cw[0], cw[0]]);
    let again = mesh::water_polygon(&ragged, 2.5).unwrap();
    assert_eq!(flat(&again), (4.0, true));
    assert_eq!(again.triangle_count(), 2);
    // A concave L: its area, to a square millimetre, every triangle facing up.
    let ell = [
        [0.0, 0.0],
        [4.0, 0.0],
        [4.0, 1.0],
        [1.0, 1.0],
        [1.0, 3.0],
        [0.0, 3.0],
    ];
    let mesh = mesh::water_polygon(&ell, 0.0).unwrap();
    assert_eq!(mesh.triangle_count(), 4);
    let (area, up) = flat(&mesh);
    assert!((area - 6.0).abs() < 1e-6 && up, "{area} {up}");
    // A many-sided outline (the 64 points allowed): a regular 64-gon's area is close to the
    // circle's.
    let circle: Vec<[f64; 2]> = (0..64)
        .map(|k| {
            let a = 2.0 * std::f64::consts::PI * f64::from(k) / 64.0;
            [10.0 * a.cos(), 10.0 * a.sin()]
        })
        .collect();
    let mesh = mesh::water_polygon(&circle, 1.0).unwrap();
    assert_eq!(mesh.triangle_count(), 62);
    let (area, up) = flat(&mesh);
    // (A 64-gon's area is a little under the circle's 314.159.)
    assert!((area - 313.65).abs() < 0.05 && up, "{area} {up}");
    // A bow tie is cut into its two lobes: what the simulation's even-odd rule covers too.
    let bow = [[0.0, 0.0], [2.0, 2.0], [2.0, 0.0], [0.0, 2.0]];
    let mesh = mesh::water_polygon(&bow, 0.0).unwrap();
    assert_eq!(mesh.triangle_count(), 2);
    assert_eq!(flat(&mesh), (4.0, true));
    // What has no surface (every point on one line) is refused with a sentence.
    let e = mesh::water_polygon(&[[0.0, 0.0], [1.0, 1.0]], 0.0).unwrap_err();
    assert!(e.contains("three distinct points"), "{e}");
    let e = mesh::water_polygon(&[[0.0, 0.0], [1.0, 0.0], [f64::NAN, 1.0]], 0.0).unwrap_err();
    assert!(e.contains("finite"), "{e}");
    let e =
        mesh::water_polygon(&[[0.0, 0.0], [1.0, 0.0], [2.0, 0.0], [3.0, 0.0]], 0.0).unwrap_err();
    assert!(e.contains("simple polygon") || e.contains("three"), "{e}");
}

// ---------------------------------------------------------------------------- near and far planes

/// The camera used below: anywhere valid, looking north.
fn plane_camera(position: [f64; 3]) -> Camera {
    Camera {
        position,
        target: [position[0], position[1], position[2] - 10.0],
        fov_y_deg: 60.0,
    }
}

/// A 4 km scene: the ground from -2 km to 2 km, up to 12 m high.
const SCENE: (gamecraft_math::DVec3, gamecraft_math::DVec3) = (
    gamecraft_math::DVec3::new(-2000.0, 0.0, -2000.0),
    gamecraft_math::DVec3::new(2000.0, 12.0, 2000.0),
);

#[test]
fn the_near_plane_inside_the_scene_is_fixed_and_the_far_plane_reaches_the_scene() {
    let inside = plane_camera([0.0, 1.7, 0.0]);
    let seen = inside.planes(Some(SCENE), [], false);
    assert_eq!(
        (seen.near, seen.far),
        (0.05, 20_000.0),
        "nothing is closer than 5 cm: {seen:?}"
    );
    let eyes = inside.planes(Some(SCENE), [], true);
    assert_eq!((eyes.near, eyes.far), (0.1, 20_000.0), "{eyes:?}");
    let nowhere = inside.planes(None, [], false);
    assert_eq!((nowhere.near, nowhere.far), (0.05, 20_000.0), "{nowhere:?}");
    // The same view from 15 km south: the far plane follows the scene's farthest corner.
    let far = plane_camera([0.0, 1.7, 15_000.0]).planes(Some(SCENE), [], false);
    let eye = gamecraft_math::DVec3::new(0.0, 1.7, 15_000.0);
    let farthest = (0..8)
        .map(|k| {
            let c = gamecraft_math::DVec3::new(
                if k & 1 == 0 { -2000.0 } else { 2000.0 },
                if k & 2 == 0 { 0.0 } else { 12.0 },
                if k & 4 == 0 { -2000.0 } else { 2000.0 },
            );
            eye.distance(c)
        })
        .fold(0.0, f64::max);
    assert_eq!(far.far, 2.0 * farthest, "{far:?}");
}

#[test]
fn a_camera_outside_the_scene_keeps_half_the_way_to_it_in_front_of_its_near_plane() {
    // 600 m beyond the scene's edge and 600 m up. The nearest point of its box is the edge
    // 588 m below the eye, 840 m away; the ground under the eye is 600 m down, and that
    // ground is drawn too: it is the nearest thing, and the near plane is half the way to it.
    let over = plane_camera([60.0, 600.0, -2600.0]).planes(Some(SCENE), [0.0], false);
    assert_eq!(over.near, 300.0, "{over:?}");
    // The same eye with nothing drawn under it (no ground, no sea): half the way to the box.
    let high = plane_camera([60.0, 600.0, -2600.0]).planes(Some(SCENE), [], false);
    let approach = gamecraft_math::DVec3::new(0.0, 588.0, 600.0).length();
    assert_eq!(high.near, 0.5 * approach, "{high:?}");
    // A camera 2 m above the ground, 100 m outside the edge: the ground under it is the
    // nearest thing drawn, not the scene 100 m away.
    let low = plane_camera([0.0, 2.0, -2100.0]).planes(Some(SCENE), [0.0], false);
    assert_eq!(low.near, 1.0, "{low:?}");
    // Through the eyes the near plane is never less than 10 cm, wherever the eye is.
    let eyes = plane_camera([0.0, 2.0, -2100.0]).planes(Some(SCENE), [0.0], true);
    assert_eq!(eyes.near, 1.0, "{eyes:?}");
    // The sea counts as a plane too: 1 m under the eye, it keeps the near plane at 0.5 m.
    let sea = plane_camera([0.0, 1.0, -2100.0]).planes(Some(SCENE), [0.0, 0.0], false);
    assert_eq!(sea.near, 0.5, "{sea:?}");
    // A plane whose height is not finite is ignored: only the way to the box counts.
    let nan = plane_camera([0.0, 2.0, -2100.0]).planes(Some(SCENE), [f64::NAN], false);
    assert_eq!(nan.near, 50.0, "{nan:?}");
}

#[test]
fn a_scene_box_that_is_not_finite_counts_as_no_scene() {
    let bad = (
        gamecraft_math::DVec3::new(-2000.0, f64::NAN, -2000.0),
        gamecraft_math::DVec3::new(2000.0, 12.0, 2000.0),
    );
    let planes = plane_camera([0.0, 600.0, -2600.0]).planes(Some(bad), [], false);
    assert_eq!((planes.near, planes.far), (0.05, 20_000.0), "{planes:?}");
}

#[test]
fn a_scene_whose_numbers_overflow_keeps_the_planes_of_no_scene() {
    // An entity a non-finite or absurd distance away must not turn the projection into NaNs.
    let huge = (
        gamecraft_math::DVec3::new(-1e308, 0.0, -1e308),
        gamecraft_math::DVec3::new(1e308, 1e308, 1e308),
    );
    let planes = plane_camera([0.0, 1.7, 0.0]).planes(Some(huge), [0.0], false);
    assert!(
        planes.near.is_finite() && planes.far.is_finite(),
        "{planes:?}"
    );
    assert!(planes.near < planes.far, "{planes:?}");
    // The box with a corner that is not finite counts as no scene.
    let bad = (
        gamecraft_math::DVec3::NEG_INFINITY,
        gamecraft_math::DVec3::new(1.0, 1.0, 1.0),
    );
    let planes = plane_camera([0.0, 1.7, 0.0]).planes(Some(bad), [f64::NAN], false);
    assert_eq!((planes.near, planes.far), (0.05, 20_000.0), "{planes:?}");
}

#[test]
fn the_planes_give_the_depth_resolution_the_depth_tests_rely_on() {
    // The resolution of a standard `Depth32Float` buffer (depth 0 to 1), which the planes are
    // still chosen for: next to 1 two values are 2^-24 apart, and a surface `d` away moves by
    // near / d^2 per metre, so two surfaces are told apart from about 2^-24 x d^2 / near on.
    // VisionCraft's buffer is reversed-Z since v0.2.4 and resolves better than this at any
    // near plane (`camera.rs`; `decisions.md`, 2026-12-01).
    let resolution = |metres: f64, near: f64| 2.0_f64.powi(-24) * metres * metres / near;
    let at_14 = resolution(14.0, 0.05);
    assert!(at_14 > 2.2e-4 && at_14 < 2.4e-4, "{at_14:e}");
    let at_400 = resolution(400.0, 0.05);
    assert!(at_400 > 0.18 && at_400 < 0.20, "{at_400:e}");
    let over = plane_camera([60.0, 600.0, -2600.0]).planes(Some(SCENE), [0.0], false);
    assert_eq!(over.near, 300.0);
    let at_2650 = resolution(2650.0, over.near);
    assert!(
        at_2650 > 1.0e-3 && at_2650 < 2.0e-3,
        "{at_2650:e} for {over:?}"
    );
}

#[test]
fn the_depth_resolution_formula_is_the_real_projection_s_to_within_half_a_percent() {
    // How far a gap moves the stored depth of the projection the host passes, in units of the
    // last place of a standard `Depth32Float` next to 1 (`2^-24`), with the projection as the
    // GPU gets it (`Camera::matrices`: glam's in f64, rounded to f32) and exact arithmetic
    // from its entries: two surfaces are told apart from one unit on. (VisionCraft reverses
    // the matrix for its reversed-Z buffer since v0.2.4; this is the host's own depth.)
    let units = |metres: f64, near: f64, gap: f64| {
        let planes = crate::camera::Planes {
            near,
            far: 20_000.0,
        };
        let (_, proj, _) = plane_camera([0.0, 1.7, 0.0]).matrices(16.0 / 9.0, planes);
        let depth = |d: f64| {
            let z = -d;
            (f64::from(proj.z_axis.z) * z + f64::from(proj.w_axis.z)) / -z
        };
        (depth(metres + gap) - depth(metres)) / 2.0_f64.powi(-24)
    };
    for metres in [1.0, 100.0, 1000.0, 5000.0] {
        // The formula of `the_planes_give_the_depth_resolution_the_depth_tests_rely_on`, for
        // a near plane of 10 cm: it moves the depth by one unit there, and by a tenth of one
        // with a near plane of 1 cm: the nearer plane costs ten times the resolution.
        let formula = 2.0_f64.powi(-24) * metres * metres / 0.1;
        let wide = units(metres, 0.1, formula);
        assert!(
            wide > 0.995 && wide < 1.005,
            "{metres} m, near 0.1: a gap of the formula moves the depth {wide:.4} units"
        );
        let narrow = units(metres, 0.01, formula);
        assert!(
            narrow > 0.0995 && narrow < 0.1005,
            "{metres} m, near 0.01: a gap of the formula moves the depth {narrow:.4} units"
        );
    }
}
