//! A character dragging a body that is down by its shoulders
//! (`docs/design/physics.md`, *Dragging a body*; 2026-12-29).
//!
//! The simulation keeps the body's shoulders at a point ahead of the holder, in its own
//! frame ([`gamecraft_sim::Dragging`]: the two shoulders and the middle between them), and
//! the holder faces the body and walks backwards. Over the locomotion clip the legs play,
//! [`Skeleton::drags`] poses the rest from the skeleton alone, with no asset of its own:
//!
//! - the knees bend and the pelvis drops [`DRAG_CROUCH_M`], the feet staying where the clip
//!   planted them: the holder squats over the body;
//! - the trunk folds forward by [`DRAG_BEND_DEG`] about the waist, towards the body it
//!   backs away from, so its shoulders come down over its hands on the body's shoulders;
//! - the head comes back up a little from the fold, so it looks at the body and not into
//!   the ground;
//! - each wrist goes onto one shoulder of the body where the simulation has it, the palms
//!   down on it, the fingers forward (towards the body), the elbows bent and turned out; a
//!   hand that cannot reach stops as far as its bones go ([`crate::seated::REACH_SHARE`]),
//!   and the miss is in the report ([`StanceReport::drag`]).
//!
//! The pose is blended in and out over [`crate::carry::FADE_S`] as the drag begins and ends,
//! so nothing snaps. Like the carry pose, this is `f32` `glam` on plain numbers: nothing is
//! hashed and nothing reaches the simulation.

use crate::carry::{CarryReport, hand_at_rest, hand_turn};
use crate::keyframes::Trs;
use crate::pose::{
    Motion, Skeleton, StancePose, blend_trs, matrix, origin, rotate_node, rotation_of,
};
use crate::seated::ARMS;
use gamecraft_sim::Dragging;
use glam::{Mat4, Quat, Vec3};

/// How far the trunk of a holder folds forward about the waist, degrees, towards the body
/// it backs away from: its shoulders come down and forward over its hands, which lie on a
/// body's shoulders 0.55 m ahead of its middle and 0.1 to 0.5 m over the ground (measured on
/// the engine's mannequin in the `drag_picture` test).
pub const DRAG_BEND_DEG: f32 = 65.0;
/// How far the head of a holder comes back up from the fold, degrees, to look at the body
/// and not into the ground: a share of the fold.
pub const DRAG_HEAD_LIFT_SHARE: f32 = 0.6;
/// How far the pelvis of a holder drops while it drags, metres, its knees bending and its
/// feet staying where the clip planted them: it squats over the body, so its shoulders come
/// down over its hands (the mannequin's arms reach 0.56 m: with 0.25 its hands stayed 0.2 m
/// short of the body's shoulders).
pub const DRAG_CROUCH_M: f32 = 0.35;
/// The least a holder crouches, and the height of a dragged body's chest over its feet the
/// full crouch is for, metres ([`Sim::dragging`]'s point, flat ground: the chest of a lying
/// body at its capsule's radius).
pub const DRAG_CROUCH_MIN_M: f32 = 0.15;
pub const DRAG_CROUCH_FOR_M: f64 = 0.34;
/// How far the pelvis of a holder comes towards the body while it drops, metres: over its
/// toes, so its shoulders come forward to where the body's are (the trunk is short).
pub const DRAG_LEAN_M: f32 = 0.15;
/// How much further the pelvis of a holder comes down for a foot its leg cannot reach from
/// the crouch, metres at most: a stride downhill leaves the trailing foot nearly a leg's
/// length from the hip, and a leg stretched to its reach stands short of the ground (review
/// of 2026-12-30: 0.04 m over it). As the gait's feet do ([`Skeleton::feet_on`]), the pelvis
/// comes down as far as that leg needs; on level ground nothing is short and it does not
/// move.
pub const DRAG_SQUAT_MORE_M: f32 = 0.15;
/// How far nearer the holder the head joint of a dragged body is than its chest, metres (its
/// trunk lifted [`DRAGGED_LIFT_DEG`]; 0.37 measured on the engine's mannequin in the
/// `drag_picture` test), and how far a foot's toes reach before its ankle: a holder's
/// ankles stay behind that.
pub const DRAGGED_HEAD_NEAR_M: f64 = 0.37;
pub const DRAGGED_TOES_NEAR_M: f32 = 0.2;
/// How high the axis of a body dragged by its shoulders is over the ground, metres: the
/// joints of its pelvis and of its heels, which lie within 0.1 m of the ground, its back on
/// the ground. A body on its side is drawn with
/// its axis at its capsule's radius (0.3 m), which leaves its pelvis and its heels in the
/// air.
pub const DRAGGED_AXIS_M: f64 = 0.095;
/// How high the chest of a dragged body is lifted off the ground, degrees about the waist:
/// held by the shoulders, its trunk comes up while its pelvis, thighs and heels stay down:
/// its shoulders then 0.34 m over the ground, where the
/// simulation puts them for the holder's hands ([`gamecraft_sim::Sim::drag`]: the chest of
/// a lying body at its capsule's radius).
pub const DRAGGED_LIFT_DEG: f32 = 35.0;
/// How far out from its hip a dragged body's hand comes to rest, metres, and how far behind
/// the middle of its hip (the model's +Z is the body's back, the ground once it lies on it):
/// as far as its arm reaches towards there, the palm up.
pub const DRAGGED_HAND_OUT_M: f32 = 0.22;
pub const DRAGGED_HAND_BACK_M: f32 = 0.15;
/// How far a dragged body's feet point (the toes towards the ground, along the body) and
/// turn out, degrees: a foot at rest stands on its heel with its toes to the sky.
pub const DRAGGED_POINT_DEG: f32 = 75.0;
pub const DRAGGED_TOES_OUT_DEG: f32 = 20.0;
/// How far the head of a dragged body turns to one side, degrees, where it lies.
pub const DRAGGED_HEAD_TURN_DEG: f32 = 20.0;

