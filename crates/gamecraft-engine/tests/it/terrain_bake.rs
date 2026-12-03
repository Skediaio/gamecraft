//! `terrain.bake`: the terrain's height edits become its heightmap, and the ground stays the
//! same at every sample, to the bit.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{refuse, undo_depth};
use gamecraft_engine::Session;
use gamecraft_world::{HeightField, Heightmap, TerrainEdit, TerrainSource, World};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// Samples a side of the test's heightmap: 257 over 512 m, 2 m apart, so every sample is a
/// node of the height field (cells of 2 m), in four tiles of 128 cells.
const N: u32 = 257;

/// The source's sample `(c, r)`, metres: exact in binary.
fn source(c: u32, r: u32) -> f64 {
    ((c * 7 + r * 13) % 1000) as f64 / 8.0 - 40.0
}

fn map() -> Heightmap {
    Heightmap::from_samples(N, N, source).unwrap()
}

/// World `x` (or `z`) of sample `i`.
fn at(i: u32) -> f64 {
    -256.0 + f64::from(i) * 2.0
}

fn empty() -> Session {
    Session::new(World::new("Empty", 7))
}

/// The ground height at a point of the current world.
fn ground(s: &mut Session, x: f64, z: f64) -> f64 {
    s.run("query.ground_height", &json!({"x": x, "z": z}))
        .unwrap()["height_m"]
        .as_f64()
        .unwrap()
}

/// A session whose terrain is the heightmap with its samples.
fn with_heightmap(s: &mut Session) {
    let map = map();
    s.run(
        "terrain.set",
        &json!({
            "kind": "heightmap",
            "cols": N,
            "rows": N,
            "content": Heightmap::content_text(map.content_hash()),
            "size_m": 512,
            "cell_m": 2,
        }),
    )
    .unwrap();
    s.set_heightmap(map).unwrap();
}

/// Painted layers, a rule, two height edits (a crater in tile (0, 0), a flattening in tile
/// (1, 1)) and a paint edit over tile (0, 1).
fn sculpted() -> Session {
    let mut s = empty();
    with_heightmap(&mut s);
    s.run(
        "terrain.layers",
        &json!({"layers": [
            {"name": "grass", "color": [0.1, 0.4, 0.1]},
            {"name": "rock", "color": [0.3, 0.3, 0.3]},
            {"name": "dirt", "color": [0.3, 0.2, 0.1]}
        ]}),
    )
    .unwrap();
    s.run(
        "terrain.paint_rule",
        &json!({"layer": "rock", "slope_min_deg": 20}),
    )
    .unwrap();
    s.run(
        "terrain.sculpt",
        &json!({"op": "raise", "center": [-128, -128], "radius_m": 10, "strength_m": 5}),
    )
    .unwrap();
    s.run(
        "terrain.sculpt",
        &json!({"op": "flatten", "center": [128, 128], "radius_m": 12, "height_m": 3.25}),
    )
    .unwrap();
    s.run(
        "terrain.paint",
        &json!({"layer": "dirt", "center": [-100, 100], "radius_m": 15}),
    )
    .unwrap();
    s
}

/// Every sample tile of `map` as the bytes of its file hold them, by place.
fn tiles(map: &Heightmap) -> BTreeMap<(i32, i32), Vec<u8>> {
    map.tiles()
        .iter()
        .map(|(&place, samples)| {
            (
                place,
                samples
                    .iter()
                    .flat_map(|h| h.to_le_bytes())
                    .collect::<Vec<u8>>(),
            )
        })
        .collect()
}

/// The tiles whose bytes differ between two heightmaps of one shape.
fn changed_tiles(before: &Heightmap, after: &Heightmap) -> Vec<(i32, i32)> {
    let (a, b) = (tiles(before), tiles(after));
    b.keys()
        .filter(|k| a.get(*k) != b.get(*k))
        .copied()
        .collect()
}

fn bits(field: &HeightField) -> Vec<u32> {
    field.heights().iter().map(|h| h.to_bits()).collect()
}

