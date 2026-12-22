//! One ground, however it was reached (`docs/decisions.md`, 2026-12-22, *One ground*): the
//! ground a change rebuilds in place ([`World::rebuild_ground`], [`World::reground_soil`]) is
//! bit for bit the ground a whole build of the same document gives ([`World::build_ground`]),
//! its field and the ground before the soil layer ([`Ground::firm`]) alike, after any chain of
//! changes: moved ground in one tile and then in another, a terrain edit, a road. The ground
//! under the moved soil is what the next tool's tick rebuilds from, so a wrong one there shows
//! one change later, where the next change lands.

use crate::soil::{Footprint, SoilLayer};
use crate::{
    Component, EntityDraft, Ground, HeightField, Road, RoadFlatten, Terrain, TerrainEdit,
    TerrainLayer, TerrainSource, World,
};

fn layer(name: &str, color: [f64; 3]) -> TerrainLayer {
    TerrainLayer {
        name: name.to_owned(),
        color,
        roughness: 0.9,
        material: None,
        made_of: None,
    }
}

/// A flat world of 512 m at 2 m cells, four tiles, with three painted layers, and a heap of
/// sand already lying in the tile at (-150, -150), as a document opens with moved ground.
fn heaped(road: bool) -> World {
    let mut world = World::new("field", 1);
    world.terrain = Some(Terrain {
        size_m: 512.0,
        cell_m: 2.0,
        source: TerrainSource::Flat { height_m: 0.0 },
        layers: vec![
            layer("grass", [0.1, 0.3, 0.05]),
            layer("dirt", [0.3, 0.2, 0.1]),
            layer("sand", [0.8, 0.7, 0.5]),
        ]
        .into(),
        paint_rules: Vec::new().into(),
        edits: Vec::new().into(),
        material: None,
    });
    if road {
        // A road that levels the ground along x at z = -100, in the tile at x > 0, z < 0,
        // away from the heaps: the ground is the terrain's own field levelled under it.
        let mut r = Road::new(vec![[40.0, -100.0], [200.0, -100.0]]);
        r.width_m = 6.0;
        r.flatten = Some(RoadFlatten::new(4.0, None));
        world
            .add_entity(EntityDraft {
                name: "road".into(),
                components: vec![Component::Road(r)],
                ..EntityDraft::default()
            })
            .unwrap();
        // The terrain is flat: a slope gives the road something to level.
        world.terrain.as_mut().unwrap().edits = vec![TerrainEdit::Raise {
            center: [120.0, -80.0],
            radius_m: 60.0,
            strength_m: 3.0,
            falloff: 0.5,
        }]
        .into();
    }
    world.soil = Some(SoilLayer::default());
    world
        .soil_put(&disc(-150.0, -150.0, 6.0), 120.0, "sand")
        .unwrap();
    world.validate().unwrap();
    world
}

fn disc(x: f64, z: f64, radius_m: f64) -> Footprint {
    Footprint::Disc {
        center: [x, z],
        radius_m,
        falloff: 0.0,
    }
}

fn whole(world: &World) -> Ground {
    world.build_ground().unwrap().unwrap()
}

/// Where two fields part: how many samples differ in height and in weights, and the first.
fn parted(a: &HeightField, b: &HeightField) -> Option<String> {
    let (mut heights, mut weights, mut first) = (0usize, 0usize, None);
    for r in 0..a.rows() {
        for c in 0..a.cols() {
            let h = a.sample(c, r).map(f32::to_bits) != b.sample(c, r).map(f32::to_bits);
            let w = a.weight(c, r) != b.weight(c, r);
            heights += usize::from(h);
            weights += usize::from(w);
            if (h || w) && first.is_none() {
                first = Some(format!(
                    "({c}, {r}): {:?} {:?} against {:?} {:?}",
                    a.sample(c, r),
                    a.weight(c, r),
                    b.sample(c, r),
                    b.weight(c, r)
                ));
            }
        }
    }
    first.map(|f| format!("{heights} heights and {weights} weights differ, first at {f}"))
}

