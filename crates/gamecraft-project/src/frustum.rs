//! Where a camera looks, on the ground: the wedge its frustum covers, for the streamer
//! (`docs/design/streaming.md`, *The cells a camera's frustum meets*). Pure geometry on the
//! plane of x and z: nothing of a GPU, and every number that comes in is checked.
//!
//! A camera's frustum is a pyramid; what it covers of the ground, seen from above, is taken
//! as a **wedge**: its point at the view, its middle along the camera's forward direction on
//! the ground, as wide as the picture's middle row, as long as the far distance. A camera that
//! looks down or up covers a wider angle of the ground than its field of view (the middle row
//! of a picture pitched by `p` spans `atan(tan(fov / 2) / cos p)` to each side), and one that
//! looks straight down or up has no direction on the ground at all: then there is no wedge and
//! the streamer keeps its round, as without a camera.

use crate::ProjectError;
use crate::cells::Cell;
use gamecraft_math::{Portable, deg_to_rad, rad_to_deg};

/// Narrowest field of view a look may have, degrees.
pub const MIN_LOOK_FOV_DEG: f64 = 1.0;
/// Widest field of view a look may have, degrees.
pub const MAX_LOOK_FOV_DEG: f64 = 179.0;
/// The widest the wedge is to each side of the look, degrees, whatever the field of view and
/// the pitch: with [`FRUSTUM_KEEP_DEG`] it stays under a quarter turn, so the wedge is convex.
pub const MAX_WEDGE_HALF_DEG: f64 = 74.0;
/// How much wider, to each side, the wedge is that a resident cell stays in, degrees: the
/// hysteresis of a camera that turns a little to and fro, as the band is of one that moves.
pub const FRUSTUM_KEEP_DEG: f64 = 15.0;
/// The shortest the forward direction may be on the ground, of a length of 1, for the look to
/// have a direction there: below it (a pitch over about 87 degrees) there is no wedge.
pub const MIN_LOOK_LEVEL: f64 = 0.05;

/// Where a camera looks: what a host tells a streamer of its camera
/// ([`crate::Streamer::look`]). Plain numbers; nothing of it is in a document or hashed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewLook {
    /// The direction the camera looks along, `[x, y, z]`; any length above zero.
    pub forward: [f64; 3],
    /// The field of view across the picture (horizontal), degrees, 1 to 179.
    pub fov_deg: f64,
}

impl ViewLook {
    /// Whether the look is whole: a direction of finite numbers that is not zero, and a field
    /// of view within its limits. The error names what is wrong and what to use instead.
    pub fn check(&self) -> Result<(), ProjectError> {
        // By its largest part, not its length: squaring a very long direction overflows.
        let largest = self
            .forward
            .iter()
            .fold(0.0_f64, |most, v| most.max(v.abs()));
        if self.forward.iter().any(|v| !v.is_finite()) || largest <= 0.0 {
            return Err(ProjectError::new(format!(
                "`forward` {:?} is not a direction; give [x, y, z], finite numbers that are not \
                 all zero, for example [1, 0, 0]",
                self.forward
            )));
        }
        if !self.fov_deg.is_finite()
            || !(MIN_LOOK_FOV_DEG..=MAX_LOOK_FOV_DEG).contains(&self.fov_deg)
        {
            return Err(ProjectError::new(format!(
                "`fov_deg` {} is outside {MIN_LOOK_FOV_DEG} to {MAX_LOOK_FOV_DEG} degrees; use \
                 for example 90",
                self.fov_deg
            )));
        }
        Ok(())
    }
}

/// The wedge of the ground a look covers, its point at the view: two half planes through the
/// view, and two wider ones a resident cell stays within.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Wedge {
    /// The look's direction on the ground, `[x, z]`, of length 1.
    pub(crate) heading: [f64; 2],
    /// Half the angle of the wedge a cell enters in, degrees.
    pub(crate) half_deg: f64,
    /// The inward normals of the two sides of the wedge a cell enters in.
    enter: [[f64; 2]; 2],
    /// The inward normals of the two sides of the wider wedge a cell stays in.
    keep: [[f64; 2]; 2],
}

