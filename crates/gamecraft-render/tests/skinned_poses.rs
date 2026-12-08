//! Skinned meshes drawn skinned, posed by a palette per instance (`docs/design/characters.md`,
//! *Drawing*): a skinned model without a pose draws in its bind pose, exactly as its rigid
//! twin (the plank; the mannequin with its clips taken out; a model that is no humanoid), a
//! character is posed from what the host hands over (it stands at ease, crouches, lies), it
//! plays its walk clip at a known frame and walks without a rebuild, and the character the
//! camera looks through keeps its body, drawn without its head. The proof is pictures compared
//! by pixel counts and palettes compared to the maths: the mannequin is a human body, and no
//! picture of it is written or opened here. The GPU tests skip without an adapter (and fail
//! with `GAMECRAFT_REQUIRE_GPU=1`). The models are built in the test, except the mannequin
//! (`examples/characters/mannequin.glb`, `tools/characters/mannequin.py`). The reader's own
//! tests are `tests/skinned_parse.rs`; gear and the prone clips are `tests/skinned_gear.rs`
//! and `tests/skinned_clips.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::disallowed_methods
)]
mod common;

use common::skinned::*;

use gamecraft_render::Camera;
use gamecraft_render::locomotion::LocomotionState;
use gamecraft_render::pose::Pose;
use gamecraft_render::rig::BodyMotion;
use gamecraft_world::Character;
use glam::Mat4;
use std::collections::BTreeMap;

/// A model whose skin is not the canonical skeleton's has no rig: the plank (skinned, with no
/// clips) keeps why in `rig_missing` and nothing is said of a static model that shows it.
#[test]
fn a_skinned_model_that_is_no_humanoid_has_no_rig() {
    let data = parse(&skinned_plank());
    assert!(data.rig.is_none());
    let why = data.rig_missing.as_deref().expect("said why");
    assert!(
        why.contains("no animation") || why.contains("canonical humanoid"),
        "{why}"
    );
    assert!(data.warnings.is_empty(), "{:?}", data.warnings);
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    r.provide_asset(PLANK, skinned_plank());
    let (mut world, hf) = flat();
    add(&mut world, "Plank", PLANK, false, [0.0; 3]);
    assert_eq!(
        r.sync(&world, Some(&hf)),
        Vec::<String>::new(),
        "a static plank needs no pose"
    );
}

/// The skinned plank draws as its rigid twin in the bind pose: two worlds, each with the plank
/// as a static model at the origin, give the same picture to within a handful of edge pixels. A
/// static model's skinned mesh is a part of its plain item, as a rigid one's is.
#[test]
fn a_skinned_plank_draws_as_its_rigid_twin() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    r.provide_asset(PLANK, skinned_plank());
    r.provide_asset(RIGID, rigid_plank());
    let (mut a, hf) = flat();
    add(&mut a, "Plank", PLANK, false, [0.0; 3]);
    let (mut b, _) = flat();
    add(&mut b, "Plank", RIGID, false, [0.0; 3]);
    assert_eq!(r.sync(&a, Some(&hf)), Vec::<String>::new());
    let skinned = picture(&mut r, above(), 0.0);
    let items = r.item_count();
    assert_eq!(
        r.skinned_items(),
        0,
        "a static model's skinned mesh is drawn in its bind pose by its plain item, with its \
         levels and its draw distance"
    );
    assert_eq!(r.sync(&b, Some(&hf)), Vec::<String>::new());
    let rigid = picture(&mut r, above(), 0.0);
    assert_eq!(r.item_count(), items, "the same number of items");
    assert_eq!(r.skinned_items(), 0, "the rigid twin's item is a plain one");
    let (bare, _) = flat();
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    let empty = picture(&mut r, above(), 0.0);
    let covered = differing(&skinned, &empty);
    let differs = differing(&skinned, &rigid);
    println!("plank: {covered} pixels covered, {differs} differ from the rigid twin");
    assert!(covered > 300, "the plank is in the picture: {covered}");
    assert!(
        differs <= covered / 100,
        "{covered} covered, {differs} differ from the rigid twin"
    );
}

