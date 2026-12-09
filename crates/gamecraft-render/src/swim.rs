//! A swimmer, a diver and a drowned body in the picture (`docs/design/water.md`, *The pose in
//! the water*).
//!
//! The simulation knows a character in deep water by its base, the level it floats at and
//! its velocity, and it draws nothing. Until 2026-12-09 a swimmer stood upright in the water
//! with its feet a metre and a half under the surface, a diver went down feet first, and a
//! drowned body hung there upright, its head under. The pose is the picture's: nothing here
//! is hashed and nothing reaches the simulation, and no state hash moved for it.
//!
//! The host says of a body that it swims and that its eye is under water
//! ([`crate::rig::BodyMotion`]), and the renderer reads its way up or down off the velocity
//! the simulation reports ([`WaterPose::of`]):
//!
//! - **A swimmer** (afloat, its eye out of the water) lies forward, its body turned by
//!   [`SWIM_TILT_DEG`] about the level it floats at: its chest at the surface, the top of
//!   its head just out of the water and its legs trailing under.
//! - **A diver going down** is pitched head down, [`DIVE_TILT_DEG`] from standing, the angle
//!   a default body's head clears the bed with; **one rising** is head up, steeply forward
//!   ([`RISE_TILT_DEG`]).
//! - **A body that is down** is drawn as it always was, lying on its side at the depth the
//!   simulation rests it at (`gamecraft_sim::DROWNED_FLOAT_DEPTH_M` under the surface: its
//!   chest at the surface). No pose of the water is put on it; and the water carries it, so
//!   it plays no locomotion clip however fast a flow takes it ([`carried`]).
//!
//! **Clips first, a tilt after.** A model whose file holds a clip named as the pose's
//! ([`WaterPose::clips`]: `swim`, `dive_down`, `dive_up`, and a second name each) plays it,
//!   looped, over the idle pose, its chest kept at the level the body floats at; a model
//!   without one, the mannequin with its procedural clips among them, is tilted whole about
//!   that level: the point `float_depth_m` over its base. Every change is eased ([`FADE_S`]
//!   for a clip, [`TILT_RATE_DPS`] for the tilt): a clip going out plays on under the one
//!   coming in. A body in the water plays no locomotion clip and its feet are not put on
//!   ground ([`crate::WorldRenderer::set_feet_ground`]): its limbs are the idle's,
//!   and a stroke, a kick, is a clip of the model's.
//!
//! Like the pose, this is `f32` `glam` on plain numbers: the same inputs give the same bits.

use crate::keyframes::Clip;
use crate::locomotion::FADE_S;
use crate::pose::{Motion, Pose, Skeleton, StancePose, origin};
use gamecraft_math::Portable;
use gamecraft_world::{Character, SWIM_FLOAT_DEPTH_DEFAULT_M};
use glam::{Mat4, Quat, Vec3};

/// How far a swimmer is turned from standing, degrees, about the level it floats at: its
/// body lies forward, its chest at the surface, the top of its head a hand's width out of
/// the water on a 1.8 m character and its legs under.
pub const SWIM_TILT_DEG: f32 = 75.0;
/// How far a diver going down is turned from standing, degrees: head down at 45 degrees
/// under horizontal, and the most a default body's head clears the bed with while its feet
/// are still a metre and a half above it.
pub const DIVE_TILT_DEG: f32 = 135.0;
/// How far a diver rising is turned from standing, degrees: steeply head up, on its way to
/// the surface.
pub const RISE_TILT_DEG: f32 = 25.0;
/// Faster than this, metres per second, a body under water is on its way up or down; at or
/// under it, it stands where it is (on the bed). A diver goes at `DIVE_SPEED_MPS` (1) and
/// rises at `DIVE_BUOYANCY_MPS` (0.5).
pub const RISE_MPS: f32 = 0.1;
/// How far a swimmer lifts its head, degrees, so its face is out of the water: added to the
/// look its input asks for, where no clip of its own says how it holds its head.
pub const HEAD_UP_DEG: f32 = 30.0;
/// How fast the body turns from one pose in the water to another, degrees per second:
/// standing to swimming in a good quarter of a second, to a dive in half of one.
pub const TILT_RATE_DPS: f64 = 270.0;

