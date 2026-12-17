//! Feet on uneven ground (`docs/design/animation.md`, *Feet on uneven ground*;
//! `gamecraft_render::foot_ik`): the numbers, on mannequins built in code and on the
//! engine's own mannequin (`examples/characters/mannequin.glb`). Pure maths: no GPU, nothing
//! drawn.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::{THIGH_R, bits, clips, locomotion_clips, stance_clips};
use gamecraft_math::Portable;
use gamecraft_render::foot_ik::{
    FOOT_TILT_MAX_DEG, FootGround, GROUND_LIMIT_M, GroundUnderFoot, PELVIS_DROP_MAX_M,
    SWING_LIFT_TO_M,
};
use gamecraft_render::locomotion::{LocomotionClips, LocomotionState};
use gamecraft_render::model::{self, ModelData};
use gamecraft_render::pose::{Motion, POSE_PRONE_UPRIGHT, Pose, Skeleton, StanceClips, StancePose};
use gamecraft_render::rig::{CharacterRig, LEGS};
use gamecraft_sim::{Input, Sim, Stance};
use gamecraft_world::Character;
use glam::{Mat4, Quat, Vec3};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The slope of the tests, degrees: rising towards the character's right (+X).
const SLOPE_DEG: f32 = 20.0;
/// The ankle's height over its sole in the box mannequin, metres.
const SOLE_M: f32 = 0.08;
const LEG_M: f32 = common::THIGH + common::SHIN;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn mannequin() -> (Skeleton, StanceClips) {
    let sk = common::skeleton();
    sk.check().expect("a valid skeleton");
    let clips = stance_clips(&sk.rig, &clips());
    (sk, clips)
}

/// The engine's mannequin, as the renderer reads it.
fn body() -> ModelData {
    let bytes = std::fs::read(repo().join("examples/characters/mannequin.glb")).unwrap();
    model::parse(&bytes, &|_: &str| None).expect("the model reads")
}

fn standing(upright: f32) -> Motion {
    Motion {
        upright,
        ..Motion::default()
    }
}

/// The stance pose of the box mannequin, standing.
fn stand(sk: &Skeleton, clips: &StanceClips, upright: f32) -> StancePose {
    sk.stance(clips, &standing(upright))
}

fn joint_at(sk: &Skeleton, pose: &StancePose, name: &str) -> Vec3 {
    pose.joint_position(sk, sk.joint(name).unwrap()).unwrap()
}

/// Where a joint's up points, model axes after the fit (a uniform scale).
fn up_of(sk: &Skeleton, pose: &StancePose, name: &str) -> Vec3 {
    let g = sk.globals(&pose.pose);
    g[sk.joint(name).unwrap()]
        .transform_vector3(Vec3::Y)
        .normalize()
}

/// A leg's length: hip to ankle, metres.
fn leg(sk: &Skeleton, pose: &StancePose, side: &str) -> f32 {
    (joint_at(sk, pose, &format!("foot_{side}")) - joint_at(sk, pose, &format!("thigh_{side}")))
        .length()
}

/// The sole under an ankle of the box mannequin: the point [`SOLE_M`] below it in the foot's
/// own axes.
fn sole(sk: &Skeleton, pose: &StancePose, name: &str) -> Vec3 {
    let ankle = joint_at(sk, pose, name);
    ankle - up_of(sk, pose, name) * SOLE_M
}

/// The slope's height at `x`, metres over the entity's position.
fn slope(x: f32) -> f32 {
    x * SLOPE_DEG.to_radians().ptan()
}

/// The slope's unit normal, rising towards +X, in the model's axes.
fn slope_normal() -> Vec3 {
    Vec3::new(
        -SLOPE_DEG.to_radians().psin(),
        SLOPE_DEG.to_radians().pcos(),
        0.0,
    )
}

fn normal_array(n: Vec3) -> [f32; 3] {
    let a = n.to_array();
    [a[0], a[1], a[2]]
}

/// The ground under the feet of `pose` on `height` (a function of x and z), as the host would
/// hand it after a picture: sampled under where each ankle stands, the normal `normal`.
fn ground_under(
    sk: &Skeleton,
    pose: &StancePose,
    height: impl Fn(f32, f32) -> f32,
    normal: Vec3,
) -> FootGround {
    FootGround {
        feet: LEGS
            .iter()
            .map(|[_, _, foot]| {
                let at = joint_at(sk, pose, foot);
                Some(GroundUnderFoot {
                    height_m: height(at.x, at.z),
                    normal: normal_array(normal),
                })
            })
            .collect(),
    }
}

/// Level ground under the feet of `pose`.
fn level(sk: &Skeleton, pose: &StancePose) -> FootGround {
    ground_under(sk, pose, |_, _| 0.0, Vec3::Y)
}

/// The slope under the feet of `pose`.
fn slope_under(sk: &Skeleton, pose: &StancePose) -> FootGround {
    ground_under(sk, pose, |x, _| slope(x), slope_normal())
}

/// Flat ground at `right_m` under the right foot and 0 under the left: a step.
fn step_under(right_m: f32) -> FootGround {
    FootGround {
        feet: LEGS
            .iter()
            .enumerate()
            .map(|(i, _)| {
                Some(GroundUnderFoot {
                    height_m: if i == 1 { right_m } else { 0.0 },
                    normal: [0.0, 1.0, 0.0],
                })
            })
            .collect(),
    }
}

/// How far a sole is from the slope, signed (negative: in it).
fn over_slope(p: Vec3) -> f32 {
    p.y - slope(p.x)
}

/// The palette rows of one leg: thigh, shin, foot.
fn leg_rows(sk: &Skeleton, pose: &StancePose, side: &str) -> [Mat4; 3] {
    let palette = pose.palette(sk);
    [
        palette[sk.joint(&format!("thigh_{side}")).unwrap()],
        palette[sk.joint(&format!("shin_{side}")).unwrap()],
        palette[sk.joint(&format!("foot_{side}")).unwrap()],
    ]
}

/// The angle between two directions, radians.
fn angle_between(a: Vec3, b: Vec3) -> f32 {
    a.normalize_or_zero()
        .dot(b.normalize_or_zero())
        .clamp(-1.0, 1.0)
        .pacos()
}

fn near(a: f32, b: f32, tol: f32, what: &str) {
    assert!(
        (a - b).abs() < tol,
        "{what}: {a} against {b} (tolerance {tol})"
    );
}

/// On level ground nothing moves: the palette is the one without the correction, to the bit,
/// and the report says so.
#[test]
fn level_ground_leaves_the_pose_as_it_was_to_the_bit() {
    let (sk, clips) = mannequin();
    for upright in [1.0, 0.55] {
        let plain = stand(&sk, &clips, upright);
        let mut fixed = plain.clone();
        let ground = level(&sk, &plain);
        assert!(!sk.feet_on(&mut fixed, &ground, &standing(upright)));
        assert_eq!(bits(&plain.palette(&sk)), bits(&fixed.palette(&sk)));
        assert_eq!(plain.fit, fixed.fit);
        assert_eq!(fixed.report.pelvis_drop_m, 0.0);
        assert_eq!(
            fixed.report.feet.len(),
            2,
            "one entry per leg, saying nothing"
        );
        for foot in &fixed.report.feet {
            assert_eq!(
                (foot.offset_m, foot.tilt_deg, foot.share, foot.miss_m),
                (0.0, 0.0, 1.0, 0.0)
            );
        }
        assert_eq!(fixed.report.head_miss_m, plain.report.head_miss_m);
        assert_eq!(fixed.report.foot_miss_m, plain.report.foot_miss_m);
    }
}

