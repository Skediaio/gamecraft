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
//! A seat that says where the hips rest and where the feet do ([`Seat::Fitted`]; the
//! `cushion` and `feet` of a seat, since 2026-12-09) is sat on as it says instead: the pelvis
//! moves until the joints of the hips are on the cushion, each ankle goes over the floor where
//! the feet rest (the seat's foot point, or the floor at the base ahead of the hips by what
//! the legs fold to, the shin leaning by [`SHIN_TILT_DEG`]), and the same two-bone solver
//! folds each leg to it: on a low seat the knees come up over the hips. The head ends where
//! the cushion puts it, under a roof the seat's numbers fit. A seat whose occupant stands
//! ([`Seat::Stand`]) is drawn standing, on the stance pose: no clip walks it while the vehicle
//! moves it.
//!
//! The host says who sits and how ([`crate::rig::BodyMotion::seat`]) as it hands the posture
//! over; the renderer never asks the simulation. Like the pose, this is `f32` `glam` with
//! `libm` on plain numbers: the same inputs give the same bits, nothing is hashed and nothing
//! reaches the simulation.

use crate::pose::{
    Motion, Skeleton, StancePose, matrix, matrix_to_trs, origin, rotation_of, two_bone,
};
use gamecraft_math::Portable;
use glam::{Mat4, Quat, Vec3};

/// Where a character sits, as the host hands it over with its body
/// ([`crate::rig::BodyMotion::seat`]): how the pose is made.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Seat {
    /// It does not: it stands, walks or lies, and nothing here touches its pose.
    #[default]
    None,
    /// On a seat that is not the driver's: a passenger's, a gunner's. Its hands rest on its
    /// thighs.
    Lap,
    /// On the driver's seat: its hands reach towards the wheel.
    Wheel,
    /// Standing in a seat (a gunner in a ring): the stance pose, nothing folded, and no
    /// locomotion clip while the vehicle carries it.
    Stand,
    /// On a seat that says where the hips and the feet rest: the pose is solved from them.
    Fitted(SeatFit),
}

impl Seat {
    /// How the host poses a character from what the world says of its seat: `None` on foot,
    /// and else a driver's (its hands to the wheel) or another seat, standing when the seat
    /// says so, fitted to the seat's cushion and feet ([`gamecraft_world::SeatFit`], in the
    /// occupant's frame) when it has them.
    pub fn of(seated: Option<(bool, bool, Option<gamecraft_world::SeatFit>)>) -> Seat {
        let Some((driver, stands, fit)) = seated else {
            return Seat::None;
        };
        let point = |p: [f64; 3]| Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32);
        match (stands, fit) {
            (true, _) => Seat::Stand,
            (false, Some(fit)) => Seat::Fitted(SeatFit {
                wheel: driver,
                hips: point(fit.hips),
                feet: fit.feet.map(point),
            }),
            (false, None) if driver => Seat::Wheel,
            (false, None) => Seat::Lap,
        }
    }

    /// Whether the body is in a seat at all, sitting or standing: then no locomotion clip
    /// plays and no foot is put on the ground under it.
    pub fn is_seated(&self) -> bool {
        !matches!(self, Seat::None)
    }
}

/// Where a fitted seat ([`Seat::Fitted`]) puts the body, metres over the entity's base in the
/// model's axes (facing -Z, right +X): the host turns the seat's `cushion` and `feet` into
/// them (`gamecraft_world::Seat::fit`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SeatFit {
    /// A driver's seat: the hands go to the wheel, else to the thighs.
    pub wheel: bool,
    /// Where the joints of the hips rest: the point between them.
    pub hips: Vec3,
    /// Where the soles rest, the point between them; `None`: on the floor at the base, ahead
    /// of the hips as far as the legs fold.
    pub feet: Option<Vec3>,
}

