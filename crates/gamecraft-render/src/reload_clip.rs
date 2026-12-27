//! A reload played by a clip of the character (`docs/design/held-weapon.md`, *A reload the
//! body plays*): a weapon names a clip of the body that holds it
//! ([`gamecraft_world::HeldModel::reload_clip_of`]), and the upper body plays it over whatever
//! the legs do, at the phase the simulation has the reload at. The weapon is in the right
//! hand, so it goes where the clip takes that hand; the weapon's own `reload` clip is at the
//! same phase, and while the clip says the support hand holds a part of the weapon
//! ([`HandSpan`]) the palm is put on that part, or the part, which no clip of the weapon
//! moves, goes with the hand.
//!
//! What a hand does is worked out in the weapon's axes, once, so the third person, the first
//! person and a still have it on the same place of the weapon at the same tick; only the
//! weapon is somewhere else in the first person, where its view draws it. A pure function of
//! the phase and the pose under it: a picture's alone, never hashed.

use crate::hold::{Arm, Elbow, HoldKit, rigid};
use crate::keyframes::{Clip, Trs, sample};
use crate::model::Animation;
use crate::plays::Masks;
use crate::pose::{Skeleton, StancePose, blend_trs, matrix, origin, rotation_of};
use crate::reload::{HANDLE_PULL_M, Place, ReloadPose};
use gamecraft_project::skin::{HandOn, HandSpan};
use glam::{Mat4, Vec3};

/// Over how many seconds the clip comes over the pose under it as a reload starts, and leaves
/// it when the reload ends or is broken off. An **estimate**, to be matched by looking at it.
pub const FADE_S: f64 = 0.2;
/// Over how many seconds of the clip the palm goes to a part before the hand holds it, and
/// leaves it after.
pub const SPAN_EASE_S: f32 = 0.08;

/// A reload as the body plays it now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Phase {
    /// The reload, as the simulation has it or had it last.
    pub reload: ReloadPose,
    /// Seconds since the simulation last had it under way; `None` while it has.
    pub over_s: Option<f64>,
}

impl Phase {
    /// How much of the clip shows, 0 to 1: in over [`FADE_S`] from the reload's start, out
    /// over it from its end, wherever that came.
    pub fn weight(&self) -> f32 {
        faded(self.reload.done * self.reload.total_s) * self.left()
    }

    /// What is left of it since the reload's end, 1 to 0; 1 while it goes on.
    fn left(&self) -> f32 {
        self.over_s.map_or(1.0, |over| faded(FADE_S - over))
    }

    /// Where a clip of `duration_s` is: the reload's own share of it, so that a clip of the
    /// body and one of the weapon are in step whatever each was authored at.
    pub fn clip_time(&self, duration_s: f32) -> f64 {
        let done = self.reload.done;
        f64::from(duration_s)
            * if done.is_finite() {
                done.clamp(0.0, 1.0)
            } else {
                0.0
            }
    }
}

/// The reload a body plays by a clip, or played last: what a picture keeps of it to blend it
/// out ([`step`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Recent {
    /// The clip of the body's model, as the weapon named it.
    pub clip: String,
    pub phase: Phase,
}

/// The reload the clip of `kept` shows after `dt` seconds more: the one under way (`now`), or
/// the last one while it fades out; `None`, and nothing kept, after that.
pub fn step(kept: &mut Option<Recent>, now: Option<Recent>, dt: f64) -> Option<Recent> {
    *kept = match (now, kept.take()) {
        (Some(now), _) => Some(now),
        (None, Some(mut last)) => {
            let over = last.phase.over_s.unwrap_or(0.0) + dt.max(0.0);
            last.phase.over_s = Some(over);
            (over < FADE_S).then_some(last)
        }
        (None, None) => None,
    };
    kept.clone()
}

/// How far a fade is after `s` of its [`FADE_S`], 0 to 1.
fn faded(s: f64) -> f32 {
    let x = if s.is_finite() {
        (s / FADE_S).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (x * x * (3.0 - 2.0 * x)) as f32
}

/// How far the parts of the weapon a hand holds are from their rest, in the weapon's axes, as
/// a clip of the weapon has them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Parts {
    pub magazine: Mat4,
    pub handle: Mat4,
}

/// What a body's reload did: for the weapon's parts, and for a test.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reloaded {
    /// What the clip says the support hand holds now, fully.
    pub on: Option<HandOn>,
    /// How far the left palm is from its place on the weapon, in the units of the model.
    pub miss_m: f32,
    /// How much of the clip shows, 0 to 1.
    pub weight: f32,
    /// The clip's own share of the reload, 0 to 1: the weapon's clip is at it too.
    pub done: f64,
    /// Where the parts of a weapon without a clip of its own are, from their rest, in the
    /// weapon's axes: with the hand while it holds them.
    pub parts: Option<Parts>,
}

