//! The convex hull of a point set: quickhull, written from the paper (Barber, Dobkin and
//! Huhdanpaa, *The Quickhull Algorithm for Convex Hulls*, 1996; `ATTRIBUTION.md`), in `f64`,
//! bounded in its work, never panicking.
//!
//! What the host builds from a model's mesh for the `convex` collider
//! ([`crate::ModelCollider`]): derived data, rebuilt from the file whenever it is read and
//! never written into a document (AGENTS.md rule 2). The hull comes as triangles with
//! outward normals, every edge shared by exactly two of them: what a ray is cut by (the planes
//! of its faces), what a character's circle is pushed out of (its outline on the ground) and
//! what the physics takes as a convex polyhedron.
//!
//! **The same set gives the same hull on every platform.** The points are sorted first, each
//! step takes the first face in order and the furthest point of its list (the lowest index on a
//! tie), and every sum is a plain product in `f64`.
//!
//! **A point set too large** is decimated first ([`decimate`]): at most a number of points,
//! one per cell of a grid over the set's box, the one farthest from the box's centre, so what
//! lies on the outside is kept, and every corner of the hull is a corner of the mesh. A hull
//! of more vertices than [`MAX_HULL_VERTICES`] is refused ([`HullError::TooManyVertices`]):
//! its faces are what everything tests against. [`ConvexHull::of_mesh`] goes on from there,
//! decimating to a quarter of the cells again until the hull fits, so a dense mesh gives a
//! coarser hull, never none for its size alone.
//!
//! **A degenerate set** (fewer than four different points, all on one line, all in one plane)
//! has no volume and is refused by a [`HullError`] that says which; the caller names the entity
//! and the mesh.

use std::collections::BTreeMap;
use std::fmt;

use gamecraft_math::Orientation;
use serde::{Deserialize, Serialize};

use crate::model::ModelBounds;

/// Most points a hull is built from. A larger set is decimated to it ([`decimate`]).
pub const MAX_HULL_POINTS: usize = 4096;
/// Most vertices a hull is handed over with: the faces of a bigger one cost every ray,
/// character and body that meets it.
pub const MAX_HULL_VERTICES: usize = 256;
/// Most triangles a hull has: twice its vertices less four (Euler's relation).
pub const MAX_HULL_FACES: usize = 2 * MAX_HULL_VERTICES - 4;
/// Most faces are claimed, one vertex each, before the building is given up: one more than
/// the most vertices, which it never reaches unless the hull is refused first.
pub const MAX_HULL_STEPS: usize = MAX_HULL_VERTICES + 1;
/// A point closer than this share of the set's extent to a face's plane counts as on it, not
/// outside: above the rounding of the `f32` positions a file holds (seven digits), so the
/// vertices of a flat, subdivided face are not corners of the hull, and far below a millimetre
/// for anything a hand could model.
pub const HULL_PLANE_TOLERANCE: f64 = 1e-6;
/// A stretch shorter than this share of the set's extent counts as no stretch at all.
const TINY: f64 = 1e-12;

/// The convex hull of a point set: its corners and the triangles between them, each wound
/// counter-clockwise seen from outside, every edge shared by exactly two triangles.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConvexHull {
    points: Vec<[f64; 3]>,
    faces: Vec<[u32; 3]>,
}

/// Why a point set has no convex hull.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HullError {
    /// Fewer than four different points: the number there are.
    FewPoints(usize),
    /// Every point lies on one line.
    Collinear,
    /// Every point lies in one plane.
    Flat,
    /// The hull has more corners than [`MAX_HULL_VERTICES`]: the number it had when it was
    /// given up.
    TooManyVertices(usize),
    /// A point that is not a finite number.
    NotFinite,
    /// More faces were claimed than [`MAX_HULL_STEPS`] allows: the set is too degenerate for
    /// the arithmetic to settle.
    NotFinished,
}

impl fmt::Display for HullError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HullError::FewPoints(n) => write!(
                f,
                "it has only {n} different points, and a convex hull needs four that are not in \
                 one plane"
            ),
            HullError::Collinear => {
                write!(f, "its points all lie on one line, so they hold no volume")
            }
            HullError::Flat => {
                write!(f, "its points all lie in one plane, so they hold no volume")
            }
            HullError::TooManyVertices(n) => write!(
                f,
                "its convex hull has more than {MAX_HULL_VERTICES} corners ({n} when it was \
                 given up); simplify the mesh"
            ),
            HullError::NotFinite => write!(f, "one of its points is not a finite number"),
            HullError::NotFinished => write!(
                f,
                "its points are too nearly in one plane or on one line for the hull to settle \
                 within {MAX_HULL_STEPS} faces"
            ),
        }
    }
}

impl std::error::Error for HullError {}

/// The largest whole number whose cube is at most `n`, from 1 upwards (1 for 0 and 1).
fn cube_root(n: usize) -> usize {
    let mut side = 1usize;
    while (side + 1)
        .checked_mul(side + 1)
        .and_then(|square| square.checked_mul(side + 1))
        .is_some_and(|cube| cube <= n)
    {
        side += 1;
    }
    side
}

/// Grows the box `lo` to `hi` to hold `point`.
fn grow(lo: &mut [f64; 3], hi: &mut [f64; 3], point: [f64; 3]) {
    for k in 0..3 {
        if let (Some(low), Some(high), Some(value)) =
            (lo.get_mut(k), hi.get_mut(k), point.get(k).copied())
        {
            *low = low.min(value);
            *high = high.max(value);
        }
    }
}