impl SeatFit {
    /// The fit, if its numbers can be sat on: hips that are finite and within
    /// [`FIT_REACH_M`] of the base; feet that are not are left out (the floor).
    fn sane(self) -> Option<SeatFit> {
        let within = |v: Vec3| v.is_finite() && v.length() <= FIT_REACH_M;
        within(self.hips).then_some(SeatFit {
            feet: self.feet.filter(|f| within(*f)),
            ..self
        })
    }
}

/// The furthest from the base a fitted seat's hips or feet are taken, metres: further, and
/// the seat's numbers are not used (the seat of today is sat on instead).
pub const FIT_REACH_M: f32 = 4.0;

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
    /// Each ankle's distance from where the seat asked it, in the order of the roles' legs: a
    /// foot the legs do not reach (a cushion too high over the floor) misses by this much.
    pub feet_miss_m: Vec<f32>,
}

/// What a seat asks of the pose beside how it is sat on ([`Seat`]), as the document has it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Asked {
    /// The pose is a clip of the body's own model (a seat's `clip`): the hips go to the
    /// cushion of a seat that has one and the feet to its foot point, and nothing else is
    /// changed.
    pub clip: bool,
    /// Where each palm goes, the left one first, metres over the entity's base in the model's
    /// axes (a seat's `hands`); `None`: where the pose has it.
    pub hands: [Option<Vec3>; 2],
}

impl Asked {
    /// The hands of a seat's place ([`gamecraft_sim::SeatPlace::hands`]), a point that is not
    /// finite or further than [`FIT_REACH_M`] left out.
    pub fn of(place: Option<&gamecraft_sim::SeatPlace>, clip: bool) -> Asked {
        let point = |p: [f64; 3]| {
            let v = Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32);
            (v.is_finite() && v.length() <= FIT_REACH_M).then_some(v)
        };
        Asked {
            clip,
            hands: place.map_or([None; 2], |p| p.hands.map(|h| h.and_then(point))),
        }
    }

    /// Whether a hand is asked anywhere: then the body holds no weapon of its own.
    pub fn holds(&self) -> bool {
        self.hands.iter().any(Option::is_some)
    }
}

/// How far the wrist stays short of the point the palm holds, metres at the character's size,
/// along the arm: from the wrist to the middle of a closed hand.
pub const GRIP_WRIST_M: f32 = 0.08;

impl Skeleton {
    /// The seated pose for `motion` in a seat that asks nothing more ([`Self::sits_as`]).
    pub fn sits(&self, drawn: &mut StancePose, motion: &Motion) -> bool {
        self.sits_as(drawn, motion, &Asked::default())
    }

