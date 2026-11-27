//! Roads as the renderer builds them (no GPU needed): a road without a `material` and `wear`
//! is the mesh it always was, byte for byte.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_math::StateHasher;
use gamecraft_render::roads::{RoadChunk, RoadLook, RoadMeshes, road_meshes};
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
}
