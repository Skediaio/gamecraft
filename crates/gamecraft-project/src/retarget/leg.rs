//! A planted foot pinned by the leg. Directions copied joint for joint onto a skeleton of
//! other proportions land a planted foot somewhere else every frame (the synthetic walk of
//! the tests slid 7 cm/s), so while the capture says a foot is planted the leg is solved
//! again, with the two-bone solve of the foot IK the renderer has
//! (`gamecraft_render::pose::two_bone`, the law of cosines): the ankle goes back to where it
//! landed, in the world the body walks through at the clip's speed. The solver is this
//! module's own in `f64`, as the retargeting is: the renderer is above it and is not imported.
//! A test of the renderer checks the two against each other.

use super::{
    Clip, IDENTITY, Quat, Target, Vec3, qconj, qmul, qnorm, qrot, vadd, vdot, vlen, vscale, vsub,
};
use serde::Serialize;

/// The solution of a two-bone chain ([`two_bone`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TwoBone {
    /// The upper joint's rotation, and the lower joint's, in the space the positions are in.
    pub upper: Quat,
    pub lower: Quat,
    /// Where the knee ends.
    pub knee: Vec3,
    /// Where the end of the chain lands: the target, or as far as the bones reach towards it.
    pub reached: Vec3,
}

/// Bends a two-bone chain so that its end lands on `target`: the chain `root`–`knee`–`end`
/// with the current rotations `upper` and `lower` of its two joints, bent towards `pole` (a
/// direction: the knee goes to that side of the line from the root to the target). The law of
/// cosines gives the knee; the upper bone is turned in the plane of the leg and the pole to
/// point at the knee's place, the lower bone is turned with it and then onto the target, and
/// nothing is twisted: each joint keeps every other turn it had. A target out of reach
/// straightens the leg towards it; `None` for a bone or a target that has no length, or a
/// pole along the leg. The same solve as the foot IK of the renderer
/// (`gamecraft_render::pose::two_bone`), in `f64`: there too the lower joint keeps its own
/// rotation since 2026-12-11 (before that it took the upper's, which is right only for a
/// chain that is straight in its current pose). The two are not one function: the
/// retargeting is below the renderer and imports nothing of it.
pub fn two_bone(
    root: Vec3,
    knee: Vec3,
    end: Vec3,
    target: Vec3,
    pole: Vec3,
    upper: Quat,
    lower: Quat,
) -> Option<TwoBone> {
    let upper_vec = vsub(knee, root);
    let lower_vec = vsub(end, knee);
    let (l1, l2) = (vlen(upper_vec), vlen(lower_vec));
    if !(l1.is_finite() && l2.is_finite() && l1 > 1e-6 && l2 > 1e-6) {
        return None;
    }
    let want = vsub(target, root);
    let d = vlen(want);
    if !(d.is_finite() && d > 1e-6) {
        return None;
    }
    let dir = vscale(want, 1.0 / d);
    // The pole's part perpendicular to the leg's line: the side the knee bends to.
    let along = vdot(pole, dir);
    let bend = vsub(pole, vscale(dir, along));
    let bend_len = vlen(bend);
    if !(bend_len.is_finite() && bend_len > 1e-5) {
        return None;
    }
    let bend = vscale(bend, 1.0 / bend_len);
    // As far as the bones reach, and no further than they fold.
    let d = d.clamp((l1 - l2).abs(), l1 + l2);
    let cos_a = ((l1 * l1 + d * d - l2 * l2) / (2.0 * l1 * d)).clamp(-1.0, 1.0);
    let sin_a = (1.0 - cos_a * cos_a).max(0.0).sqrt();
    let knee_dir = vadd(vscale(dir, cos_a), vscale(bend, sin_a));
    let knee_pos = vadd(root, vscale(knee_dir, l1));
    let reached = vadd(root, vscale(dir, d));
    // The upper bone is turned to point at the knee's place; the lower, turned with it, to
    // the target from there.
    let q1 = turn_to(unit(upper_vec)?, knee_dir, bend)?;
    let upper_new = qmul(q1, upper);
    let low0 = unit(qrot(q1, lower_vec))?;
    let low1 = unit(vsub(reached, knee_pos))?;
    let q2 = turn_to(low0, low1, bend)?;
    Some(TwoBone {
        upper: upper_new,
        lower: qmul(q2, qmul(q1, lower)),
        knee: knee_pos,
        reached,
    })
}