/// The ground `got` is the whole build's of `world`: its field and the ground under the soil.
fn assert_one_ground(got: &Ground, world: &World, step: &str) {
    let want = whole(world);
    if let Some(why) = parted(&got.field, &want.field) {
        panic!("{step}: the field is not the whole build's: {why}");
    }
    match (&got.firm, &want.firm) {
        (Some(a), Some(b)) => {
            if let Some(why) = parted(a, b) {
                panic!("{step}: the ground under the soil is not the whole build's: {why}");
            }
        }
        (None, None) => {}
        (a, b) => panic!(
            "{step}: the ground under the soil is {} where the whole build has {}",
            if a.is_some() { "kept" } else { "none" },
            if b.is_some() { "one" } else { "none" }
        ),
    }
    assert_eq!(got.natural.is_some(), want.natural.is_some(), "{step}");
}

/// A chain of changes, each rebuilt in place from the ground before it, as a session and a
/// running world rebuild it: every step is the whole build's.
fn chain(road: bool) {
    let w0 = heaped(road);
    let g0 = whole(&w0);
    // Moved ground in another tile: the heap's tile is not rebuilt.
    let mut w1 = w0.clone();
    w1.soil_put(&disc(150.0, 150.0, 4.0), 40.0, "sand").unwrap();
    let g1 = w1.rebuild_ground(&w0, &g0).unwrap().unwrap();
    assert!(
        g1.tiles.len() < g1.tiles_total,
        "a change in one tile rebuilds part of the ground: {:?}",
        g1.tiles
    );
    assert_one_ground(&g1, &w1, "a heap in another tile, rebuilt");
    // A tool's tick at the first heap, rebuilt in place from that ground.
    let mut w2 = w1.clone();
    w2.soil_put(&disc(-150.0, -150.0, 4.0), 30.0, "sand")
        .unwrap();
    let g2 = w2.reground_soil(w1.soil.as_ref(), &g1).unwrap().unwrap();
    assert_one_ground(&g2, &w2, "a tool's tick at the first heap, after it");
    // The same change through the document's rebuild.
    let g2r = w2.rebuild_ground(&w1, &g1).unwrap().unwrap();
    assert_one_ground(&g2r, &w2, "more on the first heap, rebuilt");
    // A paint edit of next to nothing at the second heap: the terrain changed.
    let mut w3 = w2.clone();
    w3.terrain.as_mut().unwrap().edits.push(TerrainEdit::Paint {
        layer: "dirt".into(),
        center: [150.0, 150.0],
        radius_m: 3.0,
        strength: 0.001,
        falloff: 0.5,
    });
    let g3 = w3.rebuild_ground(&w2, &g2).unwrap().unwrap();
    assert_one_ground(&g3, &w3, "a paint edit");
    // And a tool's tick at the first heap after that.
    let mut w4 = w3.clone();
    w4.soil_put(&disc(-148.0, -150.0, 2.0), 8.0, "sand")
        .unwrap();
    let g4 = w4.reground_soil(w3.soil.as_ref(), &g3).unwrap().unwrap();
    assert_one_ground(&g4, &w4, "a tool's tick after the paint edit");
    // The moved ground taken away at the second heap only: its tile back to the firm ground.
    let mut w5 = w4.clone();
    let mut kept = SoilLayer::default();
    for s in w4.soil.as_ref().unwrap().iter() {
        if s.at[0] < 128 {
            kept.put(s.clone());
        }
    }
    w5.soil = Some(kept);
    let g5 = w5.rebuild_ground(&w4, &g4).unwrap().unwrap();
    assert_one_ground(&g5, &w5, "the second heap gone");
}

#[test]
fn moved_ground_rebuilt_in_one_tile_keeps_the_ground_of_the_others_without_roads() {
    chain(false);
}

#[test]
fn moved_ground_rebuilt_in_one_tile_keeps_the_ground_of_the_others_under_a_levelling_road() {
    chain(true);
}