/// On a 20 degree slope across the facing both soles are on the ground and both feet on the
/// slope's normal; the pelvis comes down by the computed amount, so the foot on the low side
/// keeps the length of its leg and the other knee bends; nothing is longer than it was.
#[test]
fn a_slope_across_the_facing_plants_both_feet() {
    let (sk, clips) = mannequin();
    let plain = stand(&sk, &clips, 1.0);
    let mut fixed = plain.clone();
    let ground = slope_under(&sk, &plain);
    assert!(sk.feet_on(&mut fixed, &ground, &standing(1.0)));

    // The left foot is on the low side: the ground there is the slope under its ankle, and
    // the ankle keeps its height over the sole, over the cosine of the slope (the sole is
    // turned with the slope). The pelvis comes down by as much as that foot is asked down.
    let low = slope(joint_at(&sk, &plain, "foot_l").x);
    let cos = SLOPE_DEG.to_radians().pcos();
    let asked = low + SOLE_M * (1.0 / cos - 1.0);
    let drop = -asked;
    assert!(drop > 0.03 && drop < 0.05, "the computed drop {drop}");
    near(
        joint_at(&sk, &fixed, "hips").y,
        0.95 - drop,
        1e-4,
        "the pelvis",
    );
    near(fixed.report.pelvis_drop_m, drop, 1e-5, "the reported drop");
    near(
        fixed.report.feet[0].offset_m,
        asked,
        1e-5,
        "the left ankle's offset",
    );
    near(
        fixed.report.feet[1].offset_m,
        slope(joint_at(&sk, &plain, "foot_r").x) + SOLE_M * (1.0 / cos - 1.0),
        1e-5,
        "the right ankle's offset",
    );

    for (side, i) in [("l", 0), ("r", 1)] {
        let foot = format!("foot_{side}");
        let sole = sole(&sk, &fixed, &foot);
        near(
            over_slope(sole),
            0.0,
            0.01,
            &format!("the {side} sole on the ground"),
        );
        let up = up_of(&sk, &fixed, &foot);
        assert!(
            up.dot(slope_normal()) > (2.0f32).to_radians().pcos(),
            "the {side} foot on the normal: up {up:?}, angle {}",
            up.dot(slope_normal()).pacos().to_degrees()
        );
        near(
            fixed.report.feet[i].tilt_deg,
            SLOPE_DEG,
            1e-3,
            &format!("the {side} foot's turn"),
        );
        assert_eq!(fixed.report.feet[i].share, 1.0);
        assert!(
            fixed.report.feet[i].miss_m < 1e-6,
            "both reached: {:?}",
            fixed.report.feet
        );
    }
    // The low leg keeps its length; the high knee bends forward; nothing is longer.
    near(leg(&sk, &fixed, "l"), LEG_M, 1e-4, "the low leg");
    assert!(leg(&sk, &fixed, "r") < LEG_M - 0.05, "the high leg folds");
    assert!(
        joint_at(&sk, &fixed, "shin_r").z < -0.05,
        "the knee forward"
    );
    for side in ["l", "r"] {
        assert!(
            leg(&sk, &fixed, side) <= LEG_M + 1e-4,
            "never longer than its bones"
        );
    }
    // The head came down with the pelvis, and the report says how far it now is.
    near(
        joint_at(&sk, &fixed, "head").y - joint_at(&sk, &plain, "head").y,
        -drop,
        1e-4,
        "the head",
    );
    near(
        fixed.report.head_miss_m,
        drop,
        1e-3,
        "the head's miss is the drop",
    );
    // Everything is finite.
    assert!(fixed.fit.is_finite() && fixed.palette(&sk).iter().all(|m| m.is_finite()));
    // The same inputs give the same bits.
    let again = {
        let mut p = plain.clone();
        sk.feet_on(&mut p, &ground, &standing(1.0));
        p
    };
    assert_eq!(bits(&fixed.palette(&sk)), bits(&again.palette(&sk)));
    assert_eq!(fixed.fit.to_cols_array(), again.fit.to_cols_array());
}

/// The normal may come in world axes: turned into the model's by the facing, it is the same
/// correction.
#[test]
fn the_normal_is_turned_by_the_facing() {
    let (sk, clips) = mannequin();
    let plain = stand(&sk, &clips, 1.0);
    let mut model_axes = plain.clone();
    sk.feet_on(&mut model_axes, &slope_under(&sk, &plain), &standing(1.0));
    // Facing west (yaw 90): the model's +X points along world -Z, so a slope rising towards
    // world -Z rises towards the model's right.
    let world = ground_under(
        &sk,
        &plain,
        |x, _| slope(x),
        Vec3::new(
            0.0,
            SLOPE_DEG.to_radians().pcos(),
            SLOPE_DEG.to_radians().psin(),
        ),
    );
    let turned = world.in_axes_of(90.0);
    println!(
        "world {:?}\nmodel {:?}\nturned {:?}",
        world.feet,
        slope_under(&sk, &plain).feet,
        turned.feet
    );
    let mut fixed = plain.clone();
    sk.feet_on(&mut fixed, &turned, &standing(1.0));
    println!(
        "fit {:?} {:?} head {:?} {:?}",
        fixed.fit,
        model_axes.fit,
        joint_at(&sk, &fixed, "foot_l"),
        joint_at(&sk, &model_axes, "foot_l")
    );
    for ((a, b), joint) in fixed
        .palette(&sk)
        .iter()
        .zip(model_axes.palette(&sk))
        .zip(&sk.joints)
    {
        let d = (*a - b).to_cols_array();
        assert!(
            d.iter().all(|x| x.abs() < 1e-5),
            "{}: {d:?} {:?} {:?}",
            joint.name,
            fixed.report,
            model_axes.report
        );
    }
    near(
        fixed.report.pelvis_drop_m,
        model_axes.report.pelvis_drop_m,
        1e-5,
        "the same drop",
    );
}

