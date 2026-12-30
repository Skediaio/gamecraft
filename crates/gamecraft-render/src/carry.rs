//! A character carrying a body in its hands (`docs/design/characters.md`, *Carrying a body*).
//!
//! The simulation holds a taken body before the character, where its own rule puts it
//! (`gamecraft_sim::throw`, [`gamecraft_sim::HOLD_AHEAD_M`]), and that place is in the state
//! hash: the picture follows it. The host says what is carried and where
//! ([`crate::rig::BodyMotion::carry`], from [`gamecraft_sim::Sim::carry`]): the body's centre in
//! the character's own frame and how far it reaches along the character's axes. Over the
//! locomotion clip the legs play, [`Skeleton::carries`] solves the arms onto the body from the
//! skeleton alone, with no asset of its own:
//!
//! - in both hands, each wrist goes onto one of the body's two side faces (its left and its
//!   right in the character's frame), where a person takes a crate: a third of the way up
//!   from its bottom ([`GRIP_HEIGHT_SHARE`]) and a little ahead of its near face
//!   ([`GRIP_FORWARD_M`]; the face towards the character), the palm flat against the face
//!   ([`GRIP_OFF_M`]) and facing the body, the fingers forward, the elbows bent and near the
//!   trunk. A body too narrow to be taken that way, less than [`GRIP_MIN_ASIDE_M`] on each
//!   side of its centre, is held from under its near lower edge instead: both palms up under
//!   its bottom, a fist apart, the fingers forward;
//! - in one hand, the left, so the right keeps its weapon: the wrist goes over the near
//!   shoulder of the body, halfway up its near side and a palm's length ([`PALM_M`]) out over
//!   it (a lantern by its ring, a canister by its neck), and the hand keeps its clip's turn;
//! - the hand takes the turn that puts its palm on the body, and the forearm takes
//!   [`crate::hold::FOREARM_ROLL_SHARE`] of the twist about itself, as the weapon hold does,
//!   so the wrist does not break. Where a palm faces is read from the rig's own joints
//!   (`hand_at_rest`): the thumb, the little finger and the middle finger's tip say, in a
//!   rig that has them; one without fingers is taken as [`crate::hold`] takes it, the palm
//!   towards the body's inside at rest and the fingers along the forearm. A hand that cannot
//!   be turned keeps its clip's turn;
//! - an arm that cannot reach stops as far as its bones go ([`crate::seated::REACH_SHARE`]),
//!   and the miss is in the report ([`StanceReport::carry`]).
//!
//! Nothing of the legs, the hips or the head is touched: walking and running keep their clip.
//! The pose is blended in and out over [`FADE_S`] as the carry begins and ends, so nothing
//! snaps. Like the pose, this is `f32` `glam` on plain numbers: nothing is hashed and nothing
//! reaches the simulation.

use crate::keyframes::Trs;
use crate::pose::{Motion, Skeleton, StancePose, blend_trs, origin};
use crate::seated::ARMS;
use gamecraft_sim::Carry;
use gamecraft_world::CarryStyle;
use glam::{Mat3, Mat4, Quat, Vec3};

/// The least half-width a body has for its sides to be gripped, metres: a narrower one has
/// its hands under its near lower edge instead, where they do not cross.
pub const GRIP_MIN_ASIDE_M: f32 = 0.08;
/// Where on the body's height the hands take its sides, as a share of its height from its
/// bottom: the lower third, where the elbows bend.
pub const GRIP_HEIGHT_SHARE: f32 = 1.0 / 3.0;
/// How far ahead of the body's near face (the one towards the character) the wrists are,
/// metres: the hands wrap its near edges. A body less deep than twice that is held at its
/// far face at most.
pub const GRIP_FORWARD_M: f32 = 0.04;
/// How far a wrist stops short of the face of the body it holds, metres: about half a hand's
/// thickness, so the palm lies on the face.
pub const GRIP_OFF_M: f32 = 0.02;
/// How far the wrist stops short of the body's surface in one hand, metres: the palm is about
/// that long.
pub const PALM_M: f32 = 0.05;
/// Over how many seconds the carry pose blends in and out.
pub const FADE_S: f32 = 0.2;
/// The cosine and the sine of 45 degrees: where the one hand takes the body, over its near
/// shoulder.
const HALF_WAY: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// The side the elbow of an arm bends towards when its hand grips a body's side, in the
/// rig's axes (x right, y up, z back; the first number is to the arm's own side): down, a
/// little out and back, so the elbow is bent and near the trunk.
const SIDE_POLE: [f32; 3] = [0.3, -1.0, 0.4];
/// The side the elbow bends towards when the hand is under a body: down and out, so the
/// forearms come in under it.
const UNDER_POLE: [f32; 3] = [0.8, -1.0, 0.2];
/// The side the elbow bends towards when the one hand is over the body's near shoulder: out,
/// down and back.
const ONE_HAND_POLE: [f32; 3] = [1.0, -0.8, 0.2];

