//! The water layer of a project's `world.json` (`runoff`, `docs/design/run-water.md`): kept
//! when a world becomes a project, read where a pack's file says it and merged by a pack above
//! key by key, and a world that says nothing of it keeps its files. Until 2026-12-31 the key
//! was not one a `world.json` might hold: a pack's file with it was refused, and what
//! `runoff.set` set and a kept run left was lost when the world became a project.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{load_one, pack, pack_of, packs, village};
use gamecraft_project::Project;
use gamecraft_world::{Runoff, RunoffCell, Terrain, TerrainSource, World};
use serde_json::json;

/// The village on flat ground, its water layer under cells of 2 m, raining twice the default,
/// with the puddle a kept run left.
fn after_rain() -> World {
    let mut world = village();
    world.terrain = Some(Terrain::new(
        64.0,
        2.0,
        TerrainSource::Flat { height_m: 0.0 },
    ));
    world.runoff = Some(Runoff {
        cell_m: Some(2.0),
        rain_m_per_s: Some(4.0e-5),
        cells: vec![RunoffCell {
            cell: [1, -2],
            depth_m: 0.05,
            wetness: 0.25,
        }],
        ..Runoff::default()
    });
    world
}

#[test]
fn a_project_keeps_the_world_s_runoff() {
    let world = after_rain();
    let (mut project, saving) = Project::create("game", "Game", "village", &world).unwrap();
    let source = pack_of("game", &saving.plan);
    project.finish_save(saving);
    let (project, loaded) = load_one("game", &source);
    assert_eq!(
        loaded.runoff, world.runoff,
        "the water layer was lost between the save and the open"
    );
    assert!(project.plan_save(&loaded).unwrap().plan.is_empty());
    let text = &source.files["worlds/village/world.json"];
    assert!(
        text.contains("\"runoff\""),
        "the water layer is a field of world.json: {text}"
    );
}

#[test]
fn a_pack_s_world_json_may_say_the_runoff_and_a_pack_above_merges_it_by_key() {
    let base = pack(
        "base",
        &[
            (
                "pack.json",
                r#"{"gamecraft_pack": 1, "id": "base", "worlds": ["w"]}"#,
            ),
            (
                "worlds/w/world.json",
                &json!({
                    "gamecraft_world": 1,
                    "seed": 4,
                    "runoff": {"cell_m": 8.0, "rain_m_per_s": 0.00004}
                })
                .to_string(),
            ),
        ],
    );
    let (project, world) = load_one("base", &base);
    assert_eq!(
        world.runoff,
        Some(Runoff {
            cell_m: Some(8.0),
            rain_m_per_s: Some(4.0e-5),
            ..Runoff::default()
        })
    );
    assert!(project.plan_save(&world).unwrap().plan.is_empty());
    // A mod changes one number of it, as any other field of world.json.
    let above = pack(
        "above",
        &[
            (
                "pack.json",
                r#"{"gamecraft_pack": 1, "id": "above", "depends": [{"id": "base"}]}"#,
            ),
            (
                "worlds/w/world.json",
                &json!({"gamecraft_world": 1, "runoff": {"cell_m": 4.0}}).to_string(),
            ),
        ],
    );
    let all = packs(vec![("base", base), ("above", above)]);
    let (project, world) = Project::load("above", &all, None).unwrap();
    assert_eq!(
        world.runoff,
        Some(Runoff {
            cell_m: Some(4.0),
            rain_m_per_s: Some(4.0e-5),
            ..Runoff::default()
        }),
        "the mod's cell size over the game's rain"
    );
    assert!(project.plan_save(&world).unwrap().plan.is_empty());
}

#[test]
fn a_project_saying_nothing_about_runoff_keeps_its_files() {
    let world = village();
    assert_eq!(world.runoff, None);
    let (mut project, saving) = Project::create("game", "Game", "village", &world).unwrap();
    let source = pack_of("game", &saving.plan);
    project.finish_save(saving);
    let text = &source.files["worlds/village/world.json"];
    assert!(!text.contains("runoff"), "{text}");
    // The empty layer (`runoff.set` with every number `null`) says nothing too, as a document
    // does: it writes what a world without the layer writes.
    let mut empty = village();
    empty.runoff = Some(Runoff::default());
    assert!(empty.runoff.as_ref().is_some_and(Runoff::is_default));
    let (mut project, saving) = Project::create("game", "Game", "village", &empty).unwrap();
    let other = pack_of("game", &saving.plan);
    project.finish_save(saving);
    assert_eq!(other.files["worlds/village/world.json"], *text);
}
