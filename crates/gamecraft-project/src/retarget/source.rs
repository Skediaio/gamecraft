//! A motion source read from a file, as world poses: a BVH motion or a glTF animation.
//!
//! Both readers give the same [`Source`]: joints parents first, their rest pose and, a frame,
//! the world position and rotation of every joint, in metres. Nothing of the file is
//! assumed: its unit, its facing and its Euler orders are data (the rotations of a BVH joint
//! multiply in the order its channels are listed), and anything broken is a sentence naming
//! the joint, the frame or the number.

use std::f64::consts::PI;

use gltf::accessor::{DataType as D, Dimensions as V};
use gltf::animation::{Interpolation, Property, util::ReadOutputs};

use super::{
    IDENTITY, Pose, Quat, Rest, Source, SourceJoint, Vec3, qaxis, qmul, qnorm, qrot, vadd, vcross,
    vdot, vlen, vscale,
};

/// The most keys a channel of a glTF animation may have.
pub const MAX_KEYS: usize = 200_000;

impl Source {
    /// The source of a BVH motion. `unit_m` is the length of the file's unit in metres
    /// (0.01 for the centimetres of the CMU conversions); a BVH file does not say.
    pub fn from_bvh(
        motion: &crate::bvh::Motion,
        name: &str,
        unit_m: f64,
    ) -> Result<Source, String> {
        if !(unit_m.is_finite() && unit_m > 0.0 && unit_m <= 100.0) {
            return Err(format!(
                "unit_m {unit_m} is not a length in metres above 0 and at most 100 (0.01 for \
                 centimetres, 1 for metres)"
            ));
        }
        let mut notes = Vec::new();
        let frames = motion.frames.min(super::MAX_FRAMES);
        if frames < motion.frames {
            notes.push(format!(
                "only the first {frames} frames of the {} in the file are read",
                motion.frames
            ));
        }
        if frames == 0 {
            return Err("the motion has no frames".into());
        }
        let count = motion.joints.len();
        count
            .checked_mul(frames)
            .filter(|n| *n <= super::MAX_JOINT_FRAMES)
            .ok_or_else(|| {
                format!(
                    "the motion has {count} joints in {frames} frames, more than the {} joint \
                 frames read",
                    super::MAX_JOINT_FRAMES
                )
            })?;
        // The joints of the body. The end sites are left out: a leaf that only says where a
        // bone ends is no joint to move, and the leaf a glTF file gives a bone is not read
        // either, so both files give the same bones.
        let body: Vec<usize> = (0..motion.joints.len())
            .filter(|i| motion.joints.get(*i).is_some_and(|j| !j.end_site))
            .collect();
        let number_of: Vec<Option<usize>> = (0..motion.joints.len())
            .map(|old| body.iter().position(|b| *b == old))
            .collect();
        let joints: Vec<SourceJoint> = body
            .iter()
            .filter_map(|old| {
                let joint = motion.joints.get(*old)?;
                Some(SourceJoint {
                    name: joint.name.clone(),
                    parent: joint
                        .parent
                        .and_then(|p| number_of.get(p).copied().flatten()),
                })
            })
            .collect();
        let count = joints.len();
        // The rest pose: every rotation is identity, so the positions are the offsets added up.
        let mut rest = Rest {
            position: vec![[0.0; 3]; count],
            rotation: vec![IDENTITY; count],
        };
        for (i, old) in body.iter().enumerate() {
            let Some(joint) = motion.joints.get(*old) else {
                continue;
            };
            let above = joints
                .get(i)
                .and_then(|j| j.parent)
                .and_then(|p| rest.position.get(p).copied())
                .unwrap_or([0.0; 3]);
            if let Some(slot) = rest.position.get_mut(i) {
                *slot = vadd(above, vscale(joint.offset, unit_m));
            }
        }
        let times: Vec<f64> = (0..frames).map(|f| motion.frame_time * f as f64).collect();
        let mut poses: Vec<Pose> = Vec::with_capacity(frames);
        for frame in 0..frames {
            let mut pose = Pose {
                position: vec![[0.0; 3]; count],
                rotation: vec![IDENTITY; count],
            };
            for (i, old) in body.iter().enumerate() {
                let Some(joint) = motion.joints.get(*old) else {
                    continue;
                };
                let mut t = joint.offset;
                let mut q = IDENTITY;
                for channel in &joint.channels {
                    let v = motion.value(frame, *old, *channel).unwrap_or(0.0);
                    if channel.is_rotation() {
                        q = qmul(qaxis(channel.axis(), v * PI / 180.0), q);
                    } else if let Some(slot) = t.get_mut(channel.axis()) {
                        *slot += v;
                    }
                }
                let (above_p, above_q) = joints
                    .get(i)
                    .and_then(|j| j.parent)
                    .and_then(|p| pose.position.get(p).zip(pose.rotation.get(p)))
                    .map_or(([0.0; 3], IDENTITY), |(p, q)| (*p, *q));
                if let Some(slot) = pose.position.get_mut(i) {
                    *slot = vadd(above_p, qrot(above_q, vscale(t, unit_m)));
                }
                if let Some(slot) = pose.rotation.get_mut(i) {
                    *slot = qnorm(qmul(above_q, q));
                }
            }
            poses.push(pose);
        }
        Ok(Source {
            name: name.to_string(),
            times,
            joints,
            rest,
            poses,
            conventional_facing_deg: 180.0,
            notes,
        })
    }

