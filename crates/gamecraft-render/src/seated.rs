//! A character in a seat sits (`docs/design/animation.md`, *Sitting*).
//!
//! A seated character stands with its base at its seat's `position`, and the simulation has
//! no more of it than that: drawn as it stands, it stands on the seat, its head through the
//! roof of the vehicle. After the stance pose is taken ([`Skeleton::stance`]; a seated body
//! plays no locomotion clip, as its feet do not move it), [`Skeleton::sits`] makes the pose
//! a sitting one from the skeleton alone, with no asset of its own:
//!
//! - the pelvis comes down until the hips stand at [`HIPS_OVER_ANKLE`] of the shin over each
//!   ankle, at most [`SIT_DROP_MAX_M`], and no further than the legs fold;
//! - each ankle stands ahead of its hip by its thigh and by [`SHIN_TILT_DEG`] of its shin,
//!   on the base where its stance planted it, and each leg is solved by the two-bone solver
//!   of the pose ([`crate::pose::two_bone`]) from the hip to that ankle: the thigh lies
//!   forward, the knee is bent, the shin leans forward, and the sole stays on the base;
//! - the rest of the body comes down with the pelvis (the fit carries the drop, as the feet
//!   on uneven ground do it): the head ends a sitting body's height over the base;
//! - the driver's hands ([`Seat::Wheel`]) reach towards a wheel ahead of the hips
//!   ([`WHEEL_AHEAD_M`], [`WHEEL_ABOVE_M`], a hand on each side of its rim
//!   ([`WHEEL_RADIUS_M`]), an arm never stretched ([`REACH_SHARE`]); anyone else seated
//!   ([`Seat::Lap`]) rests its hands on its thighs just behind the knees; an arm whose hand
//!   cannot reach stops as far as the bones go, and the miss is in the report.
//!
//! The host says who sits and how ([`crate::rig::BodyMotion::seat`]) as it hands the posture
//! over; the renderer never asks the simulation. Like the pose, this is `f32` `glam` with
//! `libm` on plain numbers: the same inputs give the same bits, nothing is hashed and nothing
//! reaches the simulation.

use crate::pose::{
    Motion, Skeleton, StancePose, matrix, matrix_to_trs, origin, rotation_of, two_bone,
};
use gamecraft_math::Portable;
use glam::{Mat4, Vec3};

/// Where a character sits, as the host hands it over with its body
/// ([`crate::rig::BodyMotion::seat`]): how the pose is made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Seat {
    /// It does not: it stands, walks or lies, and nothing here touches its pose.
    #[default]
    None,
    /// On a seat that is not the driver's: a passenger's, a gunner's. Its hands rest on its
    /// thighs.
    Lap,
    /// On the driver's seat: its hands reach towards the wheel.
    Wheel,
}

/// Where the hips stand over the ankle, as a share of the shin: the shin stands, and the knee
/// is bent by what the thigh lies forward.
pub const HIPS_OVER_ANKLE: f32 = 0.98;
/// How far the shin leans forward, degrees: the feet stand ahead of the knees, as they do on
/// a seat, so the thigh lies level.
pub const SHIN_TILT_DEG: f32 = 12.0;
/// The most the pelvis comes down for a seat, metres at the character's size: a base the legs
/// cannot fold under leaves the body standing higher, and the miss is in the report.
pub const SIT_DROP_MAX_M: f32 = 0.6;
/// How far the wheel's centre is ahead of the hips' joint, metres at the character's size.
pub const WHEEL_AHEAD_M: f32 = 0.45;
/// How far the wheel's centre is over the hips' joint, metres at the character's size: a car's
/// wheel, half a metre or so over the seat's cushion.
pub const WHEEL_ABOVE_M: f32 = 0.4;
/// The wheel's radius, metres at the character's size.
pub const WHEEL_RADIUS_M: f32 = 0.18;
/// Where on the rim a hand holds it, as a share of the radius: this far to its side ...
pub const GRIP_ASIDE_SHARE: f32 = 0.8;
/// ... and this far over the centre, so the two hands hold it at a quarter to three.
pub const GRIP_UP_SHARE: f32 = 0.35;
/// How far a hand is brought back from the rim towards the body, metres, so the wrist is not
/// in the rim.
pub const GRIP_BACK_M: f32 = 0.05;
/// A hand resting on a thigh, over the knee of its leg, in the model's axes: to the side of
/// the knee, over it and behind it, metres at the character's size.
pub const THIGH_REST_M: [f32; 3] = [0.03, 0.06, 0.12];
/// How far an arm reaches at most, as a share of its bones' length: a hand it cannot reach
/// stops there.
pub const REACH_SHARE: f32 = 0.96;
/// The arm's joints by their canonical names, the character's left first
/// ([`crate::rig::LEGS`]' order): the shoulder, the elbow and the wrist.
pub const ARMS: [[&str; 3]; 2] = [
    ["upperarm_l", "lowerarm_l", "hand_l"],
    ["upperarm_r", "lowerarm_r", "hand_r"],
];

