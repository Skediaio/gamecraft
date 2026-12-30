//! The drag pose's numbers on the engine's mannequin (`gamecraft_render::drag`;
//! `docs/design/characters.md`, *Dragging a body that is down*): pure maths, no GPU, nothing
//! drawn. The picture is in `drag_picture.rs`. The holder's feet on the ground, on the flat
//! and on a slope, as the renderer poses it: the gait's feet on the ground the host found
//! under them ([`Skeleton::feet_on`]), then the drag's crouch over it ([`Skeleton::drags`]),
//! with the ground taken from where the ankles stood in the pose before, as the window hands
//! it over. The oracle: each ankle and each toe 0 to 0.12 m
//! over the ground under it, and the sole within 5 degrees of the ground's plane. Until
//! 2026-12-30 the drag put the ankles a pelvis's drop under a slope: `feet_on` carries that
//! drop in the fit, and the drag read the ground as if the rig's origin were the entity's.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use gamecraft_math::Portable;
use gamecraft_render::foot_ik::{FootGround, GroundUnderFoot};
use gamecraft_render::locomotion::LocomotionState;
use gamecraft_render::model::{self, ModelData};
use gamecraft_render::pose::{Motion, Skeleton, StancePose};
use gamecraft_render::rig::{BodyMotion, CharacterRig};
use gamecraft_sim::Dragging;
use gamecraft_world::{Character, EntityId};
use glam::{Mat4, Quat, Vec3};

/// The frames posed: more than a walk cycle (0.9375 s at any speed), the drag fully in.
const FRAMES: usize = 150;
/// The drag's speed on the mannequin: half its walk, as the block's default has it.
const DRAG_SPEED_MPS: f32 = 0.8;
/// The oracle's bounds.
const OVER_GROUND_M: (f32, f32) = (0.0, 0.12);
const SOLE_OFF_DEG: f32 = 5.0;