/// At most `cap` of the `points`: the points themselves when there are no more, else one per
/// cell of a grid over their box (as many cells as the cap allows, more along the longer
/// axes), in each the point farthest from the box's centre, the first of equals. What lies on
/// the outside of a mesh is kept; the hull of the few is a little inside the hull of the many,
/// by at most a cell. Deterministic: the cells are visited in order whatever order the points
/// came in, and a point that is not finite is left out.
pub fn decimate(points: &[[f64; 3]], cap: usize) -> Vec<[f64; 3]> {
    let cap = cap.max(1);
    let mut kept: Vec<[f64; 3]> = Vec::with_capacity(points.len().min(cap));
    for point in points {
        if point.iter().all(|v| v.is_finite()) {
            kept.push(*point);
        }
    }
    if kept.len() <= cap {
        return kept;
    }
    let first = kept.first().copied().unwrap_or([0.0; 3]);
    let mut lo = first;
    let mut hi = first;
    for point in &kept {
        grow(&mut lo, &mut hi, *point);
    }
    let [ex, ey, ez] = [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]];
    let extent = [ex, ey, ez];
    let longest = ex.max(ey).max(ez);
    if longest <= 0.0 {
        // One point, many times over.
        kept.truncate(1);
        return kept;
    }
    // Cells along each axis: the cube root of the cap along the longest, the others in
    // proportion, then fewer until their product fits.
    let side = cube_root(cap);
    let mut cells: [usize; 3] =
        extent.map(|e| ((side as f64 * e / longest).floor().max(1.0) as usize).max(1));
    let product = |cells: &[usize; 3]| cells.iter().map(|c| *c as u64).product::<u64>();
    while product(&cells) > cap as u64 {
        // The axis with the most cells loses one (the lowest of equals).
        let most = (0..3)
            .max_by_key(|&k| (cells.get(k).copied().unwrap_or(0), std::cmp::Reverse(k)))
            .unwrap_or(0);
        if let Some(slot) = cells.get_mut(most) {
            if *slot <= 1 {
                break;
            }
            *slot -= 1;
        } else {
            break;
        }
    }
    let [cx, cy, cz] = [
        (lo[0] + hi[0]) / 2.0,
        (lo[1] + hi[1]) / 2.0,
        (lo[2] + hi[2]) / 2.0,
    ];
    let centre = [cx, cy, cz];
    let lows = [lo[0], lo[1], lo[2]];
    let mut best: BTreeMap<[u64; 3], (f64, [f64; 3])> = BTreeMap::new();
    for point in &kept {
        let mut key = [0u64; 3];
        for k in 0..3 {
            let n = cells.get(k).copied().unwrap_or(1).max(1);
            if let (Some(&value), Some(&width), Some(&low)) =
                (point.get(k), extent.get(k), lows.get(k))
            {
                let at = if width > 0.0 {
                    ((value - low) / width * n as f64).floor()
                } else {
                    0.0
                };
                let index = if !at.is_finite() || at < 0.0 {
                    0
                } else if at >= (n - 1) as f64 {
                    n - 1
                } else {
                    at as usize
                };
                if let Some(slot) = key.get_mut(k) {
                    *slot = index as u64;
                }
            }
        }
        let d = sub(*point, centre);
        let far = dot(d, d);
        if best.get(&key).is_none_or(|&(old, _)| far > old) {
            best.insert(key, (far, *point));
        }
    }
    kept = best.into_values().map(|(_, point)| point).collect();
    kept.truncate(cap);
    kept
}

impl ConvexHull {
    /// The convex hull of `points` (at most a few thousand: decimate a larger set with
    /// [`decimate`]): its corners in lexicographic order and the triangles between them,
    /// wound counter-clockwise seen from outside. A degenerate set is an error that says
    /// what is wrong with it ([`HullError`]).
    pub fn build(points: &[[f64; 3]]) -> Result<ConvexHull, HullError> {
        if points.iter().flatten().any(|v| !v.is_finite()) {
            return Err(HullError::NotFinite);
        }
        // Different points only, sorted: the same set gives the same hull however it came.
        let mut sorted: Vec<[f64; 3]> = points.to_vec();
        sorted.sort_by(|a, b| {
            a[0].total_cmp(&b[0])
                .then(a[1].total_cmp(&b[1]))
                .then(a[2].total_cmp(&b[2]))
        });
        sorted.dedup_by(|a, b| a == b);
        let n = sorted.len();
        if n < 4 {
            return Err(HullError::FewPoints(n));
        }
        let at = |i: usize| sorted.get(i).copied().unwrap_or([0.0; 3]);
        let first = at(0);
        let mut lo = first;
        let mut hi = first;
        for point in &sorted {
            grow(&mut lo, &mut hi, *point);
        }
        let diagonal = sub(hi, lo);
        let extent = dot(diagonal, diagonal).sqrt();
        let tolerance = HULL_PLANE_TOLERANCE * extent;
        // The first tetrahedron: the least point, the farthest from it, the farthest from
        // their line and the farthest from their plane.
        let a = 0usize;
        let b = furthest(n, |i| {
            let d = sub(at(i), at(a));
            dot(d, d)
        });
        let ab = sub(at(b), at(a));
        let ab2 = dot(ab, ab);
        if ab2 <= TINY * extent * extent {
            return Err(HullError::FewPoints(1));
        }
        let line_num = |i: usize| {
            let c = cross(ab, sub(at(i), at(a)));
            dot(c, c)
        };
        let c = furthest(n, line_num);
        if line_num(c) <= tolerance * tolerance * ab2 {
            return Err(HullError::Collinear);
        }
        let normal = cross(ab, sub(at(c), at(a)));
        let plane_num = |i: usize| dot(normal, sub(at(i), at(a)));
        let d = furthest(n, |i| plane_num(i).abs());
        if plane_num(d).abs() <= tolerance * dot(normal, normal).sqrt() {
            return Err(HullError::Flat);
        }
        let mut builder = Builder::new(sorted, tolerance);
        // The middle of the four: a face turned away from it faces out.
        let mut middle = [0.0; 3];
        for i in [a, b, c, d] {
            let p = builder.point(i);
            for k in 0..3 {
                if let (Some(slot), Some(value)) = (middle.get_mut(k), p.get(k).copied()) {
                    *slot += value / 4.0;
                }
            }
        }
        for (p, q, r) in [(a, b, c), (a, b, d), (a, c, d), (b, c, d)] {
            builder.face_outward(p, q, r, middle);
        }
        for i in 0..n {
            if i == a || i == b || i == c || i == d {
                continue;
            }
            builder.assign(i);
        }
        builder.run()?;
        builder.finish()
    }

