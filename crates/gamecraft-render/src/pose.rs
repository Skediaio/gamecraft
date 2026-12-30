//! The pose of a skeleton: the maths behind skinning and the stance pose (M6, stage 4;
//! `docs/design/animation.md`, *The pose of a skeleton*).
//!
//! A skinned model is drawn through a **palette**: one matrix per joint, `G[j] · IBM[j]`,
//! where the joint stands in the posed model times its inverse bind matrix, and a vertex
//! follows the joints it is bound to (a vertex rigidly attached to a joint turns about that
//! joint). This module computes poses on the CPU, with no GPU, no file and no clock of its own:
//!
//! - [`Skeleton`]: the joints of a skin over the file's [`Rig`], each with its name and its
//!   inverse bind matrix, and the joints a stance needs by role. [`Skeleton::globals`] gives
//!   every joint's model-space matrix for a [`Pose`] and [`Skeleton::palette`] the palette.
//! - [`Pose`]: the local transform of every node of the rig: the rest pose, a clip at a time,
//!   or two poses blended ([`Pose::blend`]: translations and scales on the line, rotations
//!   along the arc).
//! - [`two_bone`]: the analytic two-bone solver of a leg or an arm, bending towards a pole.
//! - [`Skeleton::stance`]: **the stance pose**. A character's file holds one-key clips,
//!   `pose_stand`, `pose_crouch` and `pose_prone`, and may hold more such as `pose_prone_flat`,
//!   each at an upright share ([`StanceClips`]). The posture the host hands over as a
//!   [`Motion`] picks and blends between them; the model is scaled to the character's
//!   `height_m`, shifted so that the head is where the simulation says it is, its legs are
//!   solved to the feet the clip planted, its body rolls about the ground under the pelvis for
//!   a lean and its head turns, within the declared [`Limits`]. What could not be reached is
//!   in the [`StanceReport`].
//! - [`Skeleton::in_posture`]: the same posture (the lean, the look, a lying body's eyes at the
//!   simulation's reach, the character's height) on a pose that came from a clip, as the
//!   locomotion graph's clips do (`crate::locomotion`), planting and shifting nothing.
//! - After either, [`crate::foot_ik`] plants the feet on uneven ground, as the host hands it
//!   over; what it did is in the [`StanceReport`] too.
//!
//! Everything is `f32` `glam` with `libm`, as `keyframes` is, so the same inputs give the same
//! palette on every platform. Nothing here is hashed, written to a document or fed back: the
//! simulation is authoritative and never hears of a pose, and a pose that disagrees with it is
//! a bug of the pose, which the oracles of `tests/stance_pose.rs` tie to it. Nothing is drawn
//! until VisionCraft skins (`docs/roadmap.md`, M6): the palette is the deliverable.

use crate::keyframes::{self, Clip, Rig, Trs};
use gamecraft_math::Portable;
use glam::{Mat4, Quat, Vec3};

/// How far a full lean moves the shoulders sideways, metres: the simulation's own number, so
/// the hit volume and the visible body lean alike.
pub const LEAN_SHIFT_M: f32 = 0.35;
/// The most a lean moves the shoulders, as a share of their height over the ground: a lying
/// body's shoulders are too low to move far sideways, so its lean fades with their height
/// instead of ending at a threshold.
pub const LEAN_SHARE_OF_HEIGHT: f32 = 0.6;

/// The clips a character's file holds for its stance: `pose_stand` at
/// [`POSE_STAND_UPRIGHT`], `pose_crouch` at [`POSE_CROUCH_UPRIGHT`] and `pose_prone` at
/// [`POSE_PRONE_UPRIGHT`]: the notches a stance asked for by name goes to (standing tall, the
/// middle crouch, prone up on the elbows). `pose_prone_flat` at [`POSE_PRONE_FLAT_UPRIGHT`]
/// is optional: without it prone, flat is drawn with `pose_prone`. Other stance clips come
/// with their upright share ([`StanceClips::from_clips`]).
pub const POSE_STAND: &str = "pose_stand";
pub const POSE_CROUCH: &str = "pose_crouch";
pub const POSE_PRONE: &str = "pose_prone";
pub const POSE_PRONE_FLAT: &str = "pose_prone_flat";
pub const POSE_STAND_UPRIGHT: f32 = 1.0;
/// How much a hidden joint's skin shrinks ([`Skeleton::palette_hiding`]): a point wide.
pub const HIDDEN_SCALE: f32 = 1e-3;
/// How much a model shrinks that a picture leaves out whole
/// ([`Skeleton::palette_left_out`], [`crate::scope::left_out`]): into a point a hundredth of a
/// millimetre wide at a place no view through the eyes can see (the eye itself, where the near
/// plane, 1 cm at the least, clips it). The renderer wants an affine matrix, so not zero.
pub const LEFT_OUT_SCALE: f32 = 1e-5;
pub const POSE_CROUCH_UPRIGHT: f32 = 0.55;
pub const POSE_PRONE_UPRIGHT: f32 = 0.2;
pub const POSE_PRONE_FLAT_UPRIGHT: f32 = 0.1;

/// The upright shares of the lowest notch (flat on the ground) and of the highest (standing
/// tall).
pub const UPRIGHT_MIN: f32 = 0.1;
pub const UPRIGHT_MAX: f32 = 1.0;

/// How far the head of a stance clip may end from where the simulation puts it before the
/// model is warned, metres ([`Skeleton::stance_report`]).
pub const POSE_MISS_WARN_M: f32 = 0.2;

/// A joint of a skin: a node of the model's rig with its name and its inverse bind matrix.
#[derive(Clone, Debug, PartialEq)]
pub struct Joint {
    /// The node of the rig ([`Rig::rest`], [`Rig::parents`]).
    pub node: usize,
    /// Its name in the file: what clips, sockets and gear refer to.
    pub name: String,
    /// The joint's bind pose, model space from it: a vertex's place in the joint's frame is
    /// this times its place in the model.
    pub inverse_bind: Mat4,
}

/// A leg: the hip, the knee and the ankle, each the parent of the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Leg {
    pub hip: usize,
    pub knee: usize,
    pub foot: usize,
}

/// The joints a stance pose needs, by role: indices into [`Skeleton::joints`]. A role left
/// out is not used: no head, and the top of the body is carried by the hips; no legs, and no
/// foot is planted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Roles {
    /// The pelvis: the body turns for a lean about the ground under it, how far it is from
    /// upright says how far the body lies, and its forward says where the knees bend to.
    pub hips: Option<usize>,
    /// The shoulders: what a lean moves [`LEAN_SHIFT_M`] sideways.
    pub chest: Option<usize>,
    /// The head: it takes the look and stays level in a lean.
    pub head: Option<usize>,
    /// The eyes: the pose is compared with the simulation's eye at them, and a lying body's
    /// eyes are put where the simulation's are.
    pub eye: Option<usize>,
    /// The legs that are solved to their planted feet.
    pub legs: Vec<Leg>,
}

/// The declared limits of a stance's turns, degrees, as (minimum, maximum). The simulation
/// limits what it asks for ([`Motion`]); these stop a hand-built motion, on top of a clip
/// whose head was already turned.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    /// The head's turn left and right in the model's own axes.
    pub head_yaw_deg: (f32, f32),
    /// The head's turn down and up.
    pub head_pitch_deg: (f32, f32),
    /// The upper body's roll in a lean, left and right.
    pub lean_deg: (f32, f32),
}

impl Default for Limits {
    /// A head that turns as far as the simulation lets it standing, and bends as far as it
    /// looks; a lean of 60 degrees at most.
    fn default() -> Self {
        Limits {
            head_yaw_deg: (-100.0, 100.0),
            head_pitch_deg: (-89.0, 89.0),
            lean_deg: (-60.0, 60.0),
        }
    }
}

/// The nodes (indices into the rig) of the joints a posture acts on, each `None` when the
/// file names no such joint.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Joints {
    hips: Option<usize>,
    chest: Option<usize>,
    head: Option<usize>,
    eye: Option<usize>,
}

/// The joints of one skin over a model's rig, and what a pose needs to know of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Skeleton {
    /// The file's nodes: each one's rest transform and parent.
    pub rig: Rig,
    /// The joints, one per palette slot.
    pub joints: Vec<Joint>,
    /// The joints the stance pose needs, by role.
    pub roles: Roles,
    /// The centre of the head in the bind pose, model space in the model's own units. The top
    /// of the head is this much above it in every pose: a sphere, so that a head tilted or
    /// lying still has a top.
    pub head_centre: Vec3,
    /// The head's radius, in the model's own units.
    pub head_radius: f32,
    /// The declared limits of the stance's turns.
    pub limits: Limits,
}

/// The local transform of every node of a rig at a moment.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pose {
    /// One per node of the rig ([`Rig::parents`]).
    pub locals: Vec<Trs>,
}

/// A stance clip at the upright share it was authored for.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyPose {
    /// The upright share the clip shows, [`UPRIGHT_MIN`] to [`UPRIGHT_MAX`].
    pub upright: f32,
    /// Its pose.
    pub pose: Pose,
}

/// The stance clips of a character's file, by upright share.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StanceClips {
    keys: Vec<KeyPose>,
    missing: Vec<&'static str>,
}

/// What the host hands over each frame for a character's pose: the posture as the simulation
/// has it, and the character's measures. Plain numbers: the renderer never sees the
/// simulation, as it never sees a device.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    /// Standing height, metres; 0, the model's own.
    pub height_m: f32,
    /// Eye height over the feet, metres; 0, the eye is not compared.
    pub eye_height_m: f32,
    /// How upright the body is: a share of the standing height, 0.1 to 1.
    pub upright: f32,
    /// -1 (leaning left) to 1 (leaning right).
    pub lean: f32,
    /// Where the head looks apart from the facing, degrees counter-clockwise (negative turns
    /// it to the right).
    pub head_yaw_deg: f32,
    /// Where the head looks, degrees up from level.
    pub head_pitch_deg: f32,
    /// How far the simulation puts the body's head end ahead of its feet, metres: its
    /// `reach`, 0 upright.
    pub reach_m: f32,
    /// How fast the character moves over the ground, metres per second; 0 when it stands
    /// still. For the locomotion graph (`crate::locomotion`), as the three fields below.
    pub speed_mps: f32,
    /// Where it moves towards, apart from its facing: degrees counter-clockwise, 0 straight
    /// ahead, 90 to its left, -90 to its right, 180 back. The body itself faces where the
    /// simulation faces it.
    pub move_dir_deg: f32,
    /// How fast the facing turns, degrees per second; positive counter-clockwise, so positive
    /// is a turn to the left.
    pub turn_rate_deg: f32,
    /// On the ground or on a solid, as the simulation has it (`Body::grounded`); false in the
    /// air.
    pub grounded: bool,
    /// The simulation lets the character run and its input asks to: running is standing only.
    pub run: bool,
    /// Its input holds `aiming`: for a pack's graph with a gait of its own for it
    /// (`crate::locomotion`). The weapon's raise is the hold's ([`crate::hold`]).
    pub aiming: bool,
    /// Where the character sits ([`crate::seated`]): in no seat, or in a seat, the driver's
    /// or another. A seated body takes the stance pose and sits; it plays no locomotion clip.
    pub seat: crate::seated::Seat,
}

