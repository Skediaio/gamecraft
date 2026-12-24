//! Where a camera looks, on the ground: the wedge its frustum covers, for the streamer
//! (`docs/design/streaming.md`, *The cells a camera's frustum meets*). Pure geometry on the
//! plane of x and z: nothing of a GPU, and every number that comes in is checked.
//!
//! A camera's frustum is a pyramid, and what it covers of the ground, seen from above, is
//! taken in one of two forms ([`Sight`]):
//!
//! - **A wedge**, for a look whose picture takes the horizon (pitched down by less than half
//!   its field of view up the picture): its point at the view, its middle along the camera's
//!   forward direction on the ground, as wide as the picture's middle row, as long as the far
//!   distance. A camera that looks down or up covers a wider angle of the ground than its
//!   field of view (the middle row of a picture pitched by `p` spans `atan(tan(fov / 2) / cos
//!   p)` to each side).
//! - **A footprint**, for a look that takes only ground (2026-12-21): the picture's four
//!   sides cut the plane of the lowest ground, `height` metres below the view, into four half
//!   planes round the view's point on that plane (the near side is moved back to that point,
//!   so the ground between the view and the picture's near row is taken in too), as far again
//!   as the far distance, measured on the ground as a wedge's. A camera straight down leaves
//!   a rectangle round the point under it. It needs the height of the lowest ground; without
//!   one (a host that said none, or a view at or below it) a steep look has nothing, and the
//!   streamer keeps its round, as without a camera.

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
/// Where a camera nearly straight down or up takes its up from: the world's up until the look
/// is this steep, then the negative z axis, as the renderer's camera takes it
/// (`gamecraft-render/src/camera.rs`, `view_up`).
pub const STRAIGHT_UP_DOWN: f64 = 0.999;
/// The widest half a field of view is taken for a side of the picture, degrees: under a
/// quarter turn, so its tangent stays finite.
const MAX_HALF_FOV_DEG: f64 = 89.5;
/// The sides of the polygon a footprint's corners are reported by: it holds the circle of the
/// far distance, within two hundredths of it.
const FAR_SIDES: u32 = 16;
/// Below it the part of a picture side's normal that lies in the ground plane is zero: the
/// side is parallel to the plane (the normals are of length 1).
const SIDE_PARALLEL: f64 = 1e-9;

/// Where a camera looks: what a host tells a streamer of its camera
/// ([`crate::Streamer::look`]). Plain numbers; nothing of it is in a document or hashed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewLook {
    /// The direction the camera looks along, `[x, y, z]`; any length above zero.
    pub forward: [f64; 3],
    /// The field of view across the picture (horizontal), degrees, 1 to 179.
    pub fov_deg: f64,
    /// The field of view up the picture (vertical), degrees, 1 to 179. It decides whether the
    /// picture takes the horizon (a wedge) or only ground (a footprint).
    pub fov_y_deg: f64,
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
        for (name, fov_deg) in [("fov_deg", self.fov_deg), ("fov_y_deg", self.fov_y_deg)] {
            if !fov_deg.is_finite() || !(MIN_LOOK_FOV_DEG..=MAX_LOOK_FOV_DEG).contains(&fov_deg) {
                return Err(ProjectError::new(format!(
                    "`{name}` {fov_deg} is outside {MIN_LOOK_FOV_DEG} to {MAX_LOOK_FOV_DEG} degrees; \
                     use for example 90",
                )));
            }
        }
        Ok(())
    }

    /// The look's direction on the ground, `[x, z]` of length 1: `None` for a look that is
    /// straight down or up, or not whole.
    pub fn heading(&self) -> Option<[f64; 2]> {
        self.check().ok()?;
        let [x, y, z] = self.forward;
        let scale = x.abs().max(y.abs()).max(z.abs());
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let scaled = [x / scale, y / scale, z / scale];
        let length = (scaled[0] * scaled[0] + scaled[1] * scaled[1] + scaled[2] * scaled[2]).sqrt();
        let flat = (scaled[0] * scaled[0] + scaled[2] * scaled[2]).sqrt();
        // As the wedge takes it: a look nearly straight down or up has no direction on the
        // ground worth a heading.
        if !length.is_finite()
            || length <= 0.0
            || !flat.is_finite()
            || flat / length < MIN_LOOK_LEVEL
        {
            return None;
        }
        Some([scaled[0] / flat, scaled[2] / flat])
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

/// What a camera's frustum covers of the ground: the wedge of a look whose picture takes the
/// horizon, or the footprint of one that takes only ground.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Sight {
    /// A wedge with its point at the view ([`Wedge`]).
    Wedge(Wedge),
    /// A polygon round the view ([`Footprint`]).
    Footprint(Footprint),
}

