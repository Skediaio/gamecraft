//! What the models of a frame drew, counted again on the CPU by the renderer's own rule, for
//! the numbers an agent reads with a picture ([`crate::ModelStats`]): the renderer counts the
//! instances and triangles of a frame, but not per model and per level, and an agent cannot
//! look at pictures.
//!
//! The rule of VisionCraft's renderer for an item with levels (`add_lod_item`, `lod.rs`
//! there): the instances are grouped in cells of 8 m on the ground; a cell is drawn at the
//! level for the distance from the eye to the cell's box (the nearest of its points, the box
//! of every level's mesh under every instance of the cell) or the height of an orthographic
//! view. A cell is culled beyond the last level's distance; a cell whose box lies outside the view, beyond one of the six clip planes, is
//! not drawn. A picture starts settled (no hysteresis, no dissolve between two levels), so
//! the count of a picture is exact; a live frame differs for the few frames a hand-over
//! dissolves over, and where a camera lingers on a threshold. A live frame at a lower quality
//! divides every distance by the quality's share (40 % low, 50 % medium; a picture is drawn at
//! the highest, 100 %): the count of a live view does the same.
//!
//! The field of the view divides them too, by [`field_scale`] (since 2026-12-06): a view's
//! distances are metres of the rule's reference view (60 degrees), and a lens that magnifies
//! keeps the detail as far as it magnifies. The renderer is told the scale of the field for
//! every frame and picture (`visioncraft_render::Renderer::set_view_distance`), and what it
//! chooses itself is given the quality's share times it.

use gamecraft_math::deg_to_rad;
use glam::{Mat4, Vec3, Vec4};
use std::collections::BTreeMap;

/// The side of a cell of instances the renderer decides by, metres.
const CELL_M: f32 = 8.0;

/// The distance proxy VisionCraft uses to select rigid levels.
#[derive(Clone, Copy)]
pub(crate) enum LodDistance {
    Eye(Vec3),
    OrthographicHeight(f32),
}

impl From<Vec3> for LodDistance {
    fn from(eye: Vec3) -> Self {
        Self::Eye(eye)
    }
}

impl LodDistance {
    pub(crate) fn for_projection(proj: Mat4, eye: Vec3) -> Self {
        if visioncraft_render::shadow::is_orthographic(proj) {
            Self::OrthographicHeight(2.0 / proj.y_axis.y.abs().max(1e-9))
        } else {
            Self::Eye(eye)
        }
    }

    fn to_box(self, (lo, hi): (Vec3, Vec3)) -> f32 {
        match self {
            Self::Eye(eye) => eye.max(lo).min(hi).distance(eye),
            Self::OrthographicHeight(height) => height,
        }
    }
}

/// The level a distance draws at: the first whose end is at or beyond it; `None` beyond the
/// last.
pub(crate) fn select(d: f32, until: &[f32]) -> Option<usize> {
    until.iter().position(|&end| d <= end)
}

/// What VisionCraft takes for a view distance, at the least and the most
/// (`Renderer::set_view_distance` clamps to it).
pub(crate) const FIELD_SCALE_RANGE: (f32, f32) = (0.05, 20.0);

/// How far a perspective view of the vertical field `fov_y_deg` keeps a model's detail, as a
/// multiple of the distances of the rule's reference view
/// ([`gamecraft_project::lod::REFERENCE_FOV_Y_DEG`], 60 degrees): the tangent of half the
/// reference field over the tangent of half the view's. A model `d` metres away covers as
/// many pixels of the picture's height as one `d / scale` metres away in the reference view,
/// so its levels end and it stops drawing there: a 4x lens, whose field has a quarter of the
/// tangent, keeps a model's detail four times as far as the eye does, and a wider field less
/// far. The picture's size in pixels does not count. `1` for a field that is not a finite
/// number of degrees between 0 and 180, and never outside [`FIELD_SCALE_RANGE`].
pub(crate) fn field_scale(fov_y_deg: f64) -> f32 {
    if !(fov_y_deg.is_finite() && fov_y_deg > 0.0 && fov_y_deg < 180.0) {
        return 1.0;
    }
    let half = deg_to_rad(fov_y_deg / 2.0).tan();
    if !(half.is_finite() && half > 0.0) {
        return 1.0;
    }
    let scale = deg_to_rad(gamecraft_project::lod::REFERENCE_FOV_Y_DEG / 2.0).tan() / half;
    if !(scale.is_finite() && scale > 0.0) {
        return 1.0;
    }
    (scale as f32).clamp(FIELD_SCALE_RANGE.0, FIELD_SCALE_RANGE.1)
}

