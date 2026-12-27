//! Feet on uneven ground (M6, stage 7; `docs/design/animation.md`, *Feet on uneven ground*).
//!
//! A skinned character's clips put its feet on a flat plane at the model's origin. On a slope,
//! a step or a rock one foot floats and the other sinks. After the pose is taken (the stance
//! pose, or a locomotion clip under the posture, [`Skeleton::in_posture`]),
//! [`Skeleton::feet_on`] moves each foot onto the ground the host hands over as data
//! ([`FootGround`]): the ground height and normal under where the foot stood in the picture
//! before, found by the host with the engine's queries (`query.ground_height`, a ray down
//! through the terrain and the solids). The renderer never queries the simulation itself.
//!
//! Per leg, by the two-bone solver of the pose ([`crate::pose::two_bone`]):
//!
//! - the ankle goes to the ground's height under it, keeping the clip's own lift over its
//!   flat plane; the knee stays in the leg's plane (the pole is the clip's knee, the hips'
//!   forward where the clip's leg is straight);
//! - the knee keeps its own rotation through the solve: the shin is turned onto its target
//!   with no roll about itself, so the shin, drawn from the
//!   knee by the knee joint's rotation as the skin draws it, ends on the ankle however far the
//!   clip bent the knee (until 2026-12-17 it took the hip's rotation, and a bent leg drew its
//!   shin along its thigh);
//! - the foot is turned from level to the ground's normal, by at most [`FOOT_TILT_MAX_DEG`],
//!   on top of whatever roll the clip gives it (a heel strike keeps its roll, on the slope);
//! - the pelvis comes down by the larger drop of the feet, so that the foot on the lowest
//!   ground keeps the length its clip gave its leg and the other knee bends, never stretches;
//!   a leg never exceeds the length of its bones (the solver clamps, and the miss is in the
//!   report);
//! - the correction fades out while a foot is in its swing (the clip lifts it over
//!   [`SWING_LIFT_TO_M`]), is nothing in the air, for a prone body and for a foot the host
//!   found no ground under; a swing foot keeps the height its clip gave it.
//!
//! What was done is in the report the pose already gives ([`crate::pose::StanceReport`]):
//! per foot its offset, its turn and how much of the correction it took, and the pelvis drop.
//! Like the pose, this is `f32` `glam` with `libm` on plain numbers: the same inputs give the
//! same bits, nothing is hashed and nothing reaches the simulation.

use crate::locomotion::PRONE_BELOW;
use crate::pose::{
    Motion, POSE_CROUCH_UPRIGHT, Skeleton, StancePose, StanceReport, matrix, matrix_to_trs, origin,
    rotation_of, two_bone,
};
use gamecraft_math::Portable;
use glam::{Mat4, Quat, Vec3};

/// The most a foot is turned from level towards the ground's normal, degrees: on a steeper
/// slope the sole keeps pointing up the hill than the foot can bend.
pub const FOOT_TILT_MAX_DEG: f32 = 30.0;
/// A foot the clip lifts up to this far above its planted height, metres at the character's
/// size, is corrected in full; from here to [`SWING_LIFT_TO_M`] the correction fades out.
pub const SWING_LIFT_FROM_M: f32 = 0.03;
/// A foot the clip lifts this far above its planted height or more is in its swing: it keeps
/// the height and the roll its clip gave it, and only the pelvis drop moves it, as it moves
/// the whole body. The mannequin's walk lifts the ball of a foot 3 cm at a toe-off (the heel
/// rises to 45 degrees) and 5 to 8 cm in mid-swing, so a walking foot follows the ground
/// under it for most of its swing and keeps the clearance its clip gave it over that ground;
/// a foot lifted clear (a knee up, a jump) is left alone.
pub const SWING_LIFT_TO_M: f32 = 0.12;
/// The most the pelvis comes down for the feet, metres at the character's size: a foot over
/// a ledge further down is left as far as its leg reaches, and the miss is in the report.
pub const PELVIS_DROP_MAX_M: f32 = 0.35;
/// Ground further than this from the entity's plane, metres, is taken as this far: a host
/// may hand any number, and a leg cannot be asked to reach a cliff.
pub const GROUND_LIMIT_M: f32 = 1.0;
/// How far the clip's knee must lie off the line from the hip to the target, as a share of
/// the thigh, for the clip to say which side the knee bends to; a straighter leg bends its
/// knee towards the hips' forward.
pub const POLE_MIN_SHARE: f32 = 0.05;

