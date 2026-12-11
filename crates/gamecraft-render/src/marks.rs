//! The marks a round leaves where it hit or went through something, as a picture draws them
//! (`docs/design/ballistics.md`, *Impact marks*): a small dark hole on the surface, sized by
//! the round's calibre and turned to the surface's normal, and a short puff of dust or debris
//! in the colour of the material, at the entry and, where a round went through, at the exit.
//! Where a round glanced off instead, the mark is a scuff (*As built: a scuff where a round
//! glanced off*): a flat smear, long along the way the round went on, narrower, smaller and
//! lighter than a hole, with no dust of its own (the burst of a ricochet is an effect's).
//! GPU-free and tested without one; uploading is `renderer.rs`'s job.
//!
//! The host hands the marks over with the age the simulation's tick gives
//! ([`crate::Effects::marks`]); nothing here reads a clock, so the same tick gives the same
//! picture. A hole stays until the host drops the mark (the engine keeps the last 256); the
//! dust lives [`DUST_LIFE_S`]: soft camera-facing puffs that grow, drift and fade out. A mark with a number that is not finite, or a normal with no
//! direction, draws nothing.
//!
//! **On what moves.** A mark stays on what it hit (*As built: marks on characters and rigid
//! bodies*): the engine keeps it in the frame of the body or the entity and hands it over
//! placed where that is now ([`Mark::placed`]), so the window asks for every frame, between
//! two ticks, and `view.render` for its tick. A mark on a body raises no dust.
//!
//! **Colours.** A world's materials (`materials`) say how a round meets them, not what they
//! look like, so the dust takes the colour of the surface from a small named palette by what
//! the material is called ([`surface_of`]): ground and anything with no material is earth.

use gamecraft_math::DQuat;
use glam::{DMat4, DVec3, Mat4};

/// A hole's diameter as a multiple of the round's: the crater is a little wider than the
/// bore (chipped paint, spalled plaster), 19 mm for a 7.62 mm round.
pub const HOLE_PER_CALIBRE: f64 = 2.5;
/// A hole where a round came out is this much wider than its entry: the exit tears more.
pub const EXIT_HOLE_SCALE: f64 = 1.6;
/// How thick the disc of a hole is, metres: a flat mark, not a dent.
pub const HOLE_THICKNESS_M: f64 = 0.002;
/// A hole's colour, linear RGB: nearly black.
pub const HOLE_RGB: [f32; 3] = [0.012, 0.011, 0.01];
/// A scuff's width as a multiple of the round's diameter: the round slid along on its side
/// and never went in, so the smear is as wide as the round, 7.62 mm for a 7.62 mm.
pub const SCUFF_WIDTH_PER_CALIBRE: f64 = 1.0;
/// A scuff's length, along the way the round went on, as a multiple of the round's diameter:
/// 30 mm for a 7.62 mm round, four times its width. Its area is two thirds of a hole's.
pub const SCUFF_LENGTH_PER_CALIBRE: f64 = 4.0;
/// How thick the smear of a scuff is, metres: thinner than a hole's disc.
pub const SCUFF_THICKNESS_M: f64 = 0.001;
/// A scuff's colour, linear RGB: scraped grey, several times lighter than a hole.
pub const SCUFF_RGB: [f32; 3] = [0.085, 0.08, 0.075];
/// How long a puff of dust lives, seconds: a fraction of a second, as a small puff does.
pub const DUST_LIFE_S: f64 = 0.6;
/// A puff's full radius per millimetre of calibre, metres: 12 cm for a 7.62 mm round.
pub const DUST_RADIUS_M_PER_MM: f64 = 0.016;
/// The share of its full radius a puff starts with: it is a small burst at first.
const DUST_START_SHARE: f64 = 0.3;
/// A billboard is this many radii wide: the soft edge of the puff's image fades to nothing
/// at its rim, so the visible cloud is smaller than its square.
const DUST_QUAD_PER_RADIUS: f64 = 2.4;
/// How far a puff drifts off the surface over its life, metres.
pub const DUST_DRIFT_M: f64 = 0.25;
/// How far the puffs of one mark spread sideways over their life, as a share of a puff's
/// radius.
const DUST_SPREAD: f64 = 1.2;
/// How opaque a puff is when it is born, 0 to 1; it fades to 0 at [`DUST_LIFE_S`].
pub const DUST_ALPHA: f32 = 0.6;
/// The steps a puff's fade is drawn in: a blended material has one opacity for all its
/// instances, so there is an item per surface and step, and a puff goes to the step of its
/// opacity. Eight steps of 0.5 are about 6% of opacity each: no step is seen.
pub const FADE_STEPS: usize = 8;
/// The side of the image of a puff, pixels.
pub const PUFF_IMAGE_PX: u32 = 64;
/// The puffs of one mark: an offset in the surface's tangent plane (unit disc) and a share of
/// the full radius each. Fixed, so a mark looks the same every time it is drawn.
const DUST_PUFFS: [[f64; 3]; 6] = [
    [0.0, 0.0, 1.0],
    [0.9, 0.3, 0.7],
    [-0.6, 0.7, 0.8],
    [-0.4, -0.8, 0.6],
    [0.3, -0.6, 0.55],
    [0.1, 0.9, 0.5],
];
/// How many kinds of surface there are.
pub const SURFACES: usize = 6;

