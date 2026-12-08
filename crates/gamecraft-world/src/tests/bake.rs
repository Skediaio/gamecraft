use crate::sculpt::{PaintRule, TerrainEdit, TerrainLayer};
use crate::{Baked, Heightmap, Terrain, TerrainSource, WorldError};

fn layer(name: &str) -> TerrainLayer {
    TerrainLayer {
        made_of: None,
        name: name.into(),
        color: [0.2, 0.5, 0.1],
        roughness: 0.9,
        material: None,
    }
}

fn noise_terrain() -> Terrain {
    Terrain {
        size_m: 256.0,
        cell_m: 2.0,
        source: TerrainSource::Noise {
            seed: 5,
            relief_m: 80.0,
            feature_m: 90.0,
            octaves: 4,
            roughness: 0.6,
        },
        layers: vec![layer("grass"), layer("dirt")].into(),
        paint_rules: vec![PaintRule {
            layer: "dirt".into(),
            slope_min_deg: Some(25.0),
            ..PaintRule::default()
        }]
        .into(),
        edits: vec![
            TerrainEdit::Raise {
                center: [20.0, -30.0],
                radius_m: 15.0,
                strength_m: 6.0,
                falloff: 0.5,
            },
            TerrainEdit::Smooth {
                center: [20.0, -30.0],
                radius_m: 10.0,
                strength: 0.5,
                iterations: 2,
                falloff: 0.5,
            },
            TerrainEdit::Paint {
                layer: "dirt".into(),
                center: [0.0, 40.0],
                radius_m: 12.0,
                strength: 1.0,
                falloff: 0.5,
            },
        ]
        .into(),
        material: None,
    }
}

#[test]
fn a_bake_keeps_the_ground_to_the_bit_and_takes_the_height_edits() {
    let terrain = noise_terrain();
    let field = terrain.build().unwrap();
    let baked: Baked = terrain.bake(&field).unwrap();
    assert_eq!(baked.source_before, "noise");
    assert_eq!(baked.edits_baked, 2);
    assert_eq!(baked.edits_kept, 1);
    assert_eq!(
        baked.tiles_changed, 1,
        "no heightmap before: every tile is new"
    );
    assert_eq!((baked.samples_differing, baked.max_difference_m), (0, 0.0));
    // The ground after is the ground before, and the document after builds it again.
    assert_eq!(baked.field, field);
    assert_eq!(baked.terrain.build().unwrap(), field);
    let after = &baked.terrain;
    assert_eq!(after.size_m, 256.0);
    assert_eq!(after.cell_m, 2.0);
    assert_eq!(after.layers, terrain.layers);
    assert_eq!(after.paint_rules, terrain.paint_rules);
    assert!(matches!(
        after.edits.as_slice(),
        [TerrainEdit::Paint { .. }]
    ));
    let TerrainSource::Heightmap {
        cols,
        rows,
        content,
        tiles,
    } = &after.source
    else {
        panic!("the source is a heightmap");
    };
    assert_eq!(
        ((*cols, *rows), tiles.cols(), tiles.rows()),
        ((129, 129), 129, 129)
    );
    assert_eq!(*content, Heightmap::content_text(tiles.content_hash()));
    assert_eq!(content.len(), 16);
    assert!(!after.needs_samples());
    assert!(after.validate().is_ok());
    // The terrain before is untouched.
    assert_eq!(terrain.edits.len(), 3);
    assert_eq!(terrain.source.kind(), "noise");
    // A bake of the baked terrain changes nothing.
    let again = after.bake(&field).unwrap();
    assert_eq!(again.edits_baked, 0);
    assert_eq!(again.tiles_changed, 0);
    assert_eq!(again.terrain, *after);
}

#[test]
fn a_bake_of_a_heightmap_changes_the_touched_tiles_only() {
    let n = 257u32;
    let map = Heightmap::from_samples(n, n, |c, r| ((c * 7 + r * 13) % 1000) as f64 / 8.0 - 40.0)
        .unwrap();
    let content = Heightmap::content_text(map.content_hash());
    let terrain = Terrain {
        size_m: 512.0,
        cell_m: 2.0,
        source: TerrainSource::Heightmap {
            cols: n,
            rows: n,
            content,
            tiles: map.clone(),
        },
        edits: vec![TerrainEdit::Raise {
            center: [128.0, 128.0],
            radius_m: 12.0,
            strength_m: 3.0,
            falloff: 0.5,
        }]
        .into(),
        ..Terrain::default()
    };
    assert_eq!(map.tiles().len(), 4);
    let field = terrain.build().unwrap();
    let baked = terrain.bake(&field).unwrap();
    assert_eq!(baked.source_before, "heightmap");
    assert_eq!(baked.tiles_changed, 1, "the stroke lies in tile (1, 1)");
    assert_eq!((baked.samples_differing, baked.max_difference_m), (0, 0.0));
    let TerrainSource::Heightmap { tiles, .. } = &baked.terrain.source else {
        panic!("the source is a heightmap");
    };
    for (&place, before) in map.tiles() {
        let after = tiles.tiles().get(&place).unwrap();
        let same = before.len() == after.len()
            && before
                .iter()
                .zip(after.iter())
                .all(|(a, b)| a.to_bits() == b.to_bits());
        assert_eq!(same, place != (1, 1), "{place:?}");
    }
}

#[test]
fn a_bake_refuses_what_it_cannot_hold() {
    // No samples: no ground to bake.
    let bare = Terrain {
        size_m: 512.0,
        cell_m: 2.0,
        source: TerrainSource::Heightmap {
            cols: 257,
            rows: 257,
            content: "0123456789abcdef".into(),
            tiles: Heightmap::new(),
        },
        ..Terrain::default()
    };
    let e = bare.bake(&Terrain::default().build().unwrap()).unwrap_err();
    assert!(
        matches!(e, WorldError::Invalid { ref field, .. } if field == "terrain.source"),
        "{e}"
    );
    // A field of another grid.
    let terrain = noise_terrain();
    let other = Terrain::new(128.0, 2.0, TerrainSource::Flat { height_m: 0.0 });
    let e = terrain.bake(&other.build().unwrap()).unwrap_err();
    let text = e.to_string();
    assert!(
        text.starts_with("terrain is a height field of 65 x 65"),
        "{text}"
    );
    assert!(
        text.contains("the ground of this terrain, 129 x 129 samples 2 m apart"),
        "{text}"
    );
    // Ground beyond what a heightmap holds: edits that stack height.
    let mut high = Terrain::new(
        64.0,
        2.0,
        TerrainSource::Flat {
            height_m: 999_000.0,
        },
    );
    for _ in 0..2 {
        high.edits.push(TerrainEdit::Raise {
            center: [0.0, 0.0],
            radius_m: 20.0,
            strength_m: 1000.0,
            falloff: 0.0,
        });
    }
    let field = high.build().unwrap();
    assert!(f64::from(field.height_range().1) > 1_000_000.0);
    let e = high.bake(&field).unwrap_err();
    let text = e.to_string();
    assert!(
        text.starts_with(
            "terrain.edits is ground from 999000 to 1001000 m; a bake makes a heightmap of the ground"
        ),
        "{text}"
    );
    assert!(text.contains("terrain.remove_edit"), "{text}");
    // At the limit itself, the bake holds.
    high.edits.pop();
    let field = high.build().unwrap();
    assert_eq!(f64::from(field.height_range().1), 1_000_000.0);
    assert_eq!(high.bake(&field).unwrap().edits_baked, 1);
}
