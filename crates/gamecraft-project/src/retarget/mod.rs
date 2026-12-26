//! Retargeting a captured motion onto a skeleton.
//!
//! A motion capture is a file of joints and frames: a BVH motion, or an animation of a glTF
//! model. A clip that plays on a skeleton is a set of tracks, one a joint, of local rotations
//! (and the root's position). The retargeting turns the first into the second:
//!
//! 1. **The bone map** ([`map`]): which joint of the file is which of the skeleton, by name.
//!    A scheme of names is chosen (or given), and a map as data adds to it.
//! 2. **The file's world poses** ([`Source`]): every joint's position and rotation a frame,
//!    read from the file, in metres.
//! 3. **Facing, scale and root motion**: the capture is turned about Y to face -Z (from
//!    `facing_deg`, else the direction its root travels in, else the file's convention: a BVH
//!    faces +Z, a glTF -Z); it is scaled by the skeleton's leg over the file's; the root's
//!    travel along a straight line is removed, which leaves a clip in place whose `speed_mps`
//!    is the travel's.
//! 4. **Joint by joint**: how far each mapped joint of the file is turned from its rest pose
//!    (`Q(frame) · Q(rest)⁻¹`, in the world) turns the skeleton's joint on top of an aligned
//!    rest pose (the turn that takes the skeleton's bone to the file's). The local rotation is
//!    that world rotation under the parent's; a joint of the skeleton the file has no joint
//!    for keeps its rest rotation and follows its parent.
//! 5. **On the ground, and the contacts**: the lowest foot is put on the ground; a foot is in
//!    contact while it is low and still in the capture's own frame.
//!
//! The clip is never stored: a recipe (the source file, the scheme or the map and the
//! options) rebuilds it ([`Recipe`], [`build`]). Deterministic, pure, no files: the host
//! reads them and hands their bytes over. `docs/design/mocap.md` has the whole of it.

pub mod leg;
pub mod map;
mod source;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::f64::consts::PI;

use gamecraft_math::Portable;
use serde::Serialize;

pub use map::{REQUIRED, Scheme, map_bones};
pub use source::{MAX_KEYS, Trs, embedded_buffers};

/// The most frames a clip may have.
pub const MAX_FRAMES: usize = 20_000;
/// The most joint frames (joints times frames) read of a motion.
pub const MAX_JOINT_FRAMES: usize = 1_000_000;
/// The most nodes a motion source or a skeleton may have.
pub const MAX_SOURCE_JOINTS: usize = 256;
/// The frame rate a glTF animation is sampled at, unless a recipe says another.
pub const DEFAULT_FPS: f64 = 30.0;
/// A foot slower than this, in metres a second, is still.
pub const CONTACT_SPEED_MPS: f64 = 0.25;
/// A foot lower than this, in metres over the capture's floor, is low.
pub const CONTACT_HEIGHT_M: f64 = 0.08;
/// How far the lowest foot of a clip may be from the ground.
pub const GROUND_TOLERANCE_M: f64 = 0.03;
/// How fast a planted foot may slide in the world before the clip's speed and its step are
/// said to disagree.
pub const SLIDE_TOLERANCE_MPS: f64 = 0.25;
/// A foot is a contact only while it is low and still for at least this long: the slowed
/// first and last frames of a swing are not one.
pub const MIN_CONTACT_S: f64 = 0.1;
/// How far a planted foot may wander from where it landed while its contact lasts, metres:
/// the leg is solved to keep it there, and the report says how far it did ([`Pinning::drift_m`]).
/// Further than this the leg could not reach (a capture given a speed it did not walk at).
pub const PIN_TOLERANCE_M: f64 = 0.005;
/// A root that travels at least this far, and ends at least half its path from where it
/// started, faces the way it goes.
const TRAVEL_M: f64 = 0.3;
/// The key of a clip list beside a model (`<model>.clips.json`).
pub const LIST_KEY: &str = "gamecraft_clips";
/// The suffix of a clip list beside a model.
pub const LIST_SUFFIX: &str = ".clips.json";

pub(crate) type Vec3 = [f64; 3];
pub(crate) type Quat = [f64; 4];
pub(crate) const IDENTITY: Quat = [0.0, 0.0, 0.0, 1.0];

fn vadd(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn vsub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn vscale(v: Vec3, s: f64) -> Vec3 {
    [v[0] * s, v[1] * s, v[2] * s]
}

/// `s` with a component that is zero or not a number made one: a scale nobody can divide by.
fn scale_each(s: Vec3) -> Vec3 {
    let safe = |k: usize| {
        let c = s.get(k).copied().unwrap_or(1.0);
        if c.is_finite() && c.abs() > 1e-9 {
            c
        } else {
            1.0
        }
    };
    [safe(0), safe(1), safe(2)]
}

/// `v` times `s`, a component each.
fn vscale_each(v: Vec3, s: Vec3) -> Vec3 {
    let s = scale_each(s);
    [v[0] * s[0], v[1] * s[1], v[2] * s[2]]
}

/// `v` over `s`, a component each: a world offset into the frame of a parent drawn at `s`.
fn vdiv_each(v: Vec3, s: Vec3) -> Vec3 {
    let s = scale_each(s);
    [v[0] / s[0], v[1] / s[1], v[2] / s[2]]
}

fn vdot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn vcross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn vlen(v: Vec3) -> f64 {
    vdot(v, v).sqrt()
}

/// The direction of `v`; `None` when it is too short to have one.
fn vunit(v: Vec3) -> Option<Vec3> {
    let l = vlen(v);
    (l.is_finite() && l > 1e-9).then(|| vscale(v, 1.0 / l))
}

fn qmul(a: Quat, b: Quat) -> Quat {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

fn qconj(q: Quat) -> Quat {
    [-q[0], -q[1], -q[2], q[3]]
}

fn qdot(a: Quat, b: Quat) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3]
}

/// The quaternion turned on a vector.
fn qrot(q: Quat, v: Vec3) -> Vec3 {
    let u = [q[0], q[1], q[2]];
    let t = vcross(u, v);
    let t2 = vcross(u, t);
    [
        v[0] + 2.0 * (q[3] * t[0] + t2[0]),
        v[1] + 2.0 * (q[3] * t[1] + t2[1]),
        v[2] + 2.0 * (q[3] * t[2] + t2[2]),
    ]
}

/// The quaternion of unit length; the identity for one too short to have a direction.
fn qnorm(q: Quat) -> Quat {
    let l = qdot(q, q).sqrt();
    if !l.is_finite() || l < 1e-12 {
        IDENTITY
    } else {
        [q[0] / l, q[1] / l, q[2] / l, q[3] / l]
    }
}

/// The turn about the axis `axis` (0 x, 1 y, 2 z) by `rad` radians.
fn qaxis(axis: usize, rad: f64) -> Quat {
    let (s, c) = (rad / 2.0).psin_cos();
    let mut q = [0.0; 4];
    if let Some(slot) = q.get_mut(axis) {
        *slot = s;
    }
    q[3] = c;
    q
}

/// The shortest turn that takes the unit vector `a` to the unit vector `b`.
fn qbetween(a: Vec3, b: Vec3) -> Quat {
    let d = vdot(a, b);
    if d < -0.999_999 {
        // Opposite: any axis perpendicular to `a` will do.
        let seed = if a[0].abs() < 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let u = vunit(vcross(a, seed)).unwrap_or([1.0, 0.0, 0.0]);
        [u[0], u[1], u[2], 0.0]
    } else {
        let c = vcross(a, b);
        qnorm([c[0], c[1], c[2], 1.0 + d])
    }
}

/// The angle between two rotations of a clip's keys, in degrees (0 to 180): how far apart two
/// poses of a joint are.
pub fn apart_deg(a: [f32; 4], b: [f32; 4]) -> f64 {
    let key = |q: [f32; 4]| qnorm([q[0] as f64, q[1] as f64, q[2] as f64, q[3] as f64]);
    qangle_deg(key(a), key(b))
}

/// The angle between two rotations, in degrees.
fn qangle_deg(a: Quat, b: Quat) -> f64 {
    let d = qdot(qnorm(a), qnorm(b)).abs().clamp(0.0, 1.0);
    2.0 * d.pacos().to_degrees()
}

/// An angle in degrees wound into (-180, 180].
fn wrap_deg(d: f64) -> f64 {
    let w = (d + 180.0).rem_euclid(360.0) - 180.0;
    if w <= -180.0 { 180.0 } else { w }
}

/// A joint of a motion file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceJoint {
    pub name: String,
    /// Its parent, an index into the source's joints; `None` for a root.
    pub parent: Option<usize>,
}

/// A pose in the world: a position and a rotation for each joint of a rig, in metres.
#[derive(Clone, Debug, PartialEq)]
pub struct Rest {
    pub position: Vec<Vec3>,
    pub rotation: Vec<Quat>,
}

/// A frame of a motion: the world pose of every joint.
pub type Pose = Rest;

/// A motion as world poses: what both readers of a file give.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub name: String,
    /// The time of each frame in seconds, from 0.
    pub times: Vec<f64>,
    /// The joints, parents first.
    pub joints: Vec<SourceJoint>,
    /// The rest pose.
    pub rest: Rest,
    /// A pose a frame.
    pub poses: Vec<Pose>,
    /// How far the file's own frame is from facing -Z: 180 for a BVH (it faces +Z), 0 for a
    /// glTF (it faces -Z).
    pub conventional_facing_deg: f64,
    /// What was cut or left out in the reading.
    pub notes: Vec<String>,
}

impl Source {
    /// The children of a joint, in the file's order.
    pub fn children(&self, joint: usize) -> impl Iterator<Item = usize> + '_ {
        self.joints
            .iter()
            .enumerate()
            .filter(move |(_, j)| j.parent == Some(joint))
            .map(|(i, _)| i)
    }
}

/// A joint of the skeleton a clip is retargeted onto.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetJoint {
    pub name: String,
    /// Its parent, an index into the target's joints; `None` for a root.
    pub parent: Option<usize>,
}

/// A skeleton: its joints, parents first, and their rest pose in the world, in metres, Y up,
/// facing -Z.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub name: String,
    pub joints: Vec<TargetJoint>,
    pub rest: Rest,
    /// The scale of each joint in the world (a model drawn at 0.01 for its centimetres).
    pub scale: Vec<Vec3>,
}

impl Target {
    /// GameCraft's canonical skeleton, at the rest pose of
    /// `tools/characters/canonical-humanoid.json`.
    pub fn canonical() -> Target {
        let joints: Vec<TargetJoint> = crate::canonical::JOINTS
            .iter()
            .map(|(name, parent)| TargetJoint {
                name: (*name).to_string(),
                parent: *parent,
            })
            .collect();
        let rest = Rest {
            position: crate::canonical::REST.to_vec(),
            rotation: vec![IDENTITY; joints.len()],
        };
        let scale = vec![[1.0; 3]; joints.len()];
        Target {
            name: "canonical".to_string(),
            joints,
            rest,
            scale,
        }
    }