/// A skinned model without a rig draws in its bind pose, exactly as its rigid twin: the
/// mannequin with its clips taken out (skinned, nothing to pose it with) against its rigid
/// twin, by pixel count (it is a human body: no picture of it is written or opened). With its
/// clips, the body is posed (it stands at ease, the arms hanging) and differs from the twin.
#[test]
fn the_mannequin_draws_as_its_rigid_twin_in_its_bind_pose() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    let bytes = body();
    r.provide_asset(BODY, bytes.clone());
    let still = "characters/mannequin-unposed.glb";
    r.provide_asset(still, without_animations(&bytes));
    let rigid = "characters/mannequin-rigid.glb";
    r.provide_asset(rigid, rigid_twin(&bytes));
    let (mut a, hf) = flat();
    add(&mut a, "Body", still, true, [0.0; 3]);
    let (mut b, _) = flat();
    add(&mut b, "Body", rigid, true, [0.0; 3]);
    let (mut c, _) = flat();
    add(&mut c, "Body", BODY, true, [0.0; 3]);
    assert_eq!(
        r.sync(&a, Some(&hf)),
        vec![format!(
            "Model `{still}`: a character wears it, but it is not posed: the file has no \
             animation, so no stance clips; it is drawn in its bind pose, whatever the \
             simulation has its body do"
        )]
    );
    let unposed = picture(&mut r, front(), 0.0);
    let items = r.item_count();
    assert_eq!(r.skinned_items(), 1, "the body's one item is skinned");
    assert_eq!(r.sync(&b, Some(&hf)), Vec::<String>::new());
    let twin = picture(&mut r, front(), 0.0);
    assert_eq!(r.item_count(), items);
    assert_eq!(r.skinned_items(), 0);
    assert_eq!(r.sync(&c, Some(&hf)), body_problems());
    let posed = picture(&mut r, front(), 0.0);
    assert_eq!(r.skinned_items(), 1);
    let (bare, _) = flat();
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    let empty = picture(&mut r, front(), 0.0);
    let covered = differing(&unposed, &empty);
    let differs = differing(&unposed, &twin);
    let moved = differing(&posed, &twin);
    println!(
        "mannequin: {covered} pixels covered, {differs} differ from the rigid twin in the bind \
         pose, {moved} once it stands at ease"
    );
    assert!(covered > 1500, "the body is in the picture: {covered}");
    assert!(
        differs <= covered / 25,
        "{covered} covered, {differs} differ from the rigid twin in the bind pose"
    );
    assert!(moved > covered / 4, "posed, the arms hang: {moved}");
}

/// A character with a skinned model walks without a rebuild: its skinned item follows, the
/// picture shows the body where it went, and no palette problem is said.
#[test]
fn a_skinned_character_walks_without_a_rebuild() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    r.provide_asset(BODY, body());
    let (mut world, hf) = flat();
    let walker = add(&mut world, "Walker", BODY, true, [0.0; 3]);
    assert_eq!(r.sync(&world, Some(&hf)), body_problems());
    let ground = r.item_count();
    let rebuilds = r.rebuild_count();
    let at = |x: f64| Camera {
        position: [x - 1.6, 1.3, -2.4],
        target: [x, 0.9, 0.0],
        fov_y_deg: 60.0,
    };
    for step in 1..=10 {
        let e = world.entity_mut(walker).unwrap();
        e.position = [f64::from(step), 0.0, 0.0];
        e.rotation_y_deg = 25.0;
        assert_eq!(r.sync(&world, Some(&hf)), body_problems());
    }
    assert_eq!(r.rebuild_count(), rebuilds, "walking is no rebuild");
    assert_eq!(r.item_count(), ground, "the same items");
    assert_eq!(r.skinned_items(), 1);
    let there = picture(&mut r, at(10.0), 0.0);
    let away = picture(&mut r, at(0.0), 0.0);
    let moved = differing(&there, &away);
    assert!(
        moved > 2000,
        "the body is where the character went: {moved} pixels differ between the two places"
    );
    let stats = r.count_models(&at(10.0), 4.0 / 3.0);
    let body = stats
        .iter()
        .find(|m| m.asset == BODY)
        .expect("the body's row");
    assert_eq!(body.instances, 1);
    assert_eq!(body.drawn, 1);
}

