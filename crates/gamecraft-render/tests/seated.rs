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
    Asked, GRIP_ASIDE_SHARE, GRIP_UP_SHARE, GRIP_WRIST_M, HIPS_OVER_ANKLE, SHIN_TILT_DEG, Seat,
    SeatFit, THIGH_REST_M, WHEEL_ABOVE_M, WHEEL_AHEAD_M, WHEEL_RADIUS_M,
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

// ------------------------------------------------------------------ a seat fitted to its cushion

/// A low seat (`docs/design/physics.md`, *Seats*; since 2026-12-09): the joints of the hips
/// rest this high over the floor at the base, and a little behind it, in a cab whose roof's
/// underside is this high over the same floor. A body sat as a seat of today (a fixed drop
/// from the stance) has its head through that roof.
const LOW_HIPS: Vec3 = Vec3::new(0.0, 0.35, 0.1);
const LOW_ROOF_M: f32 = 1.35;

fn fitted(wheel: bool, hips: Vec3, feet: Option<Vec3>) -> Motion {
    seated(Seat::Fitted(SeatFit { wheel, hips, feet }))
}

/// The middle of the two hips' joints.
fn hips_mid(sk: &Skeleton, pose: &StancePose, l: &str, r: &str) -> Vec3 {
    (joint_at(sk, pose, l) + joint_at(sk, pose, r)) / 2.0
}

fn within(a: Vec3, b: Vec3, tolerance: f32, what: &str) {
    assert!(
        (a - b).length() <= tolerance,
        "{what}: {a:?} against {b:?} ({} m apart)",
        (a - b).length()
    );
}

/// The box mannequin on a low seat, in closed form: the hips' joints on the cushion; each
/// knee over its ankle by the shin leaning 12 degrees, so `0.08 + 0.39 cos 12` over the
/// floor, above the hips at 0.35 m (the knees are up); the thigh spans the rest, so each
/// ankle is ahead of its hip by `sqrt(0.4^2 - rise^2) + 0.39 sin 12`, its sole on the floor
/// at its side; the head's top comes down by what the hips did, under the cab's roof.
#[test]
fn a_low_seat_puts_the_hips_on_the_cushion_the_feet_on_the_floor_and_the_knees_up() {
    let sk = skeleton();
    let clips = stance_clips(&sk.rig, &clips());
    let standing = sk.stance(&clips, &Motion::default());
    let motion = fitted(false, LOW_HIPS, None);
    let mut pose = standing.clone();
    assert!(sk.sits(&mut pose, &motion), "the body sits");
    within(
        hips_mid(&sk, &pose, "thigh_l", "thigh_r"),
        LOW_HIPS,
        0.01,
        "the hips on the cushion",
    );
    let (sin, cos) = SHIN_TILT_DEG.to_radians().psin_cos();
    let rise = LOW_HIPS.y - (ANKLE_M + SHIN * cos);
    assert!(rise < 0.0, "the knee stands over the hips on a low seat");
    let ahead = (THIGH_M * THIGH_M - rise * rise).sqrt() + SHIN * sin;
    for side in ["l", "r"] {
        let hip = joint_at(&sk, &pose, &format!("thigh_{side}"));
        let knee = joint_at(&sk, &pose, &format!("shin_{side}"));
        let ankle = joint_at(&sk, &pose, &format!("foot_{side}"));
        let before = joint_at(&sk, &standing, &format!("foot_{side}"));
        near(hip.y, LOW_HIPS.y, 0.01, "{side}: the hip on the cushion");
        within(
            ankle,
            Vec3::new(before.x, ANKLE_M, LOW_HIPS.z - ahead),
            0.01,
            "the ankle where the closed form puts it",
        );
        near(ankle.y, ANKLE_M, 0.01, "{side}: the sole on the floor");
        assert!(
            knee.y > hip.y + 0.05,
            "{side}: the knee {knee:?} up over the hip {hip:?}"
        );
        assert!(knee.z < hip.z, "{side}: the knee ahead of the hip");
        let leg = (ankle - hip).length();
        assert!(leg <= THIGH_M + SHIN + 1.0e-4, "{side}: {leg}");
    }
    let report = pose.report.seat.clone().expect("the report of the seat");
    near(report.hips_drop_m, 0.87 - LOW_HIPS.y, 1.0e-3, "the drop");
    assert_eq!(report.feet_miss_m.len(), 2);
    for miss in &report.feet_miss_m {
        assert!(*miss < 0.01, "a foot on the floor: {miss}");
    }
    // The head under the roof the seat's numbers fit; sat as today, it is through it.
    near(
        report.head_top_m,
        1.80 - (0.87 - LOW_HIPS.y),
        1.0e-3,
        "the head's top",
    );
    assert!(
        report.head_top_m < LOW_ROOF_M,
        "the head {} under the roof {LOW_ROOF_M}",
        report.head_top_m
    );
    let mut today = standing.clone();
    assert!(sk.sits(&mut today, &seated(Seat::Lap)));
    assert!(
        today.report.seat.as_ref().unwrap().head_top_m > LOW_ROOF_M,
        "sat as today, the head is through the roof"
    );
    finite(&sk, &pose, "the low seat");
    // The same inputs give the same bits.
    let mut again = standing.clone();
    assert!(sk.sits(&mut again, &motion));
    assert_eq!(
        common::bits(&again.palette(&sk)),
        common::bits(&pose.palette(&sk))
    );
}