/// How far `t` is into the span, 0 to 1: rising over [`SPAN_EASE_S`] before it, 1 in it,
/// falling after.
fn inside(span: &HandSpan, t: f32) -> f32 {
    let (from, to) = (span.from_s as f32, span.to_s as f32);
    let x = (1.0 - (from - t).max(t - to) / SPAN_EASE_S).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Between two rigid frames.
fn between(a: Mat4, b: Mat4, t: f32) -> Mat4 {
    Mat4::from_rotation_translation(
        rotation_of(a).slerp(rotation_of(b), t),
        a.w_axis.truncate().lerp(b.w_axis.truncate(), t),
    )
}

impl Parts {
    /// Where the weapon's own clip for a reload has them at the share `done` of it: its
    /// `magazine` node (`node`, by base name) and its charging handle, from their rest. `None`
    /// for a file without such a clip.
    pub fn of(animation: &Animation, reload: &ReloadPose, node: &str) -> Option<Parts> {
        let name = crate::reload::clip_name(reload.empty, |n| animation.clip(n).is_some())?;
        let clip = animation.clips.get(animation.clip(name)?)?;
        let at = Phase {
            reload: *reload,
            over_s: None,
        }
        .clip_time(clip.duration);
        let now = animation
            .rig
            .space(&sample(&animation.rig, clip, at, false));
        let rest = animation.rig.rest_space();
        let moved = |base: &str| {
            animation
                .node_of(base)
                .map(|n| matrix(&now, n) * matrix(&rest, n).inverse())
                .filter(|m| m.is_finite())
                .unwrap_or(Mat4::IDENTITY)
        };
        Some(Parts {
            magazine: moved(node),
            handle: moved(crate::reload::HANDLE_NODE),
        })
    }
}

impl Skeleton {
    /// Whether this skeleton can play `clip` for a reload: it has arms, and the clip moves
    /// something of the upper body.
    pub fn can_reload_by(&self, clip: &Clip) -> bool {
        let upper = Masks::of(self).upper_body;
        Arm::of(self, 'r').is_some()
            && Arm::of(self, 'l').is_some()
            && crate::plays::moved(clip, upper.len())
                .iter()
                .zip(&upper)
                .any(|(moves, upper)| *moves && *upper)
    }

    /// Plays `clip` over the pose `drawn` of a character that holds the weapon of `kit`
    /// ([`Skeleton::hold`], without a reload), at `phase`. The upper body takes the joints the
    /// clip moves ([`Masks::upper_body`] and its channels: a clip without the head leaves the
    /// look alone) by [`Phase::weight`]. Then the left palm goes to what `spans` say it
    /// holds. `weapon`: where the weapon's own clip has its parts, `None` for a weapon
    /// without one, whose parts go with the hand. `first_person`: the weapon stays where the
    /// pose under it has it, and the arms and the fingers alone take the clip.
    ///
    /// `None`, nothing changed, for a skeleton without arms, a clip that moves nothing of the
    /// upper body, and a phase nothing shows of.
    #[allow(clippy::too_many_arguments)] // what is played over what, each by name
    pub fn reloads(
        &self,
        drawn: &mut StancePose,
        kit: &HoldKit,
        clip: &Clip,
        spans: &[HandSpan],
        phase: Phase,
        weapon: Option<Parts>,
        first_person: bool,
    ) -> Option<Reloaded> {
        let weight = phase.weight();
        let (right, left) = (Arm::of(self, 'r')?, Arm::of(self, 'l')?);
        let t = phase.clip_time(clip.duration);
        if weight <= 0.0 {
            return None;
        }
        let upper = Masks::of(self).upper_body;
        let sampled = sample(&self.rig, clip, t, false);
        let mut locals = drawn.pose.locals.clone();
        let mut moved = false;
        for node in crate::plays::moved(clip, upper.len())
            .iter()
            .zip(&upper)
            .enumerate()
            .filter_map(|(node, (moves, upper))| (*moves && *upper).then_some(node))
        {
            if let (Some(now), Some(over)) = (locals.get_mut(node), sampled.get(node)) {
                *now = blend_trs(now, over, weight);
                moved = true;
            }
        }
        if !moved {
            return None;
        }
        let mut globals = self.rig.space(&locals);
        // The palm on the weapon, in the weapon's axes: the same wherever the weapon is.
        let in_right = matrix(&globals, right.hand) * kit.in_hand;
        let mut palm = rigid(in_right.inverse() * matrix(&globals, left.hand) * kit.left_socket);

        let t = t as f32;
        // Broken off, the hand leaves the part with the rest of the clip.
        let kept = phase.left();
        let mut parts = Parts {
            magazine: Mat4::IDENTITY,
            handle: Mat4::IDENTITY,
        };
        let mut on = None;
        let mut held = false;
        // The span the hand is furthest in last: it has the last word.
        let mut spans: Vec<(f32, HandOn)> = spans
            .iter()
            .map(|s| (inside(s, t) * kept, s.on))
            .filter(|(share, _)| *share > 0.0)
            .collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (share, what) in spans {
            let at = match what {
                HandOn::Handguard => Place::Handguard,
                HandOn::Magazine => Place::Magazine { out_m: 0.0 },
                HandOn::ChargingHandle => Place::Handle { pull: 0.0 },
            };
            let Some(rest) = kit.palm_on(&at) else {
                continue;
            };
            self.curl_to(&mut locals, &left, kit.fingers_on(&at), share * weight);
            let place = match (what, weapon) {
                (HandOn::Handguard, _) => rest,
                (HandOn::Magazine, Some(weapon)) => weapon.magazine * rest,
                (HandOn::ChargingHandle, Some(weapon)) => weapon.handle * rest,
                // Nothing else moves the magazine: it goes with the hand, from where it sits
                // and back to it as the hand comes and leaves.
                (HandOn::Magazine, None) => {
                    parts.magazine = between(Mat4::IDENTITY, palm * rest.inverse(), share);
                    palm
                }
                // The handle slides back as far as the hand has come, and holds the hand on
                // its way.
                (HandOn::ChargingHandle, None) => {
                    let back = (palm.w_axis.z - rest.w_axis.z).clamp(0.0, HANDLE_PULL_M) * share;
                    parts.handle = Mat4::from_translation(Vec3::Z * back);
                    parts.handle * rest
                }
            };
            palm = between(palm, rigid(place), share);
            held = true;
            if share >= 1.0 {
                on = Some(what);
            }
        }

        let hand_for = |weapon: Mat4| rigid(weapon * palm) * kit.left_socket.inverse();
        let target;
        if first_person {
            // The weapon is where its view has it, and so are the body and the right hand.
            let fingers = |arm: &Arm| arm.fingers.iter().map(|f| f.0).collect::<Vec<_>>();
            let mut own = drawn.pose.locals.clone();
            for node in fingers(&right).into_iter().chain(fingers(&left)) {
                if let (Some(to), Some(from)) = (own.get_mut(node), locals.get(node)) {
                    *to = *from;
                }
            }
            locals = own;
            globals = self.rig.space(&locals);
            target = hand_for(matrix(&globals, right.hand) * kit.in_hand);
            self.reach(
                &mut locals,
                &mut globals,
                &left,
                target,
                &Elbow::bending(-1.0, 0.0, None),
            )?;
        } else {
            target = hand_for(in_right);
            if held {
                self.nudge(&mut locals, &globals, &left, target);
            }
        }
        let solved = self.rig.space(&locals);
        if !solved.iter().all(|m| m.is_finite()) {
            return None;
        }
        let miss_m = (origin(&solved, left.hand) - target.w_axis.truncate()).length();
        drawn.pose.locals = locals;
        Some(Reloaded {
            on,
            miss_m,
            weight,
            done: phase.reload.done.clamp(0.0, 1.0),
            parts: weapon.is_none().then_some(parts),
        })
    }

    /// Puts the hand of `arm` at the frame `target` with the elbow on the side the pose has
    /// it: a hand that is there already stays, and so does its arm.
    fn nudge(&self, locals: &mut [Trs], globals: &[Mat4], arm: &Arm, target: Mat4) {
        let (shoulder, elbow, wrist) = (
            origin(globals, arm.upper),
            origin(globals, arm.lower),
            origin(globals, arm.hand),
        );
        let line = (wrist - shoulder).normalize_or_zero();
        let out = elbow - shoulder;
        let bent = out - line * out.dot(line);
        let pole = if bent.length_squared() > 1e-8 {
            bent
        } else {
            Vec3::NEG_Y
        };
        self.reach_arm(
            [arm.upper, arm.lower, arm.hand],
            target.w_axis.truncate(),
            pole,
            Vec3::ZERO,
            Some(rotation_of(target)),
            locals,
            globals,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(done: f64, over_s: Option<f64>) -> Phase {
        Phase {
            reload: ReloadPose {
                done,
                empty: false,
                total_s: 2.0,
            },
            over_s,
        }
    }

    /// The clip comes in over the start, is whole through the reload, and leaves from
    /// wherever it was broken off; a number that is none shows nothing.
    #[test]
    fn a_clip_fades_in_and_out_of_a_reload() {
        assert_eq!(at(0.0, None).weight(), 0.0);
        assert!((at(0.05, None).weight() - 0.5).abs() < 1e-6);
        assert_eq!(at(0.1, None).weight(), 1.0);
        assert_eq!(at(1.0, None).weight(), 1.0);
        assert_eq!(at(0.4, Some(0.0)).weight(), 1.0);
        assert!((at(0.4, Some(0.1)).weight() - 0.5).abs() < 1e-6);
        assert_eq!(at(0.4, Some(0.2)).weight(), 0.0);
        assert_eq!(at(f64::NAN, None).weight(), 0.0);
        assert_eq!(at(0.5, Some(f64::NAN)).weight(), 0.0);
        assert_eq!(at(f64::NAN, None).clip_time(1.5), 0.0);
        assert_eq!(at(0.5, None).clip_time(1.5), 0.75);
    }

    #[test]
    fn a_span_is_eased_into_and_out_of() {
        let span = HandSpan {
            on: HandOn::Magazine,
            from_s: 0.5,
            to_s: 1.0,
        };
        for (t, share) in [
            (0.4, 0.0),
            (0.46, 0.5),
            (0.5, 1.0),
            (1.0, 1.0),
            (1.04, 0.5),
            (1.1, 0.0),
        ] {
            assert!((inside(&span, t) - share).abs() < 1e-3, "{t}");
        }
    }
}
