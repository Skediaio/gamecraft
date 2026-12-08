//! A character in a seat sits (`docs/design/animation.md`, *Sitting*;
//! `gamecraft_render::seated`): the numbers, on mannequins built in code and on the engine's
//! own mannequin (`examples/characters/mannequin.glb`). Pure maths: no GPU, nothing drawn.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::{SHIN, clips, skeleton, stance_clips};
use gamecraft_math::Portable;
use gamecraft_render::model::{self, ModelData};
use gamecraft_render::pose::{Motion, Skeleton, StanceClips, StancePose};
use gamecraft_render::seated::{
    GRIP_ASIDE_SHARE, GRIP_UP_SHARE, HIPS_OVER_ANKLE, Seat, THIGH_REST_M, WHEEL_ABOVE_M,
    WHEEL_AHEAD_M, WHEEL_RADIUS_M,
};
use glam::{Mat4, Vec3};

/// The ankle's height over its sole in the box mannequin, metres, and its thigh.
const ANKLE_M: f32 = 0.08;
const THIGH_M: f32 = 0.4;

/// A cab to sit in, as the test vehicle of the vehicle sprint's stills has one
/// (`docs/roadmap.md`, M4): the driver's base, the hull's top, stands this far over the
/// vehicle's origin, under a roof whose underside is this far over it, and a head keeps this
/// much clear of the roof.
const SEAT_BASE_M: f32 = 0.7;
const ROOF_BOTTOM_M: f32 = 2.3;
const HEADROOM_M: f32 = 0.1;