impl Wedge {
    /// The wedge of a checked look; `None` when the look has no direction on the ground (it
    /// is straight down or up, or its numbers are not whole).
    pub(crate) fn of(look: &ViewLook) -> Option<Wedge> {
        look.check().ok()?;
        let [x, y, z] = look.forward;
        // Scaled by the largest part first, so that a very long or very short direction
        // neither overflows nor vanishes when squared.
        let scale = x.abs().max(y.abs()).max(z.abs());
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let (x, y, z) = (x / scale, y / scale, z / scale);
        let length = (x * x + y * y + z * z).sqrt();
        let flat = (x * x + z * z).sqrt();
        if !length.is_finite() || length <= 0.0 || !flat.is_finite() {
            return None;
        }
        let level = flat / length;
        if level < MIN_LOOK_LEVEL || flat <= 0.0 {
            return None;
        }
        let heading = [x / flat, z / flat];
        // The middle row of the picture: `tan(fov / 2)` to each side at a distance of 1 along
        // the look, which is `level` along the ground.
        let half_deg = rad_to_deg((deg_to_rad(look.fov_deg / 2.0).ptan() / level).patan());
        let half_deg = if half_deg.is_finite() {
            half_deg.clamp(MIN_LOOK_FOV_DEG / 2.0, MAX_WEDGE_HALF_DEG)
        } else {
            MAX_WEDGE_HALF_DEG
        };
        Some(Wedge {
            heading,
            half_deg,
            enter: sides(heading, half_deg),
            keep: sides(heading, half_deg + FRUSTUM_KEEP_DEG),
        })
    }

    /// The square of the distance from the view at `(x, z)` of `point` to the nearest point of
    /// `cell` that lies in the wedge a cell enters in; `None` when the cell does not meet it.
    pub(crate) fn enter_sq(&self, cell: Cell, cell_m: f64, point: [f64; 3]) -> Option<f64> {
        nearest_in(&self.enter, cell, cell_m, point)
    }

    /// As [`Wedge::enter_sq`], in the wider wedge a resident cell stays in.
    pub(crate) fn keep_sq(&self, cell: Cell, cell_m: f64, point: [f64; 3]) -> Option<f64> {
        nearest_in(&self.keep, cell, cell_m, point)
    }
}

/// The inward normals of the two sides of the wedge round `heading` that is `half_deg` wide to
/// each side (under 90 degrees): a point `p` from the view is in the wedge when its dot
/// product with both is not negative.
fn sides([dx, dz]: [f64; 2], half_deg: f64) -> [[f64; 2]; 2] {
    let (sin, cos) = deg_to_rad(half_deg).psin_cos();
    // The two edges: the heading turned by the half angle to each side.
    let one = [dx * cos - dz * sin, dx * sin + dz * cos];
    let other = [dx * cos + dz * sin, -dx * sin + dz * cos];
    [[one[1], -one[0]], [-other[1], other[0]]]
}

/// The square of the distance from the view to the nearest point of `cell` within the wedge
/// of the two half planes `normals`; `None` when no point of the cell is within both.
fn nearest_in(
    normals: &[[f64; 2]; 2],
    cell: Cell,
    cell_m: f64,
    [x, _, z]: [f64; 3],
) -> Option<f64> {
    // The cell's square, from the view.
    let (lo_x, hi_x) = (
        f64::from(cell.x) * cell_m - x,
        (f64::from(cell.x) + 1.0) * cell_m - x,
    );
    let (lo_z, hi_z) = (
        f64::from(cell.z) * cell_m - z,
        (f64::from(cell.z) + 1.0) * cell_m - z,
    );
    let corners = [[lo_x, lo_z], [hi_x, lo_z], [hi_x, hi_z], [lo_x, hi_z]];
    if corners.iter().flatten().any(|v| !v.is_finite()) {
        return None;
    }
    let mut whole = true;
    for normal in normals {
        let inside = corners
            .iter()
            .filter(|corner| dot(**corner, *normal) >= 0.0)
            .count();
        if inside == 0 {
            // A square wholly beyond one side of a convex wedge does not meet it.
            return None;
        }
        whole &= inside == corners.len();
    }
    if whole {
        // Wholly within: the nearest point of the square itself.
        let dx = lo_x.max(-hi_x).max(0.0);
        let dz = lo_z.max(-hi_z).max(0.0);
        return Some(dx * dx + dz * dz);
    }
    // The square cut by both sides (Sutherland and Hodgman's clipping of a convex polygon by
    // a half plane): at most six corners are left.
    let mut polygon: Vec<[f64; 2]> = corners.to_vec();
    for normal in normals {
        polygon = clip(&polygon, *normal);
        if polygon.is_empty() {
            return None;
        }
    }
    // The view is the wedge's point, so it is never inside what is left, only on its edge:
    // the nearest point is on one of the edges.
    let mut nearest: Option<f64> = None;
    let mut before = polygon.last().copied()?;
    for corner in &polygon {
        let near = segment_sq(before, *corner);
        nearest = Some(nearest.map_or(near, |n| n.min(near)));
        before = *corner;
    }
    nearest
}