/// The direction of `v`; `None` when it has no length.
fn unit(v: Vec3) -> Option<Vec3> {
    let l = vlen(v);
    (l.is_finite() && l > 1e-9).then(|| vscale(v, 1.0 / l))
}

/// The smallest rotation that turns `from` onto `to` (both of unit length), or half a turn
/// about `axis` when they are opposite; `None` when they are opposite and the axis is along
/// them, or either has no length.
fn turn_to(from: Vec3, to: Vec3, axis: Vec3) -> Option<Quat> {
    let dot = vdot(from, to);
    if dot > 1.0 - 1e-6 {
        return Some(IDENTITY);
    }
    if dot < -1.0 + 1e-6 {
        let axis = super::vcross(axis, from);
        let len = vlen(axis);
        return (len.is_finite() && len > 1e-5).then(|| {
            let u = vscale(axis, 1.0 / len);
            [u[0], u[1], u[2], 0.0]
        });
    }
    if !dot.is_finite() {
        return None;
    }
    let c = super::vcross(from, to);
    Some(qnorm([c[0], c[1], c[2], 1.0 + dot]))
}

/// What the pinning of one contact came to, for the report of a retargeting.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Pinning {
    /// The foot, by the skeleton's joint.
    pub foot: String,
    /// When its contact began, seconds into the clip.
    pub from_s: f64,
    /// The last frame of its contact, seconds into the clip.
    pub to_s: f64,
    /// How far the ankle was from where it landed at its worst while pinned, metres: within
    /// [`super::PIN_TOLERANCE_M`] where the leg could reach; further where it could not (a
    /// capture given a speed it did not walk at, a leg stretched straight).
    pub drift_m: f64,
}

/// A contact of the capture: a foot of the skeleton, the first frame of its run and the
/// frame after its last one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub foot: String,
    pub from: usize,
    pub to: usize,
}

/// The leg a foot's joint is the ankle of: the thigh and the calf above it, by the canonical
/// names (`thigh_l`, `calf_l`, `foot_l`), each the parent of the next; `None` for a foot the
/// skeleton has no such chain over.
pub fn leg_of(target: &Target, foot: usize) -> Option<(usize, usize)> {
    let name = target.joints.get(foot).map(|j| j.name.as_str())?;
    let side = name.strip_prefix("foot_")?;
    let thigh = target.index(&format!("thigh_{side}"))?;
    let calf = target.index(&format!("calf_{side}"))?;
    let parent = |i: usize| target.joints.get(i).and_then(|j| j.parent);
    ((parent(calf) == Some(thigh)) && (parent(foot) == Some(calf))).then_some((thigh, calf))
}

/// A key the pinning writes: the local rotation of a joint of the skeleton at a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fix {
    joint: usize,
    frame: usize,
    local: [f32; 4],
}

