//! A telescopic sight as the eye sees it through its eyepiece
//! (`docs/design/held-weapon.md`, *Magnification*; built 2026-12-04 for a game's request). A
//! lens whose reticle declares a `reticle_image` or an `eyepiece_diameter_m`
//! ([`gamecraft_world::held::Lens::is_telescopic`]), or that magnifies
//! ([`crate::held::lens_magnifies`]), is looked through, not looked at: while the eye is on
//! its sight line ([`crate::held::eye_at_the_eyepiece`]) the optic's own model is left out
//! of the first person, and this draws what the eye would see:
//!
//! - the image of its reticle, fixed in the sight: its centre on the sight line, its height
//!   the true field of the lens ([`crate::held::lens_field_of_view_deg`]) seen against the
//!   field of the picture (a 4x lens and a picture of 12 degrees show a reticle image made for
//!   3 degrees at its whole height);
//! - the round dark edge of the eyepiece, and black outside it: a disc as wide as the eyepiece
//!   looks from the eye relief, `atan(diameter / 2 / relief)`.
//!
//! Both are quads of the sprites ([`crate::sprites`]), composited like a held view's: a still
//! and a window show the same thing. A number that is not finite draws nothing.
//!
//! Through a lens that magnifies ([`ScopeFrame::magnified`], 2026-12-08) the picture is the
//! lens's alone: the held model of the one looking through it is left out of it, with its
//! attachments, the hands, the body and what it wears, each drawn as nothing
//! ([`left_out`], [`crate::pose::Skeleton::palette_left_out`]): a real eye focused at range
//! behind a magnified optic sees none of them, where the first person drew the rifle's own
//! front sight sharp and magnified in front of the objective. An unmagnified sight (a red dot,
//! a telescope at 1x) keeps drawing them: its picture is the eye's own view.

use crate::camera::Camera;
use crate::held_view::Quad;
use crate::pose::LEFT_OUT_SCALE;
use crate::sprites::WHITE;
use gamecraft_math::{DVec3, deg_to_rad, rad_to_deg};
use gamecraft_world::held::{EYE_RELIEF_MIN_M, Lens};
use glam::{Mat4, Vec3};

/// How many straight edges the dark edge of the eyepiece is drawn with: a polygon of 48
/// sides differs from the circle by 0.2 % of its radius.
pub const EYEPIECE_EDGES: usize = 48;

/// The matrix that draws a model as nothing in a view from the eye at `eye`, world space: the
/// model shrunk into a point at the eye ([`LEFT_OUT_SCALE`]), where the near plane of every
/// view through the eyes (1 cm at the least, [`crate::camera::NEAR_EYE_M`]) clips it, in the
/// shadow passes too small for a texel. What a magnified sight leaves out of its picture is
/// drawn with it ([`ScopeFrame::magnified`]); a pose of the model's parts on top of it (a
/// clip, a kick, a node that is out) multiplies it on the right and stays a point there.
pub fn left_out(eye: Vec3) -> Mat4 {
    Mat4::from_translation(eye) * Mat4::from_scale(Vec3::splat(LEFT_OUT_SCALE))
}

/// The eyepiece the eye is at, as the last placing of the held weapon left it: set by
/// [`crate::WorldRenderer`] while the eye looks through a telescopic or a magnified lens,
/// cleared when it does not.
#[derive(Clone, Debug, PartialEq)]
pub struct ScopeFrame {
    /// The lens looked through: its reticle image and its eyepiece.
    pub lens: Lens,
    /// How far behind the lens the eye is, metres (the optic's own relief, else its
    /// weapon's).
    pub eye_relief_m: f64,
    /// The camera of the picture: where the eye is and how it looks. Its field is the
    /// magnified one in a frame, the plain one in a still whose field was narrowed by the
    /// caller.
    pub camera: Camera,
    /// The sight line, a unit vector in the world, from the eye through the centre of the
    /// lens.
    pub sight: DVec3,
    /// Whether the lens magnifies the view aimed through it
    /// ([`crate::held::lens_magnifies`]: its magnification over the aimed view is above 1).
    /// Then the picture is the lens's alone: the held model of the one looking through it
    /// is left out of it, with its attachments, the hands, the body and what it wears
    /// (`docs/design/held-weapon.md`, *Magnification*). An unmagnified sight (a red dot, a
    /// telescope at 1x) draws them: its picture is the eye's own view.
    pub magnified: bool,
}

