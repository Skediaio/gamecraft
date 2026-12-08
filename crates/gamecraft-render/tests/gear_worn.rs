//! Gear on the wearer (`docs/design/characters.md`, *Gear on the wearer*): a skinned vest
//! follows the wearer's palette (a second skinned item, nothing said) and the regions it hides
//! are not drawn; a rigid helmet's origin is the body's `socket_head` on the posed body,
//! standing and crouched; `first_person: third_only` gear is not drawn in the viewer's own
//! picture; a model that is not skinned on the rig is drawn as it is and named, and the second
//! of two items in one slot is not worn, and said; a bare soldier's rigid helmet follows the
//! head through a look, 45 degrees down, level and 45 degrees up. The stills are written to
//! `out/m6a-evidence/` (or `GAMECRAFT_OUT_DIR`). The tests skip without a GPU adapter and fail
//! with `GAMECRAFT_REQUIRE_GPU=1`.
//!
//! Until 2026-12-07 this file also held the armed soldier's helmet through a look, the squad
//! and the gear with a rig of its own, and took 4965 s on a hosted runner: the floor of the
//! gate, since the helmet through a look drew two thirds of its pictures. They are
//! `tests/helmet_look.rs` and `tests/gear_poses.rs` now, and what the three share is
//! `tests/common/gear.rs`. The third person's weapon pose is `tests/weapon_pose.rs` and
//! `tests/weapon_pose_switch.rs`; the viewer's own body is `tests/first_person_body.rs` and
//! `tests/first_person_stills.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]
mod common;

use common::gear::{Helmeted, helmet_follows_the_head};
use common::soldier::*;
use gamecraft_render::Picture;
use glam::Vec3;
use std::collections::BTreeMap;

/// A skinned vest follows the wearer's palette (a second skinned item, nothing said), the
/// regions it hides are not drawn, and a rigid helmet's origin is
/// the body's `socket_head` on the posed body, standing and crouched.
#[test]
fn gear_is_worn_on_the_wearer() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let mut r = gear_renderer(&adapter);
    let (bare, hf, _) = dressed(vec![]);
    let (world, _, id) = dressed(vec![vest_item(), helmet_item()]);
    let camera = views(0.95, 0.0, 3.0)[0].1;
    let problems = r.sync(&bare, Some(&hf));
    picture(&mut r, camera, 0.0);
    let problems_bare = problems.len();
    let problems = r.sync(&world, Some(&hf));
    println!("dressed: {problems:?}");
    assert_eq!(
        problems.len(),
        problems_bare,
        "gear on the rig says nothing: {problems:?}"
    );
    picture(&mut r, camera, 0.0);
    assert_eq!(r.skinned_items(), 2, "the body's item and the vest's");
    // Hidden regions are not drawn: a worn item that hides every region of the body leaves
    // much less of it in the picture (the vest box and its shadow stay).
    let mut everything = vest_item();
    everything.hides = [
        "foot_l",
        "foot_r",
        "forearm_l",
        "forearm_r",
        "hand_l",
        "hand_r",
        "head",
        "neck",
        "pelvis",
        "shin_l",
        "shin_r",
        "thigh_l",
        "thigh_r",
        "torso",
        "upperarm_l",
        "upperarm_r",
    ]
    .map(|r| format!("body_{r}"))
    .to_vec();
    let (hidden_world, _, _) = dressed(vec![everything]);
    r.sync(&hidden_world, Some(&hf));
    let hidden_view = picture(&mut r, camera, 0.0);
    let (empty_world, _) = flat();
    r.sync(&empty_world, Some(&hf));
    let nothing = picture(&mut r, camera, 0.0);
    r.sync(&bare, Some(&hf));
    let plain_view = picture(&mut r, camera, 0.0);
    let covered = |p: &Picture| differing_pixels(p, &nothing);
    println!(
        "covered: bare {} hidden {}",
        covered(&plain_view),
        covered(&hidden_view)
    );
    assert!(
        covered(&hidden_view) * 10 < covered(&plain_view) * 7,
        "hidden regions are not drawn: {} against {}",
        covered(&hidden_view),
        covered(&plain_view)
    );
    r.sync(&world, Some(&hf));
    // The helmet is on `socket_head`, in the stance of the body.
    let head = world.all_model_sockets()[BODY]["head"]
        .position
        .map(|v| v as f32);
    for (upright, drop) in [(1.0, 0.0), (0.55, 0.3)] {
        r.set_bodies(BTreeMap::from([(id, body(upright, false, 0.0))]));
        let (still, _) = settle(&mut r, camera, 0.0);
        let at = r
            .worn_frame_of(id, 1)
            .expect("the helmet is drawn")
            .w_axis
            .truncate();
        println!("helmet at {at:?} for upright {upright}, head socket {head:?}");
        if upright == 1.0 {
            assert!(
                (at - Vec3::from(head)).length() < 0.04,
                "the helmet's origin {at:?} is not on socket_head {head:?}"
            );
        } else {
            assert!(
                at.y < head[1] - drop * 0.5,
                "the helmet came down with the head: {at:?}"
            );
        }
        assert!(
            r.worn_frame_of(id, 0).is_none(),
            "a skinned item has no socket frame"
        );
        save(&format!("gear-minimal-{upright}.png"), &still);
    }
}