impl Default for Motion {
    /// A default character standing tall and still on the ground, its head straight.
    fn default() -> Self {
        Motion {
            height_m: 1.8,
            eye_height_m: 1.65,
            upright: UPRIGHT_MAX,
            lean: 0.0,
            head_yaw_deg: 0.0,
            head_pitch_deg: 0.0,
            reach_m: 0.0,
            speed_mps: 0.0,
            move_dir_deg: 0.0,
            turn_rate_deg: 0.0,
            grounded: true,
            run: false,
            aiming: false,
            seat: crate::seated::Seat::None,
        }
    }
}

impl Motion {
    /// The same motion with every number made safe: what is not finite, or no length, is 0;
    /// the upright share and the lean are within their range; a non-finite upright share is
    /// standing tall. Every pose is taken on a sane motion ([`Skeleton::stance`],
    /// [`Skeleton::in_posture`], `locomotion`).
    pub(crate) fn sane(self) -> Motion {
        let positive = |v: f32| if v.is_finite() && v > 0.0 { v } else { 0.0 };
        Motion {
            height_m: positive(self.height_m),
            eye_height_m: positive(self.eye_height_m),
            upright: if self.upright.is_finite() {
                self.upright.clamp(UPRIGHT_MIN, UPRIGHT_MAX)
            } else {
                UPRIGHT_MAX
            },
            lean: if self.lean.is_finite() {
                self.lean.clamp(-1.0, 1.0)
            } else {
                0.0
            },
            head_yaw_deg: finite_or_zero(self.head_yaw_deg),
            head_pitch_deg: finite_or_zero(self.head_pitch_deg),
            reach_m: if self.reach_m.is_finite() {
                self.reach_m.max(0.0)
            } else {
                0.0
            },
            speed_mps: if self.speed_mps.is_finite() {
                self.speed_mps.abs()
            } else {
                0.0
            },
            move_dir_deg: finite_or_zero(self.move_dir_deg),
            turn_rate_deg: finite_or_zero(self.turn_rate_deg),
            grounded: self.grounded,
            run: self.run,
            aiming: self.aiming,
            seat: self.seat,
        }
    }

    /// The simulation's eye over the feet, in the model's axes (facing -Z, right +X): `lean`
    /// times [`LEAN_SHIFT_M`] sideways, `upright` times `eye_height_m` up and `reach_m` ahead.
    pub fn eye(self) -> Vec3 {
        Vec3::new(
            self.lean * LEAN_SHIFT_M,
            self.upright * self.eye_height_m,
            -self.reach_m,
        )
    }
}

fn finite_or_zero(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

/// A stance pose: what to draw, and how far it is from what the simulation says.
#[derive(Clone, Debug, PartialEq)]
pub struct StancePose {
    /// The local transforms.
    pub pose: Pose,
    /// Model space from the rig's: the scale that makes the model the character's height and
    /// the shift that puts the head where the simulation has it. The palette is this times
    /// [`Skeleton::palette`]; the instance matrix stays what it is.
    pub fit: Mat4,
    /// What was reached, and what was not.
    pub report: StanceReport,
}

impl StancePose {
    /// The palette to draw with: the fit times each joint's matrix times its inverse bind
    /// matrix.
    pub fn palette(&self, skeleton: &Skeleton) -> Vec<Mat4> {
        skeleton.palette_with(&skeleton.globals(&self.pose), self.fit)
    }

    /// Where a joint is, in metres over the entity's position (the model's axes).
    pub fn joint_position(&self, skeleton: &Skeleton, joint: usize) -> Option<Vec3> {
        skeleton.joint_position(&skeleton.globals(&self.pose), self.fit, joint)
    }

    /// The top of the head, in metres over the entity's position: the centre of the head's
    /// sphere, carried by the head's joint (by the hips without a head), and its radius.
    pub fn head_top(&self, skeleton: &Skeleton) -> Option<Vec3> {
        let anchor = skeleton
            .node(skeleton.roles.head)
            .or(skeleton.node(skeleton.roles.hips))?;
        let rest = matrix(&skeleton.rig.rest_space(), anchor)
            .inverse()
            .transform_point3(skeleton.head_centre);
        let scale = self.fit.transform_vector3(Vec3::Y).length();
        let centre = self.fit.transform_point3(
            matrix(&skeleton.rig.space(&self.pose.locals), anchor).transform_point3(rest),
        );
        Some(centre + Vec3::new(0.0, skeleton.head_radius * scale, 0.0))
    }
}

/// How far a stance pose is from what the simulation says, in metres at the character's size.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StanceReport {
    /// The top of the head, from `upright` times the standing height over the feet.
    pub head_miss_m: f32,
    /// The eye joint, from the simulation's eye ([`Motion::eye`]).
    pub eye_miss_m: f32,
    /// Each leg's ankle, from the foot its clip planted.
    pub foot_miss_m: Vec<f32>,
    /// The feet on uneven ground ([`crate::foot_ik`], [`Skeleton::feet_on`]): one entry per leg
    /// in the order of the roles, once the feet were corrected; empty otherwise.
    pub feet: Vec<crate::foot_ik::FootCorrection>,
    /// How far the pelvis came down so that the foot on the lowest ground reaches, metres at
    /// the character's size; 0 when it did not.
    pub pelvis_drop_m: f32,
    /// The head was asked to turn further than [`Limits`] allows, and stopped there.
    pub head_limited: bool,
    /// The lean asked for more roll than [`Limits`] allows.
    pub lean_limited: bool,
    /// The character sits ([`Skeleton::sits`]): what sitting did; `None` standing.
    pub seat: Option<crate::seated::SeatReport>,
    /// The character carries a body in its hands ([`Skeleton::carries`]): what carrying did;
    /// `None` with empty hands.
    pub carry: Option<crate::carry::CarryReport>,
    /// The character drags a body that is down by its shoulders ([`Skeleton::drags`]): what
    /// the pose did; `None` while it drags nothing.
    pub drag: Option<crate::drag::DragReport>,
}

/// The matrix at `i`, the identity beyond the list.
pub(crate) fn matrix(mats: &[Mat4], i: usize) -> Mat4 {
    mats.get(i).copied().unwrap_or(Mat4::IDENTITY)
}

/// Where a node is in a list of model-space matrices.
pub(crate) fn origin(mats: &[Mat4], node: usize) -> Vec3 {
    matrix(mats, node).transform_point3(Vec3::ZERO)
}

/// How far the body lies, read off the pelvis in `globals`: 0 upright, 1 flat on the ground
/// (how far the pelvis has rolled off vertical). Without a pelvis the body is upright.
pub(crate) fn lying(globals: &[Mat4], hips: Option<usize>) -> f32 {
    hips.map_or(0.0, |h| {
        (1.0 - matrix(globals, h).transform_vector3(Vec3::Y).y.abs()).clamp(0.0, 1.0)
    })
}

/// How far along the facing a body is shifted so that, as it lies (`lying`), its eyes go to
/// where the simulation's are: `reach_m` ahead. Without an eye joint, nothing.
fn reach_shift(globals: &[Mat4], eye: Option<usize>, lying: f32, reach_m: f32, scale: f32) -> f32 {
    eye.map_or(0.0, |eye| {
        lying * (-reach_m / scale - origin(globals, eye).z)
    })
}

impl Skeleton {
    /// How many joints, and so how many matrices the palette has.
    pub fn len(&self) -> usize {
        self.joints.len()
    }

    /// Whether there is no joint at all.
    pub fn is_empty(&self) -> bool {
        self.joints.is_empty()
    }

    /// The palette's size in bytes: one 4x4 matrix of `f32` per joint.
    pub fn palette_bytes(&self) -> usize {
        self.joints.len() * size_of::<Mat4>()
    }

    /// The top of the head over the feet in the bind pose, in the model's own units: the
    /// model's stand height.
    pub fn stand_height(&self) -> f32 {
        self.head_centre.y + self.head_radius
    }

    /// The joint named `name`.
    pub fn joint(&self, name: &str) -> Option<usize> {
        self.joints.iter().position(|j| j.name == name)
    }

    /// The node of the joint `joint`, when it is one of the rig.
    pub fn node(&self, joint: Option<usize>) -> Option<usize> {
        self.joints
            .get(joint?)
            .filter(|j| j.node < self.rig.parents.len())
            .map(|j| j.node)
    }

    /// What is wrong with the skeleton, if anything, as a sentence: a joint beyond the rig, a
    /// role beyond the joints, a leg that is not a chain, a head with no stand height.
    pub fn check(&self) -> Result<(), String> {
        let nodes = self.rig.parents.len();
        for (i, joint) in self.joints.iter().enumerate() {
            if joint.node >= nodes {
                return Err(format!(
                    "joint {i} (`{}`) is node {}, and the rig has {nodes} nodes",
                    joint.name, joint.node
                ));
            }
            if !joint.inverse_bind.is_finite() {
                return Err(format!(
                    "joint {i} (`{}`) has an inverse bind matrix that is not finite",
                    joint.name
                ));
            }
        }
        let count = self.joints.len();
        let role = |name: &str, at: Option<usize>| match at {
            Some(i) if i >= count => Err(format!(
                "the {name} is joint {i}, and the skin has {count} joints"
            )),
            _ => Ok(()),
        };
        role("hips", self.roles.hips)?;
        role("chest", self.roles.chest)?;
        role("head", self.roles.head)?;
        role("eye", self.roles.eye)?;
        for leg in &self.roles.legs {
            role("leg's hip", Some(leg.hip))?;
            role("leg's knee", Some(leg.knee))?;
            role("leg's foot", Some(leg.foot))?;
            let parent = |of: usize| {
                self.node(Some(of))
                    .and_then(|n| self.rig.parents.get(n).copied().flatten())
            };
            if parent(leg.knee) != self.node(Some(leg.hip)) {
                return Err("a leg's knee is not under its hip".to_string());
            }
            if parent(leg.foot) != self.node(Some(leg.knee)) {
                return Err("a leg's foot is not under its knee".to_string());
            }
        }
        if !(self.stand_height().is_finite() && self.stand_height() > 1e-3) {
            return Err(format!(
                "the head's centre and radius give a stand height of {}, which is not a \
                 positive number of metres",
                self.stand_height()
            ));
        }
        Ok(())
    }

    /// The model-space matrix of every joint for the `pose`: its own transform after its
    /// parent chain's, through the whole rig, so that a joint under a node that is no joint
    /// follows that node too.
    pub fn globals(&self, pose: &Pose) -> Vec<Mat4> {
        let space = self.rig.space(&pose.locals);
        self.joints.iter().map(|j| matrix(&space, j.node)).collect()
    }