/// A character in the mannequin is posed from what the host hands over: nothing handed over,
/// it stands at ease (`idle`) with the palette the CPU maths gives, to the bit; told its body
/// crouches, it is drawn lower after the crossfade; told it lies, it is drawn long and flat.
/// The top of what is drawn is where the maths puts the top of the head.
#[test]
fn a_character_is_drawn_in_the_stance_of_its_body() {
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
    let (mut world, hf) = flat();
    let id = add(&mut world, "Body", BODY, true, [0.0; 3]);
    let (bare, _) = flat();
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    let empty = picture(&mut r, side(), 0.0);
    assert_eq!(r.sync(&world, Some(&hf)), body_problems());
    // What the renderer hands VisionCraft is what the maths gives: a fresh state's first step
    // enters the idle without a fade, at its first key.
    let standing = picture(&mut r, side(), 0.0);
    let palette = r.character_palette(id).expect("the body is posed").to_vec();
    assert_eq!(palette.len(), 74, "a palette the size of the skin");
    assert!(palette.iter().all(|m| m.is_finite()));
    let mut expected = LocomotionState::default();
    let mut shown = expected.step(
        set,
        &rig.skeleton,
        &BodyMotion::default().motion(&Character::default(), 0.0),
        0.0,
    );
    assert_eq!(palette, shown.drawn.palette(&rig.skeleton));
    let stand = Mask::of(&standing, &empty, ground_row() - 6).expect("the body is in the picture");
    println!(
        "standing: {stand:?} ({} x {})",
        stand.width(),
        stand.height()
    );
    assert!(stand.pixels > 1000, "{stand:?}");
    // The ground behind the body, shaded by it, is in the picture below the hips: the width
    // is taken over the head and the torso.
    let torso = Mask::width_over(&standing, &empty, stand.y0..stand.y0 + 50);
    println!("standing: torso {} px wide, {} tall", torso, stand.height());
    assert!(
        stand.height() > 3 * torso,
        "standing is tall and thin from the side: {torso} x {}",
        stand.height()
    );
    // The top of the head as the maths has it, over the feet at the origin, lands on the top
    // row of the body in the picture.
    let top = shown
        .drawn
        .head_top(&rig.skeleton)
        .expect("the head's top")
        .to_array();
    let (_, y) = pixel(&side(), [top[0] as f64, top[1] as f64, top[2] as f64]);
    println!("head top at {top:?}, row {y}, drawn from row {}", stand.y0);
    assert!(
        (y - stand.y0 as f64).abs() <= 4.0,
        "the top of the head is drawn at row {}, the maths puts it at {y}",
        stand.y0
    );

    // Crouched: the middle crouch of the ladder. Three pictures 0.1 s apart carry the
    // crossfade to its end; the same steps on a fresh state give the expected palette.
    let crouching = posed(0.55, 0.0);
    r.set_bodies(BTreeMap::from([(id, crouching)]));
    let mut expected = LocomotionState::default();
    let mut crouched = None;
    for k in 1..=4 {
        // The clock runs without drawing; the last of the four poses is drawn.
        if k < 4 {
            r.advance(side(), 0.1 * f64::from(k)).unwrap();
        } else {
            crouched = Some(picture(&mut r, side(), 0.1 * f64::from(k)));
        }
        shown = expected.step(
            set,
            &rig.skeleton,
            &crouching.motion(&Character::default(), 0.0),
            0.1,
        );
    }
    let crouched = crouched.expect("drawn at the fourth step");
    let palette = r.character_palette(id).expect("posed").to_vec();
    assert_eq!(
        palette,
        shown.drawn.palette(&rig.skeleton),
        "crouched, to the bit"
    );
    let crouch = Mask::of(&crouched, &empty, ground_row() - 6).expect("drawn");
    println!(
        "crouched: {crouch:?} ({} x {})",
        crouch.width(),
        crouch.height()
    );
    assert!(
        crouch.height() * 10 < stand.height() * 7,
        "crouched is lower: {} against {}",
        crouch.height(),
        stand.height()
    );
    // (From the side a crouch is as deep as it is tall: the knees forward, the torso over
    // them; only its height tells it from standing here.)
    let top = f64::from(
        shown
            .drawn
            .head_top(&rig.skeleton)
            .expect("the head's top")
            .y,
    );
    assert!(
        (top - 0.55 * 1.8).abs() < 0.04,
        "the head at 0.55 of 1.8 m: {top}"
    );

    // Prone, up on the elbows: no prone clips, so the stance pose plays, still; the body lies
    // along the facing, long and flat from the side.
    let lying = posed(0.2, 1.2);
    r.set_bodies(BTreeMap::from([(id, lying)]));
    let mut expected = LocomotionState::default();
    let mut drawn = None;
    for k in 1..=4 {
        if k < 4 {
            r.advance(side(), 0.4 + 0.1 * f64::from(k)).unwrap();
        } else {
            drawn = Some(picture(&mut r, side(), 0.4 + 0.1 * f64::from(k)));
        }
        shown = expected.step(
            set,
            &rig.skeleton,
            &lying.motion(&Character::default(), 0.0),
            0.1,
        );
    }
    let prone = Mask::of(
        &drawn.expect("drawn at the fourth step"),
        &empty,
        ground_row() - 6,
    )
    .expect("drawn");
    assert_eq!(
        r.character_palette(id).expect("posed"),
        shown.drawn.palette(&rig.skeleton)
    );
    println!("prone: {prone:?} ({} x {})", prone.width(), prone.height());
    assert!(
        prone.height() * 10 < stand.height() * 4,
        "prone is flat: {} against {}",
        prone.height(),
        stand.height()
    );
    assert!(
        prone.width() > 2 * prone.height(),
        "prone is long and flat from the side: {} x {}",
        prone.width(),
        prone.height()
    );
    // Handed nothing again, it stands at ease again (the breath goes on: a few pixels).
    r.set_bodies(BTreeMap::new());
    for k in 1..=3 {
        r.advance(side(), 0.8 + 0.1 * f64::from(k)).unwrap();
    }
    let again = picture(&mut r, side(), 1.2);
    // (The breath and the sway of the idle go on: the odd edge pixel differs, the stance is
    // the same.)
    let risen = Mask::of(&again, &empty, ground_row() - 6).expect("drawn");
    assert!(
        (risen.y0 as i64 - stand.y0 as i64).abs() <= 5
            && (risen.height() as i64 - stand.height() as i64).abs() <= 5,
        "standing again: {risen:?} against {stand:?}"
    );
}