/// A 0.3 m step under one foot: a step up folds that leg and leaves the other as it was, to
/// the bit; a step down brings the pelvis down by the step, so that the leg over the step
/// keeps its length and the other folds; no leg is longer than its rest length, and both
/// soles are on their ground.
#[test]
fn a_step_under_one_foot() {
    let (sk, clips) = mannequin();
    let plain = stand(&sk, &clips, 1.0);

    // A step up under the right foot.
    let mut up = plain.clone();
    assert!(sk.feet_on(&mut up, &step_under(0.3), &standing(1.0)));
    assert_eq!(
        up.report.pelvis_drop_m, 0.0,
        "the pelvis stays: the larger drop is nothing"
    );
    near(joint_at(&sk, &up, "hips").y, 0.95, 1e-5, "the pelvis");
    near(
        joint_at(&sk, &up, "foot_r").y,
        0.08 + 0.3,
        1e-4,
        "the right ankle on the step",
    );
    near(leg(&sk, &up, "r"), 0.87 - 0.38, 1e-4, "the right leg folds");
    assert!(joint_at(&sk, &up, "shin_r").z < -0.2, "the knee forward");
    near(leg(&sk, &up, "l"), LEG_M, 1e-6, "the left leg");
    let (a, b) = (leg_rows(&sk, &plain, "l"), leg_rows(&sk, &up, "l"));
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(
            x.to_cols_array(),
            y.to_cols_array(),
            "the left leg untouched, to the bit"
        );
    }
    near(
        sole(&sk, &up, "foot_r").y,
        0.3,
        0.01,
        "the right sole on the step",
    );
    near(
        sole(&sk, &up, "foot_l").y,
        0.0,
        1e-5,
        "the left sole on the ground",
    );
    for side in ["l", "r"] {
        assert!(
            leg(&sk, &up, side) <= LEG_M + 1e-4,
            "never longer than its bones"
        );
    }
    near(
        up.report.feet[1].offset_m,
        0.3,
        1e-5,
        "the right foot's offset",
    );
    assert_eq!(up.report.feet[0].offset_m, 0.0);

    // A step down under the right foot.
    let mut down = plain.clone();
    assert!(sk.feet_on(&mut down, &step_under(-0.3), &standing(1.0)));
    near(
        down.report.pelvis_drop_m,
        0.3,
        1e-5,
        "the pelvis comes down by the step",
    );
    near(
        joint_at(&sk, &down, "hips").y,
        0.95 - 0.3,
        1e-5,
        "the pelvis",
    );
    near(
        joint_at(&sk, &down, "foot_r").y,
        0.08 - 0.3,
        1e-4,
        "the right ankle over the step",
    );
    near(
        leg(&sk, &down, "r"),
        LEG_M,
        1e-4,
        "the leg over the step keeps its length",
    );
    near(
        leg(&sk, &down, "l"),
        0.87 - 0.3 - 0.08,
        1e-4,
        "the left leg folds",
    );
    assert!(joint_at(&sk, &down, "shin_l").z < -0.2, "the knee forward");
    near(
        sole(&sk, &down, "foot_r").y,
        -0.3,
        0.01,
        "the right sole on the lower ground",
    );
    near(
        sole(&sk, &down, "foot_l").y,
        0.0,
        0.01,
        "the left sole on the ground",
    );
    for side in ["l", "r"] {
        assert!(
            leg(&sk, &down, side) <= LEG_M + 1e-4,
            "never longer than its rest length"
        );
    }
    near(
        down.report.feet[1].offset_m,
        -0.3,
        1e-5,
        "the right foot's offset",
    );
    assert_eq!(down.report.feet[0].offset_m, 0.0);
    assert!(down.report.feet[1].miss_m < 1e-6);

    // Deeper than the pelvis may come: the leg reaches as far as it does and the miss is said.
    let mut deep = plain.clone();
    assert!(sk.feet_on(&mut deep, &step_under(-1.0), &standing(1.0)));
    near(
        deep.report.pelvis_drop_m,
        PELVIS_DROP_MAX_M,
        1e-5,
        "the drop is capped",
    );
    assert!(deep.report.feet[1].miss_m > 0.5, "{:?}", deep.report.feet);
    assert!(deep.fit.is_finite());
}

/// A foot in its swing, lifted by its clip, is untouched: on a step under it nothing of its
/// leg moves, to the bit; on a slope it keeps the height its clip gave it, and only bends to
/// let the pelvis drop.
#[test]
fn a_foot_in_its_swing_is_untouched() {
    let (sk, clips) = mannequin();
    // The right leg swings high: the thigh 45 degrees forward, the shin straight with it.
    let mut locals = common::rest();
    locals[THIGH_R].rotation = Quat::from_rotation_x((45.0f32).to_radians()).to_array();
    let motion = standing(1.0);
    let plain = sk.in_posture(
        &Pose {
            locals: locals.clone(),
        },
        &motion,
    );
    let lifted = joint_at(&sk, &plain, "foot_r").y - 0.08;
    assert!(lifted > SWING_LIFT_TO_M, "the clip lifts the foot {lifted}");

    // Over a step under it, with the other foot on level ground: nothing has to move, and
    // nothing does, to the bit.
    let mut on_step = plain.clone();
    assert!(!sk.feet_on(&mut on_step, &step_under(0.3), &motion));
    assert_eq!(bits(&on_step.palette(&sk)), bits(&plain.palette(&sk)));
    assert_eq!(on_step.report.feet[1].share, 0.0);
    assert_eq!(on_step.report.feet[1].offset_m, 0.0);
    assert_eq!(on_step.report.feet[1].tilt_deg, 0.0);
    assert_eq!(
        on_step.report.feet[0].share, 1.0,
        "the other foot is planted"
    );
    // The planted foot's leg is corrected as it would be with both feet down: on a step
    // under the swing foot, a slope under both.
    let mut both = stand(&sk, &clips, 1.0);
    sk.feet_on(&mut both, &step_under(0.3), &motion);

    let mut on_slope = plain.clone();
    assert!(sk.feet_on(&mut on_slope, &slope_under(&sk, &plain), &motion));
    let (before, after) = (
        joint_at(&sk, &plain, "foot_r"),
        joint_at(&sk, &on_slope, "foot_r"),
    );
    near(
        (after - before).length(),
        0.0,
        1e-5,
        "the swing foot keeps its place",
    );
    assert!(on_slope.report.pelvis_drop_m > 0.03);
    assert_eq!(on_slope.report.feet[1].tilt_deg, 0.0);
    assert_eq!(on_slope.report.feet[1].share, 0.0);
    assert_eq!(
        on_slope.report.feet[1].miss_m, 0.0,
        "the swing leg bent to let the pelvis drop"
    );
    assert!(
        joint_at(&sk, &on_slope, "shin_r").z < joint_at(&sk, &plain, "shin_r").z,
        "the knee bent on"
    );
}

