//! The first person of a character away from the origin or turned (`docs/design/held-weapon.md`,
//! *The body in the first person*): the weapon is where the view drew it, the body poses for
//! that weapon with both hands on it and its eye on the sight line, wherever the character
//! stands and however it moves. Until 2026-12-06 (request 85) the weapon was handed to the
//! pose in the world's axes while the pose works in the model's, so a character away from the
//! origin or turned posed for a weapon as far off again: the arms stretched towards nothing,
//! and the weapon was drawn once more at the hand they ended on, across the view (a player at
//! a bridge end, 160 m from the origin, saw its stock fill the eye). The tests skip without a
//! GPU adapter and fail with `GAMECRAFT_REQUIRE_GPU=1`. The stills of every state are
//! `tests/first_person_stills.rs`; what the view leaves free is `tests/first_person_view.rs`.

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
use gamecraft_render::rig::BodyMotion;
use glam::DVec3;

const EYE_M: f64 = 1.65;

/// Wherever the soldier stands, aimed: the weapon it was drawn with is the held view's, to the
/// millimetre; both hands are on it; its eye is the camera's, and the sight is in the middle of
/// the view. The same walking. The places: the origin (as every other test has it), 2.5 m up
/// on a box, 160 m off at a bridge end's heading, and turned 90 degrees.
#[test]
fn a_first_person_is_right_wherever_the_soldier_stands() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let aimed = body(true, 0.0);
    let walking = BodyMotion {
        velocity: [0.0, 0.0, -1.6],
        ..aimed
    };
    for (name, at, yaw_deg, motion) in [
        ("origin", [0.0, 0.0, 0.0], 0.0, aimed),
        ("box", [0.0, 2.5, 0.0], 0.0, aimed),
        ("bridge-end", [96.0, 0.0, -131.0], 83.0, aimed),
        ("turned", [3.0, 0.0, 4.0], 90.0, aimed),
        ("bridge-end-walking", [96.0, 0.0, -131.0], 83.0, walking),
    ] {
        let mut r = adapter.renderer();
        let (mut world, hf, id) = soldier(dressed());
        world.place_entity(id, at, yaw_deg).unwrap();
        let camera = eyes_at(at, EYE_M, yaw_deg);
        let picture = first_person(&mut r, &world, &hf, id, Held::settled(true), motion, camera);
        save(&format!("fp-place-{name}.png"), &picture);
        let pose = r.hold_of(id).expect("the viewer's own pose is reported");
        let drawn = pose.weapon.as_dmat4();
        let held = r
            .held_frame()
            .expect("the weapon was drawn on the held frame");
        let (drawn_at, drawn_turn, _) = drawn.to_scale_rotation_translation();
        let (held_at, held_turn, _) = held.to_scale_rotation_translation();
        let apart = (drawn_at - held_at).length();
        let turned = drawn_turn.angle_between(held_turn).to_degrees();
        let eye = pose.report.eye.as_dvec3();
        let eye_apart = (eye - DVec3::from_array(camera.position)).length();
        let (cx, cy) = sight_point(&r, &world, &camera);
        println!(
            "{name}: the weapon as the body posed for it is {apart:.4} m and {turned:.4} degrees from where the view drew it; the hands miss the weapon by {:.3} and {:.3} m; the eye is {eye_apart:.4} m from the camera; the sight is drawn at ({cx}, {cy})",
            pose.report.right_miss_m, pose.report.left_miss_m
        );
        assert!(
            apart < 1e-3 && turned < 0.01,
            "{name}: the weapon the body posed for is {apart:.3} m and {turned:.2} degrees from where the view drew it"
        );
        assert!(
            pose.report.right_miss_m < 0.02
                && pose.report.left_miss_m < 0.02
                && pose.report.left_reached,
            "{name}: the hands are not on the weapon: {:?}",
            pose.report
        );
        assert!(
            eye_apart < 0.01,
            "{name}: the eye the weapon is aimed by is {eye_apart:.3} m from the camera"
        );
        assert!(
            (cx as f64 - f64::from(W) / 2.0).abs() <= 1.0
                && (cy as f64 - f64::from(H) / 2.0).abs() <= 1.0,
            "{name}: the sight is drawn at ({cx}, {cy}), not in the middle of the view"
        );
    }
}
