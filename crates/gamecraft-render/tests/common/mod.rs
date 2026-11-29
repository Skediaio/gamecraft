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