/// What a mark's surface is made of, for the colour of its dust.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Surface {
    /// The ground, sand, soil, gravel, and a surface that names no material.
    Earth,
    /// Wood, timber, planks.
    Wood,
    /// Drywall, plaster, gypsum.
    Plaster,
    /// Concrete, masonry, brick, block, stone.
    Concrete,
    /// Steel, iron, metal, plate.
    Metal,
    /// Any other material.
    Other,
}

impl Surface {
    /// Every surface, in the order of [`Surface::index`].
    pub const ALL: [Surface; SURFACES] = [
        Surface::Earth,
        Surface::Wood,
        Surface::Plaster,
        Surface::Concrete,
        Surface::Metal,
        Surface::Other,
    ];

    /// The surface's place in [`Surface::ALL`].
    pub fn index(self) -> usize {
        match self {
            Surface::Earth => 0,
            Surface::Wood => 1,
            Surface::Plaster => 2,
            Surface::Concrete => 3,
            Surface::Metal => 4,
            Surface::Other => 5,
        }
    }

    /// The dust's colour, linear RGB (the palette of the module's docs).
    pub fn dust_rgb(self) -> [f32; 3] {
        match self {
            Surface::Earth => [0.17, 0.12, 0.07],
            Surface::Wood => [0.30, 0.17, 0.07],
            Surface::Plaster => [0.62, 0.60, 0.55],
            Surface::Concrete => [0.34, 0.33, 0.31],
            Surface::Metal => [0.22, 0.21, 0.20],
            Surface::Other => [0.30, 0.28, 0.25],
        }
    }
}

/// The surface a material name stands for, by the words in it (case does not matter);
/// `None`, an empty name and the words of the ground are earth.
pub fn surface_of(material: Option<&str>) -> Surface {
    let Some(name) = material.map(str::trim).filter(|m| !m.is_empty()) else {
        return Surface::Earth;
    };
    let name = name.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
    if has(&[
        "sand", "soil", "dirt", "earth", "ground", "gravel", "mud", "clay",
    ]) {
        Surface::Earth
    } else if has(&["wood", "timber", "plank", "plywood", "log"]) {
        Surface::Wood
    } else if has(&["drywall", "plaster", "gypsum"]) {
        Surface::Plaster
    } else if has(&["concrete", "masonry", "brick", "block", "stone", "cement"]) {
        Surface::Concrete
    } else if has(&["steel", "iron", "metal", "plate", "alumin"]) {
        Surface::Metal
    } else {
        Surface::Other
    }
}

