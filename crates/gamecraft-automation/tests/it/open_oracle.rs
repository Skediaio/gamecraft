//! A project opens as the world it was made of: the state hash of the opened town is the one
//! it had when it was written, recorded with the reader that made a JSON value of every
//! entity. The typed reader and the typed assembly must not move it (AGENTS.md rule 18: the
//! work is counted, and here pinned).

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{TempDir, host_in, ok};
use gamecraft_math::Rng;
use gamecraft_project::Project;
use gamecraft_world::{
    Component, EntityDraft, Health, Prefab, PrefabChild, Shape, ShapeKind, Spawn, Tags, Terrain,
    TerrainSource, World,
};
use serde_json::json;
use std::fs;

/// The state hash of the opened town below, after `sim.start`. Recorded on 2026-11-29 with
/// the reader that made a JSON value of every entity line and of every entity of the world
/// (`4901434`, with this test and nothing else changed); the typed reader gives the same.
const OPENED_TOWN_STATE_HASH: &str = "3ba52391e742b41f";

/// A town of 240 houses with a character and its guard, blocks, signs with parents, on two
/// layers: the kinds of line a project holds, each a few times over, in cells of 256 m.
fn town() -> World {
    let mut world = World::new("Oracle", 11);
    world.terrain = Some(Terrain {
        size_m: 2048.0,
        cell_m: 8.0,
        source: TerrainSource::Flat { height_m: 1.5 },
        ..Default::default()
    });
    world
        .put_prefab(Prefab {
            id: "house".into(),
            name: "House".into(),
            components: vec![Component::Tags(Tags {
                tags: vec!["building".into()],
            })],
            children: (0..4)
                .map(|i| PrefabChild {
                    name: format!("Wall {}", ["north", "east", "south", "west"][i]),
                    offset: [
                        if i % 2 == 0 { 0.0 } else { 5.0 },
                        0.0,
                        if i % 2 == 0 { 5.0 } else { 0.0 },
                    ],
                    rotation_y_deg: 90.0 * i as f64,
                    prefab: None,
                    components: vec![Component::Shape(Shape {
                        visible: true,
                        kind: ShapeKind::Box,
                        size: [10.0, 3.0, 0.2],
                        color: [0.1 * i as f32, 0.5, 0.9],
                        solid: true,
                        ..Shape::default()
                    })],
                })
                .collect(),
        })
        .unwrap();
    let mut rng = Rng::new(2026);
    for i in 0..240 {
        world
            .spawn_prefab(
                "house",
                Spawn {
                    name: Some(format!("House {i} café")),
                    position: [rng.range(-900.0, 900.0), 1.5, rng.range(-900.0, 900.0)],
                    rotation_y_deg: rng.range(0.0, 360.0),
                    pitch_deg: if i % 7 == 0 { -0.0 } else { 0.0 },
                    scale: if i % 5 == 0 {
                        gamecraft_world::Scale::per_axis(1.0, 1.5, 2.0)
                    } else {
                        gamecraft_world::Scale::uniform(1.25)
                    },
                    overrides: if i % 11 == 0 {
                        vec![Component::Health(Health {
                            max: 80.0,
                            current: 65.0,
                            armor: 1.0,
                            blood_volume_ml: None,
                            bleed_down_share: None,
                            incapacitation: None,
                        })]
                    } else {
                        Vec::new()
                    },
                    layer: Some(if i % 3 == 0 {
                        "village".into()
                    } else {
                        "suburb".into()
                    }),
                    ..Spawn::default()
                },
            )
            .unwrap();
    }
    for i in 0..60 {
        let size = rng.range(1.0, 9.0);
        world
            .add_entity(EntityDraft {
                name: format!("Block {i}"),
                position: [rng.range(-900.0, 900.0), 1.5, rng.range(-900.0, 900.0)],
                rotation_y_deg: rng.range(-180.0, 180.0),
                roll_deg: if i % 4 == 0 { 0.5 } else { 0.0 },
                components: vec![
                    Component::Shape(Shape {
                        visible: i % 2 == 0,
                        kind: if i % 3 == 0 {
                            ShapeKind::Cylinder
                        } else {
                            ShapeKind::Sphere
                        },
                        size: [size, size, size],
                        color: [0.3, 0.6, 0.2],
                        solid: i % 5 != 0,
                        ..Shape::default()
                    }),
                    Component::Tags(Tags {
                        tags: vec![format!("block-{i}"), "\"odd\"".into()],
                    }),
                ],
                layer: Some("blocks".into()),
                ..EntityDraft::default()
            })
            .unwrap();
    }
    let first = world
        .add_entity(EntityDraft {
            name: "Sign".into(),
            position: [3.25, 1.5, -4.5],
            ..EntityDraft::default()
        })
        .unwrap();
    for i in 0..8 {
        world
            .add_entity(EntityDraft {
                name: format!("Post {i}"),
                position: [i as f64, 0.0, 0.0],
                scale: gamecraft_world::Scale::uniform(0.5),
                components: vec![Component::Shape(Shape::default())],
                ..EntityDraft::default()
            })
            .unwrap();
    }
    // The posts hang on the sign: a parent by string id in the files.
    for post in world
        .entities()
        .filter(|e| e.name.starts_with("Post "))
        .map(|e| e.id)
        .collect::<Vec<_>>()
    {
        world.entity_mut(post).unwrap().parent = Some(first);
    }
    world.validate().unwrap();
    world
        .add_entity(EntityDraft {
            name: "Guard".into(),
            position: [0.0, 1.5, 0.0],
            components: vec![
                Component::Character(Default::default()),
                Component::Health(Health {
                    max: 120.0,
                    current: 120.0,
                    armor: 2.0,
                    blood_volume_ml: None,
                    bleed_down_share: None,
                    incapacitation: None,
                }),
            ],
            layer: Some("people".into()),
            ..EntityDraft::default()
        })
        .unwrap();
    world
}

