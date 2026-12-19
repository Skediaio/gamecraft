//! Carrying a body in the hands (`docs/design/characters.md`, *Carrying a body*;
//! `gamecraft_render::carry`): the numbers, on the engine's own mannequin
//! (`examples/characters/mannequin.glb`) and on one built in code. Pure maths: no GPU,
//! nothing drawn. The picture is in `carry_picture.rs`.
//!
//! The character of every test here is the engine's default one: 1.8 m, a capsule of 0.3 m,
//! its eye at 1.65 m. The simulation holds a taken body with its near face
//! `gamecraft_sim::HOLD_AHEAD_M` beyond that capsule, 0.4 m under the eye
//! (`gamecraft_sim::hand_point`), by the body's reach towards the character; the carry of
//! each test is worked out the same way, from what the simulation reports
//! (`gamecraft_sim::Carry`).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::{bits, skeleton, stance_clips};
use gamecraft_render::carry::{FADE_S, GRIP_MAX_ASIDE_M, GRIP_MIN_ASIDE_M, PALM_M, fade};
use gamecraft_render::locomotion::LocomotionState;
use gamecraft_render::model::{self, ModelData};
use gamecraft_render::pose::{Motion, Skeleton, StanceClips, StancePose};
use gamecraft_render::rig::{BodyMotion, CharacterRig};
use gamecraft_sim::{HOLD_AHEAD_M, HOLD_BELOW_EYE_M};
use gamecraft_world::{CarryStyle, Character};
use glam::Vec3;

/// The default character's capsule and its eye, and the hand point's height: a standing
/// character holds a body 0.4 m under its eye.
const RADIUS_M: f32 = 0.3;
const EYE_M: f32 = 1.65;
const HEIGHT_M: f32 = EYE_M - HOLD_BELOW_EYE_M as f32;

