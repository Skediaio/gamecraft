//! What is solid of one thing, apart from the physics world: its colliders as the document or
//! the running world gives them ([`crate::colliders`]), to ask whether two things would stand in
//! each other ([`Block::overlaps`]) and what a thing would stand on ([`Block::top_under`]). What
//! [`crate::placement`] reads, for a world the physics holds nothing of as for one that plays:
//! both are asked the same way, so both answer the same.
//!
//! A triangle mesh is walked triangle by triangle, by its bounds first, and no tree is built for
//! it: a question reads it once, and building the library's tree costs far more than one walk.

use super::{
    Aabb, BoundingVolume, CharacterCapsule, DefaultQueryDispatcher, LibraryPose, QueryDispatcher,
    Ray, SharedShape, Skip, Triangle, Vector, contact, hull_shared, library_pose, vector,
};
use super::{Pose, Shape};
use crate::colliders::{self, BodySpec, Fixed};
use gamecraft_math::{Orientation, Portable};
use gamecraft_world::{ConvexHull, Entity, HeightField, World, inside_outline};

/// Most pairs of triangles two meshes are asked for. Two meshes with more between them count as
/// standing in each other: a place that cannot be shown free is not called free.
const MAX_TRIANGLE_PAIRS: usize = 2_000_000;
/// The least a measure of a collider keeps when it is taken in: a board thinner than twice the
/// margin stays a board.
const LEAST_SHARE: f64 = 0.5;
/// How far from a whole number the turns of a closed mesh round a point may come out by rounding:
/// a doorway seen from a kilometre away leaves out more.
const CLOSED_ERROR: f64 = 1.0e-9;

/// The work of a question, counted (AGENTS.md rule 18).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tally {
    /// Pairs of colliders asked of the library.
    pub(crate) pairs: usize,
    /// Triangles of meshes looked at.
    pub(crate) triangles: usize,
}

impl Tally {
    fn pair(&mut self) {
        self.pairs = self.pairs.saturating_add(1);
    }

    fn triangles(&mut self, n: usize) {
        self.triangles = self.triangles.saturating_add(n);
    }
}

/// A convex collider where it stands.
struct Solid {
    shape: SharedShape,
    at: LibraryPose,
    bounds: Aabb,
}

/// A mesh of triangles, in world axes.
struct Surface {
    corners: Vec<Vector>,
    faces: Vec<[u32; 3]>,
    /// The faces near the place asked about ([`Block::clip`]); all of them while `None`.
    near: Option<Vec<[u32; 3]>>,
    bounds: Aabb,
}

/// The room inside a prism: a solid block, of which the library holds only the skin.
struct Room {
    position: [f64; 3],
    orientation: Orientation,
    rings: Vec<Vec<[f64; 2]>>,
    low: f64,
    high: f64,
}

/// The colliders of one entity, in world axes.
pub(crate) struct Block {
    solids: Vec<Solid>,
    surfaces: Vec<Surface>,
    rooms: Vec<Room>,
    bounds: Aabb,
}

/// A size taken in by `margin` on each side, at least [`LEAST_SHARE`] of what it was.
fn taken_in(half: f64, margin: f64) -> f64 {
    (half - margin).max(half * LEAST_SHARE)
}

/// `points` taken in by `margin` towards the middle of the box around them, axis by axis.
fn drawn_in(points: &[[f64; 3]], margin: f64) -> Vec<[f64; 3]> {
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for point in points {
        for ((lo, hi), v) in lo.iter_mut().zip(hi.iter_mut()).zip(point) {
            *lo = lo.min(*v);
            *hi = hi.max(*v);
        }
    }
    let share = |lo: f64, hi: f64| {
        let half = (hi - lo) * 0.5;
        if half > 0.0 {
            taken_in(half, margin) / half
        } else {
            1.0
        }
    };
    points
        .iter()
        .map(|point| {
            let mut out = *point;
            for ((v, lo), hi) in out.iter_mut().zip(lo).zip(hi) {
                let middle = (lo + hi) * 0.5;
                *v = middle + (*v - middle) * share(lo, hi);
            }
            out
        })
        .collect()
}

