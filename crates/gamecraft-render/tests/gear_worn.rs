//! Gear on the wearer (`docs/design/characters.md`, *Gear on the wearer*): a skinned vest
//! follows the wearer's palette (a second skinned item, nothing said) and the regions it hides
//! are not drawn; a rigid helmet's origin is the body's `socket_head` on the posed body,
//! standing and crouched; `first_person: third_only` gear is not drawn in the viewer's own
//! picture; a model that is not skinned on the rig is drawn as it is and named, and the second
//! of two items in one slot is not worn, and said; a bare soldier's rigid helmet follows the
//! head through a look, 45 degrees down, level and 45 degrees up. A vest over a shirt hides
//! the shirt's torso triangles and not its sleeves (*Layers hide what they cover*,
//! `a_vest_hides_the_shirt_under_it`), with its stills before and after. The stills are
//! written to `out/m6a-evidence/` (or `GAMECRAFT_OUT_DIR`). The tests skip without a GPU
//! adapter and fail with `GAMECRAFT_REQUIRE_GPU=1`.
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
use common::glb::box_mesh;
use common::soldier::*;
use gamecraft_project::model::split_glb;
use gamecraft_project::textures::pack_glb;
use gamecraft_render::Picture;
use gamecraft_world::gear::Worn;
use gamecraft_world::{Character, Component, EntityDraft, EntityId, Model, World};
use glam::Vec3;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// The vest of `common::soldier::vest_item` (its path is the module's own).
const VEST: &str = "gear/vest.glb";
const SHIRT: &str = "gear/shirt.glb";

/// A shirt skinned on the mannequin's skeleton, in three primitives of one skin: a chest box
/// inside the vest's box as far as its collar, which it reaches 2 cm over, bound to `spine_05`
/// where the vest's is bound to `spine_03` (so a bend of the spine, as in a crouch, moves the
/// two boxes apart and the shirt's corners come out of the vest), and a sleeve on each upper
/// arm bound to its `upperarm`. No declaration of its own: what it covers is its item's
/// `hides`.
fn shirt() -> Vec<u8> {
    let bytes = common::skinned::body();
    let (text, bin) = split_glb(&bytes).unwrap();
    let mut bin = bin.unwrap().to_vec();
    let mut doc: Value = serde_json::from_slice(text).unwrap();
    let joints = doc["nodes"].as_array().unwrap();
    let joint = |name: &str| joints.iter().position(|n| n["name"] == name).unwrap() as u16;
    let chest_joint = joint("spine_05");
    let arm_l = joint("upperarm_l");
    let arm_r = joint("upperarm_r");
    doc["animations"] = json!([]);
    doc["meshes"] = json!([]);
    // The body's region nodes go (they show the meshes that are no more): the joints and the
    // sockets stay.
    doc["nodes"].as_array_mut().unwrap().truncate(74 + 8);
    let cloth = [0.62, 0.58, 0.5];
    let chest = box_mesh(
        &mut doc,
        &mut bin,
        "shirt_chest",
        ([-0.26, 1.0, -0.2], [0.26, 1.54, 0.11], [0.0; 3]),
        (Some(chest_joint), cloth),
    );
    let sleeve_l = box_mesh(
        &mut doc,
        &mut bin,
        "shirt_sleeve_l",
        ([-0.37, 1.25, -0.1], [-0.21, 1.41, 0.07], [0.0; 3]),
        (Some(arm_l), cloth),
    );
    let sleeve_r = box_mesh(
        &mut doc,
        &mut bin,
        "shirt_sleeve_r",
        ([0.21, 1.25, -0.1], [0.37, 1.41, 0.07], [0.0; 3]),
        (Some(arm_r), cloth),
    );
    let node = doc["nodes"].as_array().unwrap().len();
    for (name, mesh) in [
        ("shirt_chest", chest),
        ("shirt_sleeve_l", sleeve_l),
        ("shirt_sleeve_r", sleeve_r),
    ] {
        doc["nodes"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name": name, "mesh": mesh, "skin": 0}));
    }
    doc["scenes"][0]["nodes"] = json!([0, node, node + 1, node + 2]);
    // The buffer grew with the accessors.
    doc["buffers"] = json!([{"byteLength": bin.len()}]);
    pack_glb(&serde_json::to_vec(&doc).unwrap(), Some(&bin)).unwrap()
}

/// A soldier in the shirt and the vest over it, no weapon and no helmet. The shirt covers the
/// torso and the upper arms; the vest the torso. `shirt_layer` 0 is the slot's usual layer,
/// under the vest; the vest's own layer makes the two equal, so both draw whole: what the
/// picture was before a layer hid what it covers.
fn layered(shirt_layer: u32) -> (World, gamecraft_world::HeightField, EntityId) {
    let (mut world, hf) = flat();
    world.set_model_sockets(sockets_of(&[
        (BODY, &read("examples/characters/mannequin.glb")),
        (VEST, &common::skinned::vest()),
        (SHIRT, &shirt()),
    ]));
    let mut top = Worn::of(SHIRT);
    top.id = "shirt".into();
    top.slot = "uniform_top".into();
    top.layer = shirt_layer;
    top.hides = ["body_torso", "body_upperarm_l", "body_upperarm_r"]
        .map(String::from)
        .to_vec();
    let mut model = Model::of(BODY);
    model.wears = vec![top, vest_item()];
    let id = world
        .add_entity(EntityDraft {
            name: "Layered".into(),
            components: vec![
                Component::Character(Character::default()),
                Component::Model(model),
            ],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, hf, id)
}

/// The renderer's row of `asset` in a picture's stats.
fn row<'a>(p: &'a Picture, asset: &str) -> &'a gamecraft_render::ModelStats {
    p.stats
        .models
        .iter()
        .find(|m| m.asset == asset)
        .unwrap_or_else(|| panic!("{asset} is drawn: {:?}", p.stats.models))
}

