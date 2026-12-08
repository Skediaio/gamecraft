//! The renderer draws what `model.check` says (`gamecraft_project::rig_check`), fixture for
//! fixture: a rig `model.check` refuses is the magenta box with its reason on a character, one
//! it draws with problems is drawn with them said, one it passes is drawn without a word of
//! its rig. The fixtures are shared with `gamecraft-project` (`tests/fixtures/rig.rs`). The
//! parse needs no GPU; the sync does (skipped without one, unless
//! `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

#[path = "../../gamecraft-project/tests/fixtures/rig.rs"]
mod fixtures;

use gamecraft_project::model_check;
use gamecraft_project::rig_check::JOINT_MAP_SUFFIX;
use gamecraft_render::model;
use gamecraft_render::{WorldRenderer, headless_gpu};
use gamecraft_world::{Character, Component, EntityDraft, Model, ModelCollider, World};
use std::sync::{Mutex, MutexGuard, OnceLock};

/// What `model.check` says of a fixture, by name.
fn checked(f: &fixtures::Fixture) -> &'static str {
    model_check::check(&f.glb, &|_: &str| None, f.joint_map, f.name)
        .verdict
        .name()
}

/// The renderer's reading agrees with `model.check` on every fixture: a file it cannot read
/// is refused by both, and the verdict of the skins it reads is the check's.
#[test]
fn the_renderer_reads_the_verdict_model_check_gives() {
    for (f, want) in fixtures::all() {
        let said = checked(&f);
        assert_eq!(said, want, "{}", f.name);
        let drawn = match model::parse_mapped(&f.glb, &|_: &str| None, &[], &[], f.joint_map) {
            Ok(m) => m.rig_verdict().name(),
            Err(_) => "refused",
        };
        assert_eq!(
            drawn, said,
            "{}: the renderer and model.check disagree",
            f.name
        );
    }
}

static SERIAL: Mutex<()> = Mutex::new(());

fn gpu() -> Option<(MutexGuard<'static, ()>, WorldRenderer)> {
    static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
        Ok((device, queue)) => Some((
            guard,
            WorldRenderer::new_for_stills(device.clone(), queue.clone()),
        )),
        Err(e) => {
            if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
            }
            println!("skipping GPU test: {e}");
            None
        }
    }
}

/// A character at the origin of flat ground wearing `asset`, and a static entity showing it
/// beside it.
fn world_with(asset: &str) -> (World, gamecraft_world::HeightField) {
    let mut world = World::new("rigs", 1);
    let terrain = gamecraft_world::Terrain {
        size_m: 32.0,
        cell_m: 1.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    };
    let hf = terrain.build().unwrap();
    world.terrain = Some(terrain);
    let model = || {
        Component::Model(Model {
            asset: asset.into(),
            scale: 1.0,
            solid: false,
            collider: ModelCollider::Box,
            visible: true,
            lod_distances_m: None,
            draw_distance_m: None,
            attachments: Vec::new(),
            emissive: None,
            wears: Vec::new(),
        })
    };
    world
        .add_entity(EntityDraft {
            name: "Wearer".into(),
            position: [0.0; 3],
            components: vec![model(), Component::Character(Character::default())],
            ..EntityDraft::default()
        })
        .unwrap();
    world
        .add_entity(EntityDraft {
            name: "Prop".into(),
            position: [3.0, 0.0, 0.0],
            components: vec![model()],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, hf)
}

/// A sync of a character wearing each fixture says what `model.check` says: the magenta box
/// with the reason for `refused`, the problems for `drawn_with_problems`, nothing of the rig
/// for `ok`. The static entity beside it is drawn as before whatever the rig (a rig refused
/// for a character is still a mesh).
#[test]
fn a_character_wearing_each_fixture_is_drawn_as_model_check_says() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    for (f, want) in fixtures::all() {
        let asset = format!("rigs/{}.glb", f.name);
        r.provide_asset(&asset, f.glb.clone());
        if let Some(map) = f.joint_map {
            r.provide_asset(&format!("{asset}{JOINT_MAP_SUFFIX}"), map.to_vec());
        }
        let (world, hf) = world_with(&asset);
        let problems = r.sync(&world, Some(&hf));
        let mine: Vec<&String> = problems
            .iter()
            .filter(|p| p.contains(&asset) && !p.contains("is not posed"))
            .collect();
        let boxed = mine.iter().any(|p| p.contains("magenta box"));
        match want {
            "refused" => assert!(boxed, "{}: {problems:?}", f.name),
            "drawn_with_problems" => {
                assert!(!boxed && !mine.is_empty(), "{}: {problems:?}", f.name);
            }
            _ => assert!(mine.is_empty(), "{}: {problems:?}", f.name),
        }
        if want == "refused" {
            assert_eq!(
                r.skinned_items(),
                0,
                "{}: a refused rig is never drawn skinned",
                f.name
            );
        }
    }
}