#[test]
fn a_seat_s_foot_point_puts_the_soles_there() {
    let sk = skeleton();
    let clips = stance_clips(&sk.rig, &clips());
    let standing = sk.stance(&clips, &Motion::default());
    // A foot rest 5 cm over the floor, 0.35 m ahead of the base; the hips 0.45 m up.
    let (hips, feet) = (Vec3::new(0.0, 0.45, 0.1), Vec3::new(0.0, 0.05, -0.35));
    let mut pose = standing.clone();
    assert!(sk.sits(&mut pose, &fitted(true, hips, Some(feet))));
    within(
        hips_mid(&sk, &pose, "thigh_l", "thigh_r"),
        hips,
        0.01,
        "the hips",
    );
    for side in ["l", "r"] {
        let ankle = joint_at(&sk, &pose, &format!("foot_{side}"));
        let before = joint_at(&sk, &standing, &format!("foot_{side}"));
        within(
            ankle,
            Vec3::new(before.x, feet.y + ANKLE_M, feet.z),
            0.01,
            "the ankle over the foot point",
        );
    }
    finite(&sk, &pose, "the foot point");
}

#[test]
fn a_cushion_the_legs_cannot_reach_down_from_says_how_far_the_feet_miss() {
    let sk = skeleton();
    let clips = stance_clips(&sk.rig, &clips());
    let mut pose = sk.stance(&clips, &Motion::default());
    // Hips 1.2 m over the floor: the legs of 0.87 m hang, the feet short of it.
    assert!(sk.sits(&mut pose, &fitted(false, Vec3::new(0.0, 1.2, 0.0), None)));
    let report = pose.report.seat.clone().unwrap();
    for miss in &report.feet_miss_m {
        assert!(*miss > 0.2, "the foot misses the floor: {miss}");
    }
    for side in ["l", "r"] {
        let hip = joint_at(&sk, &pose, &format!("thigh_{side}"));
        let ankle = joint_at(&sk, &pose, &format!("foot_{side}"));
        assert!((ankle - hip).length() <= THIGH_M + SHIN + 1.0e-4);
    }
    finite(&sk, &pose, "out of reach");
}