    /// The seated pose for `motion`: nothing when the host does not seat it
    /// ([`Seat::None`]) or seats it standing ([`Seat::Stand`]), and `false`. Otherwise the
    /// pelvis comes down over the feet the stance planted (onto the cushion of a fitted seat,
    /// [`Seat::Fitted`]) and the legs fold under it to the feet, the hands go where the seat
    /// asks, and what was done is in `drawn.report.seat`. A body without legs is left as it
    /// is: nothing to sit on. `asked` is what the seat says beside: a pose that is a clip of
    /// the model's keeps its legs and its trunk, and hands that hold points of the vehicle go
    /// there, a standing body's too.
    pub fn sits_as(&self, drawn: &mut StancePose, motion: &Motion, asked: &Asked) -> bool {
        let m = motion.sane();
        drawn.report.seat = None;
        let (wheel, fit) = match m.seat {
            Seat::None => return false,
            // It stands as it is; only its hands go anywhere.
            Seat::Stand if !asked.holds() => return false,
            Seat::Stand => (false, None),
            Seat::Lap => (false, None),
            Seat::Wheel => (true, None),
            // A fit whose numbers cannot be sat on is sat on as a seat of today.
            Seat::Fitted(fit) => (fit.wheel, fit.sane()),
        };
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
        // The knee bends towards the hips' forward; the feet stand ahead of the hips.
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
        // The pose stands as it is but for the hands: a standing body's, a clip's.
        let as_posed = asked.clip || m.seat == Seat::Stand;
        let to_model = drawn.fit.inverse();
        // How far the body moves (model units), and where each ankle goes in the space the
        // legs are solved in (the rig's, moved by that much).
        let (shift, planted) = match fit {
            None if as_posed => (Vec3::ZERO, Vec::new()),
            None => {
                // How far the pelvis comes down: the least that puts every hip over its
                // ankle at the share of its shin, so that no shin is stretched.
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
                // Each foot on the base, ahead of its hip by its thigh and by the lean of
                // its shin.
                let planted: Vec<Option<Vec3>> = legs
                    .iter()
                    .map(|leg| {
                        let ankle = origin(&globals, leg[2]);
                        let thigh = (origin(&rest, leg[1]) - origin(&rest, leg[0])).length();
                        let shin = (origin(&rest, leg[2]) - origin(&rest, leg[1])).length();
                        (ankle.is_finite() && thigh.is_finite() && shin.is_finite()).then(|| {
                            ankle + ahead * (thigh + shin * SHIN_TILT_DEG.to_radians().psin())
                        })
                    })
                    .collect();
                (Vec3::new(0.0, -drop, 0.0), planted)
            }
            Some(fit) => match self.fitted(&legs, &globals, &rest, drawn.fit, ahead, fit) {
                // A clip's legs are its own, unless the seat says where the feet rest.
                Some((shift, _)) if as_posed && fit.feet.is_none() => (shift, Vec::new()),
                Some(fitted) => fitted,
                None => return false,
            },
        };
        let mut feet_miss_m = Vec::with_capacity(legs.len());
        for (leg, target) in legs.iter().zip(&planted) {
            if let Some(target) = target {
                let miss = self.plant_leg_by(
                    *leg,
                    shift,
                    forward,
                    *target,
                    &mut drawn.pose.locals,
                    &globals,
                );
                feet_miss_m.push(if miss.is_finite() { miss * scale } else { 0.0 });
            }
        }
        // The fit carries the shift, so the joints are written without it.
        drawn.fit = Mat4::from_translation(shift * scale) * drawn.fit;
        let globals = self.rig.space(&drawn.pose.locals);
        let down = shift;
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
            // A point the seat names: the palm there, the wrist short of it along the arm.
            if let Some(palm) = asked.hands.get(i).copied().flatten()
                && to_model.is_finite()
            {
                let palm = to_model.transform_point3(palm);
                let shoulder = origin(&globals, *upper) + down;
                let along = (palm - shoulder).normalize_or_zero();
                let miss = self.reach_arm(
                    [*upper, *lower, *hand],
                    palm - along * (GRIP_WRIST_M / scale),
                    Vec3::new(side * 0.6, -1.0, 0.3),
                    down,
                    self.hand_along(*hand, *lower, along, &globals),
                    &mut drawn.pose.locals,
                    &globals,
                );
                hands_miss_m.push(if miss.is_finite() { miss * scale } else { 0.0 });
                continue;
            }
            if as_posed {
                hands_miss_m.push(0.0);
                continue;
            }
            let target = if wheel {
                hips + Vec3::new(
                    side * GRIP_ASIDE_SHARE * WHEEL_RADIUS_M,
                    WHEEL_ABOVE_M + GRIP_UP_SHARE * WHEEL_RADIUS_M,
                    -(WHEEL_AHEAD_M - GRIP_BACK_M),
                ) / scale
            } else {
                knees.get(i).map_or(hips, |knee| {
                    knee + Vec3::new(side * THIGH_REST_M[0], THIGH_REST_M[1], THIGH_REST_M[2])
                        / scale
                })
            };
            hands_miss_m.push(self.reach_arm(
                [*upper, *lower, *hand],
                target,
                Vec3::new(side * 0.4, -1.0, 0.3),
                down,
                None,
                &mut drawn.pose.locals,
                &globals,
            ));
        }
        let mut seat = SeatReport {
            hips_drop_m: -shift.y * scale,
            knees_ahead_m: Vec::with_capacity(legs.len()),
            head_top_m: 0.0,
            hands_miss_m,
            feet_miss_m,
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

    /// The turn of a hand that takes hold at the end of a straight reach: as the pose has it
    /// on its forearm, turned the least that lays the forearm's line along `along` (a
    /// direction in the rig's space). `None` when the line has no length.
    fn hand_along(&self, hand: usize, lower: usize, along: Vec3, globals: &[Mat4]) -> Option<Quat> {
        let line = (origin(globals, hand) - origin(globals, lower)).normalize_or_zero();
        (line != Vec3::ZERO && along != Vec3::ZERO && line.is_finite() && along.is_finite())
            .then(|| Quat::from_rotation_arc(line, along) * rotation_of(matrix(globals, hand)))
    }

    /// What a fitted seat asks of the legs ([`Seat::Fitted`]): how far the body moves so that
    /// the point between the hips' joints lands on the cushion, and where each ankle goes, in
    /// the rig's space moved by that much (model units). An ankle stands over the floor at the
    /// height its stance gave it over the base, to the side of the hips it had: at the seat's
    /// foot point, or ahead of its hip by what its thigh spans from the hip to the top of a
    /// shin leaning [`SHIN_TILT_DEG`] forward, and by that lean. `None` when the numbers give
    /// nothing to stand on.
    fn fitted(
        &self,
        legs: &[[usize; 3]],
        globals: &[Mat4],
        rest: &[Mat4],
        fit: Mat4,
        ahead: Vec3,
        seat: SeatFit,
    ) -> Option<(Vec3, Vec<Option<Vec3>>)> {
        let to_model = fit.inverse();
        if !to_model.is_finite() {
            return None;
        }
        let count = legs.len() as f32;
        let mid = legs
            .iter()
            .fold(Vec3::ZERO, |sum, leg| sum + origin(globals, leg[0]))
            / count;
        let shift = to_model.transform_point3(seat.hips) - mid;
        let base = to_model.transform_point3(Vec3::ZERO);
        let feet = seat.feet.map(|f| to_model.transform_point3(f));
        if !(shift.is_finite() && base.is_finite() && feet.is_none_or(|f| f.is_finite())) {
            return None;
        }
        let flat = |v: Vec3| Vec3::new(v.x, 0.0, v.z);
        // The part of a flat offset across the hips' forward: the side a foot keeps.
        let aside = |v: Vec3| flat(v) - ahead * ahead.dot(flat(v));
        let (sin, cos) = SHIN_TILT_DEG.to_radians().psin_cos();
        let planted = legs
            .iter()
            .map(|leg| {
                let (hip, ankle) = (origin(globals, leg[0]), origin(globals, leg[2]));
                let thigh = (origin(rest, leg[1]) - origin(rest, leg[0])).length();
                let shin = (origin(rest, leg[2]) - origin(rest, leg[1])).length();
                if !(hip.is_finite() && ankle.is_finite() && thigh.is_finite() && shin.is_finite())
                {
                    return None;
                }
                // The ankle's height over the sole, as the stance planted it on the base, and
                // the side of its hip it stands on.
                let lift = ankle.y - base.y;
                let side = aside(ankle - hip);
                Some(match feet {
                    Some(feet) => Vec3::new(feet.x, feet.y + lift, feet.z) + aside(ankle - mid),
                    None => {
                        let hip = hip + shift;
                        // The knee over the ankle by the leaning shin; the thigh spans what
                        // is left between it and the hip, and lies level when it cannot.
                        let rise = hip.y - (ankle.y + shin * cos);
                        let span = (thigh * thigh - rise * rise).max(0.0).sqrt();
                        Vec3::new(hip.x, ankle.y, hip.z) + side + ahead * (span + shin * sin)
                    }
                })
            })
            .collect();
        Some((shift, planted))
    }

    /// Solves one arm (`[shoulder, elbow, wrist]`, its nodes) so that the wrist lands on
    /// `target`, as far as its bones reach ([`REACH_SHARE`]), the elbow bent towards `pole`;
    /// both in the space the legs were solved in: the rig's moved down by `down` (model
    /// units). The hand ends with the turn `turn` (its rotation in model space) when one is
    /// given, and the forearm takes [`crate::hold::FOREARM_ROLL_SHARE`] of the twist that
    /// needs about itself, so the wrist does not break, as the weapon hold does; without one
    /// the hand keeps the turn its clip gave it. Writes the solution into `locals` without
    /// `down` (the fit carries it): how far the wrist then is from the `target` that was
    /// asked, in the model's units (the caller scales it): 0 for one the arm reaches, what is
    /// short for one beyond it. An arm that cannot be solved stays where it was.
    ///
    /// Shared with the carry pose ([`crate::carry`]): one arm onto a point, the same way. Until
    /// 2026-12-19 it answered the distance to the target as far as the arm reaches, 0 for
    /// every solved arm, which hid how far a body out of reach was.
    #[allow(clippy::too_many_arguments)] // the solve's inputs, each by name
    pub(crate) fn reach_arm(
        &self,
        arm: [usize; 3],
        target: Vec3,
        pole: Vec3,
        down: Vec3,
        turn: Option<Quat>,
        locals: &mut [crate::keyframes::Trs],
        globals: &[Mat4],
    ) -> f32 {
        let [upper, lower, hand] = arm;
        let asked = target;
        let (shoulder, elbow, wrist) = (
            origin(globals, upper) + down,
            origin(globals, lower) + down,
            origin(globals, hand) + down,
        );
        let lengths = ((elbow - shoulder).length(), (wrist - elbow).length());
        if !(lengths.0.is_finite() && lengths.1.is_finite() && lengths.0 > 1e-6 && lengths.1 > 1e-6)
            || !target.is_finite()
        {
            return (wrist - asked).length();
        }
        // As far as the bones reach, and no further than they are nearly straight.
        let want = target - shoulder;
        let reach = REACH_SHARE * (lengths.0 + lengths.1);
        let target = if want.length() > reach {
            shoulder + want.normalize_or_zero() * reach
        } else {
            target
        };
        // The shoulder's and the elbow's own rotations: the elbow keeps its turn through
        // the solve.
        let (upper_turn, lower_turn) = (
            rotation_of(matrix(globals, upper)),
            rotation_of(matrix(globals, lower)),
        );
        let Some(solved) = two_bone(shoulder, elbow, wrist, target, pole, upper_turn, lower_turn)
        else {
            return (wrist - asked).length();
        };
        let hand_rot = turn.unwrap_or_else(|| rotation_of(matrix(globals, hand)));
        // The forearm's own axis, in its frame: the wrist's offset from the elbow.
        let along = locals.get(hand).map_or(Vec3::ZERO, |t| {
            Vec3::from(t.translation).normalize_or_zero()
        });
        let lower_rot = match turn {
            Some(_) if along.is_finite() && along.length_squared() > 1.0e-6 => {
                let twist = crate::hold::twist_about(solved.lower.inverse() * hand_rot, along);
                solved.lower * Quat::IDENTITY.slerp(twist, crate::hold::FOREARM_ROLL_SHARE)
            }
            _ => solved.lower,
        };
        let above = self
            .rig
            .parents
            .get(upper)
            .copied()
            .flatten()
            .and_then(|p| globals.get(p).copied())
            .unwrap_or(Mat4::IDENTITY);
        let upper_at = Mat4::from_rotation_translation(solved.upper, shoulder - down);
        let lower_at = Mat4::from_rotation_translation(lower_rot, solved.knee - down);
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
        (solved.reached - asked).length()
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