    /// The skeleton of a glTF model: every node, with the names a joint map beside the model
    /// gives them (`{"their name": "canonical name"}`), at the rest pose of the file.
    pub fn of_gltf(
        doc: &gltf::Document,
        joint_map: Option<&BTreeMap<String, String>>,
    ) -> Result<Target, String> {
        let nodes: Vec<gltf::Node> = doc.nodes().collect();
        if nodes.len() > MAX_SOURCE_JOINTS {
            return Err(format!(
                "the model has {} nodes, more than the {} a skeleton is read with",
                nodes.len(),
                MAX_SOURCE_JOINTS
            ));
        }
        let parents = source::parents_of(&nodes);
        let order = source::parents_first(&nodes, &parents);
        let mut new_index = vec![None; nodes.len()];
        let mut joints = Vec::with_capacity(order.len());
        for (new, old) in order.iter().copied().enumerate() {
            let node = nodes
                .get(old)
                .ok_or_else(|| format!("node {old}: the file has not"))?;
            if let Some(slot) = new_index.get_mut(old) {
                *slot = Some(new);
            }
            let own = node
                .name()
                .map(str::to_string)
                .unwrap_or_else(|| format!("node {old}"));
            joints.push(TargetJoint {
                name: joint_map.and_then(|m| m.get(&own)).cloned().unwrap_or(own),
                parent: parents
                    .get(old)
                    .copied()
                    .flatten()
                    .and_then(|p| new_index.get(p).copied().flatten()),
            });
        }
        let trs: Vec<Trs> = order
            .iter()
            .map(|old| {
                nodes
                    .get(*old)
                    .ok_or_else(|| format!("node {old}: the file has not"))
                    .and_then(|n| source::node_trs(n, *old))
            })
            .collect::<Result<_, _>>()?;
        let mut rest = Rest {
            position: vec![[0.0; 3]; joints.len()],
            rotation: vec![IDENTITY; joints.len()],
        };
        let mut scale = vec![[1.0; 3]; joints.len()];
        let parents: Vec<Option<usize>> = joints.iter().map(|j| j.parent).collect();
        source::forward(&parents, &trs, None, 0.0, &mut |i, p, q, s| {
            if let Some(slot) = rest.position.get_mut(i) {
                *slot = p;
            }
            if let Some(slot) = rest.rotation.get_mut(i) {
                *slot = q;
            }
            if let Some(slot) = scale.get_mut(i) {
                *slot = s;
            }
        });
        Ok(Target {
            name: "model".to_string(),
            joints,
            rest,
            scale,
        })
    }

    /// The skeleton of a model file (a `.glb`, or a `.gltf` whose files `resource` gives by
    /// their path relative to its folder): the file's nodes with the names a rig is read by,
    /// which are the skin's own `extras.gamecraft.humanoid` and what the check found through
    /// the joint map beside the model (`joint_map`, [`crate::rig_check::JOINT_MAP_SUFFIX`]),
    /// the other way round. An error says why the model has no skeleton to put a motion on.
    pub fn of_model(
        bytes: &[u8],
        resource: &dyn Fn(&str) -> Option<Vec<u8>>,
        joint_map: Option<&[u8]>,
    ) -> Result<Target, String> {
        let report = crate::model_check::check(bytes, resource, joint_map, "the model");
        if !report.readable {
            return Err(report
                .problems
                .first()
                .cloned()
                .unwrap_or_else(|| "the model cannot be read".to_string()));
        }
        let unreadable = |why: String| format!("the model cannot be read: {why}");
        let (doc, _) = crate::model::open(bytes).map_err(unreadable)?;
        let json = crate::model::split_glb(bytes).map_err(unreadable)?.0;
        let Some(check) = report.skins.first() else {
            return Err(
                "the model has no skin, so it has no skeleton to put a motion on".to_string(),
            );
        };
        let mut names = crate::skin::name_map(json, check.skin);
        for (canonical, own) in crate::rig_check::canonical_to_own(check) {
            names.entry(canonical).or_insert(own);
        }
        let own_to_canonical: BTreeMap<String, String> = names
            .into_iter()
            .map(|(canonical, own)| (own, canonical))
            .collect();
        Target::of_gltf(&doc, Some(&own_to_canonical))
    }

    /// The skeleton of a BVH file, at its rest pose (its offsets), in metres.
    pub fn of_bvh(motion: &crate::bvh::Motion, unit_m: f64) -> Result<Target, String> {
        let source = Source::from_bvh(motion, "rest", unit_m)?;
        let scale = vec![[1.0; 3]; source.joints.len()];
        Ok(Target {
            name: "bvh".to_string(),
            joints: source
                .joints
                .into_iter()
                .map(|j| TargetJoint {
                    name: j.name,
                    parent: j.parent,
                })
                .collect(),
            rest: source.rest,
            scale,
        })
    }

    /// The joint of a name; `None` when the skeleton has it not.
    pub fn index(&self, name: &str) -> Option<usize> {
        self.joints.iter().position(|j| j.name == name)
    }

    /// The children of a joint.
    pub fn children(&self, joint: usize) -> impl Iterator<Item = usize> + '_ {
        self.joints
            .iter()
            .enumerate()
            .filter(move |(_, j)| j.parent == Some(joint))
            .map(|(i, _)| i)
    }

    /// Whether `joint` is `of` or under it.
    pub fn is_under(&self, joint: usize, of: usize) -> bool {
        let mut at = Some(joint);
        for _ in 0..self.joints.len().saturating_add(1) {
            match at {
                Some(i) if i == of => return true,
                Some(i) => at = self.joints.get(i).and_then(|j| j.parent),
                None => return false,
            }
        }
        false
    }

    /// The rest rotation of a joint in its parent's frame.
    fn rest_local_rotation(&self, joint: usize) -> Quat {
        let own = self.rest.rotation.get(joint).copied().unwrap_or(IDENTITY);
        match self
            .joints
            .get(joint)
            .and_then(|j| j.parent)
            .and_then(|p| self.rest.rotation.get(p).copied())
        {
            None => own,
            Some(p) => qmul(qconj(p), own),
        }
    }

    /// Where the joint stands in its parent's frame at rest.
    fn rest_local_offset(&self, joint: usize) -> Vec3 {
        let own = self.rest.position.get(joint).copied().unwrap_or([0.0; 3]);
        match self.joints.get(joint).and_then(|j| j.parent).and_then(|p| {
            self.rest
                .rotation
                .get(p)
                .zip(self.rest.position.get(p))
                .zip(self.scale.get(p))
        }) {
            None => own,
            Some(((q, p), s)) => vdiv_each(qrot(qconj(*q), vsub(own, *p)), *s),
        }
    }

    /// The length of the legs at rest (a thigh and a shin a side, both sides averaged), by
    /// the canonical names `thigh_*`, `calf_*` and `foot_*`.
    pub fn leg_length_m(&self) -> Option<f64> {
        let side = |thigh: &str, calf: &str, foot: &str| -> Option<f64> {
            let p = |name: &str| {
                self.index(name)
                    .and_then(|i| self.rest.position.get(i).copied())
            };
            let (t, c, f) = (p(thigh)?, p(calf)?, p(foot)?);
            Some(vlen(vsub(c, t)) + vlen(vsub(f, c)))
        };
        let left = side("thigh_l", "calf_l", "foot_l");
        let right = side("thigh_r", "calf_r", "foot_r");
        match (left, right) {
            (Some(l), Some(r)) => Some((l + r) / 2.0),
            (l, r) => l.or(r),
        }
    }

    /// The tracks of a clip by the joint of this skeleton they move; an error naming the
    /// joint and the nearest one of the skeleton for a track that moves none.
    pub fn bind<'a>(&self, clip: &'a Clip) -> Result<Vec<Bound<'a>>, String> {
        let names: Vec<&str> = self.joints.iter().map(|j| j.name.as_str()).collect();
        let mut bound: Vec<Bound> = vec![Bound::NONE; self.joints.len()];
        for track in &clip.tracks {
            let i = self.index(&track.joint).ok_or_else(|| {
                gamecraft_world::statemachine::nearest(&track.joint, &names).map_or_else(
                    || format!("track `{}` moves no joint of the skeleton", track.joint),
                    |near| {
                        format!(
                            "track `{}` moves no joint of the skeleton; the nearest is `{near}`",
                            track.joint
                        )
                    },
                )
            })?;
            if let Some(slot) = bound.get_mut(i) {
                if track.rotation.is_empty() {
                    slot.translation = Some(track);
                } else {
                    slot.rotation = Some(track);
                }
            }
        }
        Ok(bound)
    }

    /// The world pose of every joint at a frame of a clip bound with [`Target::bind`]: a
    /// joint with a track takes the track's key, another keeps its rest.
    pub fn pose(&self, bound: &[Bound], frame: usize) -> (Vec<Vec3>, Vec<Quat>) {
        let n = self.joints.len();
        let mut position = vec![[0.0; 3]; n];
        let mut rotation = vec![IDENTITY; n];
        for i in 0..n {
            let parent = self
                .joints
                .get(i)
                .and_then(|j| j.parent)
                .and_then(|p| position.get(p).zip(rotation.get(p)).zip(self.scale.get(p)))
                .map_or(([0.0; 3], IDENTITY, [1.0; 3]), |((p, q), s)| (*p, *q, *s));
            let (pp, pq, ps) = parent;
            let bound = bound.get(i);
            let offset = bound
                .and_then(|b| b.translation)
                .and_then(|t| t.translation.get(frame).copied())
                .map_or_else(
                    || self.rest_local_offset(i),
                    |t| [t[0] as f64, t[1] as f64, t[2] as f64],
                );
            let local = bound
                .and_then(|b| b.rotation)
                .and_then(|t| t.rotation.get(frame).copied())
                .map_or_else(
                    || self.rest_local_rotation(i),
                    |q| qnorm([q[0] as f64, q[1] as f64, q[2] as f64, q[3] as f64]),
                );
            if let Some(slot) = position.get_mut(i) {
                *slot = vadd(pp, qrot(pq, vscale_each(offset, ps)));
            }
            if let Some(slot) = rotation.get_mut(i) {
                *slot = qnorm(qmul(pq, local));
            }
        }
        (position, rotation)
    }

    /// Whether a joint is a foot (`foot_*`, `ball_*`) or is under one.
    fn is_foot_or_under(&self, joint: usize) -> bool {
        let name = self.joints.get(joint).map_or("", |j| j.name.as_str());
        name.starts_with("foot_")
            || name.starts_with("ball_")
            || (0..self.joints.len()).any(|k| {
                self.joints
                    .get(k)
                    .is_some_and(|j| j.name.starts_with("foot_"))
                    && self.is_under(joint, k)
            })
    }

    /// The joints of the feet, by name.
    fn feet(&self) -> Vec<(String, usize)> {
        self.joints
            .iter()
            .enumerate()
            .filter(|(_, j)| j.name.starts_with("foot_"))
            .map(|(i, j)| (j.name.clone(), i))
            .collect()
    }

    /// How high a foot (and what is under it) stands at a pose: its lowest point.
    fn foot_height(&self, foot: usize, position: &[Vec3]) -> Option<f64> {
        (0..self.joints.len())
            .filter(|i| *i == foot || self.is_under(*i, foot))
            .filter_map(|i| position.get(i).map(|p| p[1]))
            .fold(None, |low: Option<f64>, y| {
                Some(low.map_or(y, |l| l.min(y)))
            })
    }

    /// The lowest a foot stands at rest: the skeleton's ground level.
    fn ground_m(&self) -> f64 {
        let low = (0..self.joints.len())
            .filter(|i| self.is_foot_or_under(*i))
            .filter_map(|i| self.rest.position.get(i).map(|p| p[1]))
            .fold(f64::INFINITY, f64::min);
        if low.is_finite() { low } else { 0.0 }
    }
}

