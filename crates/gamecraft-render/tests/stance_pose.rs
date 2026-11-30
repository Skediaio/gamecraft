//! The stance pose against the simulation's own posture (`docs/design/animation.md`, *The pose
//! of a skeleton*): the picture and the hit volume agree, notch by notch, on a mannequin built
//! in code. Pure maths: no GPU, nothing drawn.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod common;

use common::{NAMES, bits, clips, stance_clips, with_joints, world_with_character};
use gamecraft_math::{Portable, deg_to_rad, wrap_deg_signed, yaw_of};
use gamecraft_render::pose::{
    LEAN_SHIFT_M, Limits, Motion, POSE_CROUCH, POSE_CROUCH_UPRIGHT, POSE_PRONE, POSE_PRONE_FLAT,
    POSE_PRONE_FLAT_UPRIGHT, POSE_PRONE_UPRIGHT, POSE_STAND, POSE_STAND_UPRIGHT, Skeleton,
    StanceClips, StancePose,
};
use gamecraft_sim::stance::{HEAD_YAW_LIMIT_DEG, NOTCHES, Posture, Stance, notch_upright};
use gamecraft_sim::{Input, Sim};
use gamecraft_world::Character;
use glam::{Mat4, Vec3};
use std::time::Instant;

/// How far the top of the head may be from where the simulation says, metres.
const HEAD_TOL_M: f32 = 0.03;

fn mannequin() -> (Skeleton, StanceClips) {
    let sk = common::skeleton();
    sk.check().expect("a valid skeleton");
    let clips = stance_clips(&sk.rig, &clips());
    assert_eq!(clips.missing(), &[] as &[&str], "the file has them all");
    (sk, clips)
}

fn posture(upright: f64) -> Posture {
    Posture {
        upright,
        ..Posture::default()
    }
}

/// The motion the host builds for a posture: the simulation's numbers, narrowed.
fn motion(p: &Posture, c: &Character) -> Motion {
    Motion {
        height_m: c.height_m as f32,
        eye_height_m: c.eye_height_m as f32,
        upright: p.upright as f32,
        lean: p.lean as f32,
        head_yaw_deg: p.head_yaw_deg as f32,
        head_pitch_deg: p.head_pitch_deg as f32,
        reach_m: p.reach(c) as f32,
        ..Motion::default()
    }
}

fn vec3(p: [f64; 3]) -> Vec3 {
    Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32)
}

fn joint_at(sk: &Skeleton, stance: &StancePose, name: &str) -> Vec3 {
    stance.joint_position(sk, sk.joint(name).unwrap()).unwrap()
}

/// Where a joint's axes point: its `-Z`, the way the eyes look.
fn forward(sk: &Skeleton, stance: &StancePose, name: &str) -> Vec3 {
    let g = sk.globals(&stance.pose);
    g[sk.joint(name).unwrap()].transform_vector3(Vec3::NEG_Z)
}

/// The yaw of a direction in the model's axes, degrees -180 to 180, counter-clockwise.
fn yaw_deg(d: Vec3) -> f64 {
    wrap_deg_signed(yaw_of(f64::from(d.x), f64::from(d.z)).unwrap_or(0.0))
}

/// The ankles of a stance pose.
fn ankles(sk: &Skeleton, stance: &StancePose) -> [Vec3; 2] {
    [
        joint_at(sk, stance, "foot_l"),
        joint_at(sk, stance, "foot_r"),
    ]
}

/// Every joint of a stance pose: where it is.
fn every_joint(sk: &Skeleton, stance: &StancePose) -> Vec<Vec3> {
    let g = sk.globals(&stance.pose);
    (0..sk.len())
        .map(|j| sk.joint_position(&g, stance.fit, j).unwrap())
        .collect()
}

