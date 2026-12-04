//! The dot of an optic's reticle as an eye sees it: where it is drawn, how wide and in what
//! colour. A red dot is a collimated image ([`gamecraft_project::reticle`]): it appears at
//! infinity along the sight's line, so it stays on the same far point wherever the eye stands
//! behind the lens, and it is seen only while the eye is within the lens. Nothing of this is in
//! the simulation: a reticle is drawn data, and the renderer finds it from where the optic's
//! model is drawn ([`Dot`], [`dot`]).

use crate::Camera;
use gamecraft_math::{DMat4, DVec3, deg_to_rad};
use gamecraft_project::Reticle;

/// How far beyond the near plane a dot is drawn when the lens is nearer to the eye than that:
/// the overlay leaves out what is in front of the near plane. A dot so placed is the same
/// pixel as the lens's point (it is on the same sight's line), and only what stands within
/// that margin of the near plane could hide it without hiding the dot.
const NEAR_MARGIN: f64 = 1.05;

/// A small collimated dot needs a visible core even when its true angle is subpixel.
/// 1.5 pixels gives a compact disc without turning the sight into a screen crosshair.
pub const MIN_DOT_CORE_PX: f64 = 1.5;
/// Width of the translucent halo around the core, in pixels.
pub const DOT_GLOW_PX: f64 = 2.0;
/// Extra raster radius for the overlay's antialiased edge, keeping the core fully covered.
pub const DOT_CORE_EDGE_PX: f64 = 0.625;
/// Core and outer glow radii for a physically sized dot, in pixels.
pub fn drawn_radius_px(true_radius_px: f64) -> (f64, f64) {
    let core = if true_radius_px.is_finite() {
        true_radius_px.max(MIN_DOT_CORE_PX)
    } else {
        MIN_DOT_CORE_PX
    };
    (core, core + DOT_GLOW_PX)
}

/// The dot of one reticle as it is seen from one eye.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dot {
    /// The point drawn, world metres: where the sight's line from the eye crosses the plane
    /// of the lens, so that whatever stands between the eye and the lens hides the dot and
    /// whatever is behind the lens does not. It is the same pixel as the far point the dot is
    /// on. Just beyond the near plane when the lens is nearer than the overlay draws.
    pub point: [f64; 3],
    /// The dot's radius, pixels: its angular radius ([`Reticle::radius_moa`]) over the field
    /// of view, the same at every distance.
    pub radius_px: f64,
    /// The dot's colour, sRGB, with its brightness as alpha.
    pub rgba: [u8; 4],
    /// The sight's line in the world: a unit vector from the eye towards the far point the
    /// dot is on.
    pub sight: [f64; 3],
}

/// The radius in pixels of a dot `radius_moa` minutes of arc wide, on a frame `height_px`
/// pixels tall seen through a vertical field of `fov_y_deg`: half the frame's height is half
/// the field of view. A frame with no height, or a field that is no field, gives no pixels.
pub fn radius_px(radius_moa: f64, fov_y_deg: f64, height_px: u32) -> f64 {
    let half = deg_to_rad(fov_y_deg / 2.0).tan();
    let radius = deg_to_rad(radius_moa / 60.0).tan();
    let px = radius / half * f64::from(height_px) / 2.0;
    if half.is_finite() && half > 0.0 && px.is_finite() && px >= 0.0 {
        px
    } else {
        0.0
    }
}