/// Nothing is done in the air, for a prone body, without legs or where the host handed no
/// ground: the pose is the one without, to the bit, and the report's feet are empty. What is
/// handed is made safe: a height that is not a number is no ground, one far away is taken
/// as [`GROUND_LIMIT_M`], and a normal with no length is level; the pose stays finite and no
/// leg is longer than its bones.
#[test]
fn nothing_in_the_air_prone_or_without_ground_and_hostile_input_stays_finite() {
    let (sk, clips) = mannequin();
    let plain = stand(&sk, &clips, 1.0);
    let slope = slope_under(&sk, &plain);

    let mut air = plain.clone();
    assert!(!sk.feet_on(
        &mut air,
        &slope,
        &Motion {
            grounded: false,
            ..standing(1.0)
        }
    ));
    assert_eq!(bits(&air.palette(&sk)), bits(&plain.palette(&sk)));
    assert!(air.report.feet.is_empty());

    let prone = stand(&sk, &clips, POSE_PRONE_UPRIGHT);
    let mut lying = prone.clone();
    assert!(!sk.feet_on(
        &mut lying,
        &slope_under(&sk, &prone),
        &standing(POSE_PRONE_UPRIGHT)
    ));
    assert_eq!(bits(&lying.palette(&sk)), bits(&prone.palette(&sk)));
    assert!(lying.report.feet.is_empty());

    let mut none = plain.clone();
    assert!(!sk.feet_on(&mut none, &FootGround::default(), &standing(1.0)));
    assert_eq!(bits(&none.palette(&sk)), bits(&plain.palette(&sk)));

    let mut legless = sk.clone();
    legless.roles.legs.clear();
    let mut fixed = plain.clone();
    assert!(!legless.feet_on(&mut fixed, &slope, &standing(1.0)));

    // Hostile ground.
    let hostile = FootGround {
        feet: vec![
            Some(GroundUnderFoot {
                height_m: f32::NAN,
                normal: [f32::NAN; 3],
            }),
            Some(GroundUnderFoot {
                height_m: -50.0,
                normal: [0.0, 0.0, 0.0],
            }),
        ],
    };
    let mut fixed = plain.clone();
    assert!(sk.feet_on(&mut fixed, &hostile, &standing(1.0)));
    assert!(fixed.fit.is_finite() && fixed.palette(&sk).iter().all(|m| m.is_finite()));
    near(
        fixed.report.feet[1].offset_m,
        -GROUND_LIMIT_M,
        1e-5,
        "a cliff is one metre deep",
    );
    near(
        fixed.report.pelvis_drop_m,
        PELVIS_DROP_MAX_M,
        1e-5,
        "and the pelvis comes down at most",
    );
    assert!(fixed.report.feet[1].miss_m > 0.5, "{:?}", fixed.report.feet);
    assert!(fixed.report.feet[0].miss_m < 1e-6, "the other foot reached");
    assert_eq!(fixed.report.feet[0].share, 0.0, "no ground: nothing");
    assert!(leg(&sk, &fixed, "l") <= LEG_M + 1e-4 && leg(&sk, &fixed, "r") <= LEG_M + 1e-4);

    let upside_down = FootGround {
        feet: vec![
            Some(GroundUnderFoot {
                height_m: 0.0,
                normal: [0.1, -1.0, 0.0],
            }),
            Some(GroundUnderFoot {
                height_m: 0.0,
                normal: [1e6, 1.0, 0.0],
            }),
        ],
    };
    let mut fixed = plain.clone();
    assert!(sk.feet_on(&mut fixed, &upside_down, &standing(1.0)));
    assert!(fixed.fit.is_finite() && fixed.palette(&sk).iter().all(|m| m.is_finite()));
    near(
        fixed.report.feet[0].tilt_deg,
        FOOT_TILT_MAX_DEG,
        1e-3,
        "an upside-down normal: the limit",
    );
    near(
        fixed.report.feet[1].tilt_deg,
        (90.0f32)
            .to_radians()
            .pcos()
            .pacos()
            .to_degrees()
            .min(FOOT_TILT_MAX_DEG),
        1e-2,
        "a nearly level normal",
    );
    assert_eq!(fixed.report.pelvis_drop_m, 0.0);

    // A leaning crouch on the slope: finite, both soles on it, nothing longer.
    let motion = Motion {
        upright: 0.55,
        lean: 1.0,
        head_yaw_deg: 30.0,
        ..Motion::default()
    };
    let crouch = sk.stance(&clips, &motion);
    let mut fixed = crouch.clone();
    assert!(sk.feet_on(&mut fixed, &slope_under(&sk, &crouch), &motion));
    assert!(fixed.fit.is_finite() && fixed.palette(&sk).iter().all(|m| m.is_finite()));
    for side in ["l", "r"] {
        near(
            over_slope(sole(&sk, &fixed, &format!("foot_{side}"))),
            0.0,
            0.012,
            &format!("the crouched {side} sole"),
        );
        assert!(leg(&sk, &fixed, side) <= LEG_M + 1e-4);
    }
}

/// Over a whole walk cycle of the box mannequin on the slope, through the locomotion graph
/// as the renderer drives it: every foot the clip has down is on the slope within a
/// centimetre (the clip's own clearance over the plane, now over the slope), no leg is
/// longer than its bones, and the pelvis bobs with the feet.
#[test]
fn a_walk_on_the_slope_keeps_the_feet_on_it() {
    let (sk, clips) = mannequin();
    let set = LocomotionClips::from_clips(
        &sk,
        &clips,
        &locomotion_clips(),
        &common::clip_infos(&locomotion_clips()),
    );
    assert!(set.has(gamecraft_render::locomotion::State::new(
        gamecraft_render::locomotion::Band::Stand,
        gamecraft_render::locomotion::Mode::Move
    )));
    let walking = Motion {
        speed_mps: common::WALK_SPEED,
        ..standing(1.0)
    };
    let mut state = LocomotionState::default();
    let mut drops = Vec::new();
    let mut planted = 0;
    // Two cycles of 60 frames at 60 a second, the first entering the walk without advancing.
    for frame in 0..120 {
        let drawn = state.step(&set, &sk, &walking, 1.0 / 60.0).drawn;
        let mut fixed = drawn.clone();
        let ground = slope_under(&sk, &drawn);
        assert!(sk.feet_on(&mut fixed, &ground, &walking), "frame {frame}");
        drops.push(fixed.report.pelvis_drop_m);
        for (i, side) in ["l", "r"].into_iter().enumerate() {
            let foot = format!("foot_{side}");
            let over = over_slope(sole(&sk, &fixed, &foot));
            let up = up_of(&sk, &fixed, &foot);
            if fixed.report.feet[i].share >= 0.999 {
                planted += 1;
                // The clip's own clearance of the sole over the plane, now over the slope.
                let own = sole(&sk, &drawn, &foot).y;
                near(over, own, 0.01, &format!("frame {frame}, the {side} sole"));
                let clip_up = up_of(&sk, &drawn, &foot);
                near(
                    angle_between(up, slope_normal()),
                    angle_between(clip_up, Vec3::Y),
                    (1.0f32).to_radians(),
                    &format!("frame {frame}: the {side} foot's roll is the clip's own"),
                );
            }
            assert!(
                over > -0.012,
                "frame {frame}: the {side} sole {over} below the slope"
            );
            assert!(
                leg(&sk, &fixed, side) <= LEG_M + 1e-4,
                "frame {frame}: the {side} leg"
            );
            assert!(
                fixed.report.feet[i].miss_m < 1e-6,
                "frame {frame}, the {side} foot reached"
            );
        }
        assert!(fixed.fit.is_finite() && fixed.palette(&sk).iter().all(|m| m.is_finite()));
    }
    assert!(planted >= 60, "{planted} planted feet over 120 frames");
    // The pelvis is lowest while the low-side foot is down and back at its height while only
    // the high-side one is: the drop is never negative, is asked for over most of the cycle
    // and changes within it.
    assert!(drops.iter().all(|d| *d >= 0.0), "{drops:?}");
    assert!(
        drops.iter().filter(|d| **d > 0.01).count() > 60,
        "{drops:?}"
    );
    assert!(
        drops.iter().any(|d| (d - drops[60]).abs() > 1e-4),
        "the drop changes over the cycle: {drops:?}"
    );
}

