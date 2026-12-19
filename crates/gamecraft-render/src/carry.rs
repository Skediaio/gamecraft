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
//! - in both hands: each wrist goes onto the body's near face (the side facing the
//!   character), a palm's length under its centre, as far apart as the body is wide
//!   ([`GRIP_MIN_ASIDE_M`] to [`GRIP_MAX_ASIDE_M`]), the elbows out and down;
//! - in one hand, the left, so the right keeps its weapon: the wrist goes over the near
//!   shoulder of the body, halfway up its near side and a palm's length out over it (a
//!   lantern by its ring, a canister by its neck);
//! - a wrist stays a palm's length ([`PALM_M`]) off the body, where the palm begins; an arm
//!   that cannot reach stops as far as its bones go ([`crate::seated::REACH_SHARE`]), and the
//!   miss is in the report ([`StanceReport::carry`]).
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
use glam::Vec3;

/// How far apart the two hands are at least, metres: they do not cross on a narrow body.
pub const GRIP_MIN_ASIDE_M: f32 = 0.08;
/// How far apart the two hands are at most, metres: a body wider than the arms span is held
/// where they reach (a little wider than a mannequin's shoulders).
pub const GRIP_MAX_ASIDE_M: f32 = 0.35;
/// How far a wrist stops short of the body's surface, metres: the palm is about that long.
pub const PALM_M: f32 = 0.05;
/// Over how many seconds the carry pose blends in and out.
pub const FADE_S: f32 = 0.2;
/// The cosine and the sine of 45 degrees: where the one hand takes the body, over its near
/// shoulder.
const HALF_WAY: f32 = std::f32::consts::FRAC_1_SQRT_2;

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

/// Where a wrist is asked to go, in the rig's space, for a body carried in `style`: `None` for
/// the arm that takes no part in it.
fn target_for(
    style: CarryStyle,
    arm: usize,
    centre: Vec3,
    right: Vec3,
    up: Vec3,
    back: Vec3,
    half: [f32; 3],
) -> Option<(Vec3, Vec3)> {
    // The direction the elbow bends towards, in the rig's axes (x right, y up, z back).
    let side = if arm == 0 { -1.0 } else { 1.0 };
    let (reach_x, reach_y, reach_z) = (half[0].max(0.0), half[1].max(0.0), half[2].max(0.0));
    match (style, arm) {
        // Both hands on the near face (towards the character: along its back axis from the
        // centre), as far apart as the body is wide, under its centre. (Two arms at most,
        // `ARMS`' order.)
        (CarryStyle::TwoHands, _) => {
            let aside = reach_x.clamp(GRIP_MIN_ASIDE_M, GRIP_MAX_ASIDE_M);
            let at = centre + back * reach_z + right * (side * aside) - up * PALM_M;
            Some((at, Vec3::new(side, -0.6, 0.3)))
        }
        // The left hand over the near shoulder of the body: halfway up its near side, the
        // wrist pushed out over it by a palm's length.
        (CarryStyle::OneHand, 0) => {
            let over = (up + back) * HALF_WAY;
            let at =
                centre + up * (reach_y * HALF_WAY) + back * (reach_z * HALF_WAY) + over * PALM_M;
            Some((at, Vec3::new(side, -0.8, 0.2)))
        }
        (CarryStyle::OneHand, _) => None,
    }
}

impl Skeleton {
    /// The carry pose over `drawn`: the wrists of the arms that carry go onto the body
    /// `carry` names, where the simulation holds it, as far as their bones reach; the pose is
    /// `weight` of the way there (0: the clip's arms untouched, 1: on the body). Nothing when
    /// the rig has no arms, when the body's numbers are not finite or when the pose's fit is
    /// not, and `false`; the legs, the hips and the head are never touched. What it did is in
    /// `drawn.report.carry`.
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
        let mut report = CarryReport {
            style: carry.style,
            weight,
            hands_miss_m: Vec::with_capacity(arms.len()),
            hands_at: Vec::with_capacity(arms.len()),
        };
        for (i, arm) in arms.iter().enumerate() {
            let Some((target, pole)) = target_for(carry.style, i, centre, right, up, back, half)
            else {
                continue;
            };
            let nodes: Vec<Trs> = arm
                .iter()
                .filter_map(|n| drawn.pose.locals.get(*n).copied())
                .collect();
            let miss = self.reach_arm(
                *arm,
                target,
                pole,
                Vec3::ZERO,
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
