//! The geometry of a prism ([`crate::ShapeKind::Prism`]): a simple polygon on the ground
//! plane with holes, what follows from it, and the surface it is drawn and met as.
//!
//! A ring is a closed line of `[x, z]` points in a frame's own axes; its last point joins its
//! first. **The outline runs counter-clockwise as the algebra counts it in (x, z)**: the
//! shoelace sum over its points is positive. (Seen from above, with z running away from the
//! viewer, such a ring is clockwise: the convention of the solids' outlines in the simulation
//! and of the geodata hulls.) A hole runs the other way round. Either way round the solid is
//! on the left of the way along a ring, so the outward normal of an edge `a -> b` is
//! `(b.z - a.z, 0, a.x - b.x)`. A ring given the other way round is read reversed
//! ([`counter_clockwise`], [`clockwise`]) and stored that way round
//! ([`crate::Shape::wind_rings`]): nothing is refused for its winding.
//!
//! Everything is `f64` with `+`, `-`, `*`, `/`, square roots and comparisons, in a fixed
//! order: deterministic on every platform, and never panicking. The work is bounded: a ring
//! holds at most [`crate::limits::PRISM_POINTS_MAX`] points, and the cap is cut in quadratic
//! work ([`triangulate`]).
//!
//! **Where the bottom is.** A prism stands on its entity's base: its floor at y = 0 of the
//! entity's own frame ([`Base::Flat`]). A prism on the terrain ([`Base::Terrain`], 2026-12-08)
//! has its walls taken down to the ground under each of their corners ([`bottoms`]) while its
//! roof stays where it is; the physics, the rays and the renderer read those corners from the
//! one function, [`crate::Shape::bottoms_on`].

use crate::limits::{
    PRISM_AREA_MIN_M2, PRISM_HOLES_MAX, PRISM_POINT_GAP_MIN_M, PRISM_POINTS_MAX, PRISM_POINTS_MIN,
    PRISM_POINTS_TOTAL_MAX, SHAPE_SIZE_MAX_M,
};
use serde::{Deserialize, Serialize};

/// A point of a ring on the ground plane: x and z, metres.
pub type Point = [f64; 2];

/// Where the bottom of a prism meets the ground (`shape.base`): on its entity's base, or on
/// the terrain under each of its corners ([`bottoms`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Base {
    /// The bottom is the entity's base: the floor lies at y = 0 of the entity's own frame.
    #[default]
    Flat,
    /// The bottom follows the ground under every corner of the outline and of its holes, and
    /// the roof stays at `height_m`: a building on a hillside neither floats over its low
    /// corner nor sinks at its high one. For a prism that stands still; a rigid body has a
    /// flat bottom.
    Terrain,
}

impl Base {
    /// Whether it is [`Base::Flat`], the default, which the document leaves out.
    pub fn is_flat(&self) -> bool {
        *self == Base::Flat
    }

    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            Base::Flat => "flat",
            Base::Terrain => "terrain",
        }
    }
}

/// The unit normal of the roof of a prism, and of its floor.
const UP: [f64; 3] = [0.0, 1.0, 0.0];
const DOWN: [f64; 3] = [0.0, -1.0, 0.0];

/// The points of `ring` as its edges: `(the edge's index, its first point, its second)`, the
/// edge from the last point to the first included. A ring of fewer than two points has none.
fn edges(ring: &[Point]) -> impl Iterator<Item = (usize, Point, Point)> + '_ {
    let n = ring.len();
    (0..n).filter(move |_| n >= 2).map(move |i| {
        let a = ring.get(i).copied().unwrap_or([0.0; 2]);
        let b = ring.get((i + 1) % n).copied().unwrap_or([0.0; 2]);
        (i, a, b)
    })
}

/// Twice the signed area of `ring` by the shoelace formula: positive when the ring runs
/// counter-clockwise in (x, z) as the algebra counts it, negative when it runs clockwise.
pub fn twice_signed_area(ring: &[Point]) -> f64 {
    edges(ring).map(|(_, a, b)| a[0] * b[1] - b[0] * a[1]).sum()
}

/// Whether `ring` runs clockwise ([`twice_signed_area`] below 0).
pub fn is_clockwise(ring: &[Point]) -> bool {
    twice_signed_area(ring) < 0.0
}

/// The ring, running counter-clockwise: reversed when it ran clockwise.
pub fn counter_clockwise(mut ring: Vec<Point>) -> Vec<Point> {
    if is_clockwise(&ring) {
        ring.reverse();
    }
    ring
}

/// The ring, running clockwise: reversed when it ran counter-clockwise.
pub fn clockwise(mut ring: Vec<Point>) -> Vec<Point> {
    if twice_signed_area(&ring) > 0.0 {
        ring.reverse();
    }
    ring
}

/// The area of `ring` in square metres, whichever way it runs; 0 for a ring that is not
/// finite.
pub fn area(ring: &[Point]) -> f64 {
    let twice = twice_signed_area(ring);
    if twice.is_finite() {
        twice.abs() / 2.0
    } else {
        0.0
    }
}

/// The rings of a prism from its outline and holes, each point `[x, z]` times `[sx, sz]`, and
/// the solid's area in square metres: the outline counter-clockwise, every hole clockwise
/// ([`counter_clockwise`], [`clockwise`]), as the simulation, the renderer and the physics
/// read them. A ring that is not finite is kept as it is: the document refuses one before.
pub fn rings_of(
    outline: &[Point],
    holes: &[Vec<Point>],
    scale: [f64; 2],
) -> (Vec<Vec<Point>>, f64) {
    let scaled = |ring: &[Point]| -> Vec<Point> {
        ring.iter()
            .map(|&[x, z]| [x * scale[0], z * scale[1]])
            .collect()
    };
    let outline = counter_clockwise(scaled(outline));
    let mut rings = vec![outline];
    rings.extend(holes.iter().map(|hole| clockwise(scaled(hole))));
    let area_m2 = match rings.split_first() {
        Some((outline, holes)) => area(outline) - holes.iter().map(|hole| area(hole)).sum::<f64>(),
        None => 0.0,
    };
    (rings, area_m2)
}

/// Whether `ring` is convex: it never turns the other way than it runs ([`concave_at`]). A
/// point on a straight edge is allowed. `false` for fewer than three points, for a ring that
/// is not finite, and for one of no area.
pub fn is_convex(ring: &[Point]) -> bool {
    ring.len() >= PRISM_POINTS_MIN && twice_signed_area(ring) != 0.0 && concave_at(ring).is_none()
}

/// The first point of `ring` where it is not convex ([`is_convex`]): the middle of the first
/// three consecutive points that turn the other way than the ring runs, within the tolerance
/// on a turn at its scale (a point on a straight edge turns no way). `None` for a convex ring.
/// A ring that is not finite names its first point.
pub fn concave_at(ring: &[Point]) -> Option<usize> {
    let n = ring.len();
    if n < PRISM_POINTS_MIN {
        return None;
    }
    let clockwise = is_clockwise(ring);
    let tolerance = turn_tolerance(scale_of(ring.iter().copied()));
    (0..n)
        .find(|&i| {
            let (a, b, c) = (ring.get(i), ring.get((i + 1) % n), ring.get((i + 2) % n));
            match (a, b, c) {
                (Some(a), Some(b), Some(c))
                    if a.iter().chain(b).chain(c).all(|v| v.is_finite()) =>
                {
                    let t = turn(*a, *b, *c);
                    if clockwise {
                        t > tolerance
                    } else {
                        t < -tolerance
                    }
                }
                _ => true,
            }
        })
        .map(|i| (i + 1) % n)
}

/// Twice the signed area of the triangle (`a`, `b`, `c`) in (x, z) as the algebra counts it:
/// positive when `c` lies to the left of the way from `a` to `b`.
fn turn(a: Point, b: Point, c: Point) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// The scale of the numbers of `rings`: their largest finite absolute coordinate, at least 1.
/// What the tolerances are relative to.
fn scale(rings: &[Vec<Point>]) -> f64 {
    scale_of(rings.iter().flatten().copied())
}