impl Sight {
    /// What the frustum of `look` covers of the ground from `point`, to `far_m` (and to
    /// `far_m + band_m` where a resident cell stays). A look that takes only ground and has
    /// ground under it (`lowest_ground`: the height of the lowest ground, metres) leaves a
    /// footprint; any other look its wedge. `None` when the look is not whole, or has no
    /// direction on the ground and no footprint either: nothing then, and the round alone.
    pub(crate) fn of(
        look: &ViewLook,
        point: [f64; 3],
        lowest_ground: Option<f64>,
        far_m: f64,
        band_m: f64,
    ) -> Option<Sight> {
        let frame = Frame::of(look)?;
        if frame.takes_only_ground()
            && let Some(lowest) = lowest_ground
            && let Some(footprint) = Footprint::of(&frame, point, lowest, far_m, band_m)
        {
            return Some(Sight::Footprint(footprint));
        }
        Wedge::of(look).map(Sight::Wedge)
    }

    /// `\"wedge\"` or `\"footprint\"`, as a report says it.
    pub(crate) fn form(&self) -> &'static str {
        match self {
            Sight::Wedge(_) => "wedge",
            Sight::Footprint(_) => "footprint",
        }
    }

    /// The footprint's corners, `[x, z]` in metres from the view's point on the ground, in
    /// order round it; `None` for a wedge.
    pub(crate) fn corners(&self) -> Option<&[[f64; 2]]> {
        match self {
            Sight::Wedge(_) => None,
            Sight::Footprint(footprint) => Some(&footprint.corners),
        }
    }

    /// The square of the distance from the view at `point` of the nearest point of `cell` that
    /// lies where the frustum lands; `None` when the cell does not meet it.
    pub(crate) fn enter_sq(&self, cell: Cell, cell_m: f64, point: [f64; 3]) -> Option<f64> {
        match self {
            Sight::Wedge(wedge) => wedge.enter_sq(cell, cell_m, point),
            Sight::Footprint(footprint) => footprint.enter_sq(cell, cell_m, point),
        }
    }

    /// As [`Sight::enter_sq`], where a resident cell stays: the wedge 15 degrees wider to each
    /// side, or the footprint of a field of view 15 degrees wider to each side, each to the far
    /// distance and the band.
    pub(crate) fn keep_sq(&self, cell: Cell, cell_m: f64, point: [f64; 3]) -> Option<f64> {
        match self {
            Sight::Wedge(wedge) => wedge.keep_sq(cell, cell_m, point),
            Sight::Footprint(footprint) => footprint.keep_sq(cell, cell_m, point),
        }
    }

    /// Whether `cell` meets what the frustum lands on within `far_m` of the view at `point`.
    pub(crate) fn met(&self, cell: Cell, cell_m: f64, point: [f64; 3], far_m: f64) -> bool {
        self.enter_sq(cell, cell_m, point)
            .is_some_and(|near| near <= far_m * far_m)
    }

    /// As [`Sight::met`], where a resident cell stays: within `keep_m`.
    pub(crate) fn kept(&self, cell: Cell, cell_m: f64, point: [f64; 3], keep_m: f64) -> bool {
        self.keep_sq(cell, cell_m, point)
            .is_some_and(|near| near <= keep_m * keep_m)
    }
}