fn repo(path: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

/// The engine's mannequin, as the renderer reads it.
fn mannequin() -> CharacterRig {
    let bytes = std::fs::read(repo("examples/characters/mannequin.glb")).unwrap();
    let data: ModelData = model::parse(&bytes, &|_: &str| None).expect("the mannequin reads");
    data.rig.as_ref().expect("the mannequin is a rig").clone()
}

/// On its feet, as the simulation has a character that does not move.
fn standing() -> Motion {
    BodyMotion {
        upright: 1.0,
        grounded: true,
        ..BodyMotion::default()
    }
    .motion(&Character::default(), 0.0)
}

/// The ground of a plane at `slope_deg` rising towards -z, the way the holder faces: its
/// height over the entity's position (the origin) is `-tan(slope) * z`.
fn plane(slope_deg: f32) -> impl Fn(f32, f32) -> f32 {
    let (sin, cos) = gamecraft_math::deg_to_rad(f64::from(slope_deg)).psin_cos();
    let t = (sin / cos) as f32;
    move |_, z| -t * z
}

/// The plane's unit outward normal, world axes.
fn normal(slope_deg: f32) -> [f32; 3] {
    let (sin, cos) = gamecraft_math::deg_to_rad(f64::from(slope_deg)).psin_cos();
    [0.0, cos as f32, sin as f32]
}

/// The ground under the holder's feet from where their ankles stood in `pose`, as the window
/// finds it and hands it over: under each ankle the ground's height over the entity's
/// position and its normal. The holder faces -z, so its axes are the world's.
fn ground_under(
    sk: &Skeleton,
    pose: &StancePose,
    h: &dyn Fn(f32, f32) -> f32,
    n: [f32; 3],
) -> FootGround {
    FootGround {
        feet: sk
            .roles
            .legs
            .iter()
            .map(|leg| {
                let ankle = pose.joint_position(sk, leg.foot)?;
                Some(GroundUnderFoot {
                    height_m: h(ankle.x, ankle.z),
                    normal: n,
                })
            })
            .collect(),
    }
}

fn rotation(m: Mat4) -> Quat {
    let (_, rotation, _) = m.to_scale_rotation_translation();
    rotation
}

/// The sole's plane of the foot `joint` in `pose`, as the normal the foot stands on: the
/// model's +Y (the foot's up, opposite the sole's outward normal) turned as the joint is
/// turned from its rest, in metres over the entity's position (the model's axes).
fn sole_normal(sk: &Skeleton, pose: &StancePose, joint: usize) -> Vec3 {
    let node = sk.joints[joint].node;
    let rest = rotation(sk.rig.rest_space()[node]);
    let now = rotation(sk.globals(&pose.pose)[node]);
    pose.fit
        .transform_vector3(now * rest.inverse() * Vec3::Y)
        .normalize_or(Vec3::Y)
}

/// What the holder's feet came to in a frame: an ankle's and its toes' height over the ground
/// under it, metres, and how far the sole's normal is from the ground's, degrees.
#[derive(Clone, Copy, Debug)]
struct Foot {
    ankle_over: f32,
    toes_over: f32,
    sole_off_deg: f32,
}

/// Poses [`FRAMES`] frames of a holder dragging a body whose chest is at `point` (metres in
/// its frame, before it at -z) over the ground `h` with the normal `n`: per frame the gait's
/// feet on the ground under them and then the drag's crouch, the ground from the pose before,
/// as the window does. What the feet came to, per frame.
fn drag(
    sk: &Skeleton,
    point: [f64; 3],
    h: &dyn Fn(f32, f32) -> f32,
    n: [f32; 3],
) -> Vec<Vec<Foot>> {
    let set = mannequin()
        .locomotion
        .expect("the engine's mannequin has locomotion clips");
    let motion = Motion {
        speed_mps: DRAG_SPEED_MPS,
        ..standing()
    };
    let dragging = Dragging {
        body: EntityId(2),
        shoulders: [[-0.19, point[1], point[2]], [0.19, point[1], point[2]]],
        point,
    };
    let mut state = LocomotionState::default();
    let mut out = Vec::new();
    let mut last: Option<StancePose> = None;
    for _ in 0..FRAMES {
        let mut drawn = state.step(&set, sk, &motion, 1.0 / 60.0).drawn;
        let ground = last
            .as_ref()
            .map(|p| ground_under(sk, p, h, n))
            .unwrap_or_default();
        sk.feet_on(&mut drawn, &ground, &motion);
        assert!(
            sk.drags(&mut drawn, &dragging, 1.0, &motion, Some(&ground)),
            "the drag poses the holder"
        );
        let mut feet = Vec::new();
        for (i, leg) in sk.roles.legs.iter().enumerate() {
            let ankle = drawn.joint_position(sk, leg.foot).unwrap();
            let toes = drawn
                .joint_position(sk, sk.joint(&format!("ball_{}", ["l", "r"][i])).unwrap())
                .unwrap();
            feet.push(Foot {
                ankle_over: ankle.y - h(ankle.x, ankle.z),
                toes_over: toes.y - h(toes.x, toes.z),
                sole_off_deg: sole_normal(sk, &drawn, leg.foot)
                    .angle_between(Vec3::from(n))
                    .to_degrees(),
            });
        }
        last = Some(drawn);
        out.push(feet);
    }
    out
}

/// The oracle over every frame but the first (before it the host has no ground: the window's
/// first picture has none either). What was measured at the last frame is printed.
fn on_the_ground(frames: &[Vec<Foot>], what: &str) {
    for (frame, feet) in frames.iter().enumerate().skip(1) {
        for (i, foot) in feet.iter().enumerate() {
            for (what, over) in [("ankle", foot.ankle_over), ("toes", foot.toes_over)] {
                assert!(
                    (OVER_GROUND_M.0..=OVER_GROUND_M.1).contains(&over),
                    "{what}, frame {frame}, leg {i}: the {what} {over} m over the ground, not \
                     between {OVER_GROUND_M:?}"
                );
            }
            assert!(
                foot.sole_off_deg <= SOLE_OFF_DEG,
                "{what}, frame {frame}, leg {i}: the sole {sole_off_deg} degrees off the \
                 ground's plane, not within {SOLE_OFF_DEG}",
                sole_off_deg = foot.sole_off_deg
            );
        }
    }
    let last = frames.last().unwrap();
    println!(
        "{what}: the last frame's left ankle {:?}, toes {:?}, sole {:?} degrees off; right \
         ankle {:?}, toes {:?}, sole {:?} degrees off",
        last[0].ankle_over,
        last[0].toes_over,
        last[0].sole_off_deg,
        last[1].ankle_over,
        last[1].toes_over,
        last[1].sole_off_deg
    );
}

#[test]
fn the_holders_feet_rest_on_the_flat_ground() {
    let sk = mannequin().skeleton;
    let flat = |_, _| 0.0;
    let frames = drag(&sk, [0.0, 0.28, -0.62], &flat, normal(0.0));
    on_the_ground(&frames, "on flat ground");
    // As the picture's oracle measured before this test (2026-12-29, 22:55): the ankle at its
    // rest height, the toes 0.05 m lower: the flat pose did not move.
    let last = frames.last().unwrap();
    for foot in last {
        assert!(
            (foot.ankle_over - 0.079).abs() < 0.002 && (foot.toes_over - 0.030).abs() < 0.002,
            "the flat pose moved: {foot:?}"
        );
    }
}

/// A slope of 20 degrees within the walk limit, rising towards the body, walked down: the
/// feet on it, the soles on its plane; with the body's chest where the simulation puts it,
/// level from the body's feet (so uphill of the holder, higher over its feet), which makes
/// the crouch shallower.
#[test]
fn the_holders_feet_rest_on_a_slope() {
    let sk = mannequin().skeleton;
    let h = plane(20.0);
    for (what, point_y) in [("chest as on the flat", 0.30), ("chest uphill", 0.66)] {
        let frames = drag(&sk, [0.0, point_y, -0.62], &h, normal(20.0));
        on_the_ground(&frames, &format!("on the slope, {what}"));
    }
}