#[test]
fn a_fit_that_cannot_be_sat_on_is_sat_on_as_today_and_a_standing_seat_is_left_standing() {
    let sk = skeleton();
    let clips = stance_clips(&sk.rig, &clips());
    let standing = sk.stance(&clips, &Motion::default());
    let mut today = standing.clone();
    assert!(sk.sits(&mut today, &seated(Seat::Lap)));
    for hips in [
        Vec3::new(f32::NAN, 0.4, 0.0),
        Vec3::new(0.0, f32::INFINITY, 0.0),
        Vec3::new(0.0, 0.4, 1.0e9),
    ] {
        let mut pose = standing.clone();
        assert!(sk.sits(&mut pose, &fitted(false, hips, None)));
        assert_eq!(
            common::bits(&pose.palette(&sk)),
            common::bits(&today.palette(&sk)),
            "{hips:?}: as a seat of today"
        );
        assert_eq!(pose.fit, today.fit);
    }
    // Feet that are not a number are the floor.
    let mut floor = standing.clone();
    assert!(sk.sits(&mut floor, &fitted(false, LOW_HIPS, None)));
    let mut nan_feet = standing.clone();
    assert!(sk.sits(
        &mut nan_feet,
        &fitted(false, LOW_HIPS, Some(Vec3::splat(f32::NAN)))
    ));
    assert_eq!(
        common::bits(&nan_feet.palette(&sk)),
        common::bits(&floor.palette(&sk))
    );
    // Standing in a seat: the stance pose, to the bit.
    let mut pose = standing.clone();
    assert!(!sk.sits(&mut pose, &seated(Seat::Stand)));
    assert_eq!(
        common::bits(&pose.palette(&sk)),
        common::bits(&standing.palette(&sk))
    );
    assert_eq!(pose.fit, standing.fit);
    assert!(pose.report.seat.is_none());
    assert!(Seat::Stand.is_seated() && !Seat::None.is_seated());
}

#[test]
fn the_host_s_seat_is_made_from_what_the_world_says_of_it() {
    use gamecraft_world::SeatFit as WorldFit;
    assert_eq!(Seat::of(None), Seat::None);
    assert_eq!(Seat::of(Some((false, false, None))), Seat::Lap);
    assert_eq!(Seat::of(Some((true, false, None))), Seat::Wheel);
    let fit = WorldFit {
        hips: [0.0, 0.35, 0.1],
        feet: Some([0.0, 0.0, -0.4]),
    };
    assert_eq!(Seat::of(Some((false, true, Some(fit)))), Seat::Stand);
    assert_eq!(Seat::of(Some((false, true, None))), Seat::Stand);
    assert_eq!(
        Seat::of(Some((true, false, Some(fit)))),
        Seat::Fitted(SeatFit {
            wheel: true,
            hips: Vec3::new(0.0, 0.35, 0.1),
            feet: Some(Vec3::new(0.0, 0.0, -0.4)),
        })
    );
}

/// The engine's mannequin on the low seat of a cab: the hips on the cushion, the feet on the
/// floor, the knees up, the head under the roof, the hands at the wheel for a driver.
#[test]
fn the_engine_s_mannequin_sits_on_a_low_seat_under_a_low_roof() {
    let (sk, clips) = mannequin();
    for wheel in [false, true] {
        let motion = fitted(wheel, LOW_HIPS, None);
        let mut pose = sk.stance(&clips, &motion);
        assert!(sk.sits(&mut pose, &motion), "{wheel}: the body sits");
        within(
            hips_mid(&sk, &pose, "thigh_l", "thigh_r"),
            LOW_HIPS,
            0.01,
            "the hips on the cushion",
        );
        let report = pose.report.seat.clone().expect("the report of the seat");
        for miss in &report.feet_miss_m {
            assert!(*miss < 0.01, "{wheel}: a foot on the floor: {miss}");
        }
        for side in ["l", "r"] {
            let hip = joint_at(&sk, &pose, &format!("thigh_{side}"));
            let knee = joint_at(&sk, &pose, &format!("calf_{side}"));
            assert!(knee.y > hip.y, "{wheel} {side}: the knee up");
        }
        assert!(
            report.head_top_m < LOW_ROOF_M,
            "{wheel}: the head {} under the roof",
            report.head_top_m
        );
        if wheel {
            for miss in &report.hands_miss_m {
                assert!(*miss < 0.05, "a hand at the wheel: {miss}");
            }
        }
        finite(&sk, &pose, "the mannequin on a low seat");
    }
}

// --------------------------------------------------- a low cabin, a clip and the hands' points

/// The inside of a low cabin, floor to roof, metres (request 119).
const CABIN_M: f32 = 1.153;

