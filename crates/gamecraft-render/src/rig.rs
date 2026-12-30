//! A character's rig: the skeleton a model's skin is posed on, read once from the file by
//! joint name (`docs/design/skeleton.md`, *The stance roles*), with its stance clips and its
//! locomotion clips. A model whose skin is a canonical humanoid (every stance role found by
//! its canonical name, or through the name map its skin declares in
//! `extras.gamecraft.humanoid`) is posed by the renderer from what the simulation has of the
//! body, as the host hands it over each frame ([`BodyMotion`]); any other skinned model is
//! drawn in its bind pose, said once. Built 2026-12-01 (M6, the reader of roles by name).

use crate::getup::GetUpClips;
use crate::keyframes::{Clip, Rig};
use crate::locomotion::{ClipInfo, LocomotionClips};
use crate::model::SkinData;
use crate::pose::{Joint, Leg, Limits, Motion, Roles, Skeleton, StanceClips};
use gamecraft_world::Character;
use gamecraft_world::statemachine::Machine;
use glam::Vec3;
use std::collections::BTreeMap;

/// The canonical joint of the stance role `hips` (`docs/design/skeleton.md`).
pub const HIPS: &str = "pelvis";
/// The canonical joint of the stance role `chest`: the base of the neck.
pub const CHEST: &str = "neck_01";
/// The canonical joint of the stance role `head`.
pub const HEAD: &str = "head";
/// The canonical joint of the stance role `eye`.
pub const EYE: &str = "eyes";
/// The canonical joints of the legs, the character's left first: the hip, the knee and the
/// ankle of each.
pub const LEGS: [[&str; 3]; 2] = [
    ["thigh_l", "calf_l", "foot_l"],
    ["thigh_r", "calf_r", "foot_r"],
];

/// What the simulation has of a character's body, as the host hands it over for a picture
/// ([`crate::WorldRenderer::set_bodies`]): the posture, the velocity over the ground, how far
/// the simulation puts the head end of a lying body ahead of its feet, how fast the facing
/// turns, whether the body is on the ground and its input asks to run, and whether it is in
/// deep water (`crate::swim`). Plain numbers, for the picture only: never hashed, never fed
/// back. With the character's measures and its
/// facing from the world it is the [`Motion`] a pose is taken on ([`BodyMotion::motion`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyMotion {
    /// How upright the body is: a share of the standing height, 0.1 to 1.
    pub upright: f32,
    /// -1 (leaning left) to 1 (leaning right).
    pub lean: f32,
    /// Where the head looks apart from the facing, degrees counter-clockwise.
    pub head_yaw_deg: f32,
    /// Where the head looks, degrees up from level.
    pub head_pitch_deg: f32,
    /// How far the simulation puts a lying body's head end ahead of its feet, metres; 0
    /// upright (the simulation's `reach`).
    pub reach_m: f32,
    /// Metres per second, world axes.
    pub velocity: [f64; 3],
    /// How fast the facing turns, degrees per second, positive counter-clockwise; averaged
    /// over a few ticks by the host, as the simulation turns a character in one.
    pub turn_rate_deg: f32,
    /// On the ground or on a solid.
    pub grounded: bool,
    /// The input asks to run (and the simulation lets it: standing only).
    pub run: bool,
    /// The input holds `aiming`: a character with a weapon in its right hand raises it to the
    /// shoulder (`crate::hold`), the bore following `head_pitch_deg`; else it holds it at the
    /// hip.
    pub aiming: bool,
    /// Where the character sits: in no seat, in the driver's seat or in another
    /// ([`crate::seated`]).
    pub seat: crate::seated::Seat,
    /// The character floats in deep water: the water is its ground ([`crate::swim`]).
    pub swimming: bool,
    /// Its eye is under the surface: a diver, or a body that went under. Where it floats at
    /// the surface with its eye out, this is false.
    pub under_water: bool,
    /// Down and alive, down and dead, or up again from lying down and alive
    /// ([`crate::downpose`]): whether the picture shows it breathe where it lies, or blends
    /// its getting up. `Up` for a character on its feet.
    pub life: crate::downpose::Life,
    /// A body in its hands ([`crate::carry`]): which, in one hand or both, and where the
    /// simulation holds it. `None` with empty hands.
    pub carry: Option<gamecraft_sim::Carry>,
    /// A body that is down in its hold by the shoulders ([`crate::drag`]): the two shoulders
    /// and the middle between them in the character's own frame, where the simulation keeps
    /// them ([`gamecraft_sim::Sim::drag`]). `None` while it drags nothing.
    pub drag: Option<gamecraft_sim::Dragging>,
    /// This body is the one dragged, held by the shoulders ([`gamecraft_sim::Sim::dragging_of`]):
    /// it lies lower than a body on its side, its pelvis and heels on the ground, under the
    /// hands of its holder (`crate::drag`).
    pub dragged: bool,
    /// The upward normal of the ground a body that is dragged and lies without the box of a
    /// fall is on ([`gamecraft_sim::Sim::lying_normal`]): the picture turns it onto that
    /// plane, so it lies on a slope. `None` and it lies level.
    pub dragged_normal: Option<[f64; 3]>,
    /// The seat it is in, whose document may name a clip that poses it, and where its hands go
    /// there ([`gamecraft_sim::Sim::seat_place`]). `None` on foot.
    pub place: Option<gamecraft_sim::SeatPlace>,
    /// It has fallen (`docs/design/death.md`, *The picture*): the simulation's record of the
    /// fall as the picture takes it ([`crate::collapse_pose::Fall::of`]). `None` for a
    /// character that is up, and for one whose `character` has no `collapse`: that one is
    /// drawn as it always was.
    pub fall: Option<crate::collapse_pose::Fall>,
}