/// What carrying did to the pose ([`StanceReport::carry`]), in metres at the character's size.
#[derive(Clone, Debug, PartialEq)]
pub struct CarryReport {
    /// The way the body is carried.
    pub style: CarryStyle,
    /// How far the pose is blended in, 0 to 1.
    pub weight: f32,
    /// Each hand that went to the body, the left first: its wrist's distance from where it
    /// was asked; an arm that cannot reach misses by that much. One entry for a body carried
    /// in one hand, none on a rig without arms.
    pub hands_miss_m: Vec<f32>,
    /// Where each wrist ended, in the character's frame (x right, y up, z back, the origin
    /// under the feet), metres: the left hand's first. For a host that wants to know.
    pub hands_at: Vec<[f32; 3]>,
}

/// Moves `weight` towards `held` (1 while the character carries, 0 once it does not) by at
/// most `dt_s` over [`FADE_S`]: how far the carry pose is blended in after `dt_s`.
pub fn fade(weight: f32, held: bool, dt_s: f64) -> f32 {
    let goal = if held { 1.0 } else { 0.0 };
    let step = if dt_s.is_finite() && dt_s > 0.0 {
        (dt_s as f32 / FADE_S).min(1.0)
    } else {
        0.0
    };
    let weight = if weight.is_finite() { weight } else { goal };
    if (goal - weight).abs() <= step {
        goal
    } else {
        weight + step * (goal - weight).signum()
    }
}

/// Where an arm goes for the body it carries, in the rig's space.
struct Grip {
    /// Where the wrist is asked to go.
    at: Vec3,
    /// The side the elbow bends towards (a direction, in the rig's axes).
    pole: Vec3,
    /// The way the palm faces for the hand's turn (a direction, in the rig's space); `None`:
    /// the hand keeps the turn its clip gave it.
    palm: Option<Vec3>,
}

/// Where the arm `arm` (0 the character's left, as [`ARMS`] orders them) goes for a body of
/// half-extents `half` carried in `style`: its centre and the character's axes given in the
/// rig's space. `None` for the arm that takes no part in it.
fn target_for(
    style: CarryStyle,
    arm: usize,
    centre: Vec3,
    right: Vec3,
    up: Vec3,
    back: Vec3,
    half: [f32; 3],
) -> Option<Grip> {
    let left = arm == 0;
    let side = if left { -1.0 } else { 1.0 };
    let (reach_x, reach_y, reach_z) = (half[0].max(0.0), half[1].max(0.0), half[2].max(0.0));
    let pole = |p: [f32; 3]| Vec3::new(side * p[0], p[1], p[2]);
    // The middle of the near face (towards the character: along the back axis from the
    // centre), a little ahead of it and never beyond the far face.
    let near = centre + back * (reach_z - GRIP_FORWARD_M.min(2.0 * reach_z));
    match (style, arm) {
        // Too narrow for its sides: both hands under its near lower edge, a fist apart, the
        // palms up under its bottom.
        (CarryStyle::TwoHands, _) if reach_x < GRIP_MIN_ASIDE_M => Some(Grip {
            at: near - up * (reach_y + GRIP_OFF_M) + right * (side * GRIP_MIN_ASIDE_M),
            pole: pole(UNDER_POLE),
            palm: Some(up),
        }),
        // A hand on each side face, the palm against it, a third of the way up from the
        // bottom. (Two arms at most, `ARMS`' order.)
        (CarryStyle::TwoHands, _) => Some(Grip {
            at: near
                + right * (side * (reach_x + GRIP_OFF_M))
                + up * (reach_y * (2.0 * GRIP_HEIGHT_SHARE - 1.0)),
            pole: pole(SIDE_POLE),
            palm: Some(right * -side),
        }),
        // The left hand over the near shoulder of the body: halfway up its near side, the
        // wrist pushed out over it by a palm's length.
        (CarryStyle::OneHand, 0) => {
            let over = (up + back) * HALF_WAY;
            Some(Grip {
                at: centre
                    + up * (reach_y * HALF_WAY)
                    + back * (reach_z * HALF_WAY)
                    + over * PALM_M,
                pole: pole(ONE_HAND_POLE),
                palm: None,
            })
        }
        (CarryStyle::OneHand, _) => None,
    }
}