    /// The corners, in lexicographic order.
    pub fn points(&self) -> &[[f64; 3]] {
        &self.points
    }

    /// The triangles between the corners, each counter-clockwise seen from outside.
    pub fn faces(&self) -> &[[u32; 3]] {
        &self.faces
    }

    /// How many corners.
    pub fn vertex_count(&self) -> usize {
        self.points.len()
    }

    /// How many triangles.
    pub fn face_count(&self) -> usize {
        self.faces.len()
    }

    /// Whether the hull can be met: four corners or more, each finite, and triangles that
    /// each name three different corners that exist, every edge shared by exactly two
    /// triangles, all wound the same way round (its volume is above 0).
    pub fn is_valid(&self) -> bool {
        if self.points.len() < 4 || self.faces.is_empty() || self.faces.len() > MAX_HULL_FACES {
            return false;
        }
        if self.points.iter().flatten().any(|v| !v.is_finite()) {
            return false;
        }
        let last = self.points.len();
        let mut edges: BTreeMap<(u32, u32), usize> = BTreeMap::new();
        for face in &self.faces {
            let [p, q, r] = *face;
            if p == q || q == r || p == r {
                return false;
            }
            for vertex in face {
                if usize::try_from(*vertex).unwrap_or(usize::MAX) >= last {
                    return false;
                }
            }
            for k in 0..3 {
                let (x, y) = corners(face, k);
                *edges.entry(edge(x, y)).or_default() += 1;
            }
        }
        if edges.values().any(|count| *count != 2) {
            return false;
        }
        self.volume_m3() > 0.0
    }

    /// Its volume, cubic metres: the sum of the pyramids from its first corner, over the
    /// triangles as they are wound (above 0 when they face out). 0 for a hull that is not
    /// valid.
    pub fn volume_m3(&self) -> f64 {
        let Some(&origin) = self.points.first() else {
            return 0.0;
        };
        let mut sum = 0.0;
        for face in &self.faces {
            let Some((a, b, c)) = self.triangle(face) else {
                return 0.0;
            };
            sum += dot(sub(a, origin), cross(sub(b, origin), sub(c, origin)));
        }
        sum / 6.0
    }

    /// The smallest box around its corners, in its own axes.
    pub fn bounds(&self) -> Option<ModelBounds> {
        let first = *self.points.first()?;
        let mut min = first;
        let mut max = first;
        for point in &self.points {
            grow(&mut min, &mut max, *point);
        }
        Some(ModelBounds { min, max })
    }

    /// How far `p` lies outside the hull: the most it is outside any face's plane, negative
    /// inside; `None` for a point that is not finite or an empty hull.
    pub fn signed_distance_m(&self, p: [f64; 3]) -> Option<f64> {
        if p.iter().any(|v| !v.is_finite()) || self.points.len() < 4 {
            return None;
        }
        let mut most = f64::NEG_INFINITY;
        for face in &self.faces {
            let (a, b, c) = self.triangle(face)?;
            let normal = cross(sub(b, a), sub(c, a));
            let length = dot(normal, normal).sqrt();
            if length > 0.0 {
                most = most.max(dot(normal, sub(p, a)) / length);
            }
        }
        most.is_finite().then_some(most)
    }

    /// The corners of the triangle `face`.
    fn triangle(&self, face: &[u32; 3]) -> Option<([f64; 3], [f64; 3], [f64; 3])> {
        let at = |i: u32| self.points.get(i as usize).copied();
        Some((at(face[0])?, at(face[1])?, at(face[2])?))
    }

    /// The hull with every corner times `scale` along its own axes, then turned by `turn`
    /// about the origin and moved by `position`: the same hull as another set of axes sees
    /// it. Its winding stays (a scale is above 0). `None` when a corner is not finite
    /// afterwards.
    pub fn placed(
        &self,
        scale: [f64; 3],
        turn: &Orientation,
        position: [f64; 3],
    ) -> Option<ConvexHull> {
        let mut points = Vec::with_capacity(self.points.len());
        for point in &self.points {
            let scaled = [
                point[0] * scale[0],
                point[1] * scale[1],
                point[2] * scale[2],
            ];
            let turned = turn.turn(scaled);
            let moved = [
                turned[0] + position[0],
                turned[1] + position[1],
                turned[2] + position[2],
            ];
            if moved.iter().any(|v| !v.is_finite()) {
                return None;
            }
            points.push(moved);
        }
        Some(ConvexHull {
            points,
            faces: self.faces.clone(),
        })
    }

    /// The hull of a mesh's vertices. At most [`MAX_HULL_POINTS`] of them are hulled
    /// ([`decimate`]); when the hull of those has more corners than [`MAX_HULL_VERTICES`],
    /// they are decimated to a quarter of the cells again, until the hull fits or 64 cells
    /// are left: a dense mesh gives a coarser hull, never none for its size alone. Its
    /// corners are always corners of the mesh, so the hull lies inside the mesh's own.
    pub fn of_mesh(points: &[[f64; 3]]) -> Result<ConvexHull, HullError> {
        if points.iter().flatten().any(|v| !v.is_finite()) {
            return Err(HullError::NotFinite);
        }
        let mut cells = MAX_HULL_POINTS;
        let mut kept = decimate(points, cells);
        loop {
            match Self::build(&kept) {
                Err(HullError::TooManyVertices(_)) if cells > 64 => {
                    cells /= 4;
                    kept = decimate(&kept, cells);
                }
                other => return other,
            }
        }
    }