/// [`scale`] over single points.
fn scale_of(points: impl Iterator<Item = Point>) -> f64 {
    points
        .flatten()
        .filter(|v| v.is_finite())
        .fold(1.0, |s, v| s.max(v.abs()))
}

/// The tolerance on a turn at `scale` (a product of two differences): ten times what rounding
/// may move such a product.
fn turn_tolerance(scale: f64) -> f64 {
    1e-14 * scale * scale
}

/// The tolerance on a place at `scale`: a length.
fn place_tolerance(scale: f64) -> f64 {
    1e-7 * scale
}

/// The sign of a turn: -1, 0 (within the tolerance) or 1.
fn sign(value: f64, tolerance: f64) -> i32 {
    if value > tolerance {
        1
    } else if value < -tolerance {
        -1
    } else {
        0
    }
}

/// Whether the segments `a -> b` and `c -> d` share a point: they cross, an end of one lies
/// on the other, or they overlap along a line. `tolerance` is that on a turn at their scale;
/// ends this close to the other segment count as on it.
fn segments_meet(a: Point, b: Point, c: Point, d: Point, tolerance: f64) -> bool {
    let d1 = sign(turn(a, b, c), tolerance);
    let d2 = sign(turn(a, b, d), tolerance);
    let d3 = sign(turn(c, d, a), tolerance);
    let d4 = sign(turn(c, d, b), tolerance);
    if d1 * d2 > 0 || d3 * d4 > 0 {
        return false;
    }
    // (Nearly) one line: they meet only where their boxes overlap.
    let t = tolerance.sqrt();
    a[0].min(b[0]) <= c[0].max(d[0]) + t
        && c[0].min(d[0]) <= a[0].max(b[0]) + t
        && a[1].min(b[1]) <= c[1].max(d[1]) + t
        && c[1].min(d[1]) <= a[1].max(b[1]) + t
}

/// Whether an edge of `one` meets an edge of `other` ([`segments_meet`]), and the first pair
/// that does: `(the edge in one, the edge in other)`.
fn rings_touch(one: &[Point], other: &[Point], tolerance: f64) -> Option<(usize, usize)> {
    for (i, a, b) in edges(one) {
        for (j, c, d) in edges(other) {
            if segments_meet(a, b, c, d, tolerance) {
                return Some((i, j));
            }
        }
    }
    None
}

/// The point of the segment `a -> b` nearest to `p`; `None` for a point that is not finite.
fn closest_on_segment(a: Point, b: Point, p: Point) -> Option<Point> {
    if !a.iter().chain(&b).chain(&p).all(|v| v.is_finite()) {
        return None;
    }
    let (ex, ez) = (b[0] - a[0], b[1] - a[1]);
    let len2 = ex * ex + ez * ez;
    if len2 == 0.0 {
        return Some(a);
    }
    let t = (((p[0] - a[0]) * ex + (p[1] - a[1]) * ez) / len2).clamp(0.0, 1.0);
    Some([a[0] + ex * t, a[1] + ez * t])
}

/// The point of `ring`'s edges nearest to `p`, and its squared distance; `None` when no edge
/// gives a finite answer.
pub fn nearest_on_ring(ring: &[Point], p: Point) -> Option<(Point, f64)> {
    let mut best: Option<(Point, f64)> = None;
    for (_, a, b) in edges(ring) {
        let q = closest_on_segment(a, b, p)?;
        let (dx, dz) = (p[0] - q[0], p[1] - q[1]);
        let d2 = dx * dx + dz * dz;
        if best.as_ref().is_none_or(|(_, bd)| d2 < *bd) {
            best = Some((q, d2));
        }
    }
    best
}

/// [`nearest_on_ring`] over every ring of `rings`.
pub fn nearest_on_rings(rings: &[Vec<Point>], p: Point) -> Option<(Point, f64)> {
    nearest_on(rings, p).map(|(q, d2, _)| (q, d2))
}

/// The point of `rings`' edges nearest to `p`, its squared distance, and the outward unit
/// normal (x, z) of the edge it lies on, for `rings` as [`rings_of`] gives them (the solid on
/// the left of the way along a ring); `None` when no edge gives a finite answer.
pub fn nearest_edge(rings: &[Vec<Point>], p: Point) -> Option<(Point, f64, [f64; 2])> {
    nearest_on(rings, p)
}

fn nearest_on(rings: &[Vec<Point>], p: Point) -> Option<(Point, f64, [f64; 2])> {
    let mut best: Option<(Point, f64, [f64; 2])> = None;
    for ring in rings {
        for (_, a, b) in edges(ring) {
            let q = closest_on_segment(a, b, p)?;
            let (dx, dz) = (p[0] - q[0], p[1] - q[1]);
            let d2 = dx * dx + dz * dz;
            if best.as_ref().is_none_or(|(_, bd, _)| d2 < *bd) {
                let (ex, ez) = (b[0] - a[0], b[1] - a[1]);
                let length = (ex * ex + ez * ez).sqrt();
                // The solid is on the left of the way: the right-hand normal points out.
                let outward = if length > 0.0 {
                    [ez / length, -ex / length]
                } else {
                    [1.0, 0.0]
                };
                best = Some((q, d2, outward));
            }
        }
    }
    best
}

/// Whether `p` lies strictly inside `ring` (the even-odd rule), not on its edge. `tolerance`
/// is that on a place: a point this close to an edge is on it.
fn strictly_inside(ring: &[Point], p: Point, tolerance: f64) -> bool {
    if ring.len() < 3 {
        return false;
    }
    if let Some((_, d2)) = nearest_on_ring(ring, p)
        && d2 <= tolerance * tolerance
    {
        return false;
    }
    // The crossings of a ray towards +x: an odd number means inside.
    let mut inside = false;
    for (_, a, b) in edges(ring) {
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
            if x.is_finite() && p[0] < x {
                inside = !inside;
            }
        }
    }
    inside
}

/// Whether `p` lies in the solid of `rings`: inside the first ring (the outline) and not
/// strictly inside any other (a hole). A point on an edge counts as in the solid: it is on a
/// wall. A `rings` with fewer than three points in its outline, or a point or a ring that is
/// not finite, holds nothing.
pub fn contains(rings: &[Vec<Point>], p: Point) -> bool {
    if !p.iter().all(|v| v.is_finite()) {
        return false;
    }
    let (Some(outline), holes) = (rings.first(), rings.get(1..).unwrap_or(&[])) else {
        return false;
    };
    let tolerance = place_tolerance(scale(rings));
    // Strictly inside the outline, or on one of its edges.
    let in_outline = strictly_inside(outline, p, tolerance)
        || nearest_on_ring(outline, p).is_some_and(|(_, d2)| d2 <= tolerance * tolerance);
    in_outline && !holes.iter().any(|hole| strictly_inside(hole, p, tolerance))
}

/// The smallest box around every point of `rings`, `(min [x, z], max [x, z])`; `None` when
/// there is no finite point.
pub fn bounds(rings: &[Vec<Point>]) -> Option<(Point, Point)> {
    let mut out: Option<(Point, Point)> = None;
    for p in rings.iter().flatten() {
        if !p.iter().all(|v| v.is_finite()) {
            continue;
        }
        out = Some(match out {
            Some((lo, hi)) => (
                [lo[0].min(p[0]), lo[1].min(p[1])],
                [hi[0].max(p[0]), hi[1].max(p[1])],
            ),
            None => (*p, *p),
        });
    }
    out
}

/// What is wrong with a prism's outline or one of its holes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// Too few or too many points, or too many holes.
    Points,
    /// A coordinate that is not finite or out of range.
    Coordinate,
    /// Two consecutive points too close (the last and the first included).
    Gap,
    /// An edge meets another edge of the same ring it does not share a point with.
    Crosses,
    /// Too small an area.
    Area,
    /// A point of a hole outside the outline, or on its edge.
    Outside,
    /// An edge of a hole meets an edge of the outline or of another hole.
    Touches,
    /// A hole lies inside another hole, or holds it.
    Overlaps,
}