/// The pose of a character in the water, from what the host hands over with its body
/// ([`crate::rig::BodyMotion`]): what is drawn of it, and how.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WaterPose {
    /// Nothing of the water: it stands, walks, wades, lies, sits or is down, and nothing
    /// here touches its pose. A diver standing on the bed is one too: it stands.
    #[default]
    None,
    /// It floats at the surface: drawn lying forward, its chest at the surface and its head
    /// up.
    Swim,
    /// Its eye is under water and it goes down: drawn head down.
    DiveDown,
    /// Its eye is under water and it rises: drawn head up.
    DiveUp,
}

impl WaterPose {
    /// The pose of a body the host says `swimming` of (it floats in deep water), with its eye
    /// `under_water`, rising at `rise_mps` (metres per second, up positive; a number that is
    /// not finite is no way at all), and `down` (it is down: drawn lying, as always).
    pub fn of(swimming: bool, under_water: bool, rise_mps: f32, down: bool) -> WaterPose {
        if !swimming || down {
            return WaterPose::None;
        }
        if !under_water {
            return WaterPose::Swim;
        }
        if rise_mps.is_finite() {
            if rise_mps < -RISE_MPS {
                return WaterPose::DiveDown;
            }
            if rise_mps > RISE_MPS {
                return WaterPose::DiveUp;
            }
        }
        WaterPose::None
    }

    /// How far the body is turned from standing about the level it floats at, degrees, where
    /// no clip of the model says: [`SWIM_TILT_DEG`], [`DIVE_TILT_DEG`] or [`RISE_TILT_DEG`];
    /// 0 out of the water and on the bed.
    pub fn tilt_deg(self) -> f32 {
        match self {
            WaterPose::None => 0.0,
            WaterPose::Swim => SWIM_TILT_DEG,
            WaterPose::DiveDown => DIVE_TILT_DEG,
            WaterPose::DiveUp => RISE_TILT_DEG,
        }
    }

    /// The clips that pose it, the best name first: a model whose file holds one of them
    /// plays it looped in place of the tilt. None out of the water.
    pub fn clips(self) -> &'static [&'static str] {
        match self {
            WaterPose::None => &[],
            WaterPose::Swim => &["swim", "surface"],
            WaterPose::DiveDown => &["dive_down", "dive"],
            WaterPose::DiveUp => &["dive_up", "rise"],
        }
    }
}

/// Where a character's body turns in the water, metres over its base: the level it floats
/// at, its `swim` block's `float_depth_m` (the engine's, [`SWIM_FLOAT_DEPTH_DEFAULT_M`],
/// without a block or with a number that is no depth).
pub fn float_point_m(character: Option<&Character>) -> f32 {
    let depth = character.map_or(SWIM_FLOAT_DEPTH_DEFAULT_M, |c| {
        c.swim
            .as_ref()
            .map_or(SWIM_FLOAT_DEPTH_DEFAULT_M, |s| s.float_depth_m)
    });
    if depth.is_finite() && depth > 0.0 {
        depth as f32
    } else {
        SWIM_FLOAT_DEPTH_DEFAULT_M as f32
    }
}

/// The motion of a body in the water, before its pose is taken: it moves through the water
/// without walking, so it plays no locomotion clip and its limbs are the idle's (a stroke is
/// a clip of the model's, [`WaterPose::clips`]); `with_clip` says it has one for this pose.
/// A swimmer lifts its head by [`HEAD_UP_DEG`] where none does. Out of the water
/// ([`WaterPose::None`]) the motion is the host's, untouched.
pub fn motion_in_water(motion: Motion, pose: WaterPose, with_clip: bool) -> Motion {
    if pose == WaterPose::None {
        return motion;
    }
    let head_pitch_deg = if pose == WaterPose::Swim && !with_clip {
        motion.head_pitch_deg + HEAD_UP_DEG
    } else {
        motion.head_pitch_deg
    };
    Motion {
        speed_mps: 0.0,
        move_dir_deg: 0.0,
        turn_rate_deg: 0.0,
        head_pitch_deg,
        ..motion
    }
}

/// The motion of a body that is down in the water, the host says `swimming` of
/// ([`WaterPose::of`] gives it no pose): the water carries it as it carries a swimmer, so it
/// plays no locomotion clip however fast a flow takes it. Lying is its placement's, as
/// always; nothing else of its pose is touched.
pub fn carried(motion: Motion) -> Motion {
    Motion {
        speed_mps: 0.0,
        move_dir_deg: 0.0,
        turn_rate_deg: 0.0,
        ..motion
    }
}

