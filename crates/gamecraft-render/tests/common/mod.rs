//! A box mannequin on a skeleton of 18 joints, built in code, with the stance clips a
//! character's file holds: a stand, a crouch and two prone poses, authored to the simulation's
//! ladder. Shared by the tests of the pose (`gamecraft_render::pose`).
//!
//! The mannequin is 1.80 m tall, eyes at 1.68 m, on 19 nodes: a root that is no joint, and
//! under it the pelvis, the spine, the chest, the neck, the head and the eyes, two arms and
//! two legs. A joint's node is one more than its index among the joints. The feet stand on
//! the ground at the model's origin, the body faces -Z, and the bind pose is the stand pose.

#![allow(dead_code)]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

pub mod boxes;
pub mod first_person;
pub mod gear;
pub mod glb;
pub mod skinned;
pub mod soldier;

use gamecraft_math::Portable;
use gamecraft_render::keyframes::{Channel, Clip, Interpolation, Path, Rig, Trs};
use gamecraft_render::pose::{
    Joint, Leg, Limits, POSE_CROUCH, POSE_PRONE, POSE_PRONE_FLAT, POSE_STAND, Roles, Skeleton,
    StanceClips,
};
use glam::{Mat4, Quat, Vec3};
use std::f32::consts::FRAC_PI_2;

/// The nodes of the rig, in index order.
pub const NODES: usize = 19;
pub const ROOT: usize = 0;
pub const HIPS: usize = 1;
pub const SPINE: usize = 2;
pub const CHEST: usize = 3;
pub const NECK: usize = 4;
pub const HEAD: usize = 5;
pub const EYE: usize = 6;
pub const WRIST_L: usize = 9;
pub const WRIST_R: usize = 12;
pub const THIGH_L: usize = 13;
pub const SHIN_L: usize = 14;
pub const FOOT_L: usize = 15;
pub const THIGH_R: usize = 16;
pub const SHIN_R: usize = 17;
pub const FOOT_R: usize = 18;

pub const NAMES: [&str; NODES] = [
    "root",
    "hips",
    "spine",
    "chest",
    "neck",
    "head",
    "eye",
    "shoulder_l",
    "elbow_l",
    "wrist_l",
    "shoulder_r",
    "elbow_r",
    "wrist_r",
    "thigh_l",
    "shin_l",
    "foot_l",
    "thigh_r",
    "shin_r",
    "foot_r",
];

pub const PARENTS: [Option<usize>; NODES] = [
    None,
    Some(ROOT),
    Some(HIPS),
    Some(SPINE),
    Some(CHEST),
    Some(NECK),
    Some(HEAD),
    Some(CHEST),
    Some(7),
    Some(8),
    Some(CHEST),
    Some(10),
    Some(11),
    Some(HIPS),
    Some(THIGH_L),
    Some(SHIN_L),
    Some(HIPS),
    Some(THIGH_R),
    Some(SHIN_R),
];

/// The radius of the head: its centre is at 1.68 m in the bind pose and its top at 1.80 m.
pub const HEAD_RADIUS: f32 = 0.12;
/// The thigh and the shin, metres.
pub const THIGH: f32 = 0.4;
pub const SHIN: f32 = 0.39;
/// How high the mannequin's axis lies over the ground when prone: with a level head its top
/// is then at 0.36 m, prone up on the elbows as the simulation has it, and with the head
/// turned to the side at 0.18 m, prone flat.
pub const LYING_HEIGHT: f32 = 0.06;

/// The joint each node is (the root is none): node 1 is joint 0.
pub fn joint(node: usize) -> usize {
    node - 1
}

fn at(translation: [f32; 3]) -> Trs {
    Trs {
        translation,
        ..Trs::IDENTITY
    }
}