/// The tracks of a clip that move one joint of a skeleton: its translation, its rotation,
/// or both (the root).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bound<'a> {
    pub translation: Option<&'a Track>,
    pub rotation: Option<&'a Track>,
}

impl<'a> Bound<'a> {
    const NONE: Bound<'a> = Bound {
        translation: None,
        rotation: None,
    };
}

/// A track of a clip: the keys of one joint, its rotation or its translation.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// The joint of the skeleton, by name.
    pub joint: String,
    /// A unit quaternion a key (x, y, z, w); empty for a translation track.
    pub rotation: Vec<[f32; 4]>,
    /// A position a key, in the joint's parent frame, metres; empty for a rotation track.
    pub translation: Vec<[f32; 3]>,
}

impl Track {
    fn json(&self) -> serde_json::Value {
        use serde_json::json;
        if !self.rotation.is_empty() {
            json!({"joint": self.joint, "rotation": self.rotation})
        } else {
            json!({"joint": self.joint, "translation": self.translation})
        }
    }
}

/// A clip: tracks keyed a frame, and how a body playing it moves.
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub name: String,
    /// How fast the body moves forward while the clip plays, metres a second.
    pub speed_mps: f64,
    /// How fast the body turns while the clip plays, degrees a second (a heading: clockwise
    /// seen from above is positive).
    pub turn_rate_deg: f64,
    /// Whether the last key flows into the first.
    pub loop_: bool,
    /// The time of each key in seconds, from 0.
    pub times: Vec<f32>,
    pub tracks: Vec<Track>,
}

impl Clip {
    /// Its frames (keys).
    pub fn frames(&self) -> usize {
        self.times.len()
    }

    /// Its duration: the time of its last key.
    pub fn duration(&self) -> f64 {
        self.times.last().copied().unwrap_or(0.0) as f64
    }

    /// The track of a joint.
    pub fn track(&self, joint: &str) -> Option<&Track> {
        self.tracks.iter().find(|t| t.joint == joint)
    }

    /// The clip as the JSON of a clip file (`gamecraft_clip` 1).
    pub fn to_json(&self) -> serde_json::Value {
        use serde_json::json;
        json!({
            "gamecraft_clip": 1,
            "name": self.name,
            "speed_mps": self.speed_mps,
            "turn_rate_deg": self.turn_rate_deg,
            "loop": self.loop_,
            "times": self.times,
            "tracks": self.tracks.iter().map(Track::json).collect::<Vec<_>>(),
        })
    }

    /// The clip in the JSON of a clip file.
    pub fn from_json(value: &serde_json::Value) -> Result<Clip, String> {
        use serde_json::Value;
        let bad = |why: String| format!("the clip file: {why}");
        let object = value
            .as_object()
            .ok_or_else(|| bad("it is not a JSON object".into()))?;
        if object.get("gamecraft_clip").and_then(Value::as_u64) != Some(1) {
            return Err(bad("`gamecraft_clip` is 1 in a clip file".into()));
        }
        let known = [
            "gamecraft_clip",
            "name",
            "speed_mps",
            "turn_rate_deg",
            "loop",
            "times",
            "tracks",
        ];
        for key in object.keys() {
            if !known.contains(&key.as_str()) {
                return Err(bad(format!(
                    "`{key}` is not a key of a clip file; the nearest is `{}`",
                    gamecraft_world::statemachine::nearest(key, &known).unwrap_or("name")
                )));
            }
        }
        let text = |what: &str| -> Result<String, String> {
            object
                .get(what)
                .and_then(Value::as_str)
                .map(String::from)
                .ok_or_else(|| format!("the clip file: `{what}` is missing or not text"))
        };
        let number = |what: &str, default: f64| -> Result<f64, String> {
            match object.get(what) {
                None => Ok(default),
                Some(v) => v
                    .as_f64()
                    .ok_or_else(|| format!("the clip file: `{what}` is not a number")),
            }
        };
        let name = text("name")?;
        if name.trim().is_empty() {
            return Err(bad("`name` is empty".into()));
        }
        let speed_mps = number("speed_mps", 0.0)?;
        let turn_rate_deg = number("turn_rate_deg", 0.0)?;
        if !speed_mps.is_finite() || speed_mps < 0.0 || !turn_rate_deg.is_finite() {
            return Err(bad(format!(
                "`speed_mps` {speed_mps} is not a speed of 0 m/s or more, or `turn_rate_deg` is \
                 not a number"
            )));
        }
        let loop_ = match object.get("loop") {
            None => false,
            Some(v) => v
                .as_bool()
                .ok_or_else(|| bad("`loop` is not true or false".into()))?,
        };
        let times_json = object
            .get("times")
            .and_then(Value::as_array)
            .ok_or_else(|| bad("`times` is missing or not a list".into()))?;
        if times_json.is_empty() || times_json.len() > MAX_FRAMES {
            return Err(bad(format!(
                "`times` has {} keys; a clip has 1 to {MAX_FRAMES}",
                times_json.len()
            )));
        }
        let mut times = Vec::with_capacity(times_json.len());
        for v in times_json {
            let t = v
                .as_f64()
                .ok_or_else(|| bad("a time is not a number".into()))?;
            if !t.is_finite() {
                return Err(bad("a time is not a finite number".into()));
            }
            times.push(t as f32);
        }
        if times.first().copied().unwrap_or(1.0).abs() > 1e-3
            || times.iter().zip(times.iter().skip(1)).any(|(a, b)| b <= a)
        {
            return Err(bad("`times` does not start at 0 and go up".into()));
        }
        let tracks_json = object
            .get("tracks")
            .and_then(Value::as_array)
            .ok_or_else(|| bad("`tracks` is missing or not a list".into()))?;
        if tracks_json.is_empty() || tracks_json.len() > MAX_SOURCE_JOINTS {
            return Err(bad(format!(
                "`tracks` has {} tracks; a clip has 1 to {MAX_SOURCE_JOINTS}",
                tracks_json.len()
            )));
        }
        let mut values = 0_usize;
        let mut tracks = Vec::with_capacity(tracks_json.len());
        for (t, track_json) in tracks_json.iter().enumerate() {
            let what = format!("track {t}");
            let track = track_json
                .as_object()
                .ok_or_else(|| bad(format!("{what} is not an object")))?;
            let joint = track
                .get("joint")
                .and_then(Value::as_str)
                .ok_or_else(|| bad(format!("{what} has no `joint`")))?;
            let track_keys = ["joint", "rotation", "translation"];
            for key in track.keys() {
                if !track_keys.contains(&key.as_str()) {
                    return Err(bad(format!(
                        "{what}: `{key}` is not a key of a track; the nearest is `{}`",
                        gamecraft_world::statemachine::nearest(key, &track_keys).unwrap_or("joint")
                    )));
                }
            }
            let mut read = |path: &str, width: usize| -> Result<Vec<[f32; 4]>, String> {
                let rows = track
                    .get(path)
                    .and_then(Value::as_array)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let mut out = Vec::with_capacity(rows.len());
                for row in rows {
                    let row = row
                        .as_array()
                        .ok_or_else(|| bad(format!("{what}: a key of `{path}` is not a list")))?;
                    if row.len() != width {
                        return Err(bad(format!(
                            "{what}: a key of `{path}` has {} numbers, not {width}",
                            row.len()
                        )));
                    }
                    let mut key = [0.0_f32; 4];
                    for (k, v) in row.iter().enumerate() {
                        let v = v.as_f64().ok_or_else(|| {
                            bad(format!("{what}: a key of `{path}` is not a number"))
                        })?;
                        if let Some(slot) = key.get_mut(k) {
                            *slot = v as f32;
                        }
                    }
                    out.push(key);
                }
                values = values.saturating_add(out.len().saturating_mul(width));
                Ok(out)
            };
            let rotation = read("rotation", 4)?;
            let translation = read("translation", 3)?;
            if rotation.is_empty() == translation.is_empty() {
                return Err(bad(format!(
                    "{what} (`{joint}`): a track has a `rotation` or a `translation`, not both \
                     and not neither"
                )));
            }
            let n = times.len();
            if rotation.len().max(translation.len()) != n {
                return Err(bad(format!(
                    "{what} (`{joint}`) has {} keys for {n} times",
                    rotation.len().max(translation.len())
                )));
            }
            if values > 4_000_000 {
                return Err(bad(
                    "the tracks hold more than the 4000000 numbers read".into()
                ));
            }
            if !rotation.is_empty() {
                let mut unit = Vec::with_capacity(rotation.len());
                for q in rotation {
                    let l = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
                    if !l.is_finite() || (l - 1.0).abs() > 0.05 {
                        return Err(bad(format!(
                            "{what} (`{joint}`): a key of `rotation` is not a unit quaternion \
                             (within 5 percent)"
                        )));
                    }
                    // A key within a rounding of unit is kept as it is: a clip written by the
                    // engine reads back equal to itself.
                    if (l - 1.0).abs() > 1e-6 {
                        unit.push([q[0] / l, q[1] / l, q[2] / l, q[3] / l]);
                    } else {
                        unit.push(q);
                    }
                }
                tracks.push(Track {
                    joint: joint.to_string(),
                    rotation: unit,
                    translation: Vec::new(),
                });
            } else {
                let translation = translation
                    .into_iter()
                    .map(|p| [p[0], p[1], p[2]])
                    .collect();
                tracks.push(Track {
                    joint: joint.to_string(),
                    rotation: Vec::new(),
                    translation,
                });
            }
        }
        Ok(Clip {
            name,
            speed_mps,
            turn_rate_deg,
            loop_,
            times,
            tracks,
        })
    }
}