    /// The source of one animation of a glTF document (a GLB, or a `.gltf` with `data:`
    /// buffers, see [`super::embedded_buffers`]), sampled on a grid of `fps` frames a second.
    /// `animation` is the animation's number in the file, from 0.
    pub fn from_gltf(
        doc: &gltf::Document,
        buffers: &[Option<Vec<u8>>],
        animation: usize,
        fps: f64,
    ) -> Result<Source, String> {
        if !fps.is_finite() || !(1.0..=240.0).contains(&fps) {
            return Err(format!("fps {fps} is not a frame rate between 1 and 240"));
        }
        let nodes: Vec<gltf::Node> = doc.nodes().collect();
        if nodes.len() > super::MAX_SOURCE_JOINTS {
            return Err(format!(
                "the file has {} nodes, more than the {} read",
                nodes.len(),
                super::MAX_SOURCE_JOINTS
            ));
        }
        let parents = parents_of(&nodes);
        let count = doc.animations().count();
        let anim = doc.animations().nth(animation).ok_or_else(|| {
            format!("animation {animation}: the file has {count} animations, numbered from 0")
        })?;
        let name = anim
            .name()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(String::from)
            .unwrap_or_else(|| format!("animation {animation}"));

        // Every channel of the animation, read into memory.
        let mut tracks: Vec<Tracks> = vec![Tracks::default(); nodes.len()];
        let mut duration = 0.0_f64;
        for (c, channel) in anim.channels().enumerate() {
            let what = format!("animation `{name}`, channel {c}");
            let target = channel.target();
            let node = target.node();
            let (property, dimensions, width) = match target.property() {
                Property::Translation => (Property::Translation, V::Vec3, 3),
                Property::Rotation => (Property::Rotation, V::Vec4, 4),
                Property::Scale => (Property::Scale, V::Vec3, 3),
                Property::MorphTargetWeights => {
                    return Err(format!(
                        "{what} animates morph targets, which a motion source does not hold"
                    ));
                }
            };
            let sampler = channel.sampler();
            let (input, output) = (sampler.input(), sampler.output());
            crate::model::check_accessor(&input, "animation time", &[V::Scalar], &[D::F32])?;
            crate::model::check_accessor(&output, "animation value", &[dimensions], &[D::F32])?;
            let data = |b: gltf::Buffer| buffers.get(b.index()).and_then(|x| x.as_deref());
            let reader = channel.reader(data);
            let (Some(mut inputs), Some(outputs)) = (reader.read_inputs(), reader.read_outputs())
            else {
                return Err(format!(
                    "{what}: its buffer could not be read (a motion source is a GLB, or a \
                     `.gltf` whose buffers are `data:` URIs, not a `.bin` beside it)"
                ));
            };
            let times: Vec<f32> = inputs.by_ref().take(MAX_KEYS + 1).collect();
            if times.len() > MAX_KEYS {
                return Err(format!("{what} has more than the {MAX_KEYS} keys read"));
            }
            let max = MAX_KEYS.saturating_mul(width) * 3;
            let values: Vec<f32> = match outputs {
                ReadOutputs::Translations(it) => it.take(max).flatten().collect(),
                ReadOutputs::Scales(it) => it.take(max).flatten().collect(),
                ReadOutputs::Rotations(it) => it.into_f32().take(max).flatten().collect(),
                ReadOutputs::MorphTargetWeights(_) => continue,
            };
            let curve = Curve::new(&what, sampler.interpolation(), width, times, values)?;
            duration = duration.max(curve.end());
            let slot = tracks.get_mut(node.index()).ok_or_else(|| {
                format!(
                    "{what} animates node {}, which the file has not",
                    node.index()
                )
            })?;
            match property {
                Property::Translation => slot.translation = Some(curve),
                Property::Rotation => slot.rotation = Some(curve),
                Property::Scale => slot.scale = Some(curve),
                Property::MorphTargetWeights => {}
            }
        }
        // Only the nodes the animation moves, and the nodes above them, are joints of the
        // source: the rest (a mesh, a camera) is no bone.
        let mut kept = vec![false; nodes.len()];
        for node in &nodes {
            if !tracks.get(node.index()).is_some_and(Tracks::is_animated) {
                continue;
            }
            // Bounded: a file whose nodes are each other's parents is read, not looped.
            let mut steps = 0;
            let mut at = Some(node.index());
            while let Some(i) = at {
                if let Some(k) = kept.get_mut(i) {
                    *k = true;
                }
                steps += 1;
                if steps > nodes.len() {
                    break;
                }
                at = parents.get(i).copied().flatten();
            }
        }
        if !kept.iter().any(|k| *k) {
            return Err(format!(
                "animation `{name}` has no channel that animates a node's position, rotation \
                 or scale"
            ));
        }
        let order: Vec<usize> = parents_first(&nodes, &parents)
            .into_iter()
            .filter(|i| kept.get(*i) == Some(&true))
            .collect();
        let mut new_index = vec![None; nodes.len()];
        let mut joints = Vec::with_capacity(order.len());
        for (new, old) in order.iter().copied().enumerate() {
            let node = nodes
                .get(old)
                .ok_or_else(|| format!("node {old}: the file has not"))?;
            if let Some(slot) = new_index.get_mut(old) {
                *slot = Some(new);
            }
            joints.push(SourceJoint {
                name: node
                    .name()
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("node {old}")),
                parent: parents
                    .get(old)
                    .copied()
                    .flatten()
                    .and_then(|p| new_index.get(p).copied().flatten()),
            });
        }
        let tracks: Vec<Tracks> = order
            .iter()
            .filter_map(|old| tracks.get(*old).cloned())
            .collect();
        let rest_trs: Vec<Trs> = order
            .iter()
            .map(|old| {
                nodes
                    .get(*old)
                    .ok_or_else(|| format!("node {old}: the file has not"))
                    .and_then(|n| node_trs(n, *old))
            })
            .collect::<Result<_, _>>()?;

