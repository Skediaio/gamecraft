//! The viewer's own body on its way between two stances (`docs/design/held-weapon.md`, *The
//! body in the first person*).
//!
//! The camera of the first person is the simulation's eye, which goes down and up with the
//! posture from tick to tick. A locomotion clip is made for one notch of the ladder and stands
//! at that height ([`Skeleton::in_posture`]): it takes over when the posture passes the middle
//! between two stances, and then over a crossfade. Until then the body stands where it was
//! while the eye is already down in its chest. [`Skeleton::follow_eye`] moves the body by what
//! the posture is off the one its clips were made for ([`MadeFor`]), so the eye keeps the place
//! over the body it has once a stance is reached, and folds the legs back to where the clip put
//! the feet. In a stance its clips were made for nothing moves, to the bit; and as it follows
//! from the posture and the clips alone, a window and a still, a change broken off and one
//! straight after another are all the same case.
//!
//! The simulation's eye stands over the character's own place; the head of a clip may be ahead
//! of it (0.4 m in a crouch), and then a look down goes into the own chest. So as the look goes
//! down, [`Skeleton::under_eye`] moves the body level until its own eye is where the view looks
//! from, which is where a head is: what is then seen of the body is what a person sees.

use crate::hold::VIEW_EYE_MAX_M;
use crate::locomotion::MadeFor;
use crate::pose::{Motion, Skeleton, StancePose, matrix, origin};
use glam::{Mat4, Vec3};

/// A body this near to its eye's place is left alone, metres.
const FOLLOWS_FROM_M: f32 = 1e-4;

/// How far down the look goes, degrees, until the body stands wholly under its eye
/// ([`Skeleton::under_eye`]); level, it stands where its clip has it. Sooner than this the
/// support hand of a crouch does not reach the weapon.
pub const UNDER_EYE_DEG: f32 = 40.0;

/// The share of its bones' length a leg is stretched to at most.
const STRAIGHT: f32 = 0.999;

impl Skeleton {
    /// Moves the viewer's own body, `drawn` by its locomotion from clips made for `made_for`,
    /// along with the simulation's eye in `motion`: up or down by the eye's own height and
    /// ahead by its reach, of which a body that lies reaches `lying_reach_m` (metres, the
    /// simulation's). The fit carries the move, and the legs are solved back to where their
    /// ankles were. A foot stays at its height over the ground: a leg too short to reach its
    /// ankle's place from the hip as it is now (the bent legs of a crouch as the body rises)
    /// draws the foot in over the ground, and a body no leg can hold up that high rises less.
    /// How far the body moved, metres at the character's size; 0, and nothing
    /// touched, when it is where its clips were made for.
    pub fn follow_eye(
        &self,
        drawn: &mut StancePose,
        motion: &Motion,
        made_for: MadeFor,
        lying_reach_m: f32,
    ) -> f32 {
        let m = motion.sane();
        let (_, scale) = self.scale_for(m.height_m);
        let hips = self.node(self.roles.hips);
        let globals = self.rig.space(&drawn.pose.locals);
        let shift = Vec3::new(
            0.0,
            (m.upright - made_for.upright) * m.eye_height_m,
            // A lying body's eyes are at the reach already, by how far its pelvis lies.
            made_for.short * lying_reach_m - made_for.stands * m.reach_m,
        ) + made_for.off * scale;
        let shift = shift - Vec3::Y * self.too_high(&globals, shift / scale) * scale;
        let moved = shift.length();
        if !(moved.is_finite() && moved > FOLLOWS_FROM_M && scale.is_finite() && scale > 1e-3) {
            return 0.0;
        }
        let up = shift / scale;
        let mut locals = drawn.pose.locals.clone();
        let pole = hips.map_or(Vec3::NEG_Z, |h| {
            matrix(&globals, h).transform_vector3(Vec3::NEG_Z)
        });
        for leg in &self.roles.legs {
            let (Some(hip), Some(knee), Some(foot)) = (
                self.node(Some(leg.hip)),
                self.node(Some(leg.knee)),
                self.node(Some(leg.foot)),
            ) else {
                continue;
            };
            let planted = in_reach(&globals, [hip, knee, foot], up);
            self.plant_leg_by([hip, knee, foot], up, pole, planted, &mut locals, &globals);
        }
        if !self.rig.space(&locals).iter().all(|m| m.is_finite()) {
            return 0.0;
        }
        drawn.pose.locals = locals;
        drawn.fit = Mat4::from_translation(shift) * drawn.fit;
        moved
    }