/// The ground under a foot, as the host hands it over ([`crate::WorldRenderer::set_feet_ground`])
/// for where the foot stood in the picture before ([`crate::WorldRenderer::character_feet`]):
/// `height_m` is the ground's height over the entity's position (world y minus the entity's
/// y, metres), `normal` the unit outward normal of the ground there, world axes (Y up). Plain
/// numbers, for the picture only: never hashed, never fed back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundUnderFoot {
    /// The ground's height over the entity's position, metres.
    pub height_m: f32,
    /// The ground's unit outward normal, world axes.
    pub normal: [f32; 3],
}

impl GroundUnderFoot {
    /// The same ground made safe: a height that is not finite is no ground; one beyond
    /// [`GROUND_LIMIT_M`] is that far; a normal that is not finite or has no length is level;
    /// any other is at unit length. A normal upside down is taken as it is (the foot's turn
    /// is limited).
    pub(crate) fn sane(self) -> Option<GroundUnderFoot> {
        if !self.height_m.is_finite() {
            return None;
        }
        let n = Vec3::new(self.normal[0], self.normal[1], self.normal[2]);
        let len = n.length();
        let normal = if n.is_finite() && len.is_finite() && len > 1e-6 {
            (n / len).to_array()
        } else {
            [0.0, 1.0, 0.0]
        };
        Some(GroundUnderFoot {
            height_m: self.height_m.clamp(-GROUND_LIMIT_M, GROUND_LIMIT_M),
            normal,
        })
    }

    /// The ground a ray down met at world height `hit_y_m` with the outward normal `normal`
    /// (world axes), under a foot of an entity at `entity_y_m`: what the host hands over.
    pub fn under(hit_y_m: f64, normal: [f64; 3], entity_y_m: f64) -> GroundUnderFoot {
        GroundUnderFoot {
            height_m: (hit_y_m - entity_y_m) as f32,
            normal: [normal[0] as f32, normal[1] as f32, normal[2] as f32],
        }
    }

    /// This ground in the axes of a model that faces `yaw_deg`: its height stays (the model
    /// stands upright), its normal is turned by the facing ([`gamecraft_math::yaw_forward`]).
    /// A facing that is not finite turns nothing.
    pub fn in_axes_of(self, yaw_deg: f64) -> GroundUnderFoot {
        let mut out = self;
        if yaw_deg.is_finite() {
            let (s, c) = gamecraft_math::deg_to_rad(-yaw_deg).psin_cos();
            let (x, z) = (f64::from(self.normal[0]), f64::from(self.normal[2]));
            out.normal[0] = (x * c + z * s) as f32;
            out.normal[2] = (-x * s + z * c) as f32;
        }
        out
    }
}

/// The ground under a character's feet, as the host hands it in: one entry per leg of the
/// skeleton's roles ([`crate::pose::Roles::legs`], a canonical body's left first); `None`
/// where the host found no ground, and that foot stays where the clip put it. Shorter than
/// the legs, the legs beyond it stay too; longer, the extra is not read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FootGround {
    /// The ground under each leg's foot, in the order of the roles.
    pub feet: Vec<Option<GroundUnderFoot>>,
}

impl FootGround {
    /// Level ground at the entity's position under `feet` feet: nothing moves a body on it,
    /// to the bit.
    pub fn level(feet: usize) -> FootGround {
        FootGround {
            feet: vec![
                Some(GroundUnderFoot {
                    height_m: 0.0,
                    normal: [0.0, 1.0, 0.0],
                });
                feet
            ],
        }
    }