/// The fit of a body turned `tilt_deg` forward (its head towards its front, the model's -Z)
/// about `pivot`, metres over its base: the level it floats at, so that the point the
/// simulation keeps at the surface stays there and the head goes where the body goes. A
/// tilt that is no number, or 0, is the fit as it is, and a fit that is no number is given
/// back as it is.
pub fn tilted(fit: Mat4, pivot: Vec3, tilt_deg: f32) -> Mat4 {
    if !tilt_deg.is_finite() || tilt_deg == 0.0 || !fit.is_finite() {
        return fit;
    }
    let (scale, rotation, at) = fit.to_scale_rotation_translation();
    // About -X by the tilt: the body's up (0, 1, 0) goes to (0, cos, -sin).
    let half = (tilt_deg.clamp(0.0, 180.0) * std::f32::consts::PI / 180.0 * 0.5).psin_cos();
    let turn = Quat::from_xyzw(-half.0, 0.0, 0.0, half.1);
    // The fit maps a model's point to the character's; the turn is about a point of the
    // character's, so what the fit shifted the model by turns with it.
    let moved = pivot + turn * (at - pivot);
    let fit = Mat4::from_scale_rotation_translation(scale, turn * rotation, moved);
    if fit.is_finite() {
        fit
    } else {
        Mat4::from_scale_rotation_translation(scale, rotation, at)
    }
}

/// What the water draws of a character this frame, from [`WaterState::step`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Played {
    /// The pose the host's body is in.
    pub pose: WaterPose,
    /// The clip of that pose: where it is in the model's clips, and its clock in seconds.
    pub clip: Option<(usize, f64)>,
    /// How much of it is drawn over what is under: 0 to 1.
    pub share: f32,
    /// The clip of the pose before, playing on while it goes out.
    pub before: Option<(usize, f64)>,
    /// How much of that one is still drawn over the pose under, where no clip comes after
    /// it: 1 to 0. (Where one does, it is drawn whole under the new one's `share`.)
    pub left: f32,
    /// How far the body under the clips is turned, degrees from standing.
    pub tilt_deg: f32,
}

impl Played {
    /// Whether anything of the water is drawn: a clip, or a tilt.
    pub fn draws(&self) -> bool {
        self.tilt_deg != 0.0 || self.clip.is_some() || self.before.is_some()
    }
}

/// What the water drew of a character in the frames before, so that a change is eased: kept
/// by the renderer per character.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WaterState {
    /// The pose drawn last step: `None` before the first, which is drawn whole.
    last: Option<WaterPose>,
    /// How far the body under the clips is turned, degrees from standing.
    tilt_deg: f32,
    /// The clip of the pose: its name and its clock, seconds.
    clip: Option<(String, f64)>,
    /// The clip of the pose before, playing on while it goes out.
    before: Option<(String, f64)>,
    /// How much of `clip` is drawn: 0 to 1.
    share: f32,
    /// How much of `before` is still drawn where no clip comes after it: 1 to 0.
    left: f32,
}

impl WaterState {
    /// One step of `dt` seconds (0 for a time that is none or not finite, and the first
    /// step): the body is in `pose`, and `clips` are its model's.
    pub fn step(&mut self, pose: WaterPose, clips: &[Clip], dt: f64) -> Played {
        let dt = if dt.is_finite() && dt > 0.0 { dt } else { 0.0 };
        let first = self.last.is_none();
        self.last = Some(pose);
        let found = pose
            .clips()
            .iter()
            .find_map(|name| clips.iter().position(|c| c.name == *name));
        // Another clip than the one playing: that one goes on while it goes out, and the
        // new one comes in from nothing. (The first step takes its clip whole.)
        if self.clip.as_ref().is_some_and(|(playing, _)| {
            found.is_none_or(|at| clips.get(at).is_none_or(|c| c.name != *playing))
        }) {
            self.before = self.clip.take();
            self.left = 1.0;
            self.share = 0.0;
        }
        if let Some(at) = found
            && self.clip.is_none()
            && let Some(clip) = clips.get(at)
        {
            self.clip = Some((clip.name.clone(), 0.0));
            self.share = 0.0;
        }
        if let Some((_, t)) = self.clip.as_mut() {
            *t += dt;
        }
        if let Some((_, t)) = self.before.as_mut() {
            *t += dt;
        }
        let fade = (dt / FADE_S) as f32;
        if self.clip.is_some() {
            self.share = if first {
                1.0
            } else {
                towards(self.share, 1.0, fade)
            };
            if self.share >= 1.0 {
                self.share = 1.0;
                self.before = None;
            }
        } else if self.before.is_some() {
            self.left = towards(self.left, 0.0, fade);
            if self.left <= 0.0 {
                self.left = 0.0;
                self.before = None;
            }
        }
        // The tilt is for a body no clip poses.
        let wanted = if self.clip.is_some() || self.before.is_some() {
            0.0
        } else {
            pose.tilt_deg()
        };
        self.tilt_deg = if first {
            wanted
        } else {
            towards(self.tilt_deg, wanted, (TILT_RATE_DPS * dt) as f32)
        };
        // Where each clip that plays is among the model's, and where its clock is.
        let playing =
            |name: &str, t: f64| clips.iter().position(|c| c.name == name).map(|at| (at, t));
        Played {
            pose,
            clip: self.clip.as_ref().and_then(|(name, t)| playing(name, *t)),
            share: self.share,
            before: self.before.as_ref().and_then(|(name, t)| playing(name, *t)),
            left: self.left,
            tilt_deg: self.tilt_deg,
        }
    }
}

