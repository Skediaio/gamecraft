//! Keyframe animation of rigid nodes, as glTF 2.0 stores it (specification 2.0, "Animations"
//! and appendix C, "Interpolation"): a model's parts move without a skeleton. A [`Clip`] holds
//! channels; each animates one property (translation, rotation or scale) of one node with keys
//! interpolated STEP, LINEAR or CUBICSPLINE. [`Rig::pose`] gives every node's model-space
//! matrix at a time. Pure maths on the clock the picture is drawn with (`f64` seconds): a film
//! and a live frame at the same time show the same pose.
//!
//! Ported from VisionCraft's `visioncraft-core` (`keyframes.rs`, MIT): see `ATTRIBUTION.md`.

use glam::{Mat4, Quat, Vec3};

/// The largest key time in seconds, and the largest magnitude of a value or a tangent, a clip
/// may have: a million. Within these limits every sample is finite (a cubic segment multiplies
/// a tangent by its key interval).
pub const MAX_TIME: f32 = 1e6;
pub const MAX_VALUE: f32 = 1e6;
/// Keys a channel may have; a longer one is cut (it is read from a file anyone can write).
pub const MAX_KEYS: usize = 100_000;

/// A node's local transform: a translation in metres, a rotation as a unit quaternion
/// (x, y, z, w) and a scale.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Trs {
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
}

impl Trs {
    pub const IDENTITY: Self = Self {
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
    };

    /// Whether every number is finite.
    pub fn is_finite(&self) -> bool {
        self.translation
            .iter()
            .chain(&self.rotation)
            .chain(&self.scale)
            .all(|c| c.is_finite())
    }
}

impl Default for Trs {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// The property a channel animates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Path {
    Translation,
    Rotation,
    Scale,
}