/// The engine's own mannequin walks on the slope: over its cycle every foot the clip has
/// down (the heel or the ball within 3 cm of their planted height) is on the slope within
/// 1.5 cm and on its normal, no leg is longer than its bones, the pelvis bobs with the feet,
/// and no foot ever sinks into the slope by more than 1.5 cm.
#[test]
fn the_mannequin_walks_on_the_slope() {
    let data = body();
    let rig: &CharacterRig = data.rig.as_ref().expect("the body has a rig");
    let sk = &rig.skeleton;
    let set = rig
        .locomotion
        .as_ref()
        .expect("the body has locomotion clips");
    let motion = gamecraft_render::rig::BodyMotion {
        velocity: {
            let f = gamecraft_math::yaw_forward(0.0);
            [f.x * 1.6, 0.0, f.z * 1.6]
        },
        ..gamecraft_render::rig::BodyMotion::default()
    }
    .motion(&Character::default(), 0.0);
    let rest = sk.rig.rest_space();
    let rest_y = |name: &str| {
        let j = sk.joint(name).unwrap();
        rest[sk.joints[j].node].transform_point3(Vec3::ZERO).y
    };
    let n = slope_normal();
    let mut state = LocomotionState::default();
    let (mut planted, mut toe_offs, mut worst) = (0, 0, f32::INFINITY);
    let mut worst_at = String::new();
    let mut drops = Vec::new();
    for frame in 0..120 {
        let drawn = state.step(set, sk, &motion, 1.0 / 60.0).drawn;
        let mut fixed = drawn.clone();
        sk.feet_on(&mut fixed, &slope_under(sk, &drawn), &motion);
        drops.push(fixed.report.pelvis_drop_m);
        for (i, side) in ["l", "r"].into_iter().enumerate() {
            let (ankle_j, ball_j) = (format!("foot_{side}"), format!("ball_{side}"));
            let up = up_of(sk, &fixed, &ankle_j);
            // The heel and the toe of the shoe: the sole under the ankle and under the ball.
            let heel = over_slope(joint_at(sk, &fixed, &ankle_j) - up * rest_y(&ankle_j));
            let toe = over_slope(joint_at(sk, &fixed, &ball_j) - up * rest_y(&ball_j));
            let lowest = heel.min(toe);
            // The clip's own clearance of the shoe over the plane.
            let clip_up = up_of(sk, &drawn, &ankle_j);
            let own = (joint_at(sk, &drawn, &ankle_j).y - rest_y(&ankle_j))
                .min(joint_at(sk, &drawn, &ball_j).y - rest_y(&ball_j));
            let correction = fixed.report.feet[i];
            if lowest < worst {
                worst = lowest;
                worst_at = format!(
                    "frame {frame} foot {side}: share {}, the clip's lift {:.3}, its own \
                     clearance {own:.3}, the heel {heel:.3} and the toe {toe:.3} over the slope",
                    correction.share,
                    joint_at(sk, &drawn, &ankle_j).y - rest_y(&ankle_j)
                );
            }
            if correction.share >= 0.9 {
                planted += 1;
                assert!(
                    (lowest - own).abs() < 0.015,
                    "frame {frame}, the {side} foot {lowest} over the slope, the clip's own \
                     clearance {own} (share {}, heel {heel}, toe {toe})",
                    correction.share
                );
                near(
                    angle_between(up, n),
                    angle_between(clip_up, Vec3::Y),
                    (1.0f32).to_radians(),
                    &format!("frame {frame}: the {side} foot's roll is the clip's own"),
                );
                if joint_at(sk, &drawn, &ankle_j).y - rest_y(&ankle_j) > 0.06 {
                    // The heel is up: a toe-off, the ball still near the ground.
                    toe_offs += 1;
                }
            }
            assert!(
                leg(sk, &fixed, side) <= 0.8832 + 1e-3,
                "frame {frame}: the {side} leg {}",
                leg(sk, &fixed, side)
            );
            assert!(fixed.fit.is_finite() && fixed.palette(sk).iter().all(|m| m.is_finite()));
        }
    }
    println!(
        "the mannequin walks across a {SLOPE_DEG} degree slope: {planted} planted feet over 120 \
         frames, {toe_offs} toe-offs, the lowest sole over the slope {worst:+.3} m, the pelvis \
         drop {:.3} to {:.3} m; the lowest: {worst_at}",
        drops.iter().cloned().fold(f32::INFINITY, f32::min),
        drops.iter().cloned().fold(f32::NEG_INFINITY, f32::max)
    );
    assert!(planted >= 100, "{planted} planted feet over 120 frames");
    assert!(toe_offs >= 2, "the toe-offs are corrected too: {toe_offs}");
    assert!(worst > -0.015, "{worst} at {worst_at}");
    assert!(drops.iter().all(|d| *d >= 0.0), "{drops:?}");
}

/// The same inputs give the same bits, and the simulation never hears of a pose: a run that
/// corrects the feet every tick hashes the same as one that never does.
#[test]
fn the_same_inputs_give_the_same_bits_and_the_simulation_never_hears() {
    let (sk, clips) = mannequin();
    let plain = stand(&sk, &clips, 1.0);
    let ground = slope_under(&sk, &plain);
    let (a, b) = (plain.clone(), plain.clone());
    let (mut a, mut b) = (a, b);
    sk.feet_on(&mut a, &ground, &standing(1.0));
    sk.feet_on(&mut b, &ground, &standing(1.0));
    assert_eq!(bits(&a.palette(&sk)), bits(&b.palette(&sk)));

    let c = Character::default();
    let run = |fix: bool| {
        let (world, id) = common::world_with_character(&c);
        let mut sim = Sim::new(world).unwrap();
        for _ in 0..10 {
            sim.step(1);
        }
        sim.set_input(
            id,
            Input {
                stance: Stance::Crouch,
                lean: 1.0,
                ..Input::default()
            },
        )
        .unwrap();
        let mut hashes = Vec::new();
        for _ in 0..60 {
            sim.step(1);
            if fix {
                let p = *sim.posture(id).unwrap();
                let motion = Motion {
                    upright: p.upright as f32,
                    lean: p.lean as f32,
                    height_m: c.height_m as f32,
                    eye_height_m: c.eye_height_m as f32,
                    reach_m: p.reach(&c) as f32,
                    ..Motion::default()
                };
                let mut pose = sk.stance(&clips, &motion);
                let ground = slope_under(&sk, &pose);
                sk.feet_on(&mut pose, &ground, &motion);
                assert!(pose.fit.is_finite());
            }
            hashes.push(sim.state_hash());
        }
        hashes
    };
    let (fixed, plain) = (run(true), run(false));
    assert_eq!(fixed, plain);
}