/// The lowest and the highest point of the skin of `pose` over the entity's base, metres.
fn skin_span(data: &ModelData, sk: &Skeleton, pose: &StancePose) -> (f32, f32) {
    let palette = pose.palette(sk);
    let mut span = (f32::INFINITY, f32::NEG_INFINITY);
    for prim in data.prims.iter().filter(|p| p.skin == Some(0)) {
        for (i, position) in prim.positions.iter().enumerate() {
            let mut at = Vec3::ZERO;
            for (joint, weight) in prim.joints[i].iter().zip(prim.weights[i]) {
                at += weight * palette[usize::from(*joint)].transform_point3((*position).into());
            }
            span = (span.0.min(at.y), span.1.max(at.y));
        }
    }
    span
}

/// The seat of a low cabin with its numbers written down: the hips 0.25 m over the floor, the
/// feet out ahead. The soles are on the floor, the hips on the cushion and the head under a
/// roof 1.153 m over the floor, which today's one sitting pose goes through.
#[test]
fn a_seated_body_fits_a_cabin_of_1153_mm() {
    let (sk, clips) = mannequin();
    let bytes = std::fs::read(repo("examples/characters/mannequin.glb")).unwrap();
    let data = model::parse(&bytes, &|_: &str| None).unwrap();
    let hips = Vec3::new(0.0, 0.25, 0.1);
    let feet = Vec3::new(0.0, 0.0, -0.65);
    for wheel in [false, true] {
        let motion = fitted(wheel, hips, Some(feet));
        let mut pose = sk.stance(&clips, &motion);
        assert!(sk.sits(&mut pose, &motion));
        let report = pose.report.seat.clone().unwrap();
        println!(
            "head top {} m, feet miss {:?}",
            report.head_top_m, report.feet_miss_m
        );
        assert!(
            report.head_top_m < CABIN_M,
            "{wheel}: {}",
            report.head_top_m
        );
        within(
            hips_mid(&sk, &pose, "thigh_l", "thigh_r"),
            hips,
            0.01,
            "the hips on the cushion",
        );
        for miss in &report.feet_miss_m {
            assert!(*miss < 0.01, "{wheel}: a foot off its point by {miss}");
        }
        // The skin itself: the soles on the floor, nothing of the body through the roof.
        let (low, high) = skin_span(&data, &sk, &pose);
        println!("the skin from {low} to {high} m over the floor");
        assert!(low.abs() < 0.03, "{wheel}: the soles at {low}");
        assert!(high < CABIN_M, "{wheel}: the head at {high}");
    }
    let today = seated(Seat::Lap);
    let mut pose = sk.stance(&clips, &today);
    assert!(sk.sits(&mut pose, &today));
    assert!(pose.report.seat.unwrap().head_top_m > CABIN_M + 0.1);
}

/// A seat's own clip keeps its legs and its trunk: with a cushion only the whole body moves,
/// and with a foot point too the legs are folded to it.
#[test]
fn a_clip_s_pose_is_kept_and_only_moved_to_the_cushion() {
    let (sk, clips) = mannequin();
    let asked = Asked {
        clip: true,
        ..Asked::default()
    };
    let plain = seated(Seat::Lap);
    let posed = sk.stance(&clips, &plain);
    let mut kept = posed.clone();
    sk.sits_as(&mut kept, &plain, &asked);
    for (a, b) in kept.palette(&sk).iter().zip(posed.palette(&sk)) {
        assert!(a.abs_diff_eq(b, 1.0e-4), "nothing moves without a cushion");
    }
    let motion = fitted(true, LOW_HIPS, None);
    let mut moved = posed.clone();
    assert!(sk.sits_as(&mut moved, &motion, &asked));
    let by = LOW_HIPS - hips_mid(&sk, &posed, "thigh_l", "thigh_r");
    for name in ["thigh_l", "calf_l", "foot_r", "hand_l", "hand_r", "head"] {
        within(
            joint_at(&sk, &moved, name),
            joint_at(&sk, &posed, name) + by,
            1.0e-3,
            name,
        );
    }
    let motion = fitted(true, LOW_HIPS, Some(Vec3::new(0.0, 0.0, -0.5)));
    let mut folded = posed.clone();
    assert!(sk.sits_as(&mut folded, &motion, &asked));
    for miss in folded.report.seat.unwrap().feet_miss_m {
        assert!(miss < 0.01, "{miss}");
    }
}