/// A vest over a shirt hides the shirt's torso triangles and not its sleeves: the vest's
/// `hides` leaves the twelve triangles of the shirt's chest out (counted by the picture,
/// `covered_triangles`), standing and crouched, and the two sleeves stay. With the two at one
/// layer both draw whole, as before 2026-12-08: the chest box shows over the vest's collar, and
/// crouched, bound a joint above the vest's, its corners come out of the vest. The stills are
/// `gear-layers-before.png` and `gear-layers-after.png`, crouched.
#[test]
fn a_vest_hides_the_shirt_under_it() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let mut r = gear_renderer(&adapter);
    r.provide_asset(SHIRT, shirt());
    let camera = views(0.95, 0.0, 3.0)[1].1;
    // After: the shirt under the vest, its chest not drawn.
    let (world, hf, id) = layered(0);
    let problems = r.sync(&world, Some(&hf));
    println!("layered: {problems:?}");
    assert!(
        problems.iter().all(|p| !p.contains(SHIRT)),
        "the shirt's regions are left out: {problems:?}"
    );
    let standing = picture(&mut r, camera, 0.0);
    let shirt_row = row(&standing, SHIRT);
    assert_eq!(shirt_row.covered_triangles, 12, "the chest box");
    assert_eq!(shirt_row.levels[0].triangles, 24, "the two sleeves");
    let body_row = row(&standing, BODY);
    assert_eq!(
        body_row.covered_triangles, 0,
        "the mannequin's torso is a node of its own: nothing more to leave out"
    );
    r.set_bodies(BTreeMap::from([(id, body(0.55, false, 0.0))]));
    let (after, _) = settle(&mut r, camera, 0.0);
    assert_eq!(row(&after, SHIRT).covered_triangles, 12);
    save("gear-layers-after.png", &after);
    // Before: the two at one layer, both whole.
    let (before_world, hf, id) = layered(40);
    let problems = r.sync(&before_world, Some(&hf));
    assert!(
        problems.iter().all(|p| !p.contains(SHIRT)),
        "nothing is said of the shirt: {problems:?}"
    );
    let standing_before = picture(&mut r, camera, 0.0);
    let shirt_row = row(&standing_before, SHIRT);
    assert_eq!(shirt_row.covered_triangles, 0, "equal layers both draw");
    assert_eq!(
        shirt_row.levels[0].triangles, 36,
        "the chest and the two sleeves"
    );
    r.set_bodies(BTreeMap::from([(id, body(0.55, false, 0.0))]));
    let (before, _) = settle(&mut r, camera, 0.0);
    save("gear-layers-before.png", &before);
    // Without the shirt at all: what the sleeves add to the picture after.
    let (vest_only, hf, id) = dressed(vec![vest_item()]);
    r.sync(&vest_only, Some(&hf));
    r.set_bodies(BTreeMap::from([(id, body(0.55, false, 0.0))]));
    let (no_shirt, _) = settle(&mut r, camera, 0.0);
    let sleeves = differing_pixels(&after, &no_shirt);
    let chest = differing_pixels(&before, &after);
    println!("the sleeves keep {sleeves} pixels; the chest made {chest} differ");
    assert!(
        sleeves > 200,
        "the sleeves are drawn under the vest: {sleeves}"
    );
    assert!(
        chest > 400,
        "the chest box is not drawn under the vest: {chest}"
    );
}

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