impl Default for BodyMotion {
    /// Standing tall and still on the ground, the head straight: what a character is drawn as
    /// when the host says nothing of its body.
    fn default() -> Self {
        BodyMotion {
            upright: 1.0,
            lean: 0.0,
            head_yaw_deg: 0.0,
            head_pitch_deg: 0.0,
            reach_m: 0.0,
            velocity: [0.0; 3],
            turn_rate_deg: 0.0,
            grounded: true,
            run: false,
            aiming: false,
            seat: crate::seated::Seat::None,
            swimming: false,
            under_water: false,
            life: crate::downpose::Life::Up,
            carry: None,
            drag: None,
            dragged: false,
            dragged_normal: None,
            place: None,
            fall: None,
        }
    }
}

impl BodyMotion {
    /// The [`Motion`] of the character of an entity (its standing height and its eye height
    /// from its component) that faces `yaw_deg`, under this body: what a pose is taken on. A
    /// number that is not finite is made safe, as every motion is.
    pub fn motion(self, character: &Character, yaw_deg: f64) -> Motion {
        let (speed_mps, move_dir_deg) =
            Motion::direction_of(self.velocity.map(|v| v as f32), yaw_deg as f32);
        Motion {
            height_m: character.height_m as f32,
            eye_height_m: character.eye_height_m as f32,
            upright: self.upright,
            lean: self.lean,
            head_yaw_deg: self.head_yaw_deg,
            head_pitch_deg: self.head_pitch_deg,
            reach_m: self.reach_m,
            speed_mps,
            move_dir_deg,
            turn_rate_deg: self.turn_rate_deg,
            grounded: self.grounded,
            run: self.run,
            aiming: self.aiming,
            seat: self.seat,
        }
        .sane()
    }
}

