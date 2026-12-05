//! The planar geometry of the geodata importer (`super`): a convex hull, the smallest
//! rectangle around a polygon, a line thinned to its turning points, rings clipped to the
//! frame and point-in-ring tests, in metres on the world's ground plane. Everything is
//! written here from the published descriptions (`ATTRIBUTION.md`); nothing panics, and a
//! shape that is too small or not finite is refused by the caller, never divided by zero.

/// Two points this close, in metres, are the same one.
pub const SAME_POINT_M: f64 = 1e-9;
/// The most points a ring may hold before its hull is taken.
pub const MAX_RING_POINTS: usize = 100_000;
/// The most turning points a thinned ring may keep.
pub const MAX_OUTLINE_POINTS: usize = 64;
/// The most times the thinning tolerance is doubled before a ring is given up.
pub const MAX_THINNING_STEPS: usize = 40;

/// A point of the ground plane: `[x, z]`.
pub type Point = [f64; 2];

/// Twice the signed area of a ring (the shoelace formula): positive when the ring turns
/// counter-clockwise in the plane's x and z, zero for a line, `None` for a ring with fewer
/// than three points or a number that is not finite.
pub fn twice_signed_area(ring: &[Point]) -> Option<f64> {
    if ring.len() < 3 {
        return None;
    }
    let mut sum = 0.0;
    for i in 0..ring.len() {
        let a = ring.get(i)?;
        let b = ring.get((i + 1) % ring.len())?;
        sum += a[0] * b[1] - b[0] * a[1];
    }
    sum.is_finite().then_some(sum)
}

/// The area of a ring in square metres, `None` for a degenerate or non-finite one.
pub fn area(ring: &[Point]) -> Option<f64> {
    twice_signed_area(ring).map(|a| (a / 2.0).abs())
}

/// The mean of a ring's vertices, `None` when it is empty or not finite.
pub fn centroid(ring: &[Point]) -> Option<Point> {
    let n = ring.len();
    if n == 0 {
        return None;
    }
    let mut sum = [0.0; 2];
    for p in ring {
        sum[0] += p[0];
        sum[1] += p[1];
    }
    let c = [sum[0] / n as f64, sum[1] / n as f64];
    (c[0].is_finite() && c[1].is_finite()).then_some(c)
}

/// Whether a ring has a number that is not finite.
pub fn is_finite(ring: &[Point]) -> bool {
    ring.iter().all(|p| p[0].is_finite() && p[1].is_finite())
}

/// Removes the points that repeat the one before them (within [`SAME_POINT_M`]); a closed
/// ring keeps its closing point only when at least three others remain.
pub fn dedupe(points: &[Point], closed: bool) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(points.len());
    for &p in points {
        if let Some(&last) = out.last() {
            let dx = p[0] - last[0];
            let dz = p[1] - last[1];
            if dx * dx + dz * dz <= SAME_POINT_M * SAME_POINT_M {
                continue;
            }
        }
        out.push(p);
    }
    if closed {
        if let (Some(&first), Some(&last)) = (out.first(), out.last()) {
            let dx = last[0] - first[0];
            let dz = last[1] - first[1];
            if dx * dx + dz * dz <= SAME_POINT_M * SAME_POINT_M && out.len() > 1 {
                out.pop();
            }
        }
        if out.len() < 3 {
            out.clear();
        }
    }
    out
}