/// `v` at unit length; `None` when it has no length or is not finite.
fn unit(v: Vec3) -> Option<Vec3> {
    let len = v.length();
    (v.is_finite() && len > 1.0e-6).then(|| v / len)
}

/// How the hand at the end of `arm` lies when nothing plays: where its fingers point and
/// which way its palm faces, in the rig's axes. Read from its joints when it has the
/// mannequin's (`middle_03_l`, the tip of the middle finger; `thumb_01_l` and `pinky_01_l`):
/// hands are mirrored, so the left hand's palm faces the cross product of its
/// thumb-to-little-finger line with its fingers, the right hand's the other way round. A rig
/// without those joints is taken as [`crate::hold`] takes one: the palm towards the body's
/// inside at rest, and the fingers along the forearm. `None` when neither reads.
pub(crate) fn hand_at_rest(
    skeleton: &Skeleton,
    arm: [usize; 3],
    left: bool,
    rest: &[Mat4],
) -> Option<(Vec3, Vec3)> {
    let [_, lower, hand] = arm;
    let side = if left { "l" } else { "r" };
    let at = |name: String| -> Option<Vec3> {
        Some(origin(rest, skeleton.node(skeleton.joint(&name))?))
    };
    let wrist = origin(rest, hand);
    let fingers = at(format!("middle_03_{side}"))
        .and_then(|tip| unit(tip - wrist))
        .or_else(|| unit(wrist - origin(rest, lower)))?;
    let palm = match (
        at(format!("thumb_01_{side}")),
        at(format!("pinky_01_{side}")),
    ) {
        (Some(thumb), Some(pinky)) => {
            let across = pinky - thumb;
            unit(if left {
                across.cross(fingers)
            } else {
                fingers.cross(across)
            })
        }
        _ => {
            let inside = Vec3::X * if left { 1.0 } else { -1.0 };
            unit(inside - fingers * fingers.dot(inside))
        }
    }?;
    Some((fingers, palm))
}

/// The turn that puts a hand on a body: from how it lies at rest (`rest_frame`: its fingers
/// and its palm), it ends with its fingers pointing `fingers` and its palm facing `palm`
/// (directions in the rig's space; the part of `palm` across the fingers is what counts).
/// `None` when any of it has no length or is not finite.
pub(crate) fn hand_turn(rest_frame: (Vec3, Vec3), palm: Vec3, fingers: Vec3) -> Option<Quat> {
    let (f0, n0) = rest_frame;
    let f = unit(fingers)?;
    let n = unit(palm - f * f.dot(palm))?;
    // A frame whose first axis is the fingers and whose third is the palm's normal.
    let frame = |along: Vec3, normal: Vec3| Mat3::from_cols(along, normal.cross(along), normal);
    Some(Quat::from_mat3(&(frame(f, n) * frame(f0, n0).transpose())))
}

