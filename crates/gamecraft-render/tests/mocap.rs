//! Retargeted motion capture drawn (`docs/design/mocap.md`): the mannequin with a clip list
//! beside it plays the walk retargeted from a BVH file in place of its own. The stills (four
//! moments of the cycle, a quarter apart, 1280x720) are the evidence, written under
//! `out/mocap-evidence/` (or `GAMECRAFT_OUT_DIR`). What is read is checked without a GPU in
//! `tests/skinned_parse.rs`; here the renderer's own picture is measured: the body swings
//! between the quarters and is back a cycle later, its lowest vertex never goes under the
//! ground, and its feet part in a stride. The test skips without an adapter (and fails with
//! `GAMECRAFT_REQUIRE_GPU=1`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]
mod common;

#[path = "../../gamecraft-project/tests/common/walk.rs"]
#[allow(dead_code)]
mod walk;

use common::skinned::*;
use gamecraft_project::retarget::LIST_SUFFIX;
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::{Camera, PictureRequest, WorldRenderer};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Advances the renderer's clock by `frames` steps of 1/60 s, drawing nothing
/// (`WorldRenderer::advance`).
fn step(r: &mut WorldRenderer, t: &mut f64, frames: usize) {
    for _ in 0..frames {
        *t += 1.0 / 60.0;
        r.advance(side(), *t).unwrap();
    }
}

/// A view from the side, from far through a narrow lens: the same framing as [`side`], but
/// the two feet, 24 cm apart in depth, stand within three pixels of the same ground row (a
/// wide lens nearby puts the far foot a dozen pixels higher, as if it floated).
fn far_side() -> Camera {
    Camera {
        position: [-14.0, 0.9, 0.0],
        target: [0.0, 0.9, 0.0],
        fov_y_deg: 15.9,
    }
}

/// A 1280x720 still of the body, written under `out/mocap-evidence/`.
fn still(r: &mut WorldRenderer, name: &str, t: f64) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR")
        .map_or_else(
            || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../out"),
            PathBuf::from,
        )
        .join("mocap-evidence");
    std::fs::create_dir_all(&dir).unwrap();
    let p = r
        .render(&PictureRequest {
            width: 1280,
            height: 720,
            camera: far_side(),
            time_s: t,
            shadow_filter: None,
            exposure: None,
        })
        .unwrap();
    let path = dir.join(name);
    std::fs::write(
        &path,
        gamecraft_render::encode_png(&p.rgba, p.width, p.height).unwrap(),
    )
    .unwrap();
    println!("wrote {}", path.display());
}

/// The mannequin with a clip list beside it walks the retargeted walk: its own `walk` gives
/// way to the clip retargeted from a BVH file of the same walk (1.2 m/s, a cycle of 1 s), and
/// the picture shows a stride. The stills are the evidence.
#[test]
fn a_body_plays_the_retargeted_walk() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    let bytes = body();
    let bvh = walk::bvh().into_bytes();
    let list = serde_json::to_vec(&serde_json::json!({
        "gamecraft_clips": 1,
        "clips": [{"name": "walk", "source": "walk.bvh"}],
    }))
    .unwrap();
    // What the host hands over: the model, the clip list beside it and the motion file the
    // list names, each by its path in the pack.
    r.provide_asset(BODY, bytes.clone());
    r.provide_asset("characters/walk.bvh", bvh.clone());
    r.provide_asset(&format!("{BODY}{LIST_SUFFIX}"), list.clone());
    let data = gamecraft_render::model::parse_with_clips(
        &bytes,
        &|path: &str| (path == "walk.bvh").then(|| bvh.clone()),
        &[],
        &[],
        None,
        Some(&list),
        &|_: &str| None,
    )
    .expect("the model reads");
    assert!(
        data.warnings.iter().all(|w| !w.contains("clip")),
        "nothing is said of the clip list: {:?}",
        data.warnings
    );
    let rig = data.rig.as_ref().expect("the body has a rig");
    let set = rig
        .locomotion
        .as_ref()
        .expect("the body has locomotion clips");
    let speed = f64::from(set.info("walk").and_then(|i| i.speed_mps).unwrap_or(0.0));
    assert!(
        (speed - walk::SPEED_MPS).abs() < 0.02,
        "the retargeted walk's speed, not the file's 1.6: {speed}"
    );

    let (mut world, hf) = flat();
    let id = add(&mut world, "Walker", BODY, true, [0.0; 3]);
    let (bare, _) = flat();
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    // The first picture differs from the next by one 8-bit step here and there: a warm-up.
    let _ = picture(&mut r, side(), 0.0);
    let said = r.sync(&world, Some(&hf));
    assert!(
        said.iter().all(|s| !s.contains("clip")),
        "nothing is said of the clip list: {said:?}"
    );
    let _ = picture(&mut r, side(), 0.0);
    let forward = gamecraft_math::yaw_forward(0.0);
    r.set_bodies(BTreeMap::from([(
        id,
        BodyMotion {
            velocity: [forward.x * speed, 0.0, forward.z * speed],
            ..BodyMotion::default()
        },
    )]));
    // Only a picture advances the animation: a frame a picture, at 60 a second.
    let mut t = 0.0;
    // The walk fades in over 0.2 s.
    step(&mut r, &mut t, 30);
    let mut palettes: Vec<Vec<glam::Mat4>> = Vec::new();
    let mut lowest = f32::INFINITY;
    let mut widest = 0.0_f32;
    for quarter in 0..5 {
        let palette = r.character_palette(id).expect("posed").to_vec();
        if quarter == 4 {
            // A cycle after the first moment: the body is where it was.
            let back = palettes_apart(&palettes[0], &palette);
            println!("the retargeted walk, a cycle on: {back:+.4}");
            assert!(back < 0.03, "a cycle on, the walk is elsewhere: {back}");
            break;
        }
        palettes.push(palette);
        lowest = lowest.min(lowest_vertex(&data, &palettes[quarter]));
        let feet = r.character_feet(id).expect("the feet of the picture");
        assert_eq!(feet.len(), 2, "{feet:?}");
        let apart = (feet[0].z - feet[1].z).abs();
        widest = widest.max(apart);
        still(&mut r, &format!("mocap-walk-{quarter}.png"), t);
        // The lowest vertex through the quarter: five samples, three frames apart (a quarter of
        // the cycle is 15 frames at 60 a second).
        for _ in 0..5 {
            step(&mut r, &mut t, 3);
            let mid = r.character_palette(id).expect("posed");
            lowest = lowest.min(lowest_vertex(&data, mid));
        }
    }
    for q in 0..4 {
        let next = palettes_apart(&palettes[q], &palettes[(q + 1) % 4]);
        println!("quarter {q} to {}: {next:+.4}", (q + 1) % 4);
        assert!(next > 0.03, "the body does not swing: {next}");
    }
    let half = palettes_apart(&palettes[0], &palettes[2]);
    println!(
        "the retargeted walk, half a cycle on: {half:+.4}; lowest vertex {lowest:+.4}; feet at most {widest:.3} m apart"
    );
    assert!(
        half > 0.08,
        "half a cycle on the legs have not changed places: {half}"
    );
    assert!(
        lowest > -0.015,
        "the walk puts the body under the ground: {lowest}"
    );
    assert!(widest > 0.2, "the feet never part in a stride: {widest}");
}