    /// The inverse of [`Self::placed`]: the hull of `turn`, `scale` and `position` back in
    /// the frame it was placed from (each corner less `position`, turned back by `turn`, and
    /// divided by `scale`). `None` when a corner is not finite afterwards, among which a
    /// scale of 0.
    pub fn in_frame(
        &self,
        scale: [f64; 3],
        turn: &Orientation,
        position: [f64; 3],
    ) -> Option<ConvexHull> {
        scale.iter().all(|k| *k > 0.0).then_some(())?;
        let mut points = Vec::with_capacity(self.points.len());
        for point in &self.points {
            let moved = [
                point[0] - position[0],
                point[1] - position[1],
                point[2] - position[2],
            ];
            let unturned = turn.unturn(moved);
            let p = [
                unturned[0] / scale[0],
                unturned[1] / scale[1],
                unturned[2] / scale[2],
            ];
            if p.iter().any(|v| !v.is_finite()) {
                return None;
            }
            points.push(p);
        }
        Some(ConvexHull {
            points,
            faces: self.faces.clone(),
        })
    }
}

/// The index, below `n`, of the greatest `of(i)`; the first of equals.
fn furthest(n: usize, of: impl Fn(usize) -> f64) -> usize {
    let mut best = 0usize;
    let mut most = f64::NEG_INFINITY;
    for i in 0..n {
        let value = of(i);
        if value > most {
            most = value;
            best = i;
        }
    }
    best
}

/// One triangle of a hull under construction.
struct Face {
    /// Its corners, counter-clockwise seen from outside.
    v: [u32; 3],
    /// The outward normal, unnormalised: the cross product of two of its edges.
    n: [f64; 3],
    /// The length of `n`.
    norm: f64,
    /// The points outside this face, waiting for it.
    outside: Vec<u32>,
    /// Taken out of the hull: seen from the point being added.
    dead: bool,
}

/// The corner `k` of a triangle and the one after it (the third's is the first).
fn corners(triangle: &[u32; 3], k: usize) -> (u32, u32) {
    match (triangle.get(k), triangle.get((k + 1) % 3)) {
        (Some(&a), Some(&b)) => (a, b),
        (Some(&a), None) => (a, a),
        _ => (0, 0),
    }
}

/// The edge key of two corners, in order.
fn edge(p: u32, q: u32) -> (u32, u32) {
    if p < q { (p, q) } else { (q, p) }
}

/// The hull under construction: its faces, which face is across each edge, and its points.
struct Builder {
    points: Vec<[f64; 3]>,
    tolerance: f64,
    faces: Vec<Face>,
    /// The faces sharing each edge, while they are alive: two of them.
    across: BTreeMap<(u32, u32), Vec<usize>>,
    /// The corners on the hull so far.
    used: Vec<bool>,
    vertices: usize,
}

impl Builder {
    fn new(points: Vec<[f64; 3]>, tolerance: f64) -> Builder {
        Builder {
            points,
            tolerance,
            faces: Vec::with_capacity(MAX_HULL_FACES),
            across: BTreeMap::new(),
            used: Vec::new(),
            vertices: 0,
        }
    }

    fn point(&self, i: usize) -> [f64; 3] {
        self.points.get(i).copied().unwrap_or([0.0; 3])
    }

    /// Whether `p` is outside the face `f`, beyond the tolerance.
    fn outside(&self, f: usize, p: [f64; 3]) -> bool {
        self.faces.get(f).is_some_and(|face| {
            !face.dead
                && dot(face.n, sub(p, self.point(face.v[0] as usize))) > self.tolerance * face.norm
        })
    }

    /// Adds the face `(p, q, r)`, wound so that it faces away from `inner`: the triangle's
    /// normal points out of the hull. The corners are points of the set; there are fewer
    /// than a `u32` holds.
    fn face_outward(&mut self, p: usize, q: usize, r: usize, inner: [f64; 3]) {
        let (Ok(p), Ok(q), Ok(r)) = (u32::try_from(p), u32::try_from(q), u32::try_from(r)) else {
            return;
        };
        let (a, b, c) = (
            self.point(p as usize),
            self.point(q as usize),
            self.point(r as usize),
        );
        let normal = cross(sub(b, a), sub(c, a));
        let v = if dot(normal, sub(inner, a)) > 0.0 {
            [p, r, q]
        } else {
            [p, q, r]
        };
        self.add_face(v);
        for i in [p, q, r] {
            self.mark_used(i as usize);
        }
    }

    fn mark_used(&mut self, i: usize) {
        if i >= self.used.len() {
            self.used.resize(i + 1, false);
        }
        if let Some(slot) = self.used.get_mut(i)
            && !*slot
        {
            *slot = true;
            self.vertices += 1;
        }
    }

    /// Adds a face of three corners, as wound; its id.
    fn add_face(&mut self, v: [u32; 3]) -> usize {
        let (a, b, c) = (
            self.point(v[0] as usize),
            self.point(v[1] as usize),
            self.point(v[2] as usize),
        );
        let normal = cross(sub(b, a), sub(c, a));
        let id = self.faces.len();
        self.faces.push(Face {
            v,
            norm: dot(normal, normal).sqrt(),
            n: normal,
            outside: Vec::new(),
            dead: false,
        });
        for k in 0..3 {
            let (p, q) = corners(&v, k);
            self.across.entry(edge(p, q)).or_default().push(id);
        }
        id
    }