impl Skeleton {
    /// The carry pose over `drawn`: the wrists of the arms that carry go onto the body
    /// `carry` names, where the simulation holds it, as far as their bones reach, with the
    /// palms on it (`target_for`); the pose is `weight` of the way there (0: the clip's
    /// arms untouched, 1: on the body). Nothing when the rig has no arms, when the body's
    /// numbers are not finite or when the pose's fit is not, and `false`; the legs, the hips
    /// and the head are never touched. What it did is in `drawn.report.carry`.
    pub fn carries(
        &self,
        drawn: &mut StancePose,
        carry: &Carry,
        weight: f32,
        motion: &Motion,
    ) -> bool {
        let m = motion.sane();
        drawn.report.carry = None;
        let weight = if weight.is_finite() {
            weight.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let to_model = drawn.fit.inverse();
        let (_, scale) = self.scale_for(m.height_m);
        if !(to_model.is_finite() && scale.is_finite() && scale > 1.0e-6) {
            return false;
        }
        let point = [
            carry.point[0] as f32,
            carry.point[1] as f32,
            carry.point[2] as f32,
        ];
        let half = [
            carry.half[0] as f32,
            carry.half[1] as f32,
            carry.half[2] as f32,
        ];
        if !point.iter().chain(&half).all(|v| v.is_finite()) {
            return false;
        }
        // The body's centre and the character's axes in the rig's space, as the fit takes
        // them: a metre along an axis is that vector times the metres.
        let centre = to_model.transform_point3(Vec3::from(point));
        let right = to_model.transform_vector3(Vec3::X);
        let up = to_model.transform_vector3(Vec3::Y);
        let back = to_model.transform_vector3(Vec3::Z);
        if !(centre.is_finite() && right.is_finite() && up.is_finite() && back.is_finite()) {
            return false;
        }
        let arms: Vec<[usize; 3]> = ARMS
            .iter()
            .filter_map(|[upper, lower, hand]| {
                Some([
                    self.node(self.joint(upper))?,
                    self.node(self.joint(lower))?,
                    self.node(self.joint(hand))?,
                ])
            })
            .collect();
        if arms.is_empty() {
            return false;
        }
        let globals = self.rig.space(&drawn.pose.locals);
        let rest = self.rig.rest_space();
        let mut report = CarryReport {
            style: carry.style,
            weight,
            hands_miss_m: Vec::with_capacity(arms.len()),
            hands_at: Vec::with_capacity(arms.len()),
        };
        for (i, arm) in arms.iter().enumerate() {
            let Some(grip) = target_for(carry.style, i, centre, right, up, back, half) else {
                continue;
            };
            let nodes: Vec<Trs> = arm
                .iter()
                .filter_map(|n| drawn.pose.locals.get(*n).copied())
                .collect();
            // The hand's turn: its palm on the body, the fingers forward (along the back
            // axis), from how the rig's own hand lies at rest.
            let turn = grip.palm.and_then(|palm| {
                hand_at_rest(self, *arm, i == 0, &rest)
                    .and_then(|frame| hand_turn(frame, palm, -back))
            });
            let miss = self.reach_arm(
                *arm,
                grip.at,
                grip.pole,
                Vec3::ZERO,
                turn,
                &mut drawn.pose.locals,
                &globals,
            );
            report
                .hands_miss_m
                .push(if miss.is_finite() { miss * scale } else { 0.0 });
            if weight < 1.0 {
                // Part of the way: the clip's arm and the solved one blended, node by node.
                for (node, before) in arm.iter().zip(&nodes) {
                    if let Some(slot) = drawn.pose.locals.get_mut(*node) {
                        let blended = blend_trs(before, slot, weight);
                        *slot = blended;
                    }
                }
            }
            // Where the wrist ended, in the character's frame.
            let globals = self.rig.space(&drawn.pose.locals);
            if let Some(wrist) = arm.last().copied() {
                // One entry per hand that went to the body, as `hands_miss_m`.
                report.hands_at.push(
                    drawn
                        .fit
                        .transform_point3(origin(&globals, wrist))
                        .to_array(),
                );
            }
        }
        if report.hands_miss_m.is_empty() {
            return false;
        }
        drawn.report.carry = Some(report);
        true
    }
}