/// The top of the head is `upright` times the standing height over the feet at each of the
/// nine notches, for the default character and for a smaller one the model is scaled to; the
/// feet stay planted and nothing is below the ground.
#[test]
fn the_head_is_as_high_as_the_simulation_says_at_every_notch() {
    let (sk, clips) = mannequin();
    let small = Character {
        height_m: 1.6,
        eye_height_m: 1.45,
        radius_m: 0.25,
        ..Character::default()
    };
    for c in [Character::default(), small] {
        for &u in NOTCHES.iter() {
            let p = posture(u);
            let stance = sk.stance(&clips, &motion(&p, &c));
            let top = stance.head_top(&sk).unwrap();
            let want = (p.upright * c.height_m) as f32;
            assert!(
                (top.y - want).abs() < HEAD_TOL_M,
                "u {u}, {} m: the head top at {top:?}, wanted {want} high: {:?}",
                c.height_m,
                stance.report
            );
            assert!(
                top.x.abs() < 0.02,
                "u {u}: no lean, the head over the feet: {top:?}"
            );
            assert!(
                stance.report.foot_miss_m.iter().all(|m| *m < 1e-3),
                "u {u}: the feet planted: {:?}",
                stance.report.foot_miss_m
            );
            let scale = stance.fit.transform_vector3(Vec3::Y).length();
            assert!(
                (scale - (c.height_m / 1.8) as f32).abs() < 1e-5,
                "u {u}: the model is the character's height: scale {scale}"
            );
            let (lowest, which) = every_joint(&sk, &stance).into_iter().enumerate().fold(
                (f32::INFINITY, String::new()),
                |(best, name), (j, p)| {
                    if p.y < best {
                        (p.y, NAMES[j + 1].to_string())
                    } else {
                        (best, name)
                    }
                },
            );
            assert!(
                lowest > -1e-3,
                "u {u}, {} m: nothing below the ground: {which} at {lowest}",
                c.height_m
            );
            assert!(stance.report.head_miss_m < HEAD_TOL_M);
            assert!(stance.fit.is_finite() && stance.palette(&sk).iter().all(|m| m.is_finite()));
        }
    }
}

/// Prone, the body lies along the facing, its head end ahead of its feet, and the eyes are
/// where the simulation's are: `reach` ahead, `upright` times the eye height up.
#[test]
fn prone_lies_along_the_facing_with_its_eyes_at_the_simulation_s() {
    let (sk, clips) = mannequin();
    let c = Character::default();
    for &u in NOTCHES.iter().take(2) {
        let p = posture(u);
        let stance = sk.stance(&clips, &motion(&p, &c));
        let head = joint_at(&sk, &stance, "head");
        assert!(
            head.z < -0.8 && head.x.abs() < 0.02 && head.y < 0.3,
            "u {u}: {head:?}"
        );
        let eye = joint_at(&sk, &stance, "eye");
        let want = p.eye([0.0; 3], 0.0, &c);
        assert!(
            (eye - vec3(want)).length() < 0.3,
            "u {u}: the eye at {eye:?}, the simulation's at {want:?}"
        );
        assert!(stance.report.eye_miss_m < 0.3, "u {u}: {:?}", stance.report);
        // Turned 60 degrees, at a position: the simulation's eye is the same way round.
        let facing = 60.0;
        let turned = Mat4::from_rotation_y(deg_to_rad(facing) as f32).transform_point3(eye)
            + vec3([1.0, 0.0, 2.0]);
        let want = p.eye([1.0, 0.0, 2.0], facing, &c);
        assert!(
            (turned - vec3(want)).length() < 0.3,
            "u {u}: {turned:?} against {want:?}"
        );
        // The body is low: every joint under half a metre, none under the ground.
        for at in every_joint(&sk, &stance) {
            assert!(at.y < 0.5 && at.y > -1e-3, "u {u}: {at:?}");
        }
    }
}