fn weight_bits(field: &HeightField) -> Vec<[u8; 8]> {
    field.weights().to_vec()
}

fn heightmap_of(world: &World) -> &Heightmap {
    match &world.terrain.as_ref().unwrap().source {
        TerrainSource::Heightmap { tiles, .. } => tiles,
        other => panic!("not a heightmap: {other:?}"),
    }
}

fn content_of(world: &World) -> String {
    Heightmap::content_text(heightmap_of(world).content_hash())
}

/// Points whose ground is compared before and after a bake: nodes, cell centres and points
/// off the grid.
fn probes() -> Vec<[f64; 2]> {
    let mut points = Vec::new();
    for i in [0u32, 1, 64, 100, 127, 128, 129, 190, 200, 255, 256] {
        for j in [0u32, 1, 130, 193, 256] {
            points.push([at(i), at(j)]);
            if i < 256 && j < 256 {
                // Inside the cell, off the grid.
                points.push([at(i) + 0.75, at(j) + 1.25]);
            }
        }
    }
    points.extend([
        [-128.0, -128.0],
        [128.0, 128.0],
        [-123.5, 130.0],
        [0.0, 0.0],
    ]);
    points
}

#[test]
fn bad_parameters_name_the_parameter() {
    let mut s = empty();
    refuse(&mut s, "terrain.bake", json!({"undo": false}), &["undo"]);
}

#[test]
fn without_terrain_or_without_samples_it_refuses() {
    let mut s = empty();
    refuse(
        &mut s,
        "terrain.bake",
        json!({}),
        &["terrain.bake: ", "no terrain", "terrain.set"],
    );
    // A heightmap the host has not handed the samples of: there is no ground to bake.
    let map = map();
    s.run(
        "terrain.set",
        &json!({
            "kind": "heightmap",
            "cols": N,
            "rows": N,
            "content": Heightmap::content_text(map.content_hash()),
            "size_m": 512,
            "cell_m": 2,
        }),
    )
    .unwrap();
    refuse(
        &mut s,
        "terrain.bake",
        Value::Null,
        &["terrain.bake: ", "samples", "terrain.import"],
    );
}