impl Path {
    /// Floats per key.
    pub fn width(self) -> usize {
        match self {
            Self::Translation | Self::Scale => 3,
            Self::Rotation => 4,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interpolation {
    /// The value of the key at or before the time.
    Step,
    /// Straight between the keys; a rotation turns along the short arc (slerp).
    Linear,
    /// Each key holds an in-tangent, a value and an out-tangent; the tangents are scaled by
    /// the key interval.
    CubicSpline,
}

impl Interpolation {
    /// Floats per key: the value's width, or three of them.
    pub fn stride(self, path: Path) -> usize {
        path.width()
            * match self {
                Self::CubicSpline => 3,
                Self::Step | Self::Linear => 1,
            }
    }
}

/// The keys of one property of one node.
#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    /// The node: an index into the rig's nodes.
    pub node: usize,
    pub path: Path,
    pub interpolation: Interpolation,
    /// Seconds: finite and strictly ascending.
    pub times: Vec<f32>,
    /// [`Interpolation::stride`] floats per key, key after key; a cubic-spline key holds its
    /// in-tangent, its value and its out-tangent, in that order.
    pub values: Vec<f32>,
}

impl Channel {
    /// What is wrong with the channel, if anything; `what` names it in the message. [`sample`]
    /// gives finite values for a channel this accepts, whatever the time.
    pub fn check(&self, what: &str) -> Result<(), String> {
        if self.times.is_empty() {
            return Err(format!("{what} has no key"));
        }
        if let Some(bad) = self.times.iter().find(|t| !t.is_finite()) {
            return Err(format!("a key time of {what} is not finite: {bad}"));
        }
        if let Some(&first) = self.times.first()
            && first < 0.0
        {
            return Err(format!("the first key time of {what} is negative: {first}"));
        }
        if let Some(bad) = self.times.iter().find(|t| **t > MAX_TIME) {
            return Err(format!(
                "a key time of {what} is {bad} s: key times go up to {MAX_TIME:e} s"
            ));
        }
        if let Some(w) = self
            .times
            .windows(2)
            .find(|w| matches!(w, [a, b] if a >= b))
        {
            return Err(format!(
                "the key times of {what} are not in ascending order: {w:?}"
            ));
        }
        let needed = self.times.len() * self.interpolation.stride(self.path);
        if self.values.len() != needed {
            return Err(format!(
                "{what} has {} values where its {} keys need {}",
                self.values.len(),
                self.times.len(),
                needed
            ));
        }
        if let Some(bad) = self.values.iter().find(|v| !v.is_finite()) {
            return Err(format!("a value of {what} is not finite: {bad}"));
        }
        if let Some(bad) = self.values.iter().find(|v| v.abs() > MAX_VALUE) {
            return Err(format!(
                "a value or tangent of {what} is {bad}: they go up to {MAX_VALUE:e} in magnitude"
            ));
        }
        if self.path == Path::Rotation && self.values.iter().all(|v| *v == 0.0) {
            return Err(format!("the rotations of {what} are all zero"));
        }
        Ok(())
    }

    /// The channel's value at `t` in its first `width` floats, whatever its keys are like.
    fn at(&self, t: f32) -> [f32; 4] {
        let (n, width, stride) = (
            self.times.len(),
            self.path.width(),
            self.interpolation.stride(self.path),
        );
        let value = |key: usize, part: usize| -> [f32; 4] {
            // `part` 0, 1, 2: the in-tangent, the value, the out-tangent of a cubic key.
            let mut v = [0.0; 4];
            if let Some(at) = key
                .checked_mul(stride)
                .and_then(|at| at.checked_add(part * width))
                && let (Some(src), Some(dst)) =
                    (self.values.get(at..at + width), v.get_mut(..width))
            {
                dst.copy_from_slice(src);
            }
            v
        };
        if n == 0 {
            return [0.0; 4];
        }
        // The keys `t` lies between: `times[k] <= t < times[k + 1]`; before the first key and
        // at or after the last the end keys hold.
        let i = self.times.partition_point(|&k| k <= t);
        if i == 0 || i >= n {
            return value(
                i.saturating_sub(1).min(n - 1),
                usize::from(self.interpolation == Interpolation::CubicSpline),
            );
        }
        let k = i - 1;
        let (Some(&t0), Some(&t1)) = (self.times.get(k), self.times.get(k + 1)) else {
            return value(k, 0);
        };
        let interval = t1 - t0;
        let u = if interval > 0.0 {
            (t - t0) / interval
        } else {
            0.0
        };
        match self.interpolation {
            Interpolation::Step => value(k, 0),
            Interpolation::Linear => {
                let (a, b) = (value(k, 0), value(k + 1, 0));
                if self.path == Path::Rotation {
                    slerp(a, b, u)
                } else {
                    lerp(a, b, u)
                }
            }
            Interpolation::CubicSpline => {
                let v = hermite(
                    value(k, 1),
                    value(k, 2),
                    value(k + 1, 1),
                    value(k + 1, 0),
                    u,
                    interval,
                );
                if self.path == Path::Rotation {
                    normalised(v)
                } else {
                    v
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub name: String,
    /// Seconds, from 0 to the last key: a looped play wraps at it.
    pub duration: f32,
    pub channels: Vec<Channel>,
}

impl Clip {
    /// What is wrong with the clip, if anything. [`sample`] gives finite values and never
    /// panics for a clip this accepts.
    pub fn validate(&self) -> Result<(), String> {
        if !self.duration.is_finite() || self.duration < 0.0 {
            return Err(format!(
                "the duration is {} s and not a finite number of seconds from 0",
                self.duration
            ));
        }
        for (i, ch) in self.channels.iter().enumerate() {
            let what = format!("channel {i} ({:?} of node {})", ch.path, ch.node);
            ch.check(&what)?;
            if let Some(last) = ch.times.last()
                && *last > self.duration
            {
                return Err(format!(
                    "the duration {} s ends before the last key of {what} at {last} s",
                    self.duration
                ));
            }
        }
        Ok(())
    }

    /// The last key time over the channels (0 without channels): what `duration` usually is.
    pub fn end(&self) -> f32 {
        self.channels
            .iter()
            .filter_map(|c| c.times.last())
            .fold(0.0, |end, t| end.max(*t))
    }
}

/// A model's nodes as far as animation goes: each one's rest transform and parent (an index
/// into `rest`; `None` for a root; a node outside the file's scene is never met), and the clips
/// that move them. The node a clip's channel names is an index into `rest`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rig {
    pub rest: Vec<Trs>,
    pub parents: Vec<Option<usize>>,
}

impl Rig {
    /// Whether `i` names a node with a finite rest transform.
    pub fn has(&self, i: usize) -> bool {
        self.rest.get(i).is_some_and(Trs::is_finite)
    }

    /// The model-space matrix of every node when nothing plays: its rest transform after its
    /// parent chain's. A node without a finite rest transform, or beyond the rig, is the
    /// identity.
    pub fn rest_space(&self) -> Vec<Mat4> {
        self.space(&self.rest)
    }

    /// The model-space matrix of each node whose local transform is in `local`: its own
    /// transform after its parent chain's. A parent may come after its child; a chain that
    /// loops stops where it meets itself. The result has `parents.len()` entries, the identity
    /// for a node `local` does not hold.
    pub fn space(&self, local: &[Trs]) -> Vec<Mat4> {
        let n = self.parents.len();
        let root = |i: usize| self.parents.get(i).copied().flatten().filter(|&p| p < n);
        let mut out = vec![Mat4::IDENTITY; n];
        let mut done = vec![false; n];
        let mut chain = Vec::new();
        for i in 0..n {
            if done.get(i) == Some(&true) {
                continue;
            }
            // The chain up from `i` that is not computed yet, bottom first.
            chain.clear();
            let mut at = Some(i);
            while let Some(k) = at
                && let Some(unchecked @ false) = done.get_mut(k)
            {
                *unchecked = true;
                chain.push(k);
                at = root(k);
            }
            for &k in chain.iter().rev() {
                let own = match local.get(k) {
                    Some(t) if t.is_finite() => trs_matrix(t),
                    _ => Mat4::IDENTITY,
                };
                let parent = root(k).and_then(|p| out.get(p).copied());
                if let Some(slot) = out.get_mut(k) {
                    *slot = parent.map_or(own, |above| above * own);
                }
            }
        }
        out
    }
}

/// The local transform of every node of `rig` at `t` seconds into `clip`: a node no channel
/// moves keeps its rest transform, and a channel to a node the rig does not hold is ignored.
/// Before the first key and after the last the end keys hold, unless `looped` takes `t`
/// modulo the duration. A sampled rotation is always a unit quaternion. `t` is taken in `f64`
/// and narrowed to the clip's `f32` time only for a play that does not loop, so a loop that
/// ran for days keeps its phase.
pub fn sample(rig: &Rig, clip: &Clip, t: f64, looped: bool) -> Vec<Trs> {
    let t = if looped && t.is_finite() && clip.duration > 0.0 {
        t.rem_euclid(f64::from(clip.duration)) as f32
    } else {
        t as f32
    };
    let mut out = rig.rest.clone();
    for ch in &clip.channels {
        let Some(trs) = out.get_mut(ch.node) else {
            continue;
        };
        let v = ch.at(t);
        match ch.path {
            Path::Translation => trs.translation = [at(v, 0), at(v, 1), at(v, 2)],
            Path::Rotation => trs.rotation = normalised(v),
            Path::Scale => trs.scale = [at(v, 0), at(v, 1), at(v, 2)],
        }
    }
    out
}

/// The local transform of one `node` of `rig` at `t` seconds into `clip`, as [`sample`]
/// gives it for the whole rig: its rest transform with the clip's channels on that node
/// over it, the end keys holding beyond them unless `looped` takes `t` modulo the duration.
/// A node no channel moves keeps its rest transform. [`playback`] asks this of a node per
/// play it folds.
pub fn sample_node(rig: &Rig, clip: &Clip, t: f64, looped: bool, node: usize) -> Trs {
    let t = if looped && t.is_finite() && clip.duration > 0.0 {
        t.rem_euclid(f64::from(clip.duration)) as f32
    } else {
        t as f32
    };
    let mut trs = rig.rest.get(node).copied().unwrap_or(Trs::IDENTITY);
    if !trs.is_finite() {
        trs = Trs::IDENTITY;
    }
    for ch in &clip.channels {
        if ch.node != node {
            continue;
        }
        let v = ch.at(t);
        match ch.path {
            Path::Translation => trs.translation = [at(v, 0), at(v, 1), at(v, 2)],
            Path::Rotation => trs.rotation = normalised(v),
            Path::Scale => trs.scale = [at(v, 0), at(v, 1), at(v, 2)],
        }
    }
    trs
}

/// The matrix of a transform: it scales, then rotates, then translates.
pub fn trs_matrix(trs: &Trs) -> Mat4 {
    let [x, y, z, w] = trs.rotation;
    let q = Quat::from_xyzw(x, y, z, w);
    let q = if q.length_squared() > 1e-12 {
        q.normalize()
    } else {
        Quat::IDENTITY
    };
    Mat4::from_scale_rotation_translation(
        Vec3::from_array(trs.scale),
        q,
        Vec3::from_array(trs.translation),
    )
}

/// The `k`-th float of a key's value (0 past its width: a shorter value is padded).
fn at(v: [f32; 4], k: usize) -> f32 {
    v.get(k).copied().unwrap_or(0.0)
}

fn lerp(a: [f32; 4], b: [f32; 4], u: f32) -> [f32; 4] {
    std::array::from_fn(|k| (1.0 - u) * at(a, k) + u * at(b, k))
}

/// glTF appendix C: the dot product decides the arc (a negative one flips `b`), and nearly
/// parallel keys take the plain line; the result is a unit quaternion either way.
fn slerp(a: [f32; 4], b: [f32; 4], u: f32) -> [f32; 4] {
    let mut d = a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
    let mut b = b;
    if d < 0.0 {
        d = -d;
        b = b.map(|c| -c);
    }
    let d = d.clamp(0.0, 1.0);
    if 1.0 - d <= 1e-6 {
        return normalised(lerp(a, b, u));
    }
    let angle = d.acos();
    let (sin, sa, sb) = (angle.sin(), (angle * (1.0 - u)).sin(), (angle * u).sin());
    normalised(std::array::from_fn(|k| {
        (sa * at(a, k) + sb * at(b, k)) / sin
    }))
}

/// A cubic Hermite segment between two keys `interval` seconds apart: the out-tangent of the
/// first key and the in-tangent of the second, each scaled by the interval (glTF appendix C).
fn hermite(
    v0: [f32; 4],
    out0: [f32; 4],
    v1: [f32; 4],
    in1: [f32; 4],
    u: f32,
    interval: f32,
) -> [f32; 4] {
    let (u2, u3) = (u * u, u * u * u);
    let (h00, h10, h01, h11) = (
        2.0 * u3 - 3.0 * u2 + 1.0,
        u3 - 2.0 * u2 + u,
        -2.0 * u3 + 3.0 * u2,
        u3 - u2,
    );
    std::array::from_fn(|k| {
        h00 * at(v0, k)
            + h10 * at(out0, k) * interval
            + h01 * at(v1, k)
            + h11 * at(in1, k) * interval
    })
}

/// `q` at unit length; the identity when it has no length (a key that is all zero).
fn normalised(q: [f32; 4]) -> [f32; 4] {
    let len = q.iter().map(|c| c * c).sum::<f32>().sqrt();
    if len > 1e-6 {
        q.map(|c| c / len)
    } else {
        [0.0, 0.0, 0.0, 1.0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_1_SQRT_2, PI};

    fn channel(path: Path, times: &[f32], values: &[f32]) -> Channel {
        Channel {
            node: 0,
            path,
            interpolation: Interpolation::Linear,
            times: times.to_vec(),
            values: values.to_vec(),
        }
    }

    fn rig(n: usize, parents: Vec<Option<usize>>) -> Rig {
        Rig {
            rest: vec![Trs::IDENTITY; n],
            parents,
        }
    }

    /// A walk: translation along x at 1 m/s over two keys, the end keys holding beyond them.
    #[test]
    fn a_translation_walks_between_its_keys_and_holds_beyond_them() {
        let clip = Clip {
            name: "walk".into(),
            duration: 2.0,
            channels: vec![channel(
                Path::Translation,
                &[0.0, 2.0],
                &[0.0, 0.0, 0.0, 2.0, 0.0, 0.0],
            )],
        };
        clip.validate().expect("a valid clip");
        let r = rig(1, vec![None]);
        let x = |t: f64| sample(&r, &clip, t, false)[0].translation[0];
        assert_eq!(
            (x(-1.0), x(0.0), x(0.5), x(1.0), x(3.0)),
            (0.0, 0.0, 0.5, 1.0, 2.0)
        );
        assert_eq!(
            sample(&r, &clip, 3.0, true)[0].translation[0],
            1.0,
            "looped"
        );
        // A long-running loop keeps its phase: 86 400 s and 1 s into the clip, a metre along.
        assert!((sample(&r, &clip, 86_401.0, true)[0].translation[0] - 1.0).abs() < 1e-3);
    }

    /// A quarter turn about y over a second turns along the short arc, and a key that is all
    /// zero is the identity.
    #[test]
    fn a_rotation_turns_along_the_short_arc() {
        let clip = Clip {
            name: "turn".into(),
            duration: 1.0,
            channels: vec![channel(
                Path::Rotation,
                &[0.0, 1.0],
                &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, -1.0],
            )],
        };
        clip.validate().expect("a valid clip");
        let r = rig(1, vec![None]);
        let half = sample(&r, &clip, 0.5, false)[0].rotation;
        // Halfway from (0, 0, 0, 1) to (0, 0, 0, -1) along the arc: the sign flipped, so
        // the identity again rather than a turn.
        assert_eq!(half, [0.0, 0.0, 0.0, 1.0]);
        let mut zero = channel(Path::Rotation, &[0.0, 1.0], &[0.0; 8]);
        zero.path = Path::Scale;
        zero.values = vec![1.0, 1.0, 1.0, 2.0, 2.0, 2.0];
        assert!(zero.check("scale").is_ok());
        let bad = Channel {
            path: Path::Rotation,
            values: vec![0.0; 8],
            ..zero.clone()
        };
        assert!(bad.check("rot").expect_err("all zero").contains("all zero"));
    }

    #[test]
    fn a_quarter_turn_goes_through_45_degrees() {
        let clip = Clip {
            name: "turn".into(),
            duration: 1.0,
            channels: vec![channel(
                Path::Rotation,
                &[0.0, 1.0],
                &[0.0, 0.0, 0.0, 1.0, 0.0, FRAC_1_SQRT_2, 0.0, FRAC_1_SQRT_2],
            )],
        };
        let r = rig(1, vec![None]);
        let half = sample(&r, &clip, 0.5, false)[0].rotation;
        let want = (PI / 8.0).sin();
        assert!(
            (half[1] - want).abs() < 1e-5 && (half[3] - (PI / 8.0).cos()).abs() < 1e-5,
            "{half:?}"
        );
        // At the end a quarter turn about +Y: the matrix turns -Z (the forward) to -X, so a
        // model facing -Z at rest faces west.
        let m = trs_matrix(&sample(&r, &clip, 1.0, false)[0]);
        let fwd = m.transform_vector3(Vec3::NEG_Z);
        assert!((fwd - Vec3::NEG_X).length() < 1e-5, "{fwd:?}");
    }

    /// Step keys hold their value until the next; a cubic spline passes its keys.
    #[test]
    fn step_and_cubic_keys() {
        let mut step = channel(Path::Scale, &[0.0, 1.0], &[1.0, 1.0, 1.0, 3.0, 3.0, 3.0]);
        step.interpolation = Interpolation::Step;
        let clip = Clip {
            name: "s".into(),
            duration: 1.0,
            channels: vec![step],
        };
        let r = rig(1, vec![None]);
        assert_eq!(sample(&r, &clip, 0.75, false)[0].scale, [1.0; 3]);
        assert_eq!(sample(&r, &clip, 1.0, false)[0].scale, [3.0; 3]);
        let cubic = Channel {
            interpolation: Interpolation::CubicSpline,
            times: vec![0.0, 1.0],
            values: vec![
                0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0, // key 0: in, value, out
                0.0, 0.0, 0.0, 2.0, 2.0, 2.0, 0.0, 0.0, 0.0, // key 1
            ],
            ..channel(Path::Scale, &[], &[])
        };
        cubic.check("cubic").expect("valid");
        let clip = Clip {
            channels: vec![cubic],
            ..clip.clone()
        };
        let s = |t: f64| sample(&r, &clip, t, false)[0].scale[0];
        assert!(
            (s(0.5) - 1.5).abs() < 1e-5 && (s(0.0) - 1.0).abs() < 1e-6,
            "{} {}",
            s(0.5),
            s(0.0)
        );
    }

    /// What is wrong in a channel is said, never a panic: no key, a negative time, times out
    /// of order, too few values, a value too large, a node beyond the rig.
    #[test]
    fn broken_channels_are_refused_in_words() {
        let ok = channel(Path::Translation, &[0.0], &[0.0; 3]);
        let cases = [
            (channel(Path::Translation, &[], &[]), "no key"),
            (channel(Path::Translation, &[-1.0], &[0.0; 3]), "negative"),
            (
                channel(Path::Translation, &[1.0, 1.0], &[0.0; 6]),
                "ascending",
            ),
            (
                channel(Path::Translation, &[0.0, 2e6], &[0.0; 6]),
                "key times go up to",
            ),
            (channel(Path::Translation, &[0.0], &[0.0]), "values where"),
            (
                channel(Path::Translation, &[0.0], &[f32::NAN, 0.0, 0.0]),
                "not finite",
            ),
            (
                channel(Path::Translation, &[0.0], &[0.0, 0.0, 2e6]),
                "magnitude",
            ),
        ];
        for (ch, words) in cases {
            let why = ch.check("it").expect_err(words);
            assert!(why.contains(words), "{why}");
        }
        assert!(ok.check("it").is_ok());
        let clip = Clip {
            name: "c".into(),
            duration: -1.0,
            channels: vec![ok],
        };
        assert!(clip.validate().expect_err("duration").contains("duration"));
        // A channel to a node the rig does not hold is ignored; a non-finite time holds the
        // first key.
        let r = rig(1, vec![None]);
        let clip = Clip {
            name: "c".into(),
            duration: 1.0,
            channels: vec![Channel {
                node: 7,
                ..channel(Path::Scale, &[0.0], &[1.0; 3])
            }],
        };
        assert_eq!(sample(&r, &clip, 0.5, false), vec![Trs::IDENTITY]);
        assert_eq!(sample(&r, &clip, f64::NAN, false), vec![Trs::IDENTITY]);
        assert_eq!(sample(&r, &clip, f64::NAN, true), vec![Trs::IDENTITY]);
    }

    /// A child follows its parent chain, a parent may come after its child, a loop stops, and
    /// a node beyond the locals is the identity.
    #[test]
    fn model_space_follows_the_parent_chain() {
        let turn = |deg: f32| {
            let q = Quat::from_rotation_y(deg.to_radians());
            Trs {
                rotation: q.to_array(),
                ..Trs::IDENTITY
            }
        };
        let move_x = Trs {
            translation: [1.0, 0.0, 0.0],
            ..Trs::IDENTITY
        };
        let r = Rig {
            rest: vec![Trs::IDENTITY; 4],
            parents: vec![Some(2), None, None, Some(3)],
        };
        // Node 2 turns 90 degrees about y, node 0 (its child) moves 1 m along its own x.
        let mut local = r.rest.clone();
        local[2] = turn(90.0);
        local[0] = move_x;
        let space = r.space(&local);
        let p = (space[2] * trs_matrix(&move_x)).transform_point3(Vec3::ZERO);
        let q = (space[0] * Mat4::IDENTITY).transform_point3(Vec3::ZERO);
        assert!(
            (p - q).length() < 1e-6 && (q - Vec3::new(0.0, 0.0, -1.0)).length() < 1e-6,
            "{q:?}"
        );
        assert_eq!(space[1], Mat4::IDENTITY);
        assert_eq!(space[3], Mat4::IDENTITY, "a root with its rest transform");
        assert_eq!(r.rest_space(), vec![Mat4::IDENTITY; 4]);
        // A loop (3 under 0 under 2... and 2 under 3) ends, nobody hanging.
        let looped = Rig {
            rest: vec![Trs::IDENTITY; 3],
            parents: vec![Some(1), Some(2), Some(1)],
        };
        let space = looped.space(&[turn(90.0), Trs::IDENTITY, turn(90.0)]);
        assert_eq!(space.len(), 3);
        assert!((space[2].transform_vector3(Vec3::X) - Vec3::NEG_Z).length() < 1e-5);
        assert!(Rig::default().space(&[]).is_empty());
        assert!(!r.has(9) && r.has(0));
    }
}