/// One mark as the picture needs it.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    /// Where, world metres.
    pub point: [f64; 3],
    /// The surface's outward normal there, on the side the mark shows on (not necessarily a
    /// unit vector: it is normalised).
    pub normal: [f64; 3],
    /// The material of the surface, as it names it; `None` for the ground.
    pub material: Option<String>,
    /// The round's diameter, millimetres.
    pub calibre_mm: f64,
    /// Whether it is where the round came out.
    pub exit: bool,
    /// For a scuff, where a round glanced off: the way it went on (the scuff is long along
    /// the part of it that lies in the surface; not necessarily a unit vector). `None` for a
    /// hole.
    pub along: Option<[f64; 3]>,
    /// Seconds since the hit, by the simulation's tick.
    pub age_s: f64,
    /// Whether the mark is on a character's body: it raises no dust (a wound is another
    /// topic).
    pub on_body: bool,
    /// Whether the mark stays on something that can move or turn, and is not a point of the
    /// ground: a picture counts these (`WorldRenderer::followed_drawn`).
    pub follows: bool,
}

impl Mark {
    /// A mark the engine placed where what it stays on is now
    /// (`gamecraft_engine::PlacedMark`, `gamecraft_engine::Session::placed_marks`): the one
    /// way a host hands the marks over, so the window and `view.render` draw the same hole on
    /// a walking soldier and a tumbling crate.
    pub fn placed(mark: gamecraft_engine::PlacedMark) -> Mark {
        Mark {
            point: mark.point,
            normal: mark.normal,
            material: mark.material,
            calibre_mm: mark.calibre_mm,
            exit: mark.exit,
            along: mark.along,
            age_s: mark.age_s,
            on_body: mark.on_body,
            follows: mark.follows,
        }
    }

    /// The unit normal; `None` when it is not finite or has no direction.
    fn frame(&self) -> Option<(DVec3, DVec3)> {
        let n = DVec3::from_array(self.normal);
        let p = DVec3::from_array(self.point);
        let length = n.length();
        let ok = p.is_finite()
            && length.is_finite()
            && length > 1e-9
            && self.calibre_mm.is_finite()
            && self.calibre_mm > 0.0
            && self.age_s.is_finite()
            && self.age_s >= 0.0;
        ok.then(|| (p, n / length))
    }

    /// A hole's diameter, metres.
    pub fn hole_diameter_m(&self) -> f64 {
        let scale = if self.exit { EXIT_HOLE_SCALE } else { 1.0 };
        self.calibre_mm * 1e-3 * HOLE_PER_CALIBRE * scale
    }

    /// Whether it is a scuff, where a round glanced off, and not a hole.
    pub fn is_scuff(&self) -> bool {
        self.along.is_some()
    }

    /// A scuff's size, metres: its length along the round's way and its width across it.
    pub fn scuff_size_m(&self) -> (f64, f64) {
        let d = self.calibre_mm * 1e-3;
        (d * SCUFF_LENGTH_PER_CALIBRE, d * SCUFF_WIDTH_PER_CALIBRE)
    }

    /// The surface it is on.
    pub fn surface(&self) -> Surface {
        surface_of(self.material.as_deref())
    }
}

/// The instance of the hole of `mark`, for [`crate::mesh::unit_cylinder`] (upright, 1 m across
/// and tall, standing on its origin): a disc [`HOLE_THICKNESS_M`] thick, its base `lift_m` off
/// the surface along the normal (see [`crate::decals::lift_m`]). `None` when the mark cannot be
/// drawn, and for a scuff ([`scuff_matrix`] draws that).
pub fn hole_matrix(mark: &Mark, lift_m: f64) -> Option<Mat4> {
    if mark.is_scuff() {
        return None;
    }
    let (point, normal) = mark.frame()?;
    let d = mark.hole_diameter_m();
    if !(lift_m.is_finite() && d.is_finite() && d > 0.0) {
        return None;
    }
    let turn = DQuat::from_rotation_arc(DVec3::Y, normal);
    Some(
        DMat4::from_scale_rotation_translation(
            DVec3::new(d, HOLE_THICKNESS_M, d),
            turn,
            point + normal * lift_m.max(0.0),
        )
        .as_mat4(),
    )
}