/// What a retargeting takes: the scheme or the map, and the numbers a recipe may give.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    /// The naming of the file's joints; without one, the scheme that maps the most joints.
    pub scheme: Option<Scheme>,
    /// A map as data: the file's names to the skeleton's.
    pub map: BTreeMap<String, String>,
    /// The turn about Y, in degrees (counter-clockwise seen from above), that makes the file
    /// face -Z.
    pub facing_deg: Option<f64>,
    /// The scale from the file to the skeleton, instead of by the legs.
    pub scale: Option<f64>,
    /// How fast the body moves while the clip plays, instead of the root's travel.
    pub speed_mps: Option<f64>,
    /// Whether the last key flows into the first, instead of what the poses say.
    pub loop_: Option<bool>,
    /// A foot slower than this is still.
    pub contact_speed_mps: f64,
    /// A foot lower than this is low.
    pub contact_height_m: f64,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            scheme: None,
            map: BTreeMap::new(),
            facing_deg: None,
            scale: None,
            speed_mps: None,
            loop_: None,
            contact_speed_mps: CONTACT_SPEED_MPS,
            contact_height_m: CONTACT_HEIGHT_M,
        }
    }
}

/// A foot on the ground from `from_s` to `to_s`, and how fast it slides in the world while
/// the body moves at the clip's speed.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Contact {
    pub foot: String,
    pub from_s: f64,
    pub to_s: f64,
    pub slide_mps: f64,
}

/// What a retargeting found: the map, the numbers, and what was left out.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Report {
    pub name: String,
    /// The scheme the file's names were read with.
    pub scheme: String,
    /// Each joint of the file and the joint of the skeleton it became, in the file's order.
    pub mapped: Vec<(String, String)>,
    /// The canonical joints the file names that the skeleton has not.
    pub not_in_skeleton: Vec<String>,
    /// The joints of the file that map to nothing, and so are not moved.
    pub unmapped: Vec<String>,
    /// The joints of the skeleton the clip does not move.
    pub still: Vec<String>,
    pub source_leg_m: f64,
    pub skeleton_leg_m: f64,
    pub scale: f64,
    pub facing_deg: f64,
    pub facing_from: String,
    pub frames: usize,
    pub fps: f64,
    pub duration_s: f64,
    pub root_travel_m: f64,
    pub speed_mps: f64,
    pub speed_from: String,
    pub turn_rate_deg: f64,
    #[serde(rename = "loop")]
    pub loops: bool,
    pub loop_from: String,
    pub seam_m: f64,
    pub seam_deg: f64,
    /// The feet the leg was solved to keep where they landed while they were planted
    /// ([`leg::pin`]), and how far each stayed from its place.
    pub pinned: Vec<leg::Pinning>,
    pub contacts: Vec<Contact>,
    pub notes: Vec<String>,
}