/// Pins the ankles of the contacts `runs` where they landed: each frame of a run after its
/// first, the leg is solved from the hip as the clip has it to the ankle's place of the first
/// frame, moved back through the clip at its `speed` along `travel`, the way the body walks
/// through the world (the clip is in place, and a point of the world travels the other way
/// through it at the speed the body walks at; -Z for a clip that faces the way it goes). The
/// foot keeps
/// the rotation the retargeting gave it. What each run came to is answered, and a foot with
/// no thigh and calf above it by name is said and left as it is: a frame the solver refuses
/// (a leg stretched straight) keeps its pose and counts as drift. The frame after a run is
/// not touched: the swing starts from the pose the retargeting gave.
pub fn pin(
    clip: &mut Clip,
    target: &Target,
    runs: &[Run],
    speed: f64,
    travel: Vec3,
) -> Result<(Vec<Pinning>, Vec<String>), String> {
    let (fixes, pinned, notes) = pinned(clip, target, runs, speed, travel)?;
    for fix in &fixes {
        let Some(name) = target.joints.get(fix.joint).map(|j| j.name.as_str()) else {
            continue;
        };
        let Some(track) = clip.tracks.iter_mut().find(|t| t.joint == name) else {
            continue;
        };
        if let Some(slot) = track.rotation.get_mut(fix.frame) {
            *slot = fix.local;
        }
    }
    Ok((pinned, notes))
}

/// What [`pinned`] found: the keys to write, what each run came to, and what was left alone.
type Pinned = (Vec<Fix>, Vec<Pinning>, Vec<String>);

