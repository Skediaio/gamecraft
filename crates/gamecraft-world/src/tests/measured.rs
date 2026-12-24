//! What a host hands a world beside its document is shared by the copies of the world: a copy
//! copies none of it, a comparison of a world with its copy reads none of it, and a world made
//! apart takes it as it is (`measured.rs`).

use crate::{
    Measure, ModelBounds, ModelMesh, ModelMeshes, TriMesh, World, measured_bytes_compared,
    measured_bytes_written, world_copies,
};
use std::collections::BTreeMap;

const ASSET: &str = "models/hall.glb";

/// A strip of `triangles` triangles, to stand for a collision mesh.
fn strip(triangles: usize) -> TriMesh {
    let positions = (0..triangles + 2)
        .map(|i| [i as f64 * 0.5, (i % 2) as f64, 0.0])
        .collect();
    let indices = (0..triangles as u32)
        .flat_map(|i| [i, i + 1, i + 2])
        .collect();
    TriMesh::new(positions, indices)
}

/// The triangles of [`ASSET`] as a host hands them over: one mesh of `triangles`.
fn meshes(triangles: usize) -> BTreeMap<String, ModelMeshes> {
    BTreeMap::from([(
        ASSET.to_string(),
        ModelMeshes {
            meshes: vec![ModelMesh {
                name: "Hall".into(),
                material: None,
                mesh: strip(triangles),
            }],
            notes: Vec::new(),
        },
    )])
}

/// A world that was handed the bounds and 10 000 triangles of [`ASSET`].
fn handed() -> World {
    let mut world = World::new("measured", 1);
    world.set_model_bounds(BTreeMap::from([(
        ASSET.to_string(),
        ModelBounds {
            min: [0.0; 3],
            max: [5001.0, 1.0, 0.0],
        },
    )]));
    world.set_model_meshes(meshes(10_000));
    world
}

#[test]
fn the_weight_of_what_was_handed_over_counts_its_triangles() {
    let world = handed();
    // 10 002 corners of three f64 and 30 000 indices of four bytes, and the names beside.
    let triangles = 10_002 * 24 + 30_000 * 4;
    let bytes = world.measured().bytes();
    assert!(
        (triangles..triangles + 1_000).contains(&bytes),
        "{bytes} bytes"
    );
}

#[test]
fn a_copy_of_a_world_copies_nothing_a_host_measured() {
    let world = handed();
    let (copies, copied) = (world_copies(), measured_bytes_written());
    let copy = world.clone();
    assert_eq!(world_copies() - copies, 1);
    assert_eq!(
        measured_bytes_written() - copied,
        0,
        "a copy of a world copied what the host measured of its {} bytes",
        world.measured().bytes()
    );
    // The copy has it all the same.
    assert_eq!(copy.model_meshes(ASSET), world.model_meshes(ASSET));
    assert_eq!(copy.model_bounds(ASSET), world.model_bounds(ASSET));
}

#[test]
fn a_world_and_its_copy_are_told_equal_without_reading_what_was_measured() {
    let world = handed();
    let mut copy = world.clone();
    let compared = measured_bytes_compared();
    assert!(copy == world);
    assert_eq!(
        measured_bytes_compared() - compared,
        0,
        "comparing a world with its copy read what the host measured"
    );
    // A copy that differs in its document is told apart as cheaply.
    copy.name = "another".into();
    assert!(copy != world);
    assert_eq!(measured_bytes_compared() - compared, 0);
}

#[test]
fn a_world_made_apart_takes_what_another_was_handed_as_it_is() {
    let world = handed();
    let mut apart = World::new("measured", 1);
    assert!(apart != world);
    let (copied, compared) = (measured_bytes_written(), measured_bytes_compared());
    for what in Measure::ALL {
        apart.share_measured(what, world.measured());
    }
    assert_eq!(measured_bytes_written() - copied, 0);
    assert!(apart == world);
    assert!(
        Measure::ALL
            .iter()
            .all(|what| apart.measured().same(*what, world.measured()))
    );
    assert_eq!(measured_bytes_compared() - compared, 0);
    assert_eq!(apart.model_meshes(ASSET), world.model_meshes(ASSET));
}

#[test]
fn worlds_handed_the_same_apart_are_equal_and_a_new_hand_over_leaves_a_copy_alone() {
    // Handed over twice, apart: equal by what they hold, which is read to find out.
    let (a, b) = (handed(), handed());
    let compared = measured_bytes_compared();
    assert!(a == b);
    assert!(measured_bytes_compared() - compared >= 10_000 * 12);
    // A world handed other triangles differs, and a copy made before keeps what it had.
    let mut other = a.clone();
    other.set_model_meshes(meshes(8));
    assert!(other != a);
    assert!(!other.measured().same(Measure::Meshes, a.measured()));
    assert!(other.measured().same(Measure::Bounds, a.measured()));
    assert_eq!(a.model_meshes_of(ASSET).len(), 1);
    assert_eq!(
        a.model_meshes_of(ASSET)
            .first()
            .map(|mesh| mesh.mesh.indices.len()),
        Some(30_000)
    );
    assert_eq!(
        other
            .model_meshes_of(ASSET)
            .first()
            .map(|mesh| mesh.mesh.indices.len()),
        Some(24)
    );
    // Only one kind of one world: the other kinds of it and the kind of the other stay.
    let mut taken = World::new("measured", 1);
    taken.share_measured(Measure::Meshes, other.measured());
    assert!(taken.model_bounds(ASSET).is_none());
    assert_eq!(taken.model_meshes(ASSET), other.model_meshes(ASSET));
}

/// The prefabs, the triggers and the scripts are lists a world and its copies share: the copy
/// that changes one has its own from then on, and the original keeps what it had.
#[test]
fn a_copy_that_changes_its_prefabs_or_triggers_leaves_the_original_its_own() {
    let prefab = |id: &str| -> crate::Prefab {
        serde_json::from_value(serde_json::json!({"id": id, "name": id})).unwrap()
    };
    let trigger = |id: &str| -> crate::Trigger {
        serde_json::from_value(serde_json::json!({
            "id": id,
            "when": {"event": "start"},
            "do": [{"command": "var.set", "params": {"name": "n", "value": 1}}],
        }))
        .unwrap()
    };
    let mut world = World::new("lists", 1);
    world.prefabs = vec![prefab("hut"), prefab("barn")].into();
    world.triggers.push(trigger("first"));
    let mut copy = world.clone();
    assert!(copy == world);
    copy.prefabs.push(prefab("mill"));
    copy.triggers[0].enabled = false;
    assert_eq!(world.prefabs.len(), 2);
    assert_eq!(copy.prefabs.len(), 3);
    assert!(world.triggers[0].enabled && !copy.triggers[0].enabled);
    assert!(copy != world);
    // Lists made apart with the same in them are equal, as they were.
    let mut apart = World::new("lists", 1);
    apart.prefabs = vec![prefab("hut"), prefab("barn")].into();
    apart.triggers.push(trigger("first"));
    assert!(apart == world);
    assert_eq!(apart.prefabs, world.prefabs.to_vec());
}