/// The convex hull of `points` by Andrew's monotone chain: counter-clockwise in x and z,
/// without collinear points and without the closing point repeated. Fewer than three
/// distinct points give an empty hull. A list longer than [`MAX_RING_POINTS`] gives an empty
/// hull too.
pub fn hull(points: &[Point]) -> Vec<Point> {
    if points.len() > MAX_RING_POINTS {
        return Vec::new();
    }
    let mut sorted: Vec<Point> = points
        .iter()
        .copied()
        .filter(|p| p[0].is_finite() && p[1].is_finite())
        .collect();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    sorted.dedup_by(|a, b| {
        let (dx, dz) = (a[0] - b[0], a[1] - b[1]);
        dx * dx + dz * dz <= SAME_POINT_M * SAME_POINT_M
    });
    if sorted.len() < 3 {
        return Vec::new();
    }
    let cross = |o: Point, a: Point, b: Point| {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    let mut lower: Vec<Point> = Vec::new();
    for &p in &sorted {
        while lower.len() >= 2
            && let (Some(&a), Some(&o)) = (lower.last(), lower.get(lower.len().saturating_sub(2)))
            && cross(o, a, p) <= 0.0
        {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<Point> = Vec::new();
    for &p in sorted.iter().rev() {
        while upper.len() >= 2
            && let (Some(&a), Some(&o)) = (upper.last(), upper.get(upper.len().saturating_sub(2)))
            && cross(o, a, p) <= 0.0
        {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    // Three points on a line: no area, no hull.
    if area(&lower).is_none_or(|a| a <= SAME_POINT_M) {
        return Vec::new();
    }
    lower
}

/// A rectangle around a polygon: its centre, a unit vector along its first side, and its
/// lengths along that vector and along the vector turned a quarter turn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub centre: Point,
    /// Unit vector along the rectangle's `length`.
    pub axis: Point,
    /// Extent along `axis`, metres.
    pub length_m: f64,
    /// Extent along the quarter turn of `axis`, metres.
    pub width_m: f64,
}

impl Rect {
    /// Its area, square metres.
    pub fn area_m2(&self) -> f64 {
        self.length_m * self.width_m
    }

    /// Its four corners, in order.
    pub fn corners(&self) -> [Point; 4] {
        let u = self.axis;
        let v = [-u[1], u[0]];
        let (hl, hw) = (self.length_m / 2.0, self.width_m / 2.0);
        let c = self.centre;
        [
            [c[0] - u[0] * hl - v[0] * hw, c[1] - u[1] * hl - v[1] * hw],
            [c[0] + u[0] * hl - v[0] * hw, c[1] + u[1] * hl - v[1] * hw],
            [c[0] + u[0] * hl + v[0] * hw, c[1] + u[1] * hl + v[1] * hw],
            [c[0] - u[0] * hl + v[0] * hw, c[1] - u[1] * hl + v[1] * hw],
        ]
    }
}

/// The rectangle of the least area that contains `hull` (a convex hull, counter-clockwise,
/// as [`hull`] gives it): Toussaint's rotating calipers, here as every hull edge tried for
/// the base. The first base with the least area wins, so the answer is stable. `None` for
/// fewer than three points or a hull that is not finite.
pub fn min_area_rect(hull: &[Point]) -> Option<Rect> {
    if hull.len() < 3 || !is_finite(hull) {
        return None;
    }
    let mut best: Option<Rect> = None;
    for i in 0..hull.len() {
        let a = hull.get(i)?;
        let b = hull.get((i + 1) % hull.len())?;
        let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
        let len = (dx * dx + dz * dz).sqrt();
        if !(len.is_finite() && len > SAME_POINT_M) {
            continue;
        }
        let u = [dx / len, dz / len];
        let v = [-u[1], u[0]];
        let (mut lo_u, mut hi_u, mut lo_v, mut hi_v) = (
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
        );
        for p in hull {
            let (pu, pv) = (p[0] * u[0] + p[1] * u[1], p[0] * v[0] + p[1] * v[1]);
            lo_u = lo_u.min(pu);
            hi_u = hi_u.max(pu);
            lo_v = lo_v.min(pv);
            hi_v = hi_v.max(pv);
        }
        let (length_m, width_m) = (hi_u - lo_u, hi_v - lo_v);
        let area = length_m * width_m;
        if !(area.is_finite() && area > SAME_POINT_M) {
            continue;
        }
        if best.is_none_or(|r| area < r.area_m2()) {
            let (cu, cv) = ((lo_u + hi_u) / 2.0, (lo_v + hi_v) / 2.0);
            let centre = [cu * u[0] + cv * v[0], cu * u[1] + cv * v[1]];
            if centre[0].is_finite() && centre[1].is_finite() {
                best = Some(Rect {
                    centre,
                    axis: u,
                    length_m,
                    width_m,
                });
            }
        }
    }
    best
}

/// The distance from `p` to the line through `a` and `b`, in metres; the distance to `a`
/// when `a` and `b` are the same point.
fn distance_to_line(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dz * dz;
    if len2 <= SAME_POINT_M * SAME_POINT_M {
        let (ex, ez) = (p[0] - a[0], p[1] - a[1]);
        return (ex * ex + ez * ez).sqrt();
    }
    ((p[0] - a[0]) * dz - (p[1] - a[1]) * dx).abs() / len2.sqrt()
}

/// Douglas and Peucker's rule for an open line: the first and last point stay, and between
/// them every point further than `tolerance_m` from the line through its kept ends, found
/// from the furthest one out. Recursion is bounded by the number of points (each level
/// keeps one point), and the tolerance must be finite and positive.
pub fn thin(points: &[Point], tolerance_m: f64) -> Vec<Point> {
    if !(tolerance_m.is_finite() && tolerance_m > 0.0) || points.len() <= 2 {
        return points.to_vec();
    }
    let mut keep = vec![false; points.len()];
    if let Some(first) = keep.first_mut() {
        *first = true;
    }
    if let Some(last) = keep.last_mut() {
        *last = true;
    }
    // Explicit stack of ranges instead of recursion, so a long line cannot overflow.
    let mut stack = vec![(0usize, points.len() - 1)];
    while let Some((first, last)) = stack.pop() {
        if last <= first + 1 {
            continue;
        }
        let (Some(&a), Some(&b)) = (points.get(first), points.get(last)) else {
            continue;
        };
        let mut furthest = (0.0f64, None);
        for i in first + 1..last {
            let Some(&p) = points.get(i) else {
                continue;
            };
            let d = distance_to_line(p, a, b);
            if d > furthest.0 {
                furthest = (d, Some(i));
            }
        }
        if let Some(i) = furthest.1
            && furthest.0 > tolerance_m
        {
            if let Some(k) = keep.get_mut(i) {
                *k = true;
            }
            stack.push((first, i));
            stack.push((i, last));
        }
    }
    points
        .iter()
        .zip(keep.iter())
        .filter_map(|(&p, &k)| k.then_some(p))
        .collect()
}

/// A ring thinned to at most [`MAX_OUTLINE_POINTS`] points: the rule of [`thin`] run on the
/// two halves between a point and the one furthest from it, with a tolerance that doubles
/// until few enough points remain. The ring comes back open (its first point not repeated),
/// with at least three points or empty when the ring is too small to keep a shape.
pub fn thin_ring(ring: &[Point], max_points: usize) -> Vec<Point> {
    if ring.len() <= 3 {
        return dedupe(ring, false);
    }
    let Some(&p0) = ring.first() else {
        return Vec::new();
    };
    // The anchor: the point furthest from the first one.
    let mut far = 0usize;
    let mut best = f64::NEG_INFINITY;
    for (i, &p) in ring.iter().enumerate() {
        let (dx, dz) = (p[0] - p0[0], p[1] - p0[1]);
        let d = dx * dx + dz * dz;
        if d > best {
            best = d;
            far = i;
        }
    }
    let mut tolerance = 0.01;
    for _ in 0..MAX_THINNING_STEPS {
        let a = thin(ring.get(..=far).unwrap_or(&[]), tolerance);
        let b = thin(ring.get(far..).unwrap_or(&[]), tolerance);
        let mut out = Vec::with_capacity(a.len() + b.len());
        out.extend_from_slice(&a);
        // The anchor is the last of the first half and the first of the second.
        out.extend_from_slice(b.get(1..).unwrap_or(&[]));
        if out.len() <= max_points {
            return dedupe(&out, true);
        }
        tolerance *= 2.0;
    }
    Vec::new()
}

/// Whether `p` lies inside `ring` (even-odd rule; a point on the edge counts as outside or
/// inside as the crossing count falls). `false` for a ring that is not finite.
pub fn point_in_ring(p: Point, ring: &[Point]) -> bool {
    if !is_finite(ring) || !(p[0].is_finite() && p[1].is_finite()) {
        return false;
    }
    let mut inside = false;
    let n = ring.len();
    for i in 0..n {
        let Some(&a) = ring.get(i) else {
            return false;
        };
        let Some(&b) = ring.get((i + 1) % n) else {
            return false;
        };
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = a[0] + (p[1] - a[1]) * (b[0] - a[0]) / (b[1] - a[1]);
            if p[0] < x {
                inside = !inside;
            }
        }
    }
    inside
}

/// A square of the plane: `[x_min, x_max, z_min, z_max]`.
pub type Square = [f64; 4];
/// The least distance between two points of a clipped line, metres: the engine refuses a
/// road whose points lie closer than a centimetre.
const CLIPPED_POINT_GAP_M: f64 = 0.01;

/// Clips an open line to a square: the pieces inside it, each with at least two points, in
/// order. A segment that crosses an edge contributes the point where it crosses. A square
/// that is not finite or empty gives no pieces.
pub fn clip_line(points: &[Point], square: Square) -> Vec<Vec<Point>> {
    let [x0, x1, z0, z1] = square;
    if !(x0.is_finite() && x1.is_finite() && z0.is_finite() && z1.is_finite()) || x0 > x1 || z0 > z1
    {
        return Vec::new();
    }
    let inside = |p: &Point| p[0] >= x0 && p[0] <= x1 && p[1] >= z0 && p[1] <= z1;
    let mut pieces: Vec<Vec<Point>> = Vec::new();
    let mut current: Vec<Point> = Vec::new();
    for i in 0..points.len() {
        let Some(&p) = points.get(i) else {
            break;
        };
        if !(p[0].is_finite() && p[1].is_finite()) {
            // A point that is not finite ends the piece, as the engine would refuse it.
            if current.len() >= 2 {
                pieces.push(std::mem::take(&mut current));
            }
            current.clear();
            continue;
        }
        match points.get(i.wrapping_sub(1)).copied().filter(|_| i > 0) {
            Some(q) => {
                // Liang and Barsky's clip of the segment q -> p.
                let (mut t0, mut t1) = (0.0f64, 1.0f64);
                let (dx, dz) = (p[0] - q[0], p[1] - q[1]);
                let mut ok = true;
                for (p_, q_) in [
                    (-dx, q[0] - x0),
                    (dx, x1 - q[0]),
                    (-dz, q[1] - z0),
                    (dz, z1 - q[1]),
                ] {
                    if p_ == 0.0 {
                        if q_ < 0.0 {
                            ok = false;
                            break;
                        }
                    } else {
                        let t = q_ / p_;
                        if p_ < 0.0 {
                            t0 = t0.max(t);
                        } else {
                            t1 = t1.min(t);
                        }
                    }
                }
                if !ok || t0 > t1 {
                    // Outside: the piece ends, and a new one may start at p.
                    if current.len() >= 2 {
                        pieces.push(std::mem::take(&mut current));
                    }
                    current.clear();
                    if inside(&p) {
                        current.push(p);
                    }
                    continue;
                }
                let at = |t: f64| [q[0] + t * dx, q[1] + t * dz];
                if t0 > 0.0 {
                    if current.len() >= 2 {
                        pieces.push(std::mem::take(&mut current));
                    }
                    current.clear();
                    current.push(at(t0));
                }
                if t1 < 1.0 {
                    current.push(at(t1));
                    if current.len() >= 2 {
                        pieces.push(std::mem::take(&mut current));
                    }
                    current.clear();
                    continue;
                }
            }
            None => {
                if !inside(&p) {
                    continue;
                }
            }
        }
        if inside(&p) || !current.is_empty() {
            current.push(p);
        }
    }
    if current.len() >= 2 {
        pieces.push(current);
    }
    // The engine refuses two road points closer than a centimetre.
    pieces
        .into_iter()
        .map(|piece| thin_gaps(&piece, CLIPPED_POINT_GAP_M, false))
        .filter(|piece| piece.len() >= 2)
        .collect()
}

/// Removes the points that lie closer than `gap_m` to the point kept before them (the first
/// stays); for a closed ring the last point goes too when it lies that close to the first.
/// The result keeps its order and at least the first point.
pub fn thin_gaps(points: &[Point], gap_m: f64, closed: bool) -> Vec<Point> {
    let gap2 = gap_m * gap_m;
    let mut out: Vec<Point> = Vec::with_capacity(points.len());
    for &p in points {
        let near = out.last().is_some_and(|&last| {
            let (dx, dz) = (p[0] - last[0], p[1] - last[1]);
            dx * dx + dz * dz < gap2
        });
        if !near {
            out.push(p);
        }
    }
    if closed
        && out.len() > 1
        && let (Some(&first), Some(&last)) = (out.first(), out.last())
    {
        let (dx, dz) = (last[0] - first[0], last[1] - first[1]);
        if dx * dx + dz * dz < gap2 {
            out.pop();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_math::Portable;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn the_hull_of_a_square_with_inner_points_is_the_square() {
        let mut points = vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]];
        points.extend([[1.0, 1.0], [2.0, 3.0], [3.0, 2.0], [2.0, 2.0]]);
        let h = hull(&points);
        assert_eq!(h.len(), 4);
        assert!(h.contains(&[0.0, 0.0]) && h.contains(&[4.0, 4.0]));
        assert!(twice_signed_area(&h).unwrap() > 0.0, "counter-clockwise");
        assert!(close(area(&h).unwrap(), 16.0));
        // Collinear points are not corners.
        assert_eq!(hull(&[[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]]).len(), 0);
        assert_eq!(hull(&[[0.0, 0.0], [2.0, 0.0], [1.0, 0.0]]).len(), 0);
    }

    #[test]
    fn the_least_rectangle_is_turned_with_its_polygon() {
        // A long thin polygon along the line z = x.
        let h = hull(&[[0.0, 0.0], [10.0, 10.0], [10.5, 9.5], [0.5, -0.5]]);
        let d = 2.0f64.sqrt();
        let r = min_area_rect(&h).unwrap();
        // The strip is 10 x sqrt(2) long and sqrt(2) / 2 wide; which side the axis runs
        // along is not fixed (a tie goes to the first edge), and it may point either way.
        let (short, long) = (r.length_m.min(r.width_m), r.length_m.max(r.width_m));
        assert!(
            close(short, d / 2.0) && close(long, 10.0 * d),
            "{short} {long}"
        );
        assert!(close(r.area_m2(), 10.0));
        assert!(
            (close(r.axis[0].abs(), d / 2.0) && close(r.axis[1].abs(), d / 2.0)),
            "{:?}",
            r.axis
        );
        // Its corners lie on the polygon's.
        for c in r.corners() {
            assert!(
                h.iter()
                    .any(|p| (p[0] - c[0]).abs() < 1e-9 && (p[1] - c[1]).abs() < 1e-9)
            );
        }
        assert!(min_area_rect(&[[0.0, 0.0], [1.0, 1.0]]).is_none());
    }

    #[test]
    fn thinning_keeps_the_turns_and_drops_the_line() {
        let line = [
            [0.0, 0.0],
            [1.0, 0.0],
            [2.0, 0.0],
            [3.0, 0.0],
            [3.0, 1.0],
            [3.0, 2.0],
            [3.0, 3.0],
        ];
        let thinned = thin(&line, 0.01);
        assert_eq!(thinned, vec![[0.0, 0.0], [3.0, 0.0], [3.0, 3.0]]);
        // A ring: the first point is not repeated, and few enough points remain.
        let mut ring = Vec::new();
        for i in 0..360 {
            let a = i as f64 * 0.5;
            ring.push([a.pcos() * 50.0, a.psin() * 50.0]);
        }
        let out = thin_ring(&ring, MAX_OUTLINE_POINTS);
        assert!(
            (4..=MAX_OUTLINE_POINTS).contains(&out.len()),
            "{}",
            out.len()
        );
        // A tiny ring keeps its shape or is given up, never a line.
        let small = thin_ring(&[[0.0, 0.0], [0.001, 0.0], [0.0, 0.001]], 64);
        assert_eq!(small.len(), 3);
    }

    #[test]
    fn points_are_in_rings_by_the_even_odd_rule() {
        let square = [[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]];
        assert!(point_in_ring([2.0, 2.0], &square));
        assert!(!point_in_ring([5.0, 2.0], &square));
        assert!(!point_in_ring([f64::NAN, 2.0], &square));
        assert!(!point_in_ring([2.0, 2.0], &[[0.0, 0.0], [4.0, 4.0]]));
    }

    #[test]
    fn lines_are_clipped_to_the_square() {
        let square = [0.0, 10.0, 0.0, 10.0];
        // A line through the square: the piece inside, with the crossings added.
        let pieces = clip_line(&[[-5.0, 5.0], [5.0, 5.0], [15.0, 5.0]], square);
        assert_eq!(pieces.len(), 1);
        assert_eq!(pieces[0], vec![[0.0, 5.0], [5.0, 5.0], [10.0, 5.0]]);
        // A line that leaves and comes back: two pieces.
        let pieces = clip_line(&[[5.0, 5.0], [15.0, 5.0], [15.0, -5.0], [5.0, 5.0]], square);
        assert_eq!(pieces.len(), 2, "{pieces:?}");
        // A line outside: nothing.
        assert!(clip_line(&[[-5.0, -5.0], [-1.0, -1.0]], square).is_empty());
        // A line with a point that is not finite ends the piece there.
        let pieces = clip_line(
            &[
                [1.0, 1.0],
                [2.0, 2.0],
                [f64::NAN, 0.0],
                [3.0, 3.0],
                [4.0, 4.0],
            ],
            square,
        );
        assert_eq!(pieces.len(), 2);
        assert_eq!(pieces[1], vec![[3.0, 3.0], [4.0, 4.0]]);
        // Points closer than a centimetre are one.
        let pieces = clip_line(&[[1.0, 1.0], [1.0, 1.001], [1.0, 5.0]], square);
        assert_eq!(pieces, vec![vec![[1.0, 1.0], [1.0, 5.0]]]);
        assert_eq!(
            thin_gaps(
                &[[0.0, 0.0], [0.005, 0.0], [5.0, 0.0], [0.004, 0.0]],
                0.01,
                true
            ),
            vec![[0.0, 0.0], [5.0, 0.0]]
        );
        assert_eq!(
            thin_gaps(&[[0.0, 0.0], [5.0, 0.0], [0.004, 0.0]], 0.01, false).len(),
            3
        );
    }
}