/// The bind pose: standing, arms down, legs straight, the feet on the ground.
pub fn rest() -> Vec<Trs> {
    vec![
        at([0.0, 0.0, 0.0]),
        at([0.0, 0.95, 0.0]),
        at([0.0, 0.1, 0.0]),
        at([0.0, 0.15, 0.0]),
        at([0.0, 0.2, 0.0]),
        at([0.0, 0.1, 0.0]),
        at([0.0, 0.18, -0.08]),
        at([-0.2, 0.12, 0.0]),
        at([0.0, -0.28, 0.0]),
        at([0.0, -0.26, 0.0]),
        at([0.2, 0.12, 0.0]),
        at([0.0, -0.28, 0.0]),
        at([0.0, -0.26, 0.0]),
        at([-0.11, -0.08, 0.0]),
        at([0.0, -0.4, 0.0]),
        at([0.0, -0.39, 0.0]),
        at([0.11, -0.08, 0.0]),
        at([0.0, -0.4, 0.0]),
        at([0.0, -0.39, 0.0]),
    ]
}

pub fn rig() -> Rig {
    Rig {
        rest: rest(),
        parents: PARENTS.to_vec(),
    }
}

/// The mannequin's skeleton: every node but the root is a joint, bound in its rest pose.
pub fn skeleton() -> Skeleton {
    let rig = rig();
    let space = rig.rest_space();
    let joints: Vec<Joint> = (1..NODES)
        .map(|node| Joint {
            node,
            name: NAMES[node].to_string(),
            inverse_bind: space[node].inverse(),
        })
        .collect();
    Skeleton {
        joints,
        roles: Roles {
            hips: Some(joint(HIPS)),
            // The shoulder line: the base of the neck, where the simulation's hit capsule ends.
            chest: Some(joint(NECK)),
            head: Some(joint(HEAD)),
            eye: Some(joint(EYE)),
            legs: vec![
                Leg {
                    hip: joint(THIGH_L),
                    knee: joint(SHIN_L),
                    foot: joint(FOOT_L),
                },
                Leg {
                    hip: joint(THIGH_R),
                    knee: joint(SHIN_R),
                    foot: joint(FOOT_R),
                },
            ],
        },
        head_centre: Vec3::new(0.0, 1.68, 0.0),
        head_radius: HEAD_RADIUS,
        limits: Limits::default(),
        rig,
    }
}

/// The pitches about +X of a leg's thigh, shin and ankle (radians) that reach from the hip
/// joint `hip` to the ankle `ankle` in the sagittal plane, the knee forward and the sole
/// flat: the law of cosines. A positive pitch turns a bone that hangs down towards -Z.
pub fn leg_pitch(hip: [f32; 3], ankle: [f32; 3]) -> (f32, f32, f32) {
    let down = f64::from(hip[1] - ankle[1]);
    let forward = f64::from(hip[2] - ankle[2]);
    let d = (down * down + forward * forward).sqrt();
    let (l1, l2) = (f64::from(THIGH), f64::from(SHIN));
    let phi = forward.patan2(down);
    let at_hip = ((d * d + l1 * l1 - l2 * l2) / (2.0 * d * l1))
        .clamp(-1.0, 1.0)
        .pacos();
    let at_ankle = ((d * d + l2 * l2 - l1 * l1) / (2.0 * d * l2))
        .clamp(-1.0, 1.0)
        .pacos();
    (
        (phi + at_hip) as f32,
        (-(at_hip + at_ankle)) as f32,
        (at_ankle - phi) as f32,
    )
}

/// A clip of one key: the `locals` at time 0.
pub fn one_key(name: &str, locals: &[Trs]) -> Clip {
    let channels = locals
        .iter()
        .enumerate()
        .flat_map(|(node, trs)| {
            [
                (Path::Translation, trs.translation.to_vec()),
                (Path::Rotation, trs.rotation.to_vec()),
                (Path::Scale, trs.scale.to_vec()),
            ]
            .into_iter()
            .map(move |(path, values)| Channel {
                node,
                path,
                interpolation: Interpolation::Linear,
                times: vec![0.0],
                values,
            })
        })
        .collect();
    Clip {
        name: name.into(),
        duration: 0.0,
        channels,
    }
}

/// `pose_stand`: the bind pose.
pub fn stand() -> Clip {
    one_key(POSE_STAND, &rest())
}