/// A lean moves the shoulders `LEAN_SHIFT_M` sideways and the feet stay; the head stays level
/// and keeps most of its height.
#[test]
fn a_lean_moves_the_shoulders_and_keeps_the_feet() {
    let (sk, clips) = mannequin();
    let c = Character::default();
    for u in [NOTCHES[8], NOTCHES[6], NOTCHES[3]] {
        let straight = sk.stance(&clips, &motion(&posture(u), &c));
        let chest0 = joint_at(&sk, &straight, "neck");
        let feet0 = ankles(&sk, &straight);
        let top0 = stance_top(&sk, &straight);
        for lean in [-1.0, -0.5, 0.0, 0.5, 1.0] {
            let p = Posture {
                upright: u,
                lean,
                ..Posture::default()
            };
            let stance = sk.stance(&clips, &motion(&p, &c));
            let chest = joint_at(&sk, &stance, "neck");
            let moved = chest.x - chest0.x;
            assert!(
                (moved - (lean * gamecraft_sim::stance::LEAN_SHIFT_M) as f32).abs() < 0.05,
                "u {u}, lean {lean}: the shoulders moved {moved}"
            );
            for (a, b) in ankles(&sk, &stance).into_iter().zip(feet0) {
                assert!(
                    (a - b).length() < 1e-4,
                    "u {u}, lean {lean}: the feet stay: {a:?} {b:?}"
                );
            }
            // The head is level, and it loses at most 12 cm of its height at a full lean.
            let g = sk.globals(&stance.pose);
            let up = g[sk.joint("head").unwrap()].transform_vector3(Vec3::Y);
            assert!(
                up.y > 0.99 && up.x.abs() < 0.05,
                "u {u}, lean {lean}: the head's up {up:?}"
            );
            let top = stance_top(&sk, &stance);
            assert!(
                top0.y - top.y < 0.12 && top.y <= top0.y + 1e-4,
                "u {u}, lean {lean}: the head top {top:?}, {top0:?} upright"
            );
            // The simulation's eye leans the same way: the visible eyes are within 15 cm of
            // its sideways shift.
            let eye = joint_at(&sk, &stance, "eye");
            let want = p.eye([0.0; 3], 0.0, &c);
            assert!(
                (eye.x - want[0] as f32).abs() < 0.15,
                "u {u}, lean {lean}: the eye {eye:?}, the simulation's {want:?}"
            );
            if lean.abs() == 1.0 {
                eprintln!(
                    "lean: upright {u}, the head top drops {:.3} m, the eyes end {:.3} m from \
                     the simulation's, the shift of the fit is {}",
                    top0.y - top.y,
                    (eye - vec3(want)).length(),
                    stance.fit.w_axis.truncate()
                );
            }
            assert!(!stance.report.lean_limited && !stance.report.head_limited);
        }
    }
    // The simulation's own number is the pose's.
    assert!((f64::from(LEAN_SHIFT_M) - gamecraft_sim::stance::LEAN_SHIFT_M).abs() < 1e-6);
}

fn stance_top(sk: &Skeleton, stance: &StancePose) -> Vec3 {
    stance.head_top(sk).unwrap()
}

/// The head turns where the simulation looks: the eye's forward is `head_yaw_deg` and
/// `head_pitch_deg` within two degrees, and stops at the declared limits.
#[test]
fn the_head_turns_where_the_simulation_looks() {
    let (sk, clips) = mannequin();
    let c = Character::default();
    for u in [NOTCHES[8], NOTCHES[3], NOTCHES[1]] {
        let limit = posture(u).head_yaw_limit_deg();
        for (yaw, pitch) in [
            (0.0, 0.0),
            (60.0, 0.0),
            (-100.0, 20.0),
            (150.0, 0.0),
            (0.0, 45.0),
            (0.0, -120.0),
            (-7.0, 12.0),
        ] as [(f64, f64); 7]
        {
            // As the simulation clamps what it is asked, then as a hand-built motion that asks
            // beyond the model's limits.
            let asked = Posture {
                upright: u,
                head_yaw_deg: yaw.clamp(-limit, limit),
                head_pitch_deg: pitch.clamp(-89.0, 89.0),
                ..Posture::default()
            };
            let stance = sk.stance(&clips, &motion(&asked, &c));
            let f = forward(&sk, &stance, "eye");
            assert!(
                (yaw_deg(f) - asked.head_yaw_deg).abs() < 2.0,
                "u {u}: yaw {yaw}: {f:?}"
            );
            let elevation = f64::from(f.y.clamp(-1.0, 1.0).pasin());
            let elevation = gamecraft_math::rad_to_deg(elevation);
            assert!(
                (elevation - asked.head_pitch_deg).abs() < 2.0,
                "u {u}: pitch {pitch}: {f:?}"
            );
            assert!(
                !stance.report.head_limited,
                "u {u}: {yaw} {pitch} within the limits"
            );

            let raw = Motion {
                upright: u as f32,
                head_yaw_deg: yaw as f32,
                head_pitch_deg: pitch as f32,
                reach_m: posture(u).reach(&c) as f32,
                ..Motion::default()
            };
            let stance = sk.stance(&clips, &raw);
            let f = forward(&sk, &stance, "eye");
            let (want_yaw, want_pitch) = (yaw.clamp(-100.0, 100.0), pitch.clamp(-89.0, 89.0));
            assert!(
                (yaw_deg(f) - want_yaw).abs() < 2.0,
                "u {u}: raw yaw {yaw}: {f:?}"
            );
            let elevation = gamecraft_math::rad_to_deg(f64::from(f.y.clamp(-1.0, 1.0).pasin()));
            assert!(
                (elevation - want_pitch).abs() < 2.0,
                "u {u}: raw pitch {pitch}: {f:?}"
            );
            assert_eq!(
                stance.report.head_limited,
                yaw.abs() > 100.0 || pitch.abs() > 89.0,
                "u {u}: {yaw} {pitch}"
            );
        }
    }
    assert_eq!(Limits::default().head_yaw_deg.1, HEAD_YAW_LIMIT_DEG as f32);
}

