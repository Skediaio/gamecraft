//! What a character down and alive looks like, and getting up (`docs/design/animation.md`,
//! *Down and alive, and getting up*).
//!
//! A character at health 0 lies on its side, as one that fell (`renderer.rs`). A dead
//! one lies still. One that is down and alive on its clock (`docs/design/ballistics.md`,
//! *Down, revive and die*) shows that it lives, and one that is revived does not snap upright:
//!
//! - **Down and alive** ([`Life::DownAlive`]): the body lies as it fell and does not play on,
//!   and over its pose a slow **breath** turns the ribcage about the body's forward axis,
//!   [`BREATH_HZ`] breaths a second, the base of the shoulder line rising [`BREATH_RISE_M`]
//!   at the top of one ([`Skeleton::breathes`]). Now and then a hand or the head makes one
//!   small movement, of [`FIDGET_S`], within a period of [`FIDGET_PERIOD_S`]: which, which
//!   way and when is a hash of the entity's id and the number of the period ([`fidget`]),
//!   never a random source, so two bodies down together do not move as one. A file may hold a
//!   clip named [`DOWN_CLIP`] instead: it plays looped, whole, on the picture's clock.
//! - **Dead** ([`Life::Dead`]): none of it, and it does not play on: the renderer steps its
//!   locomotion with no time from the frame it is down, which holds the pose it had, so
//!   nothing of an idle sways it.
//! - **Getting up** ([`Life::GettingUp`]): from the tick the simulation says the character
//!   came back up in (`gamecraft_sim::Sim::up_since_tick`) the picture blends, over
//!   [`GET_UP_S`], from the pose it lay in to the stance it is in now ([`Skeleton::rises`]):
//!   the joints' local transforms on the line and along the arc, so no bone is stretched,
//!   and the pelvis carried from where it lay to where it stands by the one screw motion
//!   that takes it there (`screw`): for a body on its side a swing up about a line by its
//!   feet. The first frame of getting up restarts the character's locomotion in that stance
//!   ([`crate::locomotion::LocomotionState::restart`]): what the blend goes to is what the
//!   locomotion draws, and its crossfade out of prone would only lag that.
//!
//! The host says which it is ([`Life::of`]) as it hands the body over
//! ([`crate::rig::BodyMotion::life`]); the renderer never asks the simulation. Like the pose,
//! this is `f32` `glam` with `libm` on plain numbers: the same inputs give the same bits,
//! nothing is hashed and nothing reaches the simulation. A body without the joints (no
//! spine, no hand by that name) breathes or fidgets with what it has, and a time that is not
//! a number changes nothing.

use crate::keyframes::Trs;
use crate::pose::{Motion, Pose, Skeleton, StancePose, matrix, origin, rotate_node};
use gamecraft_math::Portable;
use gamecraft_world::EntityId;
use glam::{Mat4, Quat, Vec3};

/// The clip a character's file may hold for a body down and alive: while it is, the clip
/// plays instead of the procedural breath, looped, over the whole body, on the picture's
/// clock (its phase is the entity's). A file without it is not said: most have none.
pub const DOWN_CLIP: &str = "down";

/// How fast a body down and alive breathes, breaths a second (fifteen a minute: between
/// sleep's twelve and the wounded's twenty).
pub const BREATH_HZ: f64 = 0.25;
/// How far the base of the shoulder line rises with a breath, metres at the character's
/// size: the angle the ribcage turns by is the one that moves it so. A breath at rest moves
/// it half as much; a wounded body breathes deep enough to be seen.
pub const BREATH_RISE_M: f32 = 0.02;
/// How often a body down and alive makes one small movement: in every period of this many
/// seconds there is one, at a moment of its own.
pub const FIDGET_PERIOD_S: f64 = 7.0;
/// How long one small movement lasts, seconds: it rises and falls smoothly over them.
pub const FIDGET_S: f64 = 1.4;
/// How far a head turns in one small movement, degrees; it nods a third of that.
pub const FIDGET_HEAD_DEG: f32 = 7.0;
/// How far a forearm swings from its elbow in one small movement, degrees.
pub const FIDGET_HAND_DEG: f32 = 10.0;
/// How long getting up takes, seconds: the time a revived body blends from lying to its
/// stance over. The simulation has the character up from the tick of its revive: this is
/// the picture's own lag, short so that the two are not long apart.
pub const GET_UP_S: f64 = 1.5;