/// `first_person: third_only` gear is not drawn for the character the view is through; what is
/// `both` stays; the helmet is back when the view leaves the character.
#[test]
fn third_only_gear_is_not_drawn_in_the_first_person() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let mut r = gear_renderer(&adapter);
    let (world, hf, id) = dressed(vec![vest_item(), helmet_item()]);
    let camera = views(0.95, 0.0, 3.0)[0].1;
    r.sync(&world, Some(&hf));
    r.advance(camera, 0.0).unwrap();
    assert!(r.worn_frame_of(id, 1).is_some());
    r.set_hidden_character(Some(id));
    r.sync(&world, Some(&hf));
    r.advance(camera, 0.1).unwrap();
    assert!(
        r.worn_frame_of(id, 1).is_none(),
        "the helmet is not in his own view"
    );
    r.set_hidden_character(None);
    r.sync(&world, Some(&hf));
    r.advance(camera, 0.2).unwrap();
    assert!(r.worn_frame_of(id, 1).is_some());
}

/// A model that is not skinned on the rig, worn on the skeleton, is drawn as it is and named.
#[test]
fn gear_that_does_not_fit_the_rig_is_named() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let mut r = gear_renderer(&adapter);
    let mut wrong = helmet_item();
    wrong.mount = "skeleton".into();
    let (world, hf, _) = dressed(vec![wrong]);
    let problems = r.sync(&world, Some(&hf));
    println!("{problems:?}");
    assert!(
        problems
            .iter()
            .any(|p| p.contains(HELMET) && p.contains("worn on the skeleton")),
        "{problems:?}"
    );
    // Two items in one slot: the second is not worn, and said.
    let mut twin = vest_item();
    twin.id = "twin".into();
    let (world, hf, _) = dressed(vec![vest_item(), twin]);
    let problems = r.sync(&world, Some(&hf));
    assert!(
        problems.iter().any(|p| p.contains("`twin` is not worn")),
        "{problems:?}"
    );
}

/// A bare soldier's rigid helmet follows the head through a look
/// ([`helmet_follows_the_head`]): where the body's pose puts its origin, and that its box
/// changes the picture there, looked 45 degrees down, level and 45 degrees up. With a weapon
/// in the hands it is `tests/helmet_look.rs`, crouched `tests/gear_poses.rs`.
#[test]
fn a_bare_soldier_s_helmet_follows_the_head_through_a_look() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    helmet_follows_the_head(&adapter, &[Helmeted::bare()]);
}