/// The rotation of a model-space matrix (no fit in these: the fit is a uniform scale).
fn rotation_of(m: Mat4) -> Quat {
    Quat::from_array(m.to_scale_rotation_translation().1.to_array())
}

/// Where the shin of leg `i` ends as the skin draws it: from the knee, along the shin's rest
/// direction turned by the knee joint's rotation, as far as the shin is long. Not from the
/// list of positions: the knee's rotation is what carries the shin's vertices. In metres over
/// the entity's position.
fn shin_end(sk: &Skeleton, pose: &StancePose, i: usize) -> Vec3 {
    let leg = sk.roles.legs.get(i).unwrap();
    let node = |joint| sk.node(Some(joint)).unwrap();
    let (knee, foot) = (leg.knee, leg.foot);
    let rest = sk.rig.rest_space();
    let bone = rest[node(foot)].transform_point3(Vec3::ZERO)
        - rest[node(knee)].transform_point3(Vec3::ZERO);
    let length = bone.length();
    let in_knee = rotation_of(rest[node(knee)]).inverse() * (bone / length);
    let g = sk.globals(&pose.pose);
    let at = g[knee].transform_point3(Vec3::ZERO) + rotation_of(g[knee]) * in_knee * length;
    pose.fit.transform_point3(at)
}

/// A crouched leg keeps its shin on its ankle. The stance and the feet on ground solve each
/// leg again with `two_bone`, and the knee joint's rotation is what carries the shin's
/// vertices: the shin, drawn from the knee by that rotation, must end on the ankle wherever
/// the solve put it, within 1 cm, however far the clip bent the knee. (Reported by the
/// sandbox game, 2026-12-11: a crouch bent a knee 127 degrees and the shins lay along the
/// thighs, the boots stretched from the ground to the knees: through the solve the knee took
/// the hip's rotation.)
#[test]
fn a_crouched_leg_keeps_its_shin_on_its_ankle() {
    let (sk, clips) = mannequin();
    let mut worst = 0.0_f32;
    let mut check = |pose: &StancePose, what: &str| {
        for i in 0..sk.roles.legs.len() {
            let ankle = pose.joint_position(&sk, sk.roles.legs[i].foot).unwrap();
            let drawn = shin_end(&sk, pose, i);
            let miss = (drawn - ankle).length();
            worst = worst.max(miss);
            assert!(
                miss < 0.01,
                "{what}, leg {i}: the shin ends at {drawn:?}, the ankle is at {ankle:?}: {miss:.3} m"
            );
        }
    };
    // The knees the clip bent: the crouch key, and the upright shares between it and
    // standing, where the legs are planted on the line between the two keys.
    for upright in [0.55, 0.6, 0.7, 0.8, 0.9] {
        let pose = stand(&sk, &clips, upright);
        check(&pose, &format!("the stance at {upright}"));
    }
    // The feet put on ground under a crouch: the slope, a step under one foot, a drop under
    // one.
    let plain = stand(&sk, &clips, 0.55);
    for (what, ground) in [
        ("the slope", slope_under(&sk, &plain)),
        ("a step", step_under(0.3)),
        ("a drop", step_under(-0.2)),
    ] {
        let mut fixed = plain.clone();
        sk.feet_on(&mut fixed, &ground, &standing(0.55));
        check(&fixed, what);
    }
    println!("the worst gap between a shin's end as drawn and its ankle: {worst:.6} m");
}

// ------------------------------------------------------------------------- on the GPU

use gamecraft_render::{Camera, Picture, PictureRequest, WorldRenderer, headless_gpu};
use gamecraft_world::{
    Component, EntityDraft, Model, ModelCollider, Shape, ShapeKind, Terrain, TerrainSource, World,
};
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

fn overcast(world: &mut World) {
    world.environment.time_of_day_h = 14.0;
    world.environment.wind_speed_mps = 0.0;
    world.environment.cloud_cover = 1.0;
}