    /// The same ground in the axes of a model that faces `yaw_deg`
    /// ([`GroundUnderFoot::in_axes_of`]).
    pub fn in_axes_of(&self, yaw_deg: f64) -> FootGround {
        FootGround {
            feet: self
                .feet
                .iter()
                .map(|g| g.map(|g| g.in_axes_of(yaw_deg)))
                .collect(),
        }
    }
}

/// A hit closer than this, metres, is a ray that started inside a solid: no ground.
pub const INSIDE_M: f64 = 1e-6;

/// The ground under a character's feet from where its ankles stood, as a host finds it with
/// the engine's own queries: under each `ankle` (world axes, from
/// [`crate::WorldRenderer::character_feet`]) `cast` sends a ray straight down from `rise_m`
/// over it, as high as the simulation lets a character step up, to at most [`GROUND_LIMIT_M`]
/// under it, and says how far it went and the surface's normal, as `query.raycast` answers
/// (`gamecraft_sim::ray::cast_in` through the terrain, the roads and the solids; the
/// character's own entity and what is not solid are the host's to pass over). The heights
/// come back over the character's position `entity_y_m`, the normals in world axes. A ray
/// that met nothing, one that started inside a solid ([`INSIDE_M`]) and a surface facing down
/// are no ground under that foot, which then keeps its clip. A host that knows the ground
/// another way builds [`FootGround`] itself.
pub fn under_feet(
    ankles: &[[f32; 3]],
    rise_m: f64,
    entity_y_m: f64,
    mut cast: impl FnMut([f64; 3], f64) -> Option<(f64, [f64; 3])>,
) -> FootGround {
    let rise_m = if rise_m.is_finite() && rise_m > 0.0 {
        rise_m
    } else {
        0.0
    };
    let reach = rise_m + f64::from(GROUND_LIMIT_M);
    FootGround {
        feet: ankles
            .iter()
            .map(|ankle| {
                let ankle = ankle.map(f64::from);
                if ankle.iter().any(|v| !v.is_finite()) {
                    return None;
                }
                let origin = [ankle[0], ankle[1] + rise_m, ankle[2]];
                let (distance_m, normal) = cast(origin, reach)?;
                if !(distance_m.is_finite() && distance_m > INSIDE_M && distance_m <= reach)
                    || normal.iter().any(|v| !v.is_finite())
                    || normal[1] < 0.0
                {
                    return None;
                }
                Some(GroundUnderFoot::under(
                    origin[1] - distance_m,
                    normal,
                    entity_y_m,
                ))
            })
            .collect(),
    }
}

/// The ground under the support elbow of a body that lies, as the host hands it over for the
/// viewer's own body ([`crate::WorldRenderer::set_elbow_ground`]): where the elbow stood in
/// the picture before ([`crate::WorldRenderer::support_elbow`]), world axes, and the ground
/// the host found under it ([`GroundUnderFoot`]). One ground serves both elbows of a body
/// lying behind its weapon: its height and its normal are a plane, and on a slope along the
/// body that plane says the height under the other elbow too. Plain numbers, for the picture
/// only: never hashed, never fed back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ElbowGround {
    /// Where the support elbow stood, world axes.
    pub at: Vec3,
    /// The ground under it.
    pub under: GroundUnderFoot,
    /// Whether the elbow rests towards the body's inside, under the weapon, or outwards. A
    /// shooter who lies puts the support elbow under the weapon, and a lying first person
    /// does so at every look: `None` takes that (inwards for the viewer's own body, outwards
    /// for every other), and a host or a test says it itself to have the one or the other.
    pub inwards: Option<bool>,
}

/// The ground under a lying body's support elbow from where it stood ([`ElbowGround`]), as a
/// host finds it with the engine's own queries: [`under_feet`] for the one point, a ray
/// straight down from `rise_m` over the elbow to at most [`GROUND_LIMIT_M`] under it. `None`
/// where the ray met nothing, started inside a solid or met a surface facing down: the elbow
/// then bends as low as the arm reaches, with no ground to rest on.
pub fn under_elbow(
    at: Vec3,
    rise_m: f64,
    entity_y_m: f64,
    cast: impl FnMut([f64; 3], f64) -> Option<(f64, [f64; 3])>,
) -> Option<ElbowGround> {
    let ground = under_feet(&[at.to_array()], rise_m, entity_y_m, cast);
    ground
        .feet
        .into_iter()
        .next()
        .flatten()
        .map(|under| ElbowGround {
            at,
            under,
            inwards: None,
        })
}

