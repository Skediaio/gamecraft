//! Levels of detail of skinned meshes (`docs/design/characters.md`, *Levels of detail of
//! skinned meshes*): which level each character draws its skin at, chosen as a rigid model's
//! are. A skinned model names its levels as a rigid one does (`<mesh>_LOD0`, `<mesh>_LOD1`,
//! ...: `gamecraft_project::lod`), and every level is a skinned item of its own over the one
//! skin, so all levels share the skeleton and the character's one palette.
//!
//! **The rule.** The level ends are the rigid model's ([`gamecraft_project::lod::LodDistances`]:
//! the component, the file, else the screen-size rule from the model's size), and a level is
//! chosen with VisionCraft's own choice and hysteresis ([`vc::lod::select`], 1 m), from the
//! distance between the camera and the character's bounding sphere scaled by the quality's
//! distance share, per character (a rigid item chooses per 8 m cell of instances). Past the
//! last end a character keeps the coarsest level: a skinned item has no cull distance, so a
//! squad on a far ridge is still drawn.
//!
//! **What a level change costs.** The palette of a character is posed once per frame whatever
//! its level ([`crate::WorldRenderer`]'s `skin`), and handed to the item of its level only. A
//! character that changes level moves from one item's instance list to the other's
//! (`set_skinned_instances` on both, with the palettes): no rebuild of the scene, no pose done
//! twice. A model with one skinned level draws exactly as before.
//!
//! The palette is updated every frame at every level: a lower rate far away is not done (it
//! would save the upload, not the pose, which is the larger cost).

use glam::{Mat4, Vec3};
use visioncraft_render as vc;

/// The level each instance draws at, finest 0: `instances` are where the characters stand
/// (model to world), `sphere` the centre and radius of the model's box in its own axes,
/// `ends` where each level ends, metres (the last one's end is where a rigid model would stop
/// drawing; past it the coarsest level stays), `scale` the share of the distances the
/// quality asks for (1 for a picture), `before` the level each had the frame before (empty,
/// or of another length, the first time). One level per instance, never past the last.
pub fn choose(
    eye: Vec3,
    instances: &[Mat4],
    sphere: (Vec3, f32),
    ends: &[f32],
    scale: f32,
    before: &[usize],
) -> Vec<usize> {
    let levels = ends.len().max(1);
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let (centre, radius) = sphere;
    instances
        .iter()
        .enumerate()
        .map(|(i, m)| {
            if levels == 1 {
                return 0;
            }
            let at = m.transform_point3(centre);
            let grown = m
                .x_axis
                .truncate()
                .length()
                .max(m.y_axis.truncate().length());
            let reach = if (radius * grown).is_finite() {
                radius * grown
            } else {
                0.0
            };
            let gap = at.distance(eye) - reach;
            // Checked before the clamp: `f32::max` takes 0 over a NaN.
            if !gap.is_finite() {
                return levels - 1;
            }
            let d = gap.max(0.0) / scale;
            let current = (before.len() == instances.len())
                .then(|| before.get(i).copied())
                .flatten();
            vc::lod::select(d, ends, current, vc::lod::HYSTERESIS_M).min(levels - 1)
        })
        .collect()
}

/// A plan or elevation chooses by its height for every character, as for rigid models.
pub(crate) fn choose_orthographic(
    height_m: f32,
    count: usize,
    ends: &[f32],
    scale: f32,
) -> Vec<usize> {
    let level = vc::lod::select(height_m / scale, ends, None, vc::lod::HYSTERESIS_M)
        .min(ends.len().saturating_sub(1));
    vec![level; count]
}

/// The centre and radius of a box, `(min, max)` in a model's own axes; the origin and 0 for
/// a box that is not finite.
pub fn sphere_of(bounds: (Vec3, Vec3)) -> (Vec3, f32) {
    let (lo, hi) = bounds;
    if !(lo.is_finite() && hi.is_finite()) {
        return (Vec3::ZERO, 0.0);
    }
    ((lo + hi) * 0.5, (hi - lo).length() * 0.5)
}

/// The places among `levels` (the level each listed instance draws at) of the instances that
/// draw at `level`, in their order.
pub fn at_level(levels: &[usize], level: usize) -> Vec<usize> {
    levels
        .iter()
        .enumerate()
        .filter_map(|(i, &l)| (l == level).then_some(i))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(z: f32) -> Mat4 {
        Mat4::from_translation(Vec3::new(0.0, 0.0, -z))
    }

    /// Near the finest, far the coarsest, past the last end still the coarsest; one level is
    /// always level 0.
    #[test]
    fn levels_follow_the_distance() {
        let sphere = (Vec3::new(0.0, 0.9, 0.0), 1.0);
        let ends = [20.0, 60.0];
        let eye = Vec3::new(0.0, 0.9, 0.0);
        let instances = [at(5.0), at(40.0), at(500.0)];
        assert_eq!(choose(eye, &instances, sphere, &ends, 1.0, &[]), [0, 1, 1]);
        assert_eq!(
            choose(eye, &instances, sphere, &[f32::INFINITY], 1.0, &[]),
            [0, 0, 0]
        );
        // A quality that halves the distances: the second is past 20 m only at 2 x 20 m.
        assert_eq!(
            choose(eye, &[at(30.0)], sphere, &ends, 2.0, &[]),
            [0],
            "at half distances 29 m reads as 14.5 m"
        );
    }

    /// The hysteresis: a character just past an end keeps the level it had.
    #[test]
    fn a_level_holds_within_the_hysteresis() {
        let sphere = (Vec3::ZERO, 0.0);
        let ends = [20.0, 60.0];
        let eye = Vec3::ZERO;
        let just_past = [at(20.5)];
        assert_eq!(choose(eye, &just_past, sphere, &ends, 1.0, &[]), [1]);
        assert_eq!(choose(eye, &just_past, sphere, &ends, 1.0, &[0]), [0]);
        assert_eq!(choose(eye, &[at(22.0)], sphere, &ends, 1.0, &[0]), [1]);
    }

    /// Hostile numbers never panic and never pick a level past the last.
    #[test]
    fn hostile_numbers_pick_a_level() {
        let nan = Mat4::from_translation(Vec3::splat(f32::NAN));
        let ends = [20.0, 60.0];
        let levels = choose(
            Vec3::ZERO,
            &[nan],
            (Vec3::ZERO, f32::INFINITY),
            &ends,
            f32::NAN,
            &[7],
        );
        assert_eq!(levels, [1]);
        assert_eq!(
            sphere_of((Vec3::splat(f32::NAN), Vec3::ONE)),
            (Vec3::ZERO, 0.0)
        );
        assert_eq!(at_level(&[0, 1, 1, 0], 1), [1, 2]);
    }
}
