//! What a character down and alive looks like, and getting up
//! (`gamecraft_render::downpose`; `docs/design/animation.md`, *Down and alive, and getting
//! up*). Without a GPU: the chooser, the breath, the small movements, the getting up and their
//! numbers, on mannequins built in code and on the engine's own mannequin
//! (`examples/characters/mannequin.glb`). Drawn (a GPU; the test skips without an adapter and
//! fails with `GAMECRAFT_REQUIRE_GPU=1`): a dead body lies still though its model's prone
//! idle is animated, a body down and alive at the bottom of a breath with nothing else to move
//! is the same pose to the bit and at the top its shoulder line has risen, and a revived body
//! is between lying and standing three quarters of a second after it came up. The stills are
//! `down-dead.png`, `down-alive-breath-bottom.png`, `down-alive-breath-top.png` and
//! `down-get-up-halfway.png`, written under `GAMECRAFT_OUT_DIR/down-pose/` when a folder is
//! named.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
mod common;

use common::skinned::{BODY, add, body, body_problems, differing, flat, gpu};
use common::{bits, clips, rig, skeleton, stance_clips};
use gamecraft_render::downpose::{
    BREATH_HZ, BREATH_RISE_M, FIDGET_PERIOD_S, FIDGET_S, Fidget, GET_UP_S, Life, Lying, Part,
    Showing, breath, fidget, get_up_share, phase,
};
use gamecraft_render::keyframes::Trs;
use gamecraft_render::model::{self, ModelData};
use gamecraft_render::pose::{Motion, Skeleton, StanceClips, StancePose};
use gamecraft_render::rig::BodyMotion;
use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer};
use gamecraft_sim::DT;
use gamecraft_world::{Component, EntityId, Health, World};
use glam::{DMat4, DQuat, DVec3, Mat4, Vec3};
use std::f64::consts::FRAC_PI_2;