/// The dot of `reticle` on the model drawn with `frame` (its model-to-world matrix), as seen
/// from `eye` by `camera` (a picture of width / height `aspect`, `height_px` pixels tall, its
/// near plane `near_m` from the eye): `None` when the eye is not within the lens (in front of
/// it, beside it, or farther off its axis than the aperture), when the dot is not in front of
/// the camera, or when a number of the frame is not finite. A lens whose reticle is an image
/// ([`Reticle::lens`], `reticle_image`) draws no dot: the image is the reticle
/// ([`crate::scope`]).
///
/// The eye is within the lens when the line from it along the sight's line crosses the plane
/// of the lens inside the aperture: so the dot stays on the same far point wherever the eye
/// moves behind the lens (there is no parallax) and leaves when the eye is out of the lens.
pub fn dot(
    reticle: &Reticle,
    frame: DMat4,
    eye: DVec3,
    camera: &Camera,
    aspect: f64,
    height_px: u32,
    near_m: f64,
) -> Option<Dot> {
    if reticle.lens.reticle_image.is_some() {
        return None;
    }
    // The lens in the world: its centre, the sight's line and the two axes of its plane.
    let lens = DMat4::from_cols_array(&reticle.frame);
    let world = frame * lens;
    if !world.to_cols_array().iter().all(|v| v.is_finite()) {
        return None;
    }
    let centre = world.w_axis.truncate();
    let sight = (-world.z_axis.truncate()).try_normalize()?;
    let across = |v: DVec3| -> Option<DVec3> { Some(frame.transform_vector3(v.try_normalize()?)) };
    let (Some(x), Some(y)) = (
        across(lens.x_axis.truncate()),
        across(lens.y_axis.truncate()),
    ) else {
        return None;
    };
    let (ex, ey) = (x.try_normalize()?, y.try_normalize()?);
    let (rx, ry) = (
        reticle.aperture_m * x.length(),
        reticle.aperture_m * y.length(),
    );
    let usable = |v: f64| v.is_finite() && v > 0.0;
    if !(usable(rx) && usable(ry)) {
        return None;
    }
    let to_eye = eye - centre;
    // Behind the lens: the sight's line goes from the eye on towards the lens, not away.
    let behind = to_eye.dot(sight);
    if behind.is_nan() || behind >= 0.0 {
        return None;
    }
    let reach = -behind;
    let crossing = eye + sight * reach;
    let off = crossing - centre;
    let (a, b) = (off.dot(ex) / rx, off.dot(ey) / ry);
    let out = a * a + b * b;
    if out.is_nan() || out > 1.0 {
        return None;
    }
    // On the lens's plane, unless the overlay would leave it out for being nearer than the
    // near plane: then the same sight's line just beyond it.
    let nearest = if near_m.is_finite() && near_m > 0.0 {
        near_m * NEAR_MARGIN
    } else {
        0.0
    };
    let point = if reach < nearest {
        eye + sight * nearest
    } else {
        crossing
    };
    let ndc = camera.project(point.to_array(), aspect)?;
    // Outside the frame, with room for the widest dot at its edge, draws nothing.
    let radius_px = radius_px(reticle.radius_moa, camera.fov_y_deg, height_px);
    let (_, outer) = drawn_radius_px(radius_px);
    let room_y = 2.0 * outer / f64::from(height_px.max(1)) + 0.02;
    if !(aspect.is_finite() && aspect > 0.0)
        || ndc[0].abs() > 1.0 + room_y / aspect
        || ndc[1].abs() > 1.0 + room_y
    {
        return None;
    }
    let alpha = (reticle.brightness.clamp(0.0, 1.0) * 255.0).round() as u8;
    Some(Dot {
        point: point.to_array(),
        radius_px,
        rgba: [
            reticle.color_srgb.first().copied().unwrap_or(255),
            reticle.color_srgb.get(1).copied().unwrap_or(40),
            reticle.color_srgb.get(2).copied().unwrap_or(30),
            alpha,
        ],
        sight: sight.to_array(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_math::DQuat;

    /// The vertical field of view of the window's first person.
    const FOV: f64 = 70.0;
    const SIZE: (u32, u32) = (1920, 1080);
    const NEAR: f64 = 0.1;
    const ASPECT: f64 = 16.0 / 9.0;
    const SHAPE: gamecraft_project::reticle::Shape = gamecraft_project::reticle::Shape::Dot;

    /// The reticle of a lens whose node stands at `centre` of its asset, unturned (its -Z is
    /// the asset's forward), with a clear radius of 13 mm and a dot of 2 minutes of arc.
    fn lens(centre: [f64; 3]) -> Reticle {
        Reticle {
            node: 1,
            name: "reticle".to_string(),
            shape: SHAPE,
            radius_moa: 2.0,
            color_srgb: [255, 40, 30],
            brightness: 0.8,
            aperture_m: 0.013,
            frame: DMat4::from_translation(DVec3::from_array(centre)).to_cols_array(),
            focus: gamecraft_world::Focus::default(),
            lens: gamecraft_world::held::Lens::PLAIN,
        }
    }

    fn looking_from(position: DVec3, target: DVec3) -> Camera {
        Camera {
            position: position.to_array(),
            target: target.to_array(),
            fov_y_deg: FOV,
        }
    }

    /// Where `point` falls in a frame of [`SIZE`], in pixels from its top left corner.
    fn pixel(camera: &Camera, point: [f64; 3]) -> (f64, f64) {
        let [x, y] = camera.project(point, ASPECT).unwrap();
        (
            (x * 0.5 + 0.5) * f64::from(SIZE.0),
            (0.5 - y * 0.5) * f64::from(SIZE.1),
        )
    }

    /// The lens at (0, 1.4, -0.12), the sight's line along -Z.
    const LENS: [f64; 3] = [0.0, 1.4, -0.12];

    /// An eye 12 cm behind the lens, on its axis: 2 cm past the near plane's margin.
    fn on_axis() -> DVec3 {
        DVec3::new(0.0, 1.4, 0.0)
    }

    /// The far point the dot is on: 10 km along the sight's line from `position`.
    fn far_point(position: DVec3) -> [f64; 3] {
        (position + DVec3::NEG_Z * 10_000.0).to_array()
    }

    /// What an eye at `position` sees of the lens, through a camera at the same place looking
    /// at `target`.
    fn seen(position: DVec3, target: DVec3) -> Option<(Dot, Camera)> {
        let camera = looking_from(position, target);
        dot(
            &lens(LENS),
            DMat4::IDENTITY,
            position,
            &camera,
            ASPECT,
            SIZE.1,
            NEAR,
        )
        .map(|found| (found, camera))
    }

    #[test]
    fn the_dot_is_where_a_far_point_of_the_sight_s_line_falls() {
        let (found, camera) = seen(on_axis(), on_axis() + DVec3::NEG_Z * 10.0).unwrap();
        let at = pixel(&camera, found.point);
        let far = pixel(&camera, far_point(on_axis()));
        assert!(
            (at.0 - far.0).abs() < 1e-6 && (at.1 - far.1).abs() < 1e-6,
            "{at:?} {far:?}"
        );
        // The centre of the frame, as the eye is on the axis of a sight that looks where the
        // camera does.
        assert!(
            (at.0 - 960.0).abs() < 1e-6 && (at.1 - 540.0).abs() < 1e-6,
            "{at:?}"
        );
        // It is drawn on the lens's plane, where the sight's line crosses it from the eye.
        assert!((found.point[2] - LENS[2]).abs() < 1e-9, "{:?}", found.point);
        assert!(found.point[0].abs() < 1e-9 && (found.point[1] - 1.4).abs() < 1e-9);
        assert_eq!(found.sight, [0.0, 0.0, -1.0]);
        // The declared colour, brightness as alpha, and 2 minutes of arc: a little under
        // half a pixel at 1080 lines over 70 degrees.
        assert_eq!(found.rgba, [255, 40, 30, 204]);
        assert!(
            (found.radius_px - 0.4486).abs() < 1e-3,
            "{}",
            found.radius_px
        );
    }

    #[test]
    fn the_eye_moves_behind_the_lens_and_the_dot_stays_on_its_far_point() {
        // 5 mm to either side and up, a few centimetres back: the same far point to well
        // under a pixel, as far as the eye stays within the 13 mm lens.
        for (offset, within) in [
            (DVec3::new(0.005, 0.0, 0.0), true),
            (DVec3::new(-0.005, 0.005, 0.0), true),
            (DVec3::new(0.0, 0.012, -0.05), true),
            (DVec3::new(0.012, 0.0, 0.2), true),
            (DVec3::new(0.0, 0.0, 3.0), true),
            // Out of the lens: 10 cm to the side, or a hair beyond its edge.
            (DVec3::new(0.1, 0.0, 0.0), false),
            (DVec3::new(0.0, 0.0131, 0.0), false),
            (DVec3::new(-0.0093, 0.0093, 0.0), false),
            // In front of the lens, or in its plane.
            (DVec3::new(0.0, 0.0, -0.5), false),
            (DVec3::new(0.0, 0.0, LENS[2]), false),
        ] {
            let position = on_axis() + offset;
            // The camera looks where it did: the far point of the sight's line stays put.
            let (found, camera) = seen(position, position + DVec3::NEG_Z * 10.0)
                .map(|(found, camera)| (Some(found), camera))
                .unwrap_or_else(|| (None, looking_from(position, position + DVec3::NEG_Z * 10.0)));
            assert_eq!(found.is_some(), within, "{offset:?}");
            let Some(found) = found else {
                continue;
            };
            let at = pixel(&camera, found.point);
            let far = pixel(&camera, far_point(on_axis()));
            let drift = ((at.0 - far.0).powi(2) + (at.1 - far.1).powi(2)).sqrt();
            assert!(drift < 0.01, "{offset:?}: {at:?} against {far:?}");
            assert!(
                (at.0 - 960.0).abs() < 1.0 && (at.1 - 540.0).abs() < 1.0,
                "{offset:?}: {at:?}"
            );
        }
        // The edge of the lens is where the dot leaves: the eye exactly on it still sees it.
        let position = on_axis() + DVec3::new(0.013, 0.0, 0.0);
        assert!(seen(position, position + DVec3::NEG_Z * 10.0).is_some());
    }

    #[test]
    fn a_dot_outside_the_frame_is_not_drawn() {
        // The camera looks 60 degrees away from the sight's line: past the 51 degrees of the
        // frame's half width.
        let target = on_axis() + DVec3::new(10.0 * (60.0f64).to_radians().tan(), 0.0, -10.0);
        assert!(seen(on_axis(), target).is_none());
        // Behind the camera.
        assert!(seen(on_axis(), on_axis() + DVec3::Z * 10.0).is_none());
        // Near the edge of the frame the dot is drawn: room for its radius beyond it.
        let target = on_axis() + DVec3::new(10.0 * (49.5f64).to_radians().tan(), 0.0, -10.0);
        assert!(seen(on_axis(), target).is_some());
        // A small frame can still show the halo of a dot whose centre is beyond its edge.
        let theta = (1.3 * (35.0_f64.to_radians()).tan()).atan();
        let view = looking_from(
            on_axis(),
            on_axis() + DVec3::new(-theta.sin(), 0.0, -theta.cos()),
        );
        assert!(
            dot(
                &lens(LENS),
                DMat4::IDENTITY,
                on_axis(),
                &view,
                1.0,
                16,
                NEAR
            )
            .is_some()
        );
    }

    #[test]
    fn a_dot_s_radius_is_an_angle() {
        // 2 minutes of arc is a little under half a pixel at 1080 lines over 70 degrees
        // (13.46 pixels to a degree in the middle of the frame); a degree is 13 and a half.
        assert!((radius_px(2.0, 70.0, 1080) - 0.4486).abs() < 1e-3);
        assert!((radius_px(60.0, 70.0, 1080) - 13.456).abs() < 1e-2);
        // Twice the lines, twice the pixels; a narrower field, a wider dot.
        assert!((radius_px(2.0, 70.0, 2160) - 2.0 * radius_px(2.0, 70.0, 1080)).abs() < 1e-9);
        assert!(radius_px(2.0, 40.0, 1080) > 2.0 * radius_px(2.0, 90.0, 1080));
        // No frame, no field, a dot that is not a number or negative: no pixels.
        assert_eq!(radius_px(2.0, 70.0, 0), 0.0);
        assert_eq!(radius_px(2.0, 0.0, 1080), 0.0);
        assert_eq!(radius_px(f64::NAN, 70.0, 1080), 0.0);
        assert_eq!(radius_px(-1.0, 70.0, 1080), 0.0);
    }

    #[test]
    fn a_subpixel_dot_has_a_visible_core_and_larger_dots_keep_their_size() {
        let small = radius_px(2.0, 70.0, 1080);
        assert_eq!(
            drawn_radius_px(small),
            (MIN_DOT_CORE_PX, MIN_DOT_CORE_PX + DOT_GLOW_PX)
        );
        let large = radius_px(30.0, 70.0, 1080);
        assert_eq!(drawn_radius_px(large), (large, large + DOT_GLOW_PX));
    }

    #[test]
    fn the_lens_follows_the_frame_its_model_is_drawn_in() {
        // The optic at (50 km, 0, -70 km), turned round (its forward towards +Z) and twice
        // its size: the lens is twice as wide, on the other side of its node's origin.
        let frame = DMat4::from_scale_rotation_translation(
            DVec3::splat(2.0),
            DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2 * 2.0),
            DVec3::new(50_000.0, 0.0, -70_000.0),
        );
        let centre = frame.transform_point3(DVec3::from_array(LENS));
        let behind = centre - DVec3::Z * 0.1;
        let view = looking_from(behind, behind + DVec3::Z * 10.0);
        let found = dot(&lens(LENS), frame, behind, &view, ASPECT, SIZE.1, NEAR).unwrap();
        for (v, want) in found.sight.into_iter().zip([0.0, 0.0, 1.0]) {
            assert!((v - want).abs() < 1e-12, "{:?}", found.sight);
        }
        // 2 cm off the axis is within a lens of 26 mm, and not within one of 13 mm.
        let aside = behind + DVec3::X * 0.02;
        let view = looking_from(aside, aside + DVec3::Z * 10.0);
        assert!(dot(&lens(LENS), frame, aside, &view, ASPECT, SIZE.1, NEAR).is_some());
        assert!(
            dot(
                &lens(LENS),
                DMat4::IDENTITY,
                aside,
                &view,
                ASPECT,
                SIZE.1,
                NEAR
            )
            .is_none()
        );
        // The eye on the old side, behind the node's origin as it was before the turn, is in
        // front of the lens now.
        let front = centre + DVec3::Z * 0.1;
        let view = looking_from(front, front + DVec3::NEG_Z * 10.0);
        assert!(dot(&lens(LENS), frame, front, &view, ASPECT, SIZE.1, NEAR).is_none());
    }

    #[test]
    fn a_lens_nearer_than_the_near_plane_puts_its_dot_just_beyond_it_on_the_same_pixel() {
        // The eye 6 cm behind the lens, with a near plane of 10 cm: within its margin.
        let close = DVec3::new(0.0, 1.4, LENS[2] + 0.06);
        let (found, camera) = seen(close, close + DVec3::NEG_Z * 10.0).unwrap();
        assert!(
            (found.point[2] - (close.z - NEAR * 1.05)).abs() < 1e-9,
            "{:?}",
            found.point
        );
        let at = pixel(&camera, found.point);
        assert!(
            (at.0 - 960.0).abs() < 1e-6 && (at.1 - 540.0).abs() < 1e-6,
            "{at:?}"
        );
    }

    #[test]
    fn what_is_broken_draws_nothing() {
        let view = looking_from(on_axis(), on_axis() + DVec3::NEG_Z * 10.0);
        let place = on_axis();
        let whole = |r: &Reticle, frame: DMat4, at: DVec3, view: &Camera| {
            dot(r, frame, at, view, ASPECT, SIZE.1, NEAR)
        };
        // A sound one is drawn, to prove the rest is what refuses.
        assert!(whole(&lens(LENS), DMat4::IDENTITY, place, &view).is_some());
        // A lens of no aperture.
        let no_aperture = Reticle {
            aperture_m: 0.0,
            ..lens(LENS)
        };
        assert!(whole(&no_aperture, DMat4::IDENTITY, place, &view).is_none());
        // A frame that is flat, or not made of finite numbers.
        let flat = DMat4::from_scale(DVec3::new(1.0, 1.0, 0.0));
        assert!(whole(&lens(LENS), flat, place, &view).is_none());
        let nan = DMat4::from_scale(DVec3::splat(f64::NAN));
        assert!(whole(&lens(LENS), nan, place, &view).is_none());
        // A camera that looks nowhere; an eye that is nowhere.
        let invalid = Camera {
            position: place.to_array(),
            target: place.to_array(),
            fov_y_deg: FOV,
        };
        assert!(whole(&lens(LENS), DMat4::IDENTITY, place, &invalid).is_none());
        assert!(whole(&lens(LENS), DMat4::IDENTITY, DVec3::splat(f64::NAN), &view).is_none());
    }
}