/// `pose_crouch`: the middle crouch, as the simulation has it at 0.55 (the top of the head at
/// 0.99 m): the pelvis low and back, the feet ahead of it, the knees forward, the torso bent
/// 55 degrees and the head level.
pub fn crouch() -> Clip {
    let mut locals = rest();
    let hips = [0.0, 0.3, 0.12];
    locals[HIPS].translation = hips;
    locals[SPINE].rotation = Quat::from_rotation_x((-25.0f32).to_radians()).to_array();
    locals[CHEST].rotation = Quat::from_rotation_x((-30.0f32).to_radians()).to_array();
    locals[HEAD].rotation = Quat::from_rotation_x((55.0f32).to_radians()).to_array();
    for (thigh, shin, foot, x) in [
        (THIGH_L, SHIN_L, FOOT_L, -0.11),
        (THIGH_R, SHIN_R, FOOT_R, 0.11),
    ] {
        let (up, down, flat) = leg_pitch([x, hips[1] - 0.08, hips[2]], [x, 0.08, -0.12]);
        locals[thigh].rotation = Quat::from_rotation_x(up).to_array();
        locals[shin].rotation = Quat::from_rotation_x(down).to_array();
        locals[foot].rotation = Quat::from_rotation_x(flat).to_array();
    }
    one_key(POSE_CROUCH, &locals)
}

/// `pose_prone` (`flat` false: up, the head level and looking forward) and `pose_prone_flat`
/// (`flat` true: the head turned to the right): the body lies along the facing, its feet at
/// the origin and its head end ahead.
pub fn prone(flat: bool) -> Clip {
    let mut locals = rest();
    locals[HIPS].translation = [0.0, LYING_HEIGHT, -0.87];
    locals[HIPS].rotation = Quat::from_rotation_x(-FRAC_PI_2).to_array();
    locals[HEAD].rotation = if flat {
        Quat::from_rotation_y(-FRAC_PI_2).to_array()
    } else {
        Quat::from_rotation_x(FRAC_PI_2).to_array()
    };
    one_key(if flat { POSE_PRONE_FLAT } else { POSE_PRONE }, &locals)
}

/// The four stance clips of the mannequin's file.
pub fn clips() -> Vec<Clip> {
    vec![stand(), crouch(), prone(false), prone(true)]
}

pub fn stance_clips(rig: &Rig, clips: &[Clip]) -> StanceClips {
    StanceClips::from_clips(rig, clips, &[])
}

/// The mannequin with filler joints under the wrists and the head (fingers, a face) until it
/// has `joints` joints: a rig of the size of a real character's, for the counts.
pub fn with_joints(joints: usize) -> (Skeleton, StanceClips) {
    let mut locals = rest();
    let mut parents = PARENTS.to_vec();
    let mut names: Vec<String> = NAMES.iter().map(|n| n.to_string()).collect();
    let mut at = [WRIST_L, WRIST_R, HEAD];
    for i in 0..(joints.saturating_sub(NODES - 1)) {
        let parent = at[i % 3];
        at[i % 3] = parents.len();
        parents.push(Some(parent));
        names.push(format!("filler_{i}"));
        locals.push(Trs {
            translation: [0.0, 0.01, 0.0],
            ..Trs::IDENTITY
        });
    }
    let rig = Rig {
        rest: locals,
        parents,
    };
    let space = rig.rest_space();
    let list: Vec<Joint> = (1..rig.parents.len())
        .map(|node| Joint {
            node,
            name: names[node].clone(),
            inverse_bind: space[node].inverse(),
        })
        .collect();
    let sk = Skeleton {
        roles: skeleton().roles,
        joints: list,
        head_centre: Vec3::new(0.0, 1.68, 0.0),
        head_radius: HEAD_RADIUS,
        limits: Limits::default(),
        rig: rig.clone(),
    };
    sk.check().expect("a valid skeleton");
    (sk, stance_clips(&rig, &clips()))
}

/// A flat world with a default character standing at the origin: for the hash.
pub fn world_with_character(
    character: &gamecraft_world::Character,
) -> (gamecraft_world::World, gamecraft_world::EntityId) {
    let mut world = gamecraft_world::World::new("pose", 7);
    world.terrain = Some(gamecraft_world::Terrain {
        size_m: 256.0,
        cell_m: 4.0,
        source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
        ..Default::default()
    });
    let id = world
        .add_entity(gamecraft_world::EntityDraft {
            name: "hero".to_string(),
            position: [0.0, 0.0, 0.0],
            components: vec![gamecraft_world::Component::Character(character.clone())],
            ..Default::default()
        })
        .unwrap();
    (world, id)
}

