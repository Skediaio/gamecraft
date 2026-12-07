//! The convex hulls of a model's collision meshes (`ModelSummary::collider.hulls`: one per
//! mesh the `mesh` collider has a box of, from the vertices where its node places them), and
//! the collider a model's file declares for a model that says `auto`
//! (`asset.extras.gamecraft.collider`, `ModelSummary::default_collider`). The models are
//! built in the test: a ramp with six corners, and a plane that has no hull.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]

use gamecraft_project::inspect;
use gamecraft_project::model::ColliderSource;
use gamecraft_world::ModelCollider;
use serde_json::{Value, json};

/// The corners of the ramp: a square 2 m by 2 m on the ground and an edge 1 m up along z = 0.
const RAMP: [[f32; 3]; 6] = [
    [0.0, 0.0, 0.0],
    [2.0, 0.0, 0.0],
    [2.0, 0.0, 2.0],
    [0.0, 0.0, 2.0],
    [0.0, 1.0, 0.0],
    [2.0, 1.0, 0.0],
];

/// The ramp as triangles, each wound to face out of it.
fn ramp_triangles() -> Vec<[f32; 3]> {
    let [b0, b1, b2, b3, t0, t1] = RAMP;
    vec![
        b0, b1, b2, b0, b2, b3, b0, t0, t1, b0, t1, b1, t0, b3, b2, t0, b2, t1, b0, b3, t0, b1, t1,
        b2,
    ]
}

/// A square 2 m by 2 m in the ground plane: four corners, two triangles. Flat: no hull.
fn plane() -> Vec<[f32; 3]> {
    vec![
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [2.0, 0.0, 2.0],
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 2.0],
        [0.0, 0.0, 2.0],
    ]
}

/// A GLB with one mesh of `positions` shown by one node: the node's name, where it stands,
/// its turn about y in degrees and its scale, with `node_extras` on the node and
/// `asset_extras` on the asset.
#[allow(clippy::too_many_arguments)]
fn glb(
    positions: &[[f32; 3]],
    name: &str,
    translation: [f64; 3],
    yaw_deg: f64,
    scale: [f64; 3],
    node_extras: Value,
    asset_extras: Value,
) -> Vec<u8> {
    let mut bin = Vec::new();
    let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
    for p in positions {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
            bin.extend_from_slice(&p[k].to_le_bytes());
        }
    }
    let half = yaw_deg * std::f64::consts::PI / 360.0;
    let (sin, cos) = gamecraft_math::Portable::psin_cos(half);
    let doc = json!({
        "asset": {"version": "2.0", "extras": asset_extras},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{
            "name": name,
            "mesh": 0,
            "extras": node_extras,
            "translation": translation,
            "rotation": [0.0, sin, 0.0, cos],
            "scale": scale,
        }],
        "meshes": [{"name": "RampMesh", "primitives": [{"attributes": {"POSITION": 0}}]}],
        "buffers": [{"byteLength": bin.len()}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": bin.len()}],
        "accessors": [{
            "bufferView": 0,
            "componentType": 5126,
            "count": positions.len(),
            "type": "VEC3",
            "min": lo,
            "max": hi,
        }],
    });
    // glTF has no null: a file without extras leaves the keys out.
    let mut doc = doc;
    for (owner, extras) in [("asset", &asset_extras), ("nodes", &node_extras)] {
        if extras.is_null() {
            let owner = if owner == "nodes" {
                doc["nodes"][0].as_object_mut().unwrap()
            } else {
                doc["asset"].as_object_mut().unwrap()
            };
            owner.remove("extras");
        }
    }
    gamecraft_project::textures::pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

fn read(bytes: &[u8]) -> gamecraft_project::ModelSummary {
    inspect(bytes, &|_: &str| None).unwrap()
}