/// The box holding two boxes.
fn union(a: (Vec3, Vec3), b: (Vec3, Vec3)) -> (Vec3, Vec3) {
    (a.0.min(b.0), a.1.max(b.1))
}

/// The box holding a box moved and scaled by `m`: its eight corners through the matrix.
fn transform_bounds(m: Mat4, b: (Vec3, Vec3)) -> (Vec3, Vec3) {
    let corners = (0..8).map(|k| {
        Vec3::new(
            if k & 1 == 0 { b.0.x } else { b.1.x },
            if k & 2 == 0 { b.0.y } else { b.1.y },
            if k & 4 == 0 { b.0.z } else { b.1.z },
        )
    });
    // The first corner's box, grown by the others (the box itself is not moved along).
    let mut corners = corners.map(|c| m.transform_point3(c));
    let first = corners.next().map_or(b, |p| (p, p));
    corners.fold(first, |out, p| union(out, (p, p)))
}

/// The renderer's hysteresis: a cell whose box lies within this distance (metres at the
/// highest quality) of an end of the level it drew at the frame before keeps that level.
pub(crate) const HYSTERESIS_M: f32 = 1.0;

/// The level a cell draws at from `eye` by the box of its meshes: the distance from the eye
/// to the nearest point of the box, divided by `lod_scale`, against the end of each level
/// ([`select`]); `until.len()` beyond the last, as the renderer says "culled" (and for a list
/// without ends). Given the level of the frame before (`current`; `None` the first time, and
/// for a settled picture), a cell within [`HYSTERESIS_M`] of the ends of that level keeps it,
/// as the renderer keeps a level. The level a cell was left at is the one to hand back.
pub(crate) fn level_from(
    distance: impl Into<LodDistance>,
    bounds: (Vec3, Vec3),
    until: &[f32],
    lod_scale: f32,
    current: Option<usize>,
) -> usize {
    let culled = until.len();
    let Some(&last) = until.last() else {
        return culled;
    };
    let distance = distance.into();
    let lod_scale = if lod_scale.is_finite() && lod_scale > 0.0 {
        lod_scale
    } else {
        1.0
    };
    let d = distance.to_box(bounds) / lod_scale;
    let raw = select(d, until).unwrap_or(culled);
    let Some(c) = current.filter(|&c| c <= culled && matches!(distance, LodDistance::Eye(_)))
    else {
        return raw;
    };
    let low = match c {
        0 => f32::NEG_INFINITY,
        k if k < until.len() => match until.get(k - 1) {
            Some(&end) => end,
            None => f32::NEG_INFINITY,
        },
        _ => last,
    };
    let high = match until.get(c) {
        Some(&end) => end,
        None => f32::INFINITY,
    };
    if d >= low - HYSTERESIS_M && d <= high + HYSTERESIS_M {
        c
    } else {
        raw
    }
}