    /// The palette: each joint's matrix in `globals` (one per joint, as [`Skeleton::globals`]
    /// gives them) times its inverse bind matrix: where a vertex bound to the joint goes. The
    /// identity for the rest pose.
    pub fn palette(&self, globals: &[Mat4]) -> Vec<Mat4> {
        self.palette_with(globals, Mat4::IDENTITY)
    }

    /// The palette under a `fit` ([`StancePose::fit`]): the fit times each joint's palette
    /// matrix, which scales and moves the whole model about its origin (the fit's scale is
    /// uniform, so it does not change a rotation).
    pub fn palette_with(&self, globals: &[Mat4], fit: Mat4) -> Vec<Mat4> {
        let mut rows: Vec<Mat4> = self
            .joints
            .iter()
            .enumerate()
            .map(|(i, j)| fit * matrix(globals, i) * j.inverse_bind)
            .collect();
        // Affine to the bit, as the renderer wants a palette: an inverse bind matrix is an
        // inverse, and f32 leaves 1.0000001 in its last place for some rests.
        crate::renderer::door::palette_in_place(&mut rows);
        rows
    }

    /// The palette as [`Skeleton::palette_with`] gives it, with the joints flagged in `hidden`
    /// drawn as nothing: the row of each shrinks what is bound to it into a point at the
    /// joint's own posed place ([`HIDDEN_SCALE`]), so the skin over it closes on itself instead
    /// of leaving an open shell: the viewer's own body in the first person is drawn this way.
    pub fn palette_hiding(&self, globals: &[Mat4], fit: Mat4, hidden: &[bool]) -> Vec<Mat4> {
        let mut rows: Vec<Mat4> = self
            .joints
            .iter()
            .enumerate()
            .map(|(i, j)| {
                let row = fit * matrix(globals, i) * j.inverse_bind;
                if hidden.get(i) == Some(&true) {
                    let at = row.w_axis.truncate();
                    Mat4::from_translation(at)
                        * Mat4::from_scale(Vec3::splat(HIDDEN_SCALE))
                        * Mat4::from_translation(-at)
                        * row
                } else {
                    row
                }
            })
            .collect();
        // Affine to the bit, as [`Self::palette_with`] writes it.
        crate::renderer::door::palette_in_place(&mut rows);
        rows
    }

    /// The palette that draws the body as nothing: every joint's row is the same, and shrinks
    /// the model into a point at `at` ([`LEFT_OUT_SCALE`]), so every vertex lands there,
    /// whatever joint it is bound to. `at` is in the axes of the instance that draws the body
    /// (its matrix times `at` is the point in the world). For a body a picture leaves out whole,
    /// as the viewer's own in the magnified picture of a sight ([`crate::scope`]).
    pub fn palette_left_out(&self, at: Vec3) -> Vec<Mat4> {
        let point = Mat4::from_translation(at) * Mat4::from_scale(Vec3::splat(LEFT_OUT_SCALE));
        vec![point; self.joints.len()]
    }

    /// The joints of the subtree `root` is the top of, `root` the first: every joint whose
    /// parent chain in the rig passes through `root`'s node.
    pub fn under(&self, root: usize) -> Vec<usize> {
        let Some(top) = self.joints.get(root).map(|j| j.node) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (i, j) in self.joints.iter().enumerate() {
            // Up the chain from the joint, through nodes that are no joint too, a step per
            // node of the rig at most.
            let mut at = Some(j.node);
            for _ in 0..=self.rig.parents.len() {
                if at == Some(top) {
                    out.push(i);
                    break;
                }
                at = at.and_then(|node| self.rig.parents.get(node).copied().flatten());
            }
        }
        out
    }

    /// The joints from `below` up the parent chain to the one under `above` (that joint
    /// itself not included), `below` the first; empty when `above` is not above it.
    pub fn chain_under(&self, above: usize, below: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let top = self.joints.get(above).map(|j| j.node);
        let mut at = self
            .joints
            .get(below)
            .map(|j| j.node)
            .and_then(|node| self.rig.parents.get(node).copied().flatten());
        for _ in 0..=self.rig.parents.len() {
            let Some(node) = at else {
                break;
            };
            if Some(node) == top {
                return out;
            }
            if let Some(i) = self.joints.iter().position(|j| j.node == node) {
                out.push(i);
            }
            at = self.rig.parents.get(node).copied().flatten();
        }
        Vec::new()
    }

    /// Where the joint `joint` is in model space: the fit times its matrix in `globals`.
    pub fn joint_position(&self, globals: &[Mat4], fit: Mat4, joint: usize) -> Option<Vec3> {
        (joint < self.joints.len())
            .then(|| fit.transform_point3(matrix(globals, joint).transform_point3(Vec3::ZERO)))
    }

    /// A point of a skinned mesh under the palette: the weighted sum of the point under each
    /// joint it is bound to, the weights normalised. An influence that names no joint is
    /// dropped; none left, or weights that sum to nothing, and the point is where it was.
    pub fn skin_point(
        &self,
        globals: &[Mat4],
        fit: Mat4,
        influences: &[(usize, f32)],
        point: Vec3,
    ) -> Vec3 {
        let mut sum = Vec3::ZERO;
        let mut total = 0.0;
        for &(joint, weight) in influences {
            if let Some(j) = self.joints.get(joint)
                && weight.is_finite()
                && weight >= 0.0
                && let Some(g) = globals.get(joint)
            {
                let w = weight * (fit * *g * j.inverse_bind).transform_point3(point);
                if w.is_finite() {
                    sum += w;
                    total += weight;
                }
            }
        }
        if total > 0.0 && sum.is_finite() {
            sum / total
        } else {
            point
        }
    }
}

impl Pose {
    /// The rest pose of the rig.
    pub fn rest(rig: &Rig) -> Pose {
        Pose {
            locals: rig.rest.clone(),
        }
    }

    /// The pose of `clip` at `t_s`: what [`keyframes::sample`] gives, not looped.
    pub fn from_clip(rig: &Rig, clip: &Clip, t_s: f64) -> Pose {
        Pose {
            locals: keyframes::sample(rig, clip, t_s, false),
        }
    }

    /// The pose of `clip` at `t_s`, played again and again.
    pub fn looped(rig: &Rig, clip: &Clip, t_s: f64) -> Pose {
        Pose {
            locals: keyframes::sample(rig, clip, t_s, true),
        }
    }

    /// The model-space matrix of every node of `rig` under this pose.
    pub fn globals(&self, rig: &Rig) -> Vec<Mat4> {
        rig.space(&self.locals)
    }

    /// This pose, `t` of the way to `other` (0 this one, 1 the other; clamped; a `t` that is
    /// not finite is 0): translations and scales on the line, rotations along the short arc at
    /// unit length. A node one pose lacks is the other's; one whose transform is not finite
    /// is the other's too.
    pub fn blend(&self, other: &Pose, t: f32) -> Pose {
        let t = if t.is_finite() {
            t.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let n = self.locals.len().max(other.locals.len());
        let mut locals = Vec::with_capacity(n);
        for i in 0..n {
            locals.push(match (self.locals.get(i), other.locals.get(i)) {
                (Some(a), Some(b)) => blend_trs(a, b, t),
                (Some(a), None) | (None, Some(a)) if a.is_finite() => *a,
                _ => Trs::IDENTITY,
            });
        }
        Pose { locals }
    }
}

/// Two transforms blended: see [`Pose::blend`].
pub(crate) fn blend_trs(a: &Trs, b: &Trs, t: f32) -> Trs {
    match (a.is_finite(), b.is_finite()) {
        (false, true) => *b,
        (true, false) => *a,
        (false, false) => Trs::IDENTITY,
        (true, true) => {
            let line = |x: [f32; 3], y: [f32; 3]| {
                std::array::from_fn(|k| at3(x, k) + (at3(y, k) - at3(x, k)) * t)
            };
            Trs {
                translation: line(a.translation, b.translation),
                rotation: slerp(a.rotation, b.rotation, t),
                scale: line(a.scale, b.scale),
            }
        }
    }
}

/// The `k`-th number of three, 0 beyond them.
fn at3(v: [f32; 3], k: usize) -> f32 {
    v.get(k).copied().unwrap_or(0.0)
}

/// The `k`-th number of four, 0 beyond them.
fn at4(v: [f32; 4], k: usize) -> f32 {
    v.get(k).copied().unwrap_or(0.0)
}

/// The short arc between two quaternions `(x, y, z, w)`, as glTF interpolates it and
/// `keyframes` does: the dot product decides the arc, nearly parallel keys take the line, and
/// the result is at unit length.
fn slerp(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let a = normalised(a);
    let mut b = normalised(b);
    let mut d: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    if d < 0.0 {
        d = -d;
        b = b.map(|c| -c);
    }
    let d = d.clamp(0.0, 1.0);
    if d > 1.0 - 1e-6 {
        return normalised(std::array::from_fn(|k| {
            at4(a, k) + (at4(b, k) - at4(a, k)) * t
        }));
    }
    let angle = d.pacos();
    let (sin, sa, sb) = (angle.psin(), (angle * (1.0 - t)).psin(), (angle * t).psin());
    normalised(std::array::from_fn(|k| {
        (sa * at4(a, k) + sb * at4(b, k)) / sin
    }))
}

/// `q` at unit length; the identity when it has no length.
pub(crate) fn normalised(q: [f32; 4]) -> [f32; 4] {
    let len = q.iter().map(|c| c * c).sum::<f32>().sqrt();
    if len.is_finite() && len > 1e-6 {
        q.map(|c| c / len)
    } else {
        [0.0, 0.0, 0.0, 1.0]
    }
}

impl StanceClips {
    /// The upright share a stance clip is authored for: [`POSE_STAND`] at 1, [`POSE_CROUCH`]
    /// at 0.55, [`POSE_PRONE`] at 0.2 and [`POSE_PRONE_FLAT`] at 0.1; `None` for any other
    /// name.
    pub fn upright_of(name: &str) -> Option<f32> {
        match name {
            POSE_STAND => Some(POSE_STAND_UPRIGHT),
            POSE_CROUCH => Some(POSE_CROUCH_UPRIGHT),
            POSE_PRONE => Some(POSE_PRONE_UPRIGHT),
            POSE_PRONE_FLAT => Some(POSE_PRONE_FLAT_UPRIGHT),
            _ => None,
        }
    }