#[test]
fn the_hull_of_a_mesh_is_its_corners_and_triangles() {
    let s = read(&glb(
        &ramp_triangles(),
        "Ramp",
        [0.0; 3],
        0.0,
        [1.0; 3],
        Value::Null,
        Value::Null,
    ));
    assert_eq!(s.collider.source, ColliderSource::Meshes);
    assert_eq!(s.collider.parts.len(), 1);
    assert_eq!(s.collider.hulls.len(), 1, "{:?}", s.collider.hull_notes);
    assert!(
        s.collider.hull_notes.is_empty(),
        "{:?}",
        s.collider.hull_notes
    );
    let hull = &s.collider.hulls[0];
    assert_eq!(hull.name, "Ramp");
    assert_eq!(hull.material, None);
    assert!(hull.hull.is_valid());
    assert_eq!(hull.hull.points().len(), 6);
    // A triangular prism: two triangles, three quads each cut in two.
    assert_eq!(hull.hull.faces().len(), 8, "{:?}", hull.hull.faces());
    // Half the box around it: 2 x 2 x 1.
    assert!(
        (hull.hull.volume_m3() - 2.0).abs() < 1e-6,
        "{}",
        hull.hull.volume_m3()
    );
    let b = hull.hull.bounds().unwrap();
    assert_eq!(b.min, [0.0, 0.0, 0.0]);
    assert_eq!(b.max, [2.0, 1.0, 2.0]);
    // Every corner of the ramp is a corner of the hull, and nothing else is.
    for p in RAMP {
        assert!(
            hull.hull
                .points()
                .iter()
                .any(|q| (q[0] - p[0] as f64).abs() < 1e-6
                    && (q[1] - p[1] as f64).abs() < 1e-6
                    && (q[2] - p[2] as f64).abs() < 1e-6),
            "{p:?} is not a corner: {:?}",
            hull.hull.points()
        );
    }
    assert_eq!(s.default_collider, None);
    assert!(s.warnings().is_empty(), "{:?}", s.warnings());
}

#[test]
fn the_hull_is_where_the_node_places_it() {
    // Turned 90 degrees, scaled by 2, moved to (10, 5, -3): the corners of the hull are
    // there, to a micrometre (the file's vertices are f32).
    let s = read(&glb(
        &ramp_triangles(),
        "Ramp_LOD0",
        [10.0, 5.0, -3.0],
        90.0,
        [2.0; 3],
        Value::Null,
        Value::Null,
    ));
    assert_eq!(s.collider.hulls.len(), 1, "{:?}", s.collider.hull_notes);
    let hull = &s.collider.hulls[0];
    // The node's name without its level: what a collider's `from` names.
    assert_eq!(hull.name, "Ramp");
    let b = hull.hull.bounds().unwrap();
    let close = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5);
    // Turned a quarter turn round y, the ramp's x (0 to 4) runs along -z and its z (0 to
    // 4) along +x.
    assert!(
        close(b.min, [10.0, 5.0, -3.0 - 4.0]) && close(b.max, [10.0 + 4.0, 5.0 + 2.0, -3.0]),
        "{b:?}"
    );
    assert!(
        (hull.hull.volume_m3() - 16.0).abs() < 1e-4,
        "{}",
        hull.hull.volume_m3()
    );
    // The bounds of the model are the same box.
    assert!(close(s.bounds.min, b.min) && close(s.bounds.max, b.max));
}

#[test]
fn what_a_node_says_it_is_made_of_its_hull_is_made_of() {
    let s = read(&glb(
        &ramp_triangles(),
        "Ramp",
        [0.0; 3],
        0.0,
        [1.0; 3],
        json!({"gamecraft": {"material": "wood"}}),
        Value::Null,
    ));
    assert_eq!(s.collider.hulls.len(), 1, "{:?}", s.collider.hull_notes);
    // As the part's: what a projectile meets it as.
    assert_eq!(s.collider.materials, vec![Some("wood".to_string())]);
    assert_eq!(s.collider.hulls[0].material, Some("wood".to_string()));
    // A node that names none: nothing, and no sentence.
    let s = read(&glb(
        &ramp_triangles(),
        "Ramp",
        [0.0; 3],
        0.0,
        [1.0; 3],
        Value::Null,
        Value::Null,
    ));
    assert_eq!(s.collider.hulls[0].material, None);
    assert!(s.warnings().is_empty(), "{:?}", s.warnings());
}