/// A character told its body walks plays the `walk` clip: at a known frame the palette the
/// renderer hands over is the clip's pose under the posture, as the maths gives it; the
/// lowest vertex of the body under that palette is on the ground, and the top of the head is
/// drawn where the maths puts it.
#[test]
fn a_walking_character_plays_the_walk_clip() {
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
    let walk = set
        .clips()
        .iter()
        .find(|c| c.name == "walk")
        .expect("the walk clip");
    let period = f64::from(walk.duration);
    assert!(
        (period - 0.9375).abs() < 1e-4,
        "the walk cycle {period} s: two steps of 0.75 m at 1.6 m/s"
    );
    let (mut world, hf) = flat();
    let id = add(&mut world, "Walker", BODY, true, [0.0; 3]);
    let (bare, _) = flat();
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    let empty = picture(&mut r, side(), 0.0);
    assert_eq!(r.sync(&world, Some(&hf)), body_problems());
    // Walking ahead at the clip's own speed: the body faces -Z at yaw 0.
    let forward = gamecraft_math::yaw_forward(0.0);
    let walking = BodyMotion {
        velocity: [forward.x * 1.6, 0.0, forward.z * 1.6],
        ..BodyMotion::default()
    };
    let motion = walking.motion(&Character::default(), 0.0);
    assert!((motion.speed_mps - 1.6).abs() < 1e-5 && motion.move_dir_deg.abs() < 1e-4);
    r.set_bodies(BTreeMap::from([(id, walking)]));
    // Sixteen frames at 60 a second: the first enters the walk without advancing its clock,
    // the other fifteen run it to 0.25 s (phase 4/15 of the 0.9375 s cycle: the left foot in
    // its stance, the right one in the air).
    let frames = 16;
    // The sixteen steps are run without drawing (`WorldRenderer::advance`); the picture is
    // taken at the last one's moment (a picture at the time of the last step moves nothing).
    // Until 2026-12-07 they were sixteen pictures, fifteen of them thrown away.
    for k in 1..frames {
        r.advance(side(), f64::from(k) / 60.0).unwrap();
    }
    r.advance(side(), f64::from(frames) / 60.0).unwrap();
    let shown = picture(&mut r, side(), f64::from(frames) / 60.0);
    let palette = r.character_palette(id).expect("posed").to_vec();
    assert_eq!(palette.len(), 74);
    let t = 0.25;
    let expected = rig
        .skeleton
        .in_posture(&Pose::from_clip(&rig.skeleton.rig, walk, t), &motion)
        .palette(&rig.skeleton);
    for (a, b) in palette.iter().zip(&expected) {
        let d = (*a - *b).to_cols_array();
        assert!(
            d.iter().all(|x| x.abs() < 2e-4),
            "the palette at 0.25 s of the walk: {d:?}"
        );
    }
    // The lowest vertex of the body under the palette handed over: on the ground.
    let prim = &data.prims[0];
    let mut lowest = f32::INFINITY;
    for ((p, j), w) in prim
        .positions
        .iter()
        .zip(prim.joints.iter())
        .zip(prim.weights.iter())
    {
        let v = glam::Vec4::new(p[0], p[1], p[2], 1.0);
        let mut sum = glam::Vec4::ZERO;
        for k in 0..4 {
            let m = palette
                .get(usize::from(j[k]))
                .copied()
                .unwrap_or(Mat4::IDENTITY);
            sum += m * v * w[k];
        }
        lowest = lowest.min(sum.y / sum.w);
    }
    println!("walking at phase 4/15 (0.25 s): lowest vertex {lowest:+.4} m");
    assert!(
        lowest > -0.005 && lowest < 0.01,
        "the feet on the ground: {lowest}"
    );
    // The top of the head in the picture is where the maths puts it.
    let mask = Mask::of(&shown, &empty, ground_row() - 6).expect("drawn");
    let top = rig
        .skeleton
        .in_posture(&Pose::from_clip(&rig.skeleton.rig, walk, t), &motion)
        .head_top(&rig.skeleton)
        .expect("the head's top");
    let (_, y) = pixel(&side(), [top.x as f64, top.y as f64, top.z as f64]);
    println!(
        "walk: mask {mask:?} ({} x {}), head top {top:?} at row {y}",
        mask.width(),
        mask.height()
    );
    assert!(
        (y - mask.y0 as f64).abs() <= 4.0,
        "row {} against {y}",
        mask.y0
    );
}