    /// The stance clips among `clips` ([`StanceClips::upright_of`]) and the `more` named with
    /// their upright share, each at its first key. Without `pose_stand` the rest pose stands
    /// in for it. Without the three named clips (and with nothing in `more`) the file has no
    /// stance clips at all and [`StanceClips::is_empty`] says so: the model draws as it always
    /// did. The clips the file lacks are in [`StanceClips::missing`]; the optional
    /// `pose_prone_flat` is not missed. A share in `more` that is not finite, or outside 0.1
    /// to 1, or a name the file lacks adds nothing; of two at one share the first in the file
    /// stays.
    pub fn from_clips(rig: &Rig, clips: &[Clip], more: &[(String, f32)]) -> StanceClips {
        let named = |name: &str| {
            clips
                .iter()
                .position(|c| c.name == name)
                .and_then(|at| clips.get(at))
        };
        let mut keys = Vec::new();
        let mut missing = Vec::new();
        for (name, upright, required) in [
            (POSE_STAND, POSE_STAND_UPRIGHT, true),
            (POSE_CROUCH, POSE_CROUCH_UPRIGHT, true),
            (POSE_PRONE, POSE_PRONE_UPRIGHT, true),
            (POSE_PRONE_FLAT, POSE_PRONE_FLAT_UPRIGHT, false),
        ] {
            match named(name) {
                Some(clip) => keys.push(KeyPose {
                    upright,
                    pose: Pose::from_clip(rig, clip, 0.0),
                }),
                None if required => missing.push(name),
                None => (),
            }
        }
        if named(POSE_STAND).is_none() {
            keys.push(KeyPose {
                upright: POSE_STAND_UPRIGHT,
                pose: Pose::rest(rig),
            });
        }
        if missing.len() == 3 && keys.len() == 1 && more.is_empty() {
            return StanceClips {
                keys: Vec::new(),
                missing,
            };
        }
        for (name, upright) in more {
            if upright.is_finite()
                && (UPRIGHT_MIN..=UPRIGHT_MAX).contains(upright)
                && let Some(clip) = named(name)
            {
                keys.push(KeyPose {
                    upright: *upright,
                    pose: Pose::from_clip(rig, clip, 0.0),
                });
            }
        }
        keys.sort_by(|a, b| a.upright.total_cmp(&b.upright));
        keys.dedup_by(|a, b| a.upright == b.upright);
        StanceClips { keys, missing }
    }

    /// Whether the file has no stance clip at all.
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// The key poses, by upright share.
    pub fn keys(&self) -> &[KeyPose] {
        &self.keys
    }

    /// The stance clips the file lacks.
    pub fn missing(&self) -> &[&'static str] {
        &self.missing
    }

    /// The key poses that the upright share `upright` lies between: the first's and the
    /// second's index in [`StanceClips::keys`], and how far from the first to the second (0 to
    /// 1). On a key, and beyond either end, both are that key; `None` when there is none.
    pub fn bracket(&self, upright: f32) -> Option<(usize, usize, f32)> {
        let first = self.keys.first()?;
        if !upright.is_finite() || upright <= first.upright {
            return Some((0, 0, 0.0));
        }
        let n = self.keys.len() - 1;
        if upright >= self.keys.last()?.upright {
            return Some((n, n, 1.0));
        }
        let i = self.keys.partition_point(|k| k.upright <= upright);
        let (Some(a), Some(b)) = (self.keys.get(i.wrapping_sub(1)), self.keys.get(i)) else {
            return Some((n, n, 1.0));
        };
        let t = if b.upright > a.upright {
            (upright - a.upright) / (b.upright - a.upright)
        } else {
            1.0
        };
        Some((i - 1, i, t))
    }

    /// The pose for the upright share `upright`: the key poses left and right of it blended,
    /// the end one beyond them, the rest pose when there is none.
    pub fn pose_at(&self, rig: &Rig, upright: f32) -> Pose {
        let Some((a, b, t)) = self.bracket(upright) else {
            return Pose::rest(rig);
        };
        match (self.keys.get(a), self.keys.get(b)) {
            (Some(from), Some(to)) if a != b => from.pose.blend(&to.pose, t),
            (Some(one), _) | (_, Some(one)) => one.pose.clone(),
            (None, None) => Pose::rest(rig),
        }
    }
}

/// The solution of a two-bone chain ([`two_bone`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TwoBone {
    /// The upper joint's rotation, and the lower joint's, in the space the positions are in.
    pub upper: Quat,
    pub lower: Quat,
    /// Where the knee ends.
    pub knee: Vec3,
    /// Where the end of the chain lands: the target, or as far as the bones reach towards it.
    pub reached: Vec3,
}

/// Bends a two-bone chain so that its end lands on `target`: the chain `root`–`knee`–`end`
/// with the current rotations `upper` and `lower` of its two joints, bent towards `pole` (a
/// direction: the knee goes to that side of the line from the root to the target). The law of
/// cosines gives the knee; the upper bone is turned in the plane of the leg and the pole to
/// point at the knee's place, the lower bone is turned with it and then onto the target, and
/// nothing is twisted: each rotation turns its joint's rest bone onto the solved one, and the
/// knee is not rolled about its shin (with the leg's own turn taken out, it turned about an
/// axis perpendicular to the shin). So a shin drawn from the knee by the knee's rotation, as
/// the skin draws it, ends on the ankle however far the knee was bent before (a crouch bends
/// it far). Until 2026-12-17 the lower joint took the upper's rotation, which is
/// right only for a chain that is straight in its pose: a bent leg drew its shin along its
/// thigh. A target out of reach straightens the leg towards it; `None` for a bone or a target
/// that has no length, or a pole along the leg.
pub fn two_bone(
    root: Vec3,
    knee: Vec3,
    end: Vec3,
    target: Vec3,
    pole: Vec3,
    upper: Quat,
    lower: Quat,
) -> Option<TwoBone> {
    let upper_vec = knee - root;
    let lower_vec = end - knee;
    let (l1, l2) = (upper_vec.length(), lower_vec.length());
    if !(l1.is_finite() && l2.is_finite() && l1 > 1e-6 && l2 > 1e-6) {
        return None;
    }
    let want = target - root;
    let d = want.length();
    if !(d.is_finite() && d > 1e-6) {
        return None;
    }
    let dir = want / d;
    // The pole's part perpendicular to the leg's line: the side the knee bends to.
    let bend = pole - dir * pole.dot(dir);
    let bend_len = bend.length();
    if !(bend_len.is_finite() && bend_len > 1e-5) {
        return None;
    }
    let bend = bend / bend_len;
    // As far as the bones reach, and no further than they fold.
    let d = d.clamp((l1 - l2).abs(), l1 + l2);
    let cos_a = ((l1 * l1 + d * d - l2 * l2) / (2.0 * l1 * d)).clamp(-1.0, 1.0);
    let sin_a = (1.0 - cos_a * cos_a).max(0.0).sqrt();
    let knee_dir = dir * cos_a + bend * sin_a;
    let knee_pos = root + knee_dir * l1;
    let reached = root + dir * d;
    // The upper bone is turned to point at the knee's place; the lower, turned with it, to
    // the target from there. Each keeps its own joint's turn: the knee is not given the
    // hip's.
    let q1 = turn_to(upper_vec / l1, knee_dir, bend)?;
    let upper_new = q1 * upper;
    let low0 = (q1 * lower_vec).normalize_or_zero();
    let low1 = (reached - knee_pos).normalize_or_zero();
    let q2 = turn_to(low0, low1, bend)?;
    Some(TwoBone {
        upper: upper_new,
        lower: q2 * q1 * lower,
        knee: knee_pos,
        reached,
    })
}

/// The smallest rotation that turns `from` onto `to` (both of unit length), or half a turn
/// about `axis` when they are opposite; `None` when they are opposite and the axis is along
/// them, or either has no length.
fn turn_to(from: Vec3, to: Vec3, axis: Vec3) -> Option<Quat> {
    let dot = from.dot(to);
    if dot > 1.0 - 1e-6 {
        return Some(Quat::IDENTITY);
    }
    if dot < -1.0 + 1e-6 {
        let axis = axis.cross(from);
        let len = axis.length();
        return (len.is_finite() && len > 1e-5)
            .then(|| Quat::from_axis_angle(axis / len, core::f32::consts::PI));
    }
    if !dot.is_finite() {
        return None;
    }
    let c = from.cross(to);
    Some(Quat::from_xyzw(c.x, c.y, c.z, 1.0 + dot).normalize())
}