/// A character in the mannequin at the origin, showing nothing else.
fn mannequin_at(world: &mut World, name: &str) -> gamecraft_world::EntityId {
    world
        .add_entity(EntityDraft {
            name: name.into(),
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
        .unwrap()
}

/// A world whose ground is a 20 degree slope across the character's facing, rising towards
/// its right (+X), through the origin.
fn slope_world() -> (World, gamecraft_world::HeightField) {
    let half = 32.0;
    let tan = f64::from(SLOPE_DEG.to_radians().ptan());
    let terrain = Terrain::new(
        2.0 * half,
        1.0,
        TerrainSource::Grid {
            cols: 2,
            rows: 2,
            heights: vec![-half * tan, half * tan, -half * tan, half * tan].into(),
        },
    );
    let hf = terrain.build().unwrap();
    let mut world = World::new("slope", 1);
    world.terrain = Some(terrain);
    overcast(&mut world);
    (world, hf)
}

/// A flat world with a 0.3 m step under the character's right foot: a box from x 0 to 0.6.
fn step_world() -> (World, gamecraft_world::HeightField) {
    let terrain = Terrain::new(64.0, 1.0, TerrainSource::Flat { height_m: 0.0 });
    let hf = terrain.build().unwrap();
    let mut world = World::new("step", 1);
    world.terrain = Some(terrain);
    overcast(&mut world);
    world
        .add_entity(EntityDraft {
            name: "step".into(),
            position: [0.3, 0.0, 0.0],
            components: vec![Component::Shape(Shape {
                kind: ShapeKind::Box,
                size: [0.6, 0.3, 0.6],
                ..Shape::default()
            })],
            ..EntityDraft::default()
        })
        .unwrap();
    (world, hf)
}

fn still(r: &mut WorldRenderer, camera: Camera, time_s: f64) -> Picture {
    r.render(&PictureRequest {
        width: 1280,
        height: 720,
        camera,
        time_s,
        shadow_filter: None,
        exposure: None,
    })
    .unwrap()
}

/// The ground under the feet as the host finds it for a scene, from where the renderer says
/// the feet stood: `ground` gives the height over the entity's position and the normal at a
/// world point, or no ground.
fn hand_ground(
    r: &WorldRenderer,
    id: gamecraft_world::EntityId,
    ground: impl Fn(f64, f64) -> Option<(f64, [f64; 3])>,
) -> FootGround {
    let feet = r.character_feet(id).expect("the feet of the last picture");
    FootGround {
        feet: feet
            .iter()
            .map(|at| {
                ground(f64::from(at.x), f64::from(at.z))
                    .map(|(h, n)| GroundUnderFoot::under(h, n, 0.0))
            })
            .collect(),
    }
}

/// The slope of [`slope_world`] under (x, z), and the top of the step of [`step_world`].
fn slope_ground(x: f64, _: f64) -> Option<(f64, [f64; 3])> {
    let (s, c) = (SLOPE_DEG.to_radians().psin(), SLOPE_DEG.to_radians().pcos());
    Some((
        x * f64::from(SLOPE_DEG.to_radians().ptan()),
        [-f64::from(s), f64::from(c), 0.0],
    ))
}

fn step_ground(x: f64, z: f64) -> Option<(f64, [f64; 3])> {
    let on_step = (0.0..=0.6).contains(&x) && (-0.3..=0.3).contains(&z);
    Some((if on_step { 0.3 } else { 0.0 }, [0.0, 1.0, 0.0]))
}

/// The lowest skinned vertex of the body's foot `side` under a palette, and its height over
/// the ground under it: the shoe's sole against the ground the scene has there.
fn sole_over(
    data: &ModelData,
    palette: &[Mat4],
    side: &str,
    ground: &impl Fn(f64, f64) -> Option<(f64, [f64; 3])>,
) -> f32 {
    let sk = &data.rig.as_ref().expect("the rig").skeleton;
    let (foot, ball) = (
        sk.joint(&format!("foot_{side}")).unwrap(),
        sk.joint(&format!("ball_{side}")).unwrap(),
    );
    let mut best = f32::INFINITY;
    for prim in &data.prims {
        for ((p, j), w) in prim
            .positions
            .iter()
            .zip(prim.joints.iter())
            .zip(prim.weights.iter())
        {
            // A vertex of the shoe: its heaviest joint is the foot's or the ball's.
            let heaviest = (0..4).max_by(|a, b| w[*a].total_cmp(&w[*b]));
            if !matches!(heaviest, Some(k) if usize::from(j[k]) == foot || usize::from(j[k]) == ball)
            {
                continue;
            }
            let v = glam::Vec4::new(p[0], p[1], p[2], 1.0);
            let mut sum = glam::Vec4::ZERO;
            for k in 0..4 {
                let m = palette
                    .get(usize::from(j[k]))
                    .copied()
                    .unwrap_or(Mat4::IDENTITY);
                sum += m * v * w[k];
            }
            let at = sum.truncate() / sum.w;
            if let Some((h, _)) = ground(f64::from(at.x), f64::from(at.z))
                && (at.y - h as f32) < best
            {
                best = at.y - h as f32;
            }
        }
    }
    best
}

/// The rest place of a joint of the skeleton, model axes (its bind matrix's translation).
fn rest_place(sk: &Skeleton, joint: usize) -> Vec3 {
    sk.joints[joint]
        .inverse_bind
        .inverse()
        .transform_point3(Vec3::ZERO)
}

/// How far each leg's shin ends from its ankle as it is drawn under a palette: the ankle's
/// rest place carried by the shin joint's row (a shin is rigid under its knee) against the
/// ankle joint's row, in metres.
fn shin_misses(sk: &Skeleton, palette: &[Mat4]) -> Vec<f32> {
    sk.roles
        .legs
        .iter()
        .map(|leg| {
            let rest_ankle = rest_place(sk, leg.foot).extend(1.0);
            let end = (palette[leg.knee] * rest_ankle).truncate();
            let ankle = (palette[leg.foot] * rest_ankle).truncate();
            (end - ankle).length()
        })
        .collect()
}

/// How far each knee is bent as drawn under a palette, degrees (0 straight): the angle
/// between the thigh and the shin, turned round.
fn knee_bends(sk: &Skeleton, palette: &[Mat4]) -> Vec<f32> {
    sk.roles
        .legs
        .iter()
        .map(|leg| {
            let place = |joint: usize| palette[joint].transform_point3(rest_place(sk, joint));
            let (hip, knee, ankle) = (place(leg.hip), place(leg.knee), place(leg.foot));
            180.0 - angle_between(knee - hip, ankle - knee).to_degrees()
        })
        .collect()
}

/// Pixels of `a` that differ from `b` by more than two levels in a channel.
fn differing(a: &Picture, b: &Picture) -> usize {
    a.rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.rgba.as_chunks::<4>().0)
        .filter(|(p, q)| p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 2))
        .count()
}

/// The rows a picture's body differs from `empty` on: the topmost and lowest row.
fn body_rows(p: &Picture, empty: &Picture) -> Option<(usize, usize)> {
    let w = p.width as usize;
    let mut rows: Vec<usize> = Vec::new();
    for (i, (a, b)) in p
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(empty.rgba.as_chunks::<4>().0)
        .enumerate()
    {
        if a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 2) {
            rows.push(i / w);
        }
    }
    let _ = w;
    Some((*rows.first()?, *rows.last()?))
}

fn evidence(name: &str, p: &Picture) {
    let dir = std::env::var_os("GAMECRAFT_OUT_DIR")
        .map_or_else(|| repo().join("out"), std::path::PathBuf::from)
        .join("foot-ik-evidence");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    std::fs::write(
        &path,
        gamecraft_render::encode_png(&p.rgba, p.width, p.height).unwrap(),
    )
    .unwrap();
    println!("wrote {}", path.display());
}

/// One scene: the world (`make`), a view of it and the ground it has under a point.
type Ground = fn(f64, f64) -> Option<(f64, [f64; 3])>;