/// `from` moved to `to` by at most `step`, which is 0 when it is no number or negative.
fn towards(from: f32, to: f32, step: f32) -> f32 {
    let step = if step.is_finite() && step > 0.0 {
        step
    } else {
        0.0
    };
    if from < to {
        (from + step).min(to)
    } else {
        (from - step).max(to)
    }
}

impl Skeleton {
    /// The pose in the water over `drawn`, the pose the body has standing (the idle's): the
    /// clips of `played` in the order they are layered, each with its chest at `pivot`
    /// (metres over the base: [`float_point_m`]), and under them the tilt of the body about
    /// it. `clips` are the model's. Whether anything was drawn.
    pub fn swims(
        &self,
        drawn: &mut StancePose,
        clips: &[Clip],
        played: &Played,
        motion: &Motion,
        pivot: Vec3,
    ) -> bool {
        let mut drew = false;
        // The clip going out: whole where one comes over it, by what is left of it otherwise.
        let out = if played.clip.is_some() {
            1.0
        } else {
            played.left
        };
        let layers = [(played.before, out), (played.clip, played.share)];
        for (layer, weight) in layers {
            if weight > 0.0
                && let Some((at, t)) = layer
                && let Some(clip) = clips.get(at)
            {
                drew |= self.water_clip(drawn, clip, t, motion, weight, pivot);
            }
        }
        if played.tilt_deg != 0.0 {
            drawn.fit = tilted(drawn.fit, pivot, played.tilt_deg);
            drew = true;
        }
        drew
    }

