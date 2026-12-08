//! Which weapon is held (`docs/design/characters.md`, *The weapon pose*): the one in the right
//! hand. A weapon that is not there (stowed on the back) is not held, and the character is
//! posed as one that carries nothing, to the bit. And the pose follows the switch between two
//! slots: over a switch from the rifle (the example weapon) to the launcher (a tube built in
//! code) the drawn weapon is the rifle's, lowered as far as the switch lowers it, until the
//! half, and the launcher's after it, each on the frame the same weapon has alone in the hands.
//! The stills are written under `out/slots-evidence/` (or `GAMECRAFT_OUT_DIR`). The tests skip
//! without a GPU adapter and fail with `GAMECRAFT_REQUIRE_GPU=1`. The pose in every stance is
//! `tests/weapon_pose.rs`; that drawing never feeds the simulation is
//! `tests/picture_state_hash.rs`; the gear worn is `tests/gear_worn.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]
mod common;

use common::soldier::*;

use gamecraft_world::{EntityId, World};
use glam::Mat4;
use std::collections::BTreeMap;

/// A weapon on a socket that is not under the right hand (stowed on the back) is not held:
/// the character is posed as one that carries no weapon at all, to the bit; a weapon in the
/// right hand changes the pose.
#[test]
fn what_is_not_in_the_right_hand_is_not_held() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let camera = views(0.95, -0.15, 3.0)[0].1;
    let palette = |world: &World, hf, id: EntityId| {
        let mut r = adapter.renderer();
        r.sync(world, Some(hf));
        r.set_bodies(BTreeMap::from([(id, body(1.0, true, 0.0))]));
        // Posed as a picture would pose it, drawing nothing: the pose is read, not pixels.
        r.advance(camera, 0.0).unwrap();
        (
            r.hold_of(id).copied(),
            r.character_palette(id).unwrap().to_vec(),
        )
    };
    let (stowed_world, hf, id) = soldier("back");
    let (held, stowed) = palette(&stowed_world, &hf, id);
    assert!(held.is_none(), "a weapon on the back is not held");
    let (mut bare, hf, id) = soldier("back");
    bare.entity_mut(id)
        .unwrap()
        .remove_component("weapons")
        .unwrap();
    let (held, none) = palette(&bare, &hf, id);
    assert!(held.is_none());
    let bits = |p: &[Mat4]| -> Vec<[u32; 16]> {
        p.iter()
            .map(|m| m.to_cols_array().map(f32::to_bits))
            .collect()
    };
    assert_eq!(bits(&stowed), bits(&none), "no weapon in the hand, no hold");
    let (world, hf, id) = soldier("hand_r");
    let (held, in_hand) = palette(&world, &hf, id);
    assert!(held.is_some());
    assert_ne!(
        bits(&in_hand),
        bits(&none),
        "the weapon in the hand changes the pose"
    );
}

/// The pose follows the switch between two slots: over a switch from the rifle (the example
/// weapon) to the launcher the drawn weapon is the rifle's, lowered as far as the switch
/// lowers it, until the half, and the launcher's after it: each on the frame the same weapon
/// has alone in the hands, lowered as far. The two are held in different poses.
#[test]
fn the_weapon_pose_follows_the_switch() {
    use gamecraft_render::held::{Hands, Switch};
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let (both, hf, id) = gunner([WEAPON, TUBE], 1);
    let camera = views(0.95, 0.0, 3.0)[0].1;
    let alone = |slot: usize, progress: f64, still: Option<&str>| {
        // The weapon alone in the hands, lowered as far as the switch lowers it.
        let (world, hf, id) = gunner([WEAPON, TUBE], slot);
        weapon_frame(
            &adapter,
            &world,
            &hf,
            id,
            Hands {
                active: slot,
                switching: Some(Switch {
                    from: slot,
                    to: slot,
                    progress,
                }),
            },
            camera,
            still,
        )
    };
    let rifle = alone(0, 0.0, Some("third-person-pose-rifle.png"));
    let launcher = alone(1, 0.0, Some("third-person-pose-launcher.png"));
    let apart = frames_apart(rifle, launcher);
    println!("the two weapons are held {apart} apart");
    assert!(apart > 0.01, "the two weapons are held alike");
    for (progress, held, still) in [
        (0.25, 0, "third-person-pose-quarter.png"),
        (0.75, 1, "third-person-pose-three-quarters.png"),
    ] {
        let mine = weapon_frame(
            &adapter,
            &both,
            &hf,
            id,
            Hands {
                active: 1,
                switching: Some(Switch {
                    from: 0,
                    to: 1,
                    progress,
                }),
            },
            camera,
            Some(still),
        );
        let theirs = alone(held, progress, None);
        let apart = frames_apart(mine, theirs);
        println!("at {progress}: slot {held}'s pose, {apart} apart");
        assert!(
            apart < 1e-4,
            "at {progress}: the pose is not slot {held}'s: {mine:?} against {theirs:?}"
        );
        let other = if held == 0 { launcher } else { rifle };
        let apart_other = frames_apart(mine, other);
        assert!(
            apart_other > 0.01,
            "at {progress}: the pose is the other weapon's"
        );
    }
}