impl Block {
    /// The colliders of `entity` where it stands, its fixed ones or those of its body, each
    /// taken in by `margin` metres on every side (0: as they are). `None` for a character
    /// ([`Block::capsule`]) and for what has no collider: nothing solid. `ground` as
    /// [`colliders::fixed`] takes it.
    pub(crate) fn of(
        world: &World,
        entity: &Entity,
        ground: Option<&HeightField>,
        margin: f64,
    ) -> Option<Block> {
        if entity.character().is_some() {
            return None;
        }
        let mut block = Block::empty();
        if entity.body().is_some() {
            block.put_body(&colliders::dynamic(world, entity).ok()?, margin);
        } else {
            match colliders::fixed(world, entity, ground)? {
                Fixed::Shape { pose, shape, at } => {
                    let at = library_pose(pose) * LibraryPose::from_translation(vector(at));
                    block.put_shape(&shape, at, margin);
                }
                Fixed::Boxes { boxes, .. } => block.put_boxes(&boxes, margin),
                Fixed::Hulls { hulls, mounted } => {
                    for hull in &hulls {
                        block.put_hull(hull, LibraryPose::identity(), margin);
                    }
                    block.put_boxes(&mounted, margin);
                }
                Fixed::Meshes { meshes, mounted } => {
                    for mesh in &meshes {
                        block.put_mesh(&mesh.positions, &mesh.indices, margin);
                    }
                    block.put_boxes(&mounted, margin);
                }
                Fixed::Prism { pose, mesh } => {
                    let pose = library_pose(pose);
                    let corners: Vec<[f64; 3]> = mesh
                        .positions
                        .iter()
                        .map(|p| (pose * vector(*p)).to_array())
                        .collect();
                    let ys = || mesh.positions.iter().map(|p| p[1]);
                    block.rooms.push(Room {
                        position: entity.position,
                        orientation: entity.orientation(),
                        rings: entity
                            .shape()
                            .map(|shape| shape.prism_rings(entity.scale))
                            .unwrap_or_default(),
                        low: ys().fold(f64::INFINITY, f64::min),
                        high: ys().fold(f64::NEG_INFINITY, f64::max),
                    });
                    block.put_mesh(&corners, &mesh.indices, margin);
                }
            }
        }
        block.sound()
    }

    /// The capsule of a character, taken in by `margin`.
    pub(crate) fn capsule(capsule: &CharacterCapsule, margin: f64) -> Option<Block> {
        let mut block = Block::empty();
        let radius = taken_in(capsule.radius, margin);
        let (shape, at) = CharacterCapsule { radius, ..*capsule }.placed();
        block.put(shape, at);
        block.sound()
    }

    fn empty() -> Block {
        Block {
            solids: Vec::new(),
            surfaces: Vec::new(),
            rooms: Vec::new(),
            bounds: Aabb::new_invalid(),
        }
    }

    /// This block when there is something of it, all of it at a finite place.
    fn sound(self) -> Option<Block> {
        let (lo, hi) = self.bounds();
        lo.iter()
            .chain(&hi)
            .all(|v| v.is_finite())
            .then_some(self)
            .filter(|block| !(block.solids.is_empty() && block.surfaces.is_empty()))
    }

    fn put(&mut self, shape: SharedShape, at: LibraryPose) {
        let bounds = shape.compute_aabb(&at);
        self.bounds.merge(&bounds);
        self.solids.push(Solid { shape, at, bounds });
    }

    fn put_shape(&mut self, shape: &Shape, at: LibraryPose, margin: f64) {
        match shape {
            Shape::Cuboid { half } => {
                let [x, y, z] = half.map(|h| taken_in(h, margin));
                self.put(SharedShape::cuboid(x, y, z), at);
            }
            Shape::Ball { radius } => self.put(SharedShape::ball(taken_in(*radius, margin)), at),
            Shape::Cylinder {
                half_height,
                radius,
            } => self.put(
                SharedShape::cylinder(taken_in(*half_height, margin), taken_in(*radius, margin)),
                at,
            ),
            Shape::Convex { hull } => self.put_hull(hull, at, margin),
            Shape::Decomposed { hulls } => {
                for hull in hulls.iter() {
                    self.put_hull(hull, at, margin);
                }
            }
        }
    }

    fn put_hull(&mut self, hull: &ConvexHull, at: LibraryPose, margin: f64) {
        if margin <= 0.0 {
            self.put(hull_shared(hull), at);
            return;
        }
        let points: Vec<Vector> = drawn_in(hull.points(), margin)
            .into_iter()
            .map(vector)
            .collect();
        if let Some(polyhedron) = super::ConvexPolyhedron::from_convex_mesh(points, hull.faces()) {
            self.put(SharedShape::new(polyhedron), at);
        }
    }

    fn put_boxes(&mut self, boxes: &[(Pose, [f64; 3])], margin: f64) {
        for (pose, half) in boxes {
            self.put_shape(&Shape::Cuboid { half: *half }, library_pose(*pose), margin);
        }
    }