    /// A clip of the water over `drawn`, by `weight`: looped from its clock `time_s`, in the
    /// body's posture, its chest (the shoulder line) brought to `pivot`.
    fn water_clip(
        &self,
        drawn: &mut StancePose,
        clip: &Clip,
        time_s: f64,
        motion: &Motion,
        weight: f32,
        pivot: Vec3,
    ) -> bool {
        let t_s = if clip.duration > 0.0 {
            time_s.rem_euclid(f64::from(clip.duration))
        } else {
            0.0
        };
        let over = self.in_posture(&Pose::from_clip(&self.rig, clip, t_s), motion);
        let chest = self
            .node(self.roles.chest)
            .map(|c| origin(&self.globals(&over.pose), c));
        let fit = match chest {
            Some(c) if c.is_finite() => {
                Mat4::from_translation(pivot - over.fit.transform_point3(c)) * over.fit
            }
            _ => over.fit,
        };
        let (s, r, at) = drawn.fit.to_scale_rotation_translation();
        drawn.pose = drawn.pose.blend(&over.pose, weight);
        let (_, _, to) = fit.to_scale_rotation_translation();
        drawn.fit = Mat4::from_scale_rotation_translation(s, r, at + (to - at) * weight);
        if weight >= 1.0 {
            drawn.report = over.report;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rig::BodyMotion;
    use gamecraft_world::Swim;

    fn clip(name: &str, duration: f32) -> Clip {
        Clip {
            name: name.to_owned(),
            duration,
            channels: Vec::new(),
        }
    }

    #[test]
    fn the_pose_follows_the_body_the_host_hands_over() {
        use WaterPose::{DiveDown, DiveUp, None as Dry, Swim};
        // Out of the water, wading, down: nothing.
        assert_eq!(WaterPose::of(false, false, 0.0, false), Dry);
        assert_eq!(
            WaterPose::of(false, true, -1.0, false),
            Dry,
            "under water, no block"
        );
        assert_eq!(
            WaterPose::of(true, false, 0.0, true),
            Dry,
            "down: drawn lying, as always"
        );
        assert_eq!(WaterPose::of(true, true, -1.0, true), Dry);
        // Afloat, the eye out: a swimmer, whatever its velocity says.
        assert_eq!(WaterPose::of(true, false, 0.0, false), Swim);
        assert_eq!(
            WaterPose::of(true, false, -5.0, false),
            Swim,
            "falling onto the water"
        );
        // Under water: down the way it goes, at the diver's speed and at the buoyancy's.
        assert_eq!(WaterPose::of(true, true, -1.0, false), DiveDown);
        assert_eq!(WaterPose::of(true, true, 0.5, false), DiveUp);
        // On the bed under water, or a host that says nothing of its way: it stands.
        assert_eq!(WaterPose::of(true, true, 0.0, false), Dry);
        assert_eq!(WaterPose::of(true, true, 0.1, false), Dry);
        assert_eq!(WaterPose::of(true, true, -0.1, false), Dry);
        assert_eq!(WaterPose::of(true, true, f32::NAN, false), Dry);
        assert_eq!(WaterPose::of(true, true, f32::INFINITY, false), Dry);
    }

    #[test]
    fn the_tilts_and_the_clip_names_are_named() {
        assert_eq!(WaterPose::None.tilt_deg(), 0.0);
        assert_eq!(WaterPose::Swim.tilt_deg(), SWIM_TILT_DEG);
        assert_eq!(WaterPose::DiveDown.tilt_deg(), DIVE_TILT_DEG);
        assert_eq!(WaterPose::DiveUp.tilt_deg(), RISE_TILT_DEG);
        // A swimmer lies forward with its chest at the surface: 75, not 90.
        assert!((70.0..90.0).contains(&SWIM_TILT_DEG));
        // A diver's head clears the bed: a 1.8 m body turned 135 degrees about a point 1.5 m
        // up keeps its lowest point (the head, 0.3 m over the point) above the ground.
        let lowest = 1.5 - (1.8 - 1.5) * (180.0 - DIVE_TILT_DEG).pcos();
        assert!(lowest > 0.1, "{lowest}");
        assert!((0.0..SWIM_TILT_DEG).contains(&RISE_TILT_DEG));
        assert!(WaterPose::None.clips().is_empty());
        assert_eq!(WaterPose::Swim.clips(), ["swim", "surface"]);
        assert_eq!(WaterPose::DiveDown.clips(), ["dive_down", "dive"]);
        assert_eq!(WaterPose::DiveUp.clips(), ["dive_up", "rise"]);
        // Every name is the clips' own style, lower case with an underscore.
        for pose in [WaterPose::Swim, WaterPose::DiveDown, WaterPose::DiveUp] {
            for name in pose.clips() {
                assert!(
                    name.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn the_body_turns_about_the_level_it_floats_at() {
        let pivot = Vec3::new(0.0, 1.5, 0.0);
        // Nothing for no tilt and for one that is no number; a fit that is none passes as it is.
        assert_eq!(tilted(Mat4::IDENTITY, pivot, 0.0), Mat4::IDENTITY);
        assert_eq!(tilted(Mat4::IDENTITY, pivot, f32::NAN), Mat4::IDENTITY);
        assert!(!tilted(Mat4::NAN, pivot, 75.0).is_finite());
        // The scale and the shift of the fit stay: only the turn about the pivot is added.
        let scaled = Mat4::from_scale_rotation_translation(
            Vec3::splat(2.0),
            Quat::IDENTITY,
            Vec3::new(0.0, 0.0, 0.1),
        );
        let turned = tilted(scaled, pivot, 90.0);
        let (scale, turn, _) = turned.to_scale_rotation_translation();
        assert!((scale - Vec3::splat(2.0)).length() < 1e-6, "{scale:?}");
        assert!(
            (turn * Vec3::Y - Vec3::NEG_Z).length() < 1e-5,
            "the body's up points forward"
        );
        // The pivot is a point of the character's, over its base: the model's point under it
        // stays there, whatever the fit does to the model.
        let under = scaled.inverse().transform_point3(pivot);
        assert!(
            (turned.transform_point3(under) - pivot).length() < 1e-5,
            "the pivot stays: {:?}",
            turned.transform_point3(under)
        );
        // Lying: the pivot stays where it was, what stood a metre above it is a metre ahead of
        // it now (towards -Z), and what stood a metre and a half under it is as far behind.
        let lying = tilted(Mat4::IDENTITY, pivot, 90.0);
        assert!((lying.transform_point3(pivot) - pivot).length() < 1e-5);
        let ahead = lying.transform_point3(pivot + Vec3::new(0.0, 1.0, 0.0));
        assert!(
            (ahead.y - 1.5).abs() < 1e-5 && (ahead.z + 1.0).abs() < 1e-5,
            "{ahead:?}"
        );
        let behind = lying.transform_point3(Vec3::ZERO);
        assert!(
            (behind.y - 1.5).abs() < 1e-5 && (behind.z - 1.5).abs() < 1e-5,
            "{behind:?}"
        );
        // A swimmer: the top of its head (0.3 m over the level) is just out of the water and
        // ahead, its feet (1.5 m under it standing) behind it and under the surface.
        let swim = tilted(Mat4::IDENTITY, pivot, SWIM_TILT_DEG);
        let head = swim.transform_point3(pivot + Vec3::new(0.0, 0.3, 0.0));
        assert!(
            (head.y - 1.5).abs() < 0.12 && head.z < -0.2,
            "the head {head:?}"
        );
        let feet = swim.transform_point3(Vec3::ZERO);
        assert!(
            feet.y > 0.9 && feet.y < 1.4 && feet.z > 1.2,
            "the feet {feet:?}"
        );
        // A diver going down: its head is under the level and ahead, and never under the base.
        let dive = tilted(Mat4::IDENTITY, pivot, DIVE_TILT_DEG);
        let head = dive.transform_point3(pivot + Vec3::new(0.0, 0.3, 0.0));
        assert!(
            head.y < 1.3 && head.y > 1.0 && head.z < 0.0,
            "the head {head:?}"
        );
        // 180 is the most it turns; more is the same.
        assert_eq!(
            tilted(Mat4::IDENTITY, pivot, 200.0).to_cols_array(),
            tilted(Mat4::IDENTITY, pivot, 180.0).to_cols_array()
        );
    }

    #[test]
    fn in_the_water_nothing_walks_and_a_swimmer_lifts_its_head() {
        let swimmer = BodyMotion {
            velocity: [0.0, 0.0, -1.0],
            head_pitch_deg: -10.0,
            turn_rate_deg: 90.0,
            ..BodyMotion::default()
        }
        .motion(&Character::default(), 0.0);
        assert!(swimmer.speed_mps > 0.9);
        // Out of the water: the host's motion.
        assert_eq!(motion_in_water(swimmer, WaterPose::None, false), swimmer);
        let floating = motion_in_water(swimmer, WaterPose::Swim, false);
        assert_eq!(floating.speed_mps, 0.0);
        assert_eq!(floating.move_dir_deg, 0.0);
        assert_eq!(floating.turn_rate_deg, 0.0);
        assert_eq!(floating.head_pitch_deg, -10.0 + HEAD_UP_DEG);
        assert_eq!(floating.height_m, swimmer.height_m);
        // With a clip of its own the head is the clip's.
        let with = motion_in_water(swimmer, WaterPose::Swim, true);
        assert_eq!(with.head_pitch_deg, -10.0);
        // A diver holds its head as it looked.
        let down = motion_in_water(swimmer, WaterPose::DiveDown, false);
        assert_eq!(down.head_pitch_deg, -10.0);
        assert_eq!(down.speed_mps, 0.0);
    }

    #[test]
    fn a_body_that_is_down_in_the_water_is_carried_and_walks_not() {
        // A drowned body a flow carries at two metres a second, its facing turning as the flow
        // bends: no pose of the water, for it is down.
        let drifting = BodyMotion {
            swimming: true,
            velocity: [2.0, 0.0, 0.0],
            turn_rate_deg: 90.0,
            head_pitch_deg: -5.0,
            ..BodyMotion::default()
        };
        assert_eq!(
            WaterPose::of(drifting.swimming, drifting.under_water, 0.0, true),
            WaterPose::None
        );
        let drifting = drifting.motion(&Character::default(), 0.0);
        assert!(drifting.speed_mps > 1.9 && drifting.turn_rate_deg == 90.0);
        // The water carries it: it neither walks nor turns.
        let still = carried(drifting);
        assert_eq!(
            (still.speed_mps, still.move_dir_deg, still.turn_rate_deg),
            (0.0, 0.0, 0.0)
        );
        // Nothing else of it is touched: no swimmer's lift of the head, and its posture, its
        // measures and whether it is on the ground as the host gave them.
        assert_eq!(still.head_pitch_deg, -5.0);
        assert_eq!(still.upright, drifting.upright);
        assert_eq!(still.height_m, drifting.height_m);
        assert_eq!(still.grounded, drifting.grounded);
    }

    #[test]
    fn the_point_it_turns_about_is_its_float_depth() {
        assert_eq!(float_point_m(None), 1.5);
        assert_eq!(float_point_m(Some(&Character::default())), 1.5, "no block");
        let block = |depth: f64| Character {
            swim: Some(Swim {
                float_depth_m: depth,
                ..Swim::on()
            }),
            ..Character::default()
        };
        assert_eq!(float_point_m(Some(&block(0.9))), 0.9);
        assert_eq!(float_point_m(Some(&block(f64::NAN))), 1.5);
        assert_eq!(float_point_m(Some(&block(0.0))), 1.5);
        assert_eq!(float_point_m(Some(&block(f64::NEG_INFINITY))), 1.5);
    }

    #[test]
    fn the_first_step_is_whole_and_a_change_is_eased() {
        // A model without clips: the tilt only.
        let none: Vec<Clip> = Vec::new();
        let mut state = WaterState::default();
        let first = state.step(WaterPose::Swim, &none, 0.0);
        assert_eq!(first.pose, WaterPose::Swim);
        assert_eq!(first.tilt_deg, SWIM_TILT_DEG, "the first picture is whole");
        assert!(first.clip.is_none() && first.draws());
        // Into a dive: 135 from 75 is 60 degrees, a quarter of a second at 270 a second.
        let next = state.step(WaterPose::DiveDown, &none, 0.1);
        assert!(
            (next.tilt_deg - (SWIM_TILT_DEG + 27.0)).abs() < 1e-4,
            "{}",
            next.tilt_deg
        );
        let next = state.step(WaterPose::DiveDown, &none, 0.1);
        assert!(
            (next.tilt_deg - (SWIM_TILT_DEG + 54.0)).abs() < 1e-4,
            "{}",
            next.tilt_deg
        );
        let next = state.step(WaterPose::DiveDown, &none, 0.1);
        assert!(
            (next.tilt_deg - DIVE_TILT_DEG).abs() < 1e-4,
            "no further than the dive: {}",
            next.tilt_deg
        );
        let next = state.step(WaterPose::DiveDown, &none, 1.0);
        assert_eq!(next.tilt_deg, DIVE_TILT_DEG, "and no further");
        // Out of the water: back to standing, then nothing is kept.
        let next = state.step(WaterPose::None, &none, f64::NAN);
        assert_eq!(
            next.tilt_deg, DIVE_TILT_DEG,
            "a time that is none is no time"
        );
        let mut ticks = 0;
        let mut next = next;
        while next.draws() {
            next = state.step(WaterPose::None, &none, 1.0 / 60.0);
            ticks += 1;
        }
        assert!(
            (29..=31).contains(&ticks),
            "135 degrees in half a second: {ticks}"
        );
        assert_eq!(next.tilt_deg, 0.0);
        // A body that never enters the water draws nothing from its first step.
        let mut dry = WaterState::default();
        assert!(!dry.step(WaterPose::None, &none, 0.0).draws());
    }

    #[test]
    fn a_clip_fades_in_and_a_clip_going_out_plays_on_under_the_one_coming() {
        let clips = vec![clip("idle", 1.0), clip("swim", 2.0), clip("dive_down", 0.8)];
        let mut state = WaterState::default();
        // The first step: the swim clip whole, its clock at the step's time, and no tilt
        // under it.
        let first = state.step(WaterPose::Swim, &clips, 0.5);
        assert_eq!(first.clip, Some((1, 0.5)));
        assert_eq!(first.share, 1.0);
        assert_eq!((first.before, first.left), (None, 0.0));
        assert_eq!(first.tilt_deg, 0.0);
        // The clock goes on with the steps; the clip loops where it is drawn.
        let next = state.step(WaterPose::Swim, &clips, 0.5);
        assert_eq!(next.clip, Some((1, 1.0)));
        let next = state.step(WaterPose::Swim, &clips, 0.75);
        assert_eq!(next.clip, Some((1, 1.75)));
        let next = state.step(WaterPose::Swim, &clips, 2.0);
        assert_eq!(next.clip, Some((1, 3.75)));
        // A dive: the swim clip goes on under the dive's, which comes in over `FADE_S`.
        let next = state.step(WaterPose::DiveDown, &clips, 0.0);
        assert_eq!(next.clip, Some((2, 0.0)));
        assert_eq!(next.before, Some((1, 3.75)));
        assert_eq!((next.share, next.left), (0.0, 1.0));
        let next = state.step(WaterPose::DiveDown, &clips, 0.1);
        assert!((next.share - 0.5).abs() < 1e-5, "{}", next.share);
        assert_eq!(next.before, Some((1, 3.85)));
        let next = state.step(WaterPose::DiveDown, &clips, 0.1);
        assert_eq!(
            (next.share, next.before),
            (1.0, None),
            "the old clip is gone"
        );
        // Rising, and the model has no clip for it: the dive's goes out over the idle, which
        // tilts after it.
        let next = state.step(WaterPose::DiveUp, &clips, 0.0);
        assert_eq!(next.clip, None);
        assert_eq!(next.before, Some((2, 0.2)));
        assert_eq!((next.share, next.left, next.tilt_deg), (0.0, 1.0, 0.0));
        let next = state.step(WaterPose::DiveUp, &clips, 0.1);
        assert!((next.left - 0.5).abs() < 1e-5, "{}", next.left);
        assert_eq!(next.tilt_deg, 0.0, "no tilt under a clip still drawn");
        let mut next = next;
        for _ in 0..30 {
            next = state.step(WaterPose::DiveUp, &clips, 1.0 / 60.0);
        }
        assert_eq!(next.before, None);
        assert!(
            (next.tilt_deg - RISE_TILT_DEG).abs() < 1.0,
            "{}",
            next.tilt_deg
        );
        assert!(next.draws());
    }

    #[test]
    fn the_second_name_of_a_pose_is_taken_where_the_first_is_lacking() {
        let clips = vec![clip("surface", 1.0), clip("dive", 1.0), clip("rise", 1.0)];
        let mut state = WaterState::default();
        assert_eq!(
            state.step(WaterPose::Swim, &clips, 0.0).clip,
            Some((0, 0.0))
        );
        assert_eq!(
            state.step(WaterPose::DiveDown, &clips, 0.0).clip,
            Some((1, 0.0))
        );
        assert_eq!(
            state.step(WaterPose::DiveUp, &clips, 0.0).clip,
            Some((2, 0.0))
        );
        // A clip of no length: the clock runs on, and drawing keeps it at its first frame.
        let clips = vec![clip("swim", 0.0)];
        let mut state = WaterState::default();
        let played = state.step(WaterPose::Swim, &clips, 5.0);
        assert_eq!(played.clip, Some((0, 5.0)));
        // Out of the water the clip it had goes out first, then nothing is drawn.
        let clips = vec![clip("swim", 1.0)];
        let mut state = WaterState::default();
        state.step(WaterPose::Swim, &clips, 0.0);
        let out = state.step(WaterPose::None, &clips, 0.0);
        assert!(out.clip.is_none() && out.before == Some((0, 0.0)) && out.draws());
        let mut out = out;
        for _ in 0..30 {
            out = state.step(WaterPose::None, &clips, 1.0 / 60.0);
        }
        assert!(!out.draws(), "gone in half a second");
    }

    #[test]
    fn towards_moves_by_the_step_and_no_further() {
        assert_eq!(towards(0.0, 1.0, 0.3), 0.3);
        assert_eq!(towards(0.9, 1.0, 0.3), 1.0);
        assert_eq!(towards(1.0, 0.0, 0.3), 0.7);
        assert_eq!(towards(0.1, 0.0, 0.3), 0.0);
        assert_eq!(towards(0.5, 1.0, f32::NAN), 0.5);
        assert_eq!(towards(0.5, 1.0, -1.0), 0.5, "a step back is no step");
    }
}