/// Retargets a motion onto a skeleton, and says what it did.
pub fn retarget(
    source: &Source,
    target: &Target,
    name: &str,
    options: &Options,
) -> Result<(Clip, Report), String> {
    if name.trim().is_empty() {
        return Err("`name` is empty".into());
    }
    for (value, what, lo, hi) in [
        (options.facing_deg, "facing_deg", -3600.0, 3600.0),
        (options.scale, "scale", 0.01, 100.0),
        (options.speed_mps, "speed_mps", 0.0, 100.0),
        (
            Some(options.contact_speed_mps),
            "contact_speed_mps",
            0.0,
            10.0,
        ),
        (Some(options.contact_height_m), "contact_height_m", 0.0, 1.0),
    ] {
        if let Some(v) = value
            && !(v.is_finite() && lo <= v && v <= hi)
        {
            return Err(format!("{what} {v} is not a number between {lo} and {hi}"));
        }
    }
    let names: Vec<String> = source.joints.iter().map(|j| j.name.clone()).collect();
    let mapping = map_bones(&names, target, options.scheme, &options.map)?;
    let frames = source.times.len();
    if frames == 0 || source.poses.len() != frames {
        return Err("the motion has no frames".into());
    }
    let n = target.joints.len();
    let mut from_target: Vec<Option<usize>> = vec![None; n];
    for (j, to) in mapping.bones.to_target.iter().enumerate() {
        if let Some(i) = to
            && let Some(slot) = from_target.get_mut(*i)
        {
            *slot = Some(j);
        }
    }
    // A canonical joint and the joint of the file mapped to it.
    let pair = |canonical: &str| -> Result<(usize, usize), String> {
        let i = target
            .index(canonical)
            .ok_or_else(|| format!("the skeleton has no joint `{canonical}`"))?;
        let j = from_target
            .get(i)
            .copied()
            .flatten()
            .ok_or_else(|| format!("`{canonical}`: no joint of the file is that joint"))?;
        Ok((i, j))
    };
    let at = |rest: &Rest, i: usize| rest.position.get(i).copied().unwrap_or([0.0; 3]);

    // The legs.
    let mut source_leg = 0.0;
    for (thigh, calf, foot) in [
        ("thigh_l", "calf_l", "foot_l"),
        ("thigh_r", "calf_r", "foot_r"),
    ] {
        let (_, jt) = pair(thigh)?;
        let (_, jc) = pair(calf)?;
        let (_, jf) = pair(foot)?;
        source_leg += vlen(vsub(at(&source.rest, jc), at(&source.rest, jt)))
            + vlen(vsub(at(&source.rest, jf), at(&source.rest, jc)));
    }
    let source_leg_m = source_leg / 2.0;
    if !(source_leg_m.is_finite() && source_leg_m > 1e-6) {
        return Err(
            "the file's legs have no length: its thigh, calf and foot stand at one point".into(),
        );
    }
    let skeleton_leg_m = target
        .leg_length_m()
        .ok_or("the skeleton's legs have no length (no thigh_l, calf_l and foot_l)")?;
    let scale = options.scale.unwrap_or(skeleton_leg_m / source_leg_m);

    // The root's travel, and the facing.
    let (root_i, root_j) = pair("pelvis")?;
    let t0 = source.times.first().copied().unwrap_or(0.0);
    let duration = (source.times.get(frames - 1).copied().unwrap_or(t0) - t0).max(0.0);
    let root_at = |f: usize| {
        source
            .poses
            .get(f)
            .and_then(|p| p.position.get(root_j))
            .copied()
            .unwrap_or([0.0; 3])
    };
    let first = root_at(0);
    let last = root_at(frames - 1);
    let net = [last[0] - first[0], last[2] - first[2]];
    let mut path = 0.0;
    for f in 1..frames {
        let (a, b) = (root_at(f - 1), root_at(f));
        path += ((b[0] - a[0]) * (b[0] - a[0]) + (b[2] - a[2]) * (b[2] - a[2])).sqrt();
    }
    let net_len = (net[0] * net[0] + net[1] * net[1]).sqrt();
    let traveling = path >= TRAVEL_M && net_len >= 0.5 * path;
    let (yaw, facing_deg, facing_from) = if let Some(deg) = options.facing_deg {
        (deg * PI / 180.0, wrap_deg(deg), "given")
    } else if traveling {
        // The heading of the travel from +Z towards +X; the turn that takes it to -Z.
        let heading = net[0].patan2(net[1]);
        let yaw = PI - heading;
        (yaw, wrap_deg(yaw * 180.0 / PI), "the root's travel")
    } else {
        let deg = source.conventional_facing_deg;
        (deg * PI / 180.0, wrap_deg(deg), "the file's convention")
    };
    let ry = qaxis(1, yaw);
    let ry_inv = qconj(ry);

    // The swing of each mapped joint: the turn taking the skeleton's bone to the file's, in
    // the file's rest pose, after the facing.
    let mut swings: Vec<Option<Quat>> = vec![None; source.joints.len()];
    for j in 0..source.joints.len() {
        let Some(i) = mapping.bones.to_target.get(j).copied().flatten() else {
            continue;
        };
        // A child of the file's joint mapped to a child of the skeleton's: the lowest one.
        let mut child_pair: Option<(usize, usize)> = None;
        for c in source.children(j) {
            if let Some(ic) = mapping.bones.to_target.get(c).copied().flatten() {
                let is_child_of_i = target.joints.get(ic).and_then(|t| t.parent) == Some(i);
                if is_child_of_i && child_pair.is_none_or(|(_, best)| ic < best) {
                    child_pair = Some((c, ic));
                }
            }
        }
        let (d_source, d_target) = match child_pair {
            Some((c, ic)) => (
                vunit(vsub(at(&source.rest, c), at(&source.rest, j))),
                vunit(vsub(at(&target.rest, ic), at(&target.rest, i))),
            ),
            None => {
                // The bone of either side by itself: its first child with an offset, or (on
                // the canonical skeleton) the joint the bone runs to.
                let own = |s: &Source| {
                    s.children(j)
                        .find_map(|c| vunit(vsub(at(&s.rest, c), at(&s.rest, j))))
                };
                let theirs = target
                    .children(i)
                    .find_map(|c| vunit(vsub(at(&target.rest, c), at(&target.rest, i))))
                    .or_else(|| {
                        crate::canonical::tip_of(target.joints.get(i)?.name.as_str())
                            .and_then(|tip| target.index(tip))
                            .and_then(|c| vunit(vsub(at(&target.rest, c), at(&target.rest, i))))
                    });
                (own(source), theirs)
            }
        };
        if let (Some(d_source), Some(d_target)) = (d_source, d_target)
            && let Some(slot) = swings.get_mut(j)
        {
            *slot = Some(qbetween(d_target, qrot(ry, d_source)));
        }
    }
    // A joint without a bone of its own (a leaf) takes the swing of the nearest joint above it.
    for j in 0..source.joints.len() {
        if mapping.bones.to_target.get(j).copied().flatten().is_none() {
            continue;
        }
        let known = swings.get(j).copied().flatten().is_some();
        if !known {
            let mut at = source.joints.get(j).and_then(|joint| joint.parent);
            let mut found = IDENTITY;
            for _ in 0..source.joints.len().saturating_add(1) {
                let Some(a) = at else { break };
                if let Some(swing) = swings.get(a).copied().flatten() {
                    found = swing;
                    break;
                }
                at = source.joints.get(a).and_then(|joint| joint.parent);
            }
            if let Some(slot) = swings.get_mut(j) {
                *slot = Some(found);
            }
        }
    }

    // A frame: the world rotation of every joint of the skeleton, and the local keys.
    let l_rest: Vec<Quat> = (0..n).map(|i| target.rest_local_rotation(i)).collect();
    let mut root_keys: Vec<[f32; 3]> = Vec::with_capacity(frames);
    let mut rotation_keys: Vec<Vec<[f32; 4]>> = vec![Vec::new(); n];
    let mut headings: Vec<f64> = Vec::with_capacity(frames);
    let mut stray = 0.0_f64;
    for f in 0..frames {
        let pose = source
            .poses
            .get(f)
            .ok_or("a frame of the motion is missing")?;
        let mut w = vec![IDENTITY; n];
        for i in 0..n {
            let parent_w = target
                .joints
                .get(i)
                .and_then(|t| t.parent)
                .and_then(|p| w.get(p).copied())
                .unwrap_or(IDENTITY);
            let world = match from_target.get(i).copied().flatten() {
                Some(j) => {
                    let rest_q = source.rest.rotation.get(j).copied().unwrap_or(IDENTITY);
                    let turn = qmul(
                        pose.rotation.get(j).copied().unwrap_or(IDENTITY),
                        qconj(rest_q),
                    );
                    let turn = qmul(ry, qmul(turn, ry_inv));
                    let swing = swings.get(j).copied().flatten().unwrap_or(IDENTITY);
                    let aligned = qmul(
                        swing,
                        target.rest.rotation.get(i).copied().unwrap_or(IDENTITY),
                    );
                    if i == root_i {
                        let forward = qrot(turn, [0.0, 0.0, -1.0]);
                        headings.push(forward[0].patan2(-forward[2]).to_degrees());
                    }
                    qnorm(qmul(turn, aligned))
                }
                None => qnorm(qmul(parent_w, l_rest.get(i).copied().unwrap_or(IDENTITY))),
            };
            if let Some(slot) = w.get_mut(i) {
                *slot = world;
            }
        }
        for i in 0..n {
            if from_target.get(i).copied().flatten().is_none() {
                continue;
            }
            let parent_w = target
                .joints
                .get(i)
                .and_then(|t| t.parent)
                .and_then(|p| w.get(p).copied())
                .unwrap_or(IDENTITY);
            let local = qnorm(qmul(qconj(parent_w), w.get(i).copied().unwrap_or(IDENTITY)));
            if let Some(keys) = rotation_keys.get_mut(i) {
                keys.push([
                    local[0] as f32,
                    local[1] as f32,
                    local[2] as f32,
                    local[3] as f32,
                ]);
            }
        }
        // The root: its travel along the straight line from its first to its last position
        // is taken out; what is left is in place.
        let p = root_at(f);
        let u = if frames > 1 {
            f as f64 / (frames as f64 - 1.0)
        } else {
            0.0
        };
        let rel = [
            p[0] - first[0] - u * net[0],
            p[1] - first[1],
            p[2] - first[2] - u * net[1],
        ];
        stray = stray.max((rel[0] * rel[0] + rel[2] * rel[2]).sqrt());
        let world = vadd(at(&target.rest, root_i), vscale(qrot(ry, rel), scale));
        let local = match target
            .joints
            .get(root_i)
            .and_then(|t| t.parent)
            .and_then(|p| {
                target
                    .rest
                    .rotation
                    .get(p)
                    .zip(target.rest.position.get(p))
                    .zip(target.scale.get(p))
            }) {
            None => world,
            Some(((q, pp), s)) => vdiv_each(qrot(qconj(*q), vsub(world, *pp)), *s),
        };
        root_keys.push([local[0] as f32, local[1] as f32, local[2] as f32]);
    }

    let times: Vec<f32> = source
        .times
        .iter()
        .map(|t| ((t - t0).max(0.0)) as f32)
        .collect();
    let mut tracks = Vec::with_capacity(n + 1);
    tracks.push(Track {
        joint: target
            .joints
            .get(root_i)
            .map_or(String::from("pelvis"), |t| t.name.clone()),
        rotation: Vec::new(),
        translation: root_keys.clone(),
    });
    for (i, keys) in rotation_keys.iter().enumerate() {
        if keys.is_empty() {
            continue;
        }
        let joint = target
            .joints
            .get(i)
            .map_or_else(|| format!("joint {i}"), |t| t.name.clone());
        tracks.push(Track {
            joint,
            rotation: keys.clone(),
            translation: Vec::new(),
        });
    }
    // The clip travels on the skeleton's legs: the capture's path, scaled.
    let travel = path * scale;
    let speed = options.speed_mps.unwrap_or(if traveling && duration > 0.0 {
        travel / duration
    } else {
        0.0
    });
    let speed_from = match options.speed_mps {
        Some(_) => "given",
        None if traveling => "the root's travel",
        None => "no travel: the capture is in place",
    };
    let mut clip = Clip {
        name: name.to_string(),
        speed_mps: speed,
        turn_rate_deg: if duration > 0.0 {
            wrap_deg(
                headings.last().copied().unwrap_or(0.0) - headings.first().copied().unwrap_or(0.0),
            ) / duration
        } else {
            0.0
        },
        loop_: false,
        times,
        tracks,
    };

    // A planted foot is pinned by the leg where it landed: a direction copied joint for
    // joint lands it elsewhere every frame on a skeleton of other proportions (the
    // synthetic walk slides 7 cm/s). The capture itself says when a foot is planted
    // (`source_runs`: its foot low and still in its own world), whatever the copying made of
    // it, and while it is, the leg is solved to keep the ankle still in the world the body
    // walks through at the clip's speed.
    let runs = source_runs(
        source,
        &from_target,
        &Capture {
            feet: target.feet(),
            forward: qrot(ry_inv, [0.0, 0.0, -1.0]),
            traveling,
            scale,
            speed,
            height_m: options.contact_height_m,
            still_mps: options.contact_speed_mps,
        },
    );
    // The way the body walks in the clip: the capture's travel, turned; -Z for a capture in
    // place, which faces the way it is made to.
    let travel_dir = if traveling && net_len > 1e-9 {
        vunit(qrot(ry, [net[0], 0.0, net[1]])).unwrap_or([0.0, 0.0, -1.0])
    } else {
        [0.0, 0.0, -1.0]
    };
    let (pinned, mut pin_notes) = if runs.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        leg::pin(&mut clip, target, &runs, speed, travel_dir)?
    };

    // On the ground: the lowest foot of the clip on the skeleton is put at the level the feet
    // have at rest.
    let feet = target.feet();
    let ground = target.ground_m();
    let shift = {
        let bound = target.bind(&clip)?;
        let lowest = (0..frames)
            .filter_map(|f| {
                let (position, _) = target.pose(&bound, f);
                feet.iter()
                    .filter_map(|(_, i)| target.foot_height(*i, &position))
                    .reduce(f64::min)
            })
            .fold(f64::INFINITY, f64::min);
        if lowest.is_finite() {
            ground - lowest
        } else {
            0.0
        }
    };
    if shift.abs() > 1e-9 {
        let local_shift = match target
            .joints
            .get(root_i)
            .and_then(|t| t.parent)
            .and_then(|p| target.rest.rotation.get(p).zip(target.scale.get(p)))
        {
            None => [0.0, shift, 0.0],
            Some((q, s)) => vdiv_each(qrot(qconj(*q), [0.0, shift, 0.0]), *s),
        };
        for key in &mut root_keys {
            *key = [
                key[0] + local_shift[0] as f32,
                key[1] + local_shift[1] as f32,
                key[2] + local_shift[2] as f32,
            ];
        }
        if let Some(track) = clip.tracks.first_mut() {
            track.translation = root_keys.clone();
        }
    }
    let bound = target.bind(&clip)?;
    let seam_m = vlen(vsub(
        target
            .pose(&bound, frames - 1)
            .0
            .get(root_i)
            .copied()
            .unwrap_or([0.0; 3]),
        target
            .pose(&bound, 0)
            .0
            .get(root_i)
            .copied()
            .unwrap_or([0.0; 3]),
    ));
    let seam_deg = clip
        .tracks
        .iter()
        .filter(|track| track.rotation.len() > 1)
        .map(|track| {
            let (a, b) = (
                track
                    .rotation
                    .first()
                    .copied()
                    .unwrap_or([0.0, 0.0, 0.0, 1.0]),
                track
                    .rotation
                    .last()
                    .copied()
                    .unwrap_or([0.0, 0.0, 0.0, 1.0]),
            );
            qangle_deg(
                [a[0] as f64, a[1] as f64, a[2] as f64, a[3] as f64],
                [b[0] as f64, b[1] as f64, b[2] as f64, b[3] as f64],
            )
        })
        .fold(0.0, f64::max);

    // The contacts, on the skeleton: a foot low on the ground and still in the world while
    // the body moves at the clip's speed. A foot low for a while without a contact is said.
    let mut notes = source.notes.clone();
    notes.append(&mut pin_notes);
    for pin in &pinned {
        if pin.drift_m > PIN_TOLERANCE_M {
            notes.push(format!(
                "`{}` was planted from {:.2} to {:.2} s and came {:.0} mm from where it landed \
                 at its worst: the leg could not reach (a leg stretched straight, or a speed \
                 the capture did not walk at)",
                pin.foot,
                pin.from_s,
                pin.to_s,
                pin.drift_m * 1000.0
            ));
        }
    }
    let mut contacts = Vec::new();
    for (foot, from, to, slide) in low_runs(
        target,
        &bound,
        &clip.times,
        speed,
        options.contact_height_m,
        Some(options.contact_speed_mps),
    ) {
        contacts.push(Contact {
            foot,
            from_s: clip.times.get(from).copied().unwrap_or(0.0) as f64,
            to_s: clip.times.get(to.saturating_sub(1)).copied().unwrap_or(0.0) as f64,
            slide_mps: slide,
        });
    }
    if contacts.is_empty() {
        let longest = low_runs(
            target,
            &bound,
            &clip.times,
            speed,
            options.contact_height_m,
            None,
        )
        .into_iter()
        .max_by_key(|(_, from, to, _)| to.saturating_sub(*from));
        if let Some((foot, from, to, slide)) = longest {
            if !traveling && options.speed_mps.is_none() {
                notes.push(
                    "no foot is still: the capture is in place and `speed_mps` is 0, so its \
                     planted feet move at the speed of its step; give `speed_mps`"
                        .into(),
                );
            } else {
                notes.push(format!(
                    "no foot is still while planted: ``{foot}`` is low from {:.2} to {:.2} s \
                     and slides {slide:.2} m/s in the world, so the clip's speed and its step \
                     disagree",
                    clip.times.get(from).copied().unwrap_or(0.0),
                    clip.times.get(to.saturating_sub(1)).copied().unwrap_or(0.0),
                ));
            }
        }
    }

    // The seam says whether the clip closes, unless the recipe says.
    clip.loop_ = options.loop_.unwrap_or(seam_m < 0.05 && seam_deg < 20.0);
    let loop_from = if options.loop_.is_some() {
        "given"
    } else {
        "the first and last pose"
    };

    // The lists for the report.
    let mut mapped = Vec::new();
    let mut unmapped = Vec::new();
    for (j, joint) in source.joints.iter().enumerate() {
        match mapping.bones.to_target.get(j).copied().flatten() {
            Some(i) => mapped.push((
                joint.name.clone(),
                target
                    .joints
                    .get(i)
                    .map_or_else(|| format!("joint {i}"), |t| t.name.clone()),
            )),
            None => unmapped.push(joint.name.clone()),
        }
    }
    let still: Vec<String> = rotation_keys
        .iter()
        .enumerate()
        .filter(|(_, keys)| keys.is_empty())
        .filter_map(|(i, _)| target.joints.get(i).map(|t| t.name.clone()))
        .collect();
    for canonical in &mapping.not_in_skeleton {
        let theirs: Vec<String> = source
            .joints
            .iter()
            .filter(|joint| {
                !options.map.contains_key(&joint.name)
                    && mapping.scheme.canonical(&joint.name) == Some(canonical.as_str())
            })
            .map(|joint| joint.name.clone())
            .collect();
        notes.push(format!(
            "the skeleton has no `{canonical}`, so the file's {} is not moved",
            list_names(&theirs)
        ));
    }
    if !traveling && options.speed_mps.is_none() {
        notes.push(
            "the capture is in place (its root does not travel): `speed_mps` is 0 unless the \
             recipe gives it"
                .into(),
        );
    }
    if stray > 0.1 {
        notes.push(format!(
            "the root strays up to {stray:.2} m from the straight line between its first and \
             last position: the capture turns, and the clip is not quite in place"
        ));
    }
    let fps = if duration > 0.0 && frames > 1 {
        (frames as f64 - 1.0) / duration
    } else {
        0.0
    };
    let report = Report {
        name: name.to_string(),
        scheme: mapping.scheme.name().to_string(),
        mapped,
        not_in_skeleton: mapping.not_in_skeleton.clone(),
        unmapped,
        still,
        source_leg_m,
        skeleton_leg_m,
        scale,
        facing_deg,
        facing_from: facing_from.to_string(),
        frames,
        fps,
        duration_s: duration,
        root_travel_m: travel,
        speed_mps: speed,
        speed_from: speed_from.to_string(),
        turn_rate_deg: clip.turn_rate_deg,
        loops: clip.loop_,
        loop_from: loop_from.to_string(),
        seam_m,
        seam_deg,
        pinned,
        contacts,
        notes,
    };
    Ok((clip, report))
}

