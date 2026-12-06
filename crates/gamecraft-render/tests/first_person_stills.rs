//! The first person stills, 1280x720 (`docs/design/held-weapon.md`, *The body in the first
//! person*): the mannequin with the example weapon in its right hand, seen through its own
//! eyes, with both hands on the weapon: at the hip, aimed, lowered (a vault), and the look
//! down at the chest. Aimed, the body's right eye as drawn is the camera. Each still is written
//! beside a picture of the same view with the body, the gear and the weapon in id colours.
//! They go to `out/arms-evidence/` (or `GAMECRAFT_OUT_DIR`). The tests skip without a GPU
//! adapter and fail with `GAMECRAFT_REQUIRE_GPU=1`. The viewer's own body is
//! `tests/first_person_body.rs`; what the view leaves free is `tests/first_person_view.rs`.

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

use gamecraft_render::Camera;
use gamecraft_render::held::Held;
use gamecraft_render::rig::BodyMotion;
use glam::DVec3;

/// The stills, 1280x720: the rifle at the hip, aimed, lowered (a vault), with gloves, and
/// the look down at the chest; both hands on the weapon in each (lowered by a vault, the
/// support hand within 2 cm: the weapon is out of the view). Aimed, the eye the renderer
/// reports for the body is the camera. Each still has its id picture beside it
/// (`fp-id-rifle-*.png`): the body magenta, the gear green, the weapon orange.
#[test]
fn the_first_person_stills() {
    let Some((_gpu, adapter)) = gpu() else {
        return;
    };
    let mut r = adapter.renderer();
    let (world, hf, id) = soldier(dressed());
    let mut stills: Vec<(&str, Held, BodyMotion, Camera)> = Vec::new();
    for (name, held) in [
        ("hip", Held::HIP),
        ("aimed", Held::settled(true)),
        (
            "lowered",
            Held {
                lower: 1.0,
                ..Held::HIP
            },
        ),
    ] {
        stills.push((name, held, body(held.aim > 0.5, 0.0), eyes(0.0, 0.0)));
    }
    stills.push((
        "aimed-look-down",
        Held::settled(true),
        body(true, -60.0),
        eyes(-60.0, 0.0),
    ));
    stills.push(("look-down", Held::HIP, body(false, -60.0), eyes(-60.0, 0.0)));
    for (name, held, motion, camera) in &stills {
        let p = first_person(&mut r, &world, &hf, id, *held, *motion, *camera);
        check_hands(&r, id, name, held.lower > 0.5);
        let still = if *name == "look-down" {
            "fp-look-down.png".to_string()
        } else {
            format!("fp-rifle-{name}.png")
        };
        save(&still, &p);
        if held.aim > 0.5 {
            // The eye of the body as it was drawn is the camera ([`WorldRenderer::hold_of`]).
            let eye = r.hold_of(id).unwrap().report.eye;
            let off = (DVec3::from(eye) - DVec3::from(camera.position)).length();
            let report = r.hold_of(id).unwrap().report;
            println!(
                "{name}: the body's right eye as drawn {eye:?}, {off:.4} m from the camera; the body moved {:.3} m for it, the butt {:.3} m from the pocket",
                report.eye_shift_m,
                report.butt_miss_m.unwrap_or(0.0)
            );
            assert!(
                off < 0.002,
                "{name}: the right eye is {off:.3} m from the camera"
            );
        }
        let q = id_picture(&adapter, *held, *motion, *camera);
        let (body_px, gear_px) = covered(&q);
        let all = f64::from(q.width * q.height);
        println!(
            "{name}: the body covers {:.1} % of the frame, the gear {:.1} %, together {:.1} %",
            100.0 * body_px as f64 / all,
            100.0 * gear_px as f64 / all,
            100.0 * (body_px + gear_px) as f64 / all
        );
        save(&still.replace("fp-", "fp-id-"), &q);
    }
}