/// The palette matrices as their bits, to compare two palettes exactly.
pub fn bits(palette: &[Mat4]) -> Vec<[u32; 16]> {
    palette
        .iter()
        .map(|m| m.to_cols_array().map(|c| c.to_bits()))
        .collect()
}

/// The rest pose of the rig, as a joint's name gives its node.
fn rest_of(sk: &Skeleton, name: &str) -> Option<Vec3> {
    let node = sk.node(sk.joint(name))?;
    Some(sk.rig.rest_space()[node].transform_point3(Vec3::ZERO))
}

/// Where the fingers of the `side` hand (`l` or `r`) point when nothing plays, and which way
/// its palm faces, in the model's axes: read from its joints (the middle finger's tip, the
/// thumb and the little finger) when it has them; a rig without fingers points them along
/// its forearm, the palm towards the body's inside (`gamecraft_render::hold` takes it so).
/// `None` for a rig without that hand.
pub fn hand_at_rest(sk: &Skeleton, side: &str) -> Option<(Vec3, Vec3)> {
    let wrist = rest_of(sk, &format!("hand_{side}"))?;
    let elbow = rest_of(sk, &format!("lowerarm_{side}"))?;
    let along = |tip: Vec3| (tip - wrist).normalize_or_zero();
    let fingers = rest_of(sk, &format!("middle_03_{side}"))
        .map(along)
        .filter(|f| f.length() > 1e-6)
        .unwrap_or_else(|| (wrist - elbow).normalize_or_zero());
    let palm = match (
        rest_of(sk, &format!("thumb_01_{side}")),
        rest_of(sk, &format!("pinky_01_{side}")),
    ) {
        (Some(thumb), Some(pinky)) => {
            let across = pinky - thumb;
            let n = if side == "l" {
                across.cross(fingers)
            } else {
                fingers.cross(across)
            };
            n.normalize_or_zero()
        }
        _ => {
            let inside = Vec3::X * if side == "l" { 1.0 } else { -1.0 };
            (inside - fingers * fingers.dot(inside)).normalize_or_zero()
        }
    };
    Some((fingers, palm))
}

/// The direction the palm of the `side` hand faces in a pose drawn with `palette`, in the
/// model's axes: the palm's direction at rest carried by the hand's joint.
pub fn palm_normal(sk: &Skeleton, palette: &[Mat4], side: &str) -> Vec3 {
    let (_, palm) = hand_at_rest(sk, side).expect("the rig has the hand");
    let joint = sk
        .joint(&format!("hand_{side}"))
        .expect("the rig has the hand");
    palette[joint].transform_vector3(palm).normalize_or_zero()
}

/// Where the fingers of the `side` hand point in a pose drawn with `palette`, in the model's
/// axes.
pub fn fingers_dir(sk: &Skeleton, palette: &[Mat4], side: &str) -> Vec3 {
    let (fingers, _) = hand_at_rest(sk, side).expect("the rig has the hand");
    let joint = sk
        .joint(&format!("hand_{side}"))
        .expect("the rig has the hand");
    palette[joint]
        .transform_vector3(fingers)
        .normalize_or_zero()
}

// ---- Locomotion clips (M6, stage 5) -------------------------------------------------------
// The mannequin walks, runs, crouches, crawls, turns in place, jumps and lands, all in place,
// for the tests of the locomotion graph (`gamecraft_render::locomotion`). A cyclic clip is
// built from a pose per share of its cycle, so its first key equals its last.

use gamecraft_render::locomotion::{
    CRAWL, CROUCH_IDLE, CROUCH_WALK, ClipInfo, DIRECTIONS, IDLE, JUMP, LAND, PRONE_IDLE, RUN,
    TURN_LEFT, TURN_RIGHT, WALK,
};
use std::f32::consts::{PI, TAU};

pub const SHOULDER_L: usize = 7;
pub const SHOULDER_R: usize = 10;

/// The speeds the locomotion clips were captured at, metres per second (`speed_mps`); a clip
/// that is not named here does not say.
pub const WALK_SPEED: f32 = 1.4;
pub const RUN_SPEED: f32 = 4.0;
pub const CROUCH_WALK_SPEED: f32 = 1.0;
pub const CRAWL_SPEED: f32 = 0.4;
/// Seconds per cycle of `walk`.
pub const WALK_PERIOD: f32 = 1.0;

