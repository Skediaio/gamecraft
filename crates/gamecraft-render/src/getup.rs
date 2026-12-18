//! Getting up from a clip (`docs/design/animation.md`, *Down and alive, and getting up*).
//!
//! A pack names a get-up clip of a character's file: `get_up`, for a body that lies face down
//! or on its side, and `get_up_supine`, for one on its back ([`gamecraft_project::skin`]).
//! The clip has its own length (its keys) and two moments, seconds from its start:
//! `interruptible_s`, from when what the character does may cut it short, and
//! `weight_bearing_s`, from when the body is on its own feet again. The rig reads them once
//! ([`GetUpClips`]); the renderer plays the clip on the picture's clock, from the tick the
//! simulation says the body came up:
//!
//! - [`Phase::In`]: the first [`GET_UP_BLEND_S`], from the picture the body lay in to the
//!   clip's pose, by the blend the engine's own get-up uses ([`Skeleton::rises`]).
//! - [`Phase::Clip`]: the clip's pose at its time, in the model's frame at the standing
//!   instance, scaled to the character's height.
//! - [`Phase::Out`]: the last [`GET_UP_BLEND_S`] of the clip, or the same after a cut
//!   ([`cut_at`]), a crossfade from where the clip stands to what the locomotion draws.
//! - [`Phase::Over`]: the get-up is over; nothing of it is drawn.
//!
//! Without a clip the renderer blends as it always did ([`crate::downpose`]), and that
//! picture is unchanged to the bit. Nothing here is in the world document or in a hash.

use crate::downpose::Lying;
use crate::keyframes::Clip;
use crate::locomotion::ClipInfo;
use crate::pose::{Motion, Pose, Skeleton, StancePose, StanceReport, matrix};
use gamecraft_project::skin::{self, Lying as Posture};

/// What a file says of the two moments of a get-up clip, as [`gamecraft_project::skin`]
/// reads them.
pub use gamecraft_project::skin::Moments;
use glam::{Mat4, Vec3};

/// How long the way into a get-up clip is, and the crossfade out of it: seconds on the
/// picture's clock, at most half the clip.
pub const GET_UP_BLEND_S: f64 = 0.2;

/// How far a lying body's belly must turn up for it to count as on its back: more than 30
/// degrees above horizontal ([`posture_of`]). A body on its side (as the engine's own fall
/// lays one, level or lifted a little) lies face down as far as a get-up is concerned.
pub const SUPINE_ABOVE: f32 = 0.5;

/// A get-up clip as the rig holds it: the clip, its length and its moments, resolved.
#[derive(Clone, Debug, PartialEq)]
pub struct GetUp {
    /// How the body lies when the clip starts.
    pub from: Posture,
    /// The clip, keyed by the file's nodes.
    pub clip: Clip,
    /// Its length in seconds: from its first key to its last.
    pub length_s: f64,
    /// Seconds from its start: from when what the character does may cut it short. Its
    /// length when the file says nothing: never.
    pub interruptible_s: f64,
    /// Seconds from its start: from when the body bears its weight again. Its length when
    /// the file says nothing.
    pub weight_bearing_s: f64,
}

impl GetUp {
    /// The clip `clip` with what was said of its moments (`said`), when it is named a get-up
    /// ([`skin::get_up_clip`]) and has a length: a clip of one key is a still pose, not a
    /// get-up. A moment the file does not give, or gives as anything but a number from 0, is
    /// the clip's length; one beyond the clip is its length too.
    pub fn of(clip: Clip, said: Moments) -> Option<GetUp> {
        let from = skin::get_up_clip(&clip.name)?;
        let length_s = f64::from(clip.duration);
        if !(length_s.is_finite() && length_s > 0.0) {
            return None;
        }
        let moment = |said: Option<f64>| {
            said.filter(|m| m.is_finite() && *m >= 0.0)
                .map_or(length_s, |m| m.min(length_s))
        };
        Some(GetUp {
            from,
            clip,
            length_s,
            interruptible_s: moment(said.interruptible_s),
            weight_bearing_s: moment(said.weight_bearing_s),
        })
    }
}

/// The get-up clips of a character's file: the prone one and the supine one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GetUpClips {
    /// The clip named `get_up`.
    pub prone: Option<GetUp>,
    /// The clip named `get_up_supine`.
    pub supine: Option<GetUp>,
}