/// The mannequin stands across the slope and on the step, before and after the host hands
/// the ground under its feet over: the renderer draws the palette the maths gives (the idle
/// clip under the posture, then [`gamecraft_render::foot_ik`]), each shoe's sole is on the
/// ground of the scene where before one floated and one sank (the slope) or one sank into
/// the step, and the stills are the evidence.
#[test]
fn the_mannequin_stands_on_a_slope_and_on_a_step() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    let bytes = std::fs::read(repo().join("examples/characters/mannequin.glb")).unwrap();
    let data: ModelData = model::parse(&bytes, &|_: &str| None).expect("the model reads");
    let rig = data.rig.as_ref().expect("the body has a rig").clone();
    let idle = rig
        .locomotion
        .as_ref()
        .expect("locomotion clips")
        .clips()
        .iter()
        .find(|c| c.name == "idle")
        .expect("the idle clip")
        .clone();
    let motion = gamecraft_render::rig::BodyMotion::default().motion(&Character::default(), 0.0);
    r.provide_asset(BODY, bytes);

    let scene = |r: &mut WorldRenderer,
                 name: &str,
                 make: fn() -> (World, gamecraft_world::HeightField),
                 camera: Camera,
                 ground: Ground| {
        let (bare, hf) = make();
        let mut world = bare.clone();
        let id = mannequin_at(&mut world, "Stander");
        assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
        let empty = still(r, camera, 0.0);
        assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new(), "{name}");
        r.set_bodies(BTreeMap::from([(
            id,
            gamecraft_render::rig::BodyMotion::default(),
        )]));
        // Before: the first picture poses the body; it is the picture without the ground.
        let before = still(r, camera, 0.0);
        let feet = r
            .character_feet(id)
            .expect("the feet of the picture before");
        assert_eq!(feet.len(), 2, "{name}");
        let drawn = rig
            .skeleton
            .in_posture(&Pose::from_clip(&rig.skeleton.rig, &idle, 0.0), &motion);
        for (at, leg) in feet.iter().zip(LEGS) {
            let want = drawn
                .joint_position(&rig.skeleton, rig.skeleton.joint(leg[2]).unwrap())
                .unwrap();
            assert!(
                (at.x - want.x).abs() < 1e-4 && (at.y - want.y).abs() < 1e-4,
                "{name}: the foot at {at:?}, the maths' {want:?}"
            );
        }
        let palette = r.character_palette(id).expect("posed").to_vec();
        let plain = drawn.palette(&rig.skeleton);
        assert!(
            palette
                .iter()
                .zip(&plain)
                .all(|(a, b)| { (a - b).to_cols_array().iter().all(|x| x.abs() < 2e-4) }),
            "{name}: before, the palette is the idle clip's"
        );
        let soles_before: Vec<f32> = ["l", "r"]
            .iter()
            .map(|side| sole_over(&data, &palette, side, &ground))
            .collect();

        // After: the host hands the ground under those feet over, and the same picture is
        // drawn again at the same time (nothing advanced).
        let handed = hand_ground(r, id, ground);
        println!(
            "{name}: the feet at {feet:?}, the ground handed {:?}",
            handed.feet
        );
        r.set_feet_ground(BTreeMap::from([(id, handed.clone())]));
        let after = still(r, camera, 0.0);
        let palette = r.character_palette(id).expect("posed").to_vec();
        let mut fixed = drawn.clone();
        assert!(rig.skeleton.feet_on(&mut fixed, &handed, &motion), "{name}");
        let expected = fixed.palette(&rig.skeleton);
        for (a, b) in palette.iter().zip(&expected) {
            let d = (*a - b).to_cols_array();
            assert!(
                d.iter().all(|x| x.abs() < 2e-4),
                "{name}: the palette with the ground: {d:?}"
            );
        }
        println!(
            "{name}: the correction {:?} (pelvis drop {:.3} m)",
            fixed.report.feet, fixed.report.pelvis_drop_m
        );
        let soles_after: Vec<f32> = ["l", "r"]
            .iter()
            .map(|side| sole_over(&data, &palette, side, &ground))
            .collect();
        println!(
            "{name}: the soles over the ground before {soles_before:?}, after {soles_after:?}"
        );
        for side in 0..2 {
            assert!(
                soles_after[side].abs() < 0.015,
                "{name}: the sole after {side}: {}",
                soles_after[side]
            );
            assert!(
                soles_after[side].abs() <= soles_before[side].abs() + 0.01,
                "{name}: the sole {side} before {} against after {}",
                soles_before[side],
                soles_after[side]
            );
        }
        assert!(
            (0..2).any(|side| soles_after[side].abs() < soles_before[side].abs() - 0.01),
            "{name}: a sole came onto its ground: {soles_before:?} to {soles_after:?}"
        );
        // The stills: the body moved, and where.
        let changed = differing(&after, &before);
        let (top_before, bottom_before) = body_rows(&before, &empty).expect("a body before");
        let (top_after, bottom_after) = body_rows(&after, &empty).expect("a body after");
        println!(
            "{name}: {changed} pixels differ; the body's rows {top_before} to {bottom_before} \
             before, {top_after} to {bottom_after} after"
        );
        assert!(changed > 300, "{name}: {changed} pixels differ");
        match name {
            "slope" => assert!(
                top_after > top_before,
                "{name}: the body came down with the pelvis"
            ),
            _ => assert!(
                top_after == top_before,
                "{name}: the pelvis stays on a step up"
            ),
        }
        evidence(&format!("{name}-before.png"), &before);
        evidence(&format!("{name}-after.png"), &after);
    };

    scene(
        &mut r,
        "slope",
        slope_world,
        Camera {
            position: [2.8, 1.25, -2.6],
            target: [0.0, 0.75, 0.0],
            fov_y_deg: 50.0,
        },
        slope_ground,
    );
    scene(
        &mut r,
        "step",
        step_world,
        Camera {
            position: [2.3, 1.05, -2.3],
            target: [0.1, 0.6, 0.0],
            fov_y_deg: 50.0,
        },
        step_ground,
    );
}

/// The mannequin crouches on the slope: its crouch bends the knees far, and the host hands
/// the ground under the feet over, so each leg is solved again. As the skin draws it, from
/// the knee joint's rotation, each shin then ends on its ankle, within 1 cm: before
/// 2026-12-11 the knee took the hip's rotation through that solve, and a bent leg drew its
/// shin along its thigh, the boots from the ground to the knees. The stills before and after
/// the ground is handed over are the evidence (`out/foot-ik-evidence/crouch-slope-*.png`).
#[test]
fn the_crouched_mannequin_keeps_its_shins_on_its_ankles() {
    let Some((_gpu, mut r)) = gpu() else {
        return;
    };
    let bytes = std::fs::read(repo().join("examples").join(BODY)).unwrap();
    let data: ModelData = model::parse(&bytes, &|_: &str| None).expect("the model reads");
    let sk = data
        .rig
        .as_ref()
        .expect("the body has a rig")
        .skeleton
        .clone();
    r.provide_asset(BODY, bytes);
    let (bare, hf) = slope_world();
    let mut world = bare.clone();
    let id = mannequin_at(&mut world, "Croucher");
    assert_eq!(r.sync(&bare, Some(&hf)), Vec::<String>::new());
    let camera = Camera {
        position: [2.0, 0.85, -1.9],
        target: [0.0, 0.45, 0.0],
        fov_y_deg: 45.0,
    };
    let _empty = still(&mut r, camera, 0.0);
    assert_eq!(r.sync(&world, Some(&hf)), Vec::<String>::new());
    let crouched = gamecraft_render::rig::BodyMotion {
        upright: 0.55,
        ..gamecraft_render::rig::BodyMotion::default()
    };
    r.set_bodies(BTreeMap::from([(id, crouched)]));
    // Before: the crouch as its clip plays it, on the slope, no ground handed over.
    let before = still(&mut r, camera, 0.0);
    let palette = r.character_palette(id).expect("posed").to_vec();
    println!(
        "crouch on the slope, before: the knees bent {:?} degrees, the shins ending {:?} m \
         from their ankles",
        knee_bends(&sk, &palette),
        shin_misses(&sk, &palette)
    );
    evidence("crouch-slope-before.png", &before);
    // After: the host hands the ground under those feet over, and the same picture is drawn
    // again at the same time.
    let handed = hand_ground(&r, id, slope_ground);
    println!("the ground handed {:?}", handed.feet);
    r.set_feet_ground(BTreeMap::from([(id, handed)]));
    let after = still(&mut r, camera, 0.0);
    let palette = r.character_palette(id).expect("posed").to_vec();
    let misses = shin_misses(&sk, &palette);
    println!(
        "crouch on the slope, after: the knees bent {:?} degrees, the shins ending {misses:?} \
         m from their ankles; {} pixels differ from before",
        knee_bends(&sk, &palette),
        differing(&after, &before)
    );
    evidence("crouch-slope-after.png", &after);
    for (i, miss) in misses.iter().enumerate() {
        assert!(
            *miss < 0.01,
            "leg {i}: the shin ends {miss:.3} m from its ankle as drawn"
        );
    }
}
