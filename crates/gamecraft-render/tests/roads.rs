//! Roads as the renderer builds them (no GPU needed): a road without a `material`, `wear`
//! and `ruts` is the mesh it always was, byte for byte; so is a world without markings, and the
//! markings of a fixed world hash to a fixed value; a road with `ruts` sinks its wheel tracks in
//! meshes of their own and leaves the rest where it was, and the markings of a rutted road
//! follow the sunk surface.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_math::StateHasher;
use gamecraft_render::roads::{
    MarkingChunk, RoadChunk, RoadLook, RoadMeshes, RutLook, road_meshes,
};
use gamecraft_world::{Component, EntityDraft, HeightField, Road, Terrain, TerrainSource, World};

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