/// A gait: how the limbs swing over a cycle.
#[derive(Clone, Copy)]
pub struct Gait {
    /// Seconds per cycle.
    pub period: f32,
    /// How far a thigh swings, degrees.
    pub swing_deg: f32,
    /// How far the knee of the leg behind bends, degrees.
    pub knee_deg: f32,
    /// How far the arms counter-swing, degrees.
    pub arm_deg: f32,
    /// How far the hips drop when both feet are down, metres.
    pub drop_m: f32,
    /// How far the hips sway sideways, metres.
    pub sway_m: f32,
    /// Where the gait moves towards from the facing: 0 ahead, 90 to the left.
    pub dir_deg: f32,
}

/// A clip of `frames` poses at `times` (seconds), linear between them.
pub fn keyed(name: &str, times: &[f32], frames: &[Vec<Trs>]) -> Clip {
    assert_eq!(times.len(), frames.len());
    let mut channels = Vec::new();
    for node in 0..frames[0].len() {
        for path in [Path::Translation, Path::Rotation, Path::Scale] {
            let value = |f: &Vec<Trs>| match path {
                Path::Translation => f[node].translation.to_vec(),
                Path::Rotation => f[node].rotation.to_vec(),
                Path::Scale => f[node].scale.to_vec(),
            };
            channels.push(Channel {
                node,
                path,
                interpolation: Interpolation::Linear,
                times: times.to_vec(),
                values: frames.iter().flat_map(value).collect(),
            });
        }
    }
    Clip {
        name: name.into(),
        duration: times[times.len() - 1],
        channels,
    }
}

/// A cyclic clip of `keys` intervals over `period` seconds from the pose at each share of the
/// cycle.
pub fn cycle(name: &str, period: f32, keys: usize, pose_at: impl Fn(f32) -> Vec<Trs>) -> Clip {
    let times: Vec<f32> = (0..=keys)
        .map(|k| period * k as f32 / keys as f32)
        .collect();
    // The last frame is the first, to the bit: a sine at the end of a cycle is not quite.
    let mut frames: Vec<Vec<Trs>> = (0..keys).map(|k| pose_at(k as f32 / keys as f32)).collect();
    let first = frames[0].clone();
    frames.push(first);
    keyed(name, &times, &frames)
}

/// Turns `node` by `q` on top of the pose it has.
pub fn add_turn(locals: &mut [Trs], node: usize, q: Quat) {
    let t = &mut locals[node];
    t.rotation = (Quat::from_array(t.rotation) * q).to_array();
}

/// The locals of a one-key clip at time 0 (a stance clip).
pub fn locals_of(clip: &Clip, rig: &Rig) -> Vec<Trs> {
    gamecraft_render::pose::Pose::from_clip(rig, clip, 0.0).locals
}

/// A walk cycle towards `gait.dir_deg` from the stance `base`: the thighs swing about the
/// horizontal axis that carries a hanging leg towards that direction, the knee of the leg
/// behind bends (`knee_deg * (1 - u) / 2` for a thigh at `u` of its swing), the arms
/// counter-swing, and the hips drop and sway. Both legs run the same cycle half a period
/// apart. For a gait ahead, the ankles of the two legs cross exactly when `sin(phase)` is 0.
pub fn gait_clip(name: &str, base: &[Trs], gait: &Gait) -> Clip {
    let dir = gait.dir_deg.to_radians();
    let towards = Vec3::new(-dir.psin(), 0.0, -dir.pcos());
    let axis = Vec3::NEG_Y.cross(towards).normalize_or_zero();
    cycle(name, gait.period, 8, |phase| {
        let phi = phase * TAU;
        let mut locals = base.to_vec();
        for (thigh, shin, foot, shoulder, offset) in [
            (THIGH_L, SHIN_L, FOOT_L, SHOULDER_L, 0.0),
            (THIGH_R, SHIN_R, FOOT_R, SHOULDER_R, PI),
        ] {
            let u = (phi + offset).psin();
            let thigh_deg = gait.swing_deg * u;
            let shin_deg = -gait.knee_deg * (1.0 - u) / 2.0;
            for (node, deg) in [
                (thigh, thigh_deg),
                (shin, shin_deg),
                (foot, -(thigh_deg + shin_deg) * 0.8),
                (shoulder, -gait.arm_deg * u),
            ] {
                add_turn(
                    &mut locals,
                    node,
                    Quat::from_axis_angle(axis, deg.to_radians()),
                );
            }
        }
        locals[HIPS].translation[0] += gait.sway_m * phi.psin();
        locals[HIPS].translation[1] -= gait.drop_m * (1.0 - (2.0 * phi).pcos()) / 2.0;
        locals
    })
}