/// The palms go where the seat's points are, whichever way the body is posed, and nothing but
/// the arms moves for it.
#[test]
fn the_palms_hold_the_points_of_the_seat() {
    let (sk, clips) = mannequin();
    for (seat, up, ahead) in [
        (Seat::Stand, 1.25, -0.35),
        (Seat::Lap, 0.75, -0.4),
        (
            Seat::Fitted(SeatFit {
                wheel: true,
                hips: LOW_HIPS,
                feet: None,
            }),
            0.75,
            -0.3,
        ),
    ] {
        let motion = seated(seat);
        let mut free = sk.stance(&clips, &motion);
        sk.sits(&mut free, &motion);
        for turn in [-0.12_f32, 0.0, 0.12] {
            let hands = [
                Some(Vec3::new(-0.15, up + turn, ahead)),
                Some(Vec3::new(0.15, up - turn, ahead)),
            ];
            let mut held = sk.stance(&clips, &motion);
            assert!(sk.sits_as(&mut held, &motion, &Asked { clip: false, hands }));
            finite(&sk, &held, "hands on the vehicle");
            for (side, point) in ["l", "r"].into_iter().zip(hands.into_iter().flatten()) {
                let wrist = joint_at(&sk, &held, &format!("hand_{side}"));
                near(
                    (point - wrist).length(),
                    GRIP_WRIST_M,
                    0.015,
                    "the wrist a palm short of its point",
                );
            }
            for name in ["thigh_l", "foot_l", "foot_r", "head"] {
                within(
                    joint_at(&sk, &held, name),
                    joint_at(&sk, &free, name),
                    1.0e-4,
                    name,
                );
            }
        }
    }
    // A point that is no number, or out of all reach, is not asked.
    let place = gamecraft_sim::SeatPlace {
        vehicle: gamecraft_world::EntityId(1),
        index: 0,
        hands: [Some([f64::NAN, 1.0, 0.0]), Some([0.0, 1.0e9, 0.0])],
    };
    assert!(!Asked::of(Some(&place), false).holds());
}

// ------------------------------------------------------------------------- on the GPU