    /// Puts point `i` on the list of the first face it is outside, if any.
    fn assign(&mut self, i: usize) {
        let p = self.point(i);
        for f in 0..self.faces.len() {
            if self.outside(f, p) {
                if let Some(list) = self.faces.get_mut(f).map(|face| &mut face.outside) {
                    list.push(i as u32);
                }
                return;
            }
        }
    }

    /// The face across the edge (`p`, `q`) from `f`, while both are alive.
    fn other(&self, p: u32, q: u32, f: usize) -> Option<usize> {
        self.across
            .get(&edge(p, q))
            .and_then(|list| list.iter().copied().find(|other| *other != f))
            .filter(|other| self.faces.get(*other).is_some_and(|face| !face.dead))
    }

    /// Takes faces off the hull and their edges out of the map.
    fn kill(&mut self, visible: &[usize]) {
        for &f in visible {
            let Some(face) = self.faces.get_mut(f) else {
                continue;
            };
            face.dead = true;
            let v = face.v;
            let mut keys = Vec::with_capacity(3);
            for k in 0..3 {
                let (p, q) = corners(&v, k);
                keys.push(edge(p, q));
            }
            for key in keys {
                if let Some(list) = self.across.get_mut(&key) {
                    list.retain(|other| *other != f);
                    if list.is_empty() {
                        self.across.remove(&key);
                    }
                }
            }
        }
    }

    /// Claims faces until none has a point outside.
    fn run(&mut self) -> Result<(), HullError> {
        let mut steps = 0usize;
        loop {
            let Some(f) = self
                .faces
                .iter()
                .position(|face| !face.dead && !face.outside.is_empty())
            else {
                return Ok(());
            };
            steps += 1;
            if steps > MAX_HULL_STEPS {
                return Err(HullError::NotFinished);
            }
            // The furthest point of the face's list, the lowest index on a tie; the rest
            // stay on it.
            let Some(face) = self.faces.get(f) else {
                return Ok(());
            };
            let (v, normal) = (face.v, face.n);
            let origin = self.point(v[0] as usize);
            let list = match self.faces.get_mut(f) {
                Some(face) => std::mem::take(&mut face.outside),
                None => return Ok(()),
            };
            let mut best = 0u32;
            let mut most = f64::NEG_INFINITY;
            for &i in &list {
                let distance = dot(normal, sub(self.point(i as usize), origin));
                if distance > most {
                    most = distance;
                    best = i;
                }
            }
            if let Some(face) = self.faces.get_mut(f) {
                face.outside = list.into_iter().filter(|i| *i != best).collect();
            }
            if self.used.get(best as usize).copied().unwrap_or(false) {
                // A corner already: nothing to add.
                continue;
            }
            let p = self.point(best as usize);
            // Every face seen from the point, starting with the one it was waiting for.
            let mut visible = vec![f];
            let mut queue = 0usize;
            while let Some(&from) = visible.get(queue) {
                queue += 1;
                let v = self.faces.get(from).map_or([0; 3], |face| face.v);
                for k in 0..3 {
                    let (a, b) = corners(&v, k);
                    if let Some(other) = self.other(a, b, from)
                        && !visible.contains(&other)
                        && self.outside(other, p)
                    {
                        visible.push(other);
                    }
                }
            }
            // The horizon: the edges of the visible faces whose other face is not seen.
            let mut horizon: Vec<(u32, u32)> = Vec::new();
            let mut orphans: Vec<u32> = Vec::new();
            for &from in &visible {
                let Some(face) = self.faces.get(from) else {
                    continue;
                };
                let v = face.v;
                for k in 0..3 {
                    let (a, b) = corners(&v, k);
                    match self.other(a, b, from) {
                        Some(other) if visible.contains(&other) => {}
                        _ => horizon.push((a, b)),
                    }
                }
                orphans.extend(face.outside.iter().copied());
            }
            self.kill(&visible);
            let mut fresh: Vec<usize> = Vec::with_capacity(horizon.len());
            for (a, b) in horizon {
                fresh.push(self.add_face([a, b, best]));
            }
            self.mark_used(best as usize);
            if self.vertices > MAX_HULL_VERTICES {
                return Err(HullError::TooManyVertices(self.vertices));
            }
            // What waited on a face that is gone waits on the first new face it is outside,
            // or on nothing (it lies within the tolerance of them all).
            for orphan in orphans {
                if self.used.get(orphan as usize).copied().unwrap_or(false) {
                    continue;
                }
                let at = self.point(orphan as usize);
                for face in fresh.iter().copied() {
                    if self.outside(face, at) {
                        if let Some(list) = self.faces.get_mut(face).map(|face| &mut face.outside) {
                            list.push(orphan);
                        }
                        break;
                    }
                }
            }
        }
    }

    /// The hull of the faces that stand: their corners, in lexicographic order (the points
    /// were sorted), and the triangles between them, renumbered.
    fn finish(self) -> Result<ConvexHull, HullError> {
        let Builder { points, faces, .. } = self;
        let live: Vec<[u32; 3]> = faces
            .iter()
            .filter(|face| !face.dead)
            .map(|face| face.v)
            .collect();
        if live.is_empty() || live.len() > MAX_HULL_FACES || points.len() > u32::MAX as usize {
            return Err(HullError::NotFinished);
        }
        let mut used: Vec<bool> = points.iter().map(|_| false).collect();
        for face in &live {
            for vertex in face {
                let index = usize::try_from(*vertex).unwrap_or(usize::MAX);
                match used.get_mut(index) {
                    Some(slot) => *slot = true,
                    None => return Err(HullError::NotFinished),
                }
            }
        }
        // The rank of a point: how many used points come before it.
        let mut rank: Vec<u32> = Vec::with_capacity(points.len());
        let mut next = 0u32;
        for is_used in &used {
            rank.push(next);
            if *is_used {
                next += 1;
            }
        }
        let kept: Vec<[f64; 3]> = points
            .into_iter()
            .zip(&used)
            .filter(|(_, is_used)| **is_used)
            .map(|(point, _)| point)
            .collect();
        let mut out: Vec<[u32; 3]> = Vec::with_capacity(live.len());
        let new_index = |vertex: u32| rank.get(vertex as usize).copied();
        for face in &live {
            let renamed = [
                new_index(face[0]).ok_or(HullError::NotFinished)?,
                new_index(face[1]).ok_or(HullError::NotFinished)?,
                new_index(face[2]).ok_or(HullError::NotFinished)?,
            ];
            out.push(renamed);
        }
        Ok(ConvexHull {
            points: kept,
            faces: out,
        })
    }
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_math::Portable;

