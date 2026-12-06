//! Gear on a skinned character, in the picture (`docs/design/characters.md`, *Gear on the
//! wearer*): a garment skinned on the wearer's skeleton is a skinned item posed by the
//! wearer's palette, in one primitive (a vest, beside a rigid helmet on `socket_head`) or in
//! two under two materials (a coat), and the region it hides is not drawn; a weapon slot
//! mounted on a bone socket keeps its authored animation and its part state. The proof is
//! pictures compared by pixel counts: no picture is written or opened here. The GPU tests
//! skip without an adapter (and fail with `GAMECRAFT_REQUIRE_GPU=1`). The gear is built in
//! the test on the mannequin's skeleton (`examples/characters/mannequin.glb`). The rest of the
//! skinned drawing is `tests/skinned_parse.rs`, `tests/skinned_poses.rs` and
//! `tests/skinned_clips.rs`; the third person's weapon pose, with the gear a game's items
//! put on, is `tests/weapon_pose.rs`, `tests/weapon_pose_switch.rs` and `tests/gear_worn.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]
mod common;

use common::skinned::*;

use gamecraft_project::model::split_glb;
use gamecraft_project::textures::pack_glb;
use gamecraft_render::Picture;
use gamecraft_world::{Character, Component, EntityDraft, Model};
use serde_json::Value;
use std::collections::BTreeMap;