/// The camera's frame of a look: three unit vectors and the tangents of its half fields of
/// view, as the renderer's camera takes them when it does not roll.
struct Frame {
    forward: [f64; 3],
    right: [f64; 3],
    up: [f64; 3],
    /// The tangent of half the field of view across the picture.
    across: f64,
    /// The tangent of half the field of view up the picture.
    aloft: f64,
}

impl Frame {
    /// The frame of a checked look; `None` when the look is not whole.
    fn of(look: &ViewLook) -> Option<Frame> {
        look.check().ok()?;
        let forward = unit(look.forward)?;
        // Up, as the renderer's camera takes it without a roll: the world's up, until the look
        // is nearly straight down or up.
        let reference = if forward[1].abs() > STRAIGHT_UP_DOWN {
            [0.0, 0.0, -1.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let right = unit(cross(forward, reference))?;
        let up = unit(cross(right, forward))?;
        let half = |fov_deg: f64| {
            deg_to_rad(fov_deg / 2.0)
                .min(deg_to_rad(MAX_HALF_FOV_DEG))
                .ptan()
        };
        Some(Frame {
            forward,
            right,
            up,
            across: half(look.fov_deg),
            aloft: half(look.fov_y_deg),
        })
    }

    /// Whether the picture takes only ground: the middle of its top row points down (the look
    /// is pitched by more than half the field of view up the picture).
    fn takes_only_ground(&self) -> bool {
        self.forward[1] + self.aloft * self.up[1] < 0.0
    }

    /// The tangent of half a field of view, `tangent` that of its own, grown by `grow` radians.
    fn grown(tangent: f64, grow: f64) -> f64 {
        (tangent.patan() + grow)
            .min(deg_to_rad(MAX_HALF_FOV_DEG))
            .ptan()
    }
}

/// A side of a footprint on the ground: the half plane `normal · p >= offset`, with `p` in
/// metres from the view's point on the ground and `normal` of length 1.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Side {
    normal: [f64; 2],
    offset: f64,
}

/// The footprint of a look that takes only ground, as a cell is tested against it: the sides
/// of a convex region round the view's point on the ground, and how far from that point it
/// reaches.
#[derive(Clone, Debug, PartialEq)]
struct Plot {
    sides: Vec<Side>,
    /// The far distance, in metres on the ground from the view's point, as a wedge's: no
    /// point of the plot lies farther from it.
    reach_m: f64,
}

impl Plot {
    /// Where the frustum of `frame` from the view meets the ground plane `height` metres
    /// below it, reaching `reach_m` from the view's point on that plane: the picture's four
    /// sides cut the plane into half planes round that point, their fields of view wider by
    /// `grow` radians. The near side is moved back to the view's point when it lies ahead of
    /// it, so the ground between the view and the picture's near row is taken in too. `None`
    /// for a view at or below the plane, for a number that is not whole, and for a side
    /// parallel to the plane that leaves it none of the ground (the picture takes none of it).
    fn of(frame: &Frame, height: f64, reach_m: f64, grow: f64) -> Option<Plot> {
        if !height.is_finite()
            || height <= 0.0
            || !reach_m.is_finite()
            || reach_m <= 0.0
            || !grow.is_finite()
            || grow < 0.0
        {
            return None;
        }
        let (sin_h, cos_h) = half_angle(Frame::grown(frame.across, grow))?;
        let (sin_v, cos_v) = half_angle(Frame::grown(frame.aloft, grow))?;
        let (f, r, u) = (frame.forward, frame.right, frame.up);
        // The inward normals of the picture's sides: left, right, top and near.
        let normals = [
            tilt(sin_h, f, cos_h, r),
            tilt(sin_h, f, -cos_h, r),
            tilt(sin_v, f, -cos_v, u),
            tilt(sin_v, f, cos_v, u),
        ];
        let mut sides = Vec::with_capacity(normals.len());
        for (near, normal) in normals.iter().enumerate() {
            // On the ground plane the side is `normal.x * x + normal.z * z >= normal.y *
            // height`, in metres from the view's point.
            let (across, along) = (normal[0], normal[2]);
            let length = (across * across + along * along).sqrt();
            let offset = normal[1] * height;
            if !length.is_finite() || length <= SIDE_PARALLEL {
                // A side parallel to the ground plane keeps all of it, or none.
                if offset > 0.0 {
                    return None;
                }
                continue;
            }
            let mut side = Side {
                normal: [across / length, along / length],
                offset: offset / length,
            };
            // The near side never lies ahead of the view's point.
            if near == 3 {
                side.offset = side.offset.min(0.0);
            }
            if !side.normal.iter().all(|v| v.is_finite()) || !side.offset.is_finite() {
                return None;
            }
            sides.push(side);
        }
        Some(Plot { sides, reach_m })
    }

