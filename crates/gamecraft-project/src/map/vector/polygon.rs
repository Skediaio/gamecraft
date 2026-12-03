//! Ear clipping on a simple boundary. Each hole is joined to a visible boundary
//! vertex with a bridge whose two directed copies cancel out of the signed area.

use super::Point;

type Edge = (Point, Point);

fn edges(ring: &[Point]) -> impl Iterator<Item = Edge> {
    ring.iter()
        .copied()
        .zip(ring.iter().copied().cycle().skip(1))
}

fn cross([ax, ay]: Point, [bx, by]: Point, [cx, cy]: Point) -> f64 {
    (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
}

fn signed_area(ring: &[Point]) -> f64 {
    let Some(&origin) = ring.first() else {
        return 0.0;
    };
    edges(ring).map(|(a, b)| cross(origin, a, b) * 0.5).sum()
}

fn between([ax, ay]: Point, [bx, by]: Point, [x, y]: Point) -> bool {
    x >= ax.min(bx) && x <= ax.max(bx) && y >= ay.min(by) && y <= ay.max(by)
}

fn intersects((a, b): Edge, (c, d): Edge) -> bool {
    let [t, u, v, w] = [
        cross(a, b, c),
        cross(a, b, d),
        cross(c, d, a),
        cross(c, d, b),
    ];
    let straddles = |x: f64, y: f64| (x < 0.0 && y > 0.0) || (x > 0.0 && y < 0.0);
    (straddles(t, u) && straddles(v, w))
        || (t == 0.0 && between(a, b, c))
        || (u == 0.0 && between(a, b, d))
        || (v == 0.0 && between(c, d, a))
        || (w == 0.0 && between(c, d, b))
}

fn contains(ring: &[Point], [x, y]: Point) -> bool {
    // Even/odd crossing of a horizontal ray, with one endpoint excluded.
    edges(ring)
        .filter(|&([ax, ay], [bx, by])| {
            (ay > y) != (by > y) && x < (bx - ax) * (y - ay) / (by - ay) + ax
        })
        .count()
        % 2
        == 1
}

fn validate_ring(ring: &[Point]) -> Result<(), &'static str> {
    if signed_area(ring) == 0.0 {
        return Err("must enclose a nonzero area");
    }
    for (i, (a, b)) in edges(ring).enumerate() {
        for (j, (c, d)) in edges(ring).enumerate().skip(i + 1) {
            let adjacent = j == i + 1 || (i == 0 && j == ring.len() - 1);
            let invalid = if adjacent {
                let (p, q, r) = if j == i + 1 { (a, b, d) } else { (c, d, b) };
                cross(p, q, r) == 0.0 && (between(p, q, r) || between(q, r, p))
            } else {
                intersects((a, b), (c, d))
            };
            if invalid {
                return Err("must have a simple boundary with no crossing or overlapping edges");
            }
        }
    }
    Ok(())
}

pub(in crate::map) fn triangulate(
    outer: &[Point],
    holes: &[Vec<Point>],
) -> Result<Vec<[Point; 3]>, String> {
    validate_ring(outer).map_err(|why| format!("outer {why}"))?;
    for (i, ring) in holes.iter().enumerate() {
        validate_ring(ring).map_err(|why| format!("holes[{i}] {why}"))?;
        let strictly_inside = ring.first().is_some_and(|&p| contains(outer, p))
            && !edges(outer).any(|e| edges(ring).any(|h| intersects(e, h)));
        if !strictly_inside {
            return Err(format!("holes[{i}] must lie strictly inside outer"));
        }
        for earlier in holes.iter().take(i) {
            if ring.first().is_some_and(|&p| contains(earlier, p))
                || earlier.first().is_some_and(|&p| contains(ring, p))
                || edges(earlier).any(|e| edges(ring).any(|h| intersects(e, h)))
            {
                return Err(format!(
                    "holes[{i}] must be disjoint from all preceding holes"
                ));
            }
        }
    }

    let mut boundary = oriented(outer, true);
    // Bridge from east to west. A ray east from the next hole's rightmost
    // vertex then hits the joined boundary before any unprocessed hole.
    let mut ordered: Vec<_> = holes
        .iter()
        .enumerate()
        .map(|(i, ring)| {
            let east = ring.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
            (i, ring, east)
        })
        .collect();
    ordered.sort_by(|(_, _, a), (_, _, b)| b.total_cmp(a));
    for (i, ring, _) in ordered {
        let hole = oriented(ring, false);
        let join = bridge(&boundary, &hole, outer, holes)
            .ok_or_else(|| format!("holes[{i}] cannot be joined to the outer ring"))?;
        let (outer_index, hole_index, outer_point) = join;
        let walk = hole
            .iter()
            .copied()
            .cycle()
            .skip(hole_index)
            .take(hole.len() + 1);
        let after = outer_index + 1;
        boundary.splice(after..after, walk.chain([outer_point]));
    }
    clip_ears(boundary).ok_or_else(|| "outer and holes could not be triangulated".into())
}