/// The instance of the scuff of `mark`, for [`crate::mesh::unit_cylinder`]: an ellipse
/// [`SCUFF_THICKNESS_M`] thick whose middle is the glancing point, long along the part of the
/// round's way that lies in the surface and narrow across it, its base `lift_m` off the surface
/// as a hole's is. `None` for a hole, when the mark cannot be drawn, and when its way is not
/// finite or has no direction in the surface.
pub fn scuff_matrix(mark: &Mark, lift_m: f64) -> Option<Mat4> {
    let way = DVec3::from_array(mark.along?);
    let (point, normal) = mark.frame()?;
    if !(lift_m.is_finite() && way.is_finite()) {
        return None;
    }
    let flat = way - normal * way.dot(normal);
    let length = flat.length();
    if !(length.is_finite() && length > 1e-9) {
        return None;
    }
    let along = flat / length;
    let (long_m, wide_m) = mark.scuff_size_m();
    let m = DMat4::from_cols(
        (along * long_m).extend(0.0),
        (normal * SCUFF_THICKNESS_M).extend(0.0),
        (along.cross(normal) * wide_m).extend(0.0),
        (point + normal * lift_m.max(0.0)).extend(1.0),
    );
    m.is_finite().then(|| m.as_mat4())
}

/// A puff of dust at an age: where its centre is, its radius, and how much of its opacity is
/// left (1 when born, 0 at [`DUST_LIFE_S`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Puff {
    /// The centre, world metres.
    pub centre: [f64; 3],
    /// The radius of the cloud, metres: it grows.
    pub radius: f64,
    /// The share of [`DUST_ALPHA`] left.
    pub fade: f64,
}

/// The puffs of `mark`'s dust at its age: empty from [`DUST_LIFE_S`] on, for a scuff (a
/// ricochet's burst is the engine's effect, along the way the round flies on) and for a mark
/// on a character's body (a wound is another topic). Each grows from
/// [`DUST_START_SHARE`] of its radius to the full one (fast at first, as a burst does),
/// drifts off the surface and spreads, and fades out linearly.
pub fn dust_puffs(mark: &Mark) -> Vec<Puff> {
    let Some((point, normal)) = mark.frame() else {
        return Vec::new();
    };
    if mark.age_s >= DUST_LIFE_S || mark.is_scuff() || mark.on_body {
        return Vec::new();
    }
    let life = mark.age_s / DUST_LIFE_S;
    let grown = DUST_START_SHARE + (1.0 - DUST_START_SHARE) * (1.0 - (1.0 - life) * (1.0 - life));
    let full = mark.calibre_mm * DUST_RADIUS_M_PER_MM;
    let helper = if normal.y.abs() > 0.99 {
        DVec3::X
    } else {
        DVec3::Y
    };
    let u = normal.cross(helper).normalize_or_zero();
    let v = normal.cross(u);
    DUST_PUFFS
        .iter()
        .map(|[a, b, size]| {
            let radius = full * grown * size;
            let aside = (u * *a + v * *b) * (full * DUST_SPREAD * life);
            let centre = point + normal * (radius * 0.5 + DUST_DRIFT_M * life) + aside;
            Puff {
                centre: centre.to_array(),
                radius,
                fade: 1.0 - life,
            }
        })
        .collect()
}

/// The step of the fade a puff is drawn in, 0 to [`FADE_STEPS`] - 1: the nearest step above
/// its opacity (step `k` is `(k + 1) / FADE_STEPS` of [`DUST_ALPHA`]), so a puff is never
/// fainter than it should be by more than a step. A fade that is not a number is the faintest.
pub fn fade_step(fade: f64) -> usize {
    if !fade.is_finite() {
        return 0;
    }
    let steps = FADE_STEPS as f64;
    ((fade.clamp(0.0, 1.0) * steps).ceil() as usize).clamp(1, FADE_STEPS) - 1
}

/// The opacity of fade step `step`.
pub fn step_alpha(step: usize) -> f32 {
    DUST_ALPHA * (step.min(FADE_STEPS - 1) + 1) as f32 / FADE_STEPS as f32
}

/// The instance of a puff, for [`crate::mesh::decal_quad`]: a square turned to face the camera
/// (`right` and `up` are the camera's axes in the world), as wide as the soft cloud needs.
/// `None` when a number is not finite.
pub fn billboard(puff: &Puff, right: DVec3, up: DVec3) -> Option<Mat4> {
    let side = puff.radius * DUST_QUAD_PER_RADIUS;
    let at = DVec3::from_array(puff.centre);
    let m = DMat4::from_cols(
        (right * side).extend(0.0),
        (up * side).extend(0.0),
        right.cross(up).extend(0.0),
        at.extend(1.0),
    );
    m.is_finite().then(|| m.as_mat4())
}