/// The keys [`pin`] writes, and what each run came to, read off the clip as it is.
fn pinned(
    clip: &Clip,
    target: &Target,
    runs: &[Run],
    speed: f64,
    travel: Vec3,
) -> Result<Pinned, String> {
    let bound = target.bind(clip)?;
    let time = |f: usize| clip.times.get(f).copied().unwrap_or(0.0) as f64;
    let mut fixes = Vec::new();
    let mut done: Vec<Pinning> = Vec::with_capacity(runs.len());
    let mut notes = Vec::new();
    for run in runs {
        let Some(foot) = target.index(&run.foot) else {
            continue;
        };
        let Some((thigh, calf)) = leg_of(target, foot) else {
            notes.push(format!(
                "`{}` has no thigh and calf above it by name (thigh_*, calf_*), so its leg is \
                 not solved and the foot slides as it was retargeted",
                run.foot
            ));
            continue;
        };
        let Some(landed) = target.pose(&bound, run.from).0.get(foot).copied() else {
            continue;
        };
        let above = target.joints.get(thigh).and_then(|j| j.parent);
        let mut drift = 0.0_f64;
        for f in run.from + 1..run.to {
            let (position, rotation) = target.pose(&bound, f);
            let (Some(hip), Some(knee), Some(ankle)) = (
                position.get(thigh).copied(),
                position.get(calf).copied(),
                position.get(foot).copied(),
            ) else {
                continue;
            };
            let (Some(upper), Some(under), Some(foot_rot)) = (
                rotation.get(thigh).copied(),
                rotation.get(calf).copied(),
                rotation.get(foot).copied(),
            ) else {
                continue;
            };
            let back = -speed * (time(f) - time(run.from));
            let want = vadd(landed, vscale(travel, back));
            // The knee bends as the clip has it, in the plane of its leg; a leg stretched
            // straight says no side, and the hips' forward serves.
            let forward = above
                .and_then(|p| rotation.get(p).copied())
                .map_or([0.0, 0.0, -1.0], |q| qrot(q, [0.0, 0.0, -1.0]));
            let solved = two_bone(hip, knee, ankle, want, vsub(knee, hip), upper, under)
                .or_else(|| two_bone(hip, knee, ankle, want, forward, upper, under));
            let Some(solved) = solved else {
                drift = drift.max(vlen(vsub(ankle, want)));
                continue;
            };
            drift = drift.max(vlen(vsub(solved.reached, want)));
            let parent_w = above
                .and_then(|p| rotation.get(p).copied())
                .unwrap_or(IDENTITY);
            for (joint, world, under) in [
                (thigh, solved.upper, parent_w),
                (calf, solved.lower, solved.upper),
                (foot, foot_rot, solved.lower),
            ] {
                let local = qnorm(qmul(qconj(under), world));
                fixes.push(Fix {
                    joint,
                    frame: f,
                    local: [
                        local[0] as f32,
                        local[1] as f32,
                        local[2] as f32,
                        local[3] as f32,
                    ],
                });
            }
        }
        done.push(Pinning {
            foot: run.foot.clone(),
            from_s: time(run.from),
            to_s: time(run.to.saturating_sub(1)),
            drift_m: drift,
        });
    }
    Ok((fixes, done, notes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: Vec3, b: Vec3) {
        assert!(vlen(vsub(a, b)) < 1e-9, "{a:?} against {b:?}");
    }

    /// The law of cosines: a leg of two bones reaches a target under its hip with the knee
    /// bent to the pole, its bones keeping their lengths; the shin, turned from the knee to
    /// the target however the knee was bent before; out of reach it straightens towards it,
    /// as far as the bones go; a pole along the leg, or a bone without length, is refused.
    #[test]
    fn two_bones_reach_a_target_bending_to_the_pole() {
        use gamecraft_math::Portable;
        // Both bones along -Y of their own frames at rest, a thigh of 0.45 and a shin of
        // 0.4; the knee is bent 20 degrees now.
        let (sin, cos) = (10.0_f64.to_radians()).psin_cos();
        let upper = IDENTITY;
        let lower = [sin, 0.0, 0.0, cos];
        let root = [0.0, 1.0, 0.0];
        let knee = vadd(root, [0.0, -0.45, 0.0]);
        let end = vadd(knee, vscale(qrot(lower, [0.0, -1.0, 0.0]), 0.4));
        let target = [0.0, 0.25, -0.25];
        let solved =
            two_bone(root, knee, end, target, [0.0, 0.0, -1.0], upper, lower).expect("it solves");
        near(solved.reached, target);
        let (thigh, shin) = (vsub(solved.knee, root), vsub(solved.reached, solved.knee));
        assert!((vlen(thigh) - 0.45).abs() < 1e-9);
        assert!((vlen(shin) - 0.4).abs() < 1e-9);
        // The knee is ahead of the line from the hip to the target.
        let line = 0.25 * (1.0 - solved.knee[1]) / 0.75;
        assert!(
            solved.knee[2] < -line,
            "the knee is ahead: {:?}",
            solved.knee
        );
        // The rotations are unit, and each turns its rest bone onto the solved one: the
        // shin points from the knee at the target whatever way the knee was bent before.
        for q in [solved.upper, solved.lower] {
            assert!(
                (super::super::qdot(q, q).sqrt() - 1.0).abs() < 1e-9,
                "{q:?}"
            );
        }
        let dir = |v: Vec3| vscale(v, 1.0 / vlen(v));
        let turned = qrot(solved.upper, [0.0, -1.0, 0.0]);
        assert!(vdot(dir(turned), dir(thigh)) > 1.0 - 1e-9);
        let shin_turned = qrot(solved.lower, [0.0, -1.0, 0.0]);
        assert!(
            vdot(shin_turned, dir(shin)) > 1.0 - 1e-9,
            "the shin points {:?}, the knee to the ankle {:?}",
            shin_turned,
            dir(shin)
        );
        // Out of reach: straight towards it, as far as the bones go.
        let far = two_bone(
            root,
            knee,
            end,
            [0.0, 0.0, -3.0],
            [0.0, 0.0, -1.0],
            upper,
            lower,
        )
        .expect("it solves");
        assert!((vlen(vsub(far.reached, root)) - 0.85).abs() < 1e-9);
        // A pole along a straight leg, or a bone of no length: refused.
        let straight = ([0.0, 1.0, 0.0], [0.0, 0.5, 0.0], [0.0, 0.0, 0.0]);
        assert!(
            two_bone(
                straight.0,
                straight.1,
                straight.2,
                [0.0, -0.2, 0.0],
                [0.0, -1.0, 0.0],
                upper,
                upper
            )
            .is_none()
        );
        assert!(
            two_bone(
                root,
                root,
                end,
                [0.0, 0.15, -0.3],
                [0.0, 0.0, -1.0],
                upper,
                lower
            )
            .is_none()
        );
    }
}