/// `a`, `b` and `c` for a list of names, each in backticks.
pub(crate) fn list_names(names: &[String]) -> String {
    let said = |n: &str| format!("`{}`", n.trim());
    match names.split_last() {
        None => "nothing".to_string(),
        Some((last, [])) => said(last),
        Some((last, rest)) => {
            let all: Vec<String> = rest.iter().map(|n| said(n)).collect();
            format!("{} and {}", all.join(", "), said(last))
        }
    }
}

/// The runs of a foot low on the ground in a bound clip, with how fast the foot slides in
/// the world while the body moves at `speed` (metres a second, the mean over the run):
/// the foot's name, its first frame, the frame after its last one, and the slide. With
/// `still_mps`, a frame is in a run only while the foot is also that still in the world (a
/// contact); without it, every low frame is (a swing that lifts less than the height too).
fn low_runs(
    target: &Target,
    bound: &[Bound],
    times: &[f32],
    speed: f64,
    height_m: f64,
    still_mps: Option<f64>,
) -> Vec<(String, usize, usize, f64)> {
    let frames = times.len();
    let ground = target.ground_m();
    let feet = target.feet();
    let mut low: Vec<Vec<bool>> = vec![Vec::with_capacity(frames); feet.len()];
    let mut at: Vec<Vec<Vec3>> = vec![Vec::with_capacity(frames); feet.len()];
    for f in 0..frames {
        let (position, _) = target.pose(bound, f);
        for (k, (_, i)) in feet.iter().enumerate() {
            let h = target.foot_height(*i, &position).unwrap_or(f64::INFINITY);
            if let Some(slot) = low.get_mut(k) {
                slot.push(h - ground <= height_m);
            }
            if let Some(slot) = at.get_mut(k) {
                slot.push(position.get(*i).copied().unwrap_or([0.0; 3]));
            }
        }
    }
    let time = |f: usize| times.get(f).copied().unwrap_or(0.0) as f64;
    // The foot's velocity in the world at a frame: central inside the clip, one-sided at
    // its ends.
    let velocity = |k: usize, p: &[Vec3]| -> Option<Vec3> {
        let (a, b) = match (k.checked_sub(1), (k + 1 < frames).then_some(k + 1)) {
            (Some(a), Some(b)) => (a, b),
            (None, Some(b)) => (k, b),
            (Some(a), None) => (a, k),
            (None, None) => return None,
        };
        let dt = (time(b) - time(a)).max(1e-6);
        let v = vscale(vsub(p.get(b).copied()?, p.get(a).copied()?), 1.0 / dt);
        Some(vadd(v, [0.0, 0.0, -speed]))
    };
    let mut runs = Vec::new();
    for (k, (name, _)) in feet.iter().enumerate() {
        let (Some(lows), Some(p)) = (low.get(k), at.get(k)) else {
            continue;
        };
        let still = |f: usize| match still_mps {
            None => true,
            Some(limit) => velocity(f, p).is_some_and(|v| vlen(v) <= limit),
        };
        let mut start: Option<usize> = None;
        for f in 0..=frames {
            let on = f < frames && lows.get(f) == Some(&true) && still(f);
            match (on, start) {
                (true, None) => start = Some(f),
                (false, Some(s)) => {
                    start = None;
                    if time(f.saturating_sub(1)) - time(s) < MIN_CONTACT_S {
                        continue;
                    }
                    let slides: Vec<f64> =
                        (s..f).filter_map(|m| velocity(m, p).map(vlen)).collect();
                    let slide = if slides.is_empty() {
                        0.0
                    } else {
                        slides.iter().sum::<f64>() / slides.len() as f64
                    };
                    runs.push((name.clone(), s, f, slide));
                }
                _ => {}
            }
        }
    }
    runs
}

/// How the capture is read when its contacts are found ([`source_runs`]).
struct Capture {
    /// The feet of the skeleton, with the joint of the file each was.
    feet: Vec<(String, usize)>,
    /// The way the body walks in the capture's own frame (its facing after the turn is -Z).
    forward: Vec3,
    /// Whether the root travels: the capture's world is the one it walks through.
    traveling: bool,
    /// The capture's scale onto the skeleton.
    scale: f64,
    /// The clip's speed: what a capture in place walks at.
    speed: f64,
    /// A foot lower than this over the capture's floor, scaled, is low.
    height_m: f64,
    /// A foot slower than this in the world is still.
    still_mps: f64,
}

/// The contacts of the capture itself, by its own feet: for each foot of the skeleton
/// (`capture.feet`) a joint of the file is (`from_target`); that joint and the joints under
/// it are low over the capture's floor (within `height_m`, the capture scaled onto the
/// skeleton), and still in the capture's world when its root travels, or in the world it
/// walks through at its speed when it is in place (along `forward`), for [`MIN_CONTACT_S`] or
/// more. Each run is the foot's name on the skeleton, its first frame and the frame after its
/// last one.
fn source_runs(source: &Source, from_target: &[Option<usize>], capture: &Capture) -> Vec<leg::Run> {
    let Capture {
        feet,
        forward,
        traveling,
        scale,
        speed,
        height_m,
        still_mps,
    } = capture;
    let (traveling, scale, speed, height_m, still_mps) =
        (*traveling, *scale, *speed, *height_m, *still_mps);
    let frames = source.poses.len();
    let time = |f: usize| source.times.get(f).copied().unwrap_or(0.0);
    // The lowest a joint of the file stands, itself and what is under it, at a frame.
    let lowest = |joint: usize, f: usize| -> Option<f64> {
        let pose = source.poses.get(f)?;
        (0..source.joints.len())
            .filter(|i| {
                let mut at = Some(*i);
                for _ in 0..source.joints.len().saturating_add(1) {
                    match at {
                        Some(a) if a == joint => return true,
                        Some(a) => at = source.joints.get(a).and_then(|j| j.parent),
                        None => return false,
                    }
                }
                false
            })
            .filter_map(|i| pose.position.get(i).map(|p| p[1]))
            .reduce(f64::min)
    };
    let floor = (0..frames)
        .filter_map(|f| {
            feet.iter()
                .filter_map(|(_, i)| from_target.get(*i).copied().flatten())
                .filter_map(|j| lowest(j, f))
                .reduce(f64::min)
        })
        .fold(f64::INFINITY, f64::min);
    let mut runs = Vec::new();
    for (name, foot) in feet {
        let Some(joint) = from_target.get(*foot).copied().flatten() else {
            continue;
        };
        let at: Vec<Option<Vec3>> = (0..frames)
            .map(|f| {
                source
                    .poses
                    .get(f)
                    .and_then(|p| p.position.get(joint).copied())
            })
            .collect();
        let low: Vec<bool> = (0..frames)
            .map(|f| lowest(joint, f).is_some_and(|h| (h - floor) * scale <= height_m))
            .collect();
        // The foot's velocity in the capture's world at a frame: central inside the
        // capture, one-sided at its ends; a capture in place walks at `speed`.
        let still = |f: usize| -> bool {
            let (a, b) = match (f.checked_sub(1), (f + 1 < frames).then_some(f + 1)) {
                (Some(a), Some(b)) => (a, b),
                (None, Some(b)) => (f, b),
                (Some(a), None) => (a, f),
                (None, None) => return false,
            };
            let dt = (time(b) - time(a)).max(1e-6);
            let (Some(pa), Some(pb)) = (at.get(a).copied().flatten(), at.get(b).copied().flatten())
            else {
                return false;
            };
            let v = if traveling {
                vscale(vsub(pb, pa), scale / dt)
            } else {
                vadd(vscale(vsub(pb, pa), scale / dt), vscale(*forward, speed))
            };
            vlen(v) <= still_mps
        };
        let mut start: Option<usize> = None;
        for f in 0..=frames {
            let on = f < frames && low.get(f) == Some(&true) && still(f);
            match (on, start) {
                (true, None) => start = Some(f),
                (false, Some(s)) => {
                    start = None;
                    if time(f.saturating_sub(1)) - time(s) < MIN_CONTACT_S {
                        continue;
                    }
                    runs.push(leg::Run {
                        foot: name.clone(),
                        from: s,
                        to: f,
                    });
                }
                _ => {}
            }
        }
    }
    runs
}

/// What [`check`] found.
#[derive(Clone, Debug, Default, Serialize, PartialEq)]
pub struct Verdict {
    /// What is wrong with the clip, in sentences; empty when it is well.
    pub problems: Vec<String>,
    /// How high the lowest foot of the clip stands over the skeleton's ground at its lowest.
    pub lowest_foot_m: f64,
    /// How far the root's last key is from its first.
    pub seam_m: f64,
    /// How far, in degrees, the last pose is from the first.
    pub seam_deg: f64,
    /// The runs of a foot low on the ground, with how fast it slides in the world.
    pub planted: Vec<Contact>,
}

impl Verdict {
    /// Whether the clip has no problem.
    pub fn ok(&self) -> bool {
        self.problems.is_empty()
    }
}