/// The character the camera looks through keeps its body in its skinned item, drawn without
/// its head and neck (`characters.md`, since 2026-12-04; before, it was left out): both bodies
/// are instances, the viewer's head is not in the picture, and nothing is said.
#[test]
fn a_hidden_character_is_drawn_without_its_head() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    r.provide_asset(BODY, body());
    let (mut world, hf) = flat();
    let player = add(&mut world, "Player", BODY, true, [0.0; 3]);
    add(&mut world, "Other", BODY, true, [3.0, 0.0, 0.0]);
    assert_eq!(r.sync(&world, Some(&hf)), body_problems());
    r.set_hidden_character(Some(player));
    assert_eq!(r.sync(&world, Some(&hf)), body_problems());
    let camera = front();
    let through = picture(&mut r, camera, 0.0);
    let stats = r.count_models(&camera, 4.0 / 3.0);
    let body = stats
        .iter()
        .find(|m| m.asset == BODY)
        .expect("the body's row");
    assert_eq!(
        body.instances, 2,
        "the viewer's body stays an instance, its head shrunk away"
    );
    r.set_hidden_character(None);
    assert_eq!(r.sync(&world, Some(&hf)), body_problems());
    let both = picture(&mut r, camera, 0.0);
    let stats = r.count_models(&camera, 4.0 / 3.0);
    assert_eq!(stats.iter().find(|m| m.asset == BODY).unwrap().instances, 2);
    let head = differing(&through, &both);
    println!("the viewer's head: {head} pixels differ");
    assert!(
        head > 200,
        "the player's head is in the picture again: {head} pixels"
    );
}