impl Skeleton {
    /// The stance pose for `motion`, as the host hands the posture over. In order: the key
    /// poses are blended for the upright share, and the feet are planted on the line between
    /// the two keys' ankles; the body rolls about the forward axis through the ground under
    /// the pelvis by the lean, moving the shoulders [`LEAN_SHIFT_M`] sideways (no more than
    /// [`LEAN_SHARE_OF_HEIGHT`] of their height), and the head stays level; the head turns for
    /// the look, within its limits; the body is shifted along the facing so that, as it lies
    /// down, its eyes go to where the simulation's are, and up or down so that the top of the
    /// head is `upright` times the standing height over the feet, as far up as the legs reach
    /// from their planted feet, as far down as they fold (less and less as the body lies, so
    /// that it never sinks); and the legs are solved back to the feet the clip planted, their
    /// ankles and their soles where they were, a knee that would go through the ground bending
    /// the other way. Without stance clips the rest pose is drawn as it always was, under the
    /// identity.
    pub fn stance(&self, clips: &StanceClips, motion: &Motion) -> StancePose {
        let m = motion.sane();
        if clips.is_empty() {
            return StancePose {
                pose: Pose::rest(&self.rig),
                fit: Mat4::IDENTITY,
                report: StanceReport::default(),
            };
        }
        let mut report = StanceReport::default();
        let (height, scale) = self.scale_for(m.height_m);
        let mut pose = clips.pose_at(&self.rig, m.upright);
        let mut globals = self.rig.space(&pose.locals);
        let joints = self.joints();
        let (hips, head, eye) = (joints.hips, joints.head, joints.eye);
        // The legs' nodes, and their lengths as the clip bent them.
        let legs: Vec<[usize; 3]> = self
            .roles
            .legs
            .iter()
            .filter_map(|leg| {
                Some([
                    self.node(Some(leg.hip))?,
                    self.node(Some(leg.knee))?,
                    self.node(Some(leg.foot))?,
                ])
            })
            .collect();
        let lengths: Vec<(f32, f32)> = legs
            .iter()
            .map(|[hip, knee, foot]| {
                (
                    (origin(&globals, *knee) - origin(&globals, *hip)).length(),
                    (origin(&globals, *foot) - origin(&globals, *knee)).length(),
                )
            })
            .collect();
        // Where the clip planted the feet and set the hips: they stay there through everything
        // that follows. Between two key poses the legs, blended joint by joint, can swing
        // through the ground: the feet are then planted on the line between the two keys'
        // ankles, which both lie on it, and the legs are solved to them.
        let keys = clips.keys();
        let between = clips
            .bracket(m.upright)
            .and_then(|(a, b, t)| (a != b).then_some((a, b, t)));
        let (planted, legs_blended) = match between
            .and_then(|(a, b, t)| keys.get(a).zip(keys.get(b)).map(|(from, to)| (from, to, t)))
        {
            Some((from, to, t)) => {
                let (space_a, space_b) = (
                    self.rig.space(&from.pose.locals),
                    self.rig.space(&to.pose.locals),
                );
                let planted = legs
                    .iter()
                    .map(|[_, _, foot]| origin(&space_a, *foot).lerp(origin(&space_b, *foot), t))
                    .collect();
                (planted, true)
            }
            None => {
                let here: Vec<Vec3> = legs
                    .iter()
                    .map(|[_, _, foot]| origin(&globals, *foot))
                    .collect();
                (here, false)
            }
        };
        let hips_before: Vec<Vec3> = legs
            .iter()
            .map(|[hip, _, _]| origin(&globals, *hip))
            .collect();
        // How far the body lies, read off the pelvis of the blended pose: 0 upright, 1 flat
        // on the ground. It fades the rules for a lying body in and out with the pose, so that
        // nothing jumps where the simulation's `reach` begins.
        let lying = lying(&globals, hips);

        self.lean(&mut pose, &mut globals, joints, m.lean, scale, &mut report);
        self.look(&mut pose, &mut globals, head, &m, &mut report);

        // Up or down to the stance's height. The top of the head is carried by the head's
        // joint, or by the hips when the file names no head.
        let anchor = head.or(hips);
        let centre_local = anchor.map(|a| {
            matrix(&self.rig.rest_space(), a)
                .inverse()
                .transform_point3(self.head_centre)
        });
        let top_now = match (anchor, centre_local) {
            (Some(a), Some(c)) => matrix(&globals, a).transform_point3(c).y + self.head_radius,
            _ => f32::NAN,
        };
        let target_top = m.upright * height / scale;
        let wanted = if top_now.is_finite() && target_top.is_finite() {
            target_top - top_now
        } else {
            0.0
        };
        // As far up as the legs reach from their planted feet, as far down as they fold.
        let (mut dy_max, mut dy_min) = (f32::INFINITY, f32::NEG_INFINITY);
        for (([hip, _, _], &(thigh, shin)), &planted) in legs.iter().zip(&lengths).zip(&planted) {
            let v = planted - origin(&globals, *hip);
            let side2 = v.x * v.x + v.z * v.z;
            let reach = thigh + shin;
            if reach.is_finite() && reach * reach >= side2 {
                dy_max = dy_max.min(v.y + (reach * reach - side2).sqrt());
            }
            let fold = (thigh - shin).abs();
            if fold.is_finite() && fold * fold >= side2 {
                dy_min = dy_min.max(v.y + (fold * fold - side2).sqrt());
            }
        }
        // A lying body never sinks: how far it may come down beyond what its legs allow
        // closes as the pelvis lies down. The upper bound is what the legs reach, downwards
        // too when they are over-extended (a lean raised one hip): the body comes down until
        // both feet are planted.
        let dy_max = if dy_max.is_finite() {
            dy_max
        } else {
            f32::INFINITY
        };
        // As far as it is tall when upright (so: as far as its legs fold), not at all lying.
        let sink = (1.0 - lying) * height / scale;
        let dy_min = if dy_min.is_finite() {
            dy_min.min(0.0).max(-sink)
        } else {
            -sink
        };
        let dy = if wanted.is_finite() {
            wanted.clamp(dy_min, dy_max.max(dy_min))
        } else {
            0.0
        };

        // The legs, back to the feet the clip planted: after a shift, or after a lean moved
        // the hips. Untouched otherwise, to the bit.
        let hips_moved = legs.iter().zip(&hips_before).any(|([hip, _, _], before)| {
            (origin(&globals, *hip) - *before).length_squared() > 1e-12
        });
        if dy.abs() > 1e-6 || hips_moved || legs_blended {
            report.foot_miss_m = Vec::with_capacity(legs.len());
            let pole = hips.map_or(Vec3::NEG_Z, |h| {
                matrix(&globals, h).transform_vector3(Vec3::NEG_Z)
            });
            for (leg, &planted) in legs.iter().zip(&planted) {
                let miss = self.plant_leg(*leg, dy, pole, planted, &mut pose.locals, &globals);
                report.foot_miss_m.push(miss * scale);
            }
            globals = self.rig.space(&pose.locals);
        } else {
            report.foot_miss_m = vec![0.0; legs.len()];
        }

        // Along the facing: as the body lies down, its eyes go to where the simulation's are.
        let dz = reach_shift(&globals, eye, lying, m.reach_m, scale);
        let fit = Mat4::from_scale(Vec3::splat(scale))
            * Mat4::from_translation(Vec3::new(0.0, dy, if dz.is_finite() { dz } else { 0.0 }));
        let (head_miss_m, eye_miss_m) = self.misses(&globals, fit, scale, height, joints, &m);
        report.head_miss_m = head_miss_m;
        report.eye_miss_m = eye_miss_m;
        StancePose { pose, fit, report }
    }

    /// The model's scale for a character `height_m` tall (0 or not finite: the model's own
    /// height): the height the character is drawn at, and the uniform scale that makes the
    /// model's stand height it (1 when the model has no stand height to speak of).
    pub(crate) fn scale_for(&self, height_m: f32) -> (f32, f32) {
        let stand = self.stand_height();
        let height = if height_m > 0.0 { height_m } else { stand };
        let scale = if stand.is_finite() && stand > 1e-3 && height.is_finite() && height > 0.0 {
            height / stand
        } else {
            1.0
        };
        (height, scale)
    }

    /// The nodes of the joints a posture acts on, each `None` when the file names no such
    /// joint or the joint is beyond the rig.
    pub(crate) fn joints(&self) -> Joints {
        Joints {
            hips: self.node(self.roles.hips),
            chest: self.node(self.roles.chest),
            head: self.node(self.roles.head),
            eye: self.node(self.roles.eye),
        }
    }

    /// A pose that came from a clip, drawn as the simulation has the body: everything the
    /// stance pose does to a blended key pose ([`Skeleton::stance`]) except what a clip does
    /// itself. The pose takes the lean (the body rolls about the ground under the pelvis, the
    /// head stays level) and the look, within [`Limits`]; as the body lies, its eyes go to
    /// the simulation's `reach` ahead; and the fit scales the model to the character's
    /// `height_m`. Nothing is shifted up or down and no foot is planted: the clip's own feet
    /// and height stand, as a locomotion clip's must (a walking leg cannot be pinned). How
    /// far the clip's head and eyes then are from where the simulation has them is in the
    /// report ([`StanceReport::head_miss_m`], [`StanceReport::eye_miss_m`]); nothing is
    /// planted, so `foot_miss_m` is empty.
    pub fn in_posture(&self, pose: &Pose, motion: &Motion) -> StancePose {
        let m = motion.sane();
        let (height, scale) = self.scale_for(m.height_m);
        let mut pose = pose.clone();
        let mut globals = self.rig.space(&pose.locals);
        let joints = self.joints();
        let lying = lying(&globals, joints.hips);
        let mut report = StanceReport::default();
        self.lean(&mut pose, &mut globals, joints, m.lean, scale, &mut report);
        self.look(&mut pose, &mut globals, joints.head, &m, &mut report);
        let dz = reach_shift(&globals, joints.eye, lying, m.reach_m, scale);
        let fit = Mat4::from_scale(Vec3::splat(scale))
            * Mat4::from_translation(Vec3::new(0.0, 0.0, if dz.is_finite() { dz } else { 0.0 }));
        let (head_miss_m, eye_miss_m) = self.misses(&globals, fit, scale, height, joints, &m);
        report.head_miss_m = head_miss_m;
        report.eye_miss_m = eye_miss_m;
        StancePose { pose, fit, report }
    }

    /// The lean of a posture on `pose`: the body rolls about the forward axis through the
    /// ground under the pelvis (the pelvis shifts and the legs angle, as a person leaning
    /// does) by the angle that moves the shoulder line `lean` times [`LEAN_SHIFT_M`]
    /// sideways, no more than [`LEAN_SHARE_OF_HEIGHT`] of its height, and the head rolls back
    /// to level. Nothing moves without a pelvis and a shoulder line, or for a lean of 0; the
    /// report says when the roll was stopped by [`Limits::lean_deg`]. `globals` is kept in
    /// step with `pose`.
    fn lean(
        &self,
        pose: &mut Pose,
        globals: &mut Vec<Mat4>,
        joints: Joints,
        lean: f32,
        scale: f32,
        report: &mut StanceReport,
    ) {
        let (hips, chest, head) = (joints.hips, joints.chest, joints.head);
        if lean != 0.0
            && let (Some(hips), Some(chest)) = (hips, chest)
        {
            let at = origin(globals, hips);
            let pivot = Vec3::new(at.x, 0.0, at.z);
            let arm = origin(globals, chest).y.max(0.0);
            let most = LEAN_SHARE_OF_HEIGHT * arm;
            let shift = (lean * LEAN_SHIFT_M / scale).clamp(-most, most);
            if arm.is_finite() && arm > 1e-3 && shift.is_finite() && pivot.is_finite() {
                let (angle, limited) =
                    clamp_rad((shift / arm).clamp(-1.0, 1.0).pasin(), self.limits.lean_deg);
                report.lean_limited = limited;
                // A roll about +Z by -angle turns +Y towards +X, the model's right, for a
                // lean to the right.
                let roll = Quat::from_rotation_z(-angle);
                if rotate_node(&self.rig, &mut pose.locals, globals, hips, pivot, roll) {
                    *globals = self.rig.space(&pose.locals);
                    if let Some(head) = head {
                        let at = origin(globals, head);
                        rotate_node(
                            &self.rig,
                            &mut pose.locals,
                            globals,
                            head,
                            at,
                            roll.inverse(),
                        );
                        *globals = self.rig.space(&pose.locals);
                    }
                }
            }
        }
    }

    /// The look of a posture on `pose`: the head turns about the model's up for the yaw and
    /// about its right for the pitch, within [`Limits`]; the report says when it was stopped
    /// there. `globals` is kept in step with `pose`.
    pub(crate) fn look(
        &self,
        pose: &mut Pose,
        globals: &mut Vec<Mat4>,
        head: Option<usize>,
        m: &Motion,
        report: &mut StanceReport,
    ) {
        if (m.head_yaw_deg != 0.0 || m.head_pitch_deg != 0.0)
            && let Some(head) = head
        {
            let (yaw, yaw_limited) =
                clamp_rad(m.head_yaw_deg.to_radians(), self.limits.head_yaw_deg);
            let (pitch, pitch_limited) =
                clamp_rad(m.head_pitch_deg.to_radians(), self.limits.head_pitch_deg);
            report.head_limited = yaw_limited || pitch_limited;
            let turn = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(pitch);
            let at = origin(globals, head);
            if rotate_node(&self.rig, &mut pose.locals, globals, head, at, turn) {
                *globals = self.rig.space(&pose.locals);
            }
        }
    }