fn repo(path: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

/// The engine's mannequin, as the renderer reads it: its skeleton, its stance clips and
/// its locomotion clips.
fn mannequin() -> CharacterRig {
    let bytes = std::fs::read(repo("examples/characters/mannequin.glb")).unwrap();
    let data: ModelData = model::parse(&bytes, &|_: &str| None).expect("the mannequin reads");
    data.rig.as_ref().expect("the mannequin is a rig").clone()
}

/// The skeleton and the stance clips of the engine's mannequin.
fn mannequin_stance() -> (Skeleton, StanceClips) {
    let rig = mannequin();
    (rig.skeleton, rig.stance)
}

/// Standing on the ground, as the simulation has a character that does not move.
fn standing() -> Motion {
    BodyMotion {
        grounded: true,
        ..BodyMotion::default()
    }
    .motion(&Character::default(), 0.0)
}

/// A crate of 0.6 m, as the simulation reports it in a standing character's hands.
fn a_crate(style: CarryStyle) -> gamecraft_sim::Carry {
    carried(style, [0.3; 3], 0.3)
}

/// A lantern: a ball of 0.16 m.
fn lantern() -> gamecraft_sim::Carry {
    carried(CarryStyle::OneHand, [0.08; 3], 0.08)
}

/// A body of half-extents `half` (along the character's right, up and back) that reaches
/// `towards_m` towards the character, carried in `style`: its centre where the simulation
/// puts it, in the character's frame.
fn carried(style: CarryStyle, half: [f32; 3], towards_m: f32) -> gamecraft_sim::Carry {
    gamecraft_sim::Carry {
        body: gamecraft_world::EntityId(7),
        style,
        point: [
            0.0,
            HEIGHT_M as f64,
            -((RADIUS_M + HOLD_AHEAD_M as f32 + towards_m) as f64),
        ],
        half: half.map(f64::from),
    }
}

fn near(a: f32, b: f32, tolerance: f32, what: &str) {
    assert!(
        (a - b).abs() <= tolerance,
        "{what}: {a} against {b} (tolerance {tolerance})"
    );
}

fn near_at(a: Vec3, b: [f32; 3], tolerance: f32, what: &str) {
    near(a.x, b[0], tolerance, &format!("{what} (x)"));
    near(a.y, b[1], tolerance, &format!("{what} (y)"));
    near(a.z, b[2], tolerance, &format!("{what} (z)"));
}

fn joint_at(sk: &Skeleton, pose: &StancePose, name: &str) -> Vec3 {
    pose.joint_position(sk, sk.joint(name).unwrap()).unwrap()
}

fn finite(sk: &Skeleton, pose: &StancePose, what: &str) {
    assert!(pose.fit.is_finite(), "{what}: the fit");
    for (j, m) in pose.palette(sk).iter().enumerate() {
        assert!(m.is_finite(), "{what}: joint {j}");
    }
}

/// What the pose did to the body that does not carry: nothing. Every joint that is not an
/// arm or under one (a twist bone, a finger, a hand's socket) is where the clip put it, to
/// the bit.
fn only_the_arms_moved(sk: &Skeleton, before: &StancePose, after: &StancePose, what: &str) {
    let a = bits(&before.palette(sk));
    let b = bits(&after.palette(sk));
    // The joint of each node of the rig, to walk up the joints' tree (the rig's parents are
    // by node; some nodes are no joint).
    let mut joint_of_node = std::collections::BTreeMap::new();
    for (j, joint) in sk.joints.iter().enumerate() {
        joint_of_node.insert(joint.node, j);
    }
    let under_an_arm = |mut j: usize| -> bool {
        loop {
            let name = sk.joints.get(j).map_or("", |joint| joint.name.as_str());
            if name.starts_with("upperarm_") {
                return true;
            }
            let parent = sk
                .rig
                .parents
                .get(sk.joints.get(j).map_or(usize::MAX, |joint| joint.node))
                .copied()
                .flatten()
                .and_then(|node| joint_of_node.get(&node).copied());
            match parent {
                Some(parent) => j = parent,
                None => return false,
            }
        }
    };
    let mut checked = 0;
    for j in 0..sk.joints.len() {
        if under_an_arm(j) {
            continue;
        }
        checked += 1;
        let name = sk.joints.get(j).map_or("", |joint| joint.name.as_str());
        assert_eq!(a.get(j), b.get(j), "{what}: `{name}` moved");
    }
    assert!(
        checked >= 10,
        "{what}: {checked} joints apart from the arms"
    );
}

#[test]
fn a_crate_in_both_hands_puts_each_wrist_on_its_near_face_and_leaves_the_body_alone() {
    let (sk, clips) = mannequin_stance();
    let before = sk.stance(&clips, &standing());
    let mut pose = before.clone();
    assert!(sk.carries(&mut pose, &a_crate(CarryStyle::TwoHands), 1.0, &standing()));
    finite(&sk, &pose, "carrying a crate");
    // Each wrist on the near face of the crate, a palm under its centre, as far apart as
    // the crate is wide: the engine's mannequin reaches it.
    let face_z = -(RADIUS_M + HOLD_AHEAD_M as f32);
    near_at(
        joint_at(&sk, &pose, "hand_l"),
        [-0.3, HEIGHT_M - PALM_M, face_z],
        0.01,
        "the left wrist",
    );
    near_at(
        joint_at(&sk, &pose, "hand_r"),
        [0.3, HEIGHT_M - PALM_M, face_z],
        0.01,
        "the right wrist",
    );
    only_the_arms_moved(&sk, &before, &pose, "carrying a crate");
    let report = pose.report.carry.as_ref().expect("the report of the carry");
    assert_eq!(report.style, CarryStyle::TwoHands);
    near(report.weight, 1.0, 1.0e-6, "the weight");
    assert_eq!(report.hands_miss_m.len(), 2, "{report:?}");
    for miss in &report.hands_miss_m {
        assert!(*miss <= 0.01, "a wrist on the crate: {report:?}");
    }
    assert_eq!(report.hands_at.len(), 2, "{report:?}");
    near(report.hands_at[0][2], face_z, 0.01, "the left hand's place");
    // Before anything is carried the report says so.
    assert!(before.report.carry.is_none());
}

#[test]
fn a_lantern_in_one_hand_is_taken_by_the_left_and_the_right_arm_is_the_clip_s() {
    let (sk, clips) = mannequin_stance();
    let before = sk.stance(&clips, &standing());
    let mut pose = before.clone();
    assert!(sk.carries(&mut pose, &lantern(), 1.0, &standing()));
    finite(&sk, &pose, "carrying a lantern");
    // Over the near shoulder of the ball: halfway up its near side, a palm's length out.
    let r = 0.08 * std::f32::consts::FRAC_1_SQRT_2;
    let p = PALM_M * std::f32::consts::FRAC_1_SQRT_2;
    let centre_z = -(RADIUS_M + HOLD_AHEAD_M as f32 + 0.08);
    near_at(
        joint_at(&sk, &pose, "hand_l"),
        [0.0, HEIGHT_M + r + p, centre_z + r + p],
        0.01,
        "the left wrist",
    );
    // The right arm is the clip's, to the bit, and so is everything else but the left arm.
    let a = bits(&before.palette(&sk));
    let b = bits(&pose.palette(&sk));
    for name in [
        "upperarm_r",
        "lowerarm_r",
        "hand_r",
        "pelvis",
        "head",
        "thigh_l",
        "foot_r",
    ] {
        let j = sk.joint(name).unwrap();
        assert_eq!(a.get(j), b.get(j), "`{name}` moved");
    }
    let report = pose.report.carry.as_ref().expect("the report of the carry");
    assert_eq!(report.style, CarryStyle::OneHand);
    assert_eq!(report.hands_miss_m.len(), 1, "{report:?}");
    assert!(report.hands_miss_m[0] <= 0.01, "{report:?}");
}

#[test]
fn the_legs_keep_their_walk_while_the_arms_carry() {
    let rig = mannequin();
    let sk = rig.skeleton;
    let set = rig
        .locomotion
        .expect("the engine's mannequin has locomotion clips");
    let walking = Motion {
        speed_mps: 1.4,
        ..standing()
    };
    let mut state = LocomotionState::default();
    let mut left_before = Vec::new();
    let mut wrists = Vec::new();
    // Two seconds of walking: the legs play their clip to the bit, the wrists stay on the
    // crate while the body bobs.
    for frame in 0..120 {
        let drawn = state.step(&set, &sk, &walking, 1.0 / 60.0).drawn;
        let mut carried = drawn.clone();
        assert!(
            sk.carries(&mut carried, &a_crate(CarryStyle::TwoHands), 1.0, &walking),
            "frame {frame}"
        );
        only_the_arms_moved(&sk, &drawn, &carried, &format!("walking, frame {frame}"));
        left_before.push(joint_at(&sk, &drawn, "foot_l"));
        wrists.push(joint_at(&sk, &carried, "hand_l").z);
    }
    // The walk really walked: the left foot swung back and forth over the clip's stride.
    let (low, high) = left_before
        .iter()
        .fold((f32::MAX, f32::MIN), |(lo, hi), f| {
            (lo.min(f.z), hi.max(f.z))
        });
    println!(
        "the left foot swings over {high} - {low} = {} m",
        high - low
    );
    assert!(high - low > 0.3, "the left foot's stride: {}", high - low);
    let face_z = -(RADIUS_M + HOLD_AHEAD_M as f32);
    for z in &wrists {
        near(
            *z,
            face_z,
            0.02,
            "the left wrist on the crate while walking",
        );
    }
}

#[test]
fn the_pose_blends_in_and_out_by_the_weight() {
    let (sk, clips) = mannequin_stance();
    let before = sk.stance(&clips, &standing());
    let full = {
        let mut pose = before.clone();
        sk.carries(&mut pose, &a_crate(CarryStyle::TwoHands), 1.0, &standing());
        pose
    };
    // No weight: the clip's pose to the bit, and a report that says how far it is in.
    let mut none = before.clone();
    assert!(sk.carries(&mut none, &a_crate(CarryStyle::TwoHands), 0.0, &standing()));
    assert_eq!(bits(&none.palette(&sk)), bits(&before.palette(&sk)));
    near(
        none.report.carry.as_ref().unwrap().weight,
        0.0,
        1.0e-6,
        "no weight",
    );
    // Half way: each wrist half way between the clip's and the crate's.
    let mut half = before.clone();
    sk.carries(&mut half, &a_crate(CarryStyle::TwoHands), 0.5, &standing());
    for side in ["l", "r"] {
        let name = format!("hand_{side}");
        let (a, b, m) = (
            joint_at(&sk, &before, &name),
            joint_at(&sk, &full, &name),
            joint_at(&sk, &half, &name),
        );
        let share = (m - a).length() / (b - a).length();
        assert!(
            share > 0.4 && share < 0.6,
            "the {side} wrist half way: {share}"
        );
    }
    only_the_arms_moved(&sk, &before, &half, "half a carry");
    finite(&sk, &half, "half a carry");
    // A weight that is not a number is none, one beyond 1 is the full pose.
    let mut wild = before.clone();
    sk.carries(
        &mut wild,
        &a_crate(CarryStyle::TwoHands),
        f32::NAN,
        &standing(),
    );
    assert_eq!(bits(&wild.palette(&sk)), bits(&before.palette(&sk)));
    let mut over = before.clone();
    sk.carries(&mut over, &a_crate(CarryStyle::TwoHands), 7.0, &standing());
    assert_eq!(bits(&over.palette(&sk)), bits(&full.palette(&sk)));
}

#[test]
fn a_body_out_of_reach_stops_the_wrists_where_the_bones_end_and_says_how_far() {
    let (sk, clips) = mannequin_stance();
    let before = sk.stance(&clips, &standing());
    // A crate three metres ahead of the character: no arm reaches it.
    let far = gamecraft_sim::Carry {
        body: gamecraft_world::EntityId(7),
        style: CarryStyle::TwoHands,
        point: [0.0, HEIGHT_M as f64, -(RADIUS_M + 3.0) as f64],
        half: [0.3; 3].map(f64::from),
    };
    let mut pose = before.clone();
    assert!(sk.carries(&mut pose, &far, 1.0, &standing()));
    finite(&sk, &pose, "a body out of reach");
    let report = pose.report.carry.as_ref().expect("the report");
    assert_eq!(report.hands_miss_m.len(), 2, "{report:?}");
    for (side, miss) in ["l", "r"].iter().zip(&report.hands_miss_m) {
        let shoulder = joint_at(&sk, &before, &format!("upperarm_{side}"));
        let elbow = joint_at(&sk, &before, &format!("lowerarm_{side}"));
        let wrist = joint_at(&sk, &before, &format!("hand_{side}"));
        let bones = (shoulder - elbow).length() + (elbow - wrist).length();
        let reach = gamecraft_render::seated::REACH_SHARE * bones;
        // Each wrist is asked onto the near face of the crate: 3 m ahead.
        let asked = Vec3::new(
            if *side == "l" { -0.3 } else { 0.3 },
            HEIGHT_M - PALM_M,
            -3.0,
        );
        let want = (asked - shoulder).length() - reach;
        near(*miss, want, 2.0e-3, &format!("the {side} wrist's miss"));
        let got = joint_at(&sk, &pose, &format!("hand_{side}"));
        near(
            (got - shoulder).length(),
            reach,
            2.0e-3,
            &format!("the {side} arm straight"),
        );
    }
    assert!(report.hands_miss_m.iter().all(|m| *m > 1.0), "{report:?}");
}

#[test]
fn nothing_is_done_for_a_rig_without_arms_or_numbers_that_are_not_finite() {
    // The mannequin with its arms' joints named otherwise: a rig without arms, as far as
    // the carry can tell.
    let (mut sk, clips) = mannequin_stance();
    for joint in sk.joints.iter_mut() {
        if joint.name.starts_with("upperarm_") {
            joint.name = format!("x{}", joint.name);
        }
    }
    let before = sk.stance(&clips, &standing());
    let mut pose = before.clone();
    assert!(!sk.carries(&mut pose, &a_crate(CarryStyle::TwoHands), 1.0, &standing()));
    assert!(pose.report.carry.is_none());
    assert_eq!(bits(&pose.palette(&sk)), bits(&before.palette(&sk)));
    // Numbers that are not finite change nothing either.
    let (sk, clips) = mannequin_stance();
    let before = sk.stance(&clips, &standing());
    let mut pose = before.clone();
    let mut bad = a_crate(CarryStyle::TwoHands);
    bad.point[1] = f64::NAN;
    assert!(!sk.carries(&mut pose, &bad, 1.0, &standing()));
    assert!(pose.report.carry.is_none());
    assert_eq!(bits(&pose.palette(&sk)), bits(&before.palette(&sk)));
}

#[test]
fn the_box_mannequin_carries_too_and_the_numbers_are_sane() {
    // The box mannequin with its arms named as the canonical skeleton names them: the carry
    // finds the arms by those names, as the seat does.
    let mut sk = skeleton();
    let clips = stance_clips(&sk.rig, &common::clips());
    for (from, to) in [
        ("shoulder", "upperarm"),
        ("elbow", "lowerarm"),
        ("wrist", "hand"),
    ] {
        for side in ["l", "r"] {
            if let Some(j) = sk.joint(&format!("{from}_{side}")) {
                sk.joints[j].name = format!("{to}_{side}");
            }
        }
    }
    let before = sk.stance(&clips, &standing());
    let mut pose = before.clone();
    assert!(sk.carries(&mut pose, &a_crate(CarryStyle::TwoHands), 1.0, &standing()));
    finite(&sk, &pose, "the box mannequin's carry");
    only_the_arms_moved(&sk, &before, &pose, "the box mannequin's carry");
    let face_z = -(RADIUS_M + HOLD_AHEAD_M as f32);
    near_at(
        joint_at(&sk, &pose, "hand_l"),
        [-0.3, HEIGHT_M - PALM_M, face_z],
        0.01,
        "the box mannequin's left wrist",
    );
    // The constants: a grip no narrower than a fist and no wider than the shoulders, a
    // palm's length, a fade of a fifth of a second.
    assert!((0.05..=0.12).contains(&GRIP_MIN_ASIDE_M));
    assert!((0.25..=0.45).contains(&GRIP_MAX_ASIDE_M));
    assert!((0.02..=0.08).contains(&PALM_M));
    near(FADE_S, 0.2, 1.0e-6, "the fade");
}

#[test]
fn the_fade_takes_its_time_and_arrives() {
    let mut w = 0.0;
    let mut t = 0.0;
    while w < 1.0 {
        w = fade(w, true, 1.0 / 60.0);
        t += 1.0 / 60.0;
    }
    near(t, FADE_S, 1.0 / 60.0 + 1.0e-6, "the fade in");
    near(
        fade(1.0, false, 1.0),
        0.0,
        1.0e-6,
        "a long frame is all the way out",
    );
    near(fade(0.5, true, 0.0), 0.5, 1.0e-6, "no time, no change");
    near(
        fade(0.5, true, -1.0),
        0.5,
        1.0e-6,
        "a negative time, no change",
    );
    near(
        fade(f32::NAN, true, 0.1),
        1.0,
        1.0e-6,
        "a weight that is not a number starts at the goal",
    );
    near(
        fade(0.0, true, 0.1),
        0.5,
        1.0e-6,
        "half the fade in a tenth of a second",
    );
}