impl Reason {
    /// The name of the reason, as a count is keyed by it.
    pub fn key(self) -> &'static str {
        match self {
            Reason::Points => "points",
            Reason::Coordinate => "coordinate",
            Reason::Gap => "gap",
            Reason::Crosses => "crosses",
            Reason::Area => "area",
            Reason::Outside => "outside",
            Reason::Touches => "touches",
            Reason::Overlaps => "overlaps",
        }
    }
}

/// Why a prism's rings are refused: what is wrong, where, and what is allowed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    /// The hole the fault is in; `None` for the outline.
    pub ring: Option<usize>,
    /// The fault is with the list of holes as a whole (how many, or how many points all
    /// together), not with one ring.
    pub holes: bool,
    /// The point the fault is at; `None` when no one point is to blame.
    pub point: Option<usize>,
    /// What is wrong.
    pub reason: Reason,
    /// The offending value, as text.
    pub value: String,
    /// What is allowed, phrased as the end of a sentence.
    pub expected: String,
}

impl Fault {
    fn new(
        ring: Option<usize>,
        point: Option<usize>,
        reason: Reason,
        value: impl std::fmt::Display,
        expected: impl Into<String>,
    ) -> Fault {
        Fault {
            ring,
            holes: false,
            point,
            reason,
            value: value.to_string(),
            expected: expected.into(),
        }
    }

    /// The field the fault is in, as an error names it, without the component's prefix:
    /// `outline`, `outline[3]`, `holes`, `holes[1]`, `holes[1][2]`.
    pub fn field(&self) -> String {
        if self.holes {
            return "holes".to_owned();
        }
        match (self.ring, self.point) {
            (None, None) => "outline".to_owned(),
            (None, Some(p)) => format!("outline[{p}]"),
            (Some(h), None) => format!("holes[{h}]"),
            (Some(h), Some(p)) => format!("holes[{h}][{p}]"),
        }
    }
}

/// The name of a ring in a sentence: `outline` or `holes[1]`.
fn named(ring: Option<usize>) -> String {
    match ring {
        None => "outline".to_owned(),
        Some(h) => format!("holes[{h}]"),
    }
}

/// Whether `ring` is a usable ring of a prism: 3 to [`PRISM_POINTS_MAX`] finite points within
/// ±[`SHAPE_SIZE_MAX_M`], consecutive points at least [`PRISM_POINT_GAP_MIN_M`] apart (the last
/// and the first included), no edge meeting another it does not share a point with, and an
/// area of at least [`PRISM_AREA_MIN_M2`].
fn check_ring(ring: &[Point], which: Option<usize>) -> Result<(), Fault> {
    let n = ring.len();
    if !(PRISM_POINTS_MIN..=PRISM_POINTS_MAX).contains(&n) {
        return Err(Fault::new(
            which,
            None,
            Reason::Points,
            format!("{n} points"),
            format!(
                "a prism's {} has {PRISM_POINTS_MIN} to {PRISM_POINTS_MAX} points",
                named(which)
            ),
        ));
    }
    for (i, point) in ring.iter().enumerate() {
        for (axis, v) in [("x", point[0]), ("z", point[1])] {
            if !v.is_finite() || v.abs() > SHAPE_SIZE_MAX_M {
                return Err(Fault::new(
                    which,
                    Some(i),
                    Reason::Coordinate,
                    format!("[{}, {}]", point[0], point[1]),
                    format!(
                        "every point of a prism's {} is two finite numbers from \
                         -{SHAPE_SIZE_MAX_M} to {SHAPE_SIZE_MAX_M} (x and z, metres in the \
                         entity's own frame); point {i} has {axis} = {v}",
                        named(which)
                    ),
                ));
            }
        }
    }
    let tolerance = turn_tolerance(scale_of(ring.iter().copied()));
    for (i, a, b) in edges(ring) {
        let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
        let gap = (dx * dx + dz * dz).sqrt();
        if gap.is_nan() || gap < PRISM_POINT_GAP_MIN_M {
            return Err(Fault::new(
                which,
                Some((i + 1) % n),
                Reason::Gap,
                format!(
                    "{:.2} m from the point before it",
                    if gap.is_finite() { gap } else { 0.0 }
                ),
                format!(
                    "consecutive points of a prism's {} (the last and the first included) are \
                     at least {PRISM_POINT_GAP_MIN_M} m apart",
                    named(which)
                ),
            ));
        }
    }
    for (i, a, b) in edges(ring) {
        for (j, c, d) in edges(ring).skip(i + 2) {
            // The last edge meets the first at a point they share: not a crossing.
            if i == 0 && j + 1 == n {
                continue;
            }
            if segments_meet(a, b, c, d, tolerance) {
                return Err(Fault::new(
                    which,
                    Some(j),
                    Reason::Crosses,
                    format!(
                        "its edge {i} (point {i} to point {}) meets its edge {j}",
                        (i + 1) % n
                    ),
                    format!(
                        "the edges of a prism's {} do not cross or touch: the edge from point \
                         {i} to point {} and the edge from point {j} to point {} share a place; \
                         move the points apart",
                        named(which),
                        (i + 1) % n,
                        (j + 1) % n
                    ),
                ));
            }
        }
    }
    let area = area(ring);
    if area.is_nan() || area < PRISM_AREA_MIN_M2 {
        return Err(Fault::new(
            which,
            None,
            Reason::Area,
            format!("{area} m2"),
            format!(
                "a prism's {} encloses at least {PRISM_AREA_MIN_M2} m2",
                named(which)
            ),
        ));
    }
    Ok(())
}

/// Whether `outline` with `holes` is a prism's rings: every ring as [`check_ring`] accepts
/// it, at most [`PRISM_HOLES_MAX`] holes with at most [`PRISM_POINTS_TOTAL_MAX`] points all
/// together, every point of a hole strictly inside the outline, no edge of a hole meeting an
/// edge of the outline or of another hole, and no hole inside another.
pub fn check(outline: &[Point], holes: &[Vec<Point>]) -> Result<(), Fault> {
    check_ring(outline, None)?;
    if holes.len() > PRISM_HOLES_MAX {
        return Err(Fault {
            holes: true,
            ..Fault::new(
                None,
                None,
                Reason::Points,
                format!("{} holes", holes.len()),
                format!("a prism has at most {PRISM_HOLES_MAX} holes"),
            )
        });
    }
    let total = outline.len() + holes.iter().map(Vec::len).sum::<usize>();
    if total > PRISM_POINTS_TOTAL_MAX {
        return Err(Fault {
            holes: true,
            ..Fault::new(
                None,
                None,
                Reason::Points,
                format!("{total} points in the outline and its holes"),
                format!(
                    "a prism's outline and holes hold at most {PRISM_POINTS_TOTAL_MAX} points \
                     together"
                ),
            )
        });
    }
    let all = || outline.iter().chain(holes.iter().flatten()).copied();
    let tolerance = turn_tolerance(scale_of(all()));
    let place = place_tolerance(scale_of(all()));
    for (h, hole) in holes.iter().enumerate() {
        check_ring(hole, Some(h))?;
        for (j, &p) in hole.iter().enumerate() {
            if !strictly_inside(outline, p, place) {
                return Err(Fault::new(
                    Some(h),
                    Some(j),
                    Reason::Outside,
                    format!("[{}, {}]", p[0], p[1]),
                    format!(
                        "every point of a prism's holes[{h}] lies inside the outline, not on \
                         its edge; point {j} is outside"
                    ),
                ));
            }
        }
        if let Some((i, j)) = rings_touch(hole, outline, tolerance) {
            return Err(Fault::new(
                Some(h),
                Some(i),
                Reason::Touches,
                format!("edge {i} of holes[{h}] meets edge {j} of the outline"),
                format!(
                    "no edge of a prism's holes[{h}] touches the outline: a wall at least \
                     {PRISM_POINT_GAP_MIN_M} m thick separates them"
                ),
            ));
        }
        for (k, other) in holes.iter().enumerate().take(h) {
            if let Some((i, j)) = rings_touch(hole, other, tolerance) {
                return Err(Fault::new(
                    Some(h),
                    Some(i),
                    Reason::Touches,
                    format!("edge {i} of holes[{h}] meets edge {j} of holes[{k}]"),
                    format!(
                        "no edge of a prism's holes[{h}] touches holes[{k}]: a wall at least \
                         {PRISM_POINT_GAP_MIN_M} m thick separates them"
                    ),
                ));
            }
            if hole.iter().any(|&p| strictly_inside(other, p, place))
                || other.iter().any(|&p| strictly_inside(hole, p, place))
            {
                return Err(Fault::new(
                    Some(h),
                    None,
                    Reason::Overlaps,
                    format!("inside holes[{k}] or holding it"),
                    format!(
                        "the holes of a prism lie apart: holes[{h}] does not lie inside \
                         holes[{k}] and holds it not"
                    ),
                ));
            }
        }
    }
    Ok(())
}