/// Checks a clip against a skeleton: its tracks name its joints, its keys are whole and unit,
/// its feet reach the ground, its planted feet are still in the world while the body moves
/// at the clip's speed, and a looping clip closes.
pub fn check(clip: &Clip, target: &Target, contact_height_m: f64) -> Result<Verdict, String> {
    let bound = target.bind(clip)?;
    let mut verdict = Verdict::default();
    let frames = clip.frames();
    let finite = |v: f32| v.is_finite();
    for track in &clip.tracks {
        let keys = track.rotation.len().max(track.translation.len());
        if keys != frames {
            verdict.problems.push(format!(
                "track `{}` has {keys} keys for {frames} times",
                track.joint
            ));
        }
        if track
            .rotation
            .iter()
            .any(|q| !q.iter().copied().all(finite))
            || track
                .translation
                .iter()
                .any(|p| !p.iter().copied().all(finite))
        {
            verdict.problems.push(format!(
                "track `{}` has a key that is not a number",
                track.joint
            ));
        }
        if let Some(bad) = track.rotation.iter().position(|q| {
            let l = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
            !(l - 1.0).abs().le(&0.01)
        }) {
            verdict.problems.push(format!(
                "track `{}`: key {bad} is not a unit quaternion",
                track.joint
            ));
        }
    }
    if clip.times.first().copied().unwrap_or(1.0).abs() > 1e-3
        || clip
            .times
            .iter()
            .zip(clip.times.iter().skip(1))
            .any(|(a, b)| b <= a)
    {
        verdict
            .problems
            .push("`times` does not start at 0 and go up".into());
    }
    // The seam.
    verdict.seam_m = {
        let root = clip.tracks.iter().find(|t| !t.translation.is_empty());
        match root.and_then(|t| t.translation.first().zip(t.translation.last())) {
            Some((a, b)) => {
                let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
                (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() as f64
            }
            None => 0.0,
        }
    };
    verdict.seam_deg = clip
        .tracks
        .iter()
        .filter(|t| t.rotation.len() > 1)
        .filter_map(|t| t.rotation.first().zip(t.rotation.last()))
        .map(|(a, b)| {
            qangle_deg(
                [a[0] as f64, a[1] as f64, a[2] as f64, a[3] as f64],
                [b[0] as f64, b[1] as f64, b[2] as f64, b[3] as f64],
            )
        })
        .fold(0.0, f64::max);
    if clip.loop_ && verdict.seam_deg > 20.0 {
        verdict.problems.push(format!(
            "the clip does not close: its last pose is {:.0} degrees from its first",
            verdict.seam_deg
        ));
    }
    // The feet on the ground, and the planted feet still.
    let feet = target.feet();
    if feet.is_empty() {
        verdict.problems.push(
            "the skeleton has no joint named `foot_*`, so the ground and the planted feet are \
             not checked"
                .into(),
        );
        return Ok(verdict);
    }
    let ground = target.ground_m();
    let mut lowest = f64::INFINITY;
    for f in 0..frames {
        let (position, _) = target.pose(&bound, f);
        for (_, i) in &feet {
            lowest = lowest.min(target.foot_height(*i, &position).unwrap_or(f64::INFINITY));
        }
    }
    verdict.lowest_foot_m = if lowest.is_finite() {
        lowest - ground
    } else {
        0.0
    };
    if verdict.lowest_foot_m > GROUND_TOLERANCE_M {
        verdict.problems.push(format!(
            "the clip floats: its lowest foot is {:.1} cm over the ground",
            verdict.lowest_foot_m * 100.0
        ));
    } else if verdict.lowest_foot_m < -GROUND_TOLERANCE_M {
        verdict.problems.push(format!(
            "the clip sinks: its lowest foot is {:.1} cm under the ground",
            -verdict.lowest_foot_m * 100.0
        ));
    }
    // Planted: low, and still in the world within the tolerance.
    let planted = low_runs(
        target,
        &bound,
        &clip.times,
        clip.speed_mps,
        contact_height_m,
        Some(SLIDE_TOLERANCE_MPS),
    );
    verdict.planted = planted
        .iter()
        .map(|(foot, from, to, slide)| Contact {
            foot: foot.clone(),
            from_s: clip.times.get(*from).copied().unwrap_or(0.0) as f64,
            to_s: clip.times.get(to.saturating_sub(1)).copied().unwrap_or(0.0) as f64,
            slide_mps: *slide,
        })
        .collect();
    // A foot low for a while but never still in that while: the clip's speed and its step
    // disagree, or a capture in place was imported without a speed.
    for (foot, from, to, slide) in low_runs(
        target,
        &bound,
        &clip.times,
        clip.speed_mps,
        contact_height_m,
        None,
    ) {
        if to.saturating_sub(from) < 3 || planted.iter().any(|(_, a, b, _)| *a >= from && *b <= to)
        {
            continue;
        }
        verdict.problems.push(format!(
            "`{foot}` is low from {:.2} to {:.2} s but never still: it slides {slide:.2} m/s \
             in the world at speed_mps {:.2}, so the clip's speed and its step disagree (or \
             a capture in place was imported without a speed)",
            clip.times.get(from).copied().unwrap_or(0.0),
            clip.times.get(to.saturating_sub(1)).copied().unwrap_or(0.0),
            clip.speed_mps
        ));
    }
    for planted in &verdict.planted {
        if planted.slide_mps > SLIDE_TOLERANCE_MPS {
            verdict.problems.push(format!(
                "`{}` slides {:.2} m/s while planted at speed_mps {:.2}: the clip's speed and \
                 its step disagree",
                planted.foot, planted.slide_mps, clip.speed_mps
            ));
        }
    }
    Ok(verdict)
}

/// One clip of a clip list beside a model: how to rebuild it.
#[derive(Clone, Debug, PartialEq)]
pub struct Recipe {
    pub name: String,
    /// A motion file (BVH, GLB or glTF) beside the model, to retarget.
    pub source: Option<String>,
    /// A clip file beside the model (`gamecraft_clip` 1), as it is: played under the recipe's
    /// `name`, whatever name its own clip has.
    pub clip: Option<String>,
    /// Which animation of a glTF source: its name, or its number from 0.
    pub animation: Option<String>,
    /// The length of a BVH file's unit in metres (0.01 for centimetres).
    pub unit_m: Option<f64>,
    /// The frame rate a glTF source is sampled at (30).
    pub fps: Option<f64>,
    /// The moments of a get-up clip ([`crate::skin::Moments`]; `docs/design/animation.md`,
    /// *Down and alive, and getting up*): `interruptible_s` and `weight_bearing_s`, in front
    /// of what the file says of a clip of the same name.
    pub get_up: crate::skin::Moments,
    /// When the left hand holds which part of a weapon the clip reloads
    /// ([`crate::skin::HandSpan`]; `docs/design/held-weapon.md`, *A reload the body plays*).
    pub left_hand: Vec<crate::skin::HandSpan>,
    /// What the clip is as a fall ([`crate::clip_falls`]; `docs/design/death.md`), in front of
    /// its name; `None` where the recipe says nothing.
    pub fall: Option<crate::clip_falls::FallSaid>,
    pub options: Options,
}

const RECIPE_KEYS: [&str; 18] = [
    "name",
    "source",
    "clip",
    "animation",
    "unit_m",
    "fps",
    "scheme",
    "map",
    "facing_deg",
    "scale",
    "speed_mps",
    "loop",
    "contact_speed_mps",
    "contact_height_m",
    "interruptible_s",
    "weight_bearing_s",
    "left_hand",
    "fall",
];

/// The most a recipe's moments may be, seconds: as a least time of a graph's state.
pub const MAX_MOMENT_S: f64 = 3600.0;

impl Recipe {
    /// The recipe as the JSON of a clip list.
    pub fn to_json(&self) -> serde_json::Value {
        use serde_json::{Map, Value, json};
        let mut object = Map::new();
        object.insert("name".to_string(), Value::from(self.name.clone()));
        let mut put = |key: &str, value: Option<Value>| {
            if let Some(value) = value {
                object.insert(key.to_string(), value);
            }
        };
        put("source", self.source.clone().map(Value::from));
        put("clip", self.clip.clone().map(Value::from));
        put("animation", self.animation.clone().map(Value::from));
        put("unit_m", self.unit_m.map(Value::from));
        put("fps", self.fps.map(Value::from));
        put(
            "interruptible_s",
            self.get_up.interruptible_s.map(Value::from),
        );
        put(
            "weight_bearing_s",
            self.get_up.weight_bearing_s.map(Value::from),
        );
        put(
            "left_hand",
            (!self.left_hand.is_empty()).then(|| {
                let spans = self.left_hand.iter();
                spans.map(crate::skin::HandSpan::to_json).collect()
            }),
        );
        put(
            "fall",
            self.fall.as_ref().map(crate::clip_falls::FallSaid::to_json),
        );
        put("scheme", self.options.scheme.map(|s| Value::from(s.name())));
        put("facing_deg", self.options.facing_deg.map(Value::from));
        put("scale", self.options.scale.map(Value::from));
        put("speed_mps", self.options.speed_mps.map(Value::from));
        put("loop", self.options.loop_.map(Value::from));
        put(
            "contact_speed_mps",
            (self.options.contact_speed_mps != CONTACT_SPEED_MPS)
                .then(|| Value::from(self.options.contact_speed_mps)),
        );
        put(
            "contact_height_m",
            (self.options.contact_height_m != CONTACT_HEIGHT_M)
                .then(|| Value::from(self.options.contact_height_m)),
        );
        if !self.options.map.is_empty() {
            object.insert("map".to_string(), json!(self.options.map));
        }
        Value::Object(object)
    }

    /// A recipe in the JSON of a clip list; `at` names it in an error.
    pub fn from_json(value: &serde_json::Value, at: &str) -> Result<Recipe, String> {
        use serde_json::Value;
        let bad = |why: String| format!("{at}: {why}");
        let object = value
            .as_object()
            .ok_or_else(|| bad("it is not a JSON object".into()))?;
        for key in object.keys() {
            if !RECIPE_KEYS.contains(&key.as_str()) {
                return Err(bad(format!(
                    "`{key}` is not a key of a clip; the nearest is `{}`",
                    gamecraft_world::statemachine::nearest(key, &RECIPE_KEYS).unwrap_or("name")
                )));
            }
        }
        let text = |what: &str| -> Result<Option<String>, String> {
            match object.get(what) {
                None => Ok(None),
                Some(Value::String(s)) => Ok(Some(s.clone())),
                Some(_) => Err(bad(format!("`{what}` is not text"))),
            }
        };
        let number = |what: &str, lo: f64, hi: f64| -> Result<Option<f64>, String> {
            match object.get(what) {
                None => Ok(None),
                Some(v) => match v.as_f64() {
                    Some(x) if x.is_finite() && lo <= x && x <= hi => Ok(Some(x)),
                    _ => Err(bad(format!(
                        "`{what}` is not a number between {lo} and {hi}"
                    ))),
                },
            }
        };
        let name = text("name")?.ok_or_else(|| bad("`name` is missing".into()))?;
        if name.trim().is_empty() {
            return Err(bad("`name` is empty".into()));
        }
        let source = text("source")?;
        let clip = text("clip")?;
        match (&source, &clip) {
            (Some(_), Some(_)) => {
                return Err(bad(
                    "give `source` (a motion file to retarget) or `clip` (a clip file), not both"
                        .into(),
                ));
            }
            (None, None) => {
                return Err(bad(
                    "give `source` (a motion file to retarget) or `clip` (a clip file)".into(),
                ));
            }
            _ => {}
        }
        let scheme =
            match object.get("scheme") {
                None => None,
                Some(Value::String(s)) => Some(Scheme::parse(s).ok_or_else(|| {
                    bad(format!("`scheme` {s:?} is not one of {}", Scheme::names()))
                })?),
                Some(_) => return Err(bad("`scheme` is not text".into())),
            };
        let mut map = BTreeMap::new();
        if let Some(entries) = object.get("map") {
            let entries = entries.as_object().ok_or_else(|| {
                bad("`map` is not an object of {\"their name\": \"canonical name\"}".into())
            })?;
            if entries.len() > 1024 {
                return Err(bad("`map` has more than 1024 entries".into()));
            }
            for (their, canonical) in entries {
                let canonical = canonical
                    .as_str()
                    .ok_or_else(|| bad(format!("`map`: `{their}` is not text")))?;
                if their.trim().is_empty() || canonical.trim().is_empty() {
                    return Err(bad(format!(
                        "`map`: `{their}` and its joint are not both named"
                    )));
                }
                map.insert(their.clone(), canonical.to_string());
            }
        }
        let loop_ = match object.get("loop") {
            None => None,
            Some(v) => Some(
                v.as_bool()
                    .ok_or_else(|| bad("`loop` is not true or false".into()))?,
            ),
        };
        let left_hand = match object.get("left_hand") {
            None => Vec::new(),
            Some(value) => match crate::skin::hand_spans(value) {
                (spans, said) if said.is_empty() => spans,
                (_, said) => return Err(bad(said.join("; "))),
            },
        };
        Ok(Recipe {
            name,
            source,
            clip,
            animation: text("animation")?,
            unit_m: number("unit_m", 1e-6, 100.0)?,
            fps: number("fps", 1.0, 240.0)?,
            get_up: crate::skin::Moments {
                interruptible_s: number("interruptible_s", 0.0, MAX_MOMENT_S)?,
                weight_bearing_s: number("weight_bearing_s", 0.0, MAX_MOMENT_S)?,
            },
            left_hand,
            fall: object
                .get("fall")
                .map(|value| crate::clip_falls::FallSaid::from_json(value).map_err(&bad))
                .transpose()?,
            options: Options {
                scheme,
                map,
                facing_deg: number("facing_deg", -3600.0, 3600.0)?,
                scale: number("scale", 0.01, 100.0)?,
                speed_mps: number("speed_mps", 0.0, 100.0)?,
                loop_,
                contact_speed_mps: number("contact_speed_mps", 0.0, 10.0)?
                    .unwrap_or(CONTACT_SPEED_MPS),
                contact_height_m: number("contact_height_m", 0.0, 1.0)?.unwrap_or(CONTACT_HEIGHT_M),
            },
        })
    }
}

/// A clip list beside a model (`<model>.clips.json`): its recipes, in order.
pub fn read_list(bytes: &[u8]) -> Result<Vec<Recipe>, String> {
    let value: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|e| format!("the clip list is not JSON: {e}"))?;
    let bad = |why: String| format!("the clip list: {why}");
    let object = value
        .as_object()
        .ok_or_else(|| bad("it is not a JSON object".into()))?;
    if object.get(LIST_KEY).and_then(serde_json::Value::as_u64) != Some(1) {
        return Err(bad(format!("`{LIST_KEY}` is 1 in a clip list")));
    }
    let keys = [LIST_KEY, "clips"];
    for key in object.keys() {
        if !keys.contains(&key.as_str()) {
            return Err(bad(format!(
                "`{key}` is not a key of a clip list; the nearest is `{}`",
                gamecraft_world::statemachine::nearest(key, &keys).unwrap_or("clips")
            )));
        }
    }
    let clips = object
        .get("clips")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| bad("`clips` is missing or not a list".into()))?;
    if clips.len() > MAX_SOURCE_JOINTS {
        return Err(bad(format!(
            "`clips` lists {} clips; at most {MAX_SOURCE_JOINTS} are read",
            clips.len()
        )));
    }
    clips
        .iter()
        .enumerate()
        .map(|(i, clip)| Recipe::from_json(clip, &format!("clip {i}")))
        .collect()
}