/// Whether the box `lo..hi` lies entirely beyond one clip plane of the view-projection
/// `view_proj` (the near and far planes included): true when nothing of it is in the view.
/// The test of a box by its centre and its extents (the p-vertex test: for each plane, the
/// corner of the box furthest inside it), the same one the renderer applies, so the count
/// matches what it draws.
pub(crate) fn outside(view_proj: Mat4, b: (Vec3, Vec3)) -> bool {
    let (c, e) = ((b.0 + b.1) * 0.5, (b.1 - b.0) * 0.5);
    let rows = view_proj.transpose();
    let (x, y, z, w) = (rows.x_axis, rows.y_axis, rows.z_axis, rows.w_axis);
    let beyond = |n: Vec4| n.truncate().dot(c) + n.w + n.truncate().abs().dot(e) < 0.0;
    beyond(w + x) || beyond(w - x) || beyond(w + y) || beyond(w - y) || beyond(z) || beyond(w - z)
}

/// What one model item drew in a view: how many instances, and per level how many with
/// their triangles.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Count {
    pub drawn: usize,
    pub culled: usize,
    /// (instances, triangles) per level, finest first.
    pub levels: Vec<(usize, u64)>,
}

/// Counts what the renderer draws of one model item in the view from `eye` through
/// `view_proj` (`projection * view`): `instances` are its instance matrices, `triangles`
/// the triangles each level submits per instance, `bounds` the box of the item's meshes in
/// their own axes, `until_m` where each level ends (the last: the draw distance) and
/// `lod_scale` what the renderer divides the distances by (1 for a picture; the live
/// quality's share for a live frame).
pub(crate) fn count(
    instances: &[Mat4],
    triangles: &[u64],
    bounds: (Vec3, Vec3),
    until_m: &[f64],
    view_proj: Mat4,
    distance: impl Into<LodDistance>,
    lod_scale: f32,
) -> Count {
    let distance = distance.into();
    // The renderer scales the distance, not the ends: the same choice.
    let lod_scale = if lod_scale.is_finite() && lod_scale > 0.0 {
        lod_scale
    } else {
        1.0
    };
    let until: Vec<f32> = until_m.iter().map(|&end| end as f32).collect();
    let mut cells: BTreeMap<(i32, i32), ((Vec3, Vec3), usize)> = BTreeMap::new();
    for &m in instances {
        let key = (
            (m.w_axis.x / CELL_M).floor() as i32,
            (m.w_axis.z / CELL_M).floor() as i32,
        );
        let moved = transform_bounds(m, bounds);
        cells
            .entry(key)
            .and_modify(|(box_, n)| {
                *box_ = union(*box_, moved);
                *n += 1;
            })
            .or_insert((moved, 1));
    }
    let mut out = Count {
        levels: vec![(0, 0); until.len()],
        ..Count::default()
    };
    for ((lo, hi), n) in cells.values() {
        if outside(view_proj, (*lo, *hi)) {
            out.culled += n;
            continue;
        }
        match select(distance.to_box((*lo, *hi)) / lod_scale, &until) {
            Some(k) => {
                out.drawn += n;
                if let Some(slot) = out.levels.get_mut(k) {
                    slot.0 += n;
                    slot.1 += *n as u64 * triangles.get(k).copied().unwrap_or(0);
                }
            }
            None => out.culled += n,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_math::rad_to_deg;

    /// An instance at `x` on the ground: a unit box.
    fn at(x: f32) -> Mat4 {
        Mat4::from_translation(Vec3::new(x, 0.0, 0.0))
    }

    /// A view-projection looking down -z from the origin, 90 degrees, 0.1 to 100 m.
    fn looking_down_z() -> Mat4 {
        let view = Mat4::look_at_rh(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y);
        Mat4::perspective_rh(std::f32::consts::FRAC_PI_2, 1.0, 0.1, 100.0) * view
    }

    #[test]
    fn orthographic_lod_uses_view_height_even_when_the_eye_is_far_away() {
        let eye = Vec3::new(0.0, 0.0, 100.0);
        let proj = Mat4::orthographic_rh(-3.0, 3.0, -3.0, 3.0, 1.0, 200.0);
        let view = Mat4::look_at_rh(eye, Vec3::ZERO, Vec3::Y);
        let bounds = (Vec3::splat(-0.5), Vec3::splat(0.5));
        let distance = LodDistance::for_projection(proj, eye);
        let counted = count(
            &[Mat4::IDENTITY],
            &[12, 4],
            bounds,
            &[10.0, 150.0],
            proj * view,
            distance,
            1.0,
        );
        assert_eq!(counted.levels, [(1, 12), (0, 0)]);
        assert_eq!(level_from(distance, bounds, &[6.1, 150.0], 1.0, Some(1)), 0);
    }

    #[test]
    fn the_level_is_the_first_whose_end_reaches_the_distance() {
        let until = [20.0, 60.0, 150.0];
        assert_eq!(select(0.0, &until), Some(0));
        assert_eq!(select(20.0, &until), Some(0));
        assert_eq!(select(20.1, &until), Some(1));
        assert_eq!(select(150.0, &until), Some(2));
        assert_eq!(select(150.1, &until), None);
        assert_eq!(select(1e9, &[f32::INFINITY]), Some(0));
    }

    #[test]
    fn instances_take_the_level_of_their_cell_and_vanish_beyond_the_draw_distance() {
        let (view_proj, eye) = (looking_down_z(), Vec3::ZERO);
        // On the line of sight (z = -d), a unit box under each: near, middle, far, too far.
        let instances: Vec<Mat4> = [10.0, 40.0, 100.0, 1000.0]
            .iter()
            .map(|&d| Mat4::from_translation(Vec3::new(0.0, 0.0, -d)))
            .collect();
        let bounds = (Vec3::splat(-0.5), Vec3::splat(0.5));
        let c = count(
            &instances,
            &[36, 24, 12],
            bounds,
            &[20.0, 60.0, 150.0],
            view_proj,
            eye,
            1.0,
        );
        assert_eq!(c.drawn, 3);
        assert_eq!(c.culled, 1);
        assert_eq!(
            c.levels,
            vec![(1, 36), (1, 24), (1, 12)],
            "the box of the cell counts, not the origin of the instance: 10 - 0.5 is inside 20"
        );
        // Two instances in one cell share a level.
        let pair = [at(1.0), at(2.0)];
        let c = count(
            &pair,
            &[12],
            bounds,
            &[100.0],
            view_proj,
            Vec3::new(0.0, 0.0, 5.0),
            1.0,
        );
        assert_eq!((c.drawn, c.culled, c.levels.clone()), (2, 0, vec![(2, 24)]));
        // No instances: nothing drawn, and still a row per level.
        let c = count(&[], &[12], bounds, &[100.0], view_proj, Vec3::ZERO, 1.0);
        assert_eq!((c.drawn, c.culled, c.levels.clone()), (0, 0, vec![(0, 0)]));
    }

    #[test]
    fn a_box_outside_the_view_is_not_drawn() {
        let view_proj = looking_down_z();
        let box_ = |c: Vec3, h: f32| (c - Vec3::splat(h), c + Vec3::splat(h));
        assert!(!outside(view_proj, box_(Vec3::new(0.0, 0.0, -10.0), 1.0)));
        assert!(
            outside(view_proj, box_(Vec3::new(0.0, 0.0, 10.0), 1.0)),
            "behind"
        );
        assert!(
            outside(view_proj, box_(Vec3::new(0.0, 0.0, -500.0), 1.0)),
            "beyond far"
        );
        assert!(
            outside(view_proj, box_(Vec3::new(-40.0, 0.0, -10.0), 1.0)),
            "left out"
        );
        assert!(
            !outside(view_proj, box_(Vec3::new(-10.0, 0.0, -10.0), 1.0)),
            "at the edge, partly in"
        );
        // In the count: behind the camera is culled like beyond the draw distance.
        let c = count(
            &[Mat4::from_translation(Vec3::new(0.0, 0.0, 5.0))],
            &[12],
            (Vec3::splat(-0.5), Vec3::splat(0.5)),
            &[100.0],
            view_proj,
            Vec3::ZERO,
            1.0,
        );
        assert_eq!((c.drawn, c.culled), (0, 1));
        // A live frame at a lower quality divides the distance: at half, a crate 100 m away
        // is beyond a draw distance of 150 m.
        let c = count(
            &[Mat4::from_translation(Vec3::new(0.0, 0.0, -100.0))],
            &[12],
            (Vec3::splat(-0.5), Vec3::splat(0.5)),
            &[150.0],
            view_proj,
            Vec3::ZERO,
            0.5,
        );
        assert_eq!((c.drawn, c.culled), (0, 1), "half the distances");
        let c = count(
            &[Mat4::from_translation(Vec3::new(0.0, 0.0, -100.0))],
            &[12],
            (Vec3::splat(-0.5), Vec3::splat(0.5)),
            &[150.0],
            view_proj,
            Vec3::ZERO,
            f32::NAN,
        );
        assert_eq!(c.drawn, 1, "a scale that is not a number counts as 1");
    }

    /// A cell on the ground, 3 m high: its box from the origin over 128 m.
    fn cell_box() -> (Vec3, Vec3) {
        (Vec3::ZERO, Vec3::new(128.0, 3.0, 128.0))
    }

    #[test]
    fn a_cell_keeps_the_side_of_a_threshold_it_came_from_for_a_metre() {
        let bounds = cell_box();
        // The eye over the middle of the cell, `height` up: the box's top is 3 m below.
        let over = |height: f32| Vec3::new(64.0, height, 64.0);
        let until = [300.0_f32, 20_000.0];
        // Settled (a picture): by the distance alone. At the take-over distance itself a cell
        // is still at the level of its own items (the renderer's rule: up to and including).
        assert_eq!(level_from(over(303.0), bounds, &until, 1.0, None), 0);
        assert_eq!(level_from(over(303.5), bounds, &until, 1.0, None), 1);
        assert_eq!(level_from(over(302.5), bounds, &until, 1.0, None), 0);
        // Shown the frame before: kept up to a metre inside the take-over.
        assert_eq!(level_from(over(302.5), bounds, &until, 1.0, Some(1)), 1);
        assert_eq!(level_from(over(301.5), bounds, &until, 1.0, Some(1)), 0);
        // Hidden the frame before: kept up to a metre beyond it.
        assert_eq!(level_from(over(302.5), bounds, &until, 1.0, Some(0)), 0);
        assert_eq!(level_from(over(304.5), bounds, &until, 1.0, Some(0)), 1);
        // Beyond the last distance a cell is culled (`until.len()`), and stays so from a metre
        // inside it; shown the frame before, it stays shown up to a metre beyond it.
        let far = 20_000.0_f32;
        assert_eq!(level_from(over(far + 4.0), bounds, &until, 1.0, None), 2);
        assert_eq!(level_from(over(far + 2.5), bounds, &until, 1.0, Some(2)), 2);
        assert_eq!(level_from(over(far + 1.5), bounds, &until, 1.0, Some(1)), 1);
        // A live frame at low quality: 40 percent of the distances, so the take-over is at
        // 120 m and the hysteresis at 0.4 m.
        assert_eq!(level_from(over(122.5), bounds, &until, 0.4, None), 0);
        assert_eq!(level_from(over(123.5), bounds, &until, 0.4, None), 1);
        assert_eq!(level_from(over(121.5), bounds, &until, 0.4, Some(1)), 0);
        assert_eq!(level_from(over(123.0), bounds, &until, 0.4, Some(1)), 1);
        // A level from beyond the list is no level: the distance alone decides (here, at the
        // take-over distance itself, the cell's own items).
        assert_eq!(level_from(over(303.0), bounds, &until, 1.0, Some(7)), 0);
        // A list without ends: nothing draws.
        assert_eq!(level_from(over(303.0), bounds, &[], 1.0, None), 0);
    }

    /// A view-projection looking down -z from the origin, 90 degrees, 0.1 to 2 km.
    fn looking_down_z_far() -> Mat4 {
        let view = Mat4::look_at_rh(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y);
        Mat4::perspective_rh(std::f32::consts::FRAC_PI_2, 1.0, 0.1, 2000.0) * view
    }

    #[test]
    fn the_field_of_a_view_scales_the_distances_as_it_magnifies() {
        // The reference view is the rule's: nothing changes there.
        assert!(
            (field_scale(60.0) - 1.0).abs() < 1e-6,
            "{}",
            field_scale(60.0)
        );
        // A 4x lens over the aimed eye at 61.6 degrees: a quarter of the tangent, so four
        // times the distances, exactly as the lens's magnification is defined.
        let aimed = 61.6_f64;
        let lens = 2.0 * rad_to_deg((deg_to_rad(aimed / 2.0).tan() / 4.0).atan());
        let ratio = field_scale(lens) / field_scale(aimed);
        assert!((ratio - 4.0).abs() < 1e-4, "{ratio}");
        // A wider field than the reference keeps less far, a narrower one further.
        assert!(
            (field_scale(70.0) - 0.8245).abs() < 1e-3,
            "{}",
            field_scale(70.0)
        );
        assert!(
            (field_scale(40.0) - 1.5863).abs() < 1e-3,
            "{}",
            field_scale(40.0)
        );
        // The narrowest and the widest fields a camera takes (5 and 150 degrees) are inside
        // what the renderer takes.
        assert!(
            (field_scale(5.0) - 13.2235).abs() < 1e-3,
            "{}",
            field_scale(5.0)
        );
        assert!(
            (field_scale(150.0) - 0.1547).abs() < 1e-4,
            "{}",
            field_scale(150.0)
        );
        // Not a field of view: the reference view's distances.
        for field in [
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            0.0,
            180.0,
            -60.0,
        ] {
            assert_eq!(field_scale(field), 1.0, "{field}");
        }
    }

    #[test]
    fn a_lens_draws_as_far_as_the_aimed_eye_does_four_times_nearer() {
        let view_proj = looking_down_z_far();
        let eye = Vec3::ZERO;
        let at = |d: f32| [Mat4::from_translation(Vec3::new(0.0, 0.0, -d))];
        let bounds = (Vec3::splat(-0.5), Vec3::splat(0.5));
        let until = [100.0_f64];
        let aimed = 61.6_f64;
        let lens = 2.0 * rad_to_deg((deg_to_rad(aimed / 2.0).tan() / 4.0).atan());
        let (eye_field, lens_field) = (field_scale(aimed), field_scale(lens));
        // 75 m to the aimed eye and 300 m through the lens are the same distance of the
        // reference view: both drawn.
        let near = count(&at(75.0), &[12], bounds, &until, view_proj, eye, eye_field);
        let far = count(
            &at(300.0),
            &[12],
            bounds,
            &until,
            view_proj,
            eye,
            lens_field,
        );
        assert_eq!((near.drawn, far.drawn), (1, 1));
        // The cap stays: 450 m through the lens is beyond the draw distance, and 300 m to
        // the eye without the lens was always beyond it.
        let beyond = count(
            &at(450.0),
            &[12],
            bounds,
            &until,
            view_proj,
            eye,
            lens_field,
        );
        assert_eq!((beyond.drawn, beyond.culled), (0, 1));
        let naked = count(&at(300.0), &[12], bounds, &until, view_proj, eye, eye_field);
        assert_eq!((naked.drawn, naked.culled), (0, 1));
    }

    #[test]
    fn a_scaled_instance_has_the_box_of_its_size() {
        let m = Mat4::from_scale_rotation_translation(
            Vec3::splat(10.0),
            glam::Quat::IDENTITY,
            Vec3::new(0.0, 0.0, -50.0),
        );
        let b = transform_bounds(m, (Vec3::splat(-0.5), Vec3::splat(0.5)));
        assert_eq!(b.0, Vec3::new(-5.0, -5.0, -55.0));
        assert_eq!(b.1, Vec3::new(5.0, 5.0, -45.0));
    }
}