/// The same inputs give the same palette bits, and the simulation never hears of a pose: a
/// run that poses every tick hashes the same as one that never does.
#[test]
fn the_same_inputs_give_the_same_bits_and_the_simulation_never_hears() {
    let (sk, clips) = mannequin();
    for u in NOTCHES {
        for lean in [-1.0, 0.0, 0.7] {
            let m = Motion {
                upright: u as f32,
                lean,
                head_yaw_deg: 35.0,
                ..Motion::default()
            };
            let (a, b) = (
                sk.stance(&clips, &m).palette(&sk),
                sk.stance(&clips, &m).palette(&sk),
            );
            assert_eq!(bits(&a), bits(&b), "u {u}, lean {lean}");
        }
    }

    let c = Character::default();
    let run = |pose: bool| {
        let (world, id) = world_with_character(&c);
        let mut sim = Sim::new(world).unwrap();
        for _ in 0..10 {
            sim.step(1);
        }
        sim.set_input(
            id,
            Input {
                stance: Stance::Crouch,
                lean: 1.0,
                head_yaw_deg: 40.0,
                head_pitch_deg: -10.0,
                ..Input::default()
            },
        )
        .unwrap();
        let mut hashes = Vec::new();
        let mut crouched = false;
        for _ in 0..120 {
            sim.step(1);
            let p = *sim.posture(id).unwrap();
            crouched |= p.stance() == Stance::Crouch;
            if pose {
                let stance = sk.stance(&clips, &motion(&p, &c));
                assert!(stance.fit.is_finite() && stance.report.head_miss_m < 0.1);
                assert_eq!(stance.palette(&sk).len(), sk.len());
            }
            hashes.push(sim.state_hash());
        }
        assert!(crouched, "the character crouched and leaned on the way");
        hashes
    };
    let (posed, plain) = (run(true), run(false));
    assert_eq!(posed, plain);
    assert!(
        posed.windows(2).any(|w| w[0] != w[1]),
        "the posture moved the hash on the way down"
    );
}

/// The stance clips are authored for the simulation's own ladder: the three named clips at
/// the notches a stance asked for by name goes to, and prone flat at the lowest notch.
#[test]
fn the_pose_clips_share_the_simulation_s_ladder() {
    for (name, stance, upright) in [
        (POSE_STAND, Stance::Stand, POSE_STAND_UPRIGHT),
        (POSE_CROUCH, Stance::Crouch, POSE_CROUCH_UPRIGHT),
        (POSE_PRONE, Stance::Prone, POSE_PRONE_UPRIGHT),
        (POSE_PRONE_FLAT, Stance::Prone, POSE_PRONE_FLAT_UPRIGHT),
    ] {
        let notch = if name == POSE_PRONE_FLAT {
            stance.first_notch()
        } else {
            stance.default_notch()
        };
        assert_eq!(StanceClips::upright_of(name), Some(upright), "{name}");
        assert!(
            (notch_upright(notch) - f64::from(upright)).abs() < 1e-6,
            "{name}: notch {notch} at {}",
            notch_upright(notch)
        );
    }
}