/// Which state machine a character's locomotion runs on ([`CharacterRig::of`]): the engine's
/// own graph, or one a pack gives (`graphs/<id>.json`) that the model names in
/// `asset.extras.gamecraft.locomotion_graph` (`docs/design/state-machines.md`, *The
/// animation graph*). A named graph the host did not hand over plays the engine's own, said.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LocomotionGraph<'a> {
    /// The engine's own locomotion graph ([`gamecraft_project::builtin_locomotion`]).
    Builtin,
    /// A pack's graph, read and found valid.
    Pack(&'a Machine),
    /// The model names a graph of this id, and none was handed over: the engine's own plays.
    Missing(&'a str),
}

/// A character's rig: what the renderer poses a model's skin with, built once at load
/// ([`CharacterRig::of`]).
#[derive(Clone, Debug, PartialEq)]
pub struct CharacterRig {
    /// The skeleton: the skin's joints over the file's nodes, the stance roles by name, the
    /// head's centre and radius, the limits.
    pub skeleton: Skeleton,
    /// The stance clips of the file, by upright share.
    pub stance: StanceClips,
    /// The locomotion clips of the file, when it has any; `None` for a file with none.
    pub locomotion: Option<LocomotionClips>,
    /// The get-up clips of the file ([`crate::getup`]): `get_up` and `get_up_supine`, when
    /// it has them.
    pub get_up: GetUpClips,
}

/// Whether the skin is worn on the canonical humanoid: every stance role's joint is there by
/// its canonical name or through the name map `names`. Such a model is gear: drawn in the
/// frame of the character that wears it, with that character's palette, remapped joint by
/// joint by name.
pub fn wearable(skin: &SkinData, names: &BTreeMap<String, String>) -> bool {
    let has = |canonical: &str| {
        let wanted = own(names, canonical);
        skin.names.iter().any(|name| name == wanted)
    };
    has(HIPS) && has(CHEST) && has(HEAD) && has(EYE) && LEGS.iter().flatten().all(|j| has(j))
}

impl CharacterRig {
    /// The rig of the skin `skin` over the nodes `rig` of its file, with the file's `clips`
    /// and what they declare in `extras.gamecraft` (`info`, by clip name). The skin is a
    /// canonical humanoid when every stance role is found by its canonical name
    /// ([`HIPS`], [`CHEST`], [`HEAD`], [`EYE`], [`LEGS`]), through the name map `names` where
    /// it has an entry (`gamecraft_project::skin::name_map`). `top_m` is the top of the
    /// model's box in its bind pose, the model's own units: the head's radius is the top over
    /// the eyes. `graph` is the state machine the locomotion runs on ([`LocomotionGraph`]).
    /// `Err` says why the model is not posed (a role the skin lacks, a skin the name map
    /// misnames, a skeleton that is not sound, a file without stance clips); the sentences for
    /// `asset.list` (the stance clips it lacks, a posture whose head ends far from where the
    /// simulation puts it, what falls back in the locomotion, a graph that was not handed
    /// over) are added to `warnings`.
    #[allow(clippy::too_many_arguments)] // what the file says of itself, each by name
    pub fn of(
        skin: &SkinData,
        rig: &Rig,
        clips: &[Clip],
        names: &BTreeMap<String, String>,
        top_m: f32,
        info: &[(String, ClipInfo)],
        graph: LocomotionGraph<'_>,
        warnings: &mut Vec<String>,
    ) -> Result<CharacterRig, String> {
        let joints: Vec<Joint> = skin
            .joints
            .iter()
            .zip(skin.names.iter().zip(skin.inverse_bind.iter()))
            .map(|(&node, (name, inverse_bind))| Joint {
                node,
                name: name.clone(),
                inverse_bind: *inverse_bind,
            })
            .collect();
        let by_name = |name: &str| joints.iter().position(|j| j.name == name);
        let role = |canonical: &'static str| by_name(own(names, canonical));
        // The name map names joints the skin must have, and not one of them twice.
        let mut seen: BTreeMap<usize, &str> = BTreeMap::new();
        for (canonical, named) in names {
            match by_name(named) {
                None => warnings.push(format!(
                    "the skin's `extras.gamecraft.humanoid` names the joint `{named}` for \\
                     `{canonical}`, and the skin has no joint of that name; the canonical name \\
                     `{canonical}` is looked for instead"
                )),
                Some(at) => {
                    if let Some(first) = seen.insert(at, canonical)
                        && first != canonical.as_str()
                    {
                        warnings.push(format!(
                            "the skin's `extras.gamecraft.humanoid` names the joint `{named}` \\
                             for both `{first}` and `{canonical}`; the first counts"
                        ));
                    }
                }
            }
        }
        let mut roles = Roles::default();
        let mut missing: Vec<&'static str> = Vec::new();
        let mut lacking = |canonical: &'static str, found: Option<usize>| -> Option<usize> {
            found.or_else(|| {
                missing.push(canonical);
                None
            })
        };
        roles.hips = lacking(HIPS, role(HIPS));
        roles.chest = lacking(CHEST, role(CHEST));
        roles.head = lacking(HEAD, role(HEAD));
        roles.eye = lacking(EYE, role(EYE));
        for [hip, knee, foot] in LEGS {
            match (role(hip), role(knee), role(foot)) {
                (Some(h), Some(k), Some(f)) => roles.legs.push(Leg {
                    hip: h,
                    knee: k,
                    foot: f,
                }),
                _ => missing.extend([hip, knee, foot]),
            }
        }
        if !missing.is_empty() {
            return Err(format!(
                "its skin `{}` is not the canonical humanoid skeleton: it has no joint {} \
                 (the names of `docs/design/skeleton.md`, or a name map in the skin's \
                 `extras.gamecraft.humanoid`); it is drawn in its bind pose, standing however \
                 the file has it",
                skin.name.as_deref().unwrap_or(""),
                missing.join(", ")
            ));
        }
        let space = rig.rest_space();
        let at = |joint: usize| {
            joints
                .get(joint)
                .and_then(|j| space.get(j.node))
                .map_or(Vec3::ZERO, |m| m.transform_point3(Vec3::ZERO))
        };
        let (head, eye) = (at(roles.head.unwrap_or(0)), at(roles.eye.unwrap_or(0)));
        let skeleton = Skeleton {
            rig: rig.clone(),
            joints,
            roles,
            head_centre: Vec3::new(head.x, eye.y, head.z),
            head_radius: top_m - eye.y,
            limits: Limits::default(),
        };
        skeleton.check()?;
        let stance = StanceClips::from_clips(rig, clips, &[]);
        if stance.is_empty() {
            return Err(
                "the file has no stance clips (`pose_stand`, `pose_crouch` and `pose_prone`); \\
                 it is drawn in its bind pose, whatever the simulation has its body do"
                    .to_string(),
            );
        }
        // Said once at load: the clips it lacks, and a posture at whose upright share the head
        // ends far from where the simulation puts it (at each clip's share, and between them).
        let keys = stance.keys();
        let mut uprights: Vec<f32> = keys.iter().map(|k| k.upright).collect();
        for pair in keys.windows(2) {
            if let [a, b] = pair {
                uprights.push((a.upright + b.upright) * 0.5);
            }
        }
        let motions: Vec<Motion> = uprights
            .into_iter()
            .map(|upright| Motion {
                upright,
                ..Motion::default()
            })
            .collect();
        warnings.extend(skeleton.stance_report(&stance, &motions));
        let locomotion = match graph {
            LocomotionGraph::Builtin => {
                LocomotionClips::from_clips(&skeleton, &stance, clips, info)
            }
            LocomotionGraph::Pack(machine) => {
                LocomotionClips::from_clips_with(&skeleton, &stance, clips, info, machine)
            }
            LocomotionGraph::Missing(id) => {
                warnings.push(format!(
                    "its `asset.extras.gamecraft.locomotion_graph` names `{id}`, and no graph \
                     of that name was handed to the renderer (the host reads the open \
                     project's packs, `graphs/{id}.json`; graph.list shows what they hold); \
                     the engine's own locomotion graph plays"
                ));
                LocomotionClips::from_clips(&skeleton, &stance, clips, info)
            }
        };
        warnings.extend(locomotion.sentences().iter().cloned());
        let get_up = GetUpClips::of(clips, info);
        Ok(CharacterRig {
            skeleton,
            stance,
            locomotion: (!locomotion.is_empty()).then_some(locomotion),
            get_up,
        })
    }
}

/// A joint's own name in the file: what the name map `names` gives for the canonical name,
/// else the canonical name itself.
fn own<'a>(names: &'a BTreeMap<String, String>, canonical: &'a str) -> &'a str {
    names.get(canonical).map_or(canonical, String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The joints of the file are found by name, and the name map is applied.
    #[test]
    fn the_roles_are_found_by_name() {
        let rig = Rig::default();
        let none = BTreeMap::new();
        let skin = SkinData::default();
        let Err(err) = CharacterRig::of(
            &skin,
            &rig,
            &[],
            &none,
            1.8,
            &[],
            LocomotionGraph::Builtin,
            &mut Vec::new(),
        ) else {
            panic!("a skin without joints is no rig");
        };
        assert!(err.contains("canonical humanoid"), "{err}");
        assert!(err.contains("pelvis"), "{err}");
    }
}