#[test]
fn bone_mounted_slot_keeps_its_authored_animation_and_part_state() {
    use gamecraft_render::HeldPart;
    use gamecraft_render::held::{Hands, Switch};
    use gamecraft_world::{Launcher, WeaponSlot, Weapons};

    let Some((_gpu, mut r)) = gpu() else { return };
    let body = box_body();
    let weapon = animated_helmet();
    r.provide_asset(BODY, body.clone());
    r.provide_asset("models/animated.glb", weapon.clone());
    let (mut world, hf) = flat();
    world.set_model_sockets(measured(BODY, &body));
    let id = world
        .add_entity(EntityDraft {
            name: "Box".into(),
            components: vec![
                component(BODY),
                Component::Character(Character::default()),
                Component::Weapons(Weapons {
                    slots: vec![
                        WeaponSlot {
                            name: "one".into(),
                            launcher: Launcher::default(),
                            model: Some("models/animated.glb".into()),
                            held_socket: Some("head".into()),
                            stowed_socket: None,
                            attachments: Vec::new(),
                            switch_s: 1.0,
                        },
                        WeaponSlot {
                            name: "two".into(),
                            launcher: Launcher::default(),
                            model: None,
                            held_socket: None,
                            stowed_socket: None,
                            attachments: Vec::new(),
                            switch_s: 1.0,
                        },
                    ],
                    active: 0,
                }),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let _ = r.sync(&world, Some(&hf));
    let rest = picture(&mut r, front(), 0.0);
    r.set_held_parts(BTreeMap::from([(
        id,
        vec![HeldPart {
            node: "helmet".into(),
            clip: Some("open".into()),
        }],
    )]));
    let state = picture(&mut r, front(), 0.0);
    let state_pixels = differing(&rest, &state);
    println!("bone slot held state: {state_pixels} changed pixels");
    assert!(state_pixels > 20);
    r.set_held_parts(BTreeMap::new());
    r.set_hands(BTreeMap::from([(
        id,
        Hands {
            active: 1,
            switching: Some(Switch {
                from: 0,
                to: 1,
                progress: 0.25,
            }),
        },
    )]));
    let animated = picture(&mut r, front(), 0.0);
    r.set_held_parts(BTreeMap::from([(
        id,
        vec![HeldPart {
            node: "helmet".into(),
            clip: Some("open".into()),
        }],
    )]));
    let both = picture(&mut r, front(), 0.0);
    assert_eq!(differing(&animated, &both), 0);
    r.set_held_parts(BTreeMap::new());
    let (text, bin) = split_glb(&weapon).unwrap();
    let mut doc: Value = serde_json::from_slice(text).unwrap();
    doc["animations"].as_array_mut().unwrap().remove(0);
    r.provide_asset(
        "models/animated.glb",
        pack_glb(&serde_json::to_vec(&doc).unwrap(), bin).unwrap(),
    );
    let _ = r.sync(&world, Some(&hf));
    let no_clip = picture(&mut r, front(), 0.0);
    let clip_pixels = differing(&no_clip, &animated);
    println!("bone slot switch: {clip_pixels} changed pixels");
    assert!(clip_pixels > 20);
}

/// A character wears a garment skinned on its skeleton and a rigid helmet on a bone socket:
/// the garment is a skinned item drawn in the wearer's frame with the wearer's palette (one
/// more skinned item, nothing to pose of its own), the body region it hides is not drawn, and
/// the helmet follows the head: crouched, the top of what is drawn comes down with it.
#[test]
fn gear_follows_the_wearer() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    let bytes = body();
    let vest = vest();
    let helmet = helmet();
    let data = parse(&vest);
    assert!(data.wearable, "the vest is worn on the canonical skeleton");
    assert!(data.rig.is_none(), "and has no clips of its own");
    assert_eq!(data.gear_hides, ["body_torso"]);
    assert_eq!(data.skins[0].joints.len(), 74);
    r.provide_asset(BODY, bytes.clone());
    r.provide_asset("characters/vest.glb", vest.clone());
    r.provide_asset("models/helmet.glb", helmet.clone());
    let (mut world, hf) = flat();
    let mut sockets = measured(BODY, &bytes);
    for (asset, own) in measured("characters/vest.glb", &vest) {
        sockets.insert(asset, own);
    }
    for (asset, own) in measured("models/helmet.glb", &helmet) {
        sockets.insert(asset, own);
    }
    world.set_model_sockets(sockets);
    assert_eq!(
        world.all_model_sockets()[BODY]["head"].joint.as_deref(),
        Some("head"),
        "the head socket lies under the head joint"
    );
    let mut model = Model::of(BODY);
    model.attachments = vec![
        gamecraft_world::attachments::Attachment::new("chest", "characters/vest.glb"),
        gamecraft_world::attachments::Attachment::new("head", "models/helmet.glb"),
    ];
    let id = world
        .add_entity(EntityDraft {
            name: "Dressed".into(),
            components: vec![
                Component::Character(Character::default()),
                Component::Model(model),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    let (mut bare, _) = flat();
    bare.set_model_sockets(world.all_model_sockets().clone());
    let problems = r.sync(&world, Some(&hf));
    println!("dressed: {problems:?}");
    assert_eq!(
        problems,
        body_problems(),
        "the vest is posed by the wearer: not said"
    );
    assert_eq!(r.skinned_items(), 2, "the body's item and the vest's");
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    let empty = picture(&mut r, side(), 0.0);
    assert_eq!(r.sync(&world, Some(&hf)), body_problems());
    let standing = picture(&mut r, side(), 0.0);
    let stand = Mask::of(&standing, &empty, ground_row() - 6).expect("drawn");
    println!(
        "dressed, standing: {stand:?} ({} x {})",
        stand.width(),
        stand.height()
    );
    // The helmet's crown, 0.16 m over the head's top, is the top of the picture's body.
    let (_, helmet_top) = pixel(&side(), [0.0, 1.96, 0.0]);
    assert!(
        (helmet_top - stand.y0 as f64).abs() <= 4.0,
        "the helmet's top at row {helmet_top}, drawn from {}",
        stand.y0
    );
    // Crouched: after the crossfade the head, the helmet and the vest come down with it.
    r.set_bodies(BTreeMap::from([(id, posed(0.55, 0.0))]));
    let mut crouched = None;
    for k in 1..=4 {
        crouched = Some(picture(&mut r, side(), 0.1 * f64::from(k)));
    }
    let crouch =
        Mask::of(&crouched.expect("four pictures"), &empty, ground_row() - 6).expect("drawn");
    println!(
        "dressed, crouched: {crouch:?} ({} x {})",
        crouch.width(),
        crouch.height()
    );
    assert!(
        crouch.y0 > stand.y0 + 20,
        "the helmet came down with the head: row {} against {}",
        crouch.y0,
        stand.y0
    );
    assert!(crouch.height() < stand.height());
}

/// A garment of two skinned primitives under two materials is two items of one skin, and each
/// takes the wearer's palette once per instance: nothing is refused (a coat of twelve prims
/// said "instance 1 of an item with 1" at every frame), and when the instance list changes
/// the items are given their matrices again: they move with their wearer.
#[test]
fn a_garment_of_several_prims_is_posed_in_each_of_its_items() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    let bytes = body();
    let coat = coat();
    let data = parse(&coat);
    assert!(data.wearable, "the coat is worn on the canonical skeleton");
    assert_eq!(data.gear_hides, ["body_torso"]);
    r.provide_asset(BODY, bytes.clone());
    r.provide_asset("characters/coat.glb", coat.clone());
    let (mut world, hf) = flat();
    let mut sockets = measured(BODY, &bytes);
    for (asset, own) in measured("characters/coat.glb", &coat) {
        sockets.insert(asset, own);
    }
    world.set_model_sockets(sockets);
    let mut model = Model::of(BODY);
    model.attachments = vec![gamecraft_world::attachments::Attachment::new(
        "chest",
        "characters/coat.glb",
    )];
    let id = world
        .add_entity(EntityDraft {
            name: "Coated".into(),
            components: vec![
                Component::Character(Character::default()),
                Component::Model(model),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    // The same character without the coat: what the coat adds to a picture is its own.
    let mut plain = world.clone();
    let bare = plain.entity_mut(id).unwrap();
    bare.model_mut().unwrap().attachments.clear();
    assert_eq!(r.sync(&world, Some(&hf)), body_problems());
    let coated_standing = picture(&mut r, side(), 0.0);
    println!("coated, standing: {:?}", coated_standing.problems);
    assert_eq!(
        coated_standing.problems,
        body_problems(),
        "the coat's two items each take the wearer's palette once: nothing is refused"
    );
    assert_eq!(r.skinned_items(), 3, "the body's item and the coat's two");
    assert_eq!(r.sync(&plain, Some(&hf)), body_problems());
    let plain_standing = picture(&mut r, side(), 0.0);
    // The wearer moves a metre to its left: the lists change, matrices and palettes go
    // together, and the coat comes along.
    for w in [&mut world, &mut plain] {
        w.entity_mut(id).unwrap().position = [0.0, 0.0, 1.0];
    }
    assert_eq!(r.sync(&world, Some(&hf)), body_problems());
    let coated_moved = picture(&mut r, side(), 0.1);
    assert_eq!(coated_moved.problems, body_problems());
    assert_eq!(r.sync(&plain, Some(&hf)), body_problems());
    let plain_moved = picture(&mut r, side(), 0.1);
    let coat_in = |coated: &Picture, bare: &Picture| {
        Mask::of(coated, bare, ground_row() - 6).expect("the coat is drawn")
    };
    let standing = coat_in(&coated_standing, &plain_standing);
    let moved = coat_in(&coated_moved, &plain_moved);
    let centre = |m: &Mask| (m.x0 + m.x1) as f64 / 2.0;
    let (x0, _) = pixel(&side(), [0.0, 1.3, 0.0]);
    let (x1, _) = pixel(&side(), [0.0, 1.3, 1.0]);
    let shift = centre(&moved) - centre(&standing);
    println!(
        "the coat standing {standing:?} (centre column {}), moved {moved:?} (centre {}): \
         {} px, the wearer's column {x0} then {x1}",
        centre(&standing),
        centre(&moved),
        shift
    );
    assert!(
        (shift - (x1 - x0)).abs() <= 4.0,
        "the coat moved as far as its wearer: {shift} px against the wearer's {}",
        x1 - x0
    );
}