/// The opacity of a puff's image at `r` of its radius from the middle (0 to 1; 0 beyond): a
/// smooth fall with no slope at the rim, so the image has no edge.
pub fn puff_alpha(r: f64) -> f64 {
    if !(0.0..1.0).contains(&r) {
        return 0.0;
    }
    let k = 1.0 - r;
    k * k * (3.0 - 2.0 * k)
}

/// The image every puff is drawn with: white, [`PUFF_IMAGE_PX`] square, its alpha
/// [`puff_alpha`] from the middle to the rim. The surface's colour is the material's.
pub fn puff_image() -> Vec<u8> {
    let n = PUFF_IMAGE_PX as usize;
    let mut pixels = Vec::with_capacity(n * n * 4);
    for y in 0..n {
        for x in 0..n {
            let (dx, dy) = (
                (x as f64 + 0.5) / n as f64 * 2.0 - 1.0,
                (y as f64 + 0.5) / n as f64 * 2.0 - 1.0,
            );
            let a = puff_alpha((dx * dx + dy * dy).sqrt());
            pixels.extend_from_slice(&[255, 255, 255, (a * 255.0).round() as u8]);
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(age_s: f64) -> Mark {
        Mark {
            point: [1.0, 2.0, -3.0],
            normal: [0.0, 0.0, 1.0],
            material: Some("drywall".into()),
            calibre_mm: 7.62,
            exit: false,
            along: None,
            age_s,
            on_body: false,
            follows: false,
        }
    }

    /// A scuff on the same wall (it faces +z), the round having gone on along `way`.
    fn scuff(way: [f64; 3]) -> Mark {
        Mark {
            along: Some(way),
            ..mark(0.0)
        }
    }

    #[test]
    fn a_scuff_is_long_along_the_path_narrow_across_it_and_smaller_than_a_hole() {
        // The round flew on to +x and a little off the wall: only +x lies in the surface.
        let s = scuff([4.8, 0.0, 1.4]);
        let (long_m, wide_m) = s.scuff_size_m();
        assert!((long_m - 0.03048).abs() < 1e-9 && (wide_m - 0.00762).abs() < 1e-9);
        let m = scuff_matrix(&s, 0.001).unwrap();
        let (x, y, z) = (
            m.x_axis.truncate(),
            m.y_axis.truncate(),
            m.z_axis.truncate(),
        );
        assert!(
            (x - glam::Vec3::X * long_m as f32).length() < 1e-6,
            "long along the path: {x}"
        );
        assert!(
            (y - glam::Vec3::Z * SCUFF_THICKNESS_M as f32).length() < 1e-6,
            "flat on the wall: {y}"
        );
        assert!(
            (z.length() as f64 - wide_m).abs() < 1e-6 && z.dot(x).abs() < 1e-9,
            "narrow across it: {z}"
        );
        assert!(x.cross(y).dot(z) > 0.0, "not mirrored: the faces stay out");
        // Its middle is the glancing point, lifted as a hole is.
        assert!((m.w_axis.truncate() - glam::Vec3::new(1.0, 2.0, -2.999)).length() < 1e-5);
        // Elongated, narrower than a hole is wide and smaller in area (ellipse against disc).
        let hole = mark(0.0).hole_diameter_m();
        assert!(long_m >= 3.0 * wide_m && wide_m < hole);
        assert!(
            long_m * wide_m < hole * hole,
            "{long_m} x {wide_m} against {hole}"
        );
        // Lighter than a hole, darker than any dust.
        assert!(SCUFF_RGB.iter().zip(HOLE_RGB).all(|(s, h)| *s > 3.0 * h));
        // Another way along the wall turns it: up the wall is +y.
        let up = scuff_matrix(&scuff([0.0, 2.0, 0.0]), 0.0).unwrap();
        assert!((up.x_axis.truncate().normalize() - glam::Vec3::Y).length() < 1e-6);
        // A scuff does not age away, and the same mark gives the same instance.
        let old = Mark {
            age_s: 1e6,
            ..s.clone()
        };
        assert_eq!(scuff_matrix(&old, 0.001), Some(m));
    }

    #[test]
    fn a_scuff_is_not_a_hole_and_raises_no_dust_and_a_hole_is_not_a_scuff() {
        let s = scuff([1.0, 0.0, 0.0]);
        assert!(s.is_scuff() && !mark(0.0).is_scuff());
        assert!(hole_matrix(&s, 0.001).is_none());
        assert!(dust_puffs(&Mark { age_s: 0.1, ..s }).is_empty());
        assert!(scuff_matrix(&mark(0.0), 0.001).is_none());
    }

    #[test]
    fn a_scuff_with_no_way_in_its_surface_or_hostile_numbers_draws_nothing() {
        for way in [
            [0.0, 0.0, 1.0],
            [0.0, 0.0, -3.0],
            [0.0; 3],
            [f64::NAN, 0.0, 0.0],
            [f64::INFINITY, 1.0, 0.0],
        ] {
            assert!(scuff_matrix(&scuff(way), 0.001).is_none(), "{way:?}");
        }
        let bad = |f: fn(&mut Mark)| {
            let mut m = scuff([1.0, 0.0, 0.0]);
            f(&mut m);
            assert!(scuff_matrix(&m, 0.001).is_none());
        };
        bad(|m| m.point[1] = f64::NAN);
        bad(|m| m.normal = [0.0; 3]);
        bad(|m| m.calibre_mm = f64::NAN);
        bad(|m| m.calibre_mm = -1.0);
        bad(|m| m.age_s = f64::NAN);
        assert!(scuff_matrix(&scuff([1.0, 0.0, 0.0]), f64::NAN).is_none());
    }

    #[test]
    fn the_palette_goes_by_the_words_of_the_material() {
        for (name, surface) in [
            (None, Surface::Earth),
            (Some("  "), Surface::Earth),
            (Some("packed_sand"), Surface::Earth),
            (Some("Pine_Wood"), Surface::Wood),
            (Some("drywall"), Surface::Plaster),
            (Some("concrete_block"), Surface::Concrete),
            (Some("sheet_steel"), Surface::Metal),
            (Some("glass"), Surface::Other),
        ] {
            assert_eq!(surface_of(name), surface, "{name:?}");
        }
        for (i, surface) in Surface::ALL.iter().enumerate() {
            assert_eq!(surface.index(), i);
        }
    }

    #[test]
    fn a_hole_is_sized_by_the_calibre_and_lies_on_the_surface() {
        let entry = mark(0.0);
        assert!((entry.hole_diameter_m() - 0.01905).abs() < 1e-9);
        let exit = Mark {
            exit: true,
            ..mark(0.0)
        };
        assert!((exit.hole_diameter_m() / entry.hole_diameter_m() - EXIT_HOLE_SCALE).abs() < 1e-9);
        let m = hole_matrix(&entry, 0.001).unwrap();
        // Its axis is the normal (+Z), its base the point lifted along it.
        let axis = m.y_axis.truncate();
        assert!(
            (axis - glam::Vec3::Z * HOLE_THICKNESS_M as f32).length() < 1e-6,
            "{axis}"
        );
        assert!((m.w_axis.truncate() - glam::Vec3::new(1.0, 2.0, -2.999)).length() < 1e-5);
        assert!((m.x_axis.truncate().length() as f64 - entry.hole_diameter_m()).abs() < 1e-6);
        // A hole does not age away.
        assert!(hole_matrix(&mark(1e6), 0.0).is_some());
    }

    #[test]
    fn hostile_marks_draw_nothing() {
        let bad = |f: fn(&mut Mark)| {
            let mut m = mark(0.1);
            f(&mut m);
            assert!(hole_matrix(&m, 0.001).is_none());
            assert!(dust_puffs(&m).is_empty());
        };
        bad(|m| m.point[1] = f64::NAN);
        bad(|m| m.point[0] = f64::INFINITY);
        bad(|m| m.normal = [0.0; 3]);
        bad(|m| m.normal[2] = f64::NAN);
        bad(|m| m.calibre_mm = f64::NAN);
        bad(|m| m.calibre_mm = 0.0);
        bad(|m| m.age_s = f64::NAN);
        bad(|m| m.age_s = -1.0);
        assert!(hole_matrix(&mark(0.0), f64::NAN).is_none());
    }

    #[test]
    fn dust_grows_drifts_and_fades_by_the_simulation_s_age_alone() {
        let first = |age| dust_puffs(&mark(age)).first().copied();
        let born = first(0.0).unwrap();
        assert!((born.radius - 7.62 * DUST_RADIUS_M_PER_MM * DUST_START_SHARE).abs() < 1e-9);
        assert_eq!(born.fade, 1.0);
        let (a, b, c) = (
            first(0.1).unwrap(),
            first(0.3).unwrap(),
            first(0.55).unwrap(),
        );
        assert!(born.radius < a.radius && a.radius < b.radius && b.radius < c.radius);
        assert!(born.fade > a.fade && a.fade > b.fade && b.fade > c.fade && c.fade > 0.0);
        assert!(c.radius <= 7.62 * DUST_RADIUS_M_PER_MM + 1e-9);
        assert!(dust_puffs(&mark(DUST_LIFE_S)).is_empty());
        assert!(dust_puffs(&mark(10.0)).is_empty());
        assert_eq!(dust_puffs(&mark(0.2)), dust_puffs(&mark(0.2)));
        // They rise off the surface, along the normal (+Z).
        assert!(dust_puffs(&mark(0.3)).iter().all(|p| p.centre[2] > -3.0));
    }

    #[test]
    fn the_fade_steps_cover_the_opacity_and_a_puff_is_never_too_faint() {
        assert_eq!(fade_step(1.0), FADE_STEPS - 1);
        assert_eq!(fade_step(0.0), 0);
        assert_eq!(fade_step(f64::NAN), 0);
        assert_eq!(fade_step(7.0), FADE_STEPS - 1);
        assert_eq!(step_alpha(FADE_STEPS - 1), DUST_ALPHA);
        for i in 0..=100 {
            let fade = f64::from(i) / 100.0;
            assert!(f64::from(step_alpha(fade_step(fade))) >= fade * f64::from(DUST_ALPHA) - 1e-6);
        }
    }

    #[test]
    fn the_image_of_a_puff_falls_smoothly_to_nothing_at_its_rim() {
        assert_eq!(puff_alpha(0.0), 1.0);
        assert_eq!(puff_alpha(1.0), 0.0);
        assert_eq!(puff_alpha(f64::NAN), 0.0);
        let mut last = 1.0;
        for i in 1..=100 {
            let a = puff_alpha(f64::from(i) / 100.0);
            assert!(a <= last, "never rises");
            assert!(last - a < 0.05, "no step: {last} to {a}");
            last = a;
        }
        let image = puff_image();
        let n = PUFF_IMAGE_PX as usize;
        assert_eq!(image.len(), n * n * 4);
        assert_eq!(image[3], 0, "the corner is clear");
        assert!(
            image[((n / 2) * n + n / 2) * 4 + 3] > 250,
            "the middle is opaque"
        );
    }

    #[test]
    fn a_billboard_faces_the_camera_and_hostile_numbers_make_none() {
        let puff = Puff {
            centre: [1.0, 2.0, 3.0],
            radius: 0.1,
            fade: 1.0,
        };
        let m = billboard(&puff, DVec3::X, DVec3::Y).unwrap();
        assert!((m.x_axis.x - 0.24).abs() < 1e-6 && (m.z_axis.z - 1.0).abs() < 1e-6);
        assert_eq!(m.w_axis.truncate(), glam::Vec3::new(1.0, 2.0, 3.0));
        assert!(
            billboard(
                &Puff {
                    radius: f64::NAN,
                    ..puff
                },
                DVec3::X,
                DVec3::Y
            )
            .is_none()
        );
        assert!(billboard(&puff, DVec3::splat(f64::INFINITY), DVec3::Y).is_none());
    }
}