/// What dragging did: as [`CarryReport`], each hand that went to the body's shoulders.
pub type DragReport = CarryReport;

impl Skeleton {
    /// The drag pose over `drawn`: the trunk folds back and both wrists go onto the two
    /// shoulders `dragging` names, in the character's frame, as far as their bones reach,
    /// with the palms on them; the pose is `weight` of the way there (0: the clip's pose
    /// untouched, 1: on the body). Nothing when the rig has no arms, when the numbers are
    /// not finite or when the fit is not, and `false`; the legs are solved again only to
    /// keep the feet planted while the pelvis drops, each ankle on the ground under it that
    /// `ground` names (as [`crate::foot_ik`] handed it over, in the axes of the facing;
    /// without it, on the lowest ankle of the clip's pose) and behind the body's head. What
    /// it did is in `drawn.report.drag`.
    pub fn drags(
        &self,
        drawn: &mut StancePose,
        dragging: &Dragging,
        weight: f32,
        motion: &Motion,
        ground: Option<&crate::foot_ik::FootGround>,
    ) -> bool {
        let m = motion.sane();
        drawn.report.drag = None;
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
        // The two shoulders in the rig's space, as the fit takes them.
        let shoulders: Vec<Vec3> = dragging
            .shoulders
            .iter()
            .map(|p| to_model.transform_point3(Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32)))
            .collect();
        if !shoulders.iter().all(|s| s.is_finite()) {
            return false;
        }
        // The character's up and forward in the rig's space: the palm faces down onto the
        // body (-Y) and the fingers point forward over it (the character's -Z).
        let up = to_model.transform_vector3(Vec3::Y).normalize_or(Vec3::Y);
        let forward = to_model
            .transform_vector3(Vec3::NEG_Z)
            .normalize_or(Vec3::NEG_Z);
        if !(up.is_finite() && forward.is_finite()) {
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
        // The fold forward about the waist, over the clip's pose: as the slump folds a body
        // in a seat forward, this folds a standing holder forward, towards the body ahead of
        // it (a turn about the right axis by a positive angle carries the up towards +Z, the
        // back, so the fold forward is the negative angle).
        let (Some(hips), Some(chest)) = (self.roles.hips, self.roles.chest) else {
            return false;
        };
        let spine = self.chain_under(hips, chest);
        let waist = spine
            .get(spine.len() / 2)
            .copied()
            .or(Some(chest))
            .and_then(|joint| self.node(Some(joint)));
        let Some(waist) = waist else {
            return false;
        };
        let mut locals = drawn.pose.locals.clone();
        let mut globals = self.rig.space(&locals);
        // The knees bend and the pelvis drops, so the holder's shoulders come down over the
        // body (a man who drags a body squats over it): the hips go down by
        // [`DRAG_CROUCH_M`] and each leg is solved again from its hip to the ankle where the
        // clip planted it, the knee forwards.
        if let Some(hips_node) = self.node(Some(hips)) {
            // The pelvis also comes towards the body a little, over the toes: the trunk is
            // short, and the shoulders must come down and forward to where the body's are.
            // The crouch is for a body's chest at `DRAG_CROUCH_FOR_M` over the holder's feet
            // (a body on flat ground); a chest higher than that, on a slope where the holder
            // stands below it, is met with less of it, never under `DRAG_CROUCH_MIN_M`, so
            // the arm reaches with its elbow open and does not fold.
            let crouch = (f64::from(DRAG_CROUCH_M)
                - (dragging.point[1] - DRAG_CROUCH_FOR_M).max(0.0))
            .clamp(f64::from(DRAG_CROUCH_MIN_M), f64::from(DRAG_CROUCH_M))
                as f32;
            let drop =
                to_model.transform_vector3(Vec3::new(0.0, -crouch * weight, -DRAG_LEAN_M * weight));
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
            // The ankles stay where the clip put them along the ground, and come down to the
            // ground: the foot the step had in the air stands flat too (a holder that squats
            // shuffles, it does not stride). And they stay behind the body's head: the head
            // joint is [`DRAGGED_HEAD_NEAR_M`] nearer the holder than the chest is, and a
            // foot's toes reach [`DRAGGED_TOES_NEAR_M`] before its ankle, so a stride that
            // put a foot beside the head (the head in the holder's knee) is shortened. All
            // of it in metres over the entity's
            // position, where the ground is given, and back to the rig's space through the
            // fit: the fit may carry a shift, the pelvis's drop that [`Self::feet_on`] leaves
            // in it on ground that is not level under the feet, so the rig's origin is not
            // the entity's (until 2026-12-30 the ground was read as if it were, and on a
            // slope the feet stood that drop under it, seen in the stills of 00:10).
            let most_ahead = (-dragging.point[2]
                - DRAGGED_HEAD_NEAR_M
                - f64::from(DRAGGED_TOES_NEAR_M))
            .max(0.0) as f32;
            let rest = self.rig.rest_space();
            let in_metres = |at: Vec3| drawn.fit.transform_point3(at);
            let lowest = legs
                .iter()
                .map(|leg| in_metres(origin(&globals, leg[2])).y)
                .fold(f32::INFINITY, f32::min);
            let ankles: Vec<(usize, Vec3)> = legs
                .iter()
                .enumerate()
                .map(|(i, leg)| {
                    let at = in_metres(origin(&globals, leg[2]));
                    let z = if most_ahead.is_finite() {
                        at.z.max(-most_ahead)
                    } else {
                        at.z
                    };
                    // The ground under this foot as the host found it, over the entity's
                    // position, in metres, under the foot's
                    // own ankle: the ankle stands as high over the ground as it does at rest
                    // (0.08 m on the mannequin), so the sole rests on the ground (the ankle
                    // itself on the ground puts the foot under it, and the shins end in
                    // points). Without
                    // the ground, the lowest ankle of the clip's pose stands for it (level
                    // ground).
                    let y = ground
                        .and_then(|g| g.feet.get(i))
                        .and_then(|g| g.as_ref())
                        .map(|g| g.height_m + origin(&rest, leg[2]).y * scale)
                        .filter(|y| y.is_finite())
                        .unwrap_or(lowest);
                    (leg[2], to_model.transform_point3(Vec3::new(at.x, y, z)))
                })
                .collect();
            if let Some(local) = locals.get_mut(hips_node)
                && drop.is_finite()
            {
                let moved = Vec3::from(local.translation) + drop;
                local.translation = moved.to_array();
            }
            globals = self.rig.space(&locals);
            // A foot further from its hip than the leg reaches brings the pelvis down by
            // what that leg is short, as far as [`DRAG_SQUAT_MORE_M`]: the hip comes down
            // along the leg's line by the share of it that is vertical, so twice is enough
            // to arrive.
            for _ in 0..2 {
                let short = legs
                    .iter()
                    .filter_map(|leg| {
                        let planted = ankles.iter().find(|(a, _)| *a == leg[2])?.1;
                        let hip = origin(&globals, leg[0]);
                        let reach = crate::seated::REACH_SHARE
                            * ((origin(&globals, leg[1]) - hip).length()
                                + (origin(&globals, leg[2]) - origin(&globals, leg[1])).length());
                        let want = planted - hip;
                        let (d, up) = (want.length(), -want.y);
                        (d > reach && up > 1e-3 && d.is_finite() && up.is_finite())
                            .then(|| (d - reach) * d / up)
                    })
                    .fold(0.0_f32, f32::max);
                if short <= 1e-4 || !short.is_finite() {
                    break;
                }
                let by = short.min(DRAG_SQUAT_MORE_M / scale);
                if let Some(local) = locals.get_mut(hips_node)
                    && by.is_finite()
                {
                    let mut moved = Vec3::from(local.translation);
                    moved.y -= by;
                    local.translation = moved.to_array();
                }
                globals = self.rig.space(&locals);
            }
            for (i, leg) in legs.iter().enumerate() {
                let [hip, knee, ankle] = *leg;
                let Some((_, planted)) = ankles.iter().find(|(a, _)| *a == ankle) else {
                    continue;
                };
                let hip_at = origin(&globals, hip);
                let side = if hip_at.x >= 0.0 { 1.0 } else { -1.0 };
                // The foot stands as it does at rest, its sole on the ground: not on its
                // toes, as the step had it, and after the leg's solve it takes the ground's
                // plane under it (on a slope a level foot digs its toes or its heel in).
                let foot = ground
                    .and_then(|g| g.feet.get(i))
                    .and_then(|g| g.as_ref())
                    .map(|g| Vec3::from_array(g.normal))
                    .filter(|n| n.is_finite() && n.length_squared() > 1e-6)
                    .map(|n| Quat::from_rotation_arc(Vec3::Y, n.normalize()))
                    .unwrap_or(Quat::IDENTITY);
                self.reach_arm(
                    [hip, knee, ankle],
                    *planted,
                    Vec3::new(0.6 * side, 0.2, -1.0),
                    Vec3::ZERO,
                    rest.get(ankle).copied().map(|m| foot * rotation_of(m)),
                    &mut locals,
                    &globals,
                );
            }
            globals = self.rig.space(&locals);
        }
        let hips_node = self.node(Some(hips));
        let trunk_up =
            hips_node.map_or(Vec3::Y, |h| matrix(&globals, h).transform_vector3(Vec3::Y));
        let trunk_forward = hips_node.map_or(Vec3::NEG_Z, |h| {
            matrix(&globals, h).transform_vector3(Vec3::NEG_Z)
        });
        let right = trunk_forward
            .normalize_or(Vec3::NEG_Z)
            .cross(trunk_up.normalize_or(Vec3::Y));
        let right = if right.length_squared() > 1e-8 {
            right.normalize()
        } else {
            Vec3::X
        };
        let pivot = origin(&globals, waist);
        let turn = Quat::from_axis_angle(right, (-DRAG_BEND_DEG * weight).to_radians());
        if !rotate_node(&self.rig, &mut locals, &globals, waist, pivot, turn) {
            return false;
        }
        globals = self.rig.space(&locals);
        // The head comes back up from the fold, to look at the body: the fold's reverse
        // about the top of the neck, by its share.
        if let Some(neck) = self.node(self.roles.chest)
            && let Some(head) = self.node(self.roles.head)
            && head != neck
        {
            let head_up = matrix(&globals, head).transform_vector3(Vec3::Y);
            let head_forward = matrix(&globals, head).transform_vector3(Vec3::NEG_Z);
            let right = head_forward.cross(head_up);
            let right = if right.length_squared() > 1e-8 {
                right.normalize()
            } else {
                Vec3::X
            };
            // The head comes back up out of the fold: the fold's other way.
            let lift = Quat::from_axis_angle(
                right,
                (DRAG_BEND_DEG * DRAG_HEAD_LIFT_SHARE * weight).to_radians(),
            );
            rotate_node(
                &self.rig,
                &mut locals,
                &globals,
                head,
                origin(&globals, head),
                lift,
            );
            globals = self.rig.space(&locals);
        }
        // The hands: each wrist onto a shoulder of the body, the palm down on it.
        let nodes_before: Vec<Vec<Trs>> = arms
            .iter()
            .map(|arm| {
                arm.iter()
                    .filter_map(|n| drawn.pose.locals.get(*n).copied())
                    .collect()
            })
            .collect();
        let rest = self.rig.rest_space();
        let mut report = DragReport {
            style: gamecraft_world::CarryStyle::TwoHands,
            weight,
            hands_miss_m: Vec::with_capacity(arms.len()),
            hands_at: Vec::with_capacity(arms.len()),
        };
        for (i, arm) in arms.iter().enumerate() {
            let Some(at) = shoulders
                .get(i)
                .copied()
                .or_else(|| shoulders.first().copied())
            else {
                continue;
            };
            // The wrist a palm's thickness above the shoulder: the palm lies on it, the
            // fingers forward over the body (the character's -Z).
            let wrist = at + up * 0.04;
            let turn = hand_at_rest(self, *arm, i == 0, &rest)
                .and_then(|frame| hand_turn(frame, -up, -forward));
            let miss = self.reach_arm(
                *arm,
                wrist,
                Vec3::new(if i == 0 { -0.8 } else { 0.8 }, -0.2, -0.4),
                Vec3::ZERO,
                turn,
                &mut locals,
                &globals,
            );
            report
                .hands_miss_m
                .push(if miss.is_finite() { miss * scale } else { 0.0 });
            if weight < 1.0
                && let Some(before) = nodes_before.get(i)
            {
                for (node, was) in arm.iter().zip(before) {
                    if let Some(slot) = locals.get_mut(*node) {
                        *slot = blend_trs(was, slot, weight);
                    }
                }
            }
            if let Some(hand) = arm.last().copied() {
                let globals = self.rig.space(&locals);
                report.hands_at.push(
                    drawn
                        .fit
                        .transform_point3(origin(&globals, hand))
                        .to_array(),
                );
            }
        }
        if report.hands_miss_m.is_empty() {
            return false;
        }
        drawn.pose.locals = locals;
        drawn.report.drag = Some(report);
        true
    }
    /// The pose of a body dragged by its shoulders, over `drawn`: limp, on its back. The rest
    /// pose (the legs straight, the arms beside the body) under the instance that lays it on
    /// its back ([`crate::renderer::lying_back`]), its trunk lifted [`DRAGGED_LIFT_DEG`]
    /// about the waist towards its face, which is up: the chest comes off the ground under
    /// the holder's hands while its pelvis, thighs and heels stay on it; each hand comes to
    /// rest beside its hip as far as its arm reaches, the palm up; the feet point and turn
    /// their toes out a little; the head turns a little to one side. The fit loses the shift
    /// a clip that lies may have had: the feet are at the entity's position, as the
    /// simulation has them. What a clip, the stance or the breath posed is let go: no clip
    /// of a body's own poses it on its back, and the prone pose turned onto its back has
    /// its legs in the air. `false` when the rig has
    /// no waist or the fit is not a number, and nothing changed.
    pub fn dragged_body(&self, drawn: &mut StancePose) -> bool {
        let (Some(hips), Some(chest)) = (self.roles.hips, self.roles.chest) else {
            return false;
        };
        let spine = self.chain_under(hips, chest);
        let waist = spine
            .get(spine.len() / 2)
            .copied()
            .or(Some(chest))
            .and_then(|joint| self.node(Some(joint)));
        let (Some(waist), Some(hips_node)) = (waist, self.node(Some(hips))) else {
            return false;
        };
        if !drawn.fit.is_finite() {
            return false;
        }
        let mut locals = self.rig.rest.clone();
        let globals = self.rig.space(&locals);
        // About the body's own right (the line through its shoulders): the trunk turns
        // towards its face (-Z of the model), which is up once the body lies on its back.
        let pivot = origin(&globals, waist);
        let lift = Quat::from_axis_angle(Vec3::X, -DRAGGED_LIFT_DEG.to_radians());
        if !rotate_node(&self.rig, &mut locals, &globals, waist, pivot, lift) {
            return false;
        }
        let globals = self.rig.space(&locals);
        // Each hand beside its hip, the palm up: the back of the hand on the ground.
        let rest = self.rig.rest_space();
        let hips_at = origin(&globals, hips_node);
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
        for (i, arm) in arms.iter().enumerate() {
            let shoulder = origin(&globals, arm[0]);
            let side = if shoulder.x >= 0.0 { 1.0 } else { -1.0 };
            let beside = Vec3::new(
                hips_at.x + side * DRAGGED_HAND_OUT_M,
                hips_at.y - 0.05,
                DRAGGED_HAND_BACK_M,
            );
            let fingers = (beside - shoulder).normalize_or(Vec3::NEG_Y);
            let turn = hand_at_rest(self, *arm, i == 0, &rest)
                .and_then(|frame| hand_turn(frame, Vec3::NEG_Z, fingers));
            self.reach_arm(
                *arm,
                beside,
                Vec3::new(side, -0.2, 0.5),
                Vec3::ZERO,
                turn,
                &mut locals,
                &globals,
            );
        }
        let mut globals = self.rig.space(&locals);
        // The feet point, the toes out: the ankle stays where it is, the foot turns about it.
        for leg in self.roles.legs.iter() {
            let Some(foot) = self.node(Some(leg.foot)) else {
                continue;
            };
            let side = if origin(&globals, foot).x >= 0.0 {
                1.0
            } else {
                -1.0
            };
            let out = -side * DRAGGED_TOES_OUT_DEG;
            let turn = Quat::from_rotation_y(out.to_radians())
                * Quat::from_rotation_x(-DRAGGED_POINT_DEG.to_radians());
            rotate_node(
                &self.rig,
                &mut locals,
                &globals,
                foot,
                origin(&globals, foot),
                turn,
            );
        }
        globals = self.rig.space(&locals);
        // The head turns to one side, about its neck.
        if let Some(head) = self.node(self.roles.head) {
            rotate_node(
                &self.rig,
                &mut locals,
                &globals,
                head,
                origin(&globals, head),
                Quat::from_rotation_y(DRAGGED_HEAD_TURN_DEG.to_radians()),
            );
        }
        drawn.pose.locals = locals;
        let (scale, _, _) = drawn.fit.to_scale_rotation_translation();
        drawn.fit = Mat4::from_scale(scale);
        true
    }
}