/// What the simulation says of a character that is down, or was, as the host hands it over
/// with its body ([`crate::rig::BodyMotion::life`]): plain numbers from
/// `gamecraft_sim::Sim::downed` and [`gamecraft_sim::Sim::up_since_tick`]
/// ([`Life::of`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Life {
    /// On its feet, and not up lately from lying down and alive: nothing of this module.
    #[default]
    Up,
    /// Down and alive on its clock: it breathes where it lies.
    DownAlive,
    /// Down and dead: it lies still.
    Dead,
    /// Up again since the simulation's time `since_s` (seconds on its clock): it gets up
    /// from where it lay, over [`GET_UP_S`].
    GettingUp {
        /// When it came back up: the tick it came up in times the simulation's step.
        since_s: f64,
    },
}

/// What a picture does with the body of a character, from what the host says of it and
/// whether the world shows it down ([`Life::shows`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Showing {
    /// Nothing: it stands, walks or lies as it always did.
    AsItIs,
    /// It is down and alive: it breathes where it lies.
    Breathes,
    /// It came back up lately: it gets up from where it lay.
    Rises,
}

impl Life {
    /// What the simulation says of a character, from its record of being down
    /// (`gamecraft_sim::Sim::downed`: alive while it has one and did not die in it), from
    /// whether the world shows it down (`Entity::is_down`: at 0 health) and from the tick it
    /// came back up in (`gamecraft_sim::Sim::up_since_tick`), as both hosts fill it
    /// ([`crate::rig::BodyMotion::life`]). Down and alive while the record says so; else
    /// dead while the world shows it down; else getting up since the tick there is; else up.
    pub fn of(down_alive: bool, is_down: bool, up_since_tick: Option<u64>) -> Life {
        if down_alive {
            Life::DownAlive
        } else if is_down {
            Life::Dead
        } else {
            up_since_tick.map_or(Life::Up, |tick| Life::GettingUp {
                since_s: tick as f64 * gamecraft_sim::DT,
            })
        }
    }

    /// Whether the character is down and alive on its clock.
    pub fn breathes(self) -> bool {
        self == Life::DownAlive
    }

    /// Whether a character that came back up has had the whole of [`GET_UP_S`] on the clock
    /// `time_s` to get up in: its getting up is over.
    pub fn get_up_over(self, time_s: f64) -> bool {
        match self {
            Life::GettingUp { since_s } => get_up_share(since_s, time_s) >= 1.0,
            _ => true,
        }
    }

    /// What a picture does with the body: a character the world shows down and that is down
    /// and alive breathes; one the world shows up and that came back up lately gets up;
    /// anything else is as it is. The world's word stands over a record that disagrees with
    /// it (a host's numbers from the tick before): a character shown up does not breathe, and
    /// one shown down does not get up.
    pub fn shows(self, is_down: bool) -> Showing {
        match self {
            Life::DownAlive if is_down => Showing::Breathes,
            Life::GettingUp { .. } if !is_down => Showing::Rises,
            _ => Showing::AsItIs,
        }
    }
}

/// Where the breath of the character `id` is in its cycle at the start of the clock, 0 to 1:
/// a hash of the id, so that bodies down together do not breathe as one.
pub fn phase(id: EntityId) -> f64 {
    0.5 + 0.5 * hashed(id, 0, 9)
}