#[test]
fn a_flat_mesh_has_no_hull_and_says_so() {
    let s = read(&glb(
        &plane(),
        "Floor",
        [0.0; 3],
        0.0,
        [1.0; 3],
        Value::Null,
        Value::Null,
    ));
    assert!(s.collider.hulls.is_empty(), "{:?}", s.collider.hulls);
    assert_eq!(
        s.collider.hull_notes.len(),
        1,
        "{:?}",
        s.collider.hull_notes
    );
    let note = &s.collider.hull_notes[0];
    assert!(
        note.contains("`Floor`") && note.contains("no convex hull"),
        "{note}"
    );
    // Its box is a part all the same.
    assert_eq!(s.collider.parts.len(), 1);
    // The note is where the `convex` collider looks (`asset.list` says it), not among the
    // file's warnings: a flat mesh is nothing wrong with the file.
    assert!(s.warnings().iter().all(|w| w != note), "{:?}", s.warnings());
}

#[test]
fn a_file_declares_the_collider_of_its_models() {
    let with = |collider: Value| {
        read(&glb(
            &ramp_triangles(),
            "Ramp",
            [0.0; 3],
            0.0,
            [1.0; 3],
            Value::Null,
            json!({"gamecraft": {"collider": collider}}),
        ))
    };
    assert_eq!(
        with(json!("convex")).default_collider,
        Some(ModelCollider::Convex { from: None })
    );
    assert_eq!(
        with(json!({"shape": "convex", "from": "Ramp"})).default_collider,
        Some(ModelCollider::Convex {
            from: Some("Ramp".into())
        })
    );
    assert_eq!(
        with(json!("mesh")).default_collider,
        Some(ModelCollider::Mesh)
    );
    assert_eq!(
        with(json!("box")).default_collider,
        Some(ModelCollider::Box)
    );
    assert_eq!(
        with(json!("none")).default_collider,
        Some(ModelCollider::None)
    );
    for wrong in [
        json!("meshh"),
        json!(3),
        json!({"shape": "box"}),
        json!("auto"),
        json!(null),
    ] {
        let s = with(wrong.clone());
        assert_eq!(s.default_collider, None, "{wrong}");
        assert!(
            s.lod
                .warnings
                .iter()
                .any(|w| w.contains("asset.extras.gamecraft.collider") && w.contains("convex")),
            "{wrong}: {:?}",
            s.lod.warnings
        );
    }
    // Nothing declared: no warning about it.
    let s = read(&glb(
        &ramp_triangles(),
        "Ramp",
        [0.0; 3],
        0.0,
        [1.0; 3],
        Value::Null,
        json!({"gamecraft": {}}),
    ));
    assert_eq!(s.default_collider, None);
    assert!(
        s.lod.warnings.iter().all(|w| !w.contains("collider")),
        "{:?}",
        s.lod.warnings
    );
    // A hull of the file the default names is there to be had.
    let s = with(json!({"shape": "convex", "from": "Ramp"}));
    assert_eq!(s.collider.hulls[0].name, "Ramp");
}

#[test]
fn a_hull_of_many_points_is_decimated_to_the_cap() {
    // A mesh of 20 000 points on a ball: more than the cap, decimated to it, and its hull
    // is the ball's to a percent.
    let n = 20_000;
    let golden = std::f64::consts::PI * (3.0 - 5.0_f64.sqrt());
    let mut positions = Vec::with_capacity(n * 3);
    for i in 0..n {
        let y = 1.0 - 2.0 * (i as f64 + 0.5) / n as f64;
        let r = (1.0 - y * y).sqrt();
        let theta = golden * i as f64;
        let p = [r * theta.cos(), y, r * theta.sin()];
        for _ in 0..3 {
            positions.push([p[0] as f32, p[1] as f32, p[2] as f32]);
        }
    }
    let s = read(&glb(
        &positions,
        "Ball",
        [0.0; 3],
        0.0,
        [1.0; 3],
        Value::Null,
        Value::Null,
    ));
    assert_eq!(s.collider.hulls.len(), 1, "{:?}", s.collider.hull_notes);
    let hull = &s.collider.hulls[0].hull;
    assert!(
        hull.points().len() <= gamecraft_world::MAX_HULL_VERTICES,
        "{}",
        hull.points().len()
    );
    let volume = hull.volume_m3();
    assert!(
        volume > 3.3 && volume < 4.19,
        "the unit ball is 4.19 m3; {volume}"
    );
    assert!(hull.is_valid());
}