/// `idle`: four seconds of breathing.
pub fn idle() -> Clip {
    cycle(IDLE, 4.0, 16, |phase| {
        let phi = phase * TAU;
        let mut locals = rest();
        add_turn(
            &mut locals,
            CHEST,
            Quat::from_rotation_x((1.5 * phi.psin()).to_radians()),
        );
        add_turn(
            &mut locals,
            HEAD,
            Quat::from_rotation_y((2.0 * phi.pcos()).to_radians()),
        );
        add_turn(
            &mut locals,
            SHOULDER_L,
            Quat::from_rotation_z((1.0 * (phi + PI).psin()).to_radians()),
        );
        add_turn(
            &mut locals,
            SHOULDER_R,
            Quat::from_rotation_z((-(phi + PI).psin()).to_radians()),
        );
        locals[HIPS].translation[1] -= 0.005 * (1.0 - phi.pcos()) / 2.0;
        locals
    })
}

/// `walk` ahead, and a gait for the other seven directions.
pub fn walk() -> Clip {
    gait_clip(
        WALK,
        &rest(),
        &Gait {
            period: WALK_PERIOD,
            swing_deg: 28.0,
            knee_deg: 40.0,
            arm_deg: 20.0,
            drop_m: 0.02,
            sway_m: 0.02,
            dir_deg: 0.0,
        },
    )
}

pub fn walk_towards(suffix: &str, dir_deg: f32) -> Clip {
    gait_clip(
        &format!("{WALK}{suffix}"),
        &rest(),
        &Gait {
            period: WALK_PERIOD,
            swing_deg: 22.0,
            knee_deg: 30.0,
            arm_deg: 15.0,
            drop_m: 0.015,
            sway_m: 0.015,
            dir_deg,
        },
    )
}

pub fn run() -> Clip {
    gait_clip(
        RUN,
        &rest(),
        &Gait {
            period: 0.7,
            swing_deg: 40.0,
            knee_deg: 60.0,
            arm_deg: 40.0,
            drop_m: 0.03,
            sway_m: 0.015,
            dir_deg: 0.0,
        },
    )
}

/// The speed [`sprint`] was made for, metres per second, and its cycle, seconds.
pub const SPRINT_SPEED: f32 = 5.5;
pub const SPRINT_PERIOD: f32 = 0.56;
/// How much of the cycle each foot of [`sprint`] is on the ground.
pub const SPRINT_DUTY: f32 = 0.2;