fn oriented(ring: &[Point], positive: bool) -> Vec<Point> {
    if (signed_area(ring) > 0.0) == positive {
        ring.to_vec()
    } else {
        ring.iter().rev().copied().collect()
    }
}

fn bridge(
    boundary: &[Point],
    hole: &[Point],
    outer: &[Point],
    holes: &[Vec<Point>],
) -> Option<(usize, usize, Point)> {
    // Try the rightmost vertex first. Other vertices cover cases where existing
    // bridges hide all of the candidate boundary vertices from that one.
    let mut candidates: Vec<_> = hole.iter().copied().enumerate().collect();
    candidates.sort_by(|(_, a), (_, b)| b[0].total_cmp(&a[0]));
    for (h, a) in candidates {
        let visible = boundary.iter().copied().enumerate().filter(|&(i, b)| {
            let len = boundary.len();
            let neighbours = boundary
                .get((i + len - 1) % len)
                .zip(boundary.get((i + 1) % len));
            if !neighbours.is_some_and(|(&prev, &next)| inside_corner(prev, b, next, a)) {
                return false;
            }
            let crosses = |(c, d): Edge| {
                if c == a || d == a || c == b || d == b {
                    // A shared endpoint is fine, an overlap with a ring edge is not.
                    [c, d]
                        .into_iter()
                        .any(|p| p != a && p != b && cross(a, b, p) == 0.0 && between(a, b, p))
                        || [a, b]
                            .into_iter()
                            .any(|p| p != c && p != d && cross(c, d, p) == 0.0 && between(c, d, p))
                } else {
                    intersects((a, b), (c, d))
                }
            };
            let mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
            contains(outer, mid)
                && !holes.iter().any(|ring| contains(ring, mid))
                && !edges(boundary)
                    .chain(holes.iter().flat_map(|r| edges(r)))
                    .any(crosses)
        });
        if let Some((i, b)) = visible.min_by(|&(_, b), &(_, c)| dist2(a, b).total_cmp(&dist2(a, c)))
        {
            return Some((i, h, b));
        }
    }
    None
}

// A bridged vertex can occur more than once, with a different interior
// sector each time. Use the occurrence whose sector contains this bridge.
fn inside_corner(prev: Point, corner: Point, next: Point, p: Point) -> bool {
    let after_prev = cross(prev, corner, p) >= 0.0;
    let before_next = cross(corner, next, p) >= 0.0;
    if cross(prev, corner, next) >= 0.0 {
        after_prev && before_next
    } else {
        after_prev || before_next
    }
}

fn dist2([ax, ay]: Point, [bx, by]: Point) -> f64 {
    let dx = bx - ax;
    let dy = by - ay;
    dx * dx + dy * dy
}

fn clip_ears(mut ring: Vec<Point>) -> Option<Vec<[Point; 3]>> {
    let mut triangles = Vec::new();
    while ring.len() > 2 {
        let len = ring.len();
        let ear = ring.iter().copied().enumerate().find_map(|(i, b)| {
            let a = *ring.get((i + len - 1) % len)?;
            let c = *ring.get((i + 1) % len)?;
            let area = cross(a, b, c);
            if area == 0.0 && between(a, c, b) {
                return Some((i, None));
            }
            if area <= 0.0
                || ring.iter().any(|&p| {
                    p != a
                        && p != b
                        && p != c
                        && cross(a, b, p) >= 0.0
                        && cross(b, c, p) >= 0.0
                        && cross(c, a, p) >= 0.0
                })
            {
                return None;
            }
            Some((i, Some([a, b, c])))
        });
        let (index, triangle) = ear?;
        triangles.extend(triangle);
        ring.remove(index);
    }
    Some(triangles)
}