        let frames = ((duration * fps + 1e-6).floor() as usize)
            .saturating_add(1)
            .min(super::MAX_FRAMES);
        let mut notes = Vec::new();
        if (frames as f64) < duration * fps + 1.0 {
            notes.push(format!(
                "only the first {frames} frames of the {duration:.3} s animation are read"
            ));
        }
        joints
            .len()
            .checked_mul(frames)
            .filter(|n| *n <= super::MAX_JOINT_FRAMES)
            .ok_or_else(|| {
                format!(
                    "the animation has {} joints in {frames} frames, more than the {} joint frames \
                 read",
                    joints.len(),
                    super::MAX_JOINT_FRAMES
                )
            })?;
        let times: Vec<f64> = (0..frames).map(|f| f as f64 / fps).collect();
        let parents_of_joints: Vec<Option<usize>> = joints.iter().map(|j| j.parent).collect();
        let mut rest = Rest {
            position: vec![[0.0; 3]; joints.len()],
            rotation: vec![IDENTITY; joints.len()],
        };
        forward(
            &parents_of_joints,
            &rest_trs,
            None,
            0.0,
            &mut |i, p, q, _| {
                if let Some(slot) = rest.position.get_mut(i) {
                    *slot = p;
                }
                if let Some(slot) = rest.rotation.get_mut(i) {
                    *slot = q;
                }
            },
        );
        let mut poses: Vec<Pose> = Vec::with_capacity(frames);
        for t in &times {
            let mut pose = Pose {
                position: vec![[0.0; 3]; joints.len()],
                rotation: vec![IDENTITY; joints.len()],
            };
            forward(
                &parents_of_joints,
                &rest_trs,
                Some(&tracks),
                *t,
                &mut |i, p, q, _| {
                    if let Some(slot) = pose.position.get_mut(i) {
                        *slot = p;
                    }
                    if let Some(slot) = pose.rotation.get_mut(i) {
                        *slot = q;
                    }
                },
            );
            poses.push(pose);
        }
        Ok(Source {
            name,
            times,
            joints,
            rest,
            poses,
            conventional_facing_deg: 0.0,
            notes,
        })
    }
}