/// The town on disk as the project `game`, in cells of 256 m.
fn on_disk(dir: &TempDir) -> World {
    let world = town();
    let (mut project, saving) =
        Project::create_cells("oracle", "Oracle", "main", &world, Some(256.0)).unwrap();
    for (path, text) in &saving.plan.writes {
        let file = dir.join("game").join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    project.finish_save(saving);
    world
}

#[test]
fn a_project_opens_as_the_world_it_was_made_of() {
    let dir = TempDir::new("open-oracle");
    let world = on_disk(&dir);
    let mut h = host_in(&dir);
    let opened = ok(&mut h, "project.open", json!({"path": "game"}));
    assert_eq!(opened["entities"], json!(world.entity_count()));
    assert_eq!(opened["warnings"], json!([]));
    ok(&mut h, "sim.start", json!({}));
    let state = ok(&mut h, "sim.state", json!({}));
    let hash = state["hash"].as_str().expect("the state hash");
    eprintln!("the opened town's state hash: {hash}");
    assert_eq!(
        hash, OPENED_TOWN_STATE_HASH,
        "the world read from the project is not the one it was made of"
    );
}

/// The same town opened round a view (the cells round the guard read first, a picture drawn
/// from them), then whole before the simulation starts: it plays the world it was made of,
/// with the ids a whole open gives. Opening in parts must not move the hash.
#[test]
fn a_project_opened_round_a_view_plays_the_world_it_was_made_of() {
    let dir = TempDir::new("open-oracle-parts");
    let world = on_disk(&dir);
    let mut h = host_in(&dir);
    let opened = ok(
        &mut h,
        "project.open",
        json!({"path": "game", "near": [0, 0], "radius_m": 300}),
    );
    assert!(opened["near"]["unread"].as_u64().unwrap() > 0, "{opened}");
    assert!(opened["entities"].as_u64().unwrap() < world.entity_count() as u64);
    ok(&mut h, "sim.start", json!({}));
    let state = ok(&mut h, "sim.state", json!({}));
    assert_eq!(
        state["hash"], OPENED_TOWN_STATE_HASH,
        "the town opened in parts is not the one it was made of"
    );
    let info = ok(&mut h, "project.info", json!({}));
    assert_eq!(info["entities"], json!(world.entity_count()), "{info}");
}