/// How far the breath of a body is in at `time_s`, with its cycle starting at `phase` of
/// itself: 0 at the bottom of a breath, 1 at the top, [`BREATH_HZ`] breaths a second, a
/// smooth rise and fall. A time that is not a number is the bottom.
pub fn breath(time_s: f64, phase: f64) -> f32 {
    if !(time_s.is_finite() && phase.is_finite()) {
        return 0.0;
    }
    let turn = core::f64::consts::TAU * (BREATH_HZ * time_s + phase);
    // Within 0 to 1 whatever the last bit of the cosine.
    (0.5 - 0.5 * turn.pcos()).clamp(0.0, 1.0) as f32
}

/// Which small movement a body makes: none, or the head turns, or a forearm swings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// None: between the movements.
    None,
    /// The head turns a little, and nods.
    Head,
    /// The left forearm swings from its elbow.
    HandLeft,
    /// The right forearm swings from its elbow.
    HandRight,
}

/// One small movement of a body down and alive ([`fidget`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fidget {
    /// What moves.
    pub part: Part,
    /// How far, -1 to 1: 0 at both ends of the movement, rising smoothly and falling back;
    /// the sign says which way.
    pub amount: f32,
}

impl Fidget {
    /// No movement.
    pub const NONE: Fidget = Fidget {
        part: Part::None,
        amount: 0.0,
    };
}

/// The small movement the character `id` makes at `time_s`: a pure function of its id and
/// the time. Every [`FIDGET_PERIOD_S`] it makes one, [`FIDGET_S`] long, at a moment of its
/// own in the period; which moves (the head, or a hand: the head's turn comes up as often
/// as both hands together), which way and when are hashed from the id and the number of the
/// period (`hashed`). Nothing at a time that is not a number.
pub fn fidget(id: EntityId, time_s: f64) -> Fidget {
    if !time_s.is_finite() {
        return Fidget::NONE;
    }
    let periods = time_s.div_euclid(FIDGET_PERIOD_S);
    let k = if periods >= 1.0 { periods as u64 } else { 0 };
    let within = time_s - periods * FIDGET_PERIOD_S;
    let part = match (hashed(id, k, 1) < 0.0, hashed(id, k, 2) < 0.0) {
        (true, _) => Part::Head,
        (false, true) => Part::HandLeft,
        (false, false) => Part::HandRight,
    };
    let sign = if hashed(id, k, 3) < 0.0 { -1.0 } else { 1.0 };
    let start = (0.5 + 0.5 * hashed(id, k, 4)) * (FIDGET_PERIOD_S - FIDGET_S);
    let at = (within - start) / FIDGET_S;
    if !(0.0..=1.0).contains(&at) {
        return Fidget::NONE;
    }
    let bump = (core::f64::consts::PI * at).psin();
    Fidget {
        part,
        amount: (sign * bump * bump) as f32,
    }
}

/// A draw of the entity `id` in its period `k`, for `salt`: -1 to 1, the integer hash of
/// `gamecraft_math::noise` at a lattice node, so the same id, period and salt give the same
/// number on every platform and no random source is drawn from.
fn hashed(id: EntityId, k: u64, salt: u64) -> f64 {
    gamecraft_math::noise::value2(id.0, k as f64, salt as f64)
}

/// How far a character that came back up at `since_s` has got, 0 to 1, at `time_s`: 0 until
/// then, [`GET_UP_S`] seconds of ease in and out, 1 from then on. A time that is not a
/// number is up.
pub fn get_up_share(since_s: f64, time_s: f64) -> f32 {
    let elapsed = time_s - since_s;
    if !elapsed.is_finite() {
        return 1.0;
    }
    let t = (elapsed / GET_UP_S).clamp(0.0, 1.0);
    (t * t * (3.0 - 2.0 * t)) as f32
}

