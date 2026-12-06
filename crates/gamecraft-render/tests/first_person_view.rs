//! What the first person leaves free (`docs/design/held-weapon.md`, *The body in the first
//! person*): aimed, nothing of the body or the gear is between the eye and the sight; at the
//! hip and lowered the body and the gear together cover less than a fifth of the frame. What
//! is counted is measured on id pictures (the body magenta, the gear green, the weapon orange).
//! The still of the weapon alone, aimed, and the id picture of the same view are written to
//! `out/` (or `GAMECRAFT_OUT_DIR`). The tests skip without a GPU adapter and fail with
//! `GAMECRAFT_REQUIRE_GPU=1`. The viewer's own body is `tests/first_person_body.rs`; the
//! stills of every state are `tests/first_person_stills.rs`.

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

/// Aimed, nothing of the viewer's own body or gear is between the eye and the sight: in the
/// square of [`SIGHT_WINDOW_PX`] round the point the weapon's sight is drawn on (the middle
/// of the view), every pixel of the id picture is the weapon's or the world's, none the
/// body's or the gear's. How many pixels of the square differ from the picture of the same
/// soldier in [`CONCEAL`] (the weapon alone) is printed beside it: what the body and the
/// gear change there, shadows included. Elsewhere the body is drawn (it is what the hands on
/// the weapon are). With the weapon on the default sight line instead ([`weapon`] without its
/// declared sight) the window holds the hand on the grip, before and after the body was moved
/// onto the camera: that line, not the body, is what blocked the sight.
#[test]
fn aimed_nothing_of_the_body_is_between_the_eye_and_the_sight() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let aim = Held::settled(true);
    let look = body(true, 0.0);
    let camera = eyes(0.0, 0.0);
    let mut with = adapter.renderer();
    let (world, hf, id) = soldier(dressed());
    let a = first_person(&mut with, &world, &hf, id, aim, look, camera);
    check_hands(&with, id, "aimed", false);
    let (cx, cy) = sight_point(&with, &world, &camera);
    assert!(
        (cx as f64 - f64::from(W) / 2.0).abs() <= 1.0
            && (cy as f64 - f64::from(H) / 2.0).abs() <= 1.0,
        "a settled aim draws the sight at the middle of the view, not ({cx}, {cy})"
    );
    let alone = weapon_alone(&adapter, aim, look, camera);
    save("fp-rifle-aimed-weapon-alone.png", &alone);
    let (changed, window) = differing_in(&a, &alone, cx, cy, SIGHT_WINDOW_PX);
    println!(
        "{changed} of {window} pixels within {SIGHT_WINDOW_PX} px of the sight differ from the picture without the body"
    );
    assert!(
        differing_pixels(&a, &alone) > 1000,
        "the viewer's body is not in the picture"
    );
    let q = id_picture(&adapter, aim, look, camera);
    save("fp-id-rifle-aimed.png", &q);
    let [body_px, gear_px, weapon_px, world_px, id_window] = ids_in(&q, cx, cy, SIGHT_WINDOW_PX);
    println!(
        "within {SIGHT_WINDOW_PX} px of the sight: {body_px} body, {gear_px} gear, {weapon_px} weapon, {world_px} world, of {id_window} pixels"
    );
    assert!(
        weapon_px > 0,
        "the weapon is not in the window round its own sight"
    );
    assert_eq!(
        body_px + gear_px,
        0,
        "{body_px} body and {gear_px} gear pixels within {SIGHT_WINDOW_PX} px of the sight"
    );
    // The same in the wider window, for the record (the support hand on the handguard).
    let wide = ids_in(&q, cx, cy, 2.0 * SIGHT_WINDOW_PX);
    println!(
        "within {} px: {} body, {} gear, {} weapon, {} world, of {}",
        2.0 * SIGHT_WINDOW_PX,
        wide[0],
        wide[1],
        wide[2],
        wide[3],
        wide[4]
    );
}

/// At the hip and lowered (a vault) the body and the gear together cover less than
/// [`COVER_MAX_SHARE`] of the frame: a first person a player can play. Measured on the id
/// pictures; printed for the aimed picture too.
#[test]
fn at_the_hip_and_lowered_the_body_and_the_gear_cover_less_than_a_share_of_the_frame() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let lowered = Held {
        lower: 1.0,
        ..Held::HIP
    };
    for (name, held, motion, camera) in [
        ("hip", Held::HIP, body(false, 0.0), eyes(0.0, 0.0)),
        ("lowered", lowered, body(false, 0.0), eyes(0.0, 0.0)),
        (
            "aimed",
            Held::settled(true),
            body(true, 0.0),
            eyes(0.0, 0.0),
        ),
    ] {
        let q = id_picture(&adapter, held, motion, camera);
        let (body_px, gear_px) = covered(&q);
        let all = f64::from(q.width * q.height);
        let share = (body_px + gear_px) as f64 / all;
        println!(
            "{name}: the body {:.2} %, the gear {:.2} %, together {:.2} % of the frame",
            100.0 * body_px as f64 / all,
            100.0 * gear_px as f64 / all,
            100.0 * share
        );
        assert!(
            share < COVER_MAX_SHARE,
            "{name}: the body and the gear cover {:.1} % of the frame",
            100.0 * share
        );
    }
}