/// A clip list as JSON, to write beside a model.
pub fn write_list(recipes: &[Recipe]) -> serde_json::Value {
    use serde_json::json;
    json!({LIST_KEY: 1, "clips": recipes.iter().map(Recipe::to_json).collect::<Vec<_>>()})
}

/// The files the clip list beside the model at `path` names, as the licence gate checks them
/// and a host hands them over with the model: each recipe's motion file or clip file, a path
/// beside the model resolved against its folder into a plain path inside `assets/`
/// ([`crate::model::resolve_uri`]), each once, in the list's order. An error for a list that
/// does not read or a path that climbs out of the assets.
pub fn referred(path: &str, list: &[u8]) -> Result<Vec<String>, String> {
    let recipes = read_list(list)?;
    let folder = crate::model::folder_of(path);
    let mut out: Vec<String> = Vec::new();
    for recipe in &recipes {
        let Some(named) = recipe.source.as_deref().or(recipe.clip.as_deref()) else {
            continue;
        };
        let inside = crate::model::resolve_uri(folder, named)
            .map_err(|e| format!("the clip list: clip `{}`: {e}", recipe.name))?;
        if !out.contains(&inside) {
            out.push(inside);
        }
    }
    Ok(out)
}

/// A recipe of a clip list with what building it gave: its clip and report, or the sentence
/// that says why it was not built.
pub type Built = (Recipe, Result<(Clip, Report), String>);

/// Builds every clip of a clip list onto a skeleton: each recipe with its clip and report, or
/// the sentence that says why it was not built (the clip's name first). A list that does not
/// read is an error of its own.
pub fn build_all(
    list: &[u8],
    target: &Target,
    read: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<Vec<Built>, String> {
    Ok(read_list(list)?
        .into_iter()
        .map(|recipe| {
            let built = build(&recipe, target, read)
                .map_err(|e| format!("clip `{}` is not built: {e}", recipe.name));
            (recipe, built)
        })
        .collect())
}

/// Which animation of a glTF document a recipe names: its name, else its number from 0;
/// the first when it names none.
pub fn animation_index(doc: &gltf::Document, wanted: Option<&str>) -> Result<usize, String> {
    let animations: Vec<gltf::Animation> = doc.animations().collect();
    let names: Vec<String> = animations
        .iter()
        .map(|a| a.name().unwrap_or_default().trim().to_string())
        .collect();
    let said = |list: Vec<String>| {
        if list.is_empty() {
            "the file has no animation".to_string()
        } else {
            format!("the file's animations are {}", list_names(&list))
        }
    };
    let wanted = wanted.map(str::trim).filter(|w| !w.is_empty());
    match wanted {
        None => match animations.first() {
            Some(_) => Ok(0),
            None => Err(said(names.clone())),
        },
        Some(w) => {
            if let Some(i) = names.iter().position(|n| n == w) {
                return Ok(i);
            }
            let lower = w.to_lowercase();
            if let Some(i) = names.iter().position(|n| n.to_lowercase() == lower) {
                return Ok(i);
            }
            if let Ok(n) = w.parse::<usize>()
                && n < animations.len()
            {
                return Ok(n);
            }
            let mut message = format!("animation `{w}`: {}", said(names.clone()));
            if let Some(near) = gamecraft_world::statemachine::nearest(
                w,
                &names.iter().map(String::as_str).collect::<Vec<_>>(),
            ) {
                message.push_str(&format!("; the nearest is `{near}`"));
            }
            Err(message)
        }
    }
}

/// Builds the clip of a recipe: reads the clip file it names, or retargets its motion file
/// onto the skeleton. The clip has the recipe's name, whichever it is. `read` gives the bytes
/// of a file beside the model (the host reads it).
pub fn build(
    recipe: &Recipe,
    target: &Target,
    read: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<(Clip, Report), String> {
    if let Some(file) = &recipe.clip {
        let bytes = read(file)?;
        let value: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|e| format!("{file}: not JSON: {e}"))?;
        let mut clip = Clip::from_json(&value).map_err(|e| format!("{file}: {e}"))?;
        // The recipe's `name` is the name the clip plays under, as it is for a motion file:
        // a pack renames the clip of a file by listing it under another name, as an engine's
        // import settings do (`decisions.md`, 2026-12-11). The name the file has is said.
        let own_name = std::mem::replace(&mut clip.name, recipe.name.clone());
        let still: Vec<String> = target
            .joints
            .iter()
            .filter(|j| clip.track(&j.name).is_none())
            .map(|j| j.name.clone())
            .collect();
        let played_as = if own_name == clip.name {
            format!("{file} is a clip file: it is played as it is")
        } else {
            format!(
                "{file} is a clip file: it is played as it is, as `{}` (its own name is \
                 `{own_name}`)",
                clip.name
            )
        };
        let report = Report {
            name: clip.name.clone(),
            scheme: "clip file".to_string(),
            mapped: clip
                .tracks
                .iter()
                .map(|t| (t.joint.clone(), t.joint.clone()))
                .collect(),
            not_in_skeleton: Vec::new(),
            unmapped: Vec::new(),
            still,
            source_leg_m: 0.0,
            skeleton_leg_m: target.leg_length_m().unwrap_or(0.0),
            scale: 1.0,
            facing_deg: 0.0,
            facing_from: "the clip file".to_string(),
            frames: clip.frames(),
            fps: if clip.duration() > 0.0 {
                (clip.frames().max(2) - 1) as f64 / clip.duration()
            } else {
                0.0
            },
            duration_s: clip.duration(),
            root_travel_m: 0.0,
            speed_mps: clip.speed_mps,
            speed_from: "the clip file".to_string(),
            turn_rate_deg: clip.turn_rate_deg,
            loops: clip.loop_,
            loop_from: "the clip file".to_string(),
            seam_m: 0.0,
            seam_deg: 0.0,
            pinned: Vec::new(),
            contacts: Vec::new(),
            notes: vec![played_as],
        };
        return Ok((clip, report));
    }
    let file = recipe
        .source
        .as_deref()
        .ok_or("the clip names neither `source` nor `clip`")?;
    let bytes = read(file)?;
    let fps = recipe.fps.unwrap_or(DEFAULT_FPS);
    let head: String =
        String::from_utf8_lossy(&bytes.iter().copied().take(64).collect::<Vec<u8>>())
            .trim_start_matches('\u{feff}')
            .trim_start()
            .chars()
            .take(9)
            .collect();
    let source = if head.eq_ignore_ascii_case("HIERARCHY") {
        let motion = crate::bvh::parse(&bytes).map_err(|e| format!("{file}: {e}"))?;
        Source::from_bvh(&motion, &recipe.name, recipe.unit_m.unwrap_or(0.01))?
    } else {
        let (doc, bin) = crate::model::open(&bytes).map_err(|e| format!("{file}: {e}"))?;
        let buffers = embedded_buffers(&doc, bin.as_deref()).map_err(|e| format!("{file}: {e}"))?;
        let index = animation_index(&doc, recipe.animation.as_deref())
            .map_err(|e| format!("{file}: {e}"))?;
        Source::from_gltf(&doc, &buffers, index, fps).map_err(|e| format!("{file}: {e}"))?
    };
    retarget(&source, target, &recipe.name, &recipe.options)
}