/// The pose a body was last drawn lying in, to get up from ([`Skeleton::rises`]): what the
/// renderer keeps of every character it draws down.
#[derive(Clone, Debug, PartialEq)]
pub struct Lying {
    /// The instance the body was drawn with: on its side, at the character's position.
    pub instance: Mat4,
    /// The fit of that pose: the character's height and the shift of its eyes.
    pub fit: Mat4,
    /// The local transforms of that pose, the breath included.
    pub pose: Pose,
}

impl Skeleton {
    /// The breath and the small movement of a character down and alive, over the pose `drawn`
    /// of it as it lies: the ribcage turns about the body's forward axis through the middle
    /// of its spine by the angle that lifts the base of the shoulder line [`BREATH_RISE_M`]
    /// at the top of the breath, and what [`fidget`] names moves by its amount. The head's
    /// and the eye's misses are taken again on the pose as it ends. `false`, and nothing
    /// changed, for a body with no pelvis, for a breath at its bottom with nothing to move
    /// (to the bit), or when a turn could not be made finite.
    pub fn breathes(
        &self,
        drawn: &mut StancePose,
        motion: &Motion,
        id: EntityId,
        time_s: f64,
    ) -> bool {
        let m = motion.sane();
        let (height, scale) = self.scale_for(m.height_m);
        if !(scale.is_finite() && scale > 1e-6) {
            return false;
        }
        let (Some(hips), Some(chest)) = (self.roles.hips, self.roles.chest) else {
            return false;
        };
        let (Some(hips_node), Some(chest_node)) = (self.node(Some(hips)), self.node(Some(chest)))
        else {
            return false;
        };
        let mut locals = drawn.pose.locals.clone();
        let mut globals = self.rig.space(&locals);
        let mut moved = false;
        // The ribcage turns on the joint at the middle of the spine, from the shoulder line
        // down to the pelvis (`spine_03` on the canonical body); without a spine between
        // them, on the shoulder line's own joint.
        let spine = self.chain_under(hips, chest);
        let ribcage = spine
            .get(spine.len() / 2)
            .copied()
            .or(Some(chest))
            .and_then(|joint| self.node(Some(joint)));
        let top = breath(time_s, phase(id));
        if top > 0.0
            && let Some(ribcage) = ribcage
        {
            let pivot = origin(&globals, ribcage);
            let forward = matrix(&globals, hips_node).transform_vector3(Vec3::NEG_Z);
            // The part of the way to the shoulder line a turn about the forward axis moves.
            let arm = origin(&globals, chest_node) - pivot;
            let across = arm - forward * arm.dot(forward);
            let reach = across.length();
            // A positive turn about the forward axis carries the body's up towards its right:
            // the side that faces the sky where it lies. The angle is the one that moves the
            // shoulder line's base as far as the breath rises, by never more than a seventh of
            // a turn.
            let angle = if forward.is_finite()
                && forward.length() > 1e-6
                && reach.is_finite()
                && reach > 1e-3
            {
                ((BREATH_RISE_M / scale).min(0.7 * reach) / reach).pasin() * top
            } else {
                0.0
            };
            if angle > 0.0
                && rotate_node(
                    &self.rig,
                    &mut locals,
                    &globals,
                    ribcage,
                    pivot,
                    Quat::from_axis_angle(forward.normalize(), angle),
                )
            {
                globals = self.rig.space(&locals);
                moved = true;
            }
        }
        let stir = fidget(id, time_s);
        if stir.amount != 0.0 {
            let movement = match stir.part {
                Part::Head => self.node(self.roles.head).map(|node| {
                    let turn = stir.amount * FIDGET_HEAD_DEG.to_radians();
                    (
                        node,
                        origin(&globals, node),
                        Quat::from_rotation_y(turn) * Quat::from_rotation_x(turn / 3.0),
                    )
                }),
                Part::HandLeft | Part::HandRight => {
                    let side = match stir.part {
                        Part::HandLeft => "l",
                        _ => "r",
                    };
                    self.joint(&format!("hand_{side}"))
                        .and_then(|j| self.node(Some(j)))
                        .and_then(|hand| self.rig.parents.get(hand).copied().flatten())
                        .filter(|&forearm| forearm < globals.len())
                        .map(|forearm| {
                            (
                                forearm,
                                origin(&globals, forearm),
                                Quat::from_rotation_x(stir.amount * FIDGET_HAND_DEG.to_radians()),
                            )
                        })
                }
                Part::None => None,
            };
            if let Some((node, pivot, turn)) = movement
                && rotate_node(&self.rig, &mut locals, &globals, node, pivot, turn)
            {
                globals = self.rig.space(&locals);
                moved = true;
            }
        }
        if !moved {
            return false;
        }
        drawn.pose.locals = locals;
        let joints = self.joints();
        let (head_miss_m, eye_miss_m) = self.misses(&globals, drawn.fit, scale, height, joints, &m);
        drawn.report.head_miss_m = head_miss_m;
        drawn.report.eye_miss_m = eye_miss_m;
        true
    }