/// The parent of every node of a glTF document, from the children its nodes list (the
/// `gltf` crate gives no parent).
pub(super) fn parents_of(nodes: &[gltf::Node]) -> Vec<Option<usize>> {
    let mut parents = vec![None; nodes.len()];
    for node in nodes {
        for child in node.children() {
            if let Some(slot) = parents.get_mut(child.index()) {
                *slot = Some(node.index());
            }
        }
    }
    parents
}

/// The nodes of a glTF document parents first (by the number of nodes above each one), so a
/// walk over the list finds every parent before its children.
pub(super) fn parents_first(nodes: &[gltf::Node], parents: &[Option<usize>]) -> Vec<usize> {
    let mut depth = vec![0_usize; nodes.len()];
    for i in 0..nodes.len() {
        let mut above = parents.get(i).copied().flatten();
        for _ in 0..nodes.len().saturating_add(1) {
            let Some(p) = above else { break };
            if let Some(d) = depth.get_mut(i) {
                *d = d.saturating_add(1);
            }
            above = parents.get(p).copied().flatten();
        }
    }
    let mut order: Vec<usize> = (0..nodes.len()).collect();
    order.sort_by_key(|i| depth.get(*i).copied().unwrap_or(0));
    order
}

/// A translation, a rotation and a scale of a node: its local transform.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trs {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Trs {
    const IDENTITY: Trs = Trs {
        translation: [0.0, 0.0, 0.0],
        rotation: IDENTITY,
        scale: [1.0, 1.0, 1.0],
    };
}

/// The channels of one animation on one node.
#[derive(Clone, Default)]
pub(super) struct Tracks {
    translation: Option<Curve>,
    rotation: Option<Curve>,
    scale: Option<Curve>,
}

impl Tracks {
    fn is_animated(&self) -> bool {
        self.translation.is_some() || self.rotation.is_some() || self.scale.is_some()
    }

    fn at(&self, t: f64, out: &mut Trs) {
        let mut scratch = [0.0_f32; 4];
        if let Some(curve) = &self.translation {
            curve.sample(t, &mut scratch);
            for (k, slot) in out.translation.iter_mut().enumerate() {
                *slot = scratch.get(k).copied().unwrap_or(0.0) as f64;
            }
        }
        if let Some(curve) = &self.rotation {
            curve.sample(t, &mut scratch);
            let q = [
                scratch[0] as f64,
                scratch[1] as f64,
                scratch[2] as f64,
                scratch[3] as f64,
            ];
            out.rotation = qnorm(q);
        }
        if let Some(curve) = &self.scale {
            curve.sample(t, &mut scratch);
            for (k, slot) in out.scale.iter_mut().enumerate() {
                *slot = scratch.get(k).copied().unwrap_or(0.0) as f64;
            }
        }
    }
}