/// What the correction did to one foot ([`StanceReport::feet`]), in metres and degrees at the
/// character's size.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FootCorrection {
    /// How far the ankle moved up or down from where the clip put it, over the pelvis drop
    /// (0 for a foot in its swing).
    pub offset_m: f32,
    /// How far the foot was turned from level towards the ground's normal, degrees.
    pub tilt_deg: f32,
    /// How much of the correction the foot took: 1 planted, 0 in its swing or for a body
    /// lying down, between as it fades.
    pub share: f32,
    /// How far the ankle ended from where it was asked, metres (a leg that could not reach:
    /// a swing foot over a drop, a ledge deeper than [`PELVIS_DROP_MAX_M`]); 0 when it did.
    pub miss_m: f32,
}

/// How much of the correction a body takes at the upright share `upright`: nothing in the
/// simulation's prone band ([`PRONE_BELOW`] and below: a prone body keeps its clip as it is),
/// all of it from the crouch notch ([`POSE_CROUCH_UPRIGHT`]) up, and between the two it fades
/// in, so nothing pops where the band changes.
pub fn share_of_upright(upright: f32) -> f32 {
    if !upright.is_finite() {
        return 1.0;
    }
    ((upright - PRONE_BELOW) / (POSE_CROUCH_UPRIGHT - PRONE_BELOW)).clamp(0.0, 1.0)
}

/// How much of the correction a foot takes that its clip lifts `lift_m` over its planted
/// height: 1 up to [`SWING_LIFT_FROM_M`], 0 from [`SWING_LIFT_TO_M`], a smooth step between.
pub fn share_of_lift(lift_m: f32) -> f32 {
    if !lift_m.is_finite() {
        return 0.0;
    }
    let t = ((lift_m - SWING_LIFT_FROM_M) / (SWING_LIFT_TO_M - SWING_LIFT_FROM_M)).clamp(0.0, 1.0);
    1.0 - t * t * (3.0 - 2.0 * t)
}

/// The turn from level towards the ground's normal `normal` (the model's axes), by at most
/// [`FOOT_TILT_MAX_DEG`] and times `share`: the rotation, and its angle in degrees.
fn ground_turn(normal: Vec3, share: f32) -> (Quat, f32) {
    let dot = normal.y.clamp(-1.0, 1.0);
    let axis = Vec3::Y.cross(normal);
    let len = axis.length();
    if !(len.is_finite() && len > 1e-6) || share <= 0.0 {
        return (Quat::IDENTITY, 0.0);
    }
    let angle = dot.pacos().min(FOOT_TILT_MAX_DEG.to_radians()) * share;
    (
        Quat::from_axis_angle(axis / len, angle),
        gamecraft_math::rad_to_deg(f64::from(angle)) as f32,
    )
}

/// One foot of the pose as the correction sees it, in the model's units.
struct Foot {
    /// The leg's nodes: hip, knee, ankle.
    leg: [usize; 3],
    /// Where the clip put the ankle.
    ankle: Vec3,
    /// How far the ankle is asked to move, up or down (the ground's height under it, times
    /// the share).
    lift: f32,
    /// How much of the correction the foot takes.
    share: f32,
    /// The turn from level towards the ground's normal, by the foot's share.
    turn: Quat,
    /// That turn's angle, degrees.
    tilt_deg: f32,
}

