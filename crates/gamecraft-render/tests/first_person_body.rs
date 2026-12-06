//! The viewer's own body in the first person (`docs/design/held-weapon.md`, *The body in the
//! first person*): the body is single-sided, so its back faces are culled from the eye; the
//! head, a helmet skinned to it and a rigid one on `socket_head` draw nothing in the first
//! person (the helmet is drawn again from the side); and so looking down 60 degrees with the
//! rifle at the hip shows the chest and the carrier as closed surfaces (not one pixel of the
//! ground where the body is), with the hands on the weapon. The still `fp-look-down.png` is
//! written to `out/` (or `GAMECRAFT_OUT_DIR`). The tests skip without a GPU adapter and fail
//! with `GAMECRAFT_REQUIRE_GPU=1`. What the view leaves free is
//! `tests/first_person_view.rs`; the stills of every state are `tests/first_person_stills.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods,
    clippy::type_complexity
)]
mod common;

use common::first_person::*;

use gamecraft_render::held::Held;
use gamecraft_world::gear::{FirstPerson, Worn};

/// Looking down 60 degrees in the first person, the rifle at the hip: the chest and the
/// carrier are there as closed surfaces (not one pixel of the ground where the body is), and
/// the hands are on the weapon. The still is `fp-look-down.png`.
#[test]
fn looking_down_shows_the_chest_and_the_carrier() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let mut r = adapter.renderer();
    let (world, hf, id) = soldier(vec![worn(VEST, "vest", "armour", 40, FirstPerson::Both)]);
    let p = first_person(
        &mut r,
        &world,
        &hf,
        id,
        Held::HIP,
        body(false, -60.0),
        eyes(-60.0, 0.0),
    );
    save("fp-look-down.png", &p);
    check_hands(&r, id, "looking down", false);
    // The ground, as this picture shows it where nothing stands: a corner of the sky-less
    // view (60 degrees down, 35 degrees of field: the top of the frame is still ground).
    let ground = [p.rgba[8 * 4], p.rgba[8 * 4 + 1], p.rgba[8 * 4 + 2]];
    println!("ground colour {ground:?}");
    // Where the chest is: the window over the middle of the frame is the body's.
    let (hole, window) = near(&p, (0.25, 0.55), (0.35, 0.65), ground, 10);
    assert_eq!(
        hole, 0,
        "{hole} of {window} pixels of the chest's window show the ground"
    );
    // The carrier is in the picture, and so is skin beside it (the arms, the shoulders).
    let carrier: [u8; 3] = OLIVE.map(|c| (c * 255.0) as u8);
    let (vest, _) = near(&p, (0.0, 1.0), (0.0, 1.0), carrier, 40);
    assert!(vest > 2000, "{vest} pixels of the carrier");
}

/// The body is single-sided as the engine reads it, so the viewer's own body never shows
/// the inside of its chest: its back faces are culled (the near plane of a view through a
/// character's eyes is [`gamecraft_render::NEAR_EYE_M`], 1 cm, so nothing of the body is cut
/// away to get that).
#[test]
fn the_body_is_drawn_with_its_back_faces_culled() {
    let data =
        gamecraft_render::model::parse(&read("examples/characters/mannequin.glb"), &|_: &str| None)
            .unwrap();
    assert!(
        !data.materials.iter().any(|m| m.double_sided),
        "the body's material draws both sides"
    );
    assert_eq!(gamecraft_render::NEAR_EYE_M, 0.01);
}

/// The head draws nothing in the first person: the picture is the same with the head's and
/// the neck's meshes hidden by a garment as without, and differs from the side (the same
/// garment hides them there).
#[test]
fn the_head_and_the_helmet_draw_nothing_in_the_first_person() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let aim = Held::settled(true);
    let look = body(true, 0.0);
    let camera = eyes(0.0, 0.0);
    // (a) The head and the neck themselves.
    let mut plain = adapter.renderer();
    let (world, hf, id) = soldier(vec![worn(VEST, "vest", "armour", 40, FirstPerson::Both)]);
    let a = first_person(&mut plain, &world, &hf, id, aim, look, camera);
    let mut r = adapter.renderer();
    r.provide_asset(VEST, vest(&["body_head", "body_neck"]));
    let (world, hf, id) = soldier(vec![worn(VEST, "vest", "armour", 40, FirstPerson::Both)]);
    let b = first_person(&mut r, &world, &hf, id, aim, look, camera);
    assert_eq!(
        differing_pixels(&a, &b),
        0,
        "the head changed the viewer's own picture"
    );
    drop(r);
    // (b) A helmet skinned to the head, worn in the first person too.
    let mut r = adapter.renderer();
    let (world, hf, id) = soldier(vec![
        worn(VEST, "vest", "armour", 40, FirstPerson::Both),
        worn(HELMET_SKINNED, "helmet", "helmet", 50, FirstPerson::Both),
    ]);
    let c = first_person(&mut r, &world, &hf, id, aim, look, camera);
    assert_eq!(
        differing_pixels(&a, &c),
        0,
        "a helmet on the head changed the viewer's own picture"
    );
    drop(r);
    // (c) A rigid helmet on `socket_head`, worn in the first person too.
    let mut rigid = Worn::of(HELMET_RIGID);
    rigid.id = "helmet".into();
    rigid.slot = "helmet".into();
    rigid.layer = 50;
    rigid.mount = "socket_head".into();
    let mut r = adapter.renderer();
    let (world, hf, id) = soldier(vec![
        worn(VEST, "vest", "armour", 40, FirstPerson::Both),
        rigid.clone(),
    ]);
    let d = first_person(&mut r, &world, &hf, id, aim, look, camera);
    assert_eq!(
        differing_pixels(&a, &d),
        0,
        "a rigid helmet changed the viewer's own picture"
    );
    drop(r);
    // From the side the same helmet is drawn, and the hidden head is not: the garment's
    // `hides` does what it says where the head is seen.
    let mut bare = adapter.renderer();
    let (world, hf, _id) = soldier(vec![
        worn(VEST, "vest", "armour", 40, FirstPerson::Both),
        rigid,
    ]);
    let _ = bare.sync(&world, Some(&hf));
    let with = picture(&mut bare, side(), 0.0);
    let (world, hf, _id) = soldier(vec![worn(VEST, "vest", "armour", 40, FirstPerson::Both)]);
    let _ = bare.sync(&world, Some(&hf));
    let without = picture(&mut bare, side(), 0.0);
    assert!(
        differing_pixels(&with, &without) > 500,
        "the helmet is drawn from the side"
    );
}
