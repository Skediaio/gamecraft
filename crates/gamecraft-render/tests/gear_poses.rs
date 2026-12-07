//! Gear follows each wearer's pose (`docs/design/characters.md`, *Gear on the wearer*): a
//! crouched soldier's rigid helmet follows the head it is worn on through a look or an aim;
//! each helmet of a squad is on its own soldier's head, whatever each one's pose, place and
//! facing; and gear with a rig of its own follows the walking wearer, worn on the skeleton
//! under a rigid helmet, before the body's row and after it. The stills are written to
//! `out/m6a-evidence/` (or `GAMECRAFT_OUT_DIR`). The tests skip without a GPU adapter and fail
//! with `GAMECRAFT_REQUIRE_GPU=1`.
//!
//! Until 2026-12-07 these were tests of `tests/gear_worn.rs`, with the armed and the bare
//! soldier's helmet through a look; that file took 4965 s on a hosted runner, the floor of the
//! gate, and was split by subject in three of about the same cost: `tests/gear_worn.rs`,
//! `tests/helmet_look.rs` and this one, with what they share in `tests/common/gear.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]
mod common;

use common::first_person::differing_in;
use common::gear::*;
use common::soldier::*;
use gamecraft_render::Camera;
use gamecraft_world::gear::Worn;
use glam::{Mat4, Vec3};
use std::collections::BTreeMap;

/// A crouched soldier's rigid helmet follows the head through a look
/// ([`helmet_follows_the_head`]), aimed: where the body's pose puts its origin, and that its
/// box changes the picture there, looked 45 degrees down, level and 45 degrees up. Standing,
/// and bare, it is `tests/helmet_look.rs` and `tests/gear_worn.rs`.
#[test]
fn a_crouched_soldier_s_helmet_follows_the_head_through_a_look() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    helmet_follows_the_head(&adapter, &[Helmeted::armed(0.55, true)]);
}

/// Each helmet of a squad is on its own soldier's head: one item draws the four, instance by
/// instance, and each takes its own soldier's pose, place and facing (a look, an aim, a
/// crouch, a lean), as the picture shows.
#[test]
fn each_helmet_of_a_squad_is_on_its_own_soldier_s_head() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let (head, in_model, _) = head_oracle();
    let mut r = gear_renderer(&adapter);
    let (with, hf, men) = squad(vec![helmet_item()]);
    let (without, _, _) = squad(vec![]);
    let camera = Camera {
        position: [0.0, 1.5, -5.2],
        target: [0.0, 1.3, 0.0],
        fov_y_deg: 38.0,
    };
    let problems = r.sync(&with, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    r.set_bodies(men.iter().cloned().collect());
    let still = settle(&mut r, camera, T0).0;
    // What the frame that drew the still says, read before anything else is drawn: the
    // helmet's frame, the soldier's own placement, and the row of its head.
    let read: Vec<(Mat4, Mat4, Mat4)> = men
        .iter()
        .map(|(id, _)| {
            let frame = r.worn_frame_of(*id, 0).expect("the helmet is drawn");
            let row = r.character_palette(*id).expect("the body is posed")[head];
            let e = with.entity(*id).expect("the soldier");
            let own = Mat4::from_translation(Vec3::from(e.position.map(|v| v as f32)))
                * Mat4::from_rotation_y((e.rotation_y_deg as f32).to_radians());
            (frame, own, row)
        })
        .collect();
    let problems = r.sync(&without, Some(&hf));
    assert!(problems.is_empty(), "{problems:?}");
    r.set_bodies(men.iter().cloned().collect());
    let plain = settle(&mut r, camera, T0).0;
    save("helmet-squad.png", &still);
    save("helmet-squad-without.png", &plain);
    for (k, ((frame, own, row), _)) in read.into_iter().zip(&men).enumerate() {
        let expected = own * row * in_model;
        let at = frame.w_axis.truncate();
        let want = expected.w_axis.truncate();
        let off = (at - want).length();
        let turn = (frame.y_axis.truncate() - expected.y_axis.truncate()).length();
        let (cx, cy, z) = pixel(&camera, want);
        let half = half_px(0.32, &camera, z);
        let (found, window) = differing_in(&still, &plain, cx as usize, cy as usize, half);
        println!(
            "soldier {k} ({:?}): helmet at {at:?}, the socket of its posed head at {want:?}: \
             {off:.3} m off, {turn:.3} off its turn; the box changes {found} of {window} \
             pixels round the socket",
            men[k].1
        );
        assert!(
            off < 0.02,
            "soldier {k} ({:?}): the helmet's origin {at:?} is {off:.3} m from socket_head on \
             its own posed head {want:?}",
            men[k].1
        );
        assert!(
            turn < 0.05,
            "soldier {k}: the helmet's crown {:?} does not turn with its head's {:?}",
            frame.y_axis.truncate(),
            expected.y_axis.truncate()
        );
        assert!(
            found * 20 > window,
            "soldier {k}: only {found} of {window} pixels round the socket on its own posed \
             head ({cx:.0}, {cy:.0}) changed with the helmet: it is not drawn there"
        );
    }
}