    fn cube() -> Vec<[f64; 3]> {
        let mut points = Vec::new();
        for x in 0..2 {
            for y in 0..2 {
                for z in 0..2 {
                    points.push([x as f64, y as f64, z as f64]);
                }
            }
        }
        points
    }

    /// Points on a ball: a deterministic scatter (a Lehmer generator), all of them corners
    /// of their hull.
    fn scatter(n: usize, seed: u64) -> Vec<[f64; 3]> {
        let mut state = seed;
        let mut points = Vec::with_capacity(n);
        for _ in 0..n {
            let mut v = [0.0; 3];
            for slot in &mut v {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                *slot = (state >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0;
            }
            let length = dot(v, v).sqrt();
            points.push([v[0] / length, v[1] / length, v[2] / length]);
        }
        points
    }

    #[test]
    fn a_cube_is_eight_corners_and_twelve_triangles() {
        let hull = ConvexHull::build(&cube()).unwrap();
        assert!(hull.is_valid());
        assert_eq!(hull.vertex_count(), 8);
        assert_eq!(hull.face_count(), 12);
        assert_eq!(hull.points(), cube().as_slice());
        assert!(
            (hull.volume_m3() - 1.0).abs() < 1e-12,
            "{:?}",
            hull.volume_m3()
        );
        assert_eq!(
            hull.bounds(),
            Some(ModelBounds {
                min: [0.0; 3],
                max: [1.0; 3]
            })
        );
        assert_eq!(hull.signed_distance_m([0.5, 0.5, 0.5]), Some(-0.5));
        assert_eq!(hull.signed_distance_m([1.0, 0.0, 0.0]), Some(0.0));
        assert_eq!(hull.signed_distance_m([2.0, 0.5, 0.5]), Some(1.0));
    }

    #[test]
    fn points_inside_the_corners_change_nothing() {
        let mut points = cube();
        points.push([0.5, 0.5, 0.5]);
        points.push([0.25, 0.25, 0.0]);
        points.push([0.5, 0.25, 1.0]);
        let hull = ConvexHull::build(&points).unwrap();
        assert_eq!(hull.vertex_count(), 8, "{hull:?}");
        assert_eq!(hull.face_count(), 12);
        // A point repeated is one point.
        let mut twice = cube();
        twice.extend(cube());
        assert_eq!(ConvexHull::build(&twice).unwrap(), hull);
    }

    #[test]
    fn the_winding_does_not_matter() {
        // The same set in another order gives the same hull, to the bit.
        let points = scatter(200, 7);
        let mut other = points.clone();
        other.reverse();
        let mut state = 3u64;
        for i in (1..other.len()).rev() {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let j = (state >> 33) as usize % (i + 1);
            other.swap(i, j);
        }
        assert_eq!(
            ConvexHull::build(&points).unwrap(),
            ConvexHull::build(&other).unwrap()
        );
    }

    #[test]
    fn every_point_of_a_scatter_is_inside_its_hull() {
        for seed in [1u64, 2, 3, 4, 5, 99] {
            let points = scatter(150, seed);
            let hull = ConvexHull::build(&points).unwrap();
            assert!(hull.is_valid(), "seed {seed}");
            assert!(
                hull.vertex_count() > 20 && hull.vertex_count() <= 150,
                "{:?}",
                hull.vertex_count()
            );
            for point in &points {
                let distance = hull.signed_distance_m(*point).unwrap();
                assert!(
                    distance <= 1e-6,
                    "seed {seed}: {point:?} is {distance} outside"
                );
            }
            // A point away from the middle is outside.
            assert!(hull.signed_distance_m([3.0, 3.0, 3.0]).unwrap() > 1.0);
            // The volume is under the ball's.
            let volume = hull.volume_m3();
            assert!(
                volume > 2.0 && volume < 4.0 * std::f64::consts::FRAC_PI_3,
                "{volume}"
            );
        }
    }

    #[test]
    fn a_flat_set_a_line_and_a_point_are_refused() {
        let flat: Vec<[f64; 3]> = (0..20).map(|i| [i as f64, (i * i) as f64, 0.0]).collect();
        assert_eq!(ConvexHull::build(&flat), Err(HullError::Flat));
        let line: Vec<[f64; 3]> = (0..20)
            .map(|i| [i as f64, 2.0 * i as f64, 3.0 * i as f64])
            .collect();
        assert_eq!(ConvexHull::build(&line), Err(HullError::Collinear));
        assert_eq!(ConvexHull::build(&[[0.0; 3]]), Err(HullError::FewPoints(1)));
        assert_eq!(ConvexHull::build(&[]), Err(HullError::FewPoints(0)));
        assert_eq!(
            ConvexHull::build(&[[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]),
            Err(HullError::FewPoints(3))
        );
        assert_eq!(
            ConvexHull::build(&[[0.0; 3], [0.0; 3], [0.0; 3], [0.0; 3]]),
            Err(HullError::FewPoints(1))
        );
        let nan = [
            [f64::NAN, 0.0, 0.0],
            [0.0; 3],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ];
        assert_eq!(ConvexHull::build(&nan), Err(HullError::NotFinite));
        assert!(
            ConvexHull::build(&nan)
                .unwrap_err()
                .to_string()
                .contains("finite")
        );
        assert!(HullError::Flat.to_string().contains("one plane"));
        assert!(HullError::Collinear.to_string().contains("one line"));
        assert!(HullError::TooManyVertices(300).to_string().contains("300"));
        assert!(HullError::FewPoints(2).to_string().contains("2 different"));
        assert!(HullError::NotFinished.to_string().contains("settle"));
    }

    #[test]
    fn a_nearly_flat_set_is_flat() {
        // A plane tilted by less than the tolerance share of the extent is one plane.
        let mut nearly: Vec<[f64; 3]> = (0..10)
            .map(|i| [i as f64, (i * 3) as f64, 1e-9 * i as f64])
            .collect();
        nearly.push([20.0, 0.0, 0.0]);
        assert_eq!(ConvexHull::build(&nearly), Err(HullError::Flat));
    }

    #[test]
    fn a_face_whose_vertices_round_in_f32_stays_one_face() {
        // A cube with its least corner cut off by the plane x + y + z = 1: seven corners.
        // The cut face subdivided, its vertices in f32: off the plane by a rounding, which
        // is within the tolerance, so they are no corners of the hull.
        let mut cut: Vec<[f64; 3]> = cube()
            .into_iter()
            .filter(|p| p[0] + p[1] + p[2] > 0.5)
            .collect();
        for i in 0..10 {
            for j in 0..(10 - i) {
                let (a, b) = (i as f32 / 10.0, j as f32 / 10.0);
                let c = 1.0f32 - a - b;
                cut.push([f64::from(a), f64::from(b), f64::from(c)]);
            }
        }
        let hull = ConvexHull::build(&cut).unwrap();
        assert!(hull.is_valid());
        assert_eq!(hull.vertex_count(), 7, "{hull:?}");
        assert_eq!(hull.face_count(), 10);
    }

    #[test]
    fn a_ball_of_many_points_is_refused_rather_than_simplified() {
        let points = scatter(1000, 11);
        let err = ConvexHull::build(&points).unwrap_err();
        assert!(
            matches!(err, HullError::TooManyVertices(n) if n > MAX_HULL_VERTICES),
            "{err}"
        );
    }

    #[test]
    fn a_placed_hull_is_turned_scaled_and_moved() {
        let hull = ConvexHull::build(&cube()).unwrap();
        let moved = hull
            .placed([2.0, 3.0, 4.0], &Orientation::default(), [10.0, 0.0, -5.0])
            .unwrap();
        assert_eq!(
            moved.bounds(),
            Some(ModelBounds {
                min: [10.0, 0.0, -5.0],
                max: [12.0, 3.0, -1.0]
            })
        );
        let turned = hull
            .placed([1.0; 3], &Orientation::yaw(90.0), [0.0; 3])
            .unwrap();
        // A quarter turn seen from above: x becomes -z and z becomes x.
        let bounds = turned.bounds().unwrap();
        assert!(
            (bounds.max[0] - 1.0).abs() < 1e-9 && (bounds.min[2] + 1.0).abs() < 1e-9,
            "{bounds:?}"
        );
        assert!((turned.volume_m3() - 1.0).abs() < 1e-9);
        assert_eq!(turned.faces(), hull.faces());
    }

    #[test]
    fn decimate_keeps_the_cap_and_the_outside() {
        let points = scatter(5000, 5);
        let kept = decimate(&points, 500);
        assert!(kept.len() <= 500 && kept.len() > 100, "{}", kept.len());
        assert!(kept.iter().all(|p| points.contains(p)));
        // Every kept point is on the unit ball.
        for p in &kept {
            assert!((dot(*p, *p) - 1.0).abs() < 1e-12);
        }
        // Under the cap: the same points.
        let few = scatter(10, 5);
        assert_eq!(decimate(&few, 500), few);
        // One point many times: one point.
        let same = vec![[1.0, 2.0, 3.0]; 100];
        assert_eq!(decimate(&same, 4), vec![[1.0, 2.0, 3.0]]);
        assert_eq!(decimate(&[], 4), Vec::<[f64; 3]>::new());
        // Whatever the order, the same few.
        let mut reversed = points.clone();
        reversed.reverse();
        let mut a = decimate(&points, 300);
        let mut b = decimate(&reversed, 300);
        a.sort_by(|x, y| x[0].total_cmp(&y[0]).then(x[1].total_cmp(&y[1])));
        b.sort_by(|x, y| x[0].total_cmp(&y[0]).then(x[1].total_cmp(&y[1])));
        assert_eq!(a, b);
        assert_eq!(cube_root(0), 1);
        assert_eq!(cube_root(1), 1);
        assert_eq!(cube_root(7), 1);
        assert_eq!(cube_root(8), 2);
        assert_eq!(cube_root(4095), 15);
        assert_eq!(cube_root(4096), 16);
    }

    #[test]
    fn the_hull_of_the_decimated_is_built() {
        // 5000 points on a unit ball, decimated to 27 cells: a coarse hull inside the ball
        // (4.19 m3), well more than an inscribed tetrahedron (0.51 m3) and less than the ball.
        let points = scatter(5000, 5);
        let hull = ConvexHull::build(&decimate(&points, 60)).unwrap();
        assert!(hull.is_valid());
        assert!(hull.vertex_count() <= 60);
        assert!(hull.volume_m3() > 1.0, "{}", hull.volume_m3());
        assert!(hull.volume_m3() < 4.19, "{}", hull.volume_m3());
        // With the cap of the engine's own (4096 cells) the hull is most of the ball.
        let fine = ConvexHull::of_mesh(&points).unwrap();
        assert!(fine.volume_m3() > 3.8, "{}", fine.volume_m3());
    }

    #[test]
    fn a_tetrahedron_off_the_origin() {
        let points = [
            [1e5, 1e5, 1e5],
            [1e5 + 1.0, 1e5, 1e5],
            [1e5, 1e5 + 1.0, 1e5],
            [1e5, 1e5, 1e5 + 1.0],
        ];
        let hull = ConvexHull::build(&points).unwrap();
        assert!(hull.is_valid());
        assert_eq!(hull.face_count(), 4);
        assert!(
            (hull.volume_m3() - 1.0 / 6.0).abs() < 1e-6,
            "{}",
            hull.volume_m3()
        );
    }

    #[test]
    fn a_wedge_and_a_turned_mesh() {
        // A wedge: a 2 x 2 square with one edge lifted to 1 m.
        let wedge = [
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 0.0, 2.0],
            [0.0, 0.0, 2.0],
            [0.0, 1.0, 0.0],
            [2.0, 1.0, 0.0],
        ];
        let hull = ConvexHull::build(&wedge).unwrap();
        assert!(hull.is_valid());
        assert_eq!(hull.vertex_count(), 6);
        // Half the box around it: a prism 2 m long over a triangle of legs 2 m and 1 m.
        assert!(
            (hull.volume_m3() - 2.0).abs() < 1e-12,
            "{}",
            hull.volume_m3()
        );
        // The empty corner above the far edge is outside.
        assert!(hull.signed_distance_m([1.0, 0.9, 1.9]).unwrap() > 0.0);
        assert!(hull.signed_distance_m([1.0, 0.01, 1.9]).unwrap() < 0.0);
    }

    #[test]
    fn an_empty_or_broken_hull_is_not_valid() {
        let empty = ConvexHull {
            points: vec![],
            faces: vec![],
        };
        assert!(!empty.is_valid());
        assert_eq!(empty.volume_m3(), 0.0);
        let broken = ConvexHull {
            points: cube(),
            faces: vec![[0, 1, 9]],
        };
        assert!(!broken.is_valid());
        let open = ConvexHull {
            points: cube(),
            faces: vec![[0, 1, 2]],
        };
        assert!(!open.is_valid());
        let same = ConvexHull {
            points: cube(),
            faces: vec![[0, 1, 1]],
        };
        assert!(!same.is_valid());
        assert_eq!(empty.signed_distance_m([0.0; 3]), None);
        assert_eq!(
            ConvexHull::build(&cube())
                .unwrap()
                .signed_distance_m([f64::NAN, 0.0, 0.0]),
            None
        );
        assert_eq!(empty.bounds(), None);
    }

    #[test]
    fn a_placed_hull_is_back_in_its_frame_to_a_rounding() {
        let turn = Orientation::yaw(37.0);
        let scale = [2.0, 0.5, 3.0];
        let at = [10.0, -4.0, 7.0];
        let hull = ConvexHull::build(&[
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 0.0, 2.0],
            [0.0, 0.0, 2.0],
            [0.0, 1.0, 0.0],
            [2.0, 1.0, 0.0],
        ])
        .unwrap();
        let placed = hull.placed(scale, &turn, at).unwrap();
        let back = placed.in_frame(scale, &turn, at).unwrap();
        assert_eq!(back.faces(), hull.faces());
        assert_eq!(back.points().len(), hull.points().len());
        for (a, b) in hull.points().iter().zip(back.points()) {
            assert!(
                (a[0] - b[0]).abs() < 1e-12
                    && (a[1] - b[1]).abs() < 1e-12
                    && (a[2] - b[2]).abs() < 1e-12
            );
        }
        assert!(placed.in_frame([2.0, 0.0, 3.0], &turn, at).is_none());
    }

