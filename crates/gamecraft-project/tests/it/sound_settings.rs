//! The sound settings of a project's `world.json` (`sound`): kept when a world becomes a
//! project, written back by an unchanged save not at all, and a world that says nothing about
//! them keeps its files. Until 2026-12-05 the key was not one a `world.json` might hold, and
//! `sound.set` was lost when a world became a project.

// Test code: clippy.toml allows these inside #[test] functions only, not in the helpers of an
// integration test crate.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use crate::common;

use common::{load_one, pack, pack_of, village};
use gamecraft_project::Project;
use gamecraft_world::{Sound, World};
use serde_json::json;

fn cave() -> World {
    let mut world = village();
    let sound = Sound {
        threshold_db: 25.0,
        air_db_per_km: 4.0,
        solid_db: 9.0,
        ..Sound::default()
    };
    world.sound = Some(sound);
    world
}

#[test]
fn a_project_keeps_the_worlds_sound_settings() {
    let world = cave();
    let (mut project, saving) = Project::create("game", "Game", "village", &world).unwrap();
    let source = pack_of("game", &saving.plan);
    project.finish_save(saving);
    let text = &source.files["worlds/village/world.json"];
    assert!(
        text.contains("\"sound\""),
        "the sound settings are a field of world.json: {text}"
    );
    let (_, loaded) = load_one("game", &source);
    assert_eq!(loaded.sound, world.sound);
}

#[test]
fn the_default_sound_settings_too_are_kept() {
    // A document writes `"sound": {}` for them (every field its default), so they stay set.
    let mut world = village();
    world.sound = Some(Sound::default());
    let (mut project, saving) = Project::create("game", "Game", "village", &world).unwrap();
    let source = pack_of("game", &saving.plan);
    project.finish_save(saving);
    let (project, loaded) = load_one("game", &source);
    assert_eq!(loaded.sound, Some(Sound::default()));
    assert!(project.plan_save(&loaded).unwrap().plan.is_empty());
}

#[test]
fn a_project_saying_nothing_about_sound_keeps_its_files() {
    let world = village();
    assert_eq!(world.sound, None);
    let (mut project, saving) = Project::create("game", "Game", "village", &world).unwrap();
    let source = pack_of("game", &saving.plan);
    project.finish_save(saving);
    let text = &source.files["worlds/village/world.json"];
    assert!(!text.contains("sound"), "{text}");
    // A hand-written world.json with sound settings, merged by a pack above it key by key.
    let base = pack(
        "base",
        &[
            (
                "pack.json",
                r#"{"gamecraft_pack": 1, "id": "base", "worlds": ["w"]}"#,
            ),
            (
                "worlds/w/world.json",
                &json!({"gamecraft_world": 1, "seed": 4, "sound": {"threshold_db": 30.0}})
                    .to_string(),
            ),
        ],
    );
    let (project, world) = load_one("base", &base);
    assert_eq!(
        world.sound,
        Some(Sound {
            threshold_db: 30.0,
            ..Sound::default()
        })
    );
    assert!(project.plan_save(&world).unwrap().plan.is_empty());
}