fn repo(path: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

fn near(a: f32, b: f32, tolerance: f32, what: &str) {
    assert!(
        (a - b).abs() <= tolerance,
        "{what}: {a} against {b} (tolerance {tolerance})"
    );
}

/// The engine's mannequin, as the renderer reads it: its skeleton and its stance clips.
fn mannequin() -> (Skeleton, StanceClips) {
    let bytes = std::fs::read(repo("examples/characters/mannequin.glb")).unwrap();
    let data: ModelData = model::parse(&bytes, &|_: &str| None).expect("the mannequin reads");
    let rig = data.rig.as_ref().expect("the mannequin is a rig");
    (rig.skeleton.clone(), rig.stance.clone())
}

/// A body as the simulation has it down: at its lowest, its head end well ahead of its feet,
/// on the ground.
fn down_motion() -> Motion {
    Motion {
        upright: 0.0,
        reach_m: 1.5,
        grounded: true,
        ..Motion::default()
    }
}

/// Where the renderer draws a body of radius `radius_m` that is down at the origin, facing
/// north: rolled on to its left side (its right towards the sky, its belly to the east), its
/// axis lifted off the ground; its head is ahead of its feet, where it faced.
fn lying_instance(radius_m: f64) -> Mat4 {
    DMat4::from_scale_rotation_translation(
        DVec3::splat(1.0),
        DQuat::from_rotation_z(FRAC_PI_2),
        DVec3::new(0.0, radius_m, 0.0),
    )
    .as_mat4()
}

/// Where a joint of a pose is in the world, drawn by an item at `instance`: the origin of its
/// node.
fn joint_world(sk: &Skeleton, instance: Mat4, pose: &StancePose, joint: usize) -> Vec3 {
    let globals = pose.pose.globals(&sk.rig);
    let node = sk.joints[joint].node;
    (instance * pose.fit * globals[node]).transform_point3(Vec3::ZERO)
}

fn joint_at(sk: &Skeleton, pose: &StancePose, name: &str) -> Vec3 {
    pose.joint_position(sk, sk.joint(name).unwrap()).unwrap()
}

/// A vector as its bits, to compare two exactly.
fn bits_of(v: Vec3) -> [u32; 3] {
    v.to_array().map(f32::to_bits)
}

/// The first moment after two and a half seconds at which the body `id` is at the bottom of a
/// breath with nothing else to move, and the top of the breath before it, two seconds earlier
/// (when it moves nothing either): (the top, the bottom).
fn breath_moments(id: EntityId) -> (f64, f64) {
    let p = phase(id);
    (1u64..400)
        .find_map(|n| {
            let bottom = (n as f64 - p) / BREATH_HZ;
            let top = bottom - 0.5 / BREATH_HZ;
            (bottom > 2.5 && fidget(id, bottom).amount == 0.0 && fidget(id, top).amount == 0.0)
                .then_some((top, bottom))
        })
        .unwrap()
}

// ---- The chooser and the numbers ----------------------------------------------------------------

#[test]
fn the_chooser_breathes_a_body_down_and_alive_stills_a_dead_one_and_stands_one_up_again_up() {
    assert_eq!(Life::default(), Life::Up);
    assert_eq!(Life::Up.shows(false), Showing::AsItIs);
    assert_eq!(Life::of(false, false, None).shows(false), Showing::AsItIs);
    assert!(!Life::Up.breathes());

    // Down and alive: it breathes where it lies.
    let alive = Life::of(true, true, None);
    assert_eq!(alive, Life::DownAlive);
    assert!(alive.breathes());
    assert_eq!(alive.shows(true), Showing::Breathes);

    // Down and dead: none of it. A world without the block says nothing of it, and one it
    // shows down is dead all the same.
    assert_eq!(Life::of(false, true, None), Life::Dead);
    assert!(!Life::Dead.breathes());
    assert_eq!(Life::Dead.shows(true), Showing::AsItIs);
    assert_eq!(Life::Up.shows(true), Showing::AsItIs);

    // Up again from lying down and alive: it gets up, from the simulation's tick.
    let up = Life::of(false, false, Some(361));
    assert_eq!(
        up,
        Life::GettingUp {
            since_s: 361.0 * DT
        }
    );
    assert_eq!(up.shows(false), Showing::Rises);

    // The world's word stands over a record that disagrees with it. A revive done in the tick
    // it went down (the world still shows it down): it lies, and does not rise through the
    // ground. One shown up does not breathe, though the record still says down and alive.
    assert_eq!(up.shows(true), Showing::AsItIs);
    assert_eq!(Life::DownAlive.shows(false), Showing::AsItIs);
    assert_eq!(Life::of(true, true, Some(361)), Life::DownAlive);
}

#[test]
fn the_get_up_goes_from_0_to_1_over_its_time_eased_in_and_out() {
    let since = 361.0 * DT;
    assert_eq!(get_up_share(since, since - 1.0), 0.0);
    assert_eq!(get_up_share(since, since), 0.0);
    assert_eq!(GET_UP_S, 1.5);
    near(
        get_up_share(since, since + GET_UP_S),
        1.0,
        1.0e-6,
        "up after its time",
    );
    near(
        get_up_share(since, since + 60.0),
        1.0,
        1.0e-6,
        "up a minute later",
    );
    // Halfway at half the time, a quarter of the way at a quarter of it: eased at both ends.
    near(
        get_up_share(since, since + 0.5 * GET_UP_S),
        0.5,
        1.0e-6,
        "halfway",
    );
    near(
        get_up_share(since, since + 0.25 * GET_UP_S),
        0.15625,
        1.0e-6,
        "a quarter of the way",
    );
    near(
        get_up_share(since, since + 0.75 * GET_UP_S),
        0.84375,
        1.0e-6,
        "three quarters of the way",
    );
    // Never back, never past 1.
    let mut before = 0.0f32;
    for i in 0..=30 {
        let share = get_up_share(since, since + GET_UP_S * f64::from(i) / 30.0);
        assert!((0.0..=1.0).contains(&share), "{share}");
        assert!(share >= before, "{share} after {before}");
        before = share;
    }
    // A time that is not a number is up: nothing waits on it.
    assert_eq!(get_up_share(f64::NAN, 10.0), 1.0);
    assert_eq!(get_up_share(10.0, f64::NAN), 1.0);
    assert_eq!(get_up_share(f64::INFINITY, 10.0), 1.0);
    assert_eq!(get_up_share(10.0, f64::INFINITY), 1.0);
    assert_eq!(get_up_share(f64::NEG_INFINITY, 10.0), 1.0);
}

#[test]
fn the_breath_is_fifteen_a_minute_from_the_bottom_to_the_top_and_bodies_do_not_breathe_as_one() {
    assert!((BREATH_HZ - 0.25).abs() < 1.0e-9, "{BREATH_HZ}");
    assert_eq!(breath(f64::NAN, 0.3), 0.0);
    assert_eq!(breath(1.0, f64::NAN), 0.0);
    let id = EntityId(7);
    let p = phase(id);
    assert!((0.0..=1.0).contains(&p), "{p}");
    // The bottom of a breath where its cycle starts, the top half a breath later, the bottom a
    // breath after the first.
    let bottom = (1.0 - p) / BREATH_HZ;
    let top = bottom + 0.5 / BREATH_HZ;
    near(breath(bottom, p), 0.0, 1.0e-5, "the bottom");
    near(breath(top, p), 1.0, 1.0e-5, "the top");
    near(
        breath(top + 1.0 / BREATH_HZ, p),
        1.0,
        1.0e-4,
        "the top a breath later",
    );
    near(
        breath(bottom + 1.0 / BREATH_HZ, p),
        0.0,
        1.0e-5,
        "the bottom a breath later",
    );
    // Never out of its range, at any time.
    for t in [-1.0e6, -3.3, 0.0, 0.37, 99.9, 1.0e9, 7.7e12] {
        let b = breath(t, p);
        assert!((0.0..=1.0).contains(&b), "{t}: {b}");
    }
    // Two bodies down together do not breathe as one: where each starts is its own.
    let mine = phase(EntityId(1));
    assert!(
        (2u64..40)
            .map(EntityId)
            .any(|other| (phase(other) - mine).abs() > 0.2),
        "every body starts its breath at the same point"
    );
}

#[test]
fn the_small_movements_come_from_the_id_and_the_time_once_every_period() {
    let id = EntityId(3);
    assert_eq!(fidget(id, f64::NAN), Fidget::NONE);
    assert_eq!(fidget(id, f64::INFINITY), Fidget::NONE);
    assert_eq!(fidget(id, f64::NEG_INFINITY), Fidget::NONE);
    // Over twenty periods it moves for twenty movements' worth of seconds, no more.
    let mut moving = 0.0f64;
    let steps = (20.0 * FIDGET_PERIOD_S * 60.0) as u64;
    for step in 0..steps {
        let t = step as f64 / 60.0;
        let f = fidget(id, t);
        assert!(f.amount.is_finite() && f.amount.abs() <= 1.0, "{t}: {f:?}");
        if f.amount != 0.0 {
            moving += 1.0 / 60.0;
        }
    }
    // (A movement that begins between two samples counts one sample more: a sixtieth of a
    // second each.)
    let wanted = 20.0 * FIDGET_S;
    assert!(
        moving <= wanted + 0.4,
        "no more than one movement a period: {moving} s of {wanted}"
    );
    assert!(
        moving >= wanted - 0.1,
        "one movement every period: {moving} s of {wanted}"
    );
    // The same body at the same time makes the same movement; two bodies do not move as one.
    for t in [0.25, 3.0, 7.5, 100.25, 1.0e6 + 0.5, 1.0e12 + 0.25] {
        assert_eq!(fidget(id, t), fidget(id, t), "{t}");
    }
    assert!(
        (0..700).step_by(7).any(|s| {
            fidget(EntityId(3), s as f64 / 10.0) != fidget(EntityId(4), s as f64 / 10.0)
        }),
        "two bodies down together move as one"
    );
    // A movement rises and falls smoothly: it never jumps.
    let mut steepest = 0.0f32;
    for step in 0..(FIDGET_PERIOD_S * 2000.0) as u64 {
        let t = step as f64 / 1000.0;
        steepest = steepest.max((fidget(id, t).amount - fidget(id, t + 0.001).amount).abs());
    }
    assert!(
        steepest < 0.01,
        "a movement is smooth: {steepest} in a thousandth of a second"
    );
    // Times far out are a movement or none, never a panic.
    for t in [-5.0, -1.0e300, 1.0e300, f64::MAX, f64::MIN] {
        let f = fidget(id, t);
        assert!(f.amount.is_finite(), "{t}: {f:?}");
    }
}

// ---- The pose, on the skeleton ------------------------------------------------------------------

/// What a breath at its top does to a body lying in the stance `stance` under `motion`: the
/// shoulder line's base (the joint `moves.0`) moves [`BREATH_RISE_M`] towards the body's
/// right (the side that faces the sky where it lies), the joint `moves.1`, further from the
/// turn, further the same way; the joint of the turn, `turn`, stays where it is, and every
/// joint in `below` not at all, to the bit.
fn breathes_as_it_should(
    sk: &Skeleton,
    stance: &StanceClips,
    motion: &Motion,
    moves: (&str, &str),
    turn: &str,
    below: &[&str],
    what: &str,
) {
    let lying = sk.stance(stance, motion);
    // A body at the top of a breath when nothing else moves.
    let id = (1u64..200)
        .map(EntityId)
        .find(|id| {
            let (_, bottom) = breath_moments(*id);
            fidget(*id, bottom + 0.5 / BREATH_HZ).amount == 0.0
        })
        .unwrap();
    let (top, bottom) = breath_moments(id);
    let top = top + 1.0 / BREATH_HZ;
    near(breath(top, phase(id)), 1.0, 1.0e-5, "the top");

    let mut drawn = lying.clone();
    assert!(
        sk.breathes(&mut drawn, motion, id, top),
        "{what}: it breathes"
    );
    assert!(drawn.fit.is_finite(), "{what}: the fit");
    for (j, m) in drawn.palette(sk).iter().enumerate() {
        assert!(m.is_finite(), "{what}: joint {j}");
    }
    let (chest, head) = moves;
    let before = joint_at(sk, &lying, chest);
    let after = joint_at(sk, &drawn, chest);
    let rise = after - before;
    near(
        rise.length(),
        BREATH_RISE_M,
        2.0e-3,
        "{what}: the shoulder line's base",
    );
    assert!(
        rise.x > 0.8 * rise.length() && rise.y.abs() < 0.3 * BREATH_RISE_M,
        "{what}: towards the body's right, which is up where it lies: {before:?} -> {after:?}"
    );
    // The head is further from the turn: it moves further, the same way.
    let head_before = joint_at(sk, &lying, head);
    let head_after = joint_at(sk, &drawn, head);
    let head_rise = head_after - head_before;
    assert!(
        head_rise.x > rise.x && head_rise.y.abs() < 0.3 * head_rise.x,
        "{what}: the head follows: {head_before:?} -> {head_after:?}"
    );
    near(
        (joint_at(sk, &drawn, turn) - joint_at(sk, &lying, turn)).length(),
        0.0,
        1.0e-5,
        "{what}: the joint of the turn stays",
    );
    // Nothing below the turn: to the bit.
    for name in below {
        assert_eq!(
            bits_of(joint_at(sk, &drawn, name)),
            bits_of(joint_at(sk, &lying, name)),
            "{what}: {name}"
        );
    }
    // At the bottom of the breath, with nothing else to move, the pose is left as it is, to
    // the bit; so it is for a time that is not a number.
    for still in [bottom, f64::NAN] {
        let mut same = lying.clone();
        assert!(
            !sk.breathes(&mut same, motion, id, still),
            "{what}: {still}"
        );
        assert_eq!(
            bits(&same.palette(sk)),
            bits(&lying.palette(sk)),
            "{what}: {still}"
        );
    }
}

#[test]
fn the_breath_lifts_the_shoulder_line_and_leaves_the_rest_of_the_body_as_it_is() {
    // The box mannequin: two joints of its spine between its shoulder line and its hips, and
    // the turn is on the lower one, which stays where it is with all that is under it.
    let sk = skeleton();
    let r = rig();
    let stance = stance_clips(&r, &clips());
    breathes_as_it_should(
        &sk,
        &stance,
        &down_motion(),
        ("neck", "head"),
        "spine",
        &[
            "hips", "thigh_l", "shin_l", "foot_l", "thigh_r", "shin_r", "foot_r",
        ],
        "the box mannequin",
    );
    // The engine's mannequin: the turn is on `spine_03`.
    let (sk, stance) = mannequin();
    breathes_as_it_should(
        &sk,
        &stance,
        &down_motion(),
        ("neck_01", "head"),
        "spine_03",
        &[
            "pelvis", "spine_01", "spine_02", "thigh_l", "calf_l", "foot_l", "thigh_r", "calf_r",
            "foot_r",
        ],
        "the mannequin",
    );
}

#[test]
fn a_small_movement_turns_the_head_or_swings_a_forearm_and_nothing_else() {
    let (sk, stance) = mannequin();
    let motion = down_motion();
    // A body whose movement of the head, of the left forearm and of the right forearm is near
    // its fullest at a moment when its breath is exactly at its bottom (a whole number of
    // breaths from where its cycle starts): then only the movement is in the pose.
    let fullest = |part: Part| {
        (1u64..400)
            .map(EntityId)
            .flat_map(|id| {
                let p = phase(id);
                (2u64..60).map(move |n| (id, 4.0 * (n as f64 - p)))
            })
            .find(|(id, t)| {
                let f = fidget(*id, *t);
                f.part == part && f.amount.abs() > 0.9 && breath(*t, phase(*id)) == 0.0
            })
    };
    // (What moves, the joint that shows it, a joint it must leave.) The head turns about its
    // own joint: its eyes show it.
    for (part, moving, still) in [
        (Part::Head, "eyes", "hand_l"),
        (Part::HandRight, "hand_r", "head"),
        (Part::HandLeft, "hand_l", "head"),
    ] {
        let Some((id, t)) = fullest(part) else {
            panic!("no body moves its {part:?}");
        };
        let lying = sk.stance(&stance, &motion);
        let mut drawn = lying.clone();
        assert!(sk.breathes(&mut drawn, &motion, id, t), "{part:?}");
        for (j, m) in drawn.palette(&sk).iter().enumerate() {
            assert!(m.is_finite(), "{part:?}: joint {j}");
        }
        // What moves moves a little: centimetres.
        let moved = joint_at(&sk, &drawn, moving) - joint_at(&sk, &lying, moving);
        assert!(
            moved.length() > 0.003 && moved.length() < 0.15,
            "{part:?}: {moving} moves {moved:?}"
        );
        // What the movement does not name does not move, to the bit.
        for name in [still, "pelvis", "thigh_l", "foot_r"] {
            assert_eq!(
                bits_of(joint_at(&sk, &drawn, name)),
                bits_of(joint_at(&sk, &lying, name)),
                "{part:?}: {name}"
            );
        }
    }
}

#[test]
fn getting_up_blends_from_lying_to_standing_by_a_swing_that_keeps_the_bones() {
    let sk = skeleton();
    let r = rig();
    let stance = stance_clips(&r, &clips());
    let lying_pose = sk.stance(&stance, &down_motion());
    let standing_instance = Mat4::IDENTITY;
    let from = Lying {
        instance: lying_instance(0.3),
        fit: lying_pose.fit,
        pose: lying_pose.pose.clone(),
    };
    let hips = sk.roles.hips.unwrap();
    let head = sk.roles.head.unwrap();
    let foot = sk.roles.legs[0].foot;
    let up = Motion::default();

    // At 1 nothing changes, and a share that is not a number is 1.
    let mut standing = sk.stance(&stance, &up);
    let standing_bits = bits(&standing.palette(&sk));
    assert!(!sk.rises(&from, standing_instance, &mut standing, 1.0));
    assert!(!sk.rises(&from, standing_instance, &mut standing, f32::NAN));
    assert_eq!(bits(&standing.palette(&sk)), standing_bits);

    // At 0 it is the pose it lay in, as the standing item draws it.
    let mut start = sk.stance(&stance, &up);
    assert!(sk.rises(&from, standing_instance, &mut start, 0.0));
    let lay = joint_world(&sk, from.instance, &lying_pose, hips);
    let now = joint_world(&sk, standing_instance, &start, hips);
    near(
        (lay - now).length(),
        0.0,
        1.0e-4,
        "at 0 the pelvis is where it lay",
    );
    assert_eq!(
        start.pose, from.pose,
        "at 0 it is the pose it lay in, to the bit"
    );

    // Between, the pelvis swings from where it lies, low and a body's length behind where it
    // stands, up to where it stands: it comes up and ahead, never back in either, never
    // above where it stands, never stretched.
    let standing_at = joint_world(&sk, standing_instance, &standing, hips);
    let mut pelvis = Vec::new();
    let mut lengths = Vec::new();
    for i in 0..8 {
        let mut pose = sk.stance(&stance, &up);
        assert!(sk.rises(&from, standing_instance, &mut pose, i as f32 / 8.0));
        assert!(pose.fit.is_finite(), "{i}");
        for m in pose.palette(&sk) {
            assert!(m.is_finite(), "{i}");
        }
        let at = joint_world(&sk, standing_instance, &pose, hips);
        pelvis.push(at);
        lengths.push((joint_world(&sk, standing_instance, &pose, head) - at).length());
    }
    pelvis.push(standing_at);
    lengths.push((joint_world(&sk, standing_instance, &standing, head) - standing_at).length());
    assert!(
        pelvis[0].y < 0.45 && pelvis[0].z < -0.5,
        "it starts lying: {:?} (standing {standing_at:?})",
        pelvis[0]
    );
    assert!(
        (pelvis[8] - standing_at).length() < 1.0e-4,
        "it ends standing: {:?} against {standing_at:?}",
        pelvis[8]
    );
    assert!(
        standing_at.y > 0.8 && standing_at.x.abs() < 0.1,
        "{standing_at:?}"
    );
    for pair in pelvis.windows(2) {
        assert!(
            pair[1].z >= pair[0].z,
            "the pelvis comes ahead, never back: {pair:?}"
        );
        assert!(
            pair[1].y >= pair[0].y || pair[1].y >= standing_at.y - 0.03,
            "the pelvis comes up: {pair:?}"
        );
    }
    assert!(
        pelvis.iter().all(|at| at.y <= standing_at.y + 0.03),
        "never above where it stands: {pelvis:?}"
    );
    assert!(
        pelvis[4].y > pelvis[0].y + 0.15 && pelvis[4].z > pelvis[0].z + 0.15,
        "halfway it has come up and ahead: {:?}",
        pelvis[4]
    );
    assert!(
        pelvis[4].z < standing_at.z - 0.15,
        "halfway it is not there yet: {:?}",
        pelvis[4]
    );
    // No bone is stretched: the body's length lies between its lying and its standing length.
    let (low, high) = (
        lengths[0].min(lengths[8]) - 1.0e-3,
        lengths[0].max(lengths[8]) + 0.02,
    );
    assert!(
        lengths.iter().all(|l| (low..=high).contains(l)),
        "{lengths:?}"
    );
    // The swing is about a line by the feet: they travel far less than the head does.
    let mut feet = Vec::new();
    let mut heads = Vec::new();
    for i in [0usize, 4] {
        let mut pose = sk.stance(&stance, &up);
        assert!(sk.rises(&from, standing_instance, &mut pose, i as f32 / 8.0));
        feet.push(joint_world(&sk, standing_instance, &pose, foot));
        heads.push(joint_world(&sk, standing_instance, &pose, head));
    }
    feet.push(joint_world(&sk, standing_instance, &standing, foot));
    heads.push(joint_world(&sk, standing_instance, &standing, head));
    let (feet_travel, heads_travel) =
        ((feet[2] - feet[0]).length(), (heads[2] - heads[0]).length());
    assert!(
        feet_travel < 0.6 * heads_travel,
        "the feet travel {feet_travel}, the head {heads_travel}"
    );
    assert!(
        (feet[1] - feet[0]).length() < 0.45 && (feet[1] - feet[2]).length() < 0.45,
        "halfway the feet are still by where they were and where they go: {feet:?}"
    );
}

#[test]
fn a_pose_that_is_not_finite_gets_nothing_and_changes_nothing() {
    let sk = skeleton();
    let r = rig();
    let stance = stance_clips(&r, &clips());
    let up = Motion::default();
    let standing = sk.stance(&stance, &up);
    let bits_before = bits(&standing.palette(&sk));
    let mut poisoned = standing.clone();
    poisoned.pose.locals[0] = Trs {
        translation: [f32::NAN; 3],
        ..Trs::IDENTITY
    };
    let from = Lying {
        instance: lying_instance(0.3),
        fit: Mat4::NAN,
        pose: poisoned.pose.clone(),
    };
    let mut drawn = standing.clone();
    assert!(!sk.rises(&from, Mat4::IDENTITY, &mut drawn, 0.5));
    assert_eq!(bits(&drawn.palette(&sk)), bits_before);
    assert!(!sk.rises(&from, Mat4::IDENTITY, &mut drawn, 0.0));
    assert_eq!(bits(&drawn.palette(&sk)), bits_before);
}

#[test]
fn a_body_without_a_pelvis_or_without_hands_breathes_with_what_it_has() {
    let (sk, stance) = mannequin();
    let motion = down_motion();
    // No pelvis and no shoulder line: nothing to breathe with, nothing changes.
    let mut bare = sk.clone();
    bare.roles.hips = None;
    bare.roles.chest = None;
    let id = EntityId(9);
    let (top, _) = breath_moments(id);
    let top = top + 1.0 / BREATH_HZ;
    let lying = bare.stance(&stance, &motion);
    let mut drawn = lying.clone();
    assert!(!bare.breathes(&mut drawn, &motion, id, top));
    assert_eq!(bits(&drawn.palette(&bare)), bits(&lying.palette(&bare)));
    // No joint named as a hand: a movement of a hand moves nothing; the breath goes on.
    let mut no_hands = sk.clone();
    for j in no_hands.joints.iter_mut() {
        if let Some(rest) = j.name.strip_prefix("hand_") {
            j.name = format!("palm_{rest}");
        }
    }
    // A hand moves at `at`, and the breath is exactly at its bottom there: a whole number of
    // breaths from where the body's cycle starts.
    let (hand, at) = (1u64..400)
        .map(EntityId)
        .flat_map(|id| {
            let p = phase(id);
            (2u64..60).map(move |n| (id, 4.0 * (n as f64 - p)))
        })
        .find(|(id, t)| {
            let f = fidget(*id, *t);
            matches!(f.part, Part::HandLeft | Part::HandRight)
                && f.amount != 0.0
                && breath(*t, phase(*id)) == 0.0
        })
        .expect("a body moves a hand where its breath is at its bottom");
    let lying = no_hands.stance(&stance, &motion);
    let mut drawn = lying.clone();
    assert!(!no_hands.breathes(&mut drawn, &motion, hand, at));
    assert_eq!(
        bits(&drawn.palette(&no_hands)),
        bits(&lying.palette(&no_hands))
    );
    // The same body breathes: the breath needs no hand.
    let (own_top, _) = breath_moments(hand);
    let own_top = own_top + 1.0 / BREATH_HZ;
    let mut breathed = lying.clone();
    assert!(no_hands.breathes(&mut breathed, &motion, hand, own_top));
}

// ---- Drawn: the stills -------------------------------------------------------------------------

/// The still's view: from the east and above, the whole body lying ahead of its feet (to
/// the right of the picture) and standing over them.
fn view() -> Camera {
    Camera {
        position: [2.6, 1.5, -0.8],
        target: [-0.1, 0.7, -0.75],
        fov_y_deg: 50.0,
    }
}

/// A lying body's chest, close: from above and to the east of it, over its right flank, the
/// side that faces the sky. The body runs from the pelvis at the left of the picture to the
/// head and hands at the right; the legs leave the picture at the lower left.
fn close() -> Camera {
    Camera {
        position: [0.85, 1.25, -0.7],
        target: [-0.22, 0.3, -1.15],
        fov_y_deg: 40.0,
    }
}

/// A still from `camera` at `time_s`: written under `GAMECRAFT_OUT_DIR/down-pose/` when a
/// folder is named and `name` is some.
fn still(r: &mut WorldRenderer, camera: Camera, time_s: f64, name: Option<&str>) -> Picture {
    let p = r
        .render(&PictureRequest {
            width: 960,
            height: 540,
            camera,
            time_s,
            shadow_filter: None,
            exposure: None,
        })
        .unwrap();
    if let (Some(dir), Some(name)) = (std::env::var_os("GAMECRAFT_OUT_DIR"), name) {
        let dir = std::path::PathBuf::from(dir).join("down-pose");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(
            &path,
            gamecraft_render::encode_png(&p.rgba, p.width, p.height).unwrap(),
        )
        .unwrap();
        println!("wrote {}", path.display());
    }
    p
}

/// Where the joint `name` of the body `id` is in the last picture.
fn joint_in_picture(r: &WorldRenderer, id: EntityId, sk: &Skeleton, name: &str) -> Vec3 {
    joints_at(r, id, sk, &[name])[0]
}

/// A flat range with the mannequin down at the origin (its health 0).
fn down_world() -> (World, gamecraft_world::HeightField, EntityId) {
    let (mut world, hf) = flat();
    let id = add(&mut world, "Body", BODY, true, [0.0; 3]);
    set_health(&mut world, id, 0.0);
    (world, hf, id)
}

fn set_health(world: &mut World, id: EntityId, current: f64) {
    world
        .entity_mut(id)
        .unwrap()
        .set_component(Component::Health(Health {
            max: 100.0,
            current,
            armor: 0.0,
            blood_volume_ml: None,
            bleed_down_share: None,
            incapacitation: None,
        }));
}

fn down_body(life: Life) -> BodyMotion {
    BodyMotion {
        upright: 0.0,
        reach_m: 1.5,
        life,
        ..BodyMotion::default()
    }
}

/// Where the joints `names` of the body `id` are in the last picture, in the order given, in
/// the model's axes after the fit (a row of the palette takes the joint's own place in the
/// bind pose to where the joint is now).
fn joints_at(r: &WorldRenderer, id: EntityId, sk: &Skeleton, names: &[&str]) -> Vec<Vec3> {
    let palette = r.character_palette(id).expect("the body is posed");
    let rest = sk.rig.rest_space();
    names
        .iter()
        .map(|name| {
            let joint = sk.joint(name).expect("the mannequin has the joint");
            let bind = rest[sk.joints[joint].node].transform_point3(Vec3::ZERO);
            palette[joint].transform_point3(bind)
        })
        .collect()
}

#[test]
fn a_dead_body_lies_still_though_its_model_has_an_animated_prone_idle() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    r.provide_asset(BODY, body());
    let (world, hf, id) = down_world();
    assert_eq!(r.sync(&world, Some(&hf)), body_problems());
    let camera = close();
    r.set_bodies([(id, down_body(Life::Dead))].into_iter().collect());
    let first = still(&mut r, camera, 1.0, None);
    assert!(first.problems.is_empty(), "{:?}", first.problems);
    let after = r.character_palette(id).unwrap().to_vec();
    let second = still(&mut r, camera, 4.0, None);
    assert!(
        bits(&after) == bits(r.character_palette(id).unwrap()),
        "a dead body does not play on: its pose is the same three seconds on"
    );
    assert_eq!(differing(&first, &second), 0, "a dead body lies still");
    // The same body, down and alive: its clock runs, its prone idle plays on.
    r.set_bodies([(id, down_body(Life::DownAlive))].into_iter().collect());
    let _ = still(&mut r, camera, 4.25, None);
    assert!(
        bits(&after) != bits(r.character_palette(id).unwrap()),
        "down and alive, its clock runs"
    );
}