impl ScopeFrame {
    /// What the eye sees, for a picture of `width` x `height`: the reticle image when the lens
    /// has one, then the dark edge of the eyepiece. `size_of` gives the pixels of an image of
    /// the packs (its path inside `assets/`); an image that is not there is a problem, said in
    /// a sentence, and its quad is left out. Nothing when a number is not finite.
    pub fn quads(
        &self,
        width: u32,
        height: u32,
        size_of: &mut dyn FnMut(&str) -> Option<(u32, u32)>,
    ) -> (Vec<Quad>, Vec<String>) {
        let mut quads = Vec::new();
        let mut problems = Vec::new();
        let Some(centre) = self.centre_px(width, height) else {
            return (quads, problems);
        };
        let Some(tan_half) = self.tan_half_field() else {
            return (quads, problems);
        };
        // The true field of the lens, seen against the field of the picture: how many pixels
        // its whole height takes at the centre of the picture.
        let field = crate::held::lens_field_of_view_deg(
            Some(&self.lens),
            crate::camera::FIRST_PERSON_FOV_DEG,
        );
        let image_px = |angle_deg: f64| -> Option<f64> {
            let px = f64::from(height) * 0.5 * deg_to_rad(angle_deg.clamp(0.0, 179.0) / 2.0).tan()
                / tan_half;
            (px.is_finite() && px >= 0.0).then_some(px)
        };
        if let Some(image) = &self.lens.reticle_image {
            match size_of(image).map(|(w, h)| (f64::from(w), f64::from(h))) {
                Some((w, h)) if w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0 => {
                    let half_h = image_px(field);
                    let half_w = half_h
                        .map(|half| half * w / h)
                        .filter(|half| half.is_finite());
                    if let (Some(half_w), Some(half_h)) = (half_w, half_h) {
                        let corners = [
                            (centre.0 - half_w, centre.1 - half_h),
                            (centre.0 + half_w, centre.1 + half_h),
                        ];
                        if corners.iter().flat_map(|c| [c.0, c.1]).all(|v| v.is_finite()) {
                            quads.push(image_quad(image, corners));
                        }
                    }
                }
                _ => problems.push(format!(
                    "the image of the reticle of the sight aimed through, `{image}`, is not among the \
                     files of the packs; no reticle image is drawn"
                )),
            }
        }
        if let Some(diameter) = self.lens.eyepiece_diameter_m {
            // The eyepiece's disc from the eye relief: half its angle, and the radius it has
            // in the picture.
            let relief = self.eye_relief_m;
            if diameter.is_finite() && relief.is_finite() && relief >= EYE_RELIEF_MIN_M {
                let half_angle = rad_to_deg((diameter * 0.5 / relief).atan());
                if let Some(radius) = image_px(half_angle * 2.0) {
                    quads.extend(edge_quads(centre, radius, width, height));
                }
            }
        }
        (quads, problems)
    }

    /// The centre of the lens in the picture, in pixels (x right from the left edge, y down
    /// from the top): the sight line a long way ahead, as the camera projects it. `None`
    /// behind the camera, off the picture, or not finite.
    fn centre_px(&self, width: u32, height: u32) -> Option<(f64, f64)> {
        if !self.sight.is_finite() || self.sight.length_squared() <= 0.0 {
            return None;
        }
        let aspect = f64::from(width) / f64::from(height);
        if !aspect.is_finite() || aspect <= 0.0 {
            return None;
        }
        let ahead = DVec3::from_array(self.camera.position) + self.sight.normalize() * 100.0;
        let [x, y] = self.camera.project(ahead.to_array(), aspect)?;
        let (x, y) = (
            (x + 1.0) * 0.5 * f64::from(width),
            (1.0 - y) * 0.5 * f64::from(height),
        );
        (x.is_finite() && y.is_finite()).then_some((x, y))
    }