    /// The square of the distance from the view at `(x, z)` of the nearest point of `cell`
    /// that lies within the plot, within its reach; `None` when no point of the cell does.
    fn meets_sq(&self, cell: Cell, cell_m: f64, [x, _, z]: [f64; 3]) -> Option<f64> {
        // The cell's square, from the view.
        let (lo_x, hi_x) = (
            f64::from(cell.x) * cell_m - x,
            (f64::from(cell.x) + 1.0) * cell_m - x,
        );
        let (lo_z, hi_z) = (
            f64::from(cell.z) * cell_m - z,
            (f64::from(cell.z) + 1.0) * cell_m - z,
        );
        let square = [[lo_x, lo_z], [hi_x, lo_z], [hi_x, hi_z], [lo_x, hi_z]];
        if !square.iter().flatten().all(|v| v.is_finite()) {
            return None;
        }
        // The square cut to the plot (Sutherland and Hodgman's clipping of a convex polygon
        // by a half plane), side by side.
        let mut within: Vec<[f64; 2]> = square.to_vec();
        for side in &self.sides {
            within = clip_side(&within, *side);
            if within.is_empty() {
                return None;
            }
        }
        // The view's own point within what is left: nothing is nearer than it. Else the
        // nearest point is on the boundary of what is left.
        let holds_view = lo_x <= 0.0
            && 0.0 <= hi_x
            && lo_z <= 0.0
            && 0.0 <= hi_z
            && self.sides.iter().all(|side| side.offset <= 0.0);
        let nearest = if holds_view {
            Some(0.0)
        } else {
            rim_sq(&within)
        };
        nearest.filter(|near| *near <= self.reach_m * self.reach_m)
    }

    /// The corners of the plot, in metres from the view's point on the ground and in order
    /// round it: a polygon of [`FAR_SIDES`] sides that holds the circle of the far distance,
    /// cut to the plot's sides. It holds every point of the plot.
    fn corners(&self) -> Vec<[f64; 2]> {
        let step = deg_to_rad(360.0 / f64::from(FAR_SIDES));
        let half = step / 2.0;
        let (_, cos_half) = half.psin_cos();
        let reach = if cos_half > 0.0 {
            self.reach_m / cos_half
        } else {
            self.reach_m
        };
        let mut polygon: Vec<[f64; 2]> = (0..FAR_SIDES)
            .map(|k| {
                let (sin, cos) = (half + step * f64::from(k)).psin_cos();
                [reach * cos, reach * sin]
            })
            .collect();
        for side in &self.sides {
            polygon = clip_side(&polygon, *side);
            if polygon.is_empty() {
                break;
            }
        }
        polygon
    }
}

/// The footprint of a look that takes only ground: what a cell enters in, the wider plot a
/// resident cell stays in, and the corners of the first for a report.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Footprint {
    /// The plot a cell enters in.
    enter: Plot,
    /// The plot of a field of view 15 degrees wider to each side, to the far distance and the
    /// band.
    keep: Plot,
    /// The corners of the plot a cell enters in, in order round it.
    corners: Vec<[f64; 2]>,
}