/// A character has one pose, its body's, and everything it wears follows it, whatever rig the
/// worn model's own file carries and whatever place its row has among the groups. The base
/// body is worn on the skeleton under a rigid helmet, before the body's row and after it. The
/// soldier walks: the helmet's origin is the head's joint row of the body's palette over the
/// socket's frame, within 2 cm, at six phases of the step, and so is the socket the last
/// picture drew (`socket_frame_of`).
#[test]
fn gear_with_a_rig_of_its_own_follows_the_wearer_s_pose() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let (head, in_model, rest) = head_oracle();
    let bytes = read("examples/characters/base-body.glb");
    for (order, asset) in POSED_GEAR {
        let mut r = gear_renderer(&adapter);
        r.provide_asset(asset, bytes.clone());
        let mut under = Worn::of(asset);
        under.id = "skin".into();
        under.layer = 10;
        let (world, hf, id) = dressed_with(vec![under, helmet_item()], (asset, &bytes));
        let mut motion = body(1.0, false, 0.0);
        motion.velocity = [0.0, 0.0, -f64::from(common::WALK_SPEED)];
        let problems = r.sync(&world, Some(&hf));
        println!("gear with a rig of its own, its row {order}: {problems:?}");
        assert_eq!(r.skinned_items(), 2, "the body's item and the gear's");
        r.set_bodies(BTreeMap::from([(id, motion)]));
        let mut t = settle_clock(&mut r, T0);
        let mut stills = Vec::new();
        let mut worst = 0.0f32;
        let mut moved = 0.0f32;
        for _ in 0..6 {
            r.advance(wide(), t).unwrap();
            let frame = r.worn_frame_of(id, 1).expect("the helmet is drawn");
            let palette = r.character_palette(id).expect("the body is posed");
            let row = palette.get(head).expect("the head's row");
            let expected = row * in_model;
            let at = frame.w_axis.truncate();
            let want = expected.w_axis.truncate();
            let socket = r
                .socket_frame_of(id, "head")
                .expect("the socket is posed")
                .w_axis
                .truncate();
            let off = (at - want).length();
            let socket_off = (socket - want).length();
            moved = moved.max((want - rest).length());
            worst = worst.max(off).max(socket_off);
            println!(
                "{order}, walking at {t:.2} s: the helmet at {at:?}, the head's socket {want:?} \
                 (rest {rest:?}): {off:.3} m off, the socket as drawn {socket_off:.3} m off"
            );
            stills.push(picture(&mut r, head_views(want)[0].1, t));
            t += 0.15;
        }
        for (k, still) in stills.iter().enumerate() {
            save(
                &format!("helmet-walking-over-rigged-gear-{k}-{order}.png"),
                still,
            );
        }
        assert!(
            moved > 0.03,
            "{order}: the step moves the head from its rest place: at most {moved:.3} m"
        );
        assert!(
            worst < 0.02,
            "{order}: the helmet and its socket are {worst:.3} m from the walking head: they \
             follow another pose than the wearer's"
        );
    }
}