/// Where the edge `a -> b` is at `x`: its z, exactly a vertex's own when `x` is an end of the
/// edge (so two slabs sharing that end agree to the bit).
fn z_at(a: Point, b: Point, x: f64) -> f64 {
    if x == a[0] {
        a[1]
    } else if x == b[0] {
        b[1]
    } else {
        a[1] + (b[1] - a[1]) * (x - a[0]) / (b[0] - a[0])
    }
}

/// The cap of the prism `rings` cut into triangles, each counter-clockwise in (x, z) as the
/// algebra counts it and with an area, whatever way round the rings run. The rings are cut
/// into slabs by a vertical line through every point, and within a slab the line meets each
/// ring edge at most once: the crossings, sorted by z, come in pairs (the even-odd rule) that
/// bound trapezoids, each with a ring edge below and one above. Every point of a ring that
/// lies on a trapezoid's side is a corner of it, so neighbouring trapezoids share their whole
/// side and the surface closes to the bit. `n + 2 h - 2` triangles at least for `n` points
/// and `h` holes, more where the slabs cut through. `Err`, with the sentence, for rings
/// without an outline or with a point that is not finite.
pub fn triangulate(rings: &[Vec<Point>]) -> Result<Vec<[Point; 3]>, String> {
    if rings.iter().flatten().flatten().any(|v| !v.is_finite()) {
        return Err("a prism's points must be finite numbers".to_owned());
    }
    if rings.first().is_none_or(|outline| outline.len() < 3) {
        return Err("a prism's outline needs at least three points".to_owned());
    }
    let points: Vec<Point> = rings.iter().flatten().copied().collect();
    let edges: Vec<(Point, Point)> = rings
        .iter()
        .flat_map(|ring| edges(ring).map(|(_, a, b)| (a, b)))
        .collect();
    // The slabs: one per distinct x of a point, in order.
    let mut xs: Vec<f64> = points.iter().map(|p| p[0]).collect();
    xs.sort_by(f64::total_cmp);
    xs.dedup();
    let tolerance = turn_tolerance(scale(rings));
    let mut triangles: Vec<[Point; 3]> = Vec::new();
    // Consecutive pairs, overlapping: one slab from each x to the next.
    for window in xs.windows(2) {
        let (Some(&xl), Some(&xr)) = (window.first(), window.get(1)) else {
            continue;
        };
        let xm = xl + (xr - xl) / 2.0;
        // A slab too narrow to split in floating point, or one of numbers that are not
        // finite, holds no area.
        if !((xl < xm) && (xm < xr)) {
            continue;
        }
        let mut crossings: Vec<(f64, usize)> = edges
            .iter()
            .enumerate()
            .filter_map(|(e, (a, b))| {
                if a[0].min(b[0]) < xm && xm < a[0].max(b[0]) {
                    Some((z_at(*a, *b, xm), e))
                } else {
                    None
                }
            })
            .collect();
        crossings.sort_by(|p, q| p.0.total_cmp(&q.0).then(p.1.cmp(&q.1)));
        for pair in crossings.as_chunks::<2>().0 {
            let [(_, low), (_, high)] = *pair;
            let Some((below, above)) = edges.get(low).zip(edges.get(high)) else {
                continue;
            };
            let (lo_l, lo_r) = (z_at(below.0, below.1, xl), z_at(below.0, below.1, xr));
            let (hi_l, hi_r) = (z_at(above.0, above.1, xl), z_at(above.0, above.1, xr));
            // The trapezoid's corners, counter-clockwise in (x, z): along the lower edge to
            // the right, up the right side, back along the upper edge, down the left side;
            // the ring's points on a side are corners too.
            let side = |x: f64, from: f64, to: f64| -> Vec<f64> {
                let mut zs: Vec<f64> = points
                    .iter()
                    .filter(|p| p[0] == x && from < p[1] && p[1] < to)
                    .map(|p| p[1])
                    .collect();
                zs.sort_by(f64::total_cmp);
                zs
            };
            // The two sides, each from its bottom corner up, with the ring's points on it
            // in between; the sweep takes the corners in order of their z, the left ones
            // first where two share one, and cuts a triangle at every change of side.
            let left: Vec<Point> = std::iter::once([xl, lo_l])
                .chain(side(xl, lo_l, hi_l).into_iter().map(|z| [xl, z]))
                .chain(std::iter::once([xl, hi_l]))
                .collect();
            let right: Vec<Point> = std::iter::once([xr, lo_r])
                .chain(side(xr, lo_r, hi_r).into_iter().map(|z| [xr, z]))
                .chain(std::iter::once([xr, hi_r]))
                .collect();
            // The two sides close like a zip, in order of z: each corner taken cuts the
            // triangle between it and the two corners taken last, one of each side.
            let mut i = 0usize;
            let mut j = 0usize;
            let cut = |a: Point, b: Point, c: Point, out: &mut Vec<[Point; 3]>| {
                let t = turn(a, b, c);
                if t > tolerance {
                    out.push([a, b, c]);
                } else if t < -tolerance {
                    out.push([a, c, b]);
                }
            };
            while i + 1 < left.len() || j + 1 < right.len() {
                let take_left = match (left.get(i + 1), right.get(j + 1)) {
                    (Some(next_left), Some(next_right)) => next_left[1] <= next_right[1],
                    (Some(_), None) => true,
                    (None, Some(_)) => false,
                    (None, None) => break,
                };
                if take_left {
                    i += 1;
                    if let (Some(a), Some(c)) = (left.get(i - 1), left.get(i))
                        && let Some(b) = right.get(j)
                    {
                        cut(*a, *b, *c, &mut triangles);
                    }
                } else {
                    j += 1;
                    if let (Some(b), Some(c)) = (right.get(j - 1), right.get(j))
                        && let Some(a) = left.get(i)
                    {
                        cut(*a, *b, *c, &mut triangles);
                    }
                }
            }
        }
    }
    Ok(triangles)
}

/// The shape of the bottom of a prism: a height under every point of every ring
/// ([`bottoms`]).
pub type Bottoms = Vec<Vec<f64>>;

/// The height of the bottom of a prism under every point of its `rings` ([`rings_of`] gives
/// them), in the entity's own frame (its base at y = 0): empty for [`Base::Flat`], whose floor
/// is the base. For [`Base::Terrain`], what `ground` says under each corner: the ground there
/// as a height in that frame, or `None` where there is none (such a corner stands on the
/// base, as the prism were flat there). The bottom never rises above the roof: a corner whose
/// ground is above `height_m` is buried to the roof, and its wall is left out.
pub fn bottoms(
    rings: &[Vec<Point>],
    base: Base,
    height_m: f64,
    ground: &mut dyn FnMut(Point) -> Option<f64>,
) -> Bottoms {
    if base == Base::Flat {
        return Vec::new();
    }
    rings
        .iter()
        .map(|ring| {
            ring.iter()
                .map(|&p| ground(p).unwrap_or(0.0).min(height_m))
                .collect()
        })
        .collect()
}

