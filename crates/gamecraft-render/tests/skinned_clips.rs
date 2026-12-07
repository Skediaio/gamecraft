//! The prone clips of a skinned body (`docs/design/characters.md`, *Drawing*): a prone body
//! plays the mannequin's own clips, `prone_idle` when it lies still (a breath: the palette
//! moves by millimetres) and `crawl` when it crawls (the palette swings as a gait does), and
//! its lowest vertex stays on the ground all through. The palettes the renderer hands over are
//! compared with each other, and the lowest vertex of the body is measured under them. The
//! stills (1280x720) are the evidence, written under `out/prone-clips-evidence/` (or
//! `GAMECRAFT_OUT_DIR`). The test skips without an adapter (and fails with
//! `GAMECRAFT_REQUIRE_GPU=1`).
//!
//! It is the slowest picture test of the workspace, so it has a test binary of its own (until
//! 2026-12-06 it was one of the 19 tests of `skinned.rs`): it steps the renderer's clock by
//! rendering (only a picture advances the animation: a picture at the same time moves
//! nothing), a frame per picture at 60 a second, to reach half a breath of a 4 s cycle and a
//! cycle and a half of the crawl: 366 pictures at 320x240 and four stills.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]
mod common;

use common::skinned::*;

use gamecraft_render::rig::BodyMotion;
use gamecraft_render::{PictureRequest, WorldRenderer};
use std::collections::BTreeMap;

/// A prone body plays the mannequin's own clips, and nothing is said of the file: still,
/// `prone_idle` (a breath: over half its cycle the palette changes by a few centimetres at
/// the most, never a crawl's reach, and the body stays on the ground); moving, `crawl` (half
/// a cycle on, the palette has changed by more than the breath, and the body stays on the
/// ground all through). The stills are the evidence.
#[test]
fn a_prone_body_plays_its_idle_and_crawls() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    let bytes = body();
    r.provide_asset(BODY, bytes.clone());
    let data = parse(&bytes);
    let rig = data.rig.as_ref().expect("the body has a rig");
    let set = rig
        .locomotion
        .as_ref()
        .expect("the body has locomotion clips");
    let clip = |name: &str| {
        set.clips()
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("the mannequin has `{name}`"))
    };
    let idle = clip("prone_idle");
    let crawl = clip("crawl");
    assert!(
        (f64::from(idle.duration) - 4.0).abs() < 1e-3,
        "{}",
        idle.duration
    );
    assert!(
        (f64::from(crawl.duration) - 2.0).abs() < 1e-3,
        "{}",
        crawl.duration
    );
    let (mut world, hf) = flat();
    let id = add(&mut world, "Lier", BODY, true, [0.0; 3]);
    let (bare, _) = flat();
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    let _ = picture(&mut r, side(), 0.0);
    // Nothing is said: the file has its prone clips (it said two fallbacks before
    // 2026-12-04).
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    let mut t = 0.0;
    let step = |r: &mut WorldRenderer, t: &mut f64, seconds: usize| {
        // The clock runs a frame at a time, as a window's does; nothing is drawn between the
        // pictures (`WorldRenderer::advance`), which on a software adapter cost seconds each.
        for _ in 0..seconds {
            *t += 1.0 / 60.0;
            r.advance(side(), *t).unwrap();
        }
    };
    let at = |r: &mut WorldRenderer, t: f64| {
        r.advance(side(), t).unwrap();
        r.character_palette(id).expect("posed").to_vec()
    };
    // The stills are drawn at the clock's own moment: a picture at the same time moves nothing.
    let still_of = |r: &mut WorldRenderer, name: &str, t: f64| {
        let p = r
            .render(&PictureRequest {
                width: 1280,
                height: 720,
                camera: side(),
                time_s: t,
                shadow_filter: None,
                exposure: None,
            })
            .unwrap();
        evidence(name, &p);
    };
    // Prone, still: the clips fade in over 0.2 s, then the idle breathes: half its 4 s cycle
    // on, the palette has moved by millimetres, not by a gait's swing.
    r.set_bodies(BTreeMap::from([(
        id,
        BodyMotion {
            upright: 0.2,
            ..BodyMotion::default()
        },
    )]));
    step(&mut r, &mut t, 30);
    let first = at(&mut r, t);
    still_of(&mut r, "prone-idle-0.png", t);
    step(&mut r, &mut t, 120);
    let still = at(&mut r, t);
    still_of(&mut r, "prone-idle-2.png", t);
    let breath = palettes_apart(&first, &still);
    println!("prone idle, half a breath apart: {breath:+.4}");
    assert!(breath > 1e-4, "the idle is still: nothing breathes");
    assert!(breath < 0.08, "the idle moves like a gait: {breath}");
    assert!(lowest_vertex(&data, &still) > -0.01, "under the ground");
    // Prone, crawling ahead at the clip's speed.
    let forward = gamecraft_math::yaw_forward(0.0);
    let crawl_speed = f64::from(
        set.info("crawl")
            .and_then(|info| info.speed_mps)
            .unwrap_or(0.32),
    );
    assert!((crawl_speed - 0.32).abs() < 1e-6, "{crawl_speed}");
    r.set_bodies(BTreeMap::from([(
        id,
        BodyMotion {
            upright: 0.2,
            velocity: [forward.x * crawl_speed, 0.0, forward.z * crawl_speed],
            ..BodyMotion::default()
        },
    )]));
    step(&mut r, &mut t, 30);
    let a = at(&mut r, t);
    still_of(&mut r, "crawl-0.png", t);
    let mut lowest_all = lowest_vertex(&data, &a);
    // A cycle is 2 s: every quarter of it the body is on the ground.
    for quarter in 1..=4 {
        step(&mut r, &mut t, 30);
        let low = lowest_vertex(&data, r.character_palette(id).expect("posed"));
        lowest_all = lowest_all.min(low);
        if quarter == 2 {
            still_of(&mut r, "crawl-1.png", t);
        }
    }
    let b = at(&mut r, t);
    let swung = palettes_apart(&a, &b);
    println!("crawl, a cycle apart: {swung:+.4}; lowest vertex {lowest_all:+.4}");
    // A cycle later the crawl is where it was (it loops); half a cycle it is not.
    step(&mut r, &mut t, 60);
    let half = at(&mut r, t);
    let reached = palettes_apart(&b, &half);
    println!("crawl, half a cycle on: {reached:+.4}");
    assert!(
        reached > 0.08,
        "the crawl moves the body less than a breath: {reached}"
    );
    assert!(swung < 0.02, "a cycle on the crawl is elsewhere: {swung}");
    assert!(
        lowest_all > -0.015,
        "the crawl puts the body under the ground: {lowest_all}"
    );
}
