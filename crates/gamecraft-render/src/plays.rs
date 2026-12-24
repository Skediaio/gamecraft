//! A clip a character plays by name (`anim.play`; `docs/design/animation.md`, *Playing a
//! clip by name*), as the host hands it over each frame ([`crate::WorldRenderer::set_plays`]).
//! The simulation owns the play (its clock, its weight, when it ends); the renderer only
//! poses: the clip of the model's file, sampled at the play's time, laid over the locomotion's
//! pose on the joints of the play's layer, by the play's weight.
//!
//! What the pose owes others is kept under the clip: the feet put on the ground and the hands
//! put on a weapon are corrections on the locomotion's own pose, and on a joint the clip
//! covers they count for `1 - weight` of it. So a whole-body clip at full weight shows as it
//! was made, a wave over a walk leaves the feet where the ground has them, and a clip fades
//! out into a character in step, holding its weapon.

use crate::keyframes::Clip;
use crate::pose::{Skeleton, StancePose, blend_trs};

/// A clip a character plays this frame: plain numbers with the shape of the simulation's
/// (`gamecraft_sim::ClipPlaying`), never a simulation type.
#[derive(Clone, Debug, PartialEq)]
pub struct ClipPlay {
    /// The clip's name, as the model's file names it.
    pub clip: String,
    /// Where the clip is, seconds: the simulation's clock, counted from the play's start.
    pub time_s: f64,
    /// Its share, 0 to 1: the simulation's fade in and out.
    pub weight: f32,
    /// Whether the clip starts over at its end.
    pub looped: bool,
    /// The joints it is a layer over.
    pub layer: PlayLayer,
}

/// The joints a played clip is a layer over (the names are the command's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayLayer {
    /// The whole body: what the clip has no channel for takes its rest pose.
    Body,
    /// The upper body: everything under the hips but the legs.
    UpperBody,
    /// The arms: the upper arms' chains (a rig without joints so named: the clip's channels
    /// in the upper body).
    Arms,
    /// The clip's own channels.
    Channels,
}

impl PlayLayer {
    /// Its name, as the command takes it.
    pub fn name(self) -> &'static str {
        match self {
            PlayLayer::Body => "body",
            PlayLayer::UpperBody => "upper_body",
            PlayLayer::Arms => "arms",
            PlayLayer::Channels => "channels",
        }
    }

    /// The layer of its name; `None` for another word.
    pub fn of_name(name: &str) -> Option<Self> {
        [
            PlayLayer::Body,
            PlayLayer::UpperBody,
            PlayLayer::Arms,
            PlayLayer::Channels,
        ]
        .into_iter()
        .find(|l| l.name() == name)
    }
}

/// Which nodes of a rig the body layers cover, by node: worked out once per skeleton.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Masks {
    /// The upper body: the hips' subtree without the legs and the hips themselves.
    pub upper_body: Vec<bool>,
    /// The arms: the `upperarm_l` and `upperarm_r` chains; all false on a rig without them.
    pub arms: Vec<bool>,
}

impl Masks {
    /// The masks of `skeleton`.
    pub fn of(skeleton: &Skeleton) -> Masks {
        let nodes = skeleton.rig.parents.len();
        let mark = |joint: Option<usize>, mask: &mut [bool], on: bool| {
            if let Some(root) = joint {
                for j in skeleton.under(root) {
                    if let Some(node) = skeleton.node(Some(j))
                        && let Some(at) = mask.get_mut(node)
                    {
                        *at = on;
                    }
                }
            }
        };
        // Everything under the hips, or everything when the hips are no joint; then the legs
        // and the hips themselves are not of it.
        let hips = skeleton.node(skeleton.roles.hips);
        let mut upper_body = vec![hips.is_none(); nodes];
        mark(skeleton.roles.hips, &mut upper_body, true);
        for leg in &skeleton.roles.legs {
            mark(Some(leg.hip), &mut upper_body, false);
        }
        if let Some(node) = hips
            && let Some(at) = upper_body.get_mut(node)
        {
            *at = false;
        }
        let mut arms = vec![false; nodes];
        for side in ['l', 'r'] {
            mark(skeleton.joint(&format!("upperarm_{side}")), &mut arms, true);
        }
        Masks { upper_body, arms }
    }

    /// Which nodes the layer `layer` covers when it plays `clip`: one per node of the rig.
    pub fn covers(&self, layer: PlayLayer, clip: &Clip) -> Vec<bool> {
        // The clip's own channels.
        let moved = || moved(clip, self.upper_body.len());
        match layer {
            PlayLayer::Body => vec![true; self.upper_body.len()],
            PlayLayer::UpperBody => self.upper_body.clone(),
            PlayLayer::Arms if self.arms.iter().any(|on| *on) => self.arms.clone(),
            // No arm is named: what the clip moves in the upper body.
            PlayLayer::Arms => moved()
                .iter()
                .zip(&self.upper_body)
                .map(|(m, u)| *m && *u)
                .collect(),
            PlayLayer::Channels => moved(),
        }
    }
}