    #[test]
    fn a_dense_mesh_gives_a_coarser_hull_rather_than_none() {
        // 20 000 points on a unit ball (a Fibonacci lattice): too many corners for one hull, so
        // a coarser one within the caps, with most of the ball's volume.
        let n = 20_000;
        let golden = std::f64::consts::PI * (3.0 - 5.0_f64.sqrt());
        let mut points = Vec::with_capacity(n);
        for i in 0..n {
            let y = 1.0 - 2.0 * (i as f64 + 0.5) / n as f64;
            let r = (1.0 - y * y).sqrt();
            let theta = golden * i as f64;
            points.push([r * theta.pcos(), y, r * theta.psin()]);
        }
        assert!(matches!(
            ConvexHull::build(&decimate(&points, MAX_HULL_POINTS)),
            Err(HullError::TooManyVertices(_))
        ));
        let hull = ConvexHull::of_mesh(&points).unwrap();
        assert!(hull.is_valid());
        assert!(
            hull.points().len() <= MAX_HULL_VERTICES,
            "{}",
            hull.points().len()
        );
        assert!(hull.volume_m3() > 3.3, "{}", hull.volume_m3());
        assert!(hull.volume_m3() < 4.19, "{}", hull.volume_m3());
        // The same points in another order: the same hull.
        let mut reversed = points.clone();
        reversed.reverse();
        assert_eq!(ConvexHull::of_mesh(&reversed).unwrap(), hull);
        // A small mesh is hulled as it is, and a flat one is still flat.
        assert_eq!(
            ConvexHull::of_mesh(&cube()).unwrap(),
            ConvexHull::build(&cube()).unwrap()
        );
        assert!(matches!(
            ConvexHull::of_mesh(&[
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 1.0],
                [0.5, 0.0, 0.5]
            ]),
            Err(HullError::Flat)
        ));
    }
}