    fn put_body(&mut self, spec: &BodySpec, margin: f64) {
        let pose = library_pose(spec.pose);
        self.put_shape(
            &spec.shape,
            pose * LibraryPose::from_translation(vector(spec.at)),
            margin,
        );
        for mounted in &spec.mounted {
            self.put_shape(
                &Shape::Cuboid { half: mounted.half },
                pose * library_pose(mounted.pose),
                margin,
            );
        }
    }

    /// The triangles `indices` join in `positions`, in world axes; one that names a corner that
    /// is not there is left out.
    fn put_mesh(&mut self, positions: &[[f64; 3]], indices: &[u32], margin: f64) {
        let corners: Vec<Vector> = if margin > 0.0 {
            drawn_in(positions, margin)
                .into_iter()
                .map(vector)
                .collect()
        } else {
            positions.iter().map(|p| vector(*p)).collect()
        };
        let faces: Vec<[u32; 3]> = indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter(|face| face.iter().all(|i| (*i as usize) < corners.len()))
            .copied()
            .collect();
        if faces.is_empty() {
            return;
        }
        let mut bounds = Aabb::new_invalid();
        for corner in &corners {
            bounds.take_point(*corner);
        }
        self.bounds.merge(&bounds);
        self.surfaces.push(Surface {
            corners,
            faces,
            near: None,
            bounds,
        });
    }

    /// The box around it: its lowest corner and its highest.
    pub(crate) fn bounds(&self) -> ([f64; 3], [f64; 3]) {
        (self.bounds.mins.to_array(), self.bounds.maxs.to_array())
    }

    /// Lets go of the triangles that are nowhere in the box from `lo` to `hi`, so that what is
    /// asked in it does not walk a whole building each time.
    pub(crate) fn clip(&mut self, lo: [f64; 3], hi: [f64; 3], tally: &mut Tally) {
        let within = Aabb::new(vector(lo), vector(hi));
        for surface in &mut self.surfaces {
            tally.triangles(surface.faces.len());
            let corners = &surface.corners;
            let meets = |face: &&[u32; 3]| {
                let mut bounds = Aabb::new_invalid();
                for corner in face.iter().filter_map(|i| corners.get(*i as usize)) {
                    bounds.take_point(*corner);
                }
                bounds.intersects(&within)
            };
            surface.near = Some(surface.faces.iter().filter(meets).copied().collect());
        }
    }

    /// Raises it by `lift_m`.
    pub(crate) fn raise(&mut self, lift_m: f64) {
        let up = Vector::new(0.0, lift_m, 0.0);
        let raised = |bounds: &mut Aabb| {
            bounds.mins += up;
            bounds.maxs += up;
        };
        for solid in &mut self.solids {
            solid.at.translation += up;
            raised(&mut solid.bounds);
        }
        for surface in &mut self.surfaces {
            for corner in &mut surface.corners {
                *corner += up;
            }
            raised(&mut surface.bounds);
        }
        for room in &mut self.rooms {
            room.position[1] += lift_m;
        }
        raised(&mut self.bounds);
    }

    /// The rectangle on the ground under it, in a frame turned by `yaw`: how far it reaches
    /// along the frame's own x and z, lowest and highest, measured from the world's origin.
    pub(crate) fn rectangle(&self, yaw: Orientation) -> ([f64; 2], [f64; 2]) {
        let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
        let mut take = |x0: f64, x1: f64, z0: f64, z1: f64| {
            lo = [lo[0].min(x0), lo[1].min(z0)];
            hi = [hi[0].max(x1), hi[1].max(z1)];
        };
        let frame = LibraryPose::from_parts(
            Vector::ZERO,
            super::rotation({
                let q = yaw.quaternion();
                [q.x, q.y, q.z, q.w]
            }),
        );
        for solid in &self.solids {
            let bounds = solid.shape.compute_aabb(&frame.inv_mul(&solid.at));
            take(bounds.mins.x, bounds.maxs.x, bounds.mins.z, bounds.maxs.z);
        }
        for surface in &self.surfaces {
            for corner in &surface.corners {
                let [x, _, z] = yaw.unturn(corner.to_array());
                take(x, x, z, z);
            }
        }
        (lo, hi)
    }