#[test]
fn a_body_down_and_alive_breathes_and_a_revived_one_gets_up() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    let bytes = body();
    let data: ModelData = model::parse(&bytes, &|_: &str| None).expect("the mannequin reads");
    let sk = data
        .rig
        .as_ref()
        .expect("the mannequin is a rig")
        .skeleton
        .clone();
    r.provide_asset(BODY, bytes);
    let (mut world, hf, id) = down_world();
    assert_eq!(r.sync(&world, Some(&hf)), body_problems());
    let camera = close();
    let (top, bottom) = breath_moments(id);

    // Dead: it lies still.
    r.set_bodies([(id, down_body(Life::Dead))].into_iter().collect());
    let dead = still(&mut r, camera, bottom, Some("down-dead.png"));
    assert!(dead.problems.is_empty(), "{:?}", dead.problems);
    let _ = still(&mut r, camera, bottom + 1.0, None);
    let dead_chest = joint_in_picture(&r, id, &sk, "neck_01");

    // Down and alive, at the bottom of a breath with nothing else to move, on a picture whose
    // clock went back (so its clips did not run on): the same pose to the bit as the dead
    // body's.
    r.set_bodies([(id, down_body(Life::DownAlive))].into_iter().collect());
    let low = still(&mut r, camera, bottom, Some("down-alive-breath-bottom.png"));
    assert!(low.problems.is_empty(), "{:?}", low.problems);
    let low_chest = joint_in_picture(&r, id, &sk, "neck_01");
    assert_eq!(
        bits_of(dead_chest),
        bits_of(low_chest),
        "at the bottom of a breath, with nothing to move, it lies as a dead body does"
    );

    // At the top of the breath, two seconds before on the picture's clock (which went back,
    // so again nothing of its clips ran on): the shoulder line's base has risen towards the
    // body's right, the side that faces the sky where it lies (the model's +x, which the
    // lying instance turns up), and nothing slid.
    let high = still(&mut r, camera, top, Some("down-alive-breath-top.png"));
    assert!(high.problems.is_empty(), "{:?}", high.problems);
    let high_chest = joint_in_picture(&r, id, &sk, "neck_01");
    let rise = high_chest - low_chest;
    println!("the breath lifts the shoulder line's base by {rise:?}");
    assert!(
        (rise.x - BREATH_RISE_M).abs() < 0.006,
        "the shoulder line rises a breath's height: {rise:?}"
    );
    assert!(
        rise.y.abs() < 0.012 && rise.z.abs() < 0.012,
        "it rises, it does not slide: {rise:?}"
    );
    assert!(differing(&high, &low) > 0, "the breath is in the picture");
    let lying_pelvis = joint_in_picture(&r, id, &sk, "pelvis");

    // Revived the tick after that picture: three quarters of a second on, it is between where
    // it lay and where it stands; twice its getting-up's time on, it stands.
    set_health(&mut world, id, 30.0);
    r.sync(&world, Some(&hf));
    let since = top + DT;
    r.set_bodies(
        [(
            id,
            BodyMotion {
                life: Life::GettingUp { since_s: since },
                ..BodyMotion::default()
            },
        )]
        .into_iter()
        .collect(),
    );
    let halfway = still(
        &mut r,
        view(),
        since + 0.5 * GET_UP_S,
        Some("down-get-up-halfway.png"),
    );
    assert!(halfway.problems.is_empty(), "{:?}", halfway.problems);
    let half_pelvis = joint_in_picture(&r, id, &sk, "pelvis");
    let half_head = joint_in_picture(&r, id, &sk, "head");
    let _ = still(&mut r, camera, since + 2.0 * GET_UP_S, None);
    let up_pelvis = joint_in_picture(&r, id, &sk, "pelvis");
    let up_head = joint_in_picture(&r, id, &sk, "head");
    let half_up = (half_head - half_pelvis).normalize();
    println!(
        "the pelvis lies at {lying_pelvis:?}, is halfway at {half_pelvis:?} and stands at \
         {up_pelvis:?}"
    );
    println!(
        "the head is halfway at {half_head:?} and stands at {up_head:?} (the body's up, \
         halfway: {:?})",
        half_up.to_array()
    );
    assert!(up_pelvis.y > 0.8, "it stands: {up_pelvis:?}");
    assert!(
        half_pelvis.y > lying_pelvis.y + 0.15 && half_pelvis.y < up_pelvis.y - 0.1,
        "halfway up the pelvis has come up from where it lay, not all the way: \
         {half_pelvis:?} (lying {lying_pelvis:?}, standing {up_pelvis:?})"
    );
    assert!(
        half_pelvis.z > lying_pelvis.z + 0.1 && half_pelvis.z < up_pelvis.z - 0.1,
        "halfway up the pelvis has come ahead from where it lay, not all the way: \
         {half_pelvis:?} (lying {lying_pelvis:?}, standing {up_pelvis:?})"
    );
    assert!(differing(&halfway, &high) > 0, "it is another picture");
}