    /// How far the posed body is from what the simulation says, for the report: the top of
    /// the head (a sphere: its centre carried by the head's joint, or the hips without a
    /// head, plus its radius) from `upright` times `height` over the feet, and the eye joint
    /// from the simulation's eye ([`Motion::eye`]). 0 where there is no such joint.
    pub(crate) fn misses(
        &self,
        globals: &[Mat4],
        fit: Mat4,
        scale: f32,
        height: f32,
        joints: Joints,
        m: &Motion,
    ) -> (f32, f32) {
        let anchor = joints.head.or(joints.hips);
        let centre_local = anchor.map(|a| {
            matrix(&self.rig.rest_space(), a)
                .inverse()
                .transform_point3(self.head_centre)
        });
        let head_miss_m = match (anchor, centre_local) {
            (Some(a), Some(c)) => {
                let top = fit
                    .transform_point3(matrix(globals, a).transform_point3(c))
                    .y
                    + self.head_radius * scale;
                (top - m.upright * height).abs()
            }
            _ => 0.0,
        };
        let eye_miss_m = joints.eye.map_or(0.0, |eye| {
            (fit.transform_point3(origin(globals, eye)) - m.eye()).length()
        });
        (head_miss_m, eye_miss_m)
    }

    /// Solves one leg (`[hip, knee, ankle]`, its nodes) under a vertical shift of `dy`
    /// (model units), bending its knee towards `pole`, back to the ankle position `planted`
    /// its clip had before anything moved; writes the solution into `locals`: how far the
    /// ankle then is from that place, in the model's units (the caller scales it). A leg that
    /// cannot be solved stays where the shift put it. A seat folds its legs with it too
    /// ([`Skeleton::sits`]).
    pub(crate) fn plant_leg(
        &self,
        leg: [usize; 3],
        dy: f32,
        pole: Vec3,
        planted: Vec3,
        locals: &mut [Trs],
        globals: &[Mat4],
    ) -> f32 {
        self.plant_leg_by(leg, Vec3::new(0.0, dy, 0.0), pole, planted, locals, globals)
    }

    /// [`Skeleton::plant_leg`] under any shift `up` of the body (model units), not only a
    /// vertical one: a seat fitted to its cushion moves the hips forward or aside as well
    /// ([`Skeleton::sits`]).
    pub(crate) fn plant_leg_by(
        &self,
        leg: [usize; 3],
        up: Vec3,
        pole: Vec3,
        planted: Vec3,
        locals: &mut [Trs],
        globals: &[Mat4],
    ) -> f32 {
        let [h, k, f] = leg;
        let (hip, knee, ankle) = (origin(globals, h), origin(globals, k), origin(globals, f));
        // The hip's and the knee's own rotations: the knee keeps its turn through the solve.
        let (upper, lower) = (
            rotation_of(matrix(globals, h)),
            rotation_of(matrix(globals, k)),
        );
        let Some(mut solved) =
            two_bone(hip + up, knee + up, ankle + up, planted, pole, upper, lower)
        else {
            return (ankle + up - planted).length();
        };
        // A knee bent through the ground (a body between lying and crouching folds its legs)
        // bends to the other side of the leg instead, where it is higher.
        if solved.knee.y < 0.0
            && let Some(again) = two_bone(
                hip + up,
                knee + up,
                ankle + up,
                planted,
                -pole,
                upper,
                lower,
            )
            && again.knee.y > solved.knee.y
        {
            solved = again;
        }
        let foot_rot = rotation_of(matrix(globals, f));
        let above = self
            .rig
            .parents
            .get(h)
            .copied()
            .flatten()
            .and_then(|p| globals.get(p).copied())
            .unwrap_or(Mat4::IDENTITY);
        // The fit carries the shift, so the joints are written without it: the hip's global
        // back where it was, the knee and the ankle as far from it as the solution put them.
        let upper_at = Mat4::from_rotation_translation(solved.upper, hip);
        let lower_at = Mat4::from_rotation_translation(solved.lower, solved.knee - up);
        let foot_at = Mat4::from_rotation_translation(foot_rot, solved.reached - up);
        for (node, m) in [
            (h, above.inverse() * upper_at),
            (k, upper_at.inverse() * lower_at),
            (f, lower_at.inverse() * foot_at),
        ] {
            if let Some(slot) = locals.get_mut(node) {
                *slot = matrix_to_trs(m);
            }
        }
        (solved.reached - planted).length()
    }

    /// What is wrong with a character's stance clips, for the host to say once at load: the
    /// clips the file lacks, and each given posture at whose upright share the head ends more
    /// than [`POSE_MISS_WARN_M`] from where the simulation says it is. One sentence each;
    /// empty when all is well. `motions` are the postures to try, as the host builds them
    /// from the simulation's own ladder for the character's measures.
    pub fn stance_report(&self, clips: &StanceClips, motions: &[Motion]) -> Vec<String> {
        let mut out = Vec::new();
        for name in clips.missing() {
            let what = match *name {
                POSE_STAND => "the rest pose is drawn standing",
                POSE_PRONE => "prone is drawn as the lowest clip there is",
                _ => "the neighbouring stances are blended through it",
            };
            out.push(format!("the file has no clip `{name}`: {what}"));
        }
        for motion in motions {
            let m = motion.sane();
            let miss = self.stance(clips, &m).report.head_miss_m;
            if miss.is_finite() && miss > POSE_MISS_WARN_M {
                out.push(format!(
                    "at upright {:.2} the stance clips put the head {:.2} m from where the \
                     simulation says it is; author the pose for that notch",
                    m.upright, miss
                ));
            }
        }
        out
    }
}

/// `angle` (radians) within the limits (degrees), and whether it was stopped there.
fn clamp_rad(angle: f32, limits_deg: (f32, f32)) -> (f32, bool) {
    let (lo, hi) = (limits_deg.0.to_radians(), limits_deg.1.to_radians());
    if angle < lo {
        (lo, true)
    } else if angle > hi {
        (hi, true)
    } else {
        (angle, false)
    }
}

/// Turns the node `node`, and everything under it, by `rotation` about the axes through
/// `pivot`, in model space: the rotation is composed into the node's local transform. `false`
/// when the node is not there or the result would not be finite.
pub(crate) fn rotate_node(
    rig: &Rig,
    locals: &mut [Trs],
    globals: &[Mat4],
    node: usize,
    pivot: Vec3,
    rotation: Quat,
) -> bool {
    let (Some(local), Some(&g)) = (locals.get_mut(node), globals.get(node)) else {
        return false;
    };
    let above = rig
        .parents
        .get(node)
        .copied()
        .flatten()
        .and_then(|p| globals.get(p).copied())
        .unwrap_or(Mat4::IDENTITY);
    let turn =
        Mat4::from_translation(pivot) * Mat4::from_quat(rotation) * Mat4::from_translation(-pivot);
    let m = above.inverse() * turn * g;
    if m.is_finite() {
        *local = matrix_to_trs(m);
        true
    } else {
        false
    }
}

/// The transform of a matrix that scales, rotates and translates; the identity when it has
/// no finite one.
pub(crate) fn matrix_to_trs(m: Mat4) -> Trs {
    let (scale, rotation, translation) = m.to_scale_rotation_translation();
    let trs = Trs {
        translation: translation.to_array(),
        rotation: normalised(rotation.to_array()),
        scale: scale.to_array(),
    };
    if trs.is_finite() { trs } else { Trs::IDENTITY }
}