/// What sitting did to the pose ([`StanceReport::seat`]), in metres and degrees at the
/// character's size.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SeatReport {
    /// How far the pelvis came down.
    pub hips_drop_m: f32,
    /// How far each knee is ahead of its hip, in the order of the roles' legs: the thigh
    /// lies forward.
    pub knees_ahead_m: Vec<f32>,
    /// The top of the head over the entity's base, as the pose ends: a cab's roof is above
    /// it or the head is through it.
    pub head_top_m: f32,
    /// Each hand's distance from where it was asked, left first; empty without arms.
    pub hands_miss_m: Vec<f32>,
}

impl Skeleton {
    /// The seated pose for `motion`: nothing when the host does not seat it
    /// ([`Seat::None`]), and `false`. Otherwise the pelvis comes down over the feet the
    /// stance planted and the legs fold under it, the hands go where the seat asks, and what
    /// was done is in `drawn.report.seat`. A body without legs is left as it is: nothing to
    /// sit on.
    pub fn sits(&self, drawn: &mut StancePose, motion: &Motion) -> bool {
        let m = motion.sane();
        drawn.report.seat = None;
        if m.seat == Seat::None {
            return false;
        }
        let (height, scale) = self.scale_for(m.height_m);
        if !(scale.is_finite() && scale > 1e-6) {
            return false;
        }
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
        if legs.is_empty() {
            return false;
        }
        let globals = self.rig.space(&drawn.pose.locals);
        let rest = self.rig.rest_space();
        // How far the pelvis comes down: the least that puts every hip over its ankle at the
        // share of its shin, so that no shin is stretched.
        let mut asked = f32::INFINITY;
        for leg in &legs {
            let (hip, ankle) = (origin(&globals, leg[0]), origin(&globals, leg[2]));
            let shin = (origin(&rest, leg[2]) - origin(&rest, leg[1])).length();
            if hip.is_finite() && ankle.is_finite() && shin.is_finite() && shin > 1e-6 {
                asked = asked.min(hip.y - ankle.y - HIPS_OVER_ANKLE * shin);
            }
        }
        let drop = if asked.is_finite() {
            asked.clamp(0.0, SIT_DROP_MAX_M / scale)
        } else {
            0.0
        };
        if drop <= 0.0 {
            return false;
        }
        // The knee bends towards the hips' forward; the feet stand ahead of the hips on the
        // base, each by its thigh and by the lean of its shin.
        let (forward, ahead) = self
            .node(self.roles.hips)
            .map_or((Vec3::NEG_Z, Vec3::NEG_Z), |h| {
                let f = matrix(&globals, h).transform_vector3(Vec3::NEG_Z);
                let flat = Vec3::new(f.x, 0.0, f.z);
                let flat = if flat.length() > 1e-6 {
                    flat.normalize()
                } else {
                    Vec3::NEG_Z
                };
                (f, flat)
            });
        for leg in &legs {
            let ankle = origin(&globals, leg[2]);
            let thigh = (origin(&rest, leg[1]) - origin(&rest, leg[0])).length();
            let shin = (origin(&rest, leg[2]) - origin(&rest, leg[1])).length();
            if ankle.is_finite() && thigh.is_finite() && shin.is_finite() {
                let planted = ankle + ahead * (thigh + shin * SHIN_TILT_DEG.to_radians().psin());
                self.plant_leg(
                    *leg,
                    -drop,
                    forward,
                    planted,
                    &mut drawn.pose.locals,
                    &globals,
                );
            }
        }
        // The fit carries the drop, so the joints are written without it.
        drawn.fit = Mat4::from_translation(Vec3::new(0.0, -drop * scale, 0.0)) * drawn.fit;
        let globals = self.rig.space(&drawn.pose.locals);
        let down = Vec3::new(0.0, -drop, 0.0);
        let hips = self
            .node(self.roles.hips)
            .map_or(Vec3::ZERO, |h| origin(&globals, h) + down);
        let knees: Vec<Vec3> = legs
            .iter()
            .map(|leg| origin(&globals, leg[1]) + down)
            .collect();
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
        let mut hands_miss_m = Vec::with_capacity(arms.len());
        for (i, [upper, lower, hand]) in arms.iter().enumerate() {
            let side = if i == 0 { -1.0 } else { 1.0 };
            let target = match m.seat {
                Seat::Wheel => {
                    hips + Vec3::new(
                        side * GRIP_ASIDE_SHARE * WHEEL_RADIUS_M,
                        WHEEL_ABOVE_M + GRIP_UP_SHARE * WHEEL_RADIUS_M,
                        -(WHEEL_AHEAD_M - GRIP_BACK_M),
                    ) / scale
                }
                Seat::Lap => knees.get(i).map_or(hips, |knee| {
                    knee + Vec3::new(side * THIGH_REST_M[0], THIGH_REST_M[1], THIGH_REST_M[2])
                        / scale
                }),
                // `Seat::None` came back above.
                Seat::None => break,
            };
            hands_miss_m.push(self.reach_arm(
                [*upper, *lower, *hand],
                target,
                Vec3::new(side * 0.4, -1.0, 0.3),
                down,
                &mut drawn.pose.locals,
                &globals,
            ));
        }
        let mut seat = SeatReport {
            hips_drop_m: drop * scale,
            knees_ahead_m: Vec::with_capacity(legs.len()),
            head_top_m: 0.0,
            hands_miss_m,
        };
        // The thigh lies forward: each knee lies ahead of its hip, along the hips' forward.
        let ahead_of = self.node(self.roles.hips).map_or(Vec3::NEG_Z, |h| {
            matrix(&self.rig.space(&drawn.pose.locals), h).transform_vector3(Vec3::NEG_Z)
        });
        let globals = self.rig.space(&drawn.pose.locals);
        for (i, leg) in legs.iter().enumerate() {
            let hip = origin(&globals, leg[0]) + down;
            let ahead = knees.get(i).map_or(0.0, |knee| ahead_of.dot(*knee - hip));
            seat.knees_ahead_m.push(if ahead.is_finite() {
                ahead * scale
            } else {
                0.0
            });
        }
        if let Some(top) = drawn.head_top(self)
            && top.y.is_finite()
        {
            seat.head_top_m = top.y;
        }
        drawn.report.seat = Some(seat);
        // The body came down: the head's and the eye's misses are taken again on the pose as
        // it ends.
        let globals = self.rig.space(&drawn.pose.locals);
        let joints = self.joints();
        let (head_miss_m, eye_miss_m) = self.misses(&globals, drawn.fit, scale, height, joints, &m);
        drawn.report.head_miss_m = head_miss_m;
        drawn.report.eye_miss_m = eye_miss_m;
        true
    }