impl Footprint {
    /// The footprint of `frame` from `point` over ground that lies no lower than
    /// `lowest_ground` (metres): the picture's sides cut the plane there, to `far_m` from the
    /// view's point on the ground (and to `far_m + band_m` where a resident cell stays).
    /// `None` for a view at or below the plane, for numbers that are not whole, and for a
    /// plot with no corner within its reach (it adds nothing to the view's own cell).
    fn of(
        frame: &Frame,
        point: [f64; 3],
        lowest_ground: f64,
        far_m: f64,
        band_m: f64,
    ) -> Option<Footprint> {
        let height = point[1] - lowest_ground;
        let enter = Plot::of(frame, height, far_m, 0.0)?;
        let keep = Plot::of(frame, height, far_m + band_m, deg_to_rad(FRUSTUM_KEEP_DEG))?;
        let corners = enter.corners();
        (corners.len() >= 3).then_some(Footprint {
            enter,
            keep,
            corners,
        })
    }

    /// The square of the distance from the view at `point` of the nearest point of `cell`
    /// within the footprint; `None` when no point of the cell is within it.
    pub(crate) fn enter_sq(&self, cell: Cell, cell_m: f64, point: [f64; 3]) -> Option<f64> {
        self.enter.meets_sq(cell, cell_m, point)
    }

    /// As [`Footprint::enter_sq`], in the wider plot a resident cell stays in.
    pub(crate) fn keep_sq(&self, cell: Cell, cell_m: f64, point: [f64; 3]) -> Option<f64> {
        self.keep.meets_sq(cell, cell_m, point)
    }
}

/// The sine and cosine of half a field of view, of the tangent `tangent` of that half angle.
fn half_angle(tangent: f64) -> Option<(f64, f64)> {
    let (sin, cos) = tangent.patan().psin_cos();
    (sin.is_finite() && cos.is_finite()).then_some((sin, cos))
}

/// `sin * a + cos * b`.
fn tilt(sin: f64, a: [f64; 3], cos: f64, b: [f64; 3]) -> [f64; 3] {
    [
        sin * a[0] + cos * b[0],
        sin * a[1] + cos * b[1],
        sin * a[2] + cos * b[2],
    ]
}

/// The square of the distance from the view at the origin of the nearest point on the
/// boundary of the convex `polygon`, in metres from the view; `None` when it has no corner.
fn rim_sq(polygon: &[[f64; 2]]) -> Option<f64> {
    let mut before = *polygon.last()?;
    let mut nearest = f64::INFINITY;
    for &corner in polygon {
        nearest = nearest.min(segment_sq(before, corner));
        before = corner;
    }
    nearest.is_finite().then_some(nearest)
}