/// The rotation of a matrix; the identity when it has no finite one.
pub(crate) fn rotation_of(m: Mat4) -> Quat {
    let q = Quat::from_array(normalised(m.to_scale_rotation_translation().1.to_array()));
    if q.is_finite() { q } else { Quat::IDENTITY }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyframes::{Channel, Interpolation, Path};
    use std::f32::consts::FRAC_PI_2;

    /// A plank on two joints under a node that is no joint; the second joint is turned 90
    /// degrees at bind time.
    fn plank() -> Skeleton {
        let rig = Rig {
            rest: vec![
                Trs {
                    translation: [0.0, 1.0, 0.0],
                    ..Trs::IDENTITY
                },
                Trs {
                    translation: [-0.5, 0.0, 0.0],
                    ..Trs::IDENTITY
                },
                Trs {
                    translation: [1.0, 0.0, 0.0],
                    rotation: Quat::from_rotation_y(FRAC_PI_2).to_array(),
                    ..Trs::IDENTITY
                },
            ],
            parents: vec![None, Some(0), Some(1)],
        };
        let space = rig.rest_space();
        Skeleton {
            joints: vec![
                Joint {
                    node: 1,
                    name: "a".into(),
                    inverse_bind: space[1].inverse(),
                },
                Joint {
                    node: 2,
                    name: "b".into(),
                    inverse_bind: space[2].inverse(),
                },
            ],
            rig,
            roles: Roles::default(),
            head_centre: Vec3::new(0.5, 1.0, 0.0),
            head_radius: 0.5,
            limits: Limits::default(),
        }
    }

    fn near(a: Vec3, b: Vec3, what: &str) {
        assert!((a - b).length() < 1e-5, "{what}: {a:?} against {b:?}");
    }

    /// The largest absolute entry of a matrix.
    fn largest(m: Mat4) -> f32 {
        m.to_cols_array()
            .iter()
            .map(|c| c.abs())
            .fold(0.0, f32::max)
    }

    /// In the bind pose every joint's palette matrix is the identity, so a skinned vertex is
    /// where the file has it; a fit scales the whole model about its origin.
    #[test]
    fn the_bind_pose_palette_is_the_identity() {
        let sk = plank();
        sk.check().expect("a valid skeleton");
        let pose = Pose::rest(&sk.rig);
        let globals = sk.globals(&pose);
        for m in sk.palette(&globals) {
            assert!(largest(m - Mat4::IDENTITY) < 1e-5, "{m:?}");
        }
        let twice = Mat4::from_scale(Vec3::splat(2.0));
        for m in sk.palette_with(&globals, twice) {
            assert!(largest(m - twice) < 1e-5, "{m:?}");
        }
        assert_eq!(sk.palette_bytes(), 2 * size_of::<Mat4>());
        assert_eq!(sk.len(), 2);
        assert_eq!(sk.stand_height(), 1.5);
        assert_eq!(sk.joint("b"), Some(1));
        assert_eq!(sk.joint("c"), None);
    }

    /// A vertex follows its joints: the plank swings when the first joint turns, and a vertex
    /// of the second joint goes round it when only that joint turns about itself.
    #[test]
    fn a_vertex_follows_its_joints() {
        let sk = plank();
        let v = Vec3::new(0.5, 1.0, 0.0);
        let both = [(0, 0.5), (1, 0.5)];
        let g = sk.globals(&Pose::rest(&sk.rig));
        near(
            sk.skin_point(&g, Mat4::IDENTITY, &both, v),
            v,
            "the bind pose",
        );
        let mut pose = Pose::rest(&sk.rig);
        pose.locals[1].rotation = Quat::from_rotation_y(FRAC_PI_2).to_array();
        let g = sk.globals(&pose);
        near(
            sk.skin_point(&g, Mat4::IDENTITY, &both, v),
            Vec3::new(-0.5, 1.0, -1.0),
            "swung to -Z",
        );
        let mut pose = Pose::rest(&sk.rig);
        pose.locals[2].rotation = (Quat::from_array(pose.locals[2].rotation)
            * Quat::from_rotation_y(FRAC_PI_2))
        .to_array();
        let g = sk.globals(&pose);
        let w = Vec3::new(-0.5, 1.0, -1.5);
        let p = sk.skin_point(&g, Mat4::IDENTITY, &[(1, 1.0)], w);
        near(p, Vec3::new(-1.0, 1.0, 1.0), "round b");
        // Weights are normalised; an influence that names no joint is dropped; nothing valid
        // leaves the point where it was.
        near(
            sk.skin_point(&g, Mat4::IDENTITY, &[(1, 2.0), (7, 5.0)], w),
            p,
            "normalised",
        );
        assert_eq!(sk.skin_point(&g, Mat4::IDENTITY, &[(9, 1.0)], w), w);
        assert_eq!(sk.skin_point(&g, Mat4::IDENTITY, &[(1, f32::NAN)], w), w);
        assert_eq!(sk.skin_point(&g, Mat4::IDENTITY, &[(1, -1.0)], w), w);
        // b turned about itself: it is where it was.
        assert_eq!(
            sk.joint_position(&g, Mat4::IDENTITY, 1),
            Some(Vec3::new(0.5, 1.0, 0.0))
        );
        assert_eq!(sk.joint_position(&g, Mat4::IDENTITY, 5), None);
    }

    /// The solver's closed form: a chain of two unit bones reaching a target at a right angle
    /// puts its knee straight forward; out of reach it straightens; nothing to solve gives
    /// `None`.
    #[test]
    fn a_two_bone_chain_reaches_a_right_angle() {
        let (root, knee, end) = (
            Vec3::ZERO,
            Vec3::new(0.0, -1.0, 0.0),
            Vec3::new(0.0, -2.0, 0.0),
        );
        let (i, target) = (Quat::IDENTITY, Vec3::new(0.0, -1.0, -1.0));
        let s = two_bone(root, knee, end, target, Vec3::NEG_Z, i, i).expect("solved");
        near(s.knee, Vec3::new(0.0, 0.0, -1.0), "the knee forward");
        near(s.reached, target, "reached");
        near(
            s.upper * Vec3::NEG_Y,
            Vec3::NEG_Z,
            "the thigh points forward",
        );
        near(s.lower * Vec3::NEG_Y, Vec3::NEG_Y, "the shin hangs");
        // Already there: nothing turns.
        let same = two_bone(root, knee, end, end, Vec3::NEG_Z, i, i).expect("solved");
        near(same.upper * Vec3::NEG_Y, Vec3::NEG_Y, "unchanged");
        near(same.lower * Vec3::NEG_Y, Vec3::NEG_Y, "unchanged");
        near(same.knee, knee, "unchanged");
        // Out of reach: straight towards the target, a hair short of the full length.
        let far = two_bone(
            root,
            knee,
            end,
            Vec3::new(0.0, -1.0, -3.0),
            Vec3::NEG_Z,
            i,
            i,
        )
        .expect("solved");
        let d = (far.reached - root).length();
        assert!((1.99..=2.0).contains(&d), "{d}");
        near(far.knee, root + (far.reached - root) / 2.0, "straight");
        // Too close to fold that far (a short shin): the chain folds flat and the end stops
        // short of the target.
        let (knee_s, end_s) = (Vec3::new(0.0, -1.0, 0.0), Vec3::new(0.0, -1.5, 0.0));
        let short = two_bone(
            root,
            knee_s,
            end_s,
            Vec3::new(0.0, -0.2, 0.0),
            Vec3::NEG_Z,
            i,
            i,
        )
        .expect("solved");
        near(short.reached, Vec3::new(0.0, -0.5, 0.0), "folded flat");
        near(
            short.knee,
            Vec3::new(0.0, -1.0, 0.0),
            "the knee where it was",
        );
        near(short.lower * Vec3::NEG_Y, Vec3::Y, "the shin folded back");
        // Nothing to solve.
        let none = two_bone(root, root, end, end, Vec3::NEG_Z, i, i);
        assert!(none.is_none(), "a bone without length");
        assert!(
            two_bone(root, knee, end, root, Vec3::NEG_Z, i, i).is_none(),
            "a target at the root"
        );
        assert!(
            two_bone(
                root,
                knee,
                end,
                Vec3::new(0.0, -1.0, 0.0),
                Vec3::NEG_Y,
                i,
                i,
            )
            .is_none(),
            "a pole along the leg"
        );
        assert!(
            two_bone(root, Vec3::NAN, end, end, Vec3::NEG_Z, i, i).is_none(),
            "not finite"
        );
        // The pole picks the side: behind the leg's line, the knee goes to that side of it.
        let back = two_bone(root, knee, end, target, Vec3::Z, i, i).expect("solved");
        near(back.knee, Vec3::new(0.0, -1.0, 0.0), "the knee behind");
        near(back.reached, target, "reached from behind");
    }

    /// A chain that is bent before the solve keeps its knee's own turn. Each joint's rotation
    /// turns its bone's rest direction onto the solved bone, so the shin, drawn from the knee
    /// by the knee joint's rotation as the skin draws it, ends on the ankle however far the
    /// knee was bent (a crouch bends it 90 to 127 degrees) and however the hip was turned; and
    /// the knee is not rolled about its shin by the solve. Until 2026-12-17 the knee was given
    /// the hip's rotation: right only for a chain straight in its pose.
    #[test]
    fn a_bent_chain_keeps_its_knee_s_own_turn() {
        let (l1, l2) = (0.45_f32, 0.43);
        // A hip turned and pitched, and a knee under it bent 120 degrees with a roll of its
        // own; the bones along rest directions of their joint's frames.
        let upper = Quat::from_rotation_y(0.6) * Quat::from_rotation_x(0.35);
        let lower = upper * Quat::from_rotation_z(0.35) * Quat::from_rotation_x(2.1);
        let rest_thigh = Vec3::NEG_Y;
        let rest_shin = Vec3::new(0.03, -1.0, 0.04).normalize();
        let root = Vec3::new(0.1, 0.9, 0.05);
        let knee = root + (upper * rest_thigh) * l1;
        let end = knee + (lower * rest_shin) * l2;
        let (thigh, shin) = (knee - root, end - knee);
        assert!(
            90.0_f32.to_radians() < angle(thigh, shin) && angle(thigh, shin) < 2.3,
            "the chain starts bent: {} degrees",
            angle(thigh, shin).to_degrees()
        );
        let target = Vec3::new(0.12, 0.1, -0.2);
        let s = two_bone(root, knee, end, target, Vec3::NEG_Z, upper, lower).expect("solved");
        near(s.reached, target, "reached");
        for q in [s.upper, s.lower] {
            assert!((q.length() - 1.0).abs() < 1e-5, "{q:?}");
        }
        let half_deg = 0.5_f32.to_radians();
        let (thigh, shin) = (s.knee - root, s.reached - s.knee);
        let turned_thigh = s.upper * rest_thigh;
        let turned_shin = s.lower * rest_shin;
        assert!(
            angle(turned_thigh, thigh) < half_deg,
            "the thigh: {:?} against {:?}",
            turned_thigh,
            thigh
        );
        assert!(
            angle(turned_shin, shin) < half_deg,
            "the shin: {:?}, the knee to the ankle {:?}",
            turned_shin,
            shin
        );
        // Nothing is twisted: with the whole leg's turn taken out, the knee turned about an
        // axis perpendicular to its shin (the shin swung onto the target; the knee was not
        // rolled about the shin itself).
        let rigid = Quat::from_rotation_arc((knee - root).normalize(), (s.knee - root).normalize());
        let knee_turn = lower.inverse() * rigid.inverse() * s.lower;
        assert!(
            knee_turn.xyz().dot(rest_shin).abs() < 1e-4,
            "the solve rolled the knee about its shin: {knee_turn:?}"
        );
        // The leg reached for its target: the knee is bent otherwise than it was.
        let bent = angle(knee - root, end - knee);
        assert!(
            (angle(thigh, shin) - bent).abs() > 0.5,
            "bent {} degrees before, {} after",
            bent.to_degrees(),
            angle(thigh, shin).to_degrees()
        );
        // What comes out is the knee's own turn, not only the bones' directions: the same
        // chain with its knee rolled 20 degrees further about the shin has the same bones,
        // solves to the same bones again, and its knee ends rolled by those 20 degrees.
        let roll = Quat::from_axis_angle(rest_shin, 0.35);
        let rolled = lower * roll;
        let other_end = knee + (rolled * rest_shin) * l2;
        near(other_end, end, "the same bones");
        let other =
            two_bone(root, knee, other_end, target, Vec3::NEG_Z, upper, rolled).expect("solved");
        near(other.knee, s.knee, "the same knee");
        near(other.reached, s.reached, "the same ankle");
        assert!(
            angle(other.lower * rest_shin, turned_shin) < half_deg,
            "the same shin: {:?} against {:?}",
            other.lower * rest_shin,
            turned_shin
        );
        let between = s.lower.inverse() * other.lower;
        assert!(
            between.dot(roll).abs() > 1.0 - 1e-4,
            "the knee's roll comes through: {between:?} against {roll:?}"
        );
    }

    /// The angle between two directions, radians.
    fn angle(a: Vec3, b: Vec3) -> f32 {
        a.normalize().dot(b.normalize()).clamp(-1.0, 1.0).pacos()
    }

    /// Poses blend by the line and the arc: half way is half way, the ends are exact, a
    /// quaternion and its negative are one turn, and a node one pose lacks is the other's.
    #[test]
    fn poses_blend_by_line_and_arc() {
        let a = Pose {
            locals: vec![
                Trs::IDENTITY,
                Trs {
                    translation: [0.0, 1.0, 0.0],
                    ..Trs::IDENTITY
                },
            ],
        };
        let b = Pose {
            locals: vec![Trs {
                translation: [2.0, 0.0, 0.0],
                rotation: Quat::from_rotation_y(FRAC_PI_2).to_array(),
                scale: [3.0; 3],
            }],
        };
        let half = a.blend(&b, 0.5);
        assert!((half.locals[0].translation[0] - 1.0).abs() < 1e-6);
        assert!((half.locals[0].scale[1] - 2.0).abs() < 1e-6);
        let q = Quat::from_array(half.locals[0].rotation);
        // A quarter turn's half way is an eighth of a turn, and a quaternion holds half an angle.
        assert!(
            (q.y - (FRAC_PI_2 / 4.0).sin()).abs() < 1e-5
                && (q.w - (FRAC_PI_2 / 4.0).cos()).abs() < 1e-5,
            "{q:?}"
        );
        assert_eq!(
            half.locals[1],
            Trs {
                translation: [0.0, 1.0, 0.0],
                ..Trs::IDENTITY
            }
        );
        assert_eq!(half.locals.len(), 2, "a node one pose lacks is the other's");
        let start = a.blend(&b, 0.0);
        assert!(
            (start.locals[0].translation[0]).abs() < 1e-6
                && (start.locals[0].scale[1] - 1.0).abs() < 1e-6
        );
        let end = a.blend(&b, 7.0);
        assert!(
            (end.locals[0].translation[0] - 2.0).abs() < 1e-6
                && (end.locals[0].scale[0] - 3.0).abs() < 1e-6
        );
        let nan = a.blend(&b, f32::NAN);
        assert_eq!(
            nan.locals[0].translation, a.locals[0].translation,
            "not finite is the start"
        );
        let mut flip = b.clone();
        flip.locals[0].rotation = [0.0, 0.0, 0.0, -1.0];
        let same = a.blend(&flip, 0.5);
        assert!(
            (same.locals[0].rotation[3] - 1.0).abs() < 1e-6
                && same.locals[0].rotation[1].abs() < 1e-6
        );
        let broken = Pose {
            locals: vec![Trs {
                translation: [f32::NAN, 0.0, 0.0],
                ..Trs::IDENTITY
            }],
        };
        assert_eq!(
            broken.blend(&b, 0.3).locals[0].translation,
            [2.0, 0.0, 0.0],
            "not finite takes the other"
        );
        assert_eq!(b.blend(&broken, 0.3).locals[0].translation, [2.0, 0.0, 0.0]);
        assert_eq!(broken.blend(&Pose::default(), 0.3).locals[0], Trs::IDENTITY);
    }

    fn one_key(name: &str, x: f32) -> Clip {
        Clip {
            name: name.into(),
            duration: 0.0,
            channels: vec![Channel {
                node: 0,
                path: Path::Translation,
                interpolation: Interpolation::Linear,
                times: vec![0.0],
                values: vec![x, 0.0, 0.0],
            }],
        }
    }

    /// The stance clips are found by name and blended by upright share; what the file lacks is
    /// said; a file without them has none.
    #[test]
    fn stance_clips_are_found_by_name_and_blended_by_upright() {
        let rig = Rig {
            rest: vec![Trs::IDENTITY],
            parents: vec![None],
        };
        let clips = vec![
            one_key(POSE_CROUCH, 0.55),
            one_key(POSE_PRONE, 0.2),
            one_key("fire", 9.0),
            one_key(POSE_PRONE_FLAT, 0.1),
        ];
        let sc = StanceClips::from_clips(&rig, &clips, &[]);
        assert_eq!(sc.missing(), &[POSE_STAND], "the rest pose stands in");
        assert_eq!(sc.keys().len(), 4);
        let x = |u: f32| sc.pose_at(&rig, u).locals[0].translation[0];
        assert_eq!(x(1.0), 0.0, "the rest pose");
        assert!((x(0.55) - 0.55).abs() < 1e-6);
        assert!((x(0.2) - 0.2).abs() < 1e-6);
        assert!((x(0.1) - 0.1).abs() < 1e-6);
        assert!(
            (x(0.375) - 0.375).abs() < 1e-5,
            "half way from prone to crouch"
        );
        assert!(
            (x(0.775) - 0.275).abs() < 1e-5,
            "half way from crouch to stand"
        );
        assert_eq!(x(0.05), 0.1, "below the lowest: the lowest");
        assert_eq!(x(f32::NAN), 0.1, "not finite: the lowest");
        // Without the three the file has no stance clips.
        let none = StanceClips::from_clips(&rig, &[one_key("fire", 9.0)], &[]);
        assert!(none.is_empty());
        assert_eq!(none.missing(), &[POSE_STAND, POSE_CROUCH, POSE_PRONE]);
        assert_eq!(none.pose_at(&rig, 0.3).locals, rig.rest);
        // Only the optional one: it serves, with the rest pose standing.
        let flat = StanceClips::from_clips(&rig, &[one_key(POSE_PRONE_FLAT, 0.1)], &[]);
        assert!(!flat.is_empty());
        assert_eq!(flat.missing(), &[POSE_STAND, POSE_CROUCH, POSE_PRONE]);
        // A `more` without its clip or with a share out of range adds nothing; a good one does.
        let more = StanceClips::from_clips(
            &rig,
            &clips,
            &[
                ("nope".into(), 0.3),
                ("fire".into(), 7.0),
                ("fire".into(), 0.9),
            ],
        );
        assert_eq!(more.keys().len(), 5);
        assert!((more.pose_at(&rig, 0.9).locals[0].translation[0] - 9.0).abs() < 1e-6);
        assert_eq!(StanceClips::upright_of(POSE_PRONE), Some(0.2));
        assert_eq!(StanceClips::upright_of(POSE_PRONE_FLAT), Some(0.1));
        assert_eq!(StanceClips::upright_of("fire"), None);
    }

    /// What is not finite or out of range is made safe, and a hostile motion, a skeleton
    /// without roles or with roles that point the wrong way still gives a finite pose.
    #[test]
    fn hostile_inputs_give_a_finite_pose() {
        let weird = Motion {
            height_m: f32::NAN,
            eye_height_m: -1.0,
            upright: f32::INFINITY,
            lean: f32::NAN,
            head_yaw_deg: f32::NAN,
            head_pitch_deg: f32::NAN,
            reach_m: f32::NAN,
            speed_mps: -1.5,
            move_dir_deg: f32::NAN,
            turn_rate_deg: f32::NEG_INFINITY,
            grounded: false,
            run: true,
            aiming: false,
            seat: crate::seated::Seat::None,
        };
        assert_eq!(
            weird.sane(),
            Motion {
                height_m: 0.0,
                eye_height_m: 0.0,
                upright: 1.0,
                lean: 0.0,
                head_yaw_deg: 0.0,
                head_pitch_deg: 0.0,
                reach_m: 0.0,
                speed_mps: 1.5,
                move_dir_deg: 0.0,
                turn_rate_deg: 0.0,
                grounded: false,
                run: true,
                aiming: false,
                seat: crate::seated::Seat::None,
            }
        );
        assert_eq!(weird.sane().eye(), Vec3::new(0.0, 0.0, 0.0));
        assert_eq!(
            Motion::default().eye(),
            Vec3::new(0.0, 1.65, 0.0),
            "the simulation's eye, standing"
        );

        let sk = plank();
        let rig = sk.rig.clone();
        let clips = StanceClips::from_clips(
            &rig,
            &[one_key(POSE_CROUCH, 0.55), one_key(POSE_PRONE, 0.2)],
            &[],
        );
        let out_of_range = Motion {
            upright: -5.0,
            lean: 40.0,
            head_pitch_deg: 7e6,
            reach_m: -3.0,
            ..Motion::default()
        };
        for motion in [weird, Motion::default(), out_of_range] {
            let stance = sk.stance(&clips, &motion);
            assert!(stance.fit.is_finite(), "{stance:?}");
            assert!(stance.palette(&sk).iter().all(|m| m.is_finite()));
            assert!(stance.report.head_miss_m.is_finite());
            assert!(stance.report.foot_miss_m.is_empty(), "no legs, no feet");
            assert!(
                stance.head_top(&sk).is_none(),
                "no head joint, no hips: nothing carries it"
            );
        }
        // Roles that point the wrong way are refused in words, and still pose.
        let mut broken = sk.clone();
        broken.roles = Roles {
            hips: Some(0),
            chest: Some(0),
            head: Some(1),
            eye: Some(1),
            legs: vec![
                Leg {
                    hip: 0,
                    knee: 0,
                    foot: 1,
                },
                Leg {
                    hip: 0,
                    knee: 1,
                    foot: 0,
                },
            ],
        };
        assert!(
            broken
                .check()
                .expect_err("a knee under itself")
                .contains("knee")
        );
        broken.roles.legs.clear();
        broken.roles.legs = vec![Leg {
            hip: 0,
            knee: 1,
            foot: 1,
        }];
        assert!(
            broken
                .check()
                .expect_err("a foot under itself")
                .contains("foot")
        );
        broken.joints[1].inverse_bind = Mat4::NAN;
        assert!(
            broken
                .check()
                .expect_err("not finite")
                .contains("not finite")
        );
        broken.joints[1].inverse_bind = Mat4::IDENTITY;
        broken.joints[1].node = 9;
        assert!(
            broken
                .check()
                .expect_err("beyond the rig")
                .contains("nodes")
        );
        let stance = broken.stance(
            &clips,
            &Motion {
                upright: 0.3,
                lean: 1.0,
                head_yaw_deg: 30.0,
                ..Motion::default()
            },
        );
        assert!(stance.fit.is_finite() && stance.palette(&broken).iter().all(|m| m.is_finite()));
        // The same inputs give the same bits.
        let motion = Motion {
            upright: 0.7,
            lean: 0.5,
            head_yaw_deg: -40.0,
            ..Motion::default()
        };
        let (a, b) = (
            sk.stance(&clips, &motion).palette(&sk),
            sk.stance(&clips, &motion).palette(&sk),
        );
        assert_eq!(
            a.iter().map(|m| m.to_cols_array()).collect::<Vec<_>>(),
            b.iter().map(|m| m.to_cols_array()).collect::<Vec<_>>()
        );
        // No stance clips: the rest pose as it always was.
        let none = StanceClips::from_clips(&rig, &[], &[]);
        let stance = sk.stance(&none, &out_of_range);
        assert_eq!(stance.fit, Mat4::IDENTITY);
        assert_eq!(stance.pose.locals, rig.rest);
        assert_eq!(sk.stance_report(&none, &[Motion::default()]).len(), 3);
    }

    /// The palette that leaves a body out of a picture draws every vertex into one point,
    /// whatever joint it is bound to: the rows are the same, a vertex metres away lands a
    /// hundredth of a millimetre from the point, nearer to an eye there than the near plane of
    /// a view through the eyes ([`crate::camera::NEAR_EYE_M`]), and each row is finite and
    /// affine, as the renderer wants.
    #[test]
    fn a_body_left_out_is_a_point_at_the_place_given() {
        let sk = plank();
        let at = Vec3::new(0.3, 1.65, -0.2);
        let palette = sk.palette_left_out(at);
        assert_eq!(palette.len(), sk.joints.len());
        for row in &palette {
            for v in [
                Vec3::new(2.0, -2.0, 1.5),
                Vec3::new(-1.0, 2.0, -2.0),
                Vec3::ZERO,
            ] {
                let p = row.transform_point3(v);
                // The vertex's own length, times the scale, and f32's rounding of the sum.
                assert!(
                    (p - at).length() as f64
                        <= f64::from(LEFT_OUT_SCALE) * f64::from(v.length()) * 1.01,
                    "{v:?} lands at {p:?}, not at {at:?}"
                );
            }
            assert!(row.is_finite());
            assert!((row.y_axis.w, row.z_axis.w, row.w_axis.w) == (0.0, 0.0, 1.0));
        }
        assert!(
            palette.windows(2).all(|w| w[0] == w[1]),
            "the rows are the same"
        );
        assert!(LEFT_OUT_SCALE * 3.0 < crate::camera::NEAR_EYE_M as f32);
    }
}