/// `sprint`: a run made from where the feet are, so that its foot is truly planted: for
/// [`SPRINT_DUTY`] of the cycle the ankle goes straight back at [`SPRINT_SPEED`] at its rest
/// height, and it swings forward in an arc between. In between the body flies.
pub fn sprint() -> Clip {
    let base = rest();
    let space = rig().rest_space();
    let at = |node: usize| space[node].transform_point3(Vec3::ZERO);
    let ankle_y = at(FOOT_L).y;
    let (thigh_m, shin_m) = (
        (at(SHIN_L) - at(THIGH_L)).length(),
        (at(FOOT_L) - at(SHIN_L)).length(),
    );
    const DROP_M: f32 = 0.09;
    let hip_y = at(THIGH_L).y - DROP_M;
    let step_m = SPRINT_SPEED * SPRINT_PERIOD * SPRINT_DUTY;
    cycle("sprint", SPRINT_PERIOD, 40, |phase| {
        let mut locals = base.clone();
        locals[HIPS].translation[1] -= DROP_M;
        for (thigh, shin, foot, shoulder, offset) in [
            (THIGH_L, SHIN_L, FOOT_L, SHOULDER_L, 0.0),
            (THIGH_R, SHIN_R, FOOT_R, SHOULDER_R, 0.5),
        ] {
            let p = (phase + offset).rem_euclid(1.0);
            // The ankle: how far ahead of the hip, and how high over its rest.
            let (ahead, up) = if p < SPRINT_DUTY {
                (step_m * (0.5 - p / SPRINT_DUTY), 0.0)
            } else {
                let q = (p - SPRINT_DUTY) / (1.0 - SPRINT_DUTY);
                (
                    -0.5 * step_m * (PI * q).pcos(),
                    0.42 * (PI * q).psin() * (1.0 - 0.45 * q),
                )
            };
            let down = hip_y - ankle_y - up;
            let reach = (ahead * ahead + down * down)
                .sqrt()
                .min((thigh_m + shin_m) * 0.9999);
            // Two bones: the knee ahead of the line from the hip to the ankle.
            let line = ahead.patan2(down);
            let at_hip = ((thigh_m * thigh_m + reach * reach - shin_m * shin_m)
                / (2.0 * thigh_m * reach))
                .clamp(-1.0, 1.0)
                .pacos();
            let at_knee = ((thigh_m * thigh_m + shin_m * shin_m - reach * reach)
                / (2.0 * thigh_m * shin_m))
                .clamp(-1.0, 1.0)
                .pacos();
            let thigh_turn = line + at_hip;
            let shin_turn = -(PI - at_knee);
            let swing = (p * TAU).pcos();
            for (node, turn) in [
                (thigh, thigh_turn),
                (shin, shin_turn),
                (foot, -(thigh_turn + shin_turn)),
                (shoulder, -0.8 * swing),
            ] {
                add_turn(&mut locals, node, Quat::from_rotation_x(turn));
            }
        }
        locals
    })
}

/// `crouch_idle`: the crouched stance, breathing.
pub fn crouch_idle() -> Clip {
    let base = locals_of(&crouch(), &rig());
    cycle(CROUCH_IDLE, 4.0, 8, |phase| {
        let mut locals = base.clone();
        add_turn(
            &mut locals,
            CHEST,
            Quat::from_rotation_x((1.0 * (phase * TAU).psin()).to_radians()),
        );
        locals
    })
}

pub fn crouch_walk() -> Clip {
    gait_clip(
        CROUCH_WALK,
        &locals_of(&crouch(), &rig()),
        &Gait {
            period: 1.1,
            swing_deg: 18.0,
            knee_deg: 20.0,
            arm_deg: 12.0,
            drop_m: 0.01,
            sway_m: 0.01,
            dir_deg: 0.0,
        },
    )
}

/// `prone_idle`: lying, the head nodding.
pub fn prone_idle() -> Clip {
    let base = locals_of(&prone(false), &rig());
    cycle(PRONE_IDLE, 4.0, 8, |phase| {
        let mut locals = base.clone();
        add_turn(
            &mut locals,
            HEAD,
            Quat::from_rotation_x((2.0 * (phase * TAU).psin()).to_radians()),
        );
        locals
    })
}

/// `crawl`: lying, the arms reaching and the legs kicking in turn, half a period apart.
pub fn crawl() -> Clip {
    let base = locals_of(&prone(false), &rig());
    cycle(CRAWL, 1.6, 16, |phase| {
        let phi = phase * TAU;
        let mut locals = base.clone();
        for (shoulder, shin, offset) in [(SHOULDER_L, SHIN_L, 0.0), (SHOULDER_R, SHIN_R, PI)] {
            let u = (1.0 + (phi + offset).psin()) / 2.0;
            add_turn(
                &mut locals,
                shoulder,
                Quat::from_rotation_x((-60.0 * u).to_radians()),
            );
            add_turn(
                &mut locals,
                shin,
                Quat::from_rotation_x((-30.0 * u).to_radians()),
            );
        }
        locals[HIPS].translation[1] += 0.008 * (2.0 * phi).psin();
        locals
    })
}