/// The height of the bottom under point `i` of ring `r` ([`Bottoms`]): 0 for a prism on its
/// base, whose bottoms are empty. `Err`, with the sentence, for bottoms that do not fit the
/// rings or hold a number that is not finite.
fn under(bottoms: &[Vec<f64>], r: usize, i: usize) -> Result<f64, String> {
    if bottoms.is_empty() {
        return Ok(0.0);
    }
    match bottoms.get(r).and_then(|under| under.get(i)) {
        Some(height) if height.is_finite() => Ok(*height),
        Some(_) => Err(format!(
            "the bottom of a prism is not a finite number under point {i} of its ring {r}"
        )),
        None => Err(format!(
            "the bottom of a prism has no height under point {i} of its ring {r}: it needs one \
             a corner of every ring"
        )),
    }
}

/// The surface of a prism as triangles in its own frame (its base at y = 0): the roof and the
/// floor over the cap's triangles, and a wall per edge of every ring. Normals are unit
/// length and point out of the solid; triangles are counter-clockwise seen from outside.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PrismMesh {
    /// Vertex positions, metres.
    pub positions: Vec<[f64; 3]>,
    /// Unit vertex normals, one per position.
    pub normals: Vec<[f64; 3]>,
    /// Three indices per triangle, counter-clockwise seen from outside.
    pub indices: Vec<u32>,
}

impl PrismMesh {
    /// How many triangles the mesh holds.
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    fn vertex(&mut self, position: [f64; 3], normal: [f64; 3]) -> Result<u32, String> {
        if !position.iter().all(|v| v.is_finite()) {
            return Err(format!(
                "a prism's surface has a vertex that is not finite ({position:?})"
            ));
        }
        let index = u32::try_from(self.positions.len())
            .map_err(|_| "a prism has too many vertices".to_owned())?;
        self.positions.push(position);
        self.normals.push(normal);
        Ok(index)
    }

    fn triangle(&mut self, a: u32, b: u32, c: u32) {
        self.indices.extend([a, b, c]);
    }

    /// The surface of the prism of `rings` (as [`rings_of`] gives them, [`check`] having
    /// accepted them) `height_m` high, on its base: the roof at y = `height_m` and the floor
    /// at y = 0 over [`triangulate`]'s triangles, and a wall per edge with its outward normal.
    /// The walls' corners are shared by two triangles each; the roof's and the floor's are not
    /// (their normals are flat). `Err`, with the sentence, for a height that is not above 0 or
    /// a cap that is not finite.
    pub fn build(rings: &[Vec<Point>], height_m: f64) -> Result<PrismMesh, String> {
        Self::make(rings, height_m, &[], true)
    }

    /// The walls and the roof of the prism of `rings`, `height_m` high ([`PrismMesh::build`]
    /// without its floor): what is drawn, as the floor is under the ground the prism stands
    /// on. `Err`, with the sentence, as `build`'s.
    pub fn build_surface(rings: &[Vec<Point>], height_m: f64) -> Result<PrismMesh, String> {
        Self::make(rings, height_m, &[], false)
    }

    /// [`PrismMesh::build`] of a prism on the terrain: its walls and its floor taken down to
    /// the heights of [`bottoms`] under each corner ([`Base::Terrain`]), its roof where it
    /// is. A wall's end whose bottom is at the roof is buried: that triangle is left out.
    /// Empty bottoms are a prism on its base. `Err`, with the sentence, as `build`'s, and for
    /// bottoms that do not fit the rings.
    pub fn build_on(
        rings: &[Vec<Point>],
        height_m: f64,
        bottoms: &[Vec<f64>],
    ) -> Result<PrismMesh, String> {
        Self::make(rings, height_m, bottoms, true)
    }

    /// [`PrismMesh::build_surface`] of a prism on the terrain, as [`PrismMesh::build_on`]
    /// is [`PrismMesh::build`].
    pub fn build_surface_on(
        rings: &[Vec<Point>],
        height_m: f64,
        bottoms: &[Vec<f64>],
    ) -> Result<PrismMesh, String> {
        Self::make(rings, height_m, bottoms, false)
    }

