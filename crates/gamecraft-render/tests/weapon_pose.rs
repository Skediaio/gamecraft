//! The weapon pose in the third person (`docs/design/characters.md`, *The weapon pose*): the
//! mannequin with the example weapon in its right hand, at the hip and aimed, in every stance
//! (standing, crouched, prone), seen from the side and from the front three-quarter. The weapon
//! is drawn where the right hand is and its bore is on the aim's pitch, with the weapon's own
//! sight on the eye's line; a soldier in a game's kit holds that game's rifles the same way
//! (read-only, when `GAMECRAFT_EXTERNAL_PACKS` names the game's `packs/` folder; skipped
//! otherwise). This is the renderer's end of the oracles of `tests/weapon_hold.rs`. The stills
//! are written to `out/m6a-evidence/` (or `GAMECRAFT_OUT_DIR`). The tests skip without a GPU
//! adapter and fail with `GAMECRAFT_REQUIRE_GPU=1`. Which weapon is held is
//! `tests/weapon_pose_switch.rs`; the gear worn is `tests/gear_worn.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]
mod common;

use common::soldier::*;

use gamecraft_render::Picture;
use gamecraft_world::gear::Worn;
use gamecraft_world::{Character, Component, EntityDraft, Model, Weapons};
use serde_json::Value;
use std::collections::BTreeMap;

/// The mannequin holds the example weapon in the third person: at the hip, aimed, crouched
/// aimed and prone aimed, from the side and the front three-quarter. The weapon is drawn where
/// the right hand is, its bore on the aim's pitch; the stills are the evidence.
#[test]
fn a_soldier_holds_his_weapon_in_every_stance() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let mut r = adapter.renderer();
    let (world, hf, id) = soldier("hand_r");
    let problems = r.sync(&world, Some(&hf));
    println!("problems: {problems:?}");
    assert!(
        problems.iter().all(|p| !p.contains("handguard")),
        "{problems:?}"
    );
    let mut t = 0.0;
    let mut stills: Vec<(String, Picture)> = Vec::new();
    for (name, upright, aiming, pitch, y, z, distance) in [
        ("standing-low", 1.0, false, 0.0f32, 0.95, -0.15, 3.0),
        ("standing-aimed", 1.0, true, 8.0, 0.95, -0.15, 3.0),
        ("crouched-aimed", 0.55, true, 8.0, 0.6, -0.2, 2.6),
        ("prone-aimed", 0.2, true, 5.0, 0.3, -0.7, 3.6),
    ] {
        r.set_bodies(BTreeMap::from([(id, body(upright, aiming, pitch))]));
        for (view, camera) in views(y, z, distance) {
            let (still, at) = settle(&mut r, camera, t);
            t = at + 0.2;
            check_hold(&r, id, pitch, aiming);
            save(&format!("{name}-{view}.png"), &still);
            stills.push((format!("{name}-{view}"), still));
        }
    }
    // The pictures differ: the weapon is not drawn the same at the hip and at the shoulder.
    let differing = |a: &Picture, b: &Picture| {
        a.rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(b.rgba.as_chunks::<4>().0)
            .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 8))
            .count()
    };
    assert!(differing(&stills[0].1, &stills[2].1) > 3000);
}

/// A soldier in the game's kit with the game's rifles (read-only, from the game's repository:
/// `GAMECRAFT_EXTERNAL_PACKS` names its `packs/` folder (relative to the repository's root, or absolute); nothing of it is copied here). The
/// rifleman's default loadout, as the pack's `items.json` lists it, is the worn list as it
/// is. Low ready and aimed, from the side and the front three-quarter; the stills are the
/// evidence. Skips when the variable is not set.
#[test]
fn a_soldier_in_the_games_kit_holds_the_games_rifles() {
    let Some(packs) = std::env::var_os("GAMECRAFT_EXTERNAL_PACKS").map(|p| repo().join(p)) else {
        println!("skipping: GAMECRAFT_EXTERNAL_PACKS is not set");
        return;
    };
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    // The game's `dist/` folders are called `d/` in the copy a build host is given (a
    // `.gitignore` of this repository skips `dist/`): either is read.
    let file = |rel: &str| -> Vec<u8> {
        std::fs::read(packs.join(rel))
            .or_else(|_| std::fs::read(packs.join(rel.replace("dist/", "d/"))))
            .unwrap_or_else(|e| panic!("{rel}: {e}"))
    };
    let items: Value = serde_json::from_slice(&file("gear/usmc-2004/items.json")).unwrap();
    let loadout = [
        "mccuu_trousers",
        "mccuu_coat",
        "otv",
        "combat_boots_tan",
        "gloves_tan",
        "lwh_helmet",
    ];
    let mut wears: Vec<Worn> = Vec::new();
    for id in loadout {
        let item = items["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == id)
            .unwrap();
        wears.push(serde_json::from_value(item.clone()).unwrap());
    }
    for (rifle, file_name) in [("carbine", "carbine"), ("akm", "akm")] {
        let weapon = file(&format!(
            "weapons/{rifle}/dist/{name}.glb",
            name = file_name
        ));
        let asset = format!("weapons/{rifle}.glb");
        let mut r = adapter.renderer();
        let mut files: Vec<(String, Vec<u8>)> = vec![(asset.clone(), weapon)];
        for w in &wears {
            let mut meshes = vec![w.mesh.clone()];
            meshes.extend(w.variants.values().cloned());
            for mesh in meshes {
                files.push((mesh.clone(), file(&format!("gear/usmc-2004/{mesh}"))));
            }
        }
        for (path, bytes) in &files {
            r.provide_asset(path, bytes.clone());
        }
        let (mut world, hf) = flat();
        let mut measured: Vec<(&str, &[u8])> = vec![(BODY, &[])];
        let body_bytes = read("examples/characters/mannequin.glb");
        measured[0].1 = &body_bytes;
        for (path, bytes) in &files {
            measured.push((path.as_str(), bytes.as_slice()));
        }
        world.set_model_sockets(sockets_of(&measured));
        let mut model = Model::of(BODY);
        model.wears = wears.clone();
        let mut slot = slot("hand_r");
        slot.model = Some(asset.clone());
        let id = world
            .add_entity(EntityDraft {
                name: "Rifleman".into(),
                components: vec![
                    Component::Character(Character::default()),
                    Component::Model(model),
                    Component::Weapons(Weapons {
                        slots: vec![slot],
                        active: 0,
                    }),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        let problems = r.sync(&world, Some(&hf));
        println!("{rifle}: problems {problems:?}");
        let mut t = 0.0;
        for (name, upright, aiming, pitch, y, z, distance) in [
            ("low", 1.0, false, 0.0f32, 0.95, -0.15, 3.0),
            ("aimed", 1.0, true, 5.0, 0.95, -0.15, 3.0),
            ("crouched-aimed", 0.55, true, 5.0, 0.6, -0.2, 2.6),
        ] {
            r.set_bodies(BTreeMap::from([(id, body(upright, aiming, pitch))]));
            for (view, camera) in views(y, z, distance) {
                let (still, at) = settle(&mut r, camera, t);
                t = at + 0.2;
                let held = r.hold_of(id).expect("the rifle is held");
                println!("{rifle} {name} {view}: {:?}", held.report);
                save(&format!("kit-{rifle}-{name}-{view}.png"), &still);
            }
        }
    }
}