/// The part of the convex `polygon` on the side of the half plane `normal` (through the
/// origin) its normal points to.
fn clip(polygon: &[[f64; 2]], normal: [f64; 2]) -> Vec<[f64; 2]> {
    let mut kept = Vec::with_capacity(polygon.len() + 2);
    let Some(mut before) = polygon.last().copied() else {
        return kept;
    };
    for &corner in polygon {
        let (from, to) = (dot(before, normal), dot(corner, normal));
        if from >= 0.0 {
            kept.push(before);
        }
        // The edge crosses the side: the signs differ, so the difference is never zero.
        if (from >= 0.0) != (to >= 0.0) {
            let t = from / (from - to);
            if t.is_finite() {
                kept.push([
                    before[0] + t * (corner[0] - before[0]),
                    before[1] + t * (corner[1] - before[1]),
                ]);
            }
        }
        before = corner;
    }
    kept
}

/// The square of the distance from the origin to the segment from `a` to `b`.
fn segment_sq(a: [f64; 2], b: [f64; 2]) -> f64 {
    let along = [b[0] - a[0], b[1] - a[1]];
    let length_sq = dot(along, along);
    let t = if length_sq > 0.0 {
        (-dot(a, along) / length_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let nearest = [a[0] + t * along[0], a[1] + t * along[1]];
    dot(nearest, nearest)
}

fn dot(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: f64 = 100.0;

    fn cell(x: i32, z: i32) -> Cell {
        Cell { x, z }
    }

    fn along_x(fov_deg: f64) -> Wedge {
        Wedge::of(&ViewLook {
            forward: [1.0, 0.0, 0.0],
            fov_deg,
        })
        .unwrap()
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-6 * b.abs().max(1.0)
    }

    #[test]
    fn a_level_look_along_x_meets_the_cells_ahead_and_not_those_behind() {
        // 90 degrees across: the wedge is |z| <= x.
        let wedge = along_x(90.0);
        assert!(close(wedge.half_deg, 45.0), "{}", wedge.half_deg);
        assert_eq!(wedge.heading, [1.0, 0.0]);
        let eye = [50.0, 1.7, 50.0];
        // The view's own cell holds the wedge's point.
        assert_eq!(wedge.enter_sq(cell(0, 0), SIZE, eye), Some(0.0));
        // Straight ahead, wholly within: its nearest point is its near side, 150 m on.
        let ahead = wedge.enter_sq(cell(2, 0), SIZE, eye).unwrap();
        assert!(close(ahead, 150.0 * 150.0), "{ahead}");
        // Behind, and beside beyond the wedge's side: not met.
        assert_eq!(wedge.enter_sq(cell(-2, 0), SIZE, eye), None);
        assert_eq!(wedge.enter_sq(cell(-1, 0), SIZE, eye), None);
        assert_eq!(wedge.enter_sq(cell(1, 3), SIZE, eye), None);
        assert_eq!(wedge.enter_sq(cell(0, -2), SIZE, eye), None);
    }

    #[test]
    fn a_cell_the_side_cuts_is_measured_to_the_part_within() {
        // From the origin, 90 degrees along +x: the side z = x cuts cells.
        let wide = along_x(90.0);
        // Side 100 at (1, 1): x 100..200, z 100..200, cut along its diagonal; the nearest
        // point within is its corner (100, 100).
        let near = wide.enter_sq(cell(1, 1), SIZE, [0.0, 0.0, 0.0]).unwrap();
        assert!(close(near, 20_000.0), "{near}");
        // The same cell (1, 2) from 10 m along z: x 100..200, z 190..290 from the view, of
        // which the corner below z = x is within; its nearest point is (190, 190).
        let near = wide.enter_sq(cell(1, 2), SIZE, [0.0, 0.0, 10.0]).unwrap();
        assert!(close(near, 2.0 * 190.0 * 190.0), "{near}");
    }

    #[test]
    fn a_cell_stays_in_a_wider_wedge_than_it_enters() {
        // 60 degrees across: 30 to each side to enter, 45 to stay. From 10 m along z the
        // cell (1, 1) is x 100..200, z 90..190 (lowest bearing atan(90 / 200) = 24 degrees:
        // met) and (1, 2) is z 190..290 (lowest bearing atan(190 / 200) = 43.5 degrees: not
        // entered, kept); (1, 4) is beyond both.
        let wedge = along_x(60.0);
        let eye = [0.0, 0.0, 10.0];
        assert!(wedge.enter_sq(cell(1, 1), SIZE, eye).is_some());
        assert_eq!(wedge.enter_sq(cell(1, 2), SIZE, eye), None);
        assert!(wedge.keep_sq(cell(1, 2), SIZE, eye).is_some());
        assert_eq!(wedge.keep_sq(cell(1, 4), SIZE, eye), None);
    }

    #[test]
    fn a_pitched_look_covers_a_wider_angle_of_the_ground() {
        // 45 degrees down: the middle row spans atan(tan 45 / cos 45) = atan(sqrt 2).
        let wedge = Wedge::of(&ViewLook {
            forward: [3.0, -3.0, 0.0],
            fov_deg: 90.0,
        })
        .unwrap();
        assert!(close(wedge.half_deg, 54.735_610_317), "{}", wedge.half_deg);
        assert!(close(wedge.heading[0], 1.0) && wedge.heading[1].abs() < 1e-12);
        // However wide and steep, never over the cap.
        let wedge = Wedge::of(&ViewLook {
            forward: [1.0, -10.0, 0.0],
            fov_deg: 170.0,
        })
        .unwrap();
        assert_eq!(wedge.half_deg, MAX_WEDGE_HALF_DEG);
    }

    #[test]
    fn a_look_straight_down_or_up_has_no_wedge() {
        for forward in [[0.0, -1.0, 0.0], [0.0, 5.0, 0.0], [0.01, -1.0, 0.01]] {
            assert_eq!(
                Wedge::of(&ViewLook {
                    forward,
                    fov_deg: 90.0
                }),
                None,
                "{forward:?}"
            );
        }
    }

    #[test]
    fn a_look_that_is_not_whole_is_refused_by_name() {
        for forward in [[0.0; 3], [f64::NAN, 0.0, 1.0], [f64::INFINITY, 0.0, 0.0]] {
            let look = ViewLook {
                forward,
                fov_deg: 90.0,
            };
            let err = look.check().unwrap_err().to_string();
            assert!(err.contains("`forward`"), "{err}");
            assert_eq!(Wedge::of(&look), None);
        }
        for fov_deg in [0.0, 180.0, -5.0, f64::NAN] {
            let look = ViewLook {
                forward: [1.0, 0.0, 0.0],
                fov_deg,
            };
            let err = look.check().unwrap_err().to_string();
            assert!(err.contains("`fov_deg`"), "{err}");
            assert_eq!(Wedge::of(&look), None);
        }
        // Enormous and tiny directions are directions still.
        for forward in [[1e300, 0.0, 1e300], [1e-300, 0.0, 0.0]] {
            let wedge = Wedge::of(&ViewLook {
                forward,
                fov_deg: 60.0,
            });
            assert!(wedge.is_some(), "{forward:?}");
        }
    }

    #[test]
    fn hostile_places_never_meet_and_never_panic() {
        let wedge = along_x(90.0);
        for eye in [
            [f64::NAN, 0.0, 0.0],
            [f64::INFINITY, 0.0, 0.0],
            [1e308, 0.0, -1e308],
        ] {
            let _ = wedge.enter_sq(cell(i32::MAX, i32::MIN), 16_384.0, eye);
            let _ = wedge.keep_sq(cell(0, 0), SIZE, eye);
        }
        assert_eq!(wedge.enter_sq(cell(0, 0), SIZE, [f64::NAN, 0.0, 0.0]), None);
    }
}