mod stills {
    use super::*;
    use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, headless_gpu};
    use gamecraft_world::{
        Character, Component, EntityDraft, EntityId, Model, ModelCollider, Shape, ShapeKind,
        Terrain, TerrainSource, World,
    };
    use std::collections::BTreeMap;
    use std::sync::{Mutex, MutexGuard, OnceLock};

    const BODY: &str = "characters/mannequin.glb";
    static SERIAL: Mutex<()> = Mutex::new(());

    fn gpu() -> Option<(MutexGuard<'static, ()>, WorldRenderer)> {
        static GPU: OnceLock<Result<(wgpu::Device, wgpu::Queue), String>> = OnceLock::new();
        let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        match GPU.get_or_init(|| headless_gpu().map_err(|e| e.to_string())) {
            Ok((device, queue)) => Some((
                guard,
                WorldRenderer::new_for_stills(device.clone(), queue.clone()),
            )),
            Err(e) => {
                if std::env::var("GAMECRAFT_REQUIRE_GPU").as_deref() == Ok("1") {
                    panic!("GAMECRAFT_REQUIRE_GPU=1 but there is no GPU: {e}");
                }
                println!("skipping GPU test: {e}");
                None
            }
        }
    }

    fn slab(world: &mut World, name: &str, at: [f64; 3], size: [f64; 3], color: [f32; 3]) {
        world
            .add_entity(EntityDraft {
                name: name.into(),
                position: at,
                components: vec![Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size,
                    color,
                    ..Shape::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap();
    }

    /// A flat world with a cab's floor at the origin's height, a low seat's cushion under the
    /// hips, a back rest behind them and a roof `LOW_ROOF_M` over the floor, open on the
    /// camera's side; the mannequin at the origin.
    fn cab(roof: bool) -> (World, EntityId, gamecraft_world::HeightField) {
        let mut world = World::new("seat", 1);
        let terrain = Terrain::new(64.0, 1.0, TerrainSource::Flat { height_m: 0.0 });
        let hf = terrain.build().unwrap();
        world.terrain = Some(terrain);
        world.environment.time_of_day_h = 14.0;
        world.environment.wind_speed_mps = 0.0;
        world.environment.cloud_cover = 1.0;
        // The cushion's top a hand under the hips' joints.
        let top = f64::from(LOW_HIPS.y) - 0.1;
        slab(
            &mut world,
            "cushion",
            [0.0, 0.0, f64::from(LOW_HIPS.z) + 0.05],
            [0.5, top, 0.45],
            [0.25, 0.3, 0.2],
        );
        slab(
            &mut world,
            "back",
            [0.0, top, f64::from(LOW_HIPS.z) + 0.3],
            [0.5, 0.6, 0.06],
            [0.25, 0.3, 0.2],
        );
        if roof {
            slab(
                &mut world,
                "roof",
                [0.0, f64::from(LOW_ROOF_M), -0.2],
                [1.4, 0.05, 1.6],
                [0.45, 0.45, 0.4],
            );
        }
        let id = world
            .add_entity(EntityDraft {
                name: "Crew".into(),
                position: [0.0; 3],
                components: vec![
                    Component::Model(Model {
                        asset: BODY.into(),
                        scale: 1.0,
                        solid: false,
                        collider: ModelCollider::Box,
                        visible: true,
                        lod_distances_m: None,
                        draw_distance_m: None,
                        attachments: Vec::new(),
                        wears: Vec::new(),
                        emissive: None,
                    }),
                    Component::Character(Character::default()),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        (world, id, hf)
    }

    fn still(r: &mut WorldRenderer, camera: Camera) -> Picture {
        r.render(&PictureRequest {
            width: 1280,
            height: 720,
            camera,
            time_s: 0.0,
            shadow_filter: None,
            exposure: None,
        })
        .unwrap()
    }

    fn evidence(name: &str, p: &Picture) {
        let dir = std::env::var_os("GAMECRAFT_OUT_DIR")
            .map_or_else(|| repo("out"), std::path::PathBuf::from)
            .join("seat-poses-evidence");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(
            &path,
            gamecraft_render::encode_png(&p.rgba, p.width, p.height).unwrap(),
        )
        .unwrap();
        println!("wrote {}", path.display());
    }

    /// The mannequin on the low seat of a cab, seen from its side, sat as today (its head
    /// through the roof) and fitted to the seat (hips on the cushion, knees up, the head
    /// under the roof); and a gunner standing in a seat. The renderer draws the palette the
    /// maths gives, and the stills are the evidence.
    #[test]
    fn stills_of_a_low_seat_and_a_standing_gunner() {
        let Some((_gpu, mut r)) = gpu() else {
            return;
        };
        let bytes = std::fs::read(repo("examples/characters/mannequin.glb")).unwrap();
        r.provide_asset(BODY, bytes);
        let side = Camera {
            position: [3.2, 1.0, -0.4],
            target: [0.0, 0.75, -0.1],
            fov_y_deg: 45.0,
        };
        let mut pictures = Vec::new();
        for (name, roof, seat) in [
            ("low-seat-today.png", true, Seat::Lap),
            (
                "low-seat-fitted.png",
                true,
                Seat::Fitted(SeatFit {
                    wheel: false,
                    hips: LOW_HIPS,
                    feet: None,
                }),
            ),
            ("standing-gunner.png", false, Seat::Stand),
        ] {
            let (world, id, hf) = cab(roof);
            assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new(), "{name}");
            r.set_bodies(BTreeMap::from([(
                id,
                gamecraft_render::rig::BodyMotion {
                    seat,
                    ..gamecraft_render::rig::BodyMotion::default()
                },
            )]));
            let picture = still(&mut r, side);
            evidence(name, &picture);
            assert!(
                r.character_palette(id).is_some(),
                "{name}: the body is posed"
            );
            pictures.push(picture);
        }
        // The fitted seat draws another body than today's.
        let differing = pictures[0]
            .rgba
            .chunks(4)
            .zip(pictures[1].rgba.chunks(4))
            .filter(|(a, b)| a != b)
            .count();
        assert!(
            differing > 1000,
            "the two seated stills differ: {differing}"
        );
    }
}

fn origin(mats: &[Mat4], i: usize) -> Vec3 {
    mats.get(i)
        .map_or(Vec3::ZERO, |m| m.transform_point3(Vec3::ZERO))
}