/// One channel of a glTF animation, in memory.
#[derive(Clone)]
struct Curve {
    interpolation: Interpolation,
    width: usize,
    times: Vec<f32>,
    values: Vec<f32>,
}

impl Curve {
    fn new(
        what: &str,
        interpolation: Interpolation,
        width: usize,
        times: Vec<f32>,
        values: Vec<f32>,
    ) -> Result<Curve, String> {
        let stride = match interpolation {
            Interpolation::Linear | Interpolation::Step => width,
            Interpolation::CubicSpline => width * 3,
        };
        if times.is_empty() {
            return Err(format!("{what} has no key"));
        }
        if let Some(bad) = times.iter().position(|t| !t.is_finite()) {
            return Err(format!(
                "{what}: key {bad} is at a time that is not a number"
            ));
        }
        if let Some(bad) = times
            .iter()
            .zip(times.iter().skip(1))
            .position(|(a, b)| a > b)
        {
            let (back, to) = (
                times.get(bad).copied().unwrap_or(0.0),
                times.get(bad + 1).copied().unwrap_or(0.0),
            );
            return Err(format!(
                "{what}: the times go back from {back} to {to} at key {}",
                bad + 1
            ));
        }
        let expected = times.len().saturating_mul(stride);
        if values.len() != expected {
            return Err(format!(
                "{what} holds {} numbers for {} keys of {stride}: {} are missing",
                values.len(),
                times.len(),
                expected.saturating_sub(values.len())
            ));
        }
        if let Some(bad) = values.iter().position(|v| !v.is_finite()) {
            return Err(format!("{what}: value {bad} is not a number"));
        }
        Ok(Curve {
            interpolation,
            width,
            times,
            values,
        })
    }

    fn end(&self) -> f64 {
        self.times.last().copied().unwrap_or(0.0) as f64
    }

    fn time(&self, i: usize) -> f64 {
        self.times.get(i).copied().unwrap_or(0.0) as f64
    }

    fn value_at(&self, i: usize) -> f64 {
        self.values.get(i).copied().unwrap_or(0.0) as f64
    }