    /// The tangent of half the camera's vertical field of view.
    fn tan_half_field(&self) -> Option<f64> {
        let tan = deg_to_rad(self.camera.fov_y_deg / 2.0).tan();
        (tan.is_finite() && tan > 0.0).then_some(tan)
    }
}

/// A quad from the top left corner `tl` to the bottom right corner `br` (pixels), sampling
/// a whole image, as it is.
fn image_quad(image: &str, [(x0, y0), (x1, y1)]: [(f64, f64); 2]) -> Quad {
    Quad::new(
        image,
        [[x0, y0], [x1, y0], [x1, y1], [x0, y1]],
        [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        1.0,
    )
}

/// The dark edge of the eyepiece: the picture outside a disc of `radius` pixels around
/// `centre`, as straight black quads over the white pixel. Each covers the strip between
/// two neighbouring points of a polygon of [`EYEPIECE_EDGES`] sides, from the circle out to
/// twice the picture's farthest corner, so together they cover everything outside the disc
/// and a hair inside it (the polygon's chords): the disc shows clear to its edge.
pub(crate) fn edge_quads(
    centre: (f64, f64),
    radius: f64,
    width: u32,
    height: u32,
) -> impl Iterator<Item = Quad> {
    let (cx, cy) = centre;
    // The corners of the picture must be covered.
    let reach = [
        (0.0, 0.0),
        (f64::from(width), 0.0),
        (0.0, f64::from(height)),
        (f64::from(width), f64::from(height)),
    ]
    .iter()
    .map(|(x, y)| ((x - cx).powi(2) + (y - cy).powi(2)).sqrt())
    .fold(0.0f64, f64::max);
    let far = (reach * 2.0).max(radius * 4.0);
    (0..EYEPIECE_EDGES).map(move |k| {
        let a0 = core::f64::consts::TAU * (k as f64) / (EYEPIECE_EDGES as f64);
        let a1 = core::f64::consts::TAU * ((k + 1) as f64) / (EYEPIECE_EDGES as f64);
        // The strip's corners: the two points on the circle and the two where the rays
        // through them are far enough to cover the picture.
        let on =
            |angle: f64, distance: f64| [cx + distance * angle.cos(), cy + distance * angle.sin()];
        Quad::new(
            WHITE,
            [on(a0, radius), on(a1, radius), on(a1, far), on(a0, far)],
            [[0.5, 0.5]; 4],
            1.0,
        )
        .tinted([0.0, 0.0, 0.0, 1.0])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(lens: Lens, relief: f64) -> ScopeFrame {
        ScopeFrame {
            lens,
            eye_relief_m: relief,
            camera: Camera::first_person_from(DVec3::ZERO, 0.0, 0.0),
            sight: DVec3::NEG_Z,
            magnified: false,
        }
    }

    /// What is left out of a magnified sight's picture is drawn into a point at the eye:
    /// whatever its own frame (the weapon held at the hip: turned and moved), a point metres
    /// from the model's origin lands within a tenth of a millimetre of the eye, nearer than
    /// the near plane of a view through the eyes ([`crate::camera::NEAR_EYE_M`]) by two
    /// orders; the matrix is finite and affine, as the renderer wants; far from the origin
    /// of the world too (a character 20 km away, where a float's own step is 2 mm).
    #[test]
    fn what_a_magnified_sight_leaves_out_is_a_point_at_the_eye() {
        let eye = Vec3::new(0.25, 1.65, -3.5);
        let out = left_out(eye);
        assert!(out.is_finite());
        assert_eq!((out.y_axis.w, out.z_axis.w, out.w_axis.w), (0.0, 0.0, 1.0));
        let weapon = Mat4::from_rotation_translation(
            glam::Quat::from_rotation_y(0.7),
            Vec3::new(0.14, -0.2, -0.4),
        );
        for v in [
            Vec3::new(2.0, -2.0, 1.5),
            Vec3::new(-1.0, 2.0, -2.0),
            Vec3::new(0.0, 0.07, -0.75),
            Vec3::ZERO,
        ] {
            // The model's own frame (held at the hip: turned, moved half a metre), and a
            // part's pose on top of that: a tenth of a millimetre from the eye at most.
            let p = (out * weapon).transform_point3(v);
            assert!(
                f64::from((p - eye).length()) <= f64::from(LEFT_OUT_SCALE) * 10.0,
                "{v:?} lands at {p:?}, not at {eye:?}"
            );
            let part = out * weapon * Mat4::from_translation(Vec3::new(0.0, 0.02, -0.3));
            let p = part.transform_point3(v);
            assert!(
                f64::from((p - eye).length()) <= f64::from(LEFT_OUT_SCALE) * 10.0,
                "{v:?}: {p:?}"
            );
        }
        assert!(f64::from(LEFT_OUT_SCALE) * 20.0 < crate::camera::NEAR_EYE_M);
        // Twenty kilometres from the origin: the point is the eye to within a float's step
        // there (2 mm), and a millimetre more.
        let far = Vec3::new(20_000.0, 1.65, -12_000.0);
        let p = left_out(far).transform_point3(Vec3::new(1.0, -1.0, 1.0));
        assert!(
            f64::from((p - far).length()) < 4e-3,
            "{p:?} against {far:?}"
        );
    }

    fn lens(image: Option<&str>, eyepiece: Option<f64>) -> Lens {
        Lens {
            magnification: 4.0,
            reticle_image: image.map(str::to_string),
            eyepiece_diameter_m: eyepiece,
            ..Lens::PLAIN
        }
    }

    /// Whether `p` lies in the triangle `a b c`.
    fn in_triangle(p: (f64, f64), a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> bool {
        let cross = |o: [f64; 2], u: [f64; 2], v: [f64; 2]| {
            (u[0] - o[0]) * (v[1] - o[1]) - (u[1] - o[1]) * (v[0] - o[0])
        };
        let d1 = cross(a, b, [p.0, p.1]);
        let d2 = cross(b, c, [p.0, p.1]);
        let d3 = cross(c, a, [p.0, p.1]);
        (d1 >= 0.0 && d2 >= 0.0 && d3 >= 0.0) || (d1 <= 0.0 && d2 <= 0.0 && d3 <= 0.0)
    }

    #[test]
    fn the_reticle_image_is_the_true_field_of_the_lens_and_sits_on_the_sight_line() {
        // A 4x lens with a reticle image 200 x 100, in the picture the renderer draws
        // through it, at the lens's own field: the image's height is the lens's true field
        // against the picture's, so it is as tall as the picture, and twice as wide.
        let mut f = frame(lens(Some("ui/reticles/crosshair.png"), None), 0.09);
        f.camera.fov_y_deg = crate::held::fov_lens_deg(
            70.0,
            1.0,
            0.0,
            Default::default(),
            Default::default(),
            Some(&f.lens),
        );
        let mut sizes = |_: &str| Some((200u32, 100u32));
        let (quads, problems) = f.quads(1280, 720, &mut sizes);
        assert!(problems.is_empty(), "{problems:?}");
        assert_eq!(quads.len(), 1, "no eyepiece: the image alone");
        let field =
            crate::held::lens_field_of_view_deg(Some(&f.lens), crate::camera::FIRST_PERSON_FOV_DEG);
        assert!((field - f.camera.fov_y_deg).abs() < 1e-9, "{field}");
        let half_h =
            360.0 * deg_to_rad(field / 2.0).tan() / deg_to_rad(f.camera.fov_y_deg / 2.0).tan();
        assert!(
            (half_h - 360.0).abs() < 1e-9,
            "as tall as the picture: {half_h}"
        );
        let quad = &quads[0];
        // Centre of the picture, as tall as it, twice as wide (200 x 100).
        for (corner, want) in quad.corners.iter().zip([
            (640.0 - half_h * 2.0, 360.0 - half_h),
            (640.0 + half_h * 2.0, 360.0 - half_h),
            (640.0 + half_h * 2.0, 360.0 + half_h),
            (640.0 - half_h * 2.0, 360.0 + half_h),
        ]) {
            assert!(
                (corner[0] - want.0).abs() < 1e-3 && (corner[1] - want.1).abs() < 1e-3,
                "{quad:?}, half height {half_h}"
            );
        }
        assert_eq!(quad.image, "ui/reticles/crosshair.png");
        assert_eq!(quad.uv, [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]);
    }

    #[test]
    fn a_missing_image_is_a_problem_and_no_quad() {
        let f = frame(lens(Some("ui/reticles/none.png"), None), 0.09);
        let (quads, problems) = f.quads(640, 360, &mut |_: &str| None);
        assert!(quads.is_empty());
        assert_eq!(problems.len(), 1);
        assert!(
            problems[0].contains("ui/reticles/none.png"),
            "{}",
            problems[0]
        );
    }

    #[test]
    fn the_eyepiece_is_a_disc_as_wide_as_it_looks_from_the_relief_and_black_outside_it() {
        // An eyepiece 30 mm across from 90 mm: half its angle is atan(15 / 90) = 9.46 degrees.
        let f = frame(lens(None, Some(0.03)), 0.09);
        let (quads, problems) = f.quads(1280, 720, &mut |_: &str| None);
        assert!(problems.is_empty());
        assert_eq!(quads.len(), EYEPIECE_EDGES);
        let half_angle = rad_to_deg((0.015_f64 / 0.09_f64).atan());
        let radius = 360.0 * deg_to_rad(2.0 * half_angle / 2.0).tan()
            / deg_to_rad(f.camera.fov_y_deg / 2.0).tan();
        assert!((half_angle - 9.462).abs() < 1e-3, "{half_angle}");
        // Every quad is opaque black on the white pixel.
        assert!(
            quads
                .iter()
                .all(|q| q.image == WHITE && q.tint == [0.0, 0.0, 0.0, 1.0])
        );
        // The points on the circle are the corners of the fan.
        let first = quads[0].corners;
        assert!(
            (first[0][0] - (640.0 + radius)).abs() < 1e-3 && (first[0][1] - 360.0).abs() < 1e-3,
            "{first:?} against radius {radius}"
        );
        // A point inside the disc is covered by none of them; the four corners of the
        // picture and the middle of each edge, by at least one.
        // A quad is two triangles, along the diagonal from its first to its third corner.
        let covered = |p: (f64, f64)| {
            quads.iter().any(|q| {
                in_triangle(p, q.corners[0], q.corners[1], q.corners[2])
                    || in_triangle(p, q.corners[0], q.corners[2], q.corners[3])
            })
        };
        for k in 0..EYEPIECE_EDGES {
            let a = core::f64::consts::TAU * (k as f64) / (EYEPIECE_EDGES as f64);
            let a = a + core::f64::consts::TAU / (EYEPIECE_EDGES as f64) * 0.5;
            // At 98 % of the radius, between two points of the fan: clear.
            let inside = (
                640.0 + radius * 0.98 * a.cos(),
                360.0 + radius * 0.98 * a.sin(),
            );
            assert!(!covered(inside), "{inside:?} is covered");
            // At 102 %: black.
            let outside = (
                640.0 + radius * 1.02 * a.cos(),
                360.0 + radius * 1.02 * a.sin(),
            );
            assert!(covered(outside), "{outside:?} is not covered");
        }
        for p in [
            (0.0, 0.0),
            (1279.0, 0.0),
            (0.0, 719.0),
            (1279.0, 719.0),
            (640.0, 0.0),
            (640.0, 719.0),
            (0.0, 360.0),
            (1279.0, 360.0),
        ] {
            assert!(covered(p), "{p:?} is not covered");
        }
    }

    #[test]
    fn nothing_is_drawn_for_numbers_that_are_not_finite_or_a_relief_of_nothing() {
        let mut f = frame(lens(Some("ui/reticles/crosshair.png"), Some(0.03)), 0.0);
        let (quads, _) = f.quads(640, 360, &mut |_: &str| Some((10, 10)));
        assert_eq!(quads.len(), 1, "a relief of 0: the image, no eyepiece");
        f.sight = DVec3::NAN;
        let (quads, problems) = f.quads(640, 360, &mut |_: &str| Some((10, 10)));
        assert!(quads.is_empty() && problems.is_empty());
    }
}