impl GetUpClips {
    /// The get-up clips among `clips`, each with what was said of it in `info` (by name: the
    /// first of a name is the one, as the locomotion reads its clips).
    pub fn of(clips: &[Clip], info: &[(String, ClipInfo)]) -> GetUpClips {
        let mut out = GetUpClips::default();
        // Whether a name was met already: the first clip of a name is the one, as everywhere.
        let mut met = [false; 2];
        for clip in clips {
            let Some(from) = skin::get_up_clip(&clip.name) else {
                continue;
            };
            let slot = match from {
                Posture::Prone => &mut out.prone,
                Posture::Supine => &mut out.supine,
            };
            let seen = met
                .get_mut(from as usize)
                .is_some_and(|seen| std::mem::replace(seen, true));
            if seen {
                continue;
            }
            let said = info
                .iter()
                .find(|(name, _)| name == &clip.name)
                .map_or(Moments::default(), |(_, said)| said.get_up);
            *slot = GetUp::of(clip.clone(), said);
        }
        out
    }

    /// The clip for a body that lies as `from` when it starts.
    pub fn get(&self, from: Posture) -> Option<&GetUp> {
        match from {
            Posture::Prone => self.prone.as_ref(),
            Posture::Supine => self.supine.as_ref(),
        }
    }

    /// Whether the file names no get-up the rig could read.
    pub fn is_empty(&self) -> bool {
        self.prone.is_none() && self.supine.is_none()
    }
}

/// How the body lies in the picture it was last drawn lying in ([`downpose::Lying`]): by
/// where its belly turns, read from the shoulder line. Face down, or on its side (as the
/// engine's own fall lays a body), or rolled on to its back by less than
/// [`SUPINE_ABOVE`]: [`Posture::Prone`]; on its back: [`Posture::Supine`]. `None` for a
/// picture that is not finite.
pub fn posture_of(lying: &Lying, skeleton: &Skeleton) -> Option<Posture> {
    let node = skeleton
        .node(skeleton.roles.chest)
        .or(skeleton.node(skeleton.roles.hips))?;
    let globals = skeleton.rig.space(&lying.pose.locals);
    let frame = lying.instance * lying.fit * matrix(&globals, node);
    if !frame.is_finite() {
        return None;
    }
    // The model's forward (it faces -Z) is the way its belly turns: well up, and it is on
    // its back; level, a little up, or down, face down or on its side.
    let front = frame.transform_vector3(Vec3::NEG_Z);
    if !front.is_finite() {
        return None;
    }
    Some(if front.y > SUPINE_ABOVE {
        Posture::Supine
    } else {
        Posture::Prone
    })
}

/// What the renderer keeps of a character it saw getting up with a clip.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rising {
    /// When an action cut the clip: the picture's clock. `None` while it plays on.
    pub cut_at_s: Option<f64>,
}

/// Whether the character's action cuts the get-up at this picture, and when: never before
/// `interruptible_s`, and at the first picture on which the character acts (`acts`: its
/// locomotion is not the standing idle, it plays a clip by name). A cut once made stands. On
/// the first picture the body is seen rising (`first`) with the action under way, the host
/// cannot know when it began: the cut is `interruptible_s` itself.
pub fn cut_at(
    get_up: &GetUp,
    since_s: f64,
    time_s: f64,
    rising: Rising,
    acts: bool,
    first: bool,
) -> Option<f64> {
    if let Some(cut) = rising.cut_at_s {
        return Some(cut);
    }
    if !acts {
        return None;
    }
    let elapsed = time_s - since_s;
    if !(elapsed.is_finite() && elapsed >= get_up.interruptible_s) {
        return None;
    }
    Some(if first {
        since_s + get_up.interruptible_s
    } else {
        time_s
    })
}

/// Where the get-up is on the picture's clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    /// The way in: the clip at `t_s` of its time, blended from the lying picture by `share`.
    In {
        /// Seconds into the clip.
        t_s: f64,
        /// 0: the picture it lay in. 1: the clip's pose.
        share: f32,
    },
    /// The clip plays: its pose at `t_s`.
    Clip {
        /// Seconds into the clip.
        t_s: f64,
    },
    /// The way out: the clip stopped at `t_s`, crossfaded to the stance by `share`.
    Out {
        /// Seconds into the clip where it stands.
        t_s: f64,
        /// 0: the clip's pose. 1: the stance.
        share: f32,
    },
    /// Over: the clip ended, or a cut's crossfade did. Nothing of it is drawn.
    Over,
}

impl Phase {
    /// Seconds into the clip the picture shows; `None` once it is over.
    pub fn t_s(self) -> Option<f64> {
        match self {
            Phase::In { t_s, .. } | Phase::Clip { t_s } | Phase::Out { t_s, .. } => Some(t_s),
            Phase::Over => None,
        }
    }

    /// Whether the clip holds the body: from its start to the crossfade out of it, what the
    /// character does does not show (a clip played by name is hidden).
    pub fn holds(self) -> bool {
        matches!(self, Phase::In { .. } | Phase::Clip { .. })
    }