#[test]
fn a_bake_keeps_every_sample_to_the_bit_and_rewrites_the_touched_tiles_only() {
    let mut s = sculpted();
    let before_field = s.current_heights().unwrap().clone();
    let before_text = s.document().to_json().unwrap();
    let before_layers = s.document().terrain.as_ref().unwrap().layers.clone();
    let before_rules = s.document().terrain.as_ref().unwrap().paint_rules.clone();
    let old_content = content_of(s.document());
    let old_map = heightmap_of(s.document()).clone();
    assert_eq!(old_map.tiles().len(), 4);
    let ground_before: Vec<f64> = probes()
        .iter()
        .map(|&[x, z]| ground(&mut s, x, z))
        .collect();
    assert!(
        ground_before[probes().len() - 4] > source(64, 64),
        "the crater is there"
    );
    let depth = undo_depth(&s);
    let revision = s.revision();

    let r = s.run("terrain.bake", &json!({})).unwrap();
    assert_eq!(r["source_before"], "heightmap", "{r}");
    assert_eq!(
        (r["cols"].as_u64(), r["rows"].as_u64()),
        (Some(257), Some(257)),
        "{r}"
    );
    assert_eq!(r["cell_m"], 2.0, "{r}");
    assert_eq!(r["edits_baked"], 2, "{r}");
    assert_eq!(r["edits_kept"], 1, "{r}");
    assert_eq!(r["edits"], 1, "{r}");
    assert_eq!(r["tiles"], 4, "{r}");
    assert_eq!(r["tiles_changed"], 2, "{r}");
    assert_eq!(r["samples"], 66_049, "{r}");
    assert_eq!(r["samples_differing"], 0, "{r}");
    assert_eq!(r["max_difference_m"], 0.0, "{r}");
    assert_eq!(r["undo"], "step", "{r}");
    assert_eq!(
        r["min_height_m"],
        f64::from(before_field.height_range().0),
        "{r}"
    );
    assert_eq!(
        r["max_height_m"],
        f64::from(before_field.height_range().1),
        "{r}"
    );
    let content = r["content"].as_str().expect("the content hash");
    assert_eq!(content.len(), 16, "{content}");
    assert_ne!(content, old_content);

    // The source is a heightmap that holds its own samples; the height edits are gone.
    let terrain = s.document().terrain.as_ref().unwrap();
    assert_eq!(content_of(s.document()), content);
    assert!(!terrain.needs_samples());
    assert_eq!(terrain.edits.len(), 1, "{:?}", terrain.edits);
    assert!(terrain.edits[0].is_paint());
    assert_eq!(terrain.layers, before_layers);
    assert_eq!(terrain.paint_rules, before_rules);
    assert_eq!(terrain.size_m, 512.0);
    assert_eq!(terrain.cell_m, 2.0);
    let new_map = heightmap_of(s.document()).clone();
    assert_eq!(new_map.tiles().len(), 4);
    assert_eq!(
        changed_tiles(&old_map, &new_map),
        [(0, 0), (1, 1)],
        "the crater's tile and the flattening's, and no other"
    );

    // Every sample of the ground and every weight is the same, to the bit.
    let after_field = s.current_heights().unwrap();
    assert_eq!(bits(after_field), bits(&before_field));
    assert_eq!(weight_bits(after_field), weight_bits(&before_field));
    for (i, &[x, z]) in probes().iter().enumerate() {
        assert_eq!(ground(&mut s, x, z), ground_before[i], "({x}, {z})");
    }
    // What the session shows is what the document builds.
    let built = s.document().terrain.as_ref().unwrap().build().unwrap();
    assert_eq!(bits(&built), bits(&before_field));
    assert_eq!(weight_bits(&built), weight_bits(&before_field));

    // The text names the new content and holds no height edit.
    let text = s.document().to_json().unwrap();
    assert!(text.contains(content), "{text}");
    assert!(text.contains(r#""kind": "heightmap""#), "{text}");
    assert!(
        !text.contains("raise") && !text.contains("flatten"),
        "{text}"
    );
    assert!(text.contains("paint"), "the paint edit stays: {text}");
    assert_eq!(s.revision(), revision + 1);
    assert_eq!(undo_depth(&s), depth + 1, "one step in the history");

    // Save and reload: the text names the samples; handed over, they build the same ground.
    let mut back = World::from_json(&text).unwrap();
    assert!(back.terrain.as_ref().unwrap().needs_samples());
    assert!(back.terrain.as_ref().unwrap().build().is_err());
    back.set_heightmap(new_map.clone()).unwrap();
    let reloaded = back.terrain.as_ref().unwrap().build().unwrap();
    assert_eq!(bits(&reloaded), bits(&before_field));
    assert_eq!(weight_bits(&reloaded), weight_bits(&before_field));

    // One undo step takes the bake off: the old source, its samples and its edits are back.
    s.undo().unwrap();
    assert_eq!(s.document().to_json().unwrap(), before_text);
    assert_eq!(content_of(s.document()), old_content);
    assert_eq!(s.document().terrain.as_ref().unwrap().edits.len(), 3);
    assert!(!s.document().terrain.as_ref().unwrap().needs_samples());
    assert_eq!(bits(s.current_heights().unwrap()), bits(&before_field));
    for (i, &[x, z]) in probes().iter().enumerate() {
        assert_eq!(ground(&mut s, x, z), ground_before[i], "({x}, {z})");
    }
    // And again.
    s.redo().unwrap();
    assert_eq!(content_of(s.document()), content);
    assert_eq!(bits(s.current_heights().unwrap()), bits(&before_field));
    assert_eq!(s.document().terrain.as_ref().unwrap().edits.len(), 1);
}

#[test]
fn a_stroke_over_a_tile_border_changes_both_tiles() {
    let mut s = empty();
    with_heightmap(&mut s);
    let old_map = heightmap_of(s.document()).clone();
    // Centred on the sample the four tiles share.
    s.run(
        "terrain.sculpt",
        &json!({"op": "lower", "center": [0, 0], "radius_m": 8, "strength_m": 4}),
    )
    .unwrap();
    let before = bits(s.current_heights().unwrap());
    let r = s.run("terrain.bake", &json!({})).unwrap();
    assert_eq!(r["tiles_changed"], 4, "{r}");
    assert_eq!(r["samples_differing"], 0, "{r}");
    assert_eq!(bits(s.current_heights().unwrap()), before);
    assert_eq!(
        changed_tiles(&old_map, heightmap_of(s.document())),
        [(0, 0), (0, 1), (1, 0), (1, 1)]
    );
}

#[test]
fn every_height_op_is_baked_and_the_paint_stays() {
    let mut s = empty();
    with_heightmap(&mut s);
    s.run(
        "terrain.layers",
        &json!({"layers": [{"name": "grass", "color": [0.1, 0.4, 0.1]}, {"name": "dirt", "color": [0.3, 0.2, 0.1]}]}),
    )
    .unwrap();
    for edit in [
        json!({"op": "raise", "center": [-200, -200], "radius_m": 12, "strength_m": 5}),
        json!({"op": "paint", "layer": "dirt", "center": [-200, -180], "radius_m": 10}),
        json!({"op": "lower", "center": [200, -200], "radius_m": 12, "strength_m": 3.5, "falloff": 0.2}),
        json!({"op": "flatten", "center": [-200, 200], "radius_m": 14, "height_m": -10, "strength": 0.6}),
        json!({"op": "smooth", "center": [180, 200], "radius_m": 16, "strength": 0.7, "iterations": 3}),
        json!({"op": "ramp", "from": [-60, 60], "to": [60, 60], "width_m": 6, "from_height_m": -20, "to_height_m": -5, "strength": 0.9}),
        json!({"op": "noise", "center": [60, -60], "radius_m": 20, "strength_m": 2, "feature_m": 5, "seed": 4}),
    ] {
        let paint = edit["op"] == "paint";
        let command = if paint {
            "terrain.paint"
        } else {
            "terrain.sculpt"
        };
        if paint {
            let mut fields = edit.as_object().unwrap().clone();
            fields.remove("op");
            s.run(command, &Value::Object(fields)).unwrap();
        } else {
            s.run(command, &edit).unwrap();
        }
    }
    assert_eq!(s.document().terrain.as_ref().unwrap().edits.len(), 7);
    let before = s.current_heights().unwrap().clone();
    let depth = undo_depth(&s);
    let ground_before: Vec<f64> = probes()
        .iter()
        .map(|&[x, z]| ground(&mut s, x, z))
        .collect();

    let r = s.run("terrain.bake", &json!({})).unwrap();
    assert_eq!(r["edits_baked"], 6, "{r}");
    assert_eq!(r["edits_kept"], 1, "{r}");
    assert_eq!(r["samples_differing"], 0, "{r}");
    assert_eq!(r["tiles_changed"], 4, "{r}");
    let edits = &s.document().terrain.as_ref().unwrap().edits;
    assert!(
        matches!(edits.as_slice(), [TerrainEdit::Paint { .. }]),
        "{edits:?}"
    );
    let after = s.current_heights().unwrap();
    assert_eq!(bits(after), bits(&before));
    assert_eq!(weight_bits(after), weight_bits(&before));
    for (i, &[x, z]) in probes().iter().enumerate() {
        assert_eq!(ground(&mut s, x, z), ground_before[i], "({x}, {z})");
    }
    // A second bake has nothing to take up and changes nothing but the source's name.
    let content = content_of(s.document());
    let r = s.run("terrain.bake", &json!({})).unwrap();
    assert_eq!(r["edits_baked"], 0, "{r}");
    assert_eq!(r["tiles_changed"], 0, "{r}");
    assert_eq!(content_of(s.document()), content);
    assert_eq!(bits(s.current_heights().unwrap()), bits(&before));
    // Nothing changed, so there is nothing to undo.
    assert_eq!(r["undo"], "none", "{r}");
    assert_eq!(
        undo_depth(&s),
        depth + 1,
        "no step for a bake that changes nothing"
    );
}

#[test]
fn a_procedural_terrain_gets_a_heightmap_of_its_own_resolution() {
    let sources = [
        json!({"kind": "flat", "height_m": 12.5}),
        json!({"kind": "noise", "seed": 3, "relief_m": 60, "feature_m": 120}),
        json!({"kind": "grid", "cols": 3, "rows": 3, "heights": [0, 40, 5, 30, 10, 25, 8, 50, 20]}),
    ];
    for source in sources {
        let kind = source["kind"].as_str().unwrap().to_string();
        let mut s = empty();
        s.run("terrain.set", &source).unwrap();
        s.run(
            "terrain.sculpt",
            &json!({"op": "raise", "center": [30, -40], "radius_m": 20, "strength_m": 7}),
        )
        .unwrap();
        let before = s.current_heights().unwrap().clone();
        let before_text = s.document().to_json().unwrap();
        let r = s.run("terrain.bake", &json!({})).unwrap();
        assert_eq!(r["source_before"], kind, "{r}");
        // The default terrain: 256 m at 2 m, 129 x 129 nodes.
        assert_eq!(
            (r["cols"].as_u64(), r["rows"].as_u64()),
            (Some(129), Some(129)),
            "{r}"
        );
        assert_eq!(r["tiles"], 1, "{r}");
        assert_eq!(r["tiles_changed"], 1, "{r}");
        assert_eq!(r["samples_differing"], 0, "{r}");
        assert_eq!(r["edits_baked"], 1, "{r}");
        let terrain = s.document().terrain.as_ref().unwrap();
        assert_eq!(terrain.source.kind(), "heightmap");
        assert!(terrain.edits.is_empty());
        assert_eq!(bits(s.current_heights().unwrap()), bits(&before));
        assert_eq!(bits(&terrain.build().unwrap()), bits(&before));
        // Undo gives the recipe back, its source included.
        s.undo().unwrap();
        assert_eq!(s.document().to_json().unwrap(), before_text);
        assert_eq!(s.document().terrain.as_ref().unwrap().source.kind(), kind);
        assert_eq!(bits(s.current_heights().unwrap()), bits(&before));
    }
}

#[test]
fn a_heightmap_coarser_than_the_field_is_baked_at_the_field_s_resolution() {
    let mut s = empty();
    // 129 samples 8 m apart over 1024 m; the field's cells are 2 m, 513 x 513 nodes.
    let map = Heightmap::from_samples(129, 129, |c, r| ((c * 11 + r * 3) % 97) as f64 / 4.0 - 12.0)
        .unwrap();
    s.run(
        "terrain.set",
        &json!({
            "kind": "heightmap",
            "cols": 129,
            "rows": 129,
            "content": Heightmap::content_text(map.content_hash()),
            "size_m": 1024,
            "cell_m": 2,
        }),
    )
    .unwrap();
    s.set_heightmap(map).unwrap();
    s.run(
        "terrain.sculpt",
        &json!({"op": "raise", "center": [100, -300], "radius_m": 30, "strength_m": 9}),
    )
    .unwrap();
    assert_eq!(s.current_heights().unwrap().heights().len(), 513 * 513);
    let before = bits(s.current_heights().unwrap());
    let r = s.run("terrain.bake", &json!({})).unwrap();
    assert_eq!(r["source_before"], "heightmap", "{r}");
    assert_eq!(
        (r["cols"].as_u64(), r["rows"].as_u64()),
        (Some(513), Some(513)),
        "{r}"
    );
    assert_eq!(r["tiles"], 16, "{r}");
    assert_eq!(
        r["tiles_changed"], 16,
        "a new shape: every tile is new: {r}"
    );
    assert_eq!(r["samples_differing"], 0, "{r}");
    assert_eq!(bits(s.current_heights().unwrap()), before);
    assert_eq!(s.document().terrain.as_ref().unwrap().edits.len(), 0);
}

#[test]
fn a_cell_that_is_not_a_binary_fraction_is_reported_honestly() {
    let mut s = empty();
    // 100 m at 0.25 m: a node's position is a few ulps off its sample, and a sample of 0 m
    // next to one of 1000 m comes out a hair above 0. The answer measures it.
    let n = 401u32;
    let alternating = |c: u32, _r: u32| if c.is_multiple_of(2) { 0.0 } else { 1000.0 };
    let map = Heightmap::from_samples(n, n, alternating).unwrap();
    s.run(
        "terrain.set",
        &json!({
            "kind": "heightmap",
            "cols": n,
            "rows": n,
            "content": Heightmap::content_text(map.content_hash()),
            "size_m": 100,
            "cell_m": 0.25,
        }),
    )
    .unwrap();
    s.set_heightmap(map).unwrap();
    s.run(
        "terrain.sculpt",
        &json!({"op": "raise", "center": [0, 0], "radius_m": 3, "strength_m": 7}),
    )
    .unwrap();
    let before = s.current_heights().unwrap().clone();
    let r = s.run("terrain.bake", &json!({})).unwrap();
    assert_eq!(r["edits_baked"], 1, "{r}");
    let after = s.current_heights().unwrap();
    let differing = before
        .heights()
        .iter()
        .zip(after.heights())
        .filter(|(a, b)| a != b)
        .count();
    let max = before
        .heights()
        .iter()
        .zip(after.heights())
        .map(|(a, b)| (f64::from(*a) - f64::from(*b)).abs())
        .fold(0.0, f64::max);
    assert!(differing > 0, "this terrain does exercise the caveat");
    assert_eq!(
        r["samples_differing"].as_u64(),
        Some(differing as u64),
        "{r}"
    );
    assert_eq!(r["max_difference_m"].as_f64(), Some(max), "{r}");
    // Far below a micrometre, whatever the drops.
    assert!(max <= 1e-8, "{max}");
}

#[test]
fn a_running_world_is_baked_and_says_it_cannot_be_undone() {
    let mut s = sculpted();
    s.run("sim.start", &Value::Null).unwrap();
    s.run(
        "terrain.sculpt",
        &json!({"op": "raise", "center": [128, -128], "radius_m": 10, "strength_m": 3}),
    )
    .unwrap();
    let document = s.document().to_json().unwrap();
    let before = bits(s.current_heights().unwrap());
    let weights = weight_bits(s.current_heights().unwrap());
    let old_content = content_of(s.current_world());
    let ground_before = ground(&mut s, 128.0, -128.0);

    let r = s.run("terrain.bake", &json!({})).unwrap();
    assert_eq!(r["undo"], "none", "{r}");
    assert_eq!(r["edits_baked"], 3, "{r}");
    assert_eq!(r["samples_differing"], 0, "{r}");
    // The running world is baked; the document is not.
    assert_ne!(content_of(s.current_world()), old_content);
    assert_eq!(s.current_world().terrain.as_ref().unwrap().edits.len(), 1);
    assert_eq!(s.document().to_json().unwrap(), document);
    assert_eq!(content_of(s.document()), old_content);
    assert_eq!(bits(s.current_heights().unwrap()), before);
    assert_eq!(weight_bits(s.current_heights().unwrap()), weights);
    assert_eq!(ground(&mut s, 128.0, -128.0), ground_before);
    let tick = s.live().unwrap().tick();
    s.run("sim.step", &json!({"ticks": 5})).unwrap();
    assert_eq!(s.live().unwrap().tick(), tick + 5);
    assert_eq!(ground(&mut s, 128.0, -128.0), ground_before);
    // Keeping the running world makes the bake part of the document, as one step.
    s.run("sim.stop", &json!({"keep": true})).unwrap();
    assert_eq!(s.document().terrain.as_ref().unwrap().edits.len(), 1);
    assert_eq!(bits(s.current_heights().unwrap()), before);
    s.undo().unwrap();
    assert_eq!(content_of(s.document()), old_content);
    assert_eq!(s.document().terrain.as_ref().unwrap().edits.len(), 3);
}