/// The part of the convex `polygon` within the half plane of `side`.
fn clip_side(polygon: &[[f64; 2]], side: Side) -> Vec<[f64; 2]> {
    let mut kept = Vec::with_capacity(polygon.len() + 1);
    let Some(mut before) = polygon.last().copied() else {
        return kept;
    };
    let Side { normal, offset } = side;
    let signed = |p: [f64; 2]| dot(p, normal) - offset;
    for &corner in polygon {
        let (from, to) = (signed(before), signed(corner));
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

/// The dot product of two vectors of three.
fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The cross product of two vectors of three.
fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// `v` of length 1, by its largest part first; `None` for zero or a number that is not whole.
fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let scale = v.iter().fold(0.0_f64, |most, part| most.max(part.abs()));
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let scaled = [v[0] / scale, v[1] / scale, v[2] / scale];
    let length = dot3(scaled, scaled).sqrt();
    if !length.is_finite() || length <= 0.0 {
        return None;
    }
    Some([scaled[0] / length, scaled[1] / length, scaled[2] / length])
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
    clip_side(
        polygon,
        Side {
            normal,
            offset: 0.0,
        },
    )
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
            fov_y_deg: 60.0,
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
            fov_y_deg: 60.0,
        })
        .unwrap();
        assert!(close(wedge.half_deg, 54.735_610_317), "{}", wedge.half_deg);
        assert!(close(wedge.heading[0], 1.0) && wedge.heading[1].abs() < 1e-12);
        // However wide and steep, never over the cap.
        let wedge = Wedge::of(&ViewLook {
            forward: [1.0, -10.0, 0.0],
            fov_deg: 170.0,
            fov_y_deg: 60.0,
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
                    fov_deg: 90.0,
                    fov_y_deg: 60.0,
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
                fov_y_deg: 60.0,
            };
            let err = look.check().unwrap_err().to_string();
            assert!(err.contains("`forward`"), "{err}");
            assert_eq!(Wedge::of(&look), None);
        }
        for fov_deg in [0.0, 180.0, -5.0, f64::NAN] {
            let look = ViewLook {
                forward: [1.0, 0.0, 0.0],
                fov_deg,
                fov_y_deg: 60.0,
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
                fov_y_deg: 60.0,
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

    // The footprint of a look that takes only ground (2026-12-21).

    fn the_sight(forward: [f64; 3], point: [f64; 3], lowest: Option<f64>) -> Option<Sight> {
        Sight::of(
            &ViewLook {
                forward,
                fov_deg: 90.0,
                fov_y_deg: 60.0,
            },
            point,
            lowest,
            2_000.0,
            0.0,
        )
    }

    fn corners(sight: &Sight) -> Vec<[f64; 2]> {
        let mut corners: Vec<[f64; 2]> = sight.corners().unwrap().to_vec();
        corners.sort_by(|p, q| p[0].total_cmp(&q[0]).then(p[1].total_cmp(&q[1])));
        corners
    }

    fn pitched(deg: f64) -> [f64; 3] {
        let (sin, cos) = deg_to_rad(deg).psin_cos();
        [cos, -sin, 0.0]
    }

    #[test]
    fn a_look_straight_down_leaves_a_rectangle_round_the_point_under_it() {
        let sight = the_sight([0.0, -1.0, 0.0], [1_000.0, 500.0, -700.0], Some(0.0)).unwrap();
        assert_eq!(sight.form(), "footprint");
        // 500 m up, 90 degrees across and 60 up: 500 m to each side, 500 tan 30 = 288.68 m
        // before and behind the point under the view; the picture's right is +x and its top
        // -z, as the renderer takes a camera that looks straight down.
        let want = 500.0 * 3.0_f64.sqrt() / 3.0;
        let mut expected = vec![
            [500.0, -want],
            [500.0, want],
            [-500.0, -want],
            [-500.0, want],
        ];
        expected.sort_by(|p, q| p[0].total_cmp(&q[0]).then(p[1].total_cmp(&q[1])));
        let got = corners(&sight);
        assert_eq!(got.len(), 4, "{got:?}");
        for (got, want) in got.iter().zip(&expected) {
            assert!(
                close(got[0], want[0]) && close(got[1], want[1]),
                "{got:?} {want:?}"
            );
        }
        let eye = [1_000.0, 500.0, -700.0];
        // Cells of 100 m: (4, 0) ends at the rectangle's side, (6, 0) and (0, 3) lie beyond
        // it; a cell that only touches the side is neither here nor there, by a rounding.
        assert!(sight.enter_sq(cell(9, -7), SIZE, eye).unwrap() == 0.0);
        assert!(sight.enter_sq(cell(14, -7), SIZE, eye).is_some());
        assert_eq!(sight.enter_sq(cell(16, -7), SIZE, eye), None);
        assert!(sight.enter_sq(cell(10, -5), SIZE, eye).is_some());
        assert_eq!(sight.enter_sq(cell(10, -4), SIZE, eye), None);
        assert_eq!(sight.enter_sq(cell(-20, 40), SIZE, eye), None);
        // The view's look has no direction on the ground, but a footprint all the same.
        assert_eq!(
            ViewLook {
                forward: [0.0, -1.0, 0.0],
                fov_deg: 90.0,
                fov_y_deg: 60.0,
            }
            .heading(),
            None
        );
    }

    #[test]
    fn a_steep_look_leaves_the_footprint_its_picture_lands_on() {
        // 300 m up, 75 degrees down: the picture's top row lands 300 m ahead (45 degrees
        // down) and its bottom row 80 m behind the view (15 degrees past the vertical); the
        // point under the view lies within the footprint.
        let eye = [0.0, 300.0, 0.0];
        let sight = the_sight(pitched(75.0), eye, Some(0.0)).unwrap();
        assert_eq!(sight.form(), "footprint");
        let got = corners(&sight);
        assert_eq!(got.len(), 4, "{got:?}");
        let across = 300.0 * 1.5_f64.sqrt();
        let behind = 300.0 * (2.0 - 3.0_f64.sqrt());
        let (sin, cos) = deg_to_rad(75.0).psin_cos();
        let near = 300.0 / (sin + deg_to_rad(30.0).ptan() * cos);
        let mut expected = vec![
            [300.0, -across],
            [300.0, across],
            [-behind, -near],
            [-behind, near],
        ];
        expected.sort_by(|p, q| p[0].total_cmp(&q[0]).then(p[1].total_cmp(&q[1])));
        for (got, want) in got.iter().zip(&expected) {
            assert!(
                (got[0] - want[0]).abs() < 1e-6 && (got[1] - want[1]).abs() < 1e-6,
                "{got:?} {want:?}"
            );
        }
        // Cells of 100 m: the picture's centre (80 m ahead) and the ground behind the view
        // are met; 500 m to the side and 400 m ahead are not.
        assert!(sight.enter_sq(cell(0, 0), SIZE, eye).unwrap() == 0.0);
        assert!(sight.enter_sq(cell(-1, 0), SIZE, eye).is_some());
        assert!(sight.enter_sq(cell(2, 3), SIZE, eye).is_some());
        assert_eq!(sight.enter_sq(cell(0, 5), SIZE, eye), None);
        assert_eq!(sight.enter_sq(cell(4, 0), SIZE, eye), None);
        assert_eq!(sight.enter_sq(cell(-5, 0), SIZE, eye), None);
        // A resident cell stays in the footprint of a field of view 15 degrees wider.
        assert!(sight.keep_sq(cell(3, 4), SIZE, eye).is_some());
        assert_eq!(sight.enter_sq(cell(3, 4), SIZE, eye), None);

        // 45 degrees down, 90 across and 60 up: the footprint takes the horizon's side in
        // (the top row lands 1120 m ahead); its near side would lie 80 m ahead of the view
        // and is moved back to the view's point, 212 m to each side of it: the ground from
        // the point under the view on is taken in, and none behind it.
        let sight = the_sight(pitched(45.0), eye, Some(0.0)).unwrap();
        let got = corners(&sight);
        assert_eq!(got.len(), 4, "{got:?}");
        let near_half = 300.0 / 2.0_f64.sqrt();
        assert!(
            got.iter().any(|c| c[0] == 0.0 && close(c[1], -near_half)),
            "{got:?}"
        );
        assert!(
            got.iter().any(|c| c[0] == 0.0 && close(c[1], near_half)),
            "{got:?}"
        );
        assert!(
            got.iter().all(|c| c[0] >= 0.0 && c[0] <= 1_121.0),
            "{got:?}"
        );
        assert!(sight.enter_sq(cell(0, 0), SIZE, eye).unwrap() == 0.0);
        assert!(sight.enter_sq(cell(11, 0), SIZE, eye).is_some());
        assert_eq!(sight.enter_sq(cell(12, 0), SIZE, eye), None);
        assert_eq!(sight.enter_sq(cell(-2, 0), SIZE, eye), None);

        // 31 degrees down: the top row nearly takes the horizon, 17 km ahead; the footprint
        // is cut at the far distance, 2000 m from the view on the ground. Its corners lie
        // within the polygon of sixteen sides that reports that cut, and a cell of the
        // picture's ground beyond the far distance is not met.
        let sight = the_sight(pitched(31.0), eye, Some(0.0)).unwrap();
        assert_eq!(sight.form(), "footprint");
        let corners = sight.corners().unwrap();
        assert!(
            corners.iter().any(|corner| corner[0] > 1_400.0),
            "{corners:?}"
        );
        let (_, cos_half) = deg_to_rad(360.0 / 32.0).psin_cos();
        let cut = 2_000.0 / cos_half;
        for corner in corners {
            assert!(
                dot(*corner, *corner) <= cut * cut * (1.0 + 1e-12),
                "{corner:?}"
            );
        }
        assert!(sight.enter_sq(cell(19, 0), SIZE, eye).is_some());
        assert_eq!(sight.enter_sq(cell(21, 0), SIZE, eye), None);
        assert!(sight.enter_sq(cell(19, 2), SIZE, eye).is_some());
        assert_eq!(sight.enter_sq(cell(19, 10), SIZE, eye), None);
    }

    #[test]
    fn a_level_look_keeps_its_wedge_and_a_steep_one_without_ground_falls_back_to_it() {
        // 30 degrees down with 60 up the picture: the top row takes the horizon exactly.
        let eye = [0.0, 300.0, 0.0];
        for deg in [0.0, 20.0, 29.0, -10.0] {
            let sight = the_sight(pitched(deg), eye, Some(0.0)).unwrap();
            assert_eq!(sight.form(), "wedge", "{deg}");
            assert_eq!(sight.corners(), None);
        }
        // Steep, but the host said nothing of the ground, or the view is at the ground's
        // lowest height: the wedge, as before the footprint.
        for lowest in [None, Some(300.0), Some(400.0)] {
            let sight = the_sight(pitched(75.0), eye, lowest).unwrap();
            assert_eq!(sight.form(), "wedge", "{lowest:?}");
        }
        // Straight down with no ground under it: nothing, and the round alone.
        assert_eq!(the_sight([0.0, -1.0, 0.0], eye, None), None);
        assert_eq!(the_sight([0.0, -1.0, 0.0], eye, Some(300.0)), None);
        // The point under the view counts: half a metre above the lowest ground is a
        // footprint of half a metre's reach.
        let sight = the_sight(pitched(75.0), [0.0, 0.5, 0.0], Some(0.0)).unwrap();
        assert_eq!(sight.form(), "footprint");
        assert!(sight.corners().unwrap().iter().all(|c| dot(*c, *c) <= 1.0));
    }

    #[test]
    fn a_footprint_never_meets_from_a_hostile_place_and_never_panics() {
        let eye = [0.0, 300.0, 0.0];
        let sight = the_sight(pitched(75.0), eye, Some(0.0)).unwrap();
        for place in [
            [f64::NAN, 300.0, 0.0],
            [f64::INFINITY, 300.0, 0.0],
            [1e308, 300.0, -1e308],
            [0.0, 300.0, f64::NAN],
        ] {
            assert_eq!(sight.enter_sq(cell(0, 0), SIZE, place), None, "{place:?}");
            let _ = sight.enter_sq(cell(i32::MAX, i32::MIN), 16_384.0, place);
            let _ = sight.keep_sq(cell(0, 0), SIZE, place);
        }
        // Looks and grounds that are not whole give no footprint.
        for (forward, lowest) in [
            ([f64::NAN, -1.0, 0.0], Some(0.0)),
            ([0.0; 3], Some(0.0)),
            ([1.0, -1.0, 0.0], Some(f64::NAN)),
            ([1.0, -1.0, 0.0], Some(f64::INFINITY)),
            ([1.0, -1.0, 0.0], None),
        ] {
            let sight = Sight::of(
                &ViewLook {
                    forward,
                    fov_deg: 90.0,
                    fov_y_deg: 60.0,
                },
                [0.0, f64::NAN, 0.0],
                lowest,
                2_000.0,
                0.0,
            );
            assert!(
                !matches!(sight, Some(Sight::Footprint(_))),
                "{forward:?} {lowest:?}"
            );
        }
        for fov_y_deg in [0.0, 180.0, f64::NAN] {
            let look = ViewLook {
                forward: [1.0, -1.0, 0.0],
                fov_deg: 90.0,
                fov_y_deg,
            };
            let err = look.check().unwrap_err().to_string();
            assert!(err.contains("`fov_y_deg`"), "{err}");
            assert_eq!(
                Sight::of(&look, [0.0, 300.0, 0.0], Some(0.0), 2_000.0, 0.0),
                None
            );
        }
        // A view that is not a place gives no footprint either.
        assert_eq!(
            the_sight(pitched(75.0), [0.0, f64::NAN, 0.0], Some(0.0)).map(|s| s.form()),
            Some("wedge")
        );
    }
}