    /// Whether anything of the get-up is drawn.
    pub fn shown(self) -> bool {
        self != Phase::Over
    }

    /// Whether the body bears its weight: from `weight_bearing_s` of the clip, and once the
    /// get-up is over.
    pub fn bears_weight(self, get_up: &GetUp) -> bool {
        match self {
            Phase::Over | Phase::Out { .. } => true,
            Phase::In { t_s, .. } | Phase::Clip { t_s } => t_s >= get_up.weight_bearing_s,
        }
    }
}

/// Where the get-up `get_up` is at `time_s` on a picture whose body came up at `since_s`,
/// with the cut the character's action made ([`cut_at`]). A clock or a clip that is not a
/// number is over.
pub fn phase(get_up: &GetUp, since_s: f64, time_s: f64, cut_at_s: Option<f64>) -> Phase {
    let length = get_up.length_s;
    let elapsed = time_s - since_s;
    if !(length.is_finite() && length > 0.0 && elapsed.is_finite()) {
        return Phase::Over;
    }
    let blend = GET_UP_BLEND_S.min(0.5 * length);
    let out_from = length - blend;
    let t = elapsed.max(0.0);
    // The way out of a pose the clip was stopped at, `into` the crossfade.
    let out = |t_s: f64, into: f64| {
        let share = (into / blend).clamp(0.0, 1.0);
        if share >= 1.0 {
            Phase::Over
        } else {
            Phase::Out {
                t_s,
                share: ease(share),
            }
        }
    };
    // A cut before the clip's own way out: the clip stands where it was cut.
    if let Some(cut) = cut_at_s.filter(|cut| cut.is_finite()) {
        let at = (cut - since_s).max(0.0).min(out_from);
        if at < out_from && t >= at {
            return out(at, t - at);
        }
    }
    if t >= out_from {
        return out(t.min(length), t - out_from);
    }
    if t < blend {
        Phase::In {
            t_s: t,
            share: ease(t / blend),
        }
    } else {
        Phase::Clip { t_s: t }
    }
}

/// The ease of the engine's own get-up ([`downpose::get_up_share`]), 0 to 1: the phases'
/// shares.
pub fn ease(share: f64) -> f32 {
    let t = share.clamp(0.0, 1.0);
    (t * t * (3.0 - 2.0 * t)) as f32
}

impl Skeleton {
    /// The pose of the get-up `get_up` in its `phase`, for a body that lay in `from`, drawn
    /// standing at the instance `into`, whose stance (what the locomotion draws) is `stance`:
    /// the clip's pose at its time in the clip's phases, blended from the lying picture in
    /// and to the stance out, as [`Skeleton::rises`] blends. The head takes the look of
    /// `motion`, as a stance does; the report stays that of the stance. `None` when the
    /// phase is over, or a pose that went into it is not finite: nothing changes.
    pub fn gets_up(
        &self,
        from: &Lying,
        into: Mat4,
        stance: &StancePose,
        get_up: &GetUp,
        phase: Phase,
        motion: &Motion,
    ) -> Option<StancePose> {
        let clip = |t_s: f64| self.clip_pose(get_up, t_s, motion);
        match phase {
            Phase::Over => None,
            // The way in: the clip's pose at its time, taken back to the picture the body
            // lay in by the share.
            Phase::In { t_s, share } => {
                let mut drawn = clip(t_s);
                self.rises(from, into, &mut drawn, share).then_some(drawn)
            }
            Phase::Clip { t_s } => Some(clip(t_s)),
            // The way out: from where the clip stands (a picture as that of a lying body,
            // drawn at the standing instance) to the stance as the corrections left it.
            Phase::Out { t_s, share } => {
                let held = self.clip_pose(get_up, t_s, motion);
                let held = Lying {
                    instance: into,
                    fit: held.fit,
                    pose: held.pose,
                };
                let mut drawn = stance.clone();
                self.rises(&held, into, &mut drawn, share).then_some(drawn)
            }
        }
    }

    /// The clip's pose at `t_s`, as a get-up shows it: sampled once, the model scaled to the
    /// character's height and nothing shifted, the head looking where `motion` has it look.
    fn clip_pose(&self, get_up: &GetUp, t_s: f64, motion: &Motion) -> StancePose {
        let m = motion.sane();
        let (_, scale) = self.scale_for(m.height_m);
        let mut pose = Pose::from_clip(&self.rig, &get_up.clip, t_s);
        let mut globals = self.rig.space(&pose.locals);
        let mut report = StanceReport::default();
        self.look(
            &mut pose,
            &mut globals,
            self.node(self.roles.head),
            &m,
            &mut report,
        );
        StancePose {
            pose,
            fit: Mat4::from_scale(Vec3::splat(scale)),
            report,
        }
    }
}