/// Which of `nodes` nodes the channels of `clip` move.
pub(crate) fn moved(clip: &Clip, nodes: usize) -> Vec<bool> {
    let mut moved = vec![false; nodes];
    for node in clip.channels.iter().map(|c| c.node) {
        if let Some(on) = moved.get_mut(node) {
            *on = true;
        }
    }
    moved
}

/// Lays `play` of `clip` over `drawn` on the joints of its layer: each covered joint takes
/// `weight` of the clip's node at the play's time (a looped clip wraps at its duration) over
/// what the pose has now, so a correction on it (a foot on the ground, a hand on a weapon)
/// counts for `1 - weight`. Nothing changes for a weight that is not a number or not above 0.
pub fn overlay(
    skeleton: &Skeleton,
    masks: &Masks,
    drawn: &mut StancePose,
    clip: &Clip,
    play: &ClipPlay,
) {
    if !play.weight.is_finite() || play.weight <= 0.0 || !play.time_s.is_finite() {
        return;
    }
    let t = if play.looped && clip.duration > 0.0 {
        play.time_s.rem_euclid(f64::from(clip.duration))
    } else {
        play.time_s.max(0.0)
    };
    let sampled = crate::keyframes::sample(&skeleton.rig, clip, t, false);
    let weight = play.weight.min(1.0);
    for (node, on) in masks.covers(play.layer, clip).into_iter().enumerate() {
        if !on {
            continue;
        }
        let Some(now) = drawn.pose.locals.get_mut(node) else {
            break;
        };
        let Some(over) = sampled.get(node) else {
            continue;
        };
        *now = blend_trs(now, over, weight);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyframes::{Channel, Interpolation, Path, Rig, Trs};
    use crate::pose::{Joint, Limits, Pose, Roles};
    use glam::{Mat4, Quat, Vec3};

    /// A body of six joints under a root that is no joint: hips, chest, head, and a leg of
    /// hip, knee, foot; plus two arms (`upperarm_l`, `hand_l`, `upperarm_r`, `hand_r`).
    fn body() -> Skeleton {
        let t = |x: f32, y: f32| Trs {
            translation: [x, y, 0.0],
            ..Trs::IDENTITY
        };
        let rig = Rig {
            rest: vec![
                Trs::IDENTITY, // 0 root (no joint)
                t(0.0, 1.0),   // 1 pelvis
                t(0.0, 0.5),   // 2 spine
                t(0.0, 0.3),   // 3 head
                t(-0.2, -0.1), // 4 upperarm_l
                t(0.0, -0.4),  // 5 hand_l
                t(0.2, -0.1),  // 6 upperarm_r
                t(0.0, -0.4),  // 7 hand_r
                t(-0.1, -0.1), // 8 thigh_l
                t(0.0, -0.4),  // 9 foot_l
            ],
            parents: vec![
                None,
                Some(0),
                Some(1),
                Some(2),
                Some(2),
                Some(4),
                Some(2),
                Some(6),
                Some(1),
                Some(8),
            ],
        };
        let space = rig.rest_space();
        let names = [
            "pelvis",
            "spine_01",
            "head",
            "upperarm_l",
            "hand_l",
            "upperarm_r",
            "hand_r",
            "thigh_l",
            "foot_l",
        ];
        let joints: Vec<Joint> = names
            .iter()
            .enumerate()
            .map(|(i, name)| Joint {
                node: i + 1,
                name: (*name).to_string(),
                inverse_bind: space[i + 1].inverse(),
            })
            .collect();
        Skeleton {
            joints,
            rig,
            roles: Roles {
                hips: Some(0),
                chest: Some(1),
                head: Some(2),
                eye: None,
                legs: vec![crate::pose::Leg {
                    hip: 7,
                    knee: 7,
                    foot: 8,
                }],
            },
            head_centre: Vec3::new(0.0, 1.8, 0.0),
            head_radius: 0.1,
            limits: Limits::default(),
        }
    }

    /// A clip that turns the head and the left hand a quarter, and moves the right hand out.
    fn clip() -> Clip {
        let turn = |node: usize| Channel {
            node,
            path: Path::Rotation,
            interpolation: Interpolation::Linear,
            times: vec![0.0, 1.0],
            values: vec![
                0.0,
                0.0,
                0.0,
                1.0,
                Quat::from_rotation_z(90f32.to_radians()).x,
                Quat::from_rotation_z(90f32.to_radians()).y,
                Quat::from_rotation_z(90f32.to_radians()).z,
                Quat::from_rotation_z(90f32.to_radians()).w,
            ],
        };
        Clip {
            name: "wave".into(),
            duration: 1.0,
            channels: vec![
                turn(3),
                turn(5),
                Channel {
                    node: 7,
                    path: Path::Translation,
                    interpolation: Interpolation::Linear,
                    times: vec![0.0, 1.0],
                    values: vec![0.0, -0.4, 0.0, 0.3, -0.4, 0.0],
                },
            ],
        }
    }

    fn drawn(skeleton: &Skeleton) -> StancePose {
        StancePose {
            pose: Pose::rest(&skeleton.rig),
            fit: Mat4::IDENTITY,
            report: crate::pose::StanceReport::default(),
        }
    }

    /// A quarter turn about z.
    const QUARTER: [f32; 4] = [
        0.0,
        0.0,
        std::f32::consts::FRAC_1_SQRT_2,
        std::f32::consts::FRAC_1_SQRT_2,
    ];

    fn near<const N: usize>(a: [f32; N], b: [f32; N]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
    }

    #[test]
    fn the_masks_are_the_upper_body_and_the_arms() {
        let sk = body();
        let masks = Masks::of(&sk);
        let on = |m: &[bool]| -> Vec<usize> {
            m.iter()
                .enumerate()
                .filter(|(_, on)| **on)
                .map(|(i, _)| i)
                .collect()
        };
        assert_eq!(
            on(&masks.upper_body),
            [2, 3, 4, 5, 6, 7],
            "not the root, the hips or the leg"
        );
        assert_eq!(on(&masks.arms), [4, 5, 6, 7]);
        let c = clip();
        assert_eq!(on(&masks.covers(PlayLayer::Channels, &c)), [3, 5, 7]);
        assert_eq!(on(&masks.covers(PlayLayer::Body, &c)).len(), 10);
        // Without named arms: what the clip moves in the upper body.
        let mut plain = sk.clone();
        for j in &mut plain.joints {
            if j.name.starts_with("upperarm") {
                j.name = "shoulder".into();
            }
        }
        let masks = Masks::of(&plain);
        assert!(masks.arms.iter().all(|a| !*a));
        assert_eq!(on(&masks.covers(PlayLayer::Arms, &c)), [3, 5, 7]);
    }

    #[test]
    fn a_play_lays_its_clip_over_the_pose_by_its_weight_and_its_layer() {
        let sk = body();
        let masks = Masks::of(&sk);
        let c = clip();
        let rest = Pose::rest(&sk.rig);
        let mut d = drawn(&sk);
        overlay(
            &sk,
            &masks,
            &mut d,
            &c,
            &ClipPlay {
                clip: "wave".into(),
                time_s: 1.0,
                weight: 1.0,
                looped: false,
                layer: PlayLayer::Body,
            },
        );
        let locals = &d.pose.locals;
        // The head and the left hand turned a quarter about z; the pelvis and the leg are
        // the clip's own (its rest: the clip has no channel for them).
        assert!(near(locals[3].rotation, QUARTER), "{:?}", locals[3]);
        assert!(near(locals[5].rotation, QUARTER), "{:?}", locals[5]);
        assert!(
            near(locals[7].translation, [0.3, -0.4, 0.0]),
            "{:?}",
            locals[7]
        );
        assert!(
            near(locals[1].translation, [0.0, 1.0, 0.0]),
            "{:?}",
            locals[1]
        );
        // Half way in: half the turn.
        let mut d = drawn(&sk);
        overlay(
            &sk,
            &masks,
            &mut d,
            &c,
            &ClipPlay {
                clip: "wave".into(),
                time_s: 1.0,
                weight: 0.5,
                looped: false,
                layer: PlayLayer::UpperBody,
            },
        );
        let locals = &d.pose.locals;
        assert!(
            near(
                locals[3].rotation,
                Quat::from_rotation_z(45f32.to_radians()).to_array()
            ),
            "{:?}",
            locals[3]
        );
        assert!(
            (locals[7].translation[0] - 0.15).abs() < 1e-5,
            "{:?}",
            locals[7]
        );
        // The arms alone: the head does not turn.
        let mut d = drawn(&sk);
        overlay(
            &sk,
            &masks,
            &mut d,
            &c,
            &ClipPlay {
                clip: "wave".into(),
                time_s: 1.0,
                weight: 1.0,
                looped: false,
                layer: PlayLayer::Arms,
            },
        );
        assert!(near(d.pose.locals[3].rotation, [0.0, 0.0, 0.0, 1.0]));
        assert!(near(d.pose.locals[5].rotation, QUARTER));
        // A loop wraps at the clip's duration; no weight, no change.
        let mut d = drawn(&sk);
        overlay(
            &sk,
            &masks,
            &mut d,
            &c,
            &ClipPlay {
                clip: "wave".into(),
                time_s: 2.0,
                weight: 1.0,
                looped: true,
                layer: PlayLayer::Channels,
            },
        );
        assert!(
            near(d.pose.locals[3].rotation, [0.0, 0.0, 0.0, 1.0]),
            "2 s into a loop of 1 s is its start"
        );
        let mut d = drawn(&sk);
        overlay(
            &sk,
            &masks,
            &mut d,
            &c,
            &ClipPlay {
                clip: "wave".into(),
                time_s: 0.5,
                weight: f32::NAN,
                looped: false,
                layer: PlayLayer::Body,
            },
        );
        assert_eq!(
            d.pose, rest,
            "a weight that is not a number changes nothing"
        );
    }
}