    /// Solves one arm (`[shoulder, elbow, wrist]`, its nodes) so that the wrist lands on
    /// `target`, as far as its bones reach ([`REACH_SHARE`]), the elbow bent towards `pole`;
    /// both in the space the legs were solved in: the rig's moved down by `down` (model
    /// units). The hand keeps the turn its clip gave it. Writes the solution into `locals`
    /// without `down` (the fit carries it): how far the wrist then is from `target`, in the
    /// model's units (the caller scales it). An arm that cannot be solved stays where it was.
    fn reach_arm(
        &self,
        arm: [usize; 3],
        target: Vec3,
        pole: Vec3,
        down: Vec3,
        locals: &mut [crate::keyframes::Trs],
        globals: &[Mat4],
    ) -> f32 {
        let [upper, lower, hand] = arm;
        let (shoulder, elbow, wrist) = (
            origin(globals, upper) + down,
            origin(globals, lower) + down,
            origin(globals, hand) + down,
        );
        let lengths = ((elbow - shoulder).length(), (wrist - elbow).length());
        if !(lengths.0.is_finite() && lengths.1.is_finite() && lengths.0 > 1e-6 && lengths.1 > 1e-6)
            || !target.is_finite()
        {
            return (wrist - target).length();
        }
        // As far as the bones reach, and no further than they are nearly straight.
        let want = target - shoulder;
        let reach = REACH_SHARE * (lengths.0 + lengths.1);
        let target = if want.length() > reach {
            shoulder + want.normalize_or_zero() * reach
        } else {
            target
        };
        let Some(solved) = two_bone(
            shoulder,
            elbow,
            wrist,
            target,
            pole,
            rotation_of(matrix(globals, upper)),
        ) else {
            return (wrist - target).length();
        };
        let hand_rot = rotation_of(matrix(globals, hand));
        let above = self
            .rig
            .parents
            .get(upper)
            .copied()
            .flatten()
            .and_then(|p| globals.get(p).copied())
            .unwrap_or(Mat4::IDENTITY);
        let upper_at = Mat4::from_rotation_translation(solved.upper, shoulder - down);
        let lower_at = Mat4::from_rotation_translation(solved.lower, solved.knee - down);
        let hand_at = Mat4::from_rotation_translation(hand_rot, solved.reached - down);
        for (node, at) in [
            (upper, above.inverse() * upper_at),
            (lower, upper_at.inverse() * lower_at),
            (hand, lower_at.inverse() * hand_at),
        ] {
            if let Some(slot) = locals.get_mut(node) {
                *slot = matrix_to_trs(at);
            }
        }
        (solved.reached - target).length()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seat_is_none_by_default_and_the_numbers_are_sane() {
        assert_eq!(Seat::default(), Seat::None);
        let between = |x: f32, from: f32, to: f32| (from..to).contains(&x);
        assert!(between(HIPS_OVER_ANKLE, 0.5, 1.0));
        assert!(between(SIT_DROP_MAX_M, 0.3, 1.0));
        assert!(
            between(WHEEL_AHEAD_M / WHEEL_RADIUS_M, 2.0, 10.0),
            "the wheel clears the body"
        );
        assert!(between(GRIP_ASIDE_SHARE, 0.0, 1.0));
        assert!(between(GRIP_UP_SHARE, 0.0, 1.0));
        assert!(between(REACH_SHARE, 0.5, 1.0));
        assert!(between(SHIN_TILT_DEG, 0.0, 30.0), "the shin leans a little");
    }
}