    fn make(
        rings: &[Vec<Point>],
        height_m: f64,
        bottoms: &[Vec<f64>],
        floor: bool,
    ) -> Result<PrismMesh, String> {
        if !(height_m.is_finite() && height_m > 0.0) {
            return Err(format!(
                "a prism {height_m} m high: the height must be a finite number above 0"
            ));
        }
        if !bottoms.is_empty()
            && (bottoms.len() != rings.len()
                || rings
                    .iter()
                    .zip(bottoms)
                    .any(|(ring, under)| ring.len() != under.len()))
        {
            return Err(
                "the bottom of a prism has a height a corner of every ring, no more and no \
                 fewer"
                    .to_owned(),
            );
        }
        // The bottom under ring `r`, point `i`, never above the roof.
        let low = |r: usize, i: usize| under(bottoms, r, i).map(|y| y.min(height_m));
        let cap = triangulate(rings)?;
        // A prism on the terrain: where each corner of the cap is among the rings' points,
        // by the bits of its place, so that the floor finds the bottom under it.
        let mut corners: std::collections::BTreeMap<[u64; 2], (usize, usize)> =
            std::collections::BTreeMap::new();
        if !bottoms.is_empty() {
            for (r, ring) in rings.iter().enumerate() {
                for (i, p) in ring.iter().enumerate() {
                    corners
                        .entry([p[0].to_bits(), p[1].to_bits()])
                        .or_insert((r, i));
                }
            }
        }
        let floor_at = |p: &Point| -> Result<f64, String> {
            match corners.get(&[p[0].to_bits(), p[1].to_bits()]) {
                Some(&(r, i)) => low(r, i),
                None if bottoms.is_empty() => Ok(0.0),
                None => Err("a corner of a prism's floor is no corner of its rings".to_owned()),
            }
        };
        let mut mesh = PrismMesh::default();
        for [a, b, c] in &cap {
            // Counter-clockwise in (x, z) faces down: the roof takes the triangle reversed.
            let up = UP;
            let down = DOWN;
            let (ra, rb, rc) = (
                mesh.vertex([a[0], height_m, a[1]], up)?,
                mesh.vertex([b[0], height_m, b[1]], up)?,
                mesh.vertex([c[0], height_m, c[1]], up)?,
            );
            mesh.triangle(ra, rc, rb);
            if floor {
                // The floor is at the bottom under each corner: the ground's heights for a
                // prism on the terrain, the base for one on its base.
                let (fa, fb, fc) = (
                    mesh.vertex([a[0], floor_at(a)?, a[1]], down)?,
                    mesh.vertex([b[0], floor_at(b)?, b[1]], down)?,
                    mesh.vertex([c[0], floor_at(c)?, c[1]], down)?,
                );
                mesh.triangle(fa, fb, fc);
            }
        }
        for (r, ring) in rings.iter().enumerate() {
            for (i, a, b) in edges(ring) {
                let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
                let length = (dx * dx + dz * dz).sqrt();
                if !(length.is_finite() && length > 0.0) {
                    continue;
                }
                // The solid is on the left of the way: the right-hand normal points out. A
                // wall is vertical, so its normal is the same wherever its bottom is.
                let normal = [dz / length, 0.0, -dx / length];
                let (low_a, low_b) = (low(r, i)?, low(r, (i + 1) % ring.len().max(1))?);
                let a0 = mesh.vertex([a[0], low_a, a[1]], normal)?;
                let b0 = mesh.vertex([b[0], low_b, b[1]], normal)?;
                let a1 = mesh.vertex([a[0], height_m, a[1]], normal)?;
                let b1 = mesh.vertex([b[0], height_m, b[1]], normal)?;
                // (a0, b1, b0) and (a0, a1, b1); an end whose bottom is at the roof makes
                // one of the two a line, and both ends buried make the whole wall one.
                let (live_a, live_b) = (low_a < height_m, low_b < height_m);
                if live_b {
                    mesh.triangle(a0, b1, b0);
                }
                if live_a {
                    mesh.triangle(a0, a1, b1);
                }
            }
        }
        Ok(mesh)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    /// An L: 6 by 2 along x, 2 by 6 along z, counter-clockwise in (x, z).
    fn ell() -> Vec<Point> {
        vec![
            [0.0, 0.0],
            [6.0, 0.0],
            [6.0, 2.0],
            [2.0, 2.0],
            [2.0, 6.0],
            [0.0, 6.0],
        ]
    }

    /// A square of 4 by 4 with a hole of 1 by 1 in its middle.
    fn courtyard() -> Vec<Vec<Point>> {
        rings_of(
            &[[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]],
            &[vec![[1.5, 1.5], [2.5, 1.5], [2.5, 2.5], [1.5, 2.5]]],
            [1.0, 1.0],
        )
        .0
    }

    fn area_of(triangles: &[[Point; 3]]) -> f64 {
        triangles
            .iter()
            .map(|[a, b, c]| turn(*a, *b, *c) / 2.0)
            .sum()
    }

    #[test]
    fn a_ring_s_winding_is_read_and_turned() {
        let ring = ell();
        assert!(
            !is_clockwise(&ring),
            "counter-clockwise as the algebra counts it"
        );
        let mut back = ring.clone();
        back.reverse();
        assert!(is_clockwise(&back));
        assert_eq!(counter_clockwise(back.clone()), ring);
        assert_eq!(clockwise(ring.clone()), back);
        assert!(close(area(&ring), 20.0));
        assert_eq!(twice_signed_area(&[]), 0.0);
    }

    #[test]
    fn a_point_is_in_the_solid_between_the_outline_and_its_holes() {
        let rings = courtyard();
        assert!(contains(&rings, [0.5, 0.5]), "in the wall");
        assert!(!contains(&rings, [2.0, 2.0]), "in the courtyard");
        assert!(contains(&rings, [1.5, 2.0]), "on the courtyard's wall");
        assert!(!contains(&rings, [4.5, 2.0]), "outside");
        assert!(contains(&rings, [4.0, 2.0]), "on the outer wall");
        assert!(!contains(&rings, [f64::NAN, 0.0]));
        let (lo, hi) = bounds(&rings).expect("finite points");
        assert_eq!((lo, hi), ([0.0, 0.0], [4.0, 4.0]));
        let (q, d2) = nearest_on_rings(&rings, [2.0, 2.0]).expect("a nearest point");
        assert!(close(d2, 0.25), "{q:?}");
        let (_, _, outward) = nearest_edge(&rings, [2.0, 2.0]).expect("an edge");
        // The courtyard's wall faces into it: towards -z from the hole's first edge.
        assert_eq!(outward, [0.0, -1.0]);
        let (_, _, outward) = nearest_edge(&rings, [4.5, 2.0]).expect("an edge");
        assert_eq!(outward, [1.0, 0.0], "the outline's right wall faces +x");
        assert!(nearest_on_ring(&[], [0.0, 0.0]).is_none());
        assert!(!contains(&[], [0.0, 0.0]));
    }

    #[test]
    fn the_check_names_what_is_wrong_with_a_ring() {
        assert!(check(&ell(), &[]).is_ok());
        assert!(check(&courtyard()[0], &courtyard()[1..]).is_ok());
        let two = check(&[[0.0, 0.0], [1.0, 0.0]], &[]).unwrap_err();
        assert_eq!(
            (two.reason, two.field().as_str()),
            (Reason::Points, "outline")
        );
        assert!(two.expected.contains("3 to 256"));
        let far = check(&[[0.0, 0.0], [20_000.0, 0.0], [0.0, 1.0]], &[]).unwrap_err();
        assert_eq!(
            (far.reason, far.field().as_str()),
            (Reason::Coordinate, "outline[1]")
        );
        let nan = check(&[[0.0, 0.0], [1.0, f64::NAN], [0.0, 1.0]], &[]).unwrap_err();
        assert_eq!(nan.reason, Reason::Coordinate);
        let gap = check(&[[0.0, 0.0], [1.0, 0.0], [1.005, 0.0], [0.0, 1.0]], &[]).unwrap_err();
        assert_eq!(
            (gap.reason, gap.field().as_str()),
            (Reason::Gap, "outline[2]")
        );
        let closed = check(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 0.005]], &[]).unwrap_err();
        assert_eq!(
            (closed.reason, closed.field().as_str()),
            (Reason::Gap, "outline[0]")
        );
        // A bow tie: the edge from point 0 to point 1 crosses the edge from point 2 to point 3.
        let tie = check(&[[0.0, 0.0], [2.0, 1.0], [0.0, 1.0], [2.0, 0.0]], &[]).unwrap_err();
        assert_eq!(tie.reason, Reason::Crosses);
        assert!(
            tie.expected
                .contains("edge from point 0 to point 1 and the edge from point 2 to point 3"),
            "{}",
            tie.expected
        );
        // A vertex on another edge: a zero-width wall.
        let spike = check(&[[0.0, 0.0], [2.0, 0.0], [1.0, 0.0], [0.0, 1.0]], &[]).unwrap_err();
        assert_eq!(spike.reason, Reason::Crosses);
        let sliver = check(&[[0.0, 0.0], [1.0, 0.0], [0.5, 0.005]], &[]).unwrap_err();
        assert_eq!(sliver.reason, Reason::Area);
        let many: Vec<Point> = (0..257).map(|i| [i as f64 * 0.1, 0.0]).collect();
        assert_eq!(check(&many, &[]).unwrap_err().reason, Reason::Points);
    }

    #[test]
    fn the_check_names_what_is_wrong_with_a_hole() {
        let square = [[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]];
        let outside = check(&square, &[vec![[3.0, 3.0], [5.0, 3.0], [5.0, 5.0]]]).unwrap_err();
        assert_eq!(
            (outside.reason, outside.field().as_str()),
            (Reason::Outside, "holes[0][1]")
        );
        // On the outline's edge: outside too.
        let on = check(&square, &[vec![[1.0, 4.0], [2.0, 3.0], [2.0, 4.5]]]).unwrap_err();
        assert_eq!(on.reason, Reason::Outside);
        // A concave outline: an edge of the hole crosses its notch without a point outside.
        let notch = [
            [0.0, 0.0],
            [6.0, 0.0],
            [6.0, 6.0],
            [4.0, 6.0],
            [4.0, 2.0],
            [2.0, 2.0],
            [2.0, 6.0],
            [0.0, 6.0],
        ];
        let touching = check(&notch, &[vec![[1.0, 3.0], [5.0, 3.0], [5.0, 4.0]]]).unwrap_err();
        assert_eq!((touching.reason, touching.ring), (Reason::Touches, Some(0)));
        // One hole inside another.
        let overlaps = check(
            &square,
            &[
                vec![[1.0, 1.0], [3.0, 1.0], [3.0, 3.0], [1.0, 3.0]],
                vec![[1.5, 1.5], [2.5, 1.5], [2.5, 2.5], [1.5, 2.5]],
            ],
        )
        .unwrap_err();
        assert_eq!(
            (overlaps.reason, overlaps.ring),
            (Reason::Overlaps, Some(1))
        );
        assert!(
            overlaps.expected.contains("holes[0]"),
            "{}",
            overlaps.expected
        );
        let held = check(
            &square,
            &[
                vec![[1.5, 1.5], [2.5, 1.5], [2.5, 2.5], [1.5, 2.5]],
                vec![[0.5, 0.5], [3.5, 0.5], [3.5, 3.5], [0.5, 3.5]],
            ],
        )
        .unwrap_err();
        assert_eq!((held.reason, held.ring), (Reason::Overlaps, Some(1)));
        // A corner of one hole on the edge of another.
        let corner = check(
            &square,
            &[
                vec![[1.0, 1.0], [3.0, 1.0], [3.0, 3.0]],
                vec![[1.5, 1.5], [2.5, 1.5], [2.5, 2.5]],
            ],
        )
        .unwrap_err();
        assert_eq!((corner.reason, corner.ring), (Reason::Touches, Some(1)));
        assert!(corner.expected.contains("holes[0]"), "{}", corner.expected);
        let thin = check(&square, &[vec![[1.0, 1.0], [2.0, 1.0], [2.0, 1.015]]]).unwrap_err();
        assert_eq!((thin.reason, thin.ring), (Reason::Area, Some(0)));
        let holes: Vec<Vec<Point>> = (0..17)
            .map(|i| {
                vec![
                    [0.1 * i as f64, 0.1],
                    [0.1 * i as f64 + 0.05, 0.1],
                    [0.1 * i as f64, 0.15],
                ]
            })
            .collect();
        let many = check(&square, &holes).unwrap_err();
        assert_eq!(
            (many.reason, many.value.as_str()),
            (Reason::Points, "17 holes")
        );
        // Both ways round: the winding is not the hole's fault.
        let mut back = courtyard();
        back[1].reverse();
        assert!(check(&back[0], &back[1..]).is_ok());
        // No outline at all, or one point of it not finite.
        assert_eq!(check(&[], &[]).unwrap_err().reason, Reason::Points);
        assert_eq!(
            check(&[[0.0, 0.0], [1.0, 0.0], [f64::NAN, 1.0]], &[])
                .unwrap_err()
                .reason,
            Reason::Coordinate
        );
    }

    #[test]
    fn an_ell_is_cut_into_triangles_of_its_own_area() {
        let rings = vec![ell()];
        // Two slabs; the first trapezoid has the inner corner on its side.
        let triangles = triangulate(&rings).expect("the L cuts");
        assert_eq!(triangles.len(), 5, "{triangles:?}");
        assert!(close(area_of(&triangles), 20.0));
        // Every triangle runs counter-clockwise in (x, z), whichever way the ring runs.
        for [a, b, c] in &triangles {
            assert!(turn(*a, *b, *c) > 0.0);
        }
        let mut back = rings.clone();
        back[0].reverse();
        assert_eq!(triangulate(&back).expect("cuts").len(), 5);
        assert!(triangulate(&[]).is_err());
        assert!(triangulate(&[vec![[0.0, 0.0], [f64::NAN, 1.0], [0.0, 1.0]]]).is_err());
    }

    #[test]
    fn a_courtyard_is_cut_to_its_own_area() {
        let rings = courtyard();
        let triangles = triangulate(&rings).expect("the courtyard cuts");
        // Three slabs of four triangles: each trapezoid has the hole's corners on its side.
        assert_eq!(triangles.len(), 12, "{triangles:?}");
        assert!(close(area_of(&triangles), 15.0), "{}", area_of(&triangles));
        // Every triangle lies in the solid: its middle is not in the courtyard.
        for [a, b, c] in &triangles {
            assert!(
                contains(
                    &rings,
                    [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0]
                ),
                "{a:?} {b:?} {c:?}"
            );
        }
        let mut back = rings.clone();
        back[0].reverse();
        back[1].reverse();
        let triangles = triangulate(&back).expect("cuts");
        assert!(close(area_of(&triangles), 15.0));
    }

    #[test]
    fn a_prism_s_surface_is_closed_and_faces_out() {
        let rings = courtyard();
        let mesh = PrismMesh::build(&rings, 3.0).expect("the mesh builds");
        let cap = triangulate(&rings).expect("cuts").len();
        // The cap on the roof and on the floor, and 2 triangles per edge of 8 edges.
        assert_eq!(mesh.triangle_count(), 2 * cap + 16);
        // The walls share their corners: 4 per edge; the caps share none: 3 per triangle.
        assert_eq!(mesh.positions.len(), 6 * cap + 32);
        assert_eq!(mesh.normals.len(), mesh.positions.len());
        for (p, n) in mesh.positions.iter().zip(&mesh.normals) {
            assert!(p.iter().all(|v| v.is_finite()));
            assert!(p[1] == 0.0 || p[1] == 3.0, "{p:?}");
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            assert!(close(len, 1.0), "{n:?}");
        }
        let v = |i: u32| mesh.positions.get(i as usize).copied().unwrap_or([0.0; 3]);
        let mut outward = 0;
        for [a, b, c] in mesh.indices.as_chunks::<3>().0 {
            let (pa, pb, pc) = (v(*a), v(*b), v(*c));
            let (u, w) = (
                [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]],
                [pc[0] - pa[0], pc[1] - pa[1], pc[2] - pa[2]],
            );
            let cross = [
                u[1] * w[2] - u[2] * w[1],
                u[2] * w[0] - u[0] * w[2],
                u[0] * w[1] - u[1] * w[0],
            ];
            let n = mesh.normals.get(*a as usize).copied().unwrap_or([0.0; 3]);
            if cross[0] * n[0] + cross[1] * n[1] + cross[2] * n[2] > 0.0 {
                outward += 1;
            }
        }
        assert_eq!(outward, mesh.triangle_count(), "every triangle faces out");
        // The walls' corners: each edge's four vertices, in the order of the rings.
        let wall = 6 * cap;
        // The outline's first edge runs towards +x: its wall faces -z.
        assert_eq!(mesh.normals.get(wall).copied(), Some([0.0, 0.0, -1.0]));
        // The hole runs clockwise: from its last-given point towards +x, and out of the
        // solid is -z, into the courtyard.
        assert_eq!(mesh.normals.get(wall + 16).copied(), Some([0.0, 0.0, -1.0]));
        assert!(PrismMesh::build(&rings, 0.0).is_err());
        assert!(PrismMesh::build(&rings, f64::NAN).is_err());
        let ell = PrismMesh::build(&[ell()], 2.5).expect("the L builds");
        assert_eq!(ell.triangle_count(), 2 * 5 + 2 * 6);
    }

    #[test]
    fn every_edge_of_the_surface_is_shared_by_two_triangles_or_lies_on_one_line() {
        // The surface closes: each undirected edge of the walls and the caps is used twice,
        // or once where a cap's side is split by a neighbouring trapezoid's corner (then the
        // two pieces lie on the long edge).
        let u = vec![
            [0.0, 0.0],
            [6.0, 0.0],
            [6.0, 6.0],
            [4.0, 6.0],
            [4.0, 2.0],
            [2.0, 2.0],
            [2.0, 6.0],
            [0.0, 6.0],
        ];
        let (rings, area_m2) = rings_of(
            &u,
            &[
                vec![[4.5, 3.0], [5.5, 3.0], [5.5, 3.9], [4.5, 3.9]],
                vec![[4.5, 4.1], [5.5, 4.1], [5.5, 5.0], [4.5, 5.0]],
            ],
            [1.0, 1.0],
        );
        let triangles = triangulate(&rings).expect("two holes cut");
        assert!(close(area_of(&triangles), area_m2), "{area_m2}");
        // Every triangle lies in the solid: its middle is not in a hole.
        for [a, b, c] in &triangles {
            assert!(
                contains(
                    &rings,
                    [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0]
                ),
                "{a:?} {b:?} {c:?}"
            );
        }
        // One hole: to its own area, no triangle in the hole.
        let (one, area_one) = rings_of(
            &u,
            &[vec![[4.5, 3.0], [5.5, 3.0], [5.5, 3.9], [4.5, 3.9]]],
            [1.0, 1.0],
        );
        let triangles = triangulate(&one).expect("cuts");
        assert!(close(area_of(&triangles), area_one));
        for [a, b, c] in &triangles {
            assert!(contains(
                &one,
                [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0]
            ));
        }
        // The outline alone: to its own area, every triangle in the solid.
        let (none, area_none) = rings_of(&u, &[], [1.0, 1.0]);
        let triangles = triangulate(&none).expect("cuts");
        assert!(close(area_of(&triangles), area_none));
        for [a, b, c] in &triangles {
            assert!(contains(
                &none,
                [(a[0] + b[0] + c[0]) / 3.0, (a[1] + b[1] + c[1]) / 3.0]
            ));
        }
        // A tilted cap at a tiny scale, and one far from the origin, cut to their own area.
        let (tilted, area_tilted) = rings_of(
            &[
                [0.0, 0.0],
                [3.0, 1.0],
                [7.0, 0.5],
                [9.0, 4.0],
                [4.0, 5.0],
                [1.0, 3.0],
            ],
            &[vec![[3.0, 2.0], [5.0, 2.5], [4.5, 3.5]]],
            [0.001, 0.001],
        );
        assert!(close(
            area_of(&triangulate(&tilted).expect("cuts")),
            area_tilted
        ));
        let (far, area_far) = rings_of(
            &[
                [9000.0, -8000.0],
                [9006.0, -8000.0],
                [9006.0, -7994.0],
                [9000.0, -7994.0],
            ],
            &[vec![
                [9001.5, -7998.5],
                [9002.5, -7998.5],
                [9002.5, -7997.5],
                [9001.5, -7997.5],
            ]],
            [1.0, 1.0],
        );
        assert!(close(area_of(&triangulate(&far).expect("cuts")), area_far));
        // Two points with one x, and a vertical edge: slabs of no width hold nothing.
        let (flat, area_flat) = rings_of(
            &[
                [0.0, 0.0],
                [2.0, 0.0],
                [2.0, 2.0],
                [1.0, 2.0],
                [1.0, 1.0],
                [0.0, 1.0],
            ],
            &[],
            [1.0, 1.0],
        );
        let triangles = triangulate(&flat).expect("cuts");
        assert!(close(area_of(&triangles), area_flat));
        assert!(triangles.iter().all(|[a, b, c]| turn(*a, *b, *c) > 0.0));
    }

    /// A square of 4 by 4, as the algebra counts it counter-clockwise.
    fn square() -> Vec<Point> {
        vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]]
    }

    /// Whether every triangle of `mesh` faces out of the solid, as its vertex normals say.
    fn faces_out(mesh: &PrismMesh) -> bool {
        let v = |i: u32| mesh.positions.get(i as usize).copied().unwrap_or([0.0; 3]);
        mesh.indices.as_chunks::<3>().0.iter().all(|[a, b, c]| {
            let (pa, pb, pc) = (v(*a), v(*b), v(*c));
            let (u, w) = (
                [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]],
                [pc[0] - pa[0], pc[1] - pa[1], pc[2] - pa[2]],
            );
            let cross = [
                u[1] * w[2] - u[2] * w[1],
                u[2] * w[0] - u[0] * w[2],
                u[0] * w[1] - u[1] * w[0],
            ];
            let n = mesh.normals.get(*a as usize).copied().unwrap_or([0.0; 3]);
            let area = (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt();
            area > 0.0 && cross[0] * n[0] + cross[1] * n[1] + cross[2] * n[2] > 0.0
        })
    }

    #[test]
    fn a_convex_ring_never_turns_the_other_way() {
        assert!(is_convex(&square()));
        // A point on a straight edge turns no way: still convex.
        let with_mid = vec![[0.0, 0.0], [2.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]];
        assert!(is_convex(&with_mid));
        // A slanted square, far from the origin.
        let slanted = vec![
            [9000.0, -8000.0],
            [9004.0, -8001.0],
            [9003.0, -7996.0],
            [8999.0, -7997.0],
        ];
        assert_eq!(
            concave_at(&slanted),
            None,
            "{}",
            twice_signed_area(&slanted)
        );
        assert!(is_convex(&slanted));
        // The L turns the other way at its inner corner, whichever way it runs, and names
        // that point.
        assert_eq!(concave_at(&ell()), Some(3));
        assert!(!is_convex(&ell()));
        let mut back = ell();
        back.reverse();
        assert_eq!(concave_at(&back), Some(2));
        assert_eq!(back.get(2), Some(&[2.0, 2.0]));
        // Too few points or one that is not finite: no convex ring.
        assert!(!is_convex(&[[0.0, 0.0], [1.0, 0.0]]));
        assert!(!is_convex(&[[0.0, 0.0], [1.0, 0.0], [0.0, f64::NAN]]));
        assert_eq!(concave_at(&[]), None);
        // The base is written as it is named, and left out when it is flat.
        assert_eq!(
            serde_json::to_string(&Base::Terrain).unwrap(),
            "\"terrain\""
        );
        assert_eq!(serde_json::to_string(&Base::default()).unwrap(), "\"flat\"");
        assert!(Base::default().is_flat());
        assert!(!Base::Terrain.is_flat());
    }

    #[test]
    fn a_prism_on_the_terrain_has_its_walls_taken_down_to_the_ground() {
        let rings = rings_of(&square(), &[], [1.0; 2]).0;
        // The ground rises 0.2 m a metre along x.
        let slope = |p: Point| Some(0.2 * p[0]);
        let under = bottoms(&rings, Base::Terrain, 3.0, &mut |p| slope(p));
        assert_eq!(under, vec![vec![0.0, 0.8, 0.8, 0.0]]);
        // A flat prism has no bottoms: its floor is its base.
        assert!(bottoms(&rings, Base::Flat, 3.0, &mut |_| None).is_empty());
        // The ground above the roof is buried to it; no ground at all is the base.
        let buried = bottoms(&rings, Base::Terrain, 3.0, &mut |p| Some(3.0 * p[0]));
        assert_eq!(buried, vec![vec![0.0, 3.0, 3.0, 0.0]]);
        assert_eq!(
            bottoms(&rings, Base::Terrain, 3.0, &mut |_| None),
            vec![vec![0.0; 4]]
        );
        let mesh = PrismMesh::build_on(&rings, 3.0, &under).expect("builds on the slope");
        assert_eq!(
            mesh.triangle_count(),
            12,
            "two caps and two triangles a wall"
        );
        assert_eq!(
            mesh.positions.len(),
            28,
            "three a cap triangle, four a wall"
        );
        assert!(faces_out(&mesh), "every wall still faces out");
        for (p, n) in mesh.positions.iter().zip(&mesh.normals) {
            // A corner of the roof at 3, of the floor on the ground; nothing else.
            let on_the_ground = (p[1] - 0.2 * p[0]).abs() < 1e-12;
            assert!(p[1] == 3.0 || on_the_ground, "{p:?}");
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            assert!(close(len, 1.0), "{n:?}");
            // The walls stay vertical: their normals are horizontal.
            if n[1] == 0.0 {
                assert!(p[0] == 0.0 || p[0] == 4.0 || p[2] == 0.0 || p[2] == 4.0);
            }
        }
        // The wall x = 4 runs from the ground at 0.8 to the roof; the wall x = 0 from 0.
        let highs: Vec<f64> = mesh
            .positions
            .iter()
            .filter(|p| p[0] == 4.0)
            .map(|p| p[1])
            .collect();
        assert!(highs.iter().all(|y| *y == 0.8 || *y == 3.0), "{highs:?}");
        let lows: Vec<f64> = mesh
            .positions
            .iter()
            .filter(|p| p[0] == 0.0)
            .map(|p| p[1])
            .collect();
        assert!(lows.iter().all(|y| *y == 0.0 || *y == 3.0), "{lows:?}");
        // Zeros are the flat prism, to the bit; what is drawn is the same without its floor.
        assert_eq!(
            PrismMesh::build_on(&rings, 3.0, &[vec![0.0; 4]]).unwrap(),
            PrismMesh::build(&rings, 3.0).unwrap()
        );
        let drawn = PrismMesh::build_surface_on(&rings, 3.0, &under).unwrap();
        assert_eq!(drawn.triangle_count(), mesh.triangle_count() - 2);
        assert!(drawn.normals.iter().all(|n| n[1] == 0.0 || n[1] == 1.0));
        assert_eq!(drawn.positions.len(), mesh.positions.len() - 6);
        // A wall buried along its whole length has no triangles, one buried at an end has one.
        let half = PrismMesh::build_on(&rings, 3.0, &buried).unwrap();
        assert_eq!(half.triangle_count(), 8);
        assert!(faces_out(&half));
        assert!(half.positions.iter().all(|p| p[1] <= 3.0));
        // Bottoms that do not fit the rings are refused, with a sentence.
        let short = PrismMesh::build_on(&rings, 3.0, &[vec![0.0; 3]]).unwrap_err();
        assert!(short.contains("a corner of every ring"), "{short}");
        let none = PrismMesh::build_on(&rings, 3.0, &[]).unwrap();
        assert_eq!(none, PrismMesh::build(&rings, 3.0).unwrap());
    }
}