impl Skeleton {
    /// The feet of `drawn` on the ground the host hands over, in place: the pose and the fit
    /// of the stance pose or of a locomotion clip under the posture
    /// ([`Skeleton::in_posture`]), as [`crate::WorldRenderer`] draws it. Each foot the host
    /// found ground for goes to that ground's height under it, keeping the clip's own lift
    /// over its flat plane; the pelvis comes down by the larger drop of the feet so that no
    /// leg is stretched, at most [`PELVIS_DROP_MAX_M`]; the foot turns towards the ground's
    /// normal by at most [`FOOT_TILT_MAX_DEG`]; a leg is never longer than its bones, and how
    /// far it fell short is in the report. The correction fades out for a foot in its swing
    /// (the clip lifts it: [`SWING_LIFT_FROM_M`], [`SWING_LIFT_TO_M`]), for a body lying down
    /// ([`share_of_upright`]), and is nothing in the air (`Motion::grounded`), without legs,
    /// or where the host handed no ground at all. A foot with nothing to correct is left as
    /// it was, to the bit: on level ground the pose does not change.
    ///
    /// What was done is in `drawn.report` ([`StanceReport::feet`], [`StanceReport::pelvis_drop_m`]),
    /// and the head's and the eye's misses are taken again on the pose as it ends. `true`
    /// when a joint or the fit moved; `false` when nothing was corrected, in which case the
    /// report's feet are empty or all say nothing.
    pub fn feet_on(&self, drawn: &mut StancePose, ground: &FootGround, motion: &Motion) -> bool {
        let m = motion.sane();
        let report = &mut drawn.report;
        report.feet = Vec::new();
        report.pelvis_drop_m = 0.0;
        let upright = share_of_upright(m.upright);
        if !m.grounded || upright <= 0.0 {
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
        let rest_y = |node: usize| {
            rest.get(node)
                .map_or(0.0, |at| at.transform_point3(Vec3::ZERO).y)
        };
        let mut feet: Vec<Foot> = Vec::with_capacity(legs.len());
        let mut any = false;
        for (i, leg) in legs.iter().enumerate() {
            let ankle = origin(&globals, leg[2]);
            if !ankle.is_finite() {
                continue;
            }
            // A foot the host found no ground under, or whose ground is not a number, keeps
            // the height its clip gave it, as a swing foot does.
            let under = ground
                .feet
                .get(i)
                .and_then(|g| g.as_ref())
                .and_then(|g| g.sane());
            any |= under.is_some();
            // How far the clip lifts the foot over its planted height: the least of the ankle
            // and of the joints under it (the ball of a canonical foot, which stays down while
            // the heel rises at a toe-off), each over its own bind height.
            let mut lift_m = (ankle.y - rest_y(leg[2])).max(0.0);
            if let Some(foot) = self.roles.legs.get(i) {
                for j in self.under(foot.foot) {
                    let low = self
                        .joints
                        .get(j)
                        .map(|joint| origin(&globals, joint.node).y - rest_y(joint.node));
                    if let Some(low) = low
                        && low.is_finite()
                    {
                        lift_m = lift_m.min(low.max(0.0));
                    }
                }
            }
            lift_m *= scale;
            let share = under.map_or(0.0, |_| share_of_lift(lift_m) * upright);
            // The foot's turn towards the ground's normal, and with it the height the ankle
            // keeps over the ground: a sole turned by the angle of the slope meets it only
            // when the ankle is its planted height over it, divided by the cosine.
            let (turn, tilt_deg) =
                ground_turn(under.map_or(Vec3::Y, |g| Vec3::from(g.normal)), share);
            let rise = if tilt_deg > 0.0 {
                ankle.y * (1.0 / tilt_deg.to_radians().pcos() - 1.0)
            } else {
                0.0
            };
            let lift = under.map_or(0.0, |g| (g.height_m / scale + rise) * share);
            feet.push(Foot {
                leg: *leg,
                ankle,
                lift,
                share,
                turn,
                tilt_deg,
            });
        }
        if !any {
            return false;
        }
        // The pelvis comes down by the larger drop of the feet: the foot on the lowest ground
        // then keeps the length its clip gave its leg, and every other knee bends.
        let asked = feet
            .iter()
            .map(|f| -f.lift)
            .fold(0.0, f32::max)
            .min(PELVIS_DROP_MAX_M / scale);
        let drop = if asked > 0.0 { asked } else { 0.0 };
        let down = Vec3::new(0.0, -drop, 0.0);
        // The knee bends towards the clip's knee; a clip whose leg is straight gives no pole,
        // and the hips' forward serves.
        let forward = self.node(self.roles.hips).map_or(Vec3::NEG_Z, |h| {
            matrix(&globals, h).transform_vector3(Vec3::NEG_Z)
        });
        let mut corrections: Vec<FootCorrection> = Vec::with_capacity(feet.len());
        let mut moved = false;
        for foot in &feet {
            let [h, k, f] = foot.leg;
            let target = foot.ankle + Vec3::new(0.0, foot.lift, 0.0);
            let (hip, knee, ankle) = (origin(&globals, h), origin(&globals, k), foot.ankle);
            let mut correction = FootCorrection {
                offset_m: foot.lift * scale,
                tilt_deg: foot.tilt_deg,
                share: foot.share,
                miss_m: 0.0,
            };
            if foot.lift == 0.0 && drop == 0.0 && foot.tilt_deg == 0.0 {
                corrections.push(correction);
                continue;
            }
            moved = true;
            // The hip's and the knee's own rotations: the knee keeps its turn through the
            // solve, however far the clip bent it (a crouch bends it far).
            let (upper, lower) = (
                rotation_of(matrix(&globals, h)),
                rotation_of(matrix(&globals, k)),
            );
            // The knee bends towards the clip's knee, in the plane of the clip's leg; a clip
            // whose leg is (nearly) straight says no side, and the hips' forward serves.
            let dir = (target - (hip + down)).normalize_or_zero();
            let mut pole = knee - hip;
            let side = pole - dir * pole.dot(dir);
            if side.length() < POLE_MIN_SHARE * (knee - hip).length() {
                pole = forward;
            }
            let mut solved = two_bone(
                hip + down,
                knee + down,
                ankle + down,
                target,
                pole,
                upper,
                lower,
            )
            .or_else(|| {
                two_bone(
                    hip + down,
                    knee + down,
                    ankle + down,
                    target,
                    forward,
                    upper,
                    lower,
                )
            });
            // A knee bent through the plane the clip stands on bends to the other side of the
            // leg instead, where it is higher (as the stance pose plants one).
            if let Some(s) = solved.as_ref()
                && s.knee.y < 0.0
                && let Some(again) = two_bone(
                    hip + down,
                    knee + down,
                    ankle + down,
                    target,
                    -pole,
                    upper,
                    lower,
                )
                && again.knee.y > s.knee.y
            {
                solved = Some(again);
            }
            let Some(solved) = solved else {
                // Nothing to solve with: the foot stays where the clip put it, as far as the
                // drop leaves it.
                let miss = (ankle + down - target).length() * scale;
                correction.miss_m = if miss.is_finite() { miss } else { 0.0 };
                corrections.push(correction);
                continue;
            };
            // The fit carries the drop, so the joints are written without it: the hip's global
            // back where it was, the knee and the ankle as far from it as the solution put
            // them. The foot keeps the sole it had, turned towards the ground's normal.
            let above = self
                .rig
                .parents
                .get(h)
                .copied()
                .flatten()
                .and_then(|p| globals.get(p).copied())
                .unwrap_or(Mat4::IDENTITY);
            let upper_at = Mat4::from_rotation_translation(solved.upper, hip);
            let lower_at = Mat4::from_rotation_translation(solved.lower, solved.knee - down);
            let foot_at = Mat4::from_rotation_translation(
                foot.turn * rotation_of(matrix(&globals, f)),
                solved.reached - down,
            );
            for (node, at) in [
                (h, above.inverse() * upper_at),
                (k, upper_at.inverse() * lower_at),
                (f, lower_at.inverse() * foot_at),
            ] {
                if let Some(slot) = drawn.pose.locals.get_mut(node) {
                    *slot = matrix_to_trs(at);
                }
            }
            let miss = (solved.reached - target).length() * scale;
            correction.miss_m = if miss.is_finite() { miss } else { 0.0 };
            corrections.push(correction);
        }
        if drop != 0.0 {
            drawn.fit = Mat4::from_translation(Vec3::new(0.0, -drop * scale, 0.0)) * drawn.fit;
            moved = true;
        }
        drawn.report.feet = corrections;
        drawn.report.pelvis_drop_m = drop * scale;
        // The body came down: the head's and the eye's misses are taken again on the pose as
        // it ends.
        let globals = self.rig.space(&drawn.pose.locals);
        let joints = self.joints();
        let (head_miss_m, eye_miss_m) = self.misses(&globals, drawn.fit, scale, height, joints, &m);
        drawn.report.head_miss_m = head_miss_m;
        drawn.report.eye_miss_m = eye_miss_m;
        moved
    }
}

impl StanceReport {
    /// The correction of the foot of `leg` (the leg's place among [`crate::pose::Roles::legs`]),
    /// `None` when the feet were not corrected or the leg is beyond them.
    pub fn foot(&self, leg: usize) -> Option<FootCorrection> {
        self.feet.get(leg).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shares_fade_where_they_should() {
        assert_eq!(share_of_upright(PRONE_BELOW), 0.0);
        assert_eq!(share_of_upright(0.1), 0.0);
        assert_eq!(share_of_upright(POSE_CROUCH_UPRIGHT), 1.0);
        assert_eq!(share_of_upright(1.0), 1.0);
        assert!((share_of_upright(0.5 * (PRONE_BELOW + POSE_CROUCH_UPRIGHT)) - 0.5).abs() < 1e-6);
        assert_eq!(share_of_upright(f32::NAN), 1.0, "not finite is standing");
        assert_eq!(share_of_lift(0.0), 1.0);
        assert_eq!(share_of_lift(SWING_LIFT_FROM_M), 1.0);
        assert_eq!(share_of_lift(SWING_LIFT_TO_M), 0.0);
        assert_eq!(share_of_lift(1.0), 0.0);
        assert!((share_of_lift(0.5 * (SWING_LIFT_FROM_M + SWING_LIFT_TO_M)) - 0.5).abs() < 1e-6);
        assert_eq!(share_of_lift(f32::NAN), 0.0);
        assert_eq!(
            share_of_lift(-1.0),
            1.0,
            "below its planted height: planted"
        );
    }

    #[test]
    fn ground_is_made_safe_and_turned_by_the_facing() {
        assert!(
            GroundUnderFoot {
                height_m: f32::NAN,
                normal: [0.0, 1.0, 0.0],
            }
            .sane()
            .is_none()
        );
        let far = GroundUnderFoot {
            height_m: 50.0,
            normal: [0.0, 0.0, 0.0],
        }
        .sane()
        .expect("finite");
        assert_eq!(far.height_m, GROUND_LIMIT_M);
        assert_eq!(far.normal, [0.0, 1.0, 0.0], "no length: level");
        let long = GroundUnderFoot {
            height_m: -0.2,
            normal: [0.0, 2.0, 0.0],
        }
        .sane()
        .expect("finite");
        assert_eq!(long.normal, [0.0, 1.0, 0.0], "at unit length");
        assert_eq!(long.height_m, -0.2);
        // A slope rising towards world -X (its normal towards +X); facing west (yaw 90), the
        // model's forward (-Z) is world -X, so in the model's axes the slope rises ahead and
        // its normal points back (+Z).
        let slope = GroundUnderFoot {
            height_m: 0.0,
            normal: [1.0, 0.0, 0.0],
        };
        let turned = slope.in_axes_of(90.0);
        assert!(
            turned.normal[0].abs() < 1e-6 && (turned.normal[2] - 1.0).abs() < 1e-6,
            "{turned:?}"
        );
        // Facing north (yaw 0) the world's axes are the model's.
        let north = slope.in_axes_of(0.0);
        assert_eq!(north, slope);
        let same = slope.in_axes_of(f64::NAN);
        assert_eq!(same, slope, "not finite turns nothing");
        let level = FootGround::level(2);
        assert_eq!(level.feet.len(), 2);
        assert_eq!(
            level.feet[0].map(|g| g.height_m),
            Some(0.0),
            "level ground moves nothing"
        );
    }

    #[test]
    fn the_foot_turns_towards_the_normal_within_its_limit() {
        let (q, deg) = ground_turn(Vec3::Y, 1.0);
        assert_eq!(q, Quat::IDENTITY);
        assert_eq!(deg, 0.0);
        let n = Vec3::new(
            20.0f32.to_radians().psin(),
            20.0f32.to_radians().pcos(),
            0.0,
        );
        let (q, deg) = ground_turn(n, 1.0);
        assert!((deg - 20.0).abs() < 1e-4, "{deg}");
        near(q * Vec3::Y, n, "the foot's up on the normal");
        let (_q, deg) = ground_turn(n, 0.5);
        assert!((deg - 10.0).abs() < 1e-4, "{deg}");
        let steep = Vec3::new(
            50.0f32.to_radians().psin(),
            50.0f32.to_radians().pcos(),
            0.0,
        );
        let (q, deg) = ground_turn(steep, 1.0);
        assert!((deg - FOOT_TILT_MAX_DEG).abs() < 1e-4, "{deg}");
        near(
            q * Vec3::Y,
            Vec3::new(0.5, 0.8660254, 0.0).normalize(),
            "limited",
        );
        let (q, deg) = ground_turn(Vec3::new(0.1, -1.0, 0.0), 1.0);
        assert!(
            (deg - FOOT_TILT_MAX_DEG).abs() < 1e-4,
            "upside down: the limit"
        );
        assert!(q.is_finite());
        // Exactly upside down says no side to turn to: nothing.
        assert_eq!(ground_turn(Vec3::NEG_Y, 1.0), (Quat::IDENTITY, 0.0));
        let (q, deg) = ground_turn(n, 0.0);
        assert_eq!((q, deg), (Quat::IDENTITY, 0.0), "a swing foot turns not");
    }

    fn near(a: Vec3, b: Vec3, what: &str) {
        assert!((a - b).length() < 1e-5, "{what}: {a:?} against {b:?}");
    }
    #[test]
    fn the_host_s_rays_find_the_ground_under_the_ankles() {
        use super::under_feet;
        // A ray down from a step's height over each ankle, reaching a metre under it again.
        let ankle = [0.2_f32, 0.08, -0.004];
        let cast = |origin: [f64; 3], reach: f64| {
            assert!(
                (origin[1] - 0.43).abs() < 1e-6 && (reach - 1.35).abs() < 1e-9,
                "{origin:?} {reach}"
            );
            Some((0.33, [-0.3, 0.9, 0.0]))
        };
        let found = under_feet(&[ankle], 0.35, 0.1, cast);
        let g = found.feet[0].expect("the ground");
        assert!(
            g.height_m.abs() < 1e-6 && (g.normal[1] - 0.9).abs() < 1e-6,
            "{g:?}"
        );
        // Nothing met, a hit at no distance (inside a solid), a surface facing down, a hit
        // beyond the reach and a non-finite ankle are no ground.
        assert!(under_feet(&[ankle], 0.35, 0.0, |_, _| None).feet[0].is_none());
        assert!(
            under_feet(&[ankle], 0.35, 0.0, |_, _| Some((0.0, [0.0, 1.0, 0.0]))).feet[0].is_none()
        );
        assert!(
            under_feet(&[ankle], 0.35, 0.0, |_, _| Some((0.1, [0.0, -1.0, 0.0]))).feet[0].is_none()
        );
        assert!(
            under_feet(&[ankle], 0.35, 0.0, |_, _| Some((2.0, [0.0, 1.0, 0.0]))).feet[0].is_none()
        );
        assert!(under_feet(&[[f32::NAN; 3]], 0.35, 0.0, cast).feet[0].is_none());
        assert_eq!(under_feet(&[], 0.35, 0.0, cast), FootGround::default());
        // A rise that is not a positive number is none: the ray starts at the ankle.
        let flat = under_feet(&[ankle, ankle], f64::NAN, 0.5, |_, reach| {
            assert!((reach - 1.0).abs() < 1e-9);
            Some((0.08, [0.0, 1.0, 0.0]))
        });
        assert_eq!(flat.feet.len(), 2);
        assert!(
            (flat.feet[0].unwrap().height_m + 0.5).abs() < 1e-6,
            "{flat:?}"
        );
    }
}
