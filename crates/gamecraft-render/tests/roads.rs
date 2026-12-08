//! Roads as the renderer builds them (no GPU needed): a road without a `material`, `wear`
//! and `ruts` is the mesh it always was, byte for byte; so is a world without markings, and the
//! markings of a fixed world hash to a fixed value; a road with `ruts` sinks its wheel tracks in
//! meshes of their own and leaves the rest where it was, and the markings of a rutted road
//! follow the sunk surface. Where three roads that flatten the ground meet, their junction patch
//! is drawn with the look of the road on top, and the retaining walls of a road with a `wall`
//! are meshes of the wall's look once the terrain's own field is handed over
//! ([`road_meshes_over`]).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_math::StateHasher;
use gamecraft_render::roads::{
    MarkingChunk, RoadChunk, RoadLook, RoadMeshes, RutLook, road_meshes, road_meshes_over,
};
use gamecraft_world::{
    Component, EntityDraft, HeightField, Road, RoadFlatten, RoadMarking, RoadRuts, RoadWall,
    Terrain, TerrainEdit, TerrainSource, World, limits::MARKING_LIFT_M,
};

/// A slope of 1 in 12 rising to the north with a cross slope, 256 m at 2 m cells.
fn sloped() -> (World, HeightField) {
    let cols = 17u32;
    let heights: Vec<f64> = (0..cols * cols)
        .map(|i| {
            let (c, r) = (f64::from(i % cols), f64::from(i / cols));
            (16.0 - r) * 16.0 / 12.0 + c * 0.3 + if i % 4 == 0 { 0.8 } else { 0.0 }
        })
        .collect();
    let terrain = Terrain::new(
        256.0,
        2.0,
        TerrainSource::Grid {
            cols,
            rows: cols,
            heights: heights.into(),
        },
    );
    let field = terrain.build().unwrap();
    let mut world = World::new("roads", 1);
    world.terrain = Some(terrain);
    (world, field)
}