/// A file whose stance clips miss the ladder is said once, in sentences that name the notch;
/// the mannequin's own clips are not.
#[test]
fn clips_that_miss_the_ladder_are_warned_of() {
    let (sk, _) = mannequin();
    let rig = sk.rig.clone();
    let c = Character::default();
    let motions: Vec<Motion> = NOTCHES.iter().map(|&u| motion(&posture(u), &c)).collect();

    let good = stance_clips(&rig, &clips());
    assert!(sk.stance_report(&good, &motions).is_empty());

    // Only a "crouch" that stands: prone and crouch are drawn from it, and miss by far.
    let standing_crouch = vec![common::one_key(POSE_CROUCH, &common::rest())];
    let bad = StanceClips::from_clips(&rig, &standing_crouch, &[]);
    let said = sk.stance_report(&bad, &motions);
    let text = said.join("\n");
    assert!(said.iter().any(|s| s.contains("`pose_prone`")), "{text}");
    assert!(said.iter().any(|s| s.contains("`pose_stand`")), "{text}");
    assert!(
        said.iter()
            .any(|s| s.contains("at upright 0.10") && s.contains("from where the simulation")),
        "{text}"
    );
    assert!(said.iter().any(|s| s.contains("at upright 0.45")), "{text}");
    // Bending the standing legs as far as they fold reaches the crouch notches and the
    // standing ones, to the centimetre or within the warning.
    for notch in [0.55, 0.65, 0.8, 1.0] {
        let line = format!("at upright {notch:.2}");
        assert!(!said.iter().any(|s| s.contains(&line)), "{text}");
    }

    // Without the flat clip prone flat is drawn from the raised one: 0.18 m, just under the
    // warning, and so not said; the file is told it lacks the clip all the same.
    let three = vec![common::stand(), common::crouch(), common::prone(false)];
    let no_flat = StanceClips::from_clips(&rig, &three, &[]);
    assert!(no_flat.missing().is_empty(), "the flat clip is optional");
    assert!(
        sk.stance_report(&no_flat, &motions).is_empty(),
        "{:?}",
        sk.stance_report(&no_flat, &motions)
    );
    let flat_from_up = sk.stance(&no_flat, &motion(&posture(NOTCHES[0]), &c));
    assert!(
        (flat_from_up.report.head_miss_m - 0.18).abs() < 0.02,
        "{}",
        flat_from_up.report.head_miss_m
    );
}

/// Counts (AGENTS.md rule 18): what a stance pose costs on the CPU for a rig of 104 joints,
/// and the palette's bytes. The numbers are printed; the bound is loose.
#[test]
fn counts_of_a_posed_character() {
    let (sk, clips) = with_joints(104);
    assert_eq!(sk.len(), 104);
    assert_eq!(sk.palette_bytes(), 104 * size_of::<Mat4>());
    let c = Character::default();
    let m = motion(
        &Posture {
            upright: 0.7,
            lean: 0.5,
            head_yaw_deg: 30.0,
            ..Posture::default()
        },
        &c,
    );
    // Warm, then count.
    for _ in 0..100 {
        let _ = sk.stance(&clips, &m).palette(&sk);
    }
    let n = 2000;
    let start = Instant::now();
    for _ in 0..n {
        let palette = sk.stance(&clips, &m).palette(&sk);
        assert_eq!(palette.len(), 104);
    }
    let us = start.elapsed().as_secs_f64() / f64::from(n) * 1e6;
    eprintln!(
        "counts: {} joints, {us:.1} us per stance pose and palette, {} palette bytes per character",
        sk.len(),
        sk.palette_bytes()
    );
    assert!(us < 4000.0, "{us} µs per posed character");
    assert_eq!((sk.joint("foot_l"), sk.joint("head")), (Some(14), Some(4)));
}