    /// Getting up: `drawn` is the stance the character is in now, drawn by an item at the
    /// instance `into`; `from` is the pose it was last drawn lying in. At `share` 0 that
    /// lying pose is `drawn`, as the item at `into` draws it (the picture it lay in, its
    /// locals to the bit); between, the joints blend from the one to the other and the pelvis
    /// goes from where it lay to where it stands by the screw motion that takes it there
    /// (`screw`); at 1 nothing changes (`false`). A share that is not a number is 1.
    /// `false`, and nothing changed, when a pose is not finite. The report stays that of the
    /// stance the character is in: halfway up, a miss from it says nothing.
    pub fn rises(&self, from: &Lying, into: Mat4, drawn: &mut StancePose, share: f32) -> bool {
        let share = if share.is_finite() {
            share.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if share >= 1.0 {
            return false;
        }
        // The lying pose as the item at `into` would have to draw it.
        let fit_from = into.inverse() * from.instance * from.fit;
        if !fit_from.is_finite() {
            return false;
        }
        let hips = self.node(self.roles.hips);
        if share <= 0.0 {
            drawn.pose = from.pose.clone();
            drawn.fit = fit_from;
        } else {
            let from_globals = self.rig.space(&from.pose.locals);
            let to_globals = self.rig.space(&drawn.pose.locals);
            // The pelvis, in the item's frame: where it lay, and where it stands. A body
            // without a pelvis is carried whole.
            let (root_from, root_to) = match hips {
                Some(n) => (
                    fit_from * matrix(&from_globals, n),
                    drawn.fit * matrix(&to_globals, n),
                ),
                None => (fit_from, drawn.fit),
            };
            let Some(root) = screw(root_from, root_to, share) else {
                return false;
            };
            let pose = from.pose.blend(&drawn.pose, share);
            let locals = pose.locals;
            let globals = self.rig.space(&locals);
            let fit = match hips {
                Some(n) => root * matrix(&globals, n).inverse(),
                None => root,
            };
            if !(fit.is_finite() && locals.iter().all(Trs::is_finite)) {
                return false;
            }
            drawn.pose = Pose { locals };
            drawn.fit = fit;
        }
        true
    }
}

/// The transform `t` of the way from `a` to `b`, `0 <= t <= 1`, along the one screw motion
/// that turns `a` into `b`: its rotation by `t`, about the axis `a` is turned round to lie
/// as `b`, through the point that makes the motion a turn (for the frame of a body lying on
/// its side and the frame of the same body standing, a line by its feet), and what travel
/// there is along that axis by `t` too; the scale on the line. At 0 it is `a` and at 1 `b`.
/// `None` for a transform that is not finite.
pub(crate) fn screw(a: Mat4, b: Mat4, t: f32) -> Option<Mat4> {
    if !(a.is_finite() && b.is_finite() && t.is_finite()) {
        return None;
    }
    let (scale_a, rot_a, at_a) = a.to_scale_rotation_translation();
    let (scale_b, rot_b, at_b) = b.to_scale_rotation_translation();
    // What takes the frame of `a` to the frame of `b`: x ↦ turn · x + travel, by the short
    // arc.
    let mut turn = rot_b * rot_a.inverse();
    if turn.to_array()[3] < 0.0 {
        turn = -turn;
    }
    let [x, y, z, w] = turn.to_array();
    let travel = at_b - turn * at_a;
    let (sin_half, cos_half) = (Vec3::new(x, y, z).length(), w);
    let (rotation, at) = if sin_half < 1e-5 {
        (rot_a.slerp(rot_b, t), at_a.lerp(at_b, t))
    } else {
        let axis = Vec3::new(x, y, z) / sin_half;
        let along = axis * axis.dot(travel);
        let across = travel - along;
        // The centre of the turn, across the axis: (I - R) · centre = across.
        let centre = across * 0.5 + axis.cross(across) * (cos_half / (2.0 * sin_half));
        let turn_t = Quat::IDENTITY.slerp(turn, t);
        (
            turn_t * rot_a,
            along * t + centre + turn_t * (at_a - centre),
        )
    };
    let out = Mat4::from_scale_rotation_translation(scale_a.lerp(scale_b, t), rotation, at);
    out.is_finite().then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f32, b: f32, what: &str) {
        assert!((a - b).abs() <= 1.0e-4, "{what}: {a} against {b}");
    }