    /// The channel's value at `t` in `out[..width]`: before the first key and after the last
    /// one the key's value, as the glTF specification says.
    fn sample(&self, t: f64, out: &mut [f32]) {
        let t = t as f32;
        let last = self.times.len().saturating_sub(1);
        if last == 0 || t <= self.time(0) as f32 {
            self.key(0, out);
            return;
        }
        if t >= self.time(last) as f32 {
            self.key(last, out);
            return;
        }
        // The segment with `times[i] <= t < times[i + 1]`.
        let i = self
            .times
            .partition_point(|k| *k <= t)
            .saturating_sub(1)
            .min(last - 1);
        let (t0, t1) = (self.time(i), self.time(i + 1));
        let u = if t1 > t0 {
            ((t - t0 as f32) as f64 / (t1 - t0)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        match self.interpolation {
            Interpolation::Step => self.key(i, out),
            Interpolation::Linear => {
                for k in 0..self.width {
                    let a = self.value_at(i * self.width + k);
                    let b = self.value_at((i + 1) * self.width + k);
                    if let Some(slot) = out.get_mut(k) {
                        *slot = (a + (b - a) * u) as f32;
                    }
                }
            }
            Interpolation::CubicSpline => {
                // Three values a key: the in-tangent, the value and the out-tangent.
                let s = self.width * 3;
                let dt = t1 - t0;
                let (u2, u3) = (u * u, u * u * u);
                let (h00, h10, h01, h11) = (
                    2.0 * u3 - 3.0 * u2 + 1.0,
                    u3 - 2.0 * u2 + u,
                    -2.0 * u3 + 3.0 * u2,
                    u3 - u2,
                );
                for k in 0..self.width {
                    let p0 = self.value_at(i * s + self.width + k);
                    let m0 = self.value_at(i * s + 2 * self.width + k);
                    let p1 = self.value_at((i + 1) * s + self.width + k);
                    let m1 = self.value_at((i + 1) * s + k);
                    if let Some(slot) = out.get_mut(k) {
                        *slot = (h00 * p0 + h10 * dt * m0 + h01 * p1 + h11 * dt * m1) as f32;
                    }
                }
            }
        }
    }

    /// The value of key `i` (for a cubic spline, its middle: the value itself).
    fn key(&self, i: usize, out: &mut [f32]) {
        let stride = match self.interpolation {
            Interpolation::Linear | Interpolation::Step => self.width,
            Interpolation::CubicSpline => self.width * 3,
        };
        let at = i * stride + (stride - self.width);
        for (k, slot) in out.iter_mut().enumerate().take(self.width) {
            *slot = self.values.get(at + k).copied().unwrap_or(0.0);
        }
    }
}

/// Walks the joints parents first and gives each one's world position, rotation and scale.
/// Without the animation (`tracks` `None`) every node keeps its own transform: the rest pose.
/// A parent's scale is applied to its children's offsets, component by component.
pub(super) fn forward(
    parents: &[Option<usize>],
    rest: &[Trs],
    tracks: Option<&[Tracks]>,
    t: f64,
    mut give: impl FnMut(usize, Vec3, Quat, Vec3),
) {
    let mut positions: Vec<Vec3> = Vec::with_capacity(parents.len());
    let mut rotations: Vec<Quat> = Vec::with_capacity(parents.len());
    let mut scales: Vec<Vec3> = Vec::with_capacity(parents.len());
    for i in 0..parents.len() {
        let mut trs = rest.get(i).copied().unwrap_or(Trs::IDENTITY);
        if let Some(tracks) = tracks.and_then(|tracks| tracks.get(i)) {
            tracks.at(t, &mut trs);
        }
        let (p, q, s) = parents
            .get(i)
            .copied()
            .flatten()
            .and_then(|p| positions.get(p).zip(rotations.get(p)).zip(scales.get(p)))
            .map_or(([0.0; 3], IDENTITY, [1.0; 3]), |((p, q), s)| (*p, *q, *s));
        let offset = [
            trs.translation[0] * s[0],
            trs.translation[1] * s[1],
            trs.translation[2] * s[2],
        ];
        let world_p = vadd(p, qrot(q, offset));
        let world_q = qnorm(qmul(q, trs.rotation));
        let world_s = [
            s[0] * trs.scale[0],
            s[1] * trs.scale[1],
            s[2] * trs.scale[2],
        ];
        positions.push(world_p);
        rotations.push(world_q);
        scales.push(world_s);
        give(i, world_p, world_q, world_s);
    }
}

/// A node's own transform, decomposed when the file gives it as a matrix.
pub(super) fn node_trs(node: &gltf::Node, index: usize) -> Result<Trs, String> {
    let name = node
        .name()
        .map_or_else(|| format!("node {index}"), |n| n.to_string());
    match node.transform() {
        gltf::scene::Transform::Decomposed {
            translation,
            rotation,
            scale,
        } => Ok(Trs {
            translation: [
                translation[0] as f64,
                translation[1] as f64,
                translation[2] as f64,
            ],
            rotation: qnorm([
                rotation[0] as f64,
                rotation[1] as f64,
                rotation[2] as f64,
                rotation[3] as f64,
            ]),
            scale: [scale[0] as f64, scale[1] as f64, scale[2] as f64],
        }),
        gltf::scene::Transform::Matrix { matrix } => decompose(&matrix).ok_or_else(|| {
            format!("`{name}`: its matrix has a zero scale or is mirrored, which a bone cannot be")
        }),
    }
}

/// The translation, rotation and scale of a column-major 4 by 4 matrix whose three basis
/// vectors are orthogonal; `None` for a zero scale or a mirror.
fn decompose(m: &[[f32; 4]; 4]) -> Option<Trs> {
    // Column-major: `m[c][r]` is row `r` of the column `c`.
    let at =
        |c: usize, r: usize| m.get(c).and_then(|col| col.get(r)).copied().unwrap_or(0.0) as f64;
    let column = |c: usize| -> Vec3 { [at(c, 0), at(c, 1), at(c, 2)] };
    let (c0, c1, c2) = (column(0), column(1), column(2));
    let scale = [vlen(c0), vlen(c1), vlen(c2)];
    if scale.iter().any(|s| !(s.is_finite() && *s > 1e-9)) {
        return None;
    }
    let (r0, r1, r2) = (
        vscale(c0, 1.0 / scale[0]),
        vscale(c1, 1.0 / scale[1]),
        vscale(c2, 1.0 / scale[2]),
    );
    if vdot(r0, vcross(r1, r2)) < 0.0 {
        return None;
    }
    // The rotation matrix R has the basis vectors as its columns.
    let r = |row: usize, col: usize| {
        [r0, r1, r2]
            .get(col)
            .and_then(|c| c.get(row))
            .copied()
            .unwrap_or(0.0)
    };
    let trace = r(0, 0) + r(1, 1) + r(2, 2);
    let (x, y, z, w) = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        (
            (r(2, 1) - r(1, 2)) / s,
            (r(0, 2) - r(2, 0)) / s,
            (r(1, 0) - r(0, 1)) / s,
            0.25 * s,
        )
    } else if r(0, 0) > r(1, 1) && r(0, 0) > r(2, 2) {
        let s = (1.0 + r(0, 0) - r(1, 1) - r(2, 2)).sqrt() * 2.0;
        (
            0.25 * s,
            (r(0, 1) + r(1, 0)) / s,
            (r(0, 2) + r(2, 0)) / s,
            (r(2, 1) - r(1, 2)) / s,
        )
    } else if r(1, 1) > r(2, 2) {
        let s = (1.0 + r(1, 1) - r(0, 0) - r(2, 2)).sqrt() * 2.0;
        (
            (r(0, 1) + r(1, 0)) / s,
            0.25 * s,
            (r(1, 2) + r(2, 1)) / s,
            (r(0, 2) - r(2, 0)) / s,
        )
    } else {
        let s = (1.0 + r(2, 2) - r(0, 0) - r(1, 1)).sqrt() * 2.0;
        (
            (r(0, 2) + r(2, 0)) / s,
            (r(1, 2) + r(2, 1)) / s,
            0.25 * s,
            (r(1, 0) - r(0, 1)) / s,
        )
    };
    Some(Trs {
        translation: [at(3, 0), at(3, 1), at(3, 2)],
        rotation: qnorm([x, y, z, w]),
        scale,
    })
}

/// The buffers of a glTF document that are in the file itself: the BIN chunk of a GLB and
/// `data:` URIs. A buffer that is a file beside the model is `None`: a motion source does
/// not read files.
pub fn embedded_buffers(
    doc: &gltf::Document,
    bin: Option<&[u8]>,
) -> Result<Vec<Option<Vec<u8>>>, String> {
    let mut out = Vec::new();
    for buffer in doc.buffers() {
        let bytes = match buffer.source() {
            gltf::buffer::Source::Bin => bin.map(<[u8]>::to_vec),
            gltf::buffer::Source::Uri(uri) => {
                let mut parts = uri.splitn(2, ',');
                let head = parts.next().unwrap_or("");
                match parts.next() {
                    Some(payload) if head.contains("base64") => {
                        Some(crate::textures::decode_base64(payload)?)
                    }
                    Some(_) => {
                        return Err(format!(
                            "buffer {} is a `data:` URI that is not base64",
                            buffer.index()
                        ));
                    }
                    None => None,
                }
            }
        };
        out.push(bytes);
    }
    Ok(out)
}