    /// Whether the two stand in each other: colliders that go further into each other than
    /// touching, or one within the block of a prism or a closed mesh.
    pub(crate) fn overlaps(&self, other: &Block, tally: &mut Tally) -> bool {
        if !self.bounds.intersects(&other.bounds) {
            return false;
        }
        for one in &self.solids {
            for two in &other.solids {
                if one.bounds.intersects(&two.bounds) {
                    tally.pair();
                    if matches!(
                        contact(&one.at, &*one.shape, &two.at, &*two.shape, 0.0),
                        Ok(Some(c)) if c.dist < 0.0
                    ) {
                        return true;
                    }
                }
            }
        }
        for (block, meshed) in [(self, other), (other, self)] {
            for surface in &meshed.surfaces {
                if block.solids.iter().any(|solid| surface.meets(solid, tally)) {
                    return true;
                }
            }
        }
        for one in &self.surfaces {
            for two in &other.surfaces {
                if one.crosses(two, tally) {
                    return true;
                }
            }
        }
        self.surrounds(other, tally) || other.surrounds(self, tally)
    }

    /// Whether a part of `other` lies in the block of a prism of this one, or within a closed
    /// mesh of it: asked of a point of each part, since a part that does not cross the skin is
    /// wholly in or wholly out.
    fn surrounds(&self, other: &Block, tally: &mut Tally) -> bool {
        other
            .solids
            .iter()
            .map(|solid| solid.bounds.center())
            .chain(
                other
                    .surfaces
                    .iter()
                    .filter_map(|surface| surface.corners.first().copied()),
            )
            .any(|point| {
                self.rooms.iter().any(|room| room.holds(point.to_array()))
                    || self.surfaces.iter().any(|s| s.encloses(point, tally))
            })
    }

    /// The top of it under the point (`x`, `from`, `z`), no lower than `down_to`: where a thing
    /// let down there would stand. `None` where there is none, and where the point lies in it.
    pub(crate) fn top_under(
        &self,
        [x, z]: [f64; 2],
        from: f64,
        down_to: f64,
        tally: &mut Tally,
    ) -> Option<f64> {
        let point = Vector::new(x, from, z);
        let beside = |bounds: &Aabb| {
            x < bounds.mins.x || x > bounds.maxs.x || z < bounds.mins.z || z > bounds.maxs.z
        };
        if beside(&self.bounds) || self.rooms.iter().any(|room| room.holds(point.to_array())) {
            return None;
        }
        let mut top: Option<f64> = None;
        let mut met = |y: f64| {
            if y.is_finite() && y >= down_to && y <= from {
                top = Some(top.map_or(y, |t| t.max(y)));
            }
        };
        let ray = Ray::new(point, Vector::new(0.0, -1.0, 0.0));
        for solid in &self.solids {
            if beside(&solid.bounds) {
                continue;
            }
            tally.pair();
            if solid.shape.contains_point(&solid.at, point) {
                return None;
            }
            if let Some(way) =
                solid
                    .shape
                    .cast_ray(&solid.at, &ray, (from - down_to).max(0.0), true)
            {
                met(from - way);
            }
        }
        for surface in &self.surfaces {
            if beside(&surface.bounds) {
                continue;
            }
            tally.triangles(surface.near().len());
            for triangle in surface.triangles() {
                if let Some(y) = height_on(&triangle, x, z) {
                    met(y);
                }
            }
        }
        top
    }
}

impl Room {
    /// Whether `point` lies in the block: over its outline and not over a hole of it, between
    /// its foot and its roof.
    fn holds(&self, point: [f64; 3]) -> bool {
        let mut rel = point;
        for (v, at) in rel.iter_mut().zip(self.position) {
            *v -= at;
        }
        let [x, y, z] = self.orientation.unturn(rel);
        y > self.low
            && y < self.high
            && self
                .rings
                .iter()
                .filter(|ring| inside_outline([x, z], ring))
                .count()
                % 2
                == 1
    }
}

impl Surface {
    fn near(&self) -> &[[u32; 3]] {
        self.near.as_deref().unwrap_or(&self.faces)
    }

    fn triangles_of<'a>(&'a self, faces: &'a [[u32; 3]]) -> impl Iterator<Item = Triangle> + 'a {
        faces.iter().filter_map(|&[a, b, c]| {
            let corner = |i: u32| self.corners.get(i as usize).copied();
            Some(Triangle::new(corner(a)?, corner(b)?, corner(c)?))
        })
    }