/// Every kind of piece: a straight road, a bendy one that widens (joins both ways, round
/// ends, slices), a coloured diagonal, a lane with flat ends.
fn pieces_world() -> (World, HeightField) {
    let (mut world, field) = sloped();
    let mut roads = vec![
        Road::new(vec![[0.0, 120.0], [0.0, -120.0]]),
        Road {
            tier: 1,
            ..Road::new(vec![[-120.0, 3.0], [120.0, -3.0]])
        },
        Road {
            color: [0.2, 0.15, 0.1],
            tier: 2,
            ..Road::new(vec![[-100.0, -100.0], [100.0, 100.0]])
        },
    ];
    let mut bendy = Road::new(vec![
        [-110.0, 60.0],
        [-60.0, 50.0],
        [-20.0, 70.0],
        [30.0, 40.0],
        [70.0, 80.0],
        [110.0, 30.0],
    ]);
    bendy.width_m = 5.0;
    bendy.widths_m = vec![4.0, 5.0, 7.0, 6.0, 8.0, 5.0];
    bendy.tier = 3;
    roads.push(bendy);
    let mut lane = Road::new(vec![[-90.0, -60.0], [-40.0, -80.0], [20.0, -70.0]]);
    lane.ends = gamecraft_world::RoadEnds::Flat;
    lane.lift_m = 0.05;
    roads.push(lane);
    for road in roads {
        world
            .add_entity(EntityDraft {
                components: vec![Component::Road(road)],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    (world, field)
}

/// The bits of what the renderer builds: the chunks in order with their cells and looks,
/// then every mesh's positions, normals, indices, and whether it has UVs.
fn digest(built: &RoadMeshes) -> u64 {
    let mut h = StateHasher::new();
    h.write_u64(built.roads);
    h.write_u64(built.triangles);
    h.write_u64(built.clips);
    for p in &built.problems {
        h.write_str(p);
    }
    h.write_u64(built.chunks.len() as u64);
    for c in &built.chunks {
        hash_chunk(&mut h, c);
    }
    h.finish()
}

fn hash_chunk(h: &mut StateHasher, c: &RoadChunk) {
    h.write_u64(c.chunk[0] as u64);
    h.write_u64(c.chunk[1] as u64);
    match &c.look {
        // What the chunks of flat roads always hashed: their colour.
        RoadLook::Flat(color) => {
            for v in color {
                h.write_f32(f32::from_bits(*v));
            }
        }
        RoadLook::Textured(surface) => {
            h.write_str("textured");
            h.write_str(&format!("{surface:?}"));
        }
    }
    let m = &c.mesh;
    h.write_u64(m.positions.len() as u64);
    for p in &m.positions {
        for v in p {
            h.write_f32(*v);
        }
    }
    for n in &m.normals {
        for v in n {
            h.write_f32(*v);
        }
    }
    h.write_u64(m.indices.len() as u64);
    for i in &m.indices {
        h.write_u32(*i);
    }
    match &m.uvs {
        None => h.write_u8(0),
        Some(uvs) => {
            h.write_u8(1);
            h.write_u64(uvs.len() as u64);
            for uv in uvs {
                for v in uv {
                    h.write_f32(*v);
                }
            }
        }
    }
}

/// The bits of the markings the renderer builds: their count and triangles, then every
/// chunk's cells, look and mesh.
fn marking_digest(built: &RoadMeshes) -> u64 {
    let mut h = StateHasher::new();
    h.write_u64(built.markings.len() as u64);
    h.write_u64(built.paint_triangles);
    for c in &built.markings {
        hash_marking_chunk(&mut h, c);
    }
    h.finish()
}

fn hash_marking_chunk(h: &mut StateHasher, c: &MarkingChunk) {
    h.write_u64(c.chunk[0] as u64);
    h.write_u64(c.chunk[1] as u64);
    for v in c.look.color {
        h.write_u32(v);
    }
    match &c.look.image {
        None => h.write_u8(0),
        Some(image) => {
            h.write_u8(1);
            h.write_str(image);
        }
    }
    let m = &c.mesh;
    h.write_u64(m.positions.len() as u64);
    for p in &m.positions {
        for v in p {
            h.write_f32(*v);
        }
    }
    h.write_u64(m.indices.len() as u64);
    for i in &m.indices {
        h.write_u32(*i);
    }
    match &m.uvs {
        None => h.write_u8(0),
        Some(uvs) => {
            h.write_u8(1);
            for uv in uvs {
                for v in uv {
                    h.write_f32(*v);
                }
            }
        }
    }
}

/// `pieces_world` with markings on every road: the default kinds, a pack's yellow line on
/// the bendy road that widens, an image on the lane.
fn marked_world() -> (World, HeightField) {
    let (mut world, field) = pieces_world();
    let mut yellow = gamecraft_world::MarkingKind::new("yellow");
    yellow.color = [0.9, 0.75, 0.1];
    yellow.width_m = 0.15;
    yellow.pattern = Some(gamecraft_world::MarkingPattern {
        dash_m: 2.0,
        gap_m: 4.0,
    });
    let mut arrow = gamecraft_world::MarkingKind::new("arrow");
    arrow.image = Some("markings/arrow.png".into());
    arrow.width_m = 1.2;
    arrow.length_m = Some(3.0);
    world.set_marking_catalog(vec![yellow, arrow]);
    let kinds: [&[&str]; 5] = [
        &["centre-dashed", "edge-left", "edge-right"],
        &["centre"],
        &["yellow"],
        &["centre-dashed", "yellow"],
        &["arrow"],
    ];
    let ids: Vec<_> = world
        .entities()
        .filter_map(|e| e.road().map(|_| e.id))
        .collect();
    assert_eq!(ids.len(), kinds.len());
    for (id, kinds) in ids.into_iter().zip(kinds) {
        let Some(r) = world.entity_mut(id).and_then(|e| e.road_mut()) else {
            continue;
        };
        r.markings = kinds
            .iter()
            .map(|k| gamecraft_world::RoadMarking::new(k))
            .collect();
    }
    world.validate().unwrap();
    (world, field)
}

#[test]
fn a_road_without_a_material_is_the_mesh_it_always_was() {
    let (world, field) = pieces_world();
    let built = road_meshes(&world, Some(&field));
    assert!(built.problems.is_empty(), "{:?}", built.problems);
    assert_eq!(built.roads, 5);
    let d = digest(&built);
    println!("roads without a material: digest {d:#018x}");
    // Taken on the code before `material` and `wear` existed (commit bfaee8b, this test's
    // worlds and digest).
    assert_eq!(d, 0x10f3_131a_cb7b_35ca, "a flat road's mesh moved");
    // The same world, the same bits.
    assert_eq!(digest(&road_meshes(&world, Some(&field))), d);
    // A world without markings has none.
    let built = road_meshes(&world, Some(&field));
    assert!(built.markings.is_empty() && built.paint_triangles == 0);
}

/// A flat world of 200 m at 1 m cells with one lane along x, 4 m wide, lifted 0.1 m, its
/// ends flat, `ruts` or none.
fn lane(ruts: Option<(f64, f64)>) -> (World, HeightField) {
    let terrain = Terrain::new(200.0, 1.0, TerrainSource::Flat { height_m: 0.0 });
    let field = terrain.build().unwrap();
    let mut world = World::new("lane", 1);
    world.terrain = Some(terrain);
    let mut road = Road::new(vec![[-30.0, 0.0], [30.0, 0.0]]);
    road.width_m = 4.0;
    road.lift_m = 0.1;
    road.ends = gamecraft_world::RoadEnds::Flat;
    road.ruts = ruts.map(|(depth_m, width_m)| gamecraft_world::RoadRuts { depth_m, width_m });
    world
        .add_entity(EntityDraft {
            components: vec![Component::Road(road)],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, field)
}

#[test]
fn ruts_sink_the_tracks_in_meshes_of_their_own_and_leave_the_rest() {
    let (plain, field) = lane(None);
    let (rutted, _) = lane(Some((0.08, 0.6)));
    let a = road_meshes(&plain, Some(&field));
    let b = road_meshes(&rutted, Some(&field));
    assert!(a.problems.is_empty() && b.problems.is_empty());
    assert_eq!((a.roads, b.roads), (1, 1));
    // Without ruts every vertex of the lane is the lift above the flat ground.
    assert!(!a.chunks.is_empty());
    for c in &a.chunks {
        assert!(c.ruts.is_none());
        for p in &c.mesh.positions {
            assert!((f64::from(p[1]) - 0.1).abs() < 1e-6, "{p:?}");
        }
    }
    // With ruts the polygons of the two tracks (0.6 m wide, centred 1 m from each edge, so
    // 0.7 to 1.3 m from the middle of the lane) are in meshes of their own, sunk to the
    // depth at the centre of a track and back at the lift at its edges; everything else is
    // where it was.
    let tracks: Vec<&RoadChunk> = b.chunks.iter().filter(|c| c.ruts.is_some()).collect();
    assert!(tracks.len() >= 2, "{} chunks of tracks", tracks.len());
    let (mut north, mut south, mut lowest, mut highest) = (false, false, f32::MAX, f32::MIN);
    for c in &b.chunks {
        for p in &c.mesh.positions {
            if c.ruts.is_some() {
                let across = f64::from(p[2]).abs();
                assert!(
                    across > 0.7 - 1e-5 && across < 1.3 + 1e-5,
                    "a vertex of a track, {p:?}"
                );
                assert!(p[1] <= 0.1 + 1e-6 && p[1] >= 0.1 - 0.08 - 1e-5, "{p:?}");
                north |= p[2] < 0.0;
                south |= p[2] > 0.0;
                lowest = lowest.min(p[1]);
                highest = highest.max(p[1]);
            } else {
                assert!((f64::from(p[1]) - 0.1).abs() < 1e-6, "{p:?}");
            }
        }
    }
    assert!(north && south, "both tracks are drawn");
    assert!(
        (f64::from(lowest) - 0.02).abs() < 1e-4,
        "the centre of a track is sunk to the depth: {lowest}"
    );
    assert!(
        (f64::from(highest) - 0.1).abs() < 1e-4,
        "the edges of a track are at the lift: {highest}"
    );
    // More polygons than without: each track is cut out of the lane's surface.
    let polygons = |m: &RoadMeshes| {
        m.chunks
            .iter()
            .map(|c| c.mesh.positions.len())
            .sum::<usize>()
    };
    assert!(polygons(&b) > polygons(&a) + tracks.len() * 8);
    // The tracks are darkened as the world says of the depth (1 - 0.45 x depth / 0.10 m).
    let road = rutted.entities().next().unwrap().road().unwrap();
    let shade = RutLook::of(road).unwrap().shade();
    assert!((f64::from(shade) - 0.64).abs() < 1e-6, "{shade}");
    assert!(
        tracks
            .iter()
            .all(|c| c.ruts.as_ref().is_some_and(|r| r.shade() == shade))
    );
    // The same world, the same bits.
    assert_eq!(digest(&b), digest(&road_meshes(&rutted, Some(&field))));
}

#[test]
fn the_markings_of_a_fixed_world_hash_to_a_fixed_value() {
    let (world, field) = marked_world();
    let built = road_meshes(&world, Some(&field));
    assert!(built.problems.is_empty(), "{:?}", built.problems);
    assert!(built.paint_triangles > 500, "{}", built.paint_triangles);
    // Three looks: the engine's white paint, the pack's yellow, and the arrow's image.
    let looks: std::collections::BTreeSet<String> = built
        .markings
        .iter()
        .map(|c| format!("{:?}", c.look))
        .collect();
    assert_eq!(looks.len(), 3, "{looks:?}");
    // The road surfaces are the meshes they were without the markings.
    let (bare, _) = pieces_world();
    assert_eq!(digest(&built), digest(&road_meshes(&bare, Some(&field))));
    let d = marking_digest(&built);
    println!("markings of the fixed world: digest {d:#018x}");
    // Taken on this test's world when the markings were built (2026-12-06).
    assert_eq!(d, MARKED_DIGEST, "the markings' meshes moved");
    // The same world, the same bits.
    assert_eq!(marking_digest(&road_meshes(&world, Some(&field))), d);
}

/// The markings of `marked_world`: `tests/roads.rs`'s world, hashed by `marking_digest`.
const MARKED_DIGEST: u64 = 0x2ce4_2f60_8da3_d969;

/// The triangles of the roads' meshes of `built`, in the ground plane, each with the heights of
/// its corners, by 2 m cell of the ones it touches.
struct RoadTriangles {
    /// `(a, b, c)`: the ground position of each corner and its height.
    triangles: Vec<[[f64; 3]; 3]>,
    /// The indices of the triangles whose box touches a cell.
    cells: std::collections::BTreeMap<(i64, i64), Vec<usize>>,
}

impl RoadTriangles {
    fn of(built: &RoadMeshes) -> Self {
        let f = |v: f32| f64::from(v);
        let mut index = RoadTriangles {
            triangles: Vec::new(),
            cells: std::collections::BTreeMap::new(),
        };
        for c in &built.chunks {
            let m = &c.mesh;
            for tri in m.indices.as_chunks::<3>().0 {
                let tri = [
                    m.positions[tri[0] as usize],
                    m.positions[tri[1] as usize],
                    m.positions[tri[2] as usize],
                ];
                let i = index.triangles.len();
                index
                    .triangles
                    .push(tri.map(|p| [f(p[0]), f(p[1]), f(p[2])]));
                let (lo, hi) = (
                    [
                        f(tri[0][0]).min(f(tri[1][0])).min(f(tri[2][0])) - 1e-3,
                        f(tri[0][2]).min(f(tri[1][2])).min(f(tri[2][2])) - 1e-3,
                    ],
                    [
                        f(tri[0][0]).max(f(tri[1][0])).max(f(tri[2][0])) + 1e-3,
                        f(tri[0][2]).max(f(tri[1][2])).max(f(tri[2][2])) + 1e-3,
                    ],
                );
                for col in (lo[0] / 2.0).floor() as i64..=(hi[0] / 2.0).floor() as i64 {
                    for row in (lo[1] / 2.0).floor() as i64..=(hi[1] / 2.0).floor() as i64 {
                        index.cells.entry((col, row)).or_default().push(i);
                    }
                }
            }
        }
        index
    }

    /// The heights the mesh has at the ground point `p`: one for each triangle that holds it
    /// or has it within an f32 hair of its edge (more than one where a road overlaps itself,
    /// at a bend).
    fn heights(&self, p: [f64; 2]) -> Vec<f64> {
        let dot = |a: [f64; 2], b: [f64; 2]| a[0] * b[0] + a[1] * b[1];
        let mut out = Vec::new();
        let cell = (p[0] / 2.0, p[1] / 2.0);
        // A point within a hair of a cell's line may be asked of the cell next to it.
        for col in (cell.0 - 1e-4).floor() as i64..=(cell.0 + 1e-4).floor() as i64 {
            for row in (cell.1 - 1e-4).floor() as i64..=(cell.1 + 1e-4).floor() as i64 {
                for &i in self
                    .cells
                    .get(&(col, row))
                    .map_or(&[][..], |v| v.as_slice())
                {
                    let t = self.triangles[i];
                    let (a2, b2) = (
                        [t[1][0] - t[0][0], t[1][2] - t[0][2]],
                        [t[2][0] - t[0][0], t[2][2] - t[0][2]],
                    );
                    let q = [p[0] - t[0][0], p[1] - t[0][2]];
                    let (d00, d01, d11) = (dot(a2, a2), dot(a2, b2), dot(b2, b2));
                    let (d20, d21) = (dot(q, a2), dot(q, b2));
                    let den = d00 * d11 - d01 * d01;
                    if !den.is_finite() || den <= 0.0 {
                        continue;
                    }
                    let (u, v) = ((d11 * d20 - d01 * d21) / den, (d00 * d21 - d01 * d20) / den);
                    // A vertex of paint cut on the edge of a triangle is on it to an f32 ulp of
                    // its coordinates (a few millionths of a metre at 100 m): a hair, in shares
                    // of the triangle.
                    if u >= -1e-4 && v >= -1e-4 && u + v <= 1.0 + 1e-4 {
                        out.push(t[0][1] + u * (t[1][1] - t[0][1]) + v * (t[2][1] - t[0][1]));
                    }
                }
            }
        }
        out
    }
}

#[test]
fn the_paint_of_the_renderer_lies_on_the_rutted_surface_it_is_drawn_on() {
    // Every road of the fixed world rutted (8 cm deep, lifted 10 cm for it), a line over the
    // centre of a track of each added to its markings.
    let (mut world, field) = marked_world();
    let ids: Vec<_> = world
        .entities()
        .filter_map(|e| e.road().map(|_| e.id))
        .collect();
    for id in &ids {
        let road = world.entity_mut(*id).unwrap().road_mut().unwrap();
        road.lift_m = 0.1;
        road.ruts = Some(RoadRuts {
            depth_m: 0.08,
            width_m: 0.6,
        });
        road.markings.push(RoadMarking {
            kind: "centre".into(),
            offset_m: Some(1.0),
            from_m: None,
            to_m: None,
        });
    }
    world.validate().unwrap();
    let built = road_meshes(&world, Some(&field));
    assert!(built.problems.is_empty(), "{:?}", built.problems);
    assert!(
        built.chunks.iter().any(|c| c.ruts.is_some()),
        "the tracks have meshes of their own"
    );
    assert!(built.paint_triangles > 500, "{}", built.paint_triangles);
    // Every vertex of every mesh of paint lies a lift above a triangle of the roads' meshes:
    // the paint the renderer draws is the rutted surface it is drawn on, raised.
    let roads = RoadTriangles::of(&built);
    assert!(roads.triangles.len() > 100);
    let (mut checked, mut sunk) = (0, 0);
    for c in &built.markings {
        assert!(c.mesh.indices.len() % 3 == 0);
        for p in &c.mesh.positions {
            let hs = roads.heights([f64::from(p[0]), f64::from(p[2])]);
            assert!(!hs.is_empty(), "{p:?} is off the roads' meshes");
            let y = f64::from(p[1]);
            let best = hs
                .iter()
                .map(|h| (y - h - MARKING_LIFT_M).abs())
                .fold(f64::INFINITY, f64::min);
            assert!(
                best < 1e-4,
                "{p:?}: {best} m off the lift above the roads, {hs:?}"
            );
            let above = y - field.height_at(f64::from(p[0]), f64::from(p[2])).unwrap();
            if above < 0.1 + MARKING_LIFT_M - 0.03 {
                sunk += 1;
            }
            checked += 1;
        }
    }
    assert!(checked > 1000, "{checked} vertices of paint");
    assert!(sunk > 100, "{sunk} vertices of paint lie in a rut");
    // The tracks' meshes are what they were without the markings: the paint moves nothing.
    let (mut bare, _) = marked_world();
    for id in &ids {
        let r = bare.entity_mut(*id).unwrap().road_mut().unwrap();
        r.lift_m = 0.1;
        r.ruts = Some(RoadRuts {
            depth_m: 0.08,
            width_m: 0.6,
        });
    }
    let bare = road_meshes(&bare, Some(&field));
    assert_eq!(digest(&built), digest(&bare), "the roads' meshes moved");
    // The same world, the same bits.
    assert_eq!(
        marking_digest(&built),
        marking_digest(&road_meshes(&world, Some(&field)))
    );
}

/// A flat terrain of `size` metres at `cell` metre cells.
fn flat(size: f64, cell: f64) -> Terrain {
    Terrain::new(
        size,
        cell,
        TerrainSource::Grid {
            cols: 2,
            rows: 2,
            heights: [0.0; 4].to_vec().into(),
        },
    )
}

fn flattening(points: Vec<[f64; 2]>, color: [f32; 3], flatten: RoadFlatten) -> Component {
    let mut road = Road::new(points);
    road.color = color;
    road.flatten = Some(flatten);
    Component::Road(road)
}

/// Three roads that flatten the ground and meet at the origin, each in its own colour: the
/// last one draws on top.
fn meeting_world() -> (World, gamecraft_world::Ground, [f32; 3]) {
    let mut world = World::new("meeting", 1);
    world.terrain = Some(flat(256.0, 1.0));
    let shoulder = RoadFlatten::new(8.0, None);
    let colours = [[0.8, 0.1, 0.1], [0.1, 0.8, 0.1], [0.1, 0.1, 0.8]];
    for (name, points, colour) in [
        ("west", vec![[-100.0, 0.0], [0.0, 0.0]], colours[0]),
        ("east", vec![[0.0, 0.0], [100.0, 0.0]], colours[1]),
        ("north", vec![[0.0, 100.0], [0.0, 0.0]], colours[2]),
    ] {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                components: vec![flattening(points, colour, shoulder.clone())],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    let ground = world.build_ground().unwrap().unwrap();
    (world, ground, colours[2])
}

#[test]
fn the_patch_where_three_roads_meet_is_drawn_with_the_look_of_the_top_road() {
    let (world, ground, top) = meeting_world();
    let field = ground.field.as_ref();
    let natural = ground.natural.as_deref();
    let built = road_meshes_over(&world, Some(field), natural);
    assert!(built.problems.is_empty(), "{:?}", built.problems);
    assert_eq!(built.roads, 3);
    assert_eq!(built.junctions, 1, "one patch");
    assert!(
        built.walls.is_empty() && built.wall_triangles == 0,
        "no wall asked"
    );
    // The patch's vertices: inside the disc, at the ground plus the patch's offset.
    let junction = &world.road_junctions()[0];
    let level = field.height_at(0.0, 0.0).unwrap();
    let mut on_patch = 0usize;
    for c in &built.chunks {
        if c.look != RoadLook::Flat(top.map(f32::to_bits)) {
            continue;
        }
        for p in &c.mesh.positions {
            if f64::from(p[0]) * f64::from(p[0]) + f64::from(p[2]) * f64::from(p[2]) <= 9.0
                && (f64::from(p[1]) - level - junction.offset).abs() < 1e-5
            {
                on_patch += 1;
            }
        }
    }
    assert!(on_patch >= 20, "{on_patch} vertices of the patch");
    // The chunks of the top road's look grew by the patch against a world without it.
    let mut two = world.clone();
    let north = two.find("north").unwrap();
    two.remove_entity(north);
    let two_ground = two.build_ground().unwrap().unwrap();
    let two = road_meshes_over(&two, Some(&two_ground.field), two_ground.natural.as_deref());
    assert_eq!(two.junctions, 0);
    let of_top = |b: &RoadMeshes| -> usize {
        b.chunks
            .iter()
            .filter(|c| c.look == RoadLook::Flat(top.map(f32::to_bits)))
            .map(|c| c.mesh.positions.len())
            .sum()
    };
    assert!(
        of_top(&built) > of_top(&two),
        "{} against {}",
        of_top(&built),
        of_top(&two)
    );
    assert!(built.triangles > two.triangles);
    // The same world, the same bits.
    assert_eq!(
        digest(&road_meshes_over(&world, Some(field), natural)),
        digest(&built)
    );
    // A world whose roads do not flatten the ground has no patch, as before.
    let (plain, plain_field) = pieces_world();
    assert_eq!(road_meshes(&plain, Some(&plain_field)).junctions, 0);
}

#[test]
fn the_walls_of_a_road_are_drawn_in_their_look_once_the_terrain_own_field_comes_too() {
    let mut world = World::new("walled", 1);
    let mut terrain = flat(256.0, 1.0);
    // A trench from the road's edge: 4 m down from 3 m out, as far as the road runs.
    terrain.edits.push(TerrainEdit::Lower {
        center: [0.0, 600.0],
        radius_m: 597.0,
        strength_m: 4.0,
        falloff: 0.0,
    });
    world.terrain = Some(terrain);
    let color = [0.3, 0.25, 0.2];
    let mut flatten = RoadFlatten::new(8.0, None);
    flatten.wall = Some(RoadWall {
        above_m: 1.0,
        color,
        material: None,
    });
    let id = world
        .add_entity(EntityDraft {
            name: "fill".into(),
            components: vec![flattening(
                vec![[-100.0, 0.0], [100.0, 0.0]],
                [0.1; 3],
                flatten,
            )],
            ..EntityDraft::default()
        })
        .unwrap();
    let ground = world.build_ground().unwrap().unwrap();
    // Without the terrain's own field there is no wall to draw.
    let bare = road_meshes(&world, Some(&ground.field));
    assert!(bare.walls.is_empty() && bare.wall_triangles == 0);
    let built = road_meshes_over(&world, Some(&ground.field), ground.natural.as_deref());
    assert!(built.problems.is_empty(), "{:?}", built.problems);
    assert!(!built.walls.is_empty(), "walls are drawn");
    assert!(built.wall_triangles > 100, "{}", built.wall_triangles);
    for c in &built.walls {
        assert_eq!(c.look, RoadLook::Flat(color.map(f32::to_bits)));
        assert!(
            c.mesh.uvs.is_none(),
            "a flat wall has no texture coordinates"
        );
        for p in &c.mesh.positions {
            let y = f64::from(p[1]);
            assert!((-4.0 - 1e-6..=1e-6).contains(&y), "{p:?}");
        }
        for n in &c.mesh.normals {
            let (x, y, z) = (f64::from(n[0]), f64::from(n[1]), f64::from(n[2]));
            let length = (x * x + y * y + z * z).sqrt();
            assert!((length - 1.0).abs() < 1e-5, "{n:?}");
        }
    }
    // The walls are the ground's: the same list the world gives.
    let walls = world
        .retaining_walls_over(ground.natural.as_deref().unwrap(), &ground.field)
        .unwrap();
    assert!(walls.iter().all(|w| w.road == id) && !walls.is_empty());
    // A wall with a material is drawn textured, with the tile of its image.
    let mut textured = world.clone();
    let road = textured.entity_mut(id).unwrap().road_mut().unwrap();
    let wall = road.flatten.as_mut().unwrap().wall.as_mut().unwrap();
    wall.material = Some(gamecraft_world::RoadMaterial::default());
    let g2 = textured.build_ground().unwrap().unwrap();
    let built = road_meshes_over(&textured, Some(&g2.field), g2.natural.as_deref());
    assert!(!built.walls.is_empty());
    assert!(
        built
            .walls
            .iter()
            .all(|c| { matches!(c.look, RoadLook::Textured(_)) && c.mesh.uvs.is_some() })
    );
    // The same world, the same bits.
    let again = road_meshes_over(&textured, Some(&g2.field), g2.natural.as_deref());
    assert_eq!(built.wall_triangles, again.wall_triangles);
    let first = built
        .walls
        .first()
        .map(|c| (c.chunk, c.mesh.positions.clone()));
    let second = again
        .walls
        .first()
        .map(|c| (c.chunk, c.mesh.positions.clone()));
    assert_eq!(first, second);
}