    /// Moves the viewer's own body, `drawn` as its stance has it, level until its own eye (the
    /// one its pose has, whichever clip that is of) is over or under the simulation's eye in
    /// `motion`, by how far down the view looks (`look_pitch_deg`, up positive: the aim's pitch
    /// and the head's together): not at all level or up, wholly from [`UNDER_EYE_DEG`]
    /// down, smoothly between. How far it moved, metres at the character's size.
    pub fn under_eye(&self, drawn: &mut StancePose, motion: &Motion, look_pitch_deg: f32) -> f32 {
        let m = motion.sane();
        let down = (-look_pitch_deg / UNDER_EYE_DEG).clamp(0.0, 1.0);
        let share = down * down * (3.0 - 2.0 * down);
        let Some(eye) = self.node(self.roles.eye).filter(|_| share > 0.0) else {
            return 0.0;
        };
        let own = origin(&self.rig.space(&drawn.pose.locals), eye);
        let off = m.eye() - drawn.fit.transform_point3(own);
        let shift = Vec3::new(off.x, 0.0, off.z).clamp_length_max(VIEW_EYE_MAX_M as f32) * share;
        if !shift.is_finite() {
            return 0.0;
        }
        drawn.fit = Mat4::from_translation(shift) * drawn.fit;
        shift.length()
    }

    /// How much too high the shift `up` (the skeleton's units) has the hips for the straightest
    /// leg over an ankle that stays at its height; 0 when both legs reach.
    fn too_high(&self, globals: &[Mat4], up: Vec3) -> f32 {
        self.roles
            .legs
            .iter()
            .filter_map(|leg| {
                let joints = [
                    self.node(Some(leg.hip))?,
                    self.node(Some(leg.knee))?,
                    self.node(Some(leg.foot))?,
                ];
                let (hip, foot) = (joints[0], joints[2]);
                let height = origin(globals, hip).y + up.y - origin(globals, foot).y;
                Some((height - reach_of(globals, joints)).clamp(0.0, up.y.max(0.0)))
            })
            .fold(0.0, f32::max)
    }
}

/// How far a leg (`[hip, knee, ankle]`, its nodes) reaches, as good as straight.
fn reach_of(globals: &[Mat4], [hip, knee, foot]: [usize; 3]) -> f32 {
    let knee = origin(globals, knee);
    let bones = (knee - origin(globals, hip)).length() + (origin(globals, foot) - knee).length();
    bones * STRAIGHT
}

/// Where the ankle of a leg goes when its body is shifted by `up`: where it is, or at that
/// height as far towards the hip as the leg needs to reach it.
fn in_reach(globals: &[Mat4], leg: [usize; 3], up: Vec3) -> Vec3 {
    let (hip, ankle) = (origin(globals, leg[0]) + up, origin(globals, leg[2]));
    let reach = reach_of(globals, leg);
    let out = Vec3::new(ankle.x - hip.x, 0.0, ankle.z - hip.z);
    let down = ankle.y - hip.y;
    let far = (reach * reach - down * down).max(0.0).sqrt();
    if out.length() <= far || !out.is_finite() {
        return ankle;
    }
    Vec3::new(hip.x, ankle.y, hip.z) + out.normalize_or_zero() * far
}
