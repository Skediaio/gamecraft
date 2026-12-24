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

use crate::locomotion::MadeFor;
use crate::pose::{Motion, Skeleton, StancePose, matrix, origin};
use glam::{Mat4, Vec3};

/// A body this near to its eye's place is left alone, metres.
const FOLLOWS_FROM_M: f32 = 1e-4;

impl Skeleton {
    /// Moves the viewer's own body, `drawn` by its locomotion from clips made for `made_for`,
    /// along with the simulation's eye in `motion`: up or down by the eye's own height and
    /// ahead by its reach, of which a body that lies reaches `lying_reach_m` (metres, the
    /// simulation's). The fit carries the move, and the legs are solved back to where their
    /// ankles were. How far the body moved, metres at the character's size; 0, and nothing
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
            let planted = origin(&globals, foot);
            self.plant_leg_by([hip, knee, foot], up, pole, planted, &mut locals, &globals);
        }
        if !self.rig.space(&locals).iter().all(|m| m.is_finite()) {
            return 0.0;
        }
        drawn.pose.locals = locals;
        drawn.fit = Mat4::from_translation(shift) * drawn.fit;
        moved
    }
}