fn repo(path: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

fn seated(seat: Seat) -> Motion {
    Motion {
        seat,
        ..Motion::default()
    }
}

fn joint_at(sk: &Skeleton, pose: &StancePose, name: &str) -> Vec3 {
    pose.joint_position(sk, sk.joint(name).unwrap()).unwrap()
}

/// The engine's mannequin, as the renderer reads it: its skeleton and its stance clips.
fn mannequin() -> (Skeleton, StanceClips) {
    let bytes = std::fs::read(repo("examples/characters/mannequin.glb")).unwrap();
    let data: ModelData = model::parse(&bytes, &|_: &str| None).expect("the mannequin reads");
    let rig = data.rig.as_ref().expect("the mannequin is a rig");
    (rig.skeleton.clone(), rig.stance.clone())
}

fn near(a: f32, b: f32, tolerance: f32, what: &str) {
    assert!(
        (a - b).abs() <= tolerance,
        "{what}: {a} against {b} (tolerance {tolerance})"
    );
}

fn finite(sk: &Skeleton, pose: &StancePose, what: &str) {
    assert!(pose.fit.is_finite(), "{what}: the fit");
    for (j, m) in pose.palette(sk).iter().enumerate() {
        assert!(m.is_finite(), "{what}: joint {j}");
    }
}

/// What sitting did to a leg, by the joints of the box mannequin: the hips stand over the
/// ankles at the share of the shin, the thighs lie forward, the knees are bent with the shins
/// leaning forward, and the feet stay on the base, ahead of the hips.
fn legs_sit(sk: &Skeleton, standing: &StancePose, seated_pose: &StancePose, what: &str) {
    for side in ["l", "r"] {
        let hip = joint_at(sk, seated_pose, &format!("thigh_{side}"));
        let knee = joint_at(sk, seated_pose, &format!("shin_{side}"));
        let ankle = joint_at(sk, seated_pose, &format!("foot_{side}"));
        let before = joint_at(sk, standing, &format!("foot_{side}"));
        near(
            hip.y,
            ANKLE_M + HIPS_OVER_ANKLE * SHIN,
            1.0e-4,
            "{what}: the hips over the ankle",
        );
        assert!(
            knee.z < hip.z - 0.9 * THIGH_M,
            "{what}: the thigh forward: knee {knee:?} under hip {hip:?}"
        );
        near(knee.y, hip.y, 0.02, "{what}: the thigh lies level");
        assert!(
            ankle.z < knee.z - 0.5 * SHIN * 12.0_f32.to_radians().psin(),
            "{what}: the shin leans forward: ankle {ankle:?} behind knee {knee:?}"
        );
        near(ankle.y, ANKLE_M, 1.0e-5, "{what}: the foot on the base");
        near(
            hip.z - ankle.z,
            THIGH_M + SHIN * 12.0_f32.to_radians().psin(),
            1.0e-3,
            "{what}: the foot ahead of the hips",
        );
        near(before.x, ankle.x, 1.0e-5, "{what}: the foot keeps its side");
        let leg = (ankle - hip).length();
        assert!(
            leg <= THIGH_M + SHIN + 1.0e-4,
            "{what}: never longer than its bones: {leg}"
        );
    }
}

#[test]
fn a_seated_body_lowers_its_hips_over_its_feet_and_lays_its_thighs_forward() {
    let sk = skeleton();
    let clips = stance_clips(&sk.rig, &clips());
    let standing = sk.stance(&clips, &Motion::default());
    let mut pose = standing.clone();
    assert!(sk.sits(&mut pose, &seated(Seat::Lap)), "the body sits");
    legs_sit(&sk, &standing, &pose, "a hand on the thigh");
    // In closed form: the hip joint, at the ankle's 0.08 m and the 0.39 m shin and the 0.40 m
    // thigh: 0.87 m up, came down to 0.08 m and 98 per cent of the shin: 0.4622 m, a drop of
    // 0.4078 m, and the head came down with the pelvis, from 1.80 m to 1.3922 m.
    let drop = THIGH_M + SHIN - HIPS_OVER_ANKLE * SHIN;
    let report = pose.report.seat.as_ref().expect("the report of the seat");
    near(report.hips_drop_m, drop, 1.0e-4, "the pelvis' drop");
    assert_eq!(report.knees_ahead_m.len(), 2);
    for ahead in &report.knees_ahead_m {
        near(*ahead, THIGH_M, 0.02, "a knee ahead of its hip");
    }
    near(
        report.head_top_m,
        1.80 - drop,
        1.0e-3,
        "the head's top over the base",
    );
    assert!(
        report.hands_miss_m.is_empty(),
        "the box mannequin has no arms by name"
    );
    near(
        joint_at(&sk, &pose, "head").y - joint_at(&sk, &standing, "head").y,
        -drop,
        1.0e-4,
        "the head came down with the pelvis",
    );
    finite(&sk, &pose, "seated");
    // The same inputs give the same bits.
    let bits = common::bits(&pose.palette(&sk));
    let mut again = standing.clone();
    assert!(sk.sits(&mut again, &seated(Seat::Lap)));
    assert_eq!(common::bits(&again.palette(&sk)), bits);
    assert_eq!(again.fit, pose.fit);
}

#[test]
fn a_body_that_does_not_sit_is_left_as_it_is_to_the_bit() {
    let sk = skeleton();
    let clips = stance_clips(&sk.rig, &clips());
    let mut pose = sk.stance(&clips, &Motion::default());
    let before = common::bits(&pose.palette(&sk));
    let fit = pose.fit;
    assert!(!sk.sits(&mut pose, &seated(Seat::None)));
    assert_eq!(common::bits(&pose.palette(&sk)), before);
    assert_eq!(pose.fit, fit);
    assert!(pose.report.seat.is_none());
}

#[test]
fn the_engine_s_mannequin_sits_under_the_roof_of_the_cab_with_its_hands_on_its_thighs() {
    let (sk, clips) = mannequin();
    for seat in [Seat::Lap, Seat::Wheel] {
        let mut pose = sk.stance(&clips, &seated(seat));
        assert!(sk.sits(&mut pose, &seated(seat)), "{seat:?}: the body sits");
        let report = pose.report.seat.clone().expect("the report of the seat");
        assert!(
            report.hips_drop_m > 0.3 && report.hips_drop_m < 0.5,
            "{seat:?}: {}",
            report.hips_drop_m
        );
        assert_eq!(report.knees_ahead_m.len(), 2);
        for ahead in &report.knees_ahead_m {
            assert!(*ahead > 0.3, "{seat:?}: a knee ahead of its hip: {ahead}");
        }
        // A sitting body's height over its base, and under the cab's roof with room to spare.
        assert!(
            report.head_top_m > 1.2 && report.head_top_m < 1.45,
            "{seat:?}: {}",
            report.head_top_m
        );
        assert!(
            SEAT_BASE_M + report.head_top_m + HEADROOM_M < ROOF_BOTTOM_M,
            "{seat:?}: the head {} under the roof",
            report.head_top_m
        );
        let top = pose.head_top(&sk).unwrap();
        near(
            top.y,
            report.head_top_m,
            1.0e-5,
            "{seat:?}: the report's head top",
        );
        finite(&sk, &pose, "{seat:?}");
    }
    // Anyone but the driver rests their hands on the thighs, just behind the knees.
    let mut pose = sk.stance(&clips, &seated(Seat::Lap));
    assert!(sk.sits(&mut pose, &seated(Seat::Lap)));
    assert_eq!(pose.report.seat.as_ref().unwrap().hands_miss_m.len(), 2);
    for (side, sign) in [("l", -1.0), ("r", 1.0)] {
        let knee = joint_at(&sk, &pose, &format!("calf_{side}"));
        let wrist = joint_at(&sk, &pose, &format!("hand_{side}"));
        let rest = knee + Vec3::new(sign * THIGH_REST_M[0], THIGH_REST_M[1], THIGH_REST_M[2]);
        assert!(
            (wrist - rest).length() < 0.06,
            "{side}: the hand {wrist:?} over the knee {knee:?}"
        );
        let shoulder = joint_at(&sk, &pose, &format!("upperarm_{side}"));
        assert!(
            wrist.y < shoulder.y - 0.3 && wrist.z < shoulder.z,
            "{side}: the arm hangs forward"
        );
    }
}

#[test]
fn the_driver_s_hands_hold_the_wheel_ahead_of_the_hips() {
    let (sk, clips) = mannequin();
    let mut pose = sk.stance(&clips, &seated(Seat::Wheel));
    assert!(sk.sits(&mut pose, &seated(Seat::Wheel)));
    let report = pose.report.seat.clone().expect("the report of the seat");
    assert_eq!(report.hands_miss_m.len(), 2);
    for (miss, side) in report.hands_miss_m.iter().zip(["l", "r"]) {
        assert!(*miss < 0.02, "{side}: the hand reaches the wheel: {miss}");
    }
    let hips = joint_at(&sk, &pose, "pelvis");
    for (side, sign) in [("l", -1.0), ("r", 1.0)] {
        let wrist = joint_at(&sk, &pose, &format!("hand_{side}"));
        let shoulder = joint_at(&sk, &pose, &format!("upperarm_{side}"));
        // On the rim, a quarter to three: to the wheel's side and a little over its centre,
        // which is `WHEEL_ABOVE_M` over the hips and `WHEEL_AHEAD_M` ahead of them.
        let centre = hips
            + Vec3::new(
                0.0,
                WHEEL_ABOVE_M + GRIP_UP_SHARE * WHEEL_RADIUS_M,
                -WHEEL_AHEAD_M,
            );
        let aside = (wrist.x - centre.x).abs();
        near(
            aside,
            GRIP_ASIDE_SHARE * WHEEL_RADIUS_M,
            0.02,
            "{side}: on the rim",
        );
        near(wrist.y, centre.y, 0.02, "{side}: a little over the centre");
        assert!(
            wrist.z < hips.z - WHEEL_AHEAD_M + 0.08,
            "{side}: the hand {wrist:?} ahead of the hips {hips:?}"
        );
        assert!(wrist.x * sign > 0.0, "{side}: the hand on its own side");
        assert!(
            wrist.y < shoulder.y && wrist.z < shoulder.z - 0.25,
            "{side}: the arm reaches forward and down"
        );
    }
    let (left, right) = (
        joint_at(&sk, &pose, "hand_l"),
        joint_at(&sk, &pose, "hand_r"),
    );
    near(left.y, right.y, 0.01, "both hands at one height");
    near(
        right.x - left.x,
        2.0 * GRIP_ASIDE_SHARE * WHEEL_RADIUS_M,
        0.04,
        "both hands on the rim",
    );
    finite(&sk, &pose, "the driver");
}

#[test]
fn the_legs_and_the_arms_of_a_seated_body_are_never_stretched() {
    let (sk, clips) = mannequin();
    for seat in [Seat::Lap, Seat::Wheel] {
        let mut pose = sk.stance(&clips, &seated(seat));
        assert!(sk.sits(&mut pose, &seated(seat)));
        let rest = sk.rig.rest_space();
        for (upper, lower, end) in [
            ("thigh_l", "calf_l", "foot_l"),
            ("thigh_r", "calf_r", "foot_r"),
            ("upperarm_l", "lowerarm_l", "hand_l"),
            ("upperarm_r", "lowerarm_r", "hand_r"),
        ] {
            let length = |a: &str, b: &str| {
                let (a, b) = (sk.joint(a).unwrap(), sk.joint(b).unwrap());
                (origin(&rest, sk.joints[b].node) - origin(&rest, sk.joints[a].node)).length()
            };
            let bones = length(upper, lower) + length(lower, end);
            let span = (joint_at(&sk, &pose, end) - joint_at(&sk, &pose, upper)).length()
                / pose.fit.transform_vector3(Vec3::Y).length();
            assert!(
                span <= bones + 1.0e-4,
                "{seat:?} {upper}: {span} longer than its bones {bones}"
            );
        }
    }
}

fn origin(mats: &[Mat4], i: usize) -> Vec3 {
    mats.get(i)
        .map_or(Vec3::ZERO, |m| m.transform_point3(Vec3::ZERO))
}