    #[test]
    fn the_screw_takes_one_frame_to_the_other_by_the_short_arc_through_its_own_point() {
        use std::f32::consts::FRAC_PI_2;
        // A pelvis lying on the body's left side, a metre to the left of the feet and 0.3 up,
        // and the same pelvis standing over them.
        let lying = Mat4::from_translation(Vec3::new(0.0, 0.3, 0.0))
            * Mat4::from_rotation_z(FRAC_PI_2)
            * Mat4::from_translation(Vec3::new(0.0, 0.95, 0.0));
        let standing = Mat4::from_translation(Vec3::new(0.0, 0.95, 0.0));
        let at = |m: Mat4| m.transform_point3(Vec3::ZERO);
        for (share, want) in [
            (0.0, at(lying)),
            (1.0, at(standing)),
            // The turn is a right angle about a line by the feet, through (-0.15, 0.15): a
            // quarter of the way round (-0.8, 0.15) from there has turned 45 degrees towards
            // (0.15, 0.8).
            (0.5, Vec3::new(-0.15 - 0.4596_194, 0.15 + 0.6717_512, 0.0)),
        ] {
            let halfway = screw(lying, standing, share).expect("both are finite");
            near(
                (at(halfway) - want).length(),
                0.0,
                "the position at {share}",
            );
        }
        let halfway = screw(lying, standing, 0.5).unwrap();
        let (_, turned, _) = halfway.to_scale_rotation_translation();
        let (axis, angle) = turned.to_axis_angle();
        near(axis.z, 1.0, "about the forward axis");
        near(
            angle,
            FRAC_PI_2 / 2.0,
            "a quarter of the way from lying to standing",
        );
        // A frame with nothing to turn between: the way is on the line.
        let a = Mat4::from_translation(Vec3::new(1.0, 2.0, 3.0));
        let b = Mat4::from_translation(Vec3::new(3.0, 2.0, 5.0));
        near(
            (at(screw(a, b, 0.25).unwrap()) - Vec3::new(1.5, 2.0, 3.5)).length(),
            0.0,
            "a quarter of the way along",
        );
        // What is not finite has no way.
        assert!(screw(Mat4::NAN, standing, 0.5).is_none());
        assert!(screw(lying, Mat4::NAN, 0.5).is_none());
        assert!(screw(lying, standing, f32::NAN).is_none());
    }
}