/// `turn_l` (`sign` 1) and `turn_r` (`sign` -1): standing, the pelvis twisting and the
/// weight shifting from foot to foot.
pub fn turn_clip(name: &str, sign: f32) -> Clip {
    cycle(name, 1.0, 8, |phase| {
        let phi = phase * TAU;
        let mut locals = rest();
        add_turn(
            &mut locals,
            HIPS,
            Quat::from_rotation_y((sign * 8.0 * phi.psin()).to_radians()),
        );
        add_turn(
            &mut locals,
            CHEST,
            Quat::from_rotation_y((sign * -5.0 * phi.psin()).to_radians()),
        );
        locals[HIPS].translation[0] += -sign * 0.02 * phi.psin();
        locals
    })
}

/// Both legs pitched: the thigh by `thigh_deg` forward, the shin by `shin_deg`, the foot so
/// that it stays level.
fn bend_legs(locals: &mut [Trs], thigh_deg: f32, shin_deg: f32, foot_deg: f32) {
    for (thigh, shin, foot) in [(THIGH_L, SHIN_L, FOOT_L), (THIGH_R, SHIN_R, FOOT_R)] {
        add_turn(locals, thigh, Quat::from_rotation_x(thigh_deg.to_radians()));
        add_turn(locals, shin, Quat::from_rotation_x(shin_deg.to_radians()));
        add_turn(locals, foot, Quat::from_rotation_x(foot_deg.to_radians()));
    }
}

/// `jump`: a crouch, a push, a tuck, and stretched out for the landing; played once.
pub fn jump() -> Clip {
    let frames: Vec<Vec<Trs>> = [
        (0.0, 0.0, 0.0, 0.0),
        (25.0, -50.0, 25.0, 0.12),
        (-5.0, 0.0, 5.0, 0.0),
        (60.0, -100.0, 40.0, 0.05),
        (0.0, 0.0, 0.0, 0.0),
    ]
    .into_iter()
    .map(|(thigh, shin, foot, drop)| {
        let mut locals = rest();
        bend_legs(&mut locals, thigh, shin, foot);
        locals[HIPS].translation[1] -= drop;
        locals
    })
    .collect();
    keyed(JUMP, &[0.0, 0.15, 0.3, 0.6, 0.9], &frames)
}

/// `land`: the knees give and straighten; played once.
pub fn land() -> Clip {
    let frames: Vec<Vec<Trs>> = [(0.0, 0.0), (30.0, 0.15), (0.0, 0.0)]
        .into_iter()
        .map(|(thigh, drop)| {
            let mut locals = rest();
            bend_legs(&mut locals, thigh, -2.0 * thigh, thigh);
            locals[HIPS].translation[1] -= drop;
            locals
        })
        .collect();
    keyed(LAND, &[0.0, 0.08, 0.3], &frames)
}

/// Every locomotion clip the mannequin's file holds.
pub fn locomotion_clips() -> Vec<Clip> {
    let mut clips = vec![
        idle(),
        walk(),
        run(),
        crouch_idle(),
        crouch_walk(),
        prone_idle(),
        crawl(),
        turn_clip(TURN_LEFT, 1.0),
        turn_clip(TURN_RIGHT, -1.0),
        jump(),
        land(),
    ];
    for &(suffix, dir_deg) in DIRECTIONS.iter().skip(1) {
        clips.push(walk_towards(suffix, dir_deg));
    }
    clips
}

/// What the file says of its clips in `extras.gamecraft`: the speed each gait was captured
/// at. The variants of `walk` were captured with it.
pub fn clip_infos(clips: &[Clip]) -> Vec<(String, ClipInfo)> {
    let mut out = Vec::new();
    for name in [WALK, RUN, CROUCH_WALK, CRAWL] {
        let speed = match name {
            WALK => WALK_SPEED,
            RUN => RUN_SPEED,
            CROUCH_WALK => CROUCH_WALK_SPEED,
            _ => CRAWL_SPEED,
        };
        out.push((
            name.to_string(),
            ClipInfo {
                speed_mps: Some(speed),
                looped: None,
                ..ClipInfo::default()
            },
        ));
        if name == WALK {
            for c in clips
                .iter()
                .filter(|c| c.name.starts_with(&format!("{WALK}_")))
            {
                out.push((
                    c.name.clone(),
                    ClipInfo {
                        speed_mps: Some(speed),
                        looped: None,
                        ..ClipInfo::default()
                    },
                ));
            }
        }
    }
    out
}