    fn triangles(&self) -> impl Iterator<Item = Triangle> + '_ {
        self.triangles_of(self.near())
    }

    /// Whether the mesh is closed round `point`: how often it winds round it, the sum of the
    /// solid angles of its triangles (A. van Oosterom and J. Strackee, 1983) over the whole
    /// sphere, is a whole number other than 0. A mesh with an opening, the walls of a house with
    /// a doorway in them, covers less than the whole sphere from anywhere, so nobody is refused
    /// a place in a room for the walls round it; a rock is closed, and nothing stands in it.
    fn encloses(&self, point: Vector, tally: &mut Tally) -> bool {
        if !self.bounds.contains_local_point(point) {
            return false;
        }
        tally.triangles(self.faces.len());
        let turns: f64 = self
            .triangles_of(&self.faces)
            .map(|t| {
                let (a, b, c) = (t.a - point, t.b - point, t.c - point);
                let (la, lb, lc) = (a.length(), b.length(), c.length());
                let over = a.dot(b.cross(c));
                let under = la * lb * lc + a.dot(b) * lc + b.dot(c) * la + c.dot(a) * lb;
                over.patan2(under)
            })
            .sum::<f64>()
            / (2.0 * core::f64::consts::PI);
        turns.abs() > 0.5 && (turns - turns.round()).abs() < CLOSED_ERROR
    }

    /// Whether `solid` goes into any of its triangles.
    fn meets(&self, solid: &Solid, tally: &mut Tally) -> bool {
        if !self.bounds.intersects(&solid.bounds) {
            return false;
        }
        tally.triangles(self.near().len());
        let skip = Skip {
            probe: &*solid.shape,
            pose: &solid.at,
        };
        self.triangles().any(|triangle| {
            let bounds = triangle.local_aabb();
            if !bounds.intersects(&solid.bounds) || skip.by_bounds(&bounds) || skip.whole(&triangle)
            {
                return false;
            }
            tally.pair();
            matches!(
                DefaultQueryDispatcher.contact(&solid.at, &triangle, &*solid.shape, 0.0),
                Ok(Some(c)) if c.dist < 0.0
            )
        })
    }

    /// Whether a triangle of the one goes through a triangle of the other.
    fn crosses(&self, other: &Surface, tally: &mut Tally) -> bool {
        if !self.bounds.intersects(&other.bounds) {
            return false;
        }
        tally.triangles(self.near().len().saturating_add(other.near().len()));
        let near = |of: &Surface, to: &Aabb| -> Vec<(Triangle, Aabb)> {
            of.triangles()
                .map(|t| (t, t.local_aabb()))
                .filter(|(_, bounds)| bounds.intersects(to))
                .collect()
        };
        let (ours, theirs) = (near(self, &other.bounds), near(other, &self.bounds));
        if ours.len().saturating_mul(theirs.len()) > MAX_TRIANGLE_PAIRS {
            return true;
        }
        ours.iter().any(|(one, around)| {
            theirs.iter().any(|(two, bounds)| {
                around.intersects(bounds) && {
                    tally.pair();
                    cut(one, two) || cut(two, one)
                }
            })
        })
    }
}

/// Whether an edge of `one` goes through `two`: from one side of its plane to the other, within
/// its three edges. Two that only touch, or lie in one plane, do not.
fn cut(one: &Triangle, two: &Triangle) -> bool {
    let side = |a: Vector, b: Vector, c: Vector, d: Vector| (b - a).cross(c - a).dot(d - a);
    [(one.a, one.b), (one.b, one.c), (one.c, one.a)]
        .into_iter()
        .any(|(p, q)| {
            let (from, to) = (side(two.a, two.b, two.c, p), side(two.a, two.b, two.c, q));
            if from * to >= 0.0 {
                return false;
            }
            let (u, v, w) = (
                side(p, q, two.a, two.b),
                side(p, q, two.b, two.c),
                side(p, q, two.c, two.a),
            );
            (u >= 0.0 && v >= 0.0 && w >= 0.0) || (u <= 0.0 && v <= 0.0 && w <= 0.0)
        })
}

/// How high `triangle` is over the point (`x`, `z`) of the ground plane; `None` beside it and
/// for one that stands upright.
fn height_on(triangle: &Triangle, x: f64, z: f64) -> Option<f64> {
    let (a, b, c) = (triangle.a, triangle.b, triangle.c);
    let area =
        |p: Vector, q: Vector, r: [f64; 2]| (q.x - p.x) * (r[1] - p.z) - (q.z - p.z) * (r[0] - p.x);
    let whole = area(a, b, [c.x, c.z]);
    if whole == 0.0 {
        return None;
    }
    let at = [x, z];
    let (wc, wa, wb) = (
        area(a, b, at) / whole,
        area(b, c, at) / whole,
        area(c, a, at) / whole,
    );
    (wa >= 0.0 && wb >= 0.0 && wc >= 0.0).then_some(a.y * wa + b.y * wb + c.y * wc)
}
