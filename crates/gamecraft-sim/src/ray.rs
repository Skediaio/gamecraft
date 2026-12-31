//! Ray maths, one implementation for the engine's queries (`query.raycast`,
//! `query.line_of_sight`) and the simulation (projectile hits, perception): a ray against a box
//! turned any way an entity is, a sphere, a capped cylinder and a capsule, upright or turned
//! with a tilted entity, and [`cast`] and
//! [`line_of_sight`] against the terrain, every entity's `shape`, every model's collider boxes
//! (and the triangles of a `trimesh` collider, [`cut_mesh`]) and the surface of every `road`
//! ([`gamecraft_world::raycast_roads`]); a plant only where the
//! caller says what to hit ([`PlantCylinder`]: the engine's queries with `plants: true`; a
//! round, at the trunk of every standing plant that has one). The
//! leaves are no wall to a ray: what they take away from a line of sight is
//! [`crate::vegetation::visibility`], beside the hit. Pure
//! `f64` functions,
//! deterministic (sines through [`gamecraft_math::Portable`]), never panicking: every division
//! and square root is guarded and a non-finite result is a miss.
//!
//! **A ray that starts inside a shape** (or on its surface) hits it at distance 0, with the
//! normal pointing back along the ray (`-direction`): the ray is blocked where it starts.
//!
//! For what goes through a solid (a projectile through a wall, `combat` docs) the `cut_*`
//! functions also say where the ray leaves it ([`Cut`]), and [`strike_in`] says what the
//! surface it met is made of ([`Strike`]).

use crate::index::{Reach, SpatialIndex, Standing};
use crate::placed;
use crate::solid::Solids;
use gamecraft_math::Orientation;
use gamecraft_world::{
    Entity, EntityId, HeightField, ModelPart, Road, Shape, ShapeKind, TriMesh, World,
    prism::contains, raycast_roads,
};

/// Where a ray meets a shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    /// Distance along the ray, metres, from 0.
    pub distance_m: f64,
    /// Unit outward normal of the surface at the hit, world axes.
    pub normal: [f64; 3],
}

/// Where a ray enters and leaves a solid: for what goes through it (a projectile through a
/// wall). The path through the solid is `exit.distance_m - hit.distance_m` long along the ray.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    /// The entry: where along the ray, and the outward normal of the surface there (the hit a
    /// query reports).
    pub hit: RayHit,
    /// The exit: where along the ray it leaves the solid again, and the outward normal of the
    /// face it leaves through. At least as far as the entry; the same point for a ray that
    /// starts on the surface and leaves, or when the exit cannot be measured.
    pub exit: RayHit,
}

impl Cut {
    /// The cut of an entry and an exit; an exit that is not ahead of the entry is the entry.
    fn new(hit: RayHit, exit: RayHit) -> Cut {
        if exit.distance_m >= hit.distance_m {
            Cut { hit, exit }
        } else {
            Cut {
                hit,
                exit: RayHit {
                    distance_m: hit.distance_m,
                    normal: hit.normal,
                },
            }
        }
    }

    /// The length of the path through the solid, metres.
    pub fn chord_m(&self) -> f64 {
        self.exit.distance_m - self.hit.distance_m
    }
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    let [ax, ay, az] = a;
    let [bx, by, bz] = b;
    [ax - bx, ay - by, az - bz]
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    let [ax, ay, az] = a;
    let [bx, by, bz] = b;
    ax * bx + ay * by + az * bz
}

/// The point `origin + t * direction`.
pub fn along(origin: [f64; 3], direction: [f64; 3], t: f64) -> [f64; 3] {
    let [ox, oy, oz] = origin;
    let [dx, dy, dz] = direction;
    [ox + t * dx, oy + t * dy, oz + t * dz]
}

/// `v` scaled to length 1; `None` for a zero or non-finite vector. Scaled by its largest
/// component first, so very large and very small finite vectors work.
pub fn normalize(v: [f64; 3]) -> Option<[f64; 3]> {
    let [x, y, z] = v;
    let m = x.abs().max(y.abs()).max(z.abs());
    if !(m.is_finite() && m > 0.0) {
        return None;
    }
    let (x, y, z) = (x / m, y / m, z / m);
    let len = (x * x + y * y + z * z).sqrt();
    if !(len.is_finite() && len > 0.0) {
        return None;
    }
    let n = [x / len, y / len, z / len];
    n.iter().all(|c| c.is_finite()).then_some(n)
}

/// A hit only when its distance is finite and not negative and its normal finite.
fn finish(t: f64, normal: [f64; 3]) -> Option<RayHit> {
    (t.is_finite() && t >= 0.0 && normal.iter().all(|c| c.is_finite())).then_some(RayHit {
        distance_m: t,
        normal,
    })
}

/// The hit of a ray that starts inside a shape.
fn inside(direction: [f64; 3]) -> Option<RayHit> {
    let [dx, dy, dz] = direction;
    finish(0.0, [-dx, -dy, -dz])
}

/// A ray from `origin` along `direction` (any non-zero length) against a box of half-extents
/// `half` centred on `center` and turned `yaw_deg` about +Y (counter-clockwise seen from
/// above): [`cut_box`] without the exit.
pub fn ray_box(
    origin: [f64; 3],
    direction: [f64; 3],
    center: [f64; 3],
    half: [f64; 3],
    yaw_deg: f64,
) -> Option<RayHit> {
    ray_box_oriented(origin, direction, center, half, Orientation::yaw(yaw_deg))
}

/// A ray from `origin` along `direction` (any non-zero length) against a box of half-extents
/// `half` centred on `center` and turned like an entity by `orientation` (yaw, pitch, roll).
/// The ray is turned into the box's own frame by the inverse of its turn and cut by the three
/// slabs; the normal comes back in world axes. A box with only a yaw is cut by the sines and
/// cosines of the yaw, as it always was.
pub fn ray_box_oriented(
    origin: [f64; 3],
    direction: [f64; 3],
    center: [f64; 3],
    half: [f64; 3],
    orientation: Orientation,
) -> Option<RayHit> {
    cut_box_oriented(origin, direction, center, half, orientation).map(|cut| cut.hit)
}

/// A ray against the same box turned `yaw_deg` about +Y only: [`cut_box_oriented`] with
/// [`Orientation::yaw`].
pub fn cut_box(
    origin: [f64; 3],
    direction: [f64; 3],
    center: [f64; 3],
    half: [f64; 3],
    yaw_deg: f64,
) -> Option<Cut> {
    cut_box_oriented(origin, direction, center, half, Orientation::yaw(yaw_deg))
}

/// A ray against the same box turned like an entity by `orientation` (yaw, pitch, roll), with
/// where it leaves it again. The ray is turned into the box's own frame by the inverse of its
/// turn and cut by the three slabs: the last slab it enters is the entry, with its face's
/// outward normal; the first slab it leaves is the exit, with that face's outward normal. A
/// ray that starts inside (or on the surface) enters at distance 0.
pub fn cut_box_oriented(
    origin: [f64; 3],
    direction: [f64; 3],
    center: [f64; 3],
    half: [f64; 3],
    orientation: Orientation,
) -> Option<Cut> {
    let dir = normalize(direction)?;
    // Local from world is the inverse of the turn; world from local the turn itself.
    let to_local = |v: [f64; 3]| orientation.unturn(v);
    let to_world = |v: [f64; 3]| orientation.turn(v);
    let o = to_local(sub(origin, center));
    let d = to_local(dir);
    let mut t_near = f64::NEG_INFINITY;
    let mut t_far = f64::INFINITY;
    let mut entry: Option<(usize, f64)> = None;
    let mut leaving: Option<(usize, f64)> = None;
    for (axis, ((o, d), h)) in o.into_iter().zip(d).zip(half).enumerate() {
        if d == 0.0 {
            if o < -h || o > h {
                return None;
            }
            continue;
        }
        let t1 = (-h - o) / d;
        let t2 = (h - o) / d;
        // Entering through the -h face (normal -axis) when moving towards +, else the +h face;
        // leaving through the other one.
        let (ta, tb, sign) = if t1 <= t2 {
            (t1, t2, -1.0)
        } else {
            (t2, t1, 1.0)
        };
        if ta > t_near {
            t_near = ta;
            entry = Some((axis, sign));
        }
        if tb < t_far {
            t_far = tb;
            leaving = Some((axis, -sign));
        }
    }
    if t_near.is_nan() || t_far.is_nan() || t_near > t_far || t_far < 0.0 {
        return None;
    }
    let face = |local: [f64; 3]| to_world(local);
    let outward = |axis: usize, sign: f64| match axis {
        0 => [sign, 0.0, 0.0],
        1 => [0.0, sign, 0.0],
        _ => [0.0, 0.0, sign],
    };
    let exit = leaving.and_then(|(axis, sign)| finish(t_far, face(outward(axis, sign))));
    let Some((axis, sign)) = entry else {
        // Every direction component is zero in the box frame: cannot happen for a unit ray,
        // but an origin inside every slab is inside the box.
        let hit = inside(dir)?;
        return Some(Cut::new(hit, exit.unwrap_or(hit)));
    };
    if t_near <= 0.0 {
        let hit = inside(dir)?;
        return Some(Cut::new(hit, exit.unwrap_or(hit)));
    }
    Some(Cut::new(finish(t_near, face(outward(axis, sign)))?, exit?))
}

/// A ray against a sphere of `radius` around `center`: [`cut_sphere`] without the exit.
pub fn ray_sphere(
    origin: [f64; 3],
    direction: [f64; 3],
    center: [f64; 3],
    radius: f64,
) -> Option<RayHit> {
    cut_sphere(origin, direction, center, radius).map(|cut| cut.hit)
}

/// A ray against the same sphere, with where it leaves it again: the far root of the same
/// quadratic. A ray that starts inside enters at distance 0.
pub fn cut_sphere(
    origin: [f64; 3],
    direction: [f64; 3],
    center: [f64; 3],
    radius: f64,
) -> Option<Cut> {
    let dir = normalize(direction)?;
    if !(radius.is_finite() && radius > 0.0) {
        return None;
    }
    let oc = sub(origin, center);
    let b = dot(oc, dir);
    let c = dot(oc, oc) - radius * radius;
    if c <= 0.0 {
        let hit = inside(dir)?;
        let far = -b + (b * b - c).sqrt();
        return Some(Cut::new(
            hit,
            exit_at(origin, dir, far, center).unwrap_or(hit),
        ));
    }
    if b > 0.0 {
        // Outside and moving away.
        return None;
    }
    let disc = b * b - c;
    if disc.is_nan() || disc < 0.0 {
        return None;
    }
    let t = -b - disc.sqrt();
    let normal = normalize(sub(along(origin, dir, t), center))?;
    let hit = finish(t, normal)?;
    let far = -b + disc.sqrt();
    Some(Cut::new(
        hit,
        exit_at(origin, dir, far, center).unwrap_or(hit),
    ))
}

/// The exit through a sphere's surface: the point `far` along the ray, with the normal there.
fn exit_at(origin: [f64; 3], dir: [f64; 3], far: f64, center: [f64; 3]) -> Option<RayHit> {
    let normal = normalize(sub(along(origin, dir, far), center))?;
    finish(far, normal)
}

/// A ray against an upright cylinder of `radius` and `height` whose bottom cap is centred on
/// `base`, with flat caps: [`cut_cylinder`] without the exit.
pub fn ray_cylinder(
    origin: [f64; 3],
    direction: [f64; 3],
    base: [f64; 3],
    radius: f64,
    height: f64,
) -> Option<RayHit> {
    cut_cylinder(origin, direction, base, radius, height).map(|cut| cut.hit)
}

/// A ray against the same cylinder, with where it leaves it again. The cylinder is convex, so
/// the ray is inside it over one stretch of its length: the nearest crossing of its surface
/// (the side or a cap) is the entry and the farthest the exit. A ray that starts inside enters
/// at distance 0.
pub fn cut_cylinder(
    origin: [f64; 3],
    direction: [f64; 3],
    base: [f64; 3],
    radius: f64,
    height: f64,
) -> Option<Cut> {
    let dir = normalize(direction)?;
    if !(radius.is_finite() && radius > 0.0 && height.is_finite() && height > 0.0) {
        return None;
    }
    let [ox, oy, oz] = sub(origin, base);
    let [dx, dy, dz] = dir;
    let r2 = radius * radius;
    if ox * ox + oz * oz <= r2 && (0.0..=height).contains(&oy) {
        let hit = inside(dir)?;
        let mut far: Option<RayHit> = None;
        let mut consider = |t: f64, normal: [f64; 3]| {
            if let Some(crossing) = finish(t, normal)
                && far
                    .as_ref()
                    .is_none_or(|f| crossing.distance_m > f.distance_m)
            {
                far = Some(crossing);
            }
        };
        crossings([ox, oy, oz], [dx, dy, dz], r2, height, &mut consider);
        return Some(Cut::new(hit, far.unwrap_or(hit)));
    }
    let mut entry: Option<RayHit> = None;
    let mut exit: Option<RayHit> = None;
    let mut consider = |t: f64, normal: [f64; 3]| {
        if let Some(crossing) = finish(t, normal) {
            if entry
                .as_ref()
                .is_none_or(|e| crossing.distance_m < e.distance_m)
            {
                entry = Some(crossing);
            }
            if exit
                .as_ref()
                .is_none_or(|e| crossing.distance_m > e.distance_m)
            {
                exit = Some(crossing);
            }
        }
    };
    crossings([ox, oy, oz], [dx, dy, dz], r2, height, &mut consider);
    Some(Cut::new(entry?, exit?))
}

/// Every crossing of the surface of an upright cylinder of `radius` squared `r2` and `height`
/// standing on the origin, by the ray from `(ox, oy, oz)` along `(dx, dy, dz)`: the side's two
/// roots where they lie between the caps, then the two cap planes where they lie inside the
/// disc. Each goes to `consider` with the outward normal there.
fn crossings(
    o: [f64; 3],
    d: [f64; 3],
    r2: f64,
    height: f64,
    consider: &mut impl FnMut(f64, [f64; 3]),
) {
    let [ox, oy, oz] = o;
    let [dx, dy, dz] = d;
    // The side: |(o + t d).xz| = r.
    let a = dx * dx + dz * dz;
    if a > 0.0 {
        let b = ox * dx + oz * dz;
        let c = ox * ox + oz * oz - r2;
        let disc = b * b - a * c;
        if disc >= 0.0 {
            let root = disc.sqrt();
            for t in [(-b - root) / a, (-b + root) / a] {
                let y = oy + t * dy;
                if t >= 0.0 && (0.0..=height).contains(&y) {
                    let (px, pz) = (ox + t * dx, oz + t * dz);
                    if let Some(n) = normalize([px, 0.0, pz]) {
                        consider(t, n);
                    }
                }
            }
        }
    }
    // The caps.
    if dy != 0.0 {
        for (plane, ny) in [(0.0, -1.0), (height, 1.0)] {
            let t = (plane - oy) / dy;
            let (px, pz) = (ox + t * dx, oz + t * dz);
            if t >= 0.0 && px * px + pz * pz <= r2 {
                consider(t, [0.0, ny, 0.0]);
            }
        }
    }
}

/// A ray against a capped cylinder of `radius` and `height` whose bottom cap is centred on
/// `base`, turned like an entity by `orientation` (its axis is the entity's own +Y):
/// [`ray_cylinder`] with only a yaw.
pub fn ray_cylinder_oriented(
    origin: [f64; 3],
    direction: [f64; 3],
    base: [f64; 3],
    radius: f64,
    height: f64,
    orientation: Orientation,
) -> Option<RayHit> {
    cut_cylinder_oriented(origin, direction, base, radius, height, orientation).map(|cut| cut.hit)
}

/// A ray against the same cylinder turned like an entity by `orientation`, with where it
/// leaves it again: [`cut_cylinder`] with only a yaw. The ray is cut in the cylinder's own
/// frame, where it stands upright on the origin; the distances are the same there (the turn
/// keeps lengths), and the normals come back in world axes.
pub fn cut_cylinder_oriented(
    origin: [f64; 3],
    direction: [f64; 3],
    base: [f64; 3],
    radius: f64,
    height: f64,
    orientation: Orientation,
) -> Option<Cut> {
    if orientation.is_upright() {
        return cut_cylinder(origin, direction, base, radius, height);
    }
    let dir = normalize(direction)?;
    // The ray in the cylinder's own frame, where it stands upright on the origin.
    let cut = cut_cylinder(
        orientation.unturn(sub(origin, base)),
        orientation.unturn(dir),
        [0.0; 3],
        radius,
        height,
    )?;
    Some(Cut::new(
        finish(cut.hit.distance_m, orientation.turn(cut.hit.normal))?,
        finish(cut.exit.distance_m, orientation.turn(cut.exit.normal))?,
    ))
}

/// A ray against a capsule: the points within `radius` of the segment from `a` to `b`. A ray
/// that starts inside hits at distance 0.
pub fn ray_capsule(
    origin: [f64; 3],
    direction: [f64; 3],
    a: [f64; 3],
    b: [f64; 3],
    radius: f64,
) -> Option<RayHit> {
    let dir = normalize(direction)?;
    if !(radius.is_finite() && radius > 0.0) {
        return None;
    }
    let ba = sub(b, a);
    let oa = sub(origin, a);
    let baba = dot(ba, ba);
    // The point of the axis nearest to `p`.
    let nearest = |p: [f64; 3]| {
        let t = if baba > 0.0 {
            (dot(sub(p, a), ba) / baba).clamp(0.0, 1.0)
        } else {
            0.0
        };
        along(a, ba, t)
    };
    let inside_sq = {
        let d = sub(origin, nearest(origin));
        dot(d, d)
    };
    if inside_sq <= radius * radius {
        return inside(dir);
    }
    let mut best: Option<f64> = None;
    let mut consider = |t: f64| {
        if t.is_finite() && t >= 0.0 && best.is_none_or(|b| t < b) {
            best = Some(t);
        }
    };
    // The side: the infinite cylinder around the axis, cut to the segment.
    if baba > 0.0 {
        let bard = dot(ba, dir);
        let baoa = dot(ba, oa);
        let rdoa = dot(dir, oa);
        let oaoa = dot(oa, oa);
        let qa = baba - bard * bard;
        let qb = baba * rdoa - baoa * bard;
        let qc = baba * oaoa - baoa * baoa - radius * radius * baba;
        let h = qb * qb - qa * qc;
        if qa > 0.0 && h >= 0.0 {
            let t = (-qb - h.sqrt()) / qa;
            let y = baoa + t * bard;
            if y > 0.0 && y < baba {
                consider(t);
            }
        }
    }
    // The two caps.
    for end in [a, b] {
        if let Some(hit) = ray_sphere(origin, dir, end, radius) {
            consider(hit.distance_m);
        }
    }
    let t = best?;
    let point = along(origin, dir, t);
    let normal = normalize(sub(point, nearest(point)))?;
    finish(t, normal)
}

/// A ray against the same capsule, with where it leaves it again: the farthest crossing of
/// its surface (the side's second root where it lies within the segment, or a cap's far
/// root). A capsule is convex, so the ray is inside it over one stretch of its length: the
/// nearest crossing is the entry ([`ray_capsule`]) and the farthest the exit. A ray that starts
/// inside enters at distance 0.
pub fn cut_capsule(
    origin: [f64; 3],
    direction: [f64; 3],
    a: [f64; 3],
    b: [f64; 3],
    radius: f64,
) -> Option<Cut> {
    let dir = normalize(direction)?;
    if !(radius.is_finite() && radius > 0.0) {
        return None;
    }
    let ba = sub(b, a);
    let oa = sub(origin, a);
    let baba = dot(ba, ba);
    // The point of the axis nearest to `p`.
    let nearest = |p: [f64; 3]| {
        let t = if baba > 0.0 {
            (dot(sub(p, a), ba) / baba).clamp(0.0, 1.0)
        } else {
            0.0
        };
        along(a, ba, t)
    };
    let surface = |t: f64| -> Option<RayHit> {
        let point = along(origin, dir, t);
        finish(t, normalize(sub(point, nearest(point)))?)
    };
    let starts_inside = {
        let d = sub(origin, nearest(origin));
        dot(d, d) <= radius * radius
    };
    let mut entry: Option<RayHit> = None;
    let mut exit: Option<RayHit> = None;
    let mut consider = |hit: Option<RayHit>| {
        if let Some(hit) = hit {
            if entry.as_ref().is_none_or(|e| hit.distance_m < e.distance_m) {
                entry = Some(hit);
            }
            if exit.as_ref().is_none_or(|e| hit.distance_m > e.distance_m) {
                exit = Some(hit);
            }
        }
    };
    // The side: the infinite cylinder around the axis, cut to the segment.
    if baba > 0.0 {
        let bard = dot(ba, dir);
        let baoa = dot(ba, oa);
        let rdoa = dot(dir, oa);
        let oaoa = dot(oa, oa);
        let qa = baba - bard * bard;
        let qb = baba * rdoa - baoa * bard;
        let qc = baba * oaoa - baoa * baoa - radius * radius * baba;
        let h = qb * qb - qa * qc;
        if qa > 0.0 && h >= 0.0 {
            let root = h.sqrt();
            for t in [(-qb - root) / qa, (-qb + root) / qa] {
                let y = baoa + t * bard;
                if y > 0.0 && y < baba {
                    consider(surface(t));
                }
            }
        }
    }
    // The two caps.
    for end in [a, b] {
        if let Some(cut) = cut_sphere(origin, dir, end, radius) {
            consider(Some(cut.hit));
            consider(Some(cut.exit));
        }
    }
    if starts_inside {
        let hit = inside(dir)?;
        return Some(Cut::new(hit, exit.unwrap_or(hit)));
    }
    Some(Cut::new(entry?, exit?))
}

/// A ray against a prism in its own frame: the triangles of its surface over `rings` (as
/// [`gamecraft_world::prism::rings_of`] gives them), from the floor at y = 0 to the roof at
/// y = `height`, and a ray in that frame. Where it enters and where it leaves again, each
/// with the outward normal of the wall, the roof or the floor met. A ray that starts inside
/// (or on the surface) enters at distance 0. `None` for a ray that misses, has no direction,
/// or a prism without height.
pub fn cut_prism(
    origin: [f64; 3],
    direction: [f64; 3],
    rings: &[Vec<[f64; 2]>],
    height: f64,
) -> Option<Cut> {
    cut_prism_on(origin, direction, rings, &[], height)
}

/// [`cut_prism`] of a prism on the terrain ([`gamecraft_world::prism::bottoms`]): the
/// height of the bottom under every corner of every ring, in the prism's own frame, the
/// roof still at `height`. A wall runs from the bottom under its one end to the bottom
/// under its other, straight between, and stays vertical; the floor is the ground under
/// it, which the terrain's own hit answers, so no floor is cut. Empty bottoms are a prism
/// on its base.
pub fn cut_prism_on(
    origin: [f64; 3],
    direction: [f64; 3],
    rings: &[Vec<[f64; 2]>],
    bottoms: &[Vec<f64>],
    height: f64,
) -> Option<Cut> {
    let dir = normalize(direction)?;
    if !(height.is_finite() && height > 0.0) {
        return None;
    }
    // The bottom under ring `r`, point `i`: the base for a prism on its base, and never
    // above the roof.
    let under = |r: usize, i: usize| -> f64 {
        bottoms
            .get(r)
            .and_then(|under| under.get(i))
            .copied()
            .unwrap_or(0.0)
            .clamp(f64::MIN, height)
    };
    let lowest = bottoms.iter().flatten().fold(0.0_f64, |low, y| low.min(*y));
    let [ox, oy, oz] = origin;
    let mut hits: Vec<RayHit> = Vec::new();
    // The roof, and the floor of a prism on its base, where the ray meets their plane
    // within the outline.
    for (y, sign, cut_it) in [(0.0, -1.0, bottoms.is_empty()), (height, 1.0, true)] {
        if dir[1] == 0.0 || !cut_it {
            continue;
        }
        let t = (y - oy) / dir[1];
        let p = along(origin, dir, t);
        if contains(rings, [p[0], p[2]])
            && let Some(hit) = finish(t, [0.0, sign, 0.0])
        {
            hits.push(hit);
        }
    }
    // A wall per edge of every ring, from the bottom to the roof; its outward normal is the
    // right-hand one of the way along the edge (the solid is on the left, and the wall is
    // vertical wherever its bottom is).
    for (r, ring) in rings.iter().enumerate() {
        for (i, a) in ring.iter().enumerate() {
            let Some(b) = ring.get((i + 1) % ring.len().max(1)) else {
                continue;
            };
            let (ex, ez) = (b[0] - a[0], b[1] - a[1]);
            let length_sq = ex * ex + ez * ez;
            if !(length_sq.is_finite() && length_sq > 0.0) {
                continue;
            }
            let length = length_sq.sqrt();
            let normal = [ez / length, 0.0, -ex / length];
            let facing = dot(dir, normal);
            if facing == 0.0 {
                continue;
            }
            let t = ((a[0] - ox) * normal[0] + (a[1] - oz) * normal[2]) / facing;
            let p = along(origin, dir, t);
            let along_edge = ((p[0] - a[0]) * ex + (p[2] - a[1]) * ez) / length_sq;
            // The bottom of the wall where the ray meets it: between those of its ends.
            let next = (i + 1) % ring.len().max(1);
            let bottom = under(r, i) + (under(r, next) - under(r, i)) * along_edge;
            if (0.0..=1.0).contains(&along_edge)
                && (bottom..=height).contains(&p[1])
                && let Some(hit) = finish(t, normal)
            {
                hits.push(hit);
            }
        }
    }
    hits.sort_by(|x, y| x.distance_m.total_cmp(&y.distance_m));
    let starts_inside = (lowest..=height).contains(&oy) && contains(rings, [ox, oz]);
    // The entry: where the ray is when it starts inside, else the first surface it meets.
    let entry = if starts_inside {
        inside(dir)?
    } else {
        hits.first().copied()?
    };
    // The exit: the first surface ahead of the entry, so a ray through a courtyard measures
    // the wall it is in, not the whole building.
    let exit = hits
        .iter()
        .copied()
        .find(|hit| hit.distance_m > entry.distance_m + CUT_SAME_POINT_M)
        .unwrap_or(entry);
    Some(Cut::new(entry, exit))
}

/// A ray against a convex hull on the world axes ([`gamecraft_world::ConvexHull`]): its
/// corners and its triangles, each facing out. The ray is cut by the planes of the triangles:
/// the last plane it enters is the entry, with that triangle's outward normal; the first it
/// leaves is the exit. A hull is the intersection of its faces' half-spaces, so a point past
/// every entering plane and before every leaving one is inside. A ray that starts inside (or
/// on the surface) enters at distance 0; one that runs parallel to a face from outside it
/// misses. `None` for a ray without a direction or a hull without faces.
pub fn cut_convex(
    origin: [f64; 3],
    direction: [f64; 3],
    points: &[[f64; 3]],
    faces: &[[u32; 3]],
) -> Option<Cut> {
    let dir = normalize(direction)?;
    let [ox, oy, oz] = origin;
    let mut t_near = f64::NEG_INFINITY;
    let mut t_far = f64::INFINITY;
    let mut entry: Option<[f64; 3]> = None;
    let mut leaving: Option<[f64; 3]> = None;
    for face in faces {
        let corner = |i: u32| points.get(i as usize).copied();
        let (a, b, c) = (corner(face[0])?, corner(face[1])?, corner(face[2])?);
        let normal = cross3(sub(b, a), sub(c, a));
        let length = dot(normal, normal).sqrt();
        if length.is_nan() || length <= 0.0 {
            // A sliver with no plane of its own: the faces around it hold the hull.
            continue;
        }
        let facing = dot(normal, dir);
        // The plane's distance from the origin along the ray, and on which side it starts.
        let offset = normal[0] * (a[0] - ox) + normal[1] * (a[1] - oy) + normal[2] * (a[2] - oz);
        if facing == 0.0 {
            if offset < 0.0 {
                // Along the face's plane, outside it: never in.
                return None;
            }
            continue;
        }
        let t = offset / facing;
        let outward = [normal[0] / length, normal[1] / length, normal[2] / length];
        if facing < 0.0 {
            if t > t_near {
                t_near = t;
                entry = Some(outward);
            }
        } else if t < t_far {
            t_far = t;
            leaving = Some(outward);
        }
    }
    if t_near.is_nan() || t_far.is_nan() || t_near > t_far || t_far < 0.0 {
        return None;
    }
    let exit = leaving.and_then(|normal| finish(t_far, normal));
    let Some(normal) = entry else {
        // No face turned towards the ray: it is inside them all.
        let hit = inside(dir)?;
        return Some(Cut::new(hit, exit.unwrap_or(hit)));
    };
    if t_near <= 0.0 {
        let hit = inside(dir)?;
        return Some(Cut::new(hit, exit.unwrap_or(hit)));
    }
    Some(Cut::new(finish(t_near, normal)?, exit?))
}

/// The cross product of two vectors.
fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// A ray against a convex hull ([`cut_convex`]) without the exit.
pub fn ray_convex(
    origin: [f64; 3],
    direction: [f64; 3],
    points: &[[f64; 3]],
    faces: &[[u32; 3]],
) -> Option<RayHit> {
    cut_convex(origin, direction, points, faces).map(|cut| cut.hit)
}

/// Two surface points of a prism further apart than this along a ray are two surfaces: a
/// wall's corner met by its two walls is one.
pub(crate) const CUT_SAME_POINT_M: f64 = 1e-7;

/// The thickness a surface of a `trimesh` collider has to what goes through it when the mesh
/// gives it no far side (a wall drawn as one side, a lone floor): [`cut_mesh`] then takes the
/// exit this far past the entry, so a round that enters is not through it for free.
pub const MESH_SURFACE_M: f64 = 0.1;

/// How far outside a triangle, as a share of the way between its corners, a ray still counts
/// as crossing it: a ray on an edge two triangles share crosses both.
pub(crate) const MESH_EDGE_TOLERANCE: f64 = 1e-9;

/// A ray against a triangle mesh on the world axes ([`gamecraft_world::TriMesh`], a model's
/// `trimesh` collider): every triangle it crosses, from whichever side. The entry is the
/// nearest crossing ahead, with the triangle's normal turned to face the ray; the exit is the
/// next crossing past it (the far side of a wall drawn with two, or the next surface of the
/// mesh: a prism's roof and floor measure a room as solid, and so does this), or
/// [`MESH_SURFACE_M`] on when the mesh gives the surface no far side. A mesh has no inside
/// for a ray to start in: one that starts on a triangle hits it at 0. `None` for a ray
/// without a direction or one that crosses no triangle. A triangle that is not finite or has
/// no area is skipped.
pub fn cut_mesh(origin: [f64; 3], direction: [f64; 3], mesh: &TriMesh) -> Option<Cut> {
    let dir = normalize(direction)?;
    let mut hits: Vec<(u32, RayHit)> = Vec::new();
    for (n, triangle) in mesh.triangles().enumerate() {
        let Ok(n) = u32::try_from(n) else {
            break;
        };
        if let Some(hit) = cross(origin, dir, &triangle) {
            hits.push((n, hit));
        }
    }
    cut_of(&mut hits, dir)
}

/// Where the ray from `origin` along the unit `dir` crosses the `triangle`, from whichever
/// side: the distance along the ray and the face's normal as it is wound (a mesh is met from
/// either side, and the cut turns each crossing to its own side). Möller–Trumbore: the ray
/// against the triangle's plane and where it lands in it; a ray counts as crossing a little
/// outside the triangle ([`MESH_EDGE_TOLERANCE`]). `None` for a ray that runs in the
/// triangle's plane, a triangle that is not finite or has no area, and a crossing behind the
/// ray. The one crossing test of every way a ray meets a mesh ([`cut_mesh`]'s whole scan and
/// the grid over a placed mesh, [`crate::placed`]), so both answer the same to the bit.
pub(crate) fn cross(origin: [f64; 3], dir: [f64; 3], triangle: &[[f64; 3]; 3]) -> Option<RayHit> {
    let [a, b, c] = *triangle;
    let e1 = sub(b, a);
    let e2 = sub(c, a);
    let scale = (dot(e1, e1) * dot(e2, e2)).sqrt();
    let p = cross3(dir, e2);
    let det = dot(e1, p);
    if !scale.is_finite() || scale <= 0.0 || !det.is_finite() || det.abs() <= 1e-12 * scale {
        return None;
    }
    let t = sub(origin, a);
    let u = dot(t, p) / det;
    let q = cross3(t, e1);
    let v = dot(dir, q) / det;
    let (low, high) = (-MESH_EDGE_TOLERANCE, 1.0 + MESH_EDGE_TOLERANCE);
    if !(low..=high).contains(&u) || !(low..=high).contains(&v) || u + v > high {
        return None;
    }
    let distance = dot(e2, q) / det;
    if !distance.is_finite() || distance < 0.0 {
        return None;
    }
    let normal = cross3(e1, e2);
    let length = dot(normal, normal).sqrt();
    if !length.is_finite() || length <= 0.0 {
        return None;
    }
    // The face's normal as it is wound, kept for the crossing: a mesh is met from either
    // side, and each crossing is turned to its own side of the cut.
    let normal = [normal[0] / length, normal[1] / length, normal[2] / length];
    finish(distance, normal)
}

/// The cut of a mesh from its crossings `hits`, each with the index of the triangle it is on:
/// sorted by distance and, of equal distances, by that index (the order a whole scan gave,
/// gathering its crossings in index order and sorting them stably). The entry is the nearest
/// crossing ahead, with the triangle's normal turned to face the ray; the exit is the next
/// crossing past it (the far side of a wall drawn with two, or the next surface of the mesh:
/// a prism's roof and floor measure a room as solid, and so does this), or
/// [`MESH_SURFACE_M`] on when the mesh gives the surface no far side. `None` without a
/// crossing.
pub(crate) fn cut_of(hits: &mut [(u32, RayHit)], dir: [f64; 3]) -> Option<Cut> {
    hits.sort_by(|x, y| {
        x.1.distance_m
            .total_cmp(&y.1.distance_m)
            .then_with(|| x.0.cmp(&y.0))
    });
    let turned = |hit: RayHit, along: bool| RayHit {
        distance_m: hit.distance_m,
        normal: if (dot(hit.normal, dir) > 0.0) == along {
            hit.normal
        } else {
            [-hit.normal[0], -hit.normal[1], -hit.normal[2]]
        },
    };
    // In with the normal facing the ray, as out of every solid; out with the normal on
    // along it, as the outward normal of the face a ray leaves a box through.
    let entry = turned(hits.first()?.1, false);
    let exit = hits
        .iter()
        .map(|(_, hit)| *hit)
        .find(|hit| hit.distance_m > entry.distance_m + CUT_SAME_POINT_M)
        .map(|hit| turned(hit, true))
        .unwrap_or_else(|| RayHit {
            distance_m: entry.distance_m + MESH_SURFACE_M,
            normal: [-entry.normal[0], -entry.normal[1], -entry.normal[2]],
        });
    Some(Cut::new(entry, exit))
}

/// Tests only: [`cut_mesh`] exactly as it was before 2026-12-27, every triangle tested in a
/// whole scan and the crossings sorted by their distance alone (stably, as they came in index
/// order), its own crossing test. Kept for the tests that hold the placed meshes and their
/// grid ([`crate::placed`]) to the way every ray met a mesh (`tests/it/ray_mesh.rs`): the old
/// answer is not rebuilt from the new functions but is the old code. Never built into a
/// release.
#[cfg(any(test, feature = "profile"))]
pub fn cut_mesh_the_old_way(origin: [f64; 3], direction: [f64; 3], mesh: &TriMesh) -> Option<Cut> {
    let dir = normalize(direction)?;
    let mut hits: Vec<RayHit> = Vec::new();
    for triangle in mesh.triangles() {
        // Möller–Trumbore: the ray against the triangle's plane and where it lands in it.
        let [a, b, c] = triangle;
        let e1 = sub(b, a);
        let e2 = sub(c, a);
        let scale = (dot(e1, e1) * dot(e2, e2)).sqrt();
        let p = cross3(dir, e2);
        let det = dot(e1, p);
        if !scale.is_finite() || scale <= 0.0 || !det.is_finite() || det.abs() <= 1e-12 * scale {
            continue;
        }
        let t = sub(origin, a);
        let u = dot(t, p) / det;
        let q = cross3(t, e1);
        let v = dot(dir, q) / det;
        let (low, high) = (-MESH_EDGE_TOLERANCE, 1.0 + MESH_EDGE_TOLERANCE);
        if !(low..=high).contains(&u) || !(low..=high).contains(&v) || u + v > high {
            continue;
        }
        let distance = dot(e2, q) / det;
        if !distance.is_finite() || distance < 0.0 {
            continue;
        }
        let normal = cross3(e1, e2);
        let length = dot(normal, normal).sqrt();
        if !length.is_finite() || length <= 0.0 {
            continue;
        }
        // The face's normal as it is wound, kept for the crossing: a mesh is met from either
        // side, and each crossing is turned to its own side of the cut below.
        let normal = [normal[0] / length, normal[1] / length, normal[2] / length];
        if let Some(hit) = finish(distance, normal) {
            hits.push(hit);
        }
    }
    hits.sort_by(|x, y| x.distance_m.total_cmp(&y.distance_m));
    let turned = |hit: RayHit, along: bool| RayHit {
        distance_m: hit.distance_m,
        normal: if (dot(hit.normal, dir) > 0.0) == along {
            hit.normal
        } else {
            [-hit.normal[0], -hit.normal[1], -hit.normal[2]]
        },
    };
    // In with the normal facing the ray, as out of every solid; out with the normal on
    // along it, as the outward normal of the face a ray leaves a box through.
    let entry = turned(*hits.first()?, false);
    let exit = hits
        .iter()
        .copied()
        .find(|hit| hit.distance_m > entry.distance_m + CUT_SAME_POINT_M)
        .map(|hit| turned(hit, true))
        .unwrap_or_else(|| RayHit {
            distance_m: entry.distance_m + MESH_SURFACE_M,
            normal: [-entry.normal[0], -entry.normal[1], -entry.normal[2]],
        });
    Some(Cut::new(entry, exit))
}
/// A ray against a triangle mesh ([`cut_mesh`]) without the exit.
pub fn ray_mesh(origin: [f64; 3], direction: [f64; 3], mesh: &TriMesh) -> Option<RayHit> {
    cut_mesh(origin, direction, mesh).map(|cut| cut.hit)
}

/// A ray against a prism ([`cut_prism`]) without the exit.
pub fn ray_prism(
    origin: [f64; 3],
    direction: [f64; 3],
    rings: &[Vec<[f64; 2]>],
    height: f64,
) -> Option<RayHit> {
    cut_prism(origin, direction, rings, height).map(|cut| cut.hit)
}

/// A ray against one entity's shape: sized by `size` times the entity's scale along its own
/// axes, standing on the entity's position and turned as the entity is (by its yaw, and by
/// its pitch and roll when it is tilted). A sphere or a cylinder, which has one width, takes
/// the middle of the three scales for it (and the y scale for a cylinder's height). A prism
/// is its outline's walls and its flat roof and floor ([`cut_shape_on`] gives it its bottom
/// on the ground), or, tilted, the hull of its extrusion.
pub fn ray_shape(origin: [f64; 3], dir: [f64; 3], e: &Entity, shape: &Shape) -> Option<RayHit> {
    cut_shape(origin, dir, e, shape).map(|cut| cut.hit)
}

/// A ray against one entity's shape ([`ray_shape`]), with where it leaves the solid again.
pub fn cut_shape(origin: [f64; 3], dir: [f64; 3], e: &Entity, shape: &Shape) -> Option<Cut> {
    cut_shape_on(origin, dir, e, shape, None)
}

/// [`ray_shape`] over the ground `heights` ([`cut_shape_on`]).
pub fn ray_shape_on(
    origin: [f64; 3],
    dir: [f64; 3],
    e: &Entity,
    shape: &Shape,
    heights: Option<&HeightField>,
) -> Option<RayHit> {
    cut_shape_on(origin, dir, e, shape, heights).map(|cut| cut.hit)
}

/// [`cut_shape`] over the ground `heights`: a prism on the terrain (`shape.base`
/// `terrain`) is cut by the walls the physics and the renderer read, taken down to the
/// ground under their corners ([`cut_prism_on`]); over no ground, as it stands on its
/// base.
pub fn cut_shape_on(
    origin: [f64; 3],
    dir: [f64; 3],
    e: &Entity,
    shape: &Shape,
    heights: Option<&HeightField>,
) -> Option<Cut> {
    let [px, py, pz] = e.position;
    let [sx, sy, sz] = e.scale.times(shape.size);
    let round = e.scale.middle() * shape.size[0];
    let orientation = e.orientation();
    if shape.kind == ShapeKind::Prism {
        if !orientation.is_upright() {
            // A rigid prism that tumbles: the hull of its extrusion, as the physics meets it.
            let hull = shape.extrusion(e.scale).ok()?;
            let placed = hull.placed([1.0; 3], &orientation, e.position)?;
            return cut_convex(origin, dir, placed.points(), placed.faces());
        }
        // Upright: the ray in the prism's own frame, the normals back on the world axes.
        let height = shape.height_m.unwrap_or(0.0) * e.scale.y;
        let rings = shape.prism_rings(e.scale);
        let bottoms = shape.bottoms_on(e, heights);
        let local = |v: [f64; 3]| orientation.unturn(v);
        let back = |normal: [f64; 3]| orientation.turn(normal);
        return cut_prism_on(
            local(sub(origin, e.position)),
            local(dir),
            &rings,
            &bottoms,
            height,
        )
        .map(|cut| Cut {
            hit: RayHit {
                distance_m: cut.hit.distance_m,
                normal: back(cut.hit.normal),
            },
            exit: RayHit {
                distance_m: cut.exit.distance_m,
                normal: back(cut.exit.normal),
            },
        });
    }
    if !orientation.is_upright() {
        // The middle of the shape, turned with it, is where it is centred.
        let middle = |local: [f64; 3]| add(e.position, orientation.turn(local));
        return match shape.kind {
            ShapeKind::Box => cut_box_oriented(
                origin,
                dir,
                middle([0.0, sy / 2.0, 0.0]),
                [sx / 2.0, sy / 2.0, sz / 2.0],
                orientation,
            ),
            // A sphere is the same turned: only where it is moves.
            ShapeKind::Sphere => cut_sphere(origin, dir, middle([0.0, sy / 2.0, 0.0]), round / 2.0),
            ShapeKind::Cylinder => {
                cut_cylinder_oriented(origin, dir, e.position, round / 2.0, sy, orientation)
            }
            // Cut above, in its own frame or as the hull of its extrusion.
            ShapeKind::Prism => None,
        };
    }
    match shape.kind {
        ShapeKind::Box => cut_box(
            origin,
            dir,
            [px, py + sy / 2.0, pz],
            [sx / 2.0, sy / 2.0, sz / 2.0],
            e.rotation_y_deg,
        ),
        ShapeKind::Sphere => cut_sphere(origin, dir, [px, py + sy / 2.0, pz], round / 2.0),
        ShapeKind::Cylinder => cut_cylinder(origin, dir, e.position, round / 2.0, sy),
        // Cut above, in the prism's own frame.
        ShapeKind::Prism => None,
    }
}

/// The upright cylinder a plant is hit as, where a ray hits plants: its radius and height in
/// metres, standing on the entity's position (world size: the species' own, sized by the
/// plant's growth and the entity's scale). The engine's queries with `plants: true` give a
/// trunk where the species has one and the cylinder around the whole plant otherwise; a round
/// ([`strike_in_with_plants`], `combat::standing_trunk`) gives the trunk of every standing
/// plant that has one, health or no health, and nothing of any other plant; the simulation's
/// other rays give none, so they pass through every plant.
/// What the leaves of a plant take away from sight is not a hit but [`crate::vegetation`].
pub type PlantCylinder = (f64, f64);

/// Whom a ray meets beyond what it is cast against: the entities `skip` names it passes
/// through, and what a plant is hit as (`plants`; `None` passes it through).
struct Rules<'a, 's> {
    skip: &'a dyn Fn(EntityId) -> bool,
    plants: &'a dyn Fn(&Entity) -> Option<PlantCylinder>,
    /// The index as it is asked in this moment, where many rays are cast in it; it changes
    /// what is looked at and never what is met.
    standing: Option<Standing<'a>>,
    /// The placed triangles of the models that stand still, which a ray cuts a mesh through
    /// ([`Solids::placed_meshes_of`]) instead of placing it again; `None` where the caller
    /// has none (a query of a document), and then every mesh is placed and scanned as it
    /// always was. It changes what is looked at and never what is met.
    solids: Option<&'s Solids>,
}

/// No plant is hit: what the simulation's own rays pass.
fn no_plants(_: &Entity) -> Option<PlantCylinder> {
    None
}

/// No entity is skipped.
fn nobody(_: EntityId) -> bool {
    false
}

/// What a [`cast`] hit.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// Where along the ray, and the surface's normal.
    pub hit: RayHit,
    /// The entity whose shape was hit, `None` for the terrain.
    pub entity: Option<EntityId>,
    /// The attachment whose collider was hit, when it was one of the entity's
    /// ([`World::model_boxes`]): its path, the socket names from the entity's model down, as
    /// `hit.attachment` names it. `None` for the terrain and for the entity's own shape,
    /// plant and model boxes.
    pub attachment: Option<Vec<String>>,
}

/// What a line looked at (AGENTS.md rule 18): the entities it was tested against, and of
/// those how many it met. The ground is not an entity. A line that stops at the first thing
/// in its way ([`is_blocked`]) meets at most one, and does not look at the rest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Looked {
    /// The entities tested against the line.
    pub tested: usize,
    /// The entities the line met, each once (a model of many parts is one entity).
    pub met: usize,
    /// The boxes asked whether the line passes through them, before any entity was tested
    /// ([`crate::index::Reach::met_by`]): the members of the cells the line crossed, and what
    /// is found everywhere. A line that walks every entity asks none.
    pub boxed: usize,
}

impl Looked {
    /// The two added, count by count (saturating: a line never overflows).
    pub(crate) fn plus(self, other: Looked) -> Looked {
        Looked {
            tested: self.tested.saturating_add(other.tested),
            met: self.met.saturating_add(other.met),
            boxed: self.boxed.saturating_add(other.boxed),
        }
    }
}

impl Found {
    /// [`Found`] for a hit on the entity's own surfaces: no attachment.
    pub(crate) fn of(hit: RayHit, entity: Option<EntityId>) -> Found {
        Found {
            hit,
            entity,
            attachment: None,
        }
    }

    /// The path `attachment` names this hit's attachment by (`hit.attachment`): kept when
    /// the ray met an attachment's collider, as a copy of what the model lists.
    pub(crate) fn on_attachment(mut self, attachment: Option<&[&str]>) -> Found {
        self.attachment = attachment.map(|path| path.iter().map(|s| s.to_string()).collect());
        self
    }
}

/// What a ray met, as a projectile needs to know it: the hit ([`Found`]), where the ray leaves
/// the solid it entered ([`Cut::exit`]; `None` for the terrain, a road's surface and a
/// character's capsule, which have no far side to go through), and the name of the material the
/// surface is made of, as the surface names it (`None` when it names none).
#[derive(Clone, Debug, PartialEq)]
pub struct Strike<'w> {
    /// Where along the ray, the surface's normal, and whose surface.
    pub found: Found,
    /// Where along the ray it leaves the solid, and the outward normal of the face it leaves
    /// through.
    pub exit: Option<RayHit>,
    /// The material the surface is made of, as it names it; whether the world has that material
    /// is for the caller to look up.
    pub material: Option<&'w str>,
}

impl Strike<'_> {
    /// The hit a query reports.
    pub fn into_found(self) -> Found {
        self.found
    }
}

/// The nearest hit within `max_m` of a ray with a unit `dir`, among the terrain (the
/// triangles of `heights`) and `entities`: the surface of every `road` on it (the ground
/// lifted by the road's offset over its footprint, exactly as drawn), and the `shape`, the
/// plant ([`PlantCylinder`], for a plant `plants` gives one) and the model's collider boxes
/// ([`World::model_boxes`]) of every entity, solid or not, except those `skip` names; on a tie
/// the terrain, then the lowest id (an entity's shape before its plant before its model). A hit
/// whose point is not finite is no hit. With what a projectile needs of the hit ([`Strike`]):
/// the exit of the solid and the material the surface names, when it names one. With what was
/// looked at ([`Looked`]): the work, counted.
fn cast_among<'w>(
    world: &'w World,
    heights: Option<&HeightField>,
    entities: impl Iterator<Item = &'w Entity>,
    origin: [f64; 3],
    dir: [f64; 3],
    max_m: f64,
    rules: &Rules<'_, 'w>,
) -> (Option<Strike<'w>>, Looked) {
    let mut best: Option<Strike<'w>> = None;
    let mut looked = Looked::default();
    if let Some(field) = heights
        && let Some(t) = field.raycast(origin, dir, max_m)
    {
        let [x, _, z] = along(origin, dir, t);
        let normal = field.normal_at(x, z).unwrap_or([0.0, 1.0, 0.0]);
        // What the ground is made of where the ray meets it: the painted layer's material,
        // else the terrain's.
        best = Some(Strike {
            found: Found::of(
                RayHit {
                    distance_m: t,
                    normal,
                },
                None,
            ),
            exit: None,
            material: world.ground_material_at(field, x, z),
        });
    }
    // Roads are gathered in the one pass over the entities and cast against together after.
    let mut roads: Vec<(&Entity, &Road)> = Vec::new();
    for e in entities {
        // An item in a slot has no place in the world: no ray or projectile meets it.
        if (rules.skip)(e.id) || world.is_stowed(e.id) {
            continue;
        }
        looked.tested += 1;
        if let Some(road) = e.road() {
            roads.push((e, road));
        }
        let plant = e
            .plant()
            .and_then(|_| (rules.plants)(e))
            .and_then(|(radius, height)| ray_cylinder(origin, dir, e.position, radius, height));
        if e.shape().is_none() && plant.is_none() && e.model().is_none() {
            continue;
        }
        // What the entity's own surfaces are made of, as its `material` component says.
        let own = e.made_of().map(|m| m.material.as_str());
        // Whether the line met this entity at all, near enough or not: looked at and met.
        let mut met_this = false;
        let mut consider = |met: Option<(RayHit, Option<RayHit>)>,
                            material: Option<&'w str>,
                            attachment: Option<&[&str]>,
                            best: &mut Option<Strike<'w>>| {
            let Some((hit, exit)) = met else { return };
            if hit.distance_m > max_m {
                return;
            }
            met_this = true;
            // A walk in id order kept the first of equal distances: the lowest id. The
            // terrain's is kept over any entity's.
            let nearer = best.as_ref().is_none_or(|b| {
                hit.distance_m < b.found.hit.distance_m
                    || (hit.distance_m == b.found.hit.distance_m
                        && b.found.entity.is_some_and(|id| e.id < id))
            });
            if nearer {
                *best = Some(Strike {
                    found: Found::of(hit, Some(e.id)).on_attachment(attachment),
                    exit,
                    material,
                });
            }
        };
        let cut = |cut: Option<Cut>| cut.map(|c| (c.hit, Some(c.exit)));
        consider(
            cut(e
                .shape()
                .and_then(|shape| cut_shape_on(origin, dir, e, shape, heights))),
            own,
            None,
            &mut best,
        );
        consider(plant.map(|hit| (hit, None)), None, None, &mut best);
        // The model's collider: its bounding box, each part of its own geometry, the hull
        // of a convex collider or the triangles of a trimesh collider, each with what it is
        // made of (else what the entity is); then
        // the collider of each of its attachments that declares one, where it lands (named by
        // its path), made of what the entity is.
        // The model's collider: through the placed meshes the simulation keeps where it
        // keeps them ([`Solids::placed_meshes_of`]; a body's, a character's and a door's
        // model has none), else placed again for this cast.
        let solids = placed::placed_meshes_used()
            .then_some(rules.solids)
            .flatten()
            .filter(|_| e.model().is_none_or(|model| model.attachments.is_empty()))
            .filter(|solids| solids.has_placed_meshes(e.id));
        if let Some(solids) = solids {
            for mesh in solids.placed_meshes_of(e.id) {
                let met = mesh.cut_within(origin, dir, max_m);
                consider(cut(met), mesh.material().or(own), None, &mut best);
            }
        } else {
            world.model_parts_described(e, &mut |part, material, attachment| {
                let met = match part {
                    ModelPart::Box(b) => {
                        cut_box_oriented(origin, dir, b.center, b.half, b.orientation())
                    }
                    ModelPart::Hull(hull) => cut_convex(origin, dir, hull.points(), hull.faces()),
                    ModelPart::Mesh(mesh) => scan_mesh(origin, dir, &mesh),
                };
                consider(cut(met), material.or(own), attachment, &mut best);
            });
        }
        if met_this {
            looked.met += 1;
        }
    }
    if let Some(field) = heights
        && !roads.is_empty()
        && let Some((t, id)) = raycast_roads(field, &roads, origin, dir, max_m)
        && best.as_ref().is_none_or(|b| {
            t < b.found.hit.distance_m
                || (t == b.found.hit.distance_m && b.found.entity.is_some_and(|other| id < other))
        })
    {
        looked.met += 1;
        let [x, _, z] = along(origin, dir, t);
        // A road is the terrain's where it lies: the ground's material under it.
        best = Some(Strike {
            found: Found::of(
                RayHit {
                    distance_m: t,
                    normal: field.normal_at(x, z).unwrap_or([0.0, 1.0, 0.0]),
                },
                Some(id),
            ),
            exit: None,
            material: world.ground_material_at(field, x, z),
        });
    }
    (
        best.filter(|s| {
            along(origin, dir, s.found.hit.distance_m)
                .iter()
                .all(|c| c.is_finite())
        }),
        looked,
    )
}

/// [`cast_among`] over every entity of the world, with what was looked at.
fn cast_all<'w>(
    world: &'w World,
    heights: Option<&HeightField>,
    origin: [f64; 3],
    dir: [f64; 3],
    max_m: f64,
    rules: &Rules<'_, 'w>,
) -> (Option<Strike<'w>>, Looked) {
    cast_among(world, heights, world.entities(), origin, dir, max_m, rules)
}

/// The nearest hit within `max_m` of a ray with a unit `dir, over every entity of the world
/// (the terrain, every road surface, every shape and collider box): the reference, at a cost
/// that grows with the world. [`cast_in`] with an index finds the same.
pub fn cast(
    world: &World,
    heights: Option<&HeightField>,
    origin: [f64; 3],
    dir: [f64; 3],
    max_m: f64,
    skip: impl Fn(EntityId) -> bool,
) -> Option<Found> {
    let (found, _) = cast_all(
        world,
        heights,
        origin,
        dir,
        max_m,
        &Rules {
            skip: &skip,
            plants: &no_plants,
            standing: None,
            solids: None,
        },
    );
    found.map(Strike::into_found)
}

/// [`cast`] through a [`SpatialIndex`]: only the entities whose footprint the ray's ground
/// projection crosses are looked at (and those the index finds everywhere). Without an index,
/// or when the ray would cross more cells than there are entities to look at, every entity is.
pub fn cast_in(
    world: &World,
    heights: Option<&HeightField>,
    index: Option<&SpatialIndex>,
    origin: [f64; 3],
    dir: [f64; 3],
    max_m: f64,
    skip: impl Fn(EntityId) -> bool,
) -> Option<Found> {
    cast_counted(world, heights, index, origin, dir, max_m, skip).0
}

/// [`cast_in`] through the placed meshes of the running world (`solids`,
/// [`Solids::placed_meshes_of`]): the same hit, and a model's mesh is cut through the
/// triangles the simulation keeps placed instead of being placed again.
#[allow(clippy::too_many_arguments)]
pub(crate) fn cast_in_solids(
    world: &World,
    heights: Option<&HeightField>,
    index: Option<&SpatialIndex>,
    solids: &Solids,
    origin: [f64; 3],
    dir: [f64; 3],
    max_m: f64,
    skip: impl Fn(EntityId) -> bool,
) -> Option<Found> {
    let (found, _) = cast_among_indexed(
        world,
        heights,
        index,
        origin,
        dir,
        max_m,
        &Rules {
            skip: &skip,
            plants: &no_plants,
            standing: None,
            solids: Some(solids),
        },
    );
    found.map(Strike::into_found)
}

/// [`cast_in`], and how many entities were looked at: the work, counted.
pub fn cast_counted(
    world: &World,
    heights: Option<&HeightField>,
    index: Option<&SpatialIndex>,
    origin: [f64; 3],
    dir: [f64; 3],
    max_m: f64,
    skip: impl Fn(EntityId) -> bool,
) -> (Option<Found>, usize) {
    let (found, looked) = cast_among_indexed(
        world,
        heights,
        index,
        origin,
        dir,
        max_m,
        &Rules {
            skip: &skip,
            plants: &no_plants,
            standing: None,
            solids: None,
        },
    );
    (found.map(Strike::into_found), looked.tested)
}

/// [`cast_in`] for a projectile: the same nearest hit, with where the ray leaves the solid it
/// entered and the material the surface names ([`Strike`]), so a round can go through it or
/// bounce off it.
pub fn strike_in<'w>(
    world: &'w World,
    heights: Option<&HeightField>,
    index: Option<&SpatialIndex>,
    origin: [f64; 3],
    dir: [f64; 3],
    max_m: f64,
    skip: impl Fn(EntityId) -> bool,
) -> Option<Strike<'w>> {
    strike_in_solids(
        world, heights, index, None, None, origin, dir, max_m, skip, &no_plants,
    )
    .0
}

/// [`strike_in`] with the plants `plants` says hit too: for a plant entity, `plants` gives
/// the cylinder it is hit as ([`PlantCylinder`]); `None` passes it through. What is met has
/// no far side and names no material: the round stops there, as in the ground. The
/// simulation's projectile cast gives the trunk of every standing plant that has one
/// (`combat::standing_trunk`) and no other plant, so a round stops at any tree, health or no
/// health, and passes through the crown, a shrub, grass and a felled tree.
#[allow(clippy::too_many_arguments)]
pub fn strike_in_with_plants<'w>(
    world: &'w World,
    heights: Option<&HeightField>,
    index: Option<&SpatialIndex>,
    origin: [f64; 3],
    dir: [f64; 3],
    max_m: f64,
    skip: impl Fn(EntityId) -> bool,
    plants: &impl Fn(&Entity) -> Option<PlantCylinder>,
) -> Option<Strike<'w>> {
    strike_in_solids(
        world, heights, index, None, None, origin, dir, max_m, skip, plants,
    )
    .0
}

/// [`strike_in_with_plants`] through the placed meshes of the running world (`solids`,
/// [`Solids::placed_meshes_of`]): the same strike, and a model's mesh is cut through the
/// triangles the simulation keeps placed instead of being placed again. `None` where the
/// caller has none, as [`strike_in_with_plants`]. With `standing`, the index as it is asked
/// in one tick ([`SpatialIndex::standing_for_rounds`]), what is found everywhere is asked by
/// its box: the same strike. And what was looked at.
#[allow(clippy::too_many_arguments)]
pub(crate) fn strike_in_solids<'w>(
    world: &'w World,
    heights: Option<&HeightField>,
    index: Option<&SpatialIndex>,
    standing: Option<Standing<'_>>,
    solids: Option<&'w Solids>,
    origin: [f64; 3],
    dir: [f64; 3],
    max_m: f64,
    skip: impl Fn(EntityId) -> bool,
    plants: &impl Fn(&Entity) -> Option<PlantCylinder>,
) -> (Option<Strike<'w>>, Looked) {
    cast_among_indexed(
        world,
        heights,
        index,
        origin,
        dir,
        max_m,
        &Rules {
            skip: &skip,
            plants,
            standing,
            solids,
        },
    )
}

/// [`cast_counted`] with the entities `rules` names skipped and the plants `rules` says hit,
/// through a [`SpatialIndex`] when that is cheaper than every entity; with what was looked at.
fn cast_among_indexed<'w>(
    world: &'w World,
    heights: Option<&HeightField>,
    index: Option<&SpatialIndex>,
    origin: [f64; 3],
    dir: [f64; 3],
    max_m: f64,
    rules: &Rules<'_, 'w>,
) -> (Option<Strike<'w>>, Looked) {
    let (candidates, boxed) = match &rules.standing {
        Some(standing) => standing.ray_candidates(origin, dir, max_m),
        None => index.map_or((None, 0), |i| i.ray_candidates_counted(origin, dir, max_m)),
    };
    match candidates {
        Some(ids) => {
            let (found, mut looked) = cast_among(
                world,
                heights,
                ids.iter().filter_map(|&id| world.entity(id)),
                origin,
                dir,
                max_m,
                rules,
            );
            looked.boxed = boxed;
            (found, looked)
        }
        None => cast_all(world, heights, origin, dir, max_m, rules),
    }
}

/// [`cast_counted`] with plants hit too and nobody skipped: for a plant entity, `plants` gives
/// the cylinder it is hit as ([`PlantCylinder`]); `None` passes it through.
pub fn cast_counted_with_plants(
    world: &World,
    heights: Option<&HeightField>,
    index: Option<&SpatialIndex>,
    origin: [f64; 3],
    dir: [f64; 3],
    max_m: f64,
    plants: &impl Fn(&Entity) -> Option<PlantCylinder>,
) -> (Option<Found>, usize) {
    let (found, looked) = cast_among_indexed(
        world,
        heights,
        index,
        origin,
        dir,
        max_m,
        &Rules {
            skip: &nobody,
            plants,
            standing: None,
            solids: None,
        },
    );
    (found.map(Strike::into_found), looked.tested)
}

/// A hit this close to the far end of a line of sight does not block it (the ground or the
/// surface the target point lies on), metres.
pub const LINE_OF_SIGHT_END_TOLERANCE_M: f64 = 0.001;

/// The answer of [`line_of_sight`].
#[derive(Clone, Debug, PartialEq)]
pub struct Sight {
    /// Distance from `from` to `to`, metres.
    pub distance_m: f64,
    /// What blocks the line, `None` when it is clear.
    pub blocked_by: Option<Found>,
    /// The unit direction from `from` to `to` (`[0, 0, 0]` when they coincide).
    pub direction: [f64; 3],
}

/// Whether the straight line from `from` to `to` is clear, with the hit rules of [`cast`]: a hit
/// within [`LINE_OF_SIGHT_END_TOLERANCE_M`] of `to` does not block, a `from` inside a shape is
/// blocked at distance 0. `None` when the points are too far apart to measure.
pub fn line_of_sight(
    world: &World,
    heights: Option<&HeightField>,
    from: [f64; 3],
    to: [f64; 3],
    skip: impl Fn(EntityId) -> bool,
) -> Option<Sight> {
    line_of_sight_counted(world, heights, None, from, to, skip).0
}

/// [`line_of_sight`] through a [`SpatialIndex`], as [`cast_in`] is [`cast`].
pub fn line_of_sight_in(
    world: &World,
    heights: Option<&HeightField>,
    index: Option<&SpatialIndex>,
    from: [f64; 3],
    to: [f64; 3],
    skip: impl Fn(EntityId) -> bool,
) -> Option<Sight> {
    line_of_sight_counted(world, heights, index, from, to, skip).0
}

/// What stands between two points that stays the same for every line of one moment, and what
/// stopped a line before: what [`is_blocked`] is told.
pub(crate) struct Between<'a> {
    /// What the line does not stop at: the two that look at each other, first of all.
    pub(crate) skip: &'a dyn Fn(EntityId) -> bool,
    /// The members the index finds everywhere, each with its box now
    /// ([`SpatialIndex::standing_everywhere`]).
    pub(crate) everywhere: &'a [(EntityId, Reach)],
    /// What the same line stopped at the last time, tested first: it only says where to begin.
    pub(crate) last: Option<EntityId>,
    /// The placed triangles of the models that stand still, which the line cuts a mesh
    /// through ([`Solids::placed_meshes_of`]) instead of placing it again; `None` where the
    /// caller has none.
    pub(crate) solids: Option<&'a Solids>,
}

/// Whether something stands on the line from `from` to `to`: `true` exactly where
/// [`line_of_sight_in`] names something in the way or cannot measure the line. It asks no more
/// than that: it is done at the first thing it finds, near or far, and looks at the ground last.
/// With the entity it stopped at, when it was one, and what it looked at ([`Looked`]): the one
/// it stopped at is the one it met.
pub(crate) fn is_blocked(
    world: &World,
    heights: Option<&HeightField>,
    index: &SpatialIndex,
    from: [f64; 3],
    to: [f64; 3],
    between: &Between<'_>,
) -> (bool, Option<EntityId>, Looked) {
    let whole_question = || {
        let (sight, looked) = line_of_sight_in_rule(
            world,
            heights,
            Some(index),
            from,
            to,
            &Rules {
                skip: between.skip,
                plants: &no_plants,
                standing: None,
                solids: between.solids,
            },
        );
        (sight.is_none_or(|s| s.blocked_by.is_some()), None, looked)
    };
    let delta = sub(to, from);
    let Some(dir) = normalize(delta).filter(|_| delta.iter().all(|c| c.is_finite())) else {
        return whole_question();
    };
    let reach = dot(dir, delta) - LINE_OF_SIGHT_END_TOLERANCE_M;
    if !(reach.is_finite() && reach > 0.0) {
        return whole_question();
    }
    let mut looked = 0;
    let mut boxed = 0usize;
    // The roads lie on the ground together: cast against at the end, as one.
    let mut roads: Vec<(&Entity, &Road)> = Vec::new();
    let mut stops = |id: EntityId| {
        if (between.skip)(id) || world.is_stowed(id) {
            return false;
        }
        let Some(e) = world.entity(id) else {
            return false;
        };
        looked += 1;
        if let Some(road) = e.road() {
            roads.push((e, road));
        }
        stands_in(world, heights, e, from, dir, reach, between.solids)
    };
    if let Some(last) = between.last
        && stops(last)
    {
        return (
            true,
            Some(last),
            Looked {
                tested: looked,
                met: 1,
                boxed,
            },
        );
    }
    let mut by = None;
    let (walked, cells) = index.along_counted(from, dir, reach, |id| {
        if stops(id) {
            by = Some(id);
        }
        by.is_none()
    });
    boxed = boxed.saturating_add(cells);
    if walked.is_none() && by.is_none() {
        return whole_question();
    }
    let asked = crate::index::Line::new(from, dir, reach);
    let by = by.or_else(|| {
        between
            .everywhere
            .iter()
            .filter(|(_, reach_of)| {
                boxed += 1;
                reach_of.met_along(&asked)
            })
            .map(|(id, _)| *id)
            .find(|id| stops(*id))
    });
    if by.is_some() {
        return (
            true,
            by,
            Looked {
                tested: looked,
                met: 1,
                boxed,
            },
        );
    }
    roads.sort_unstable_by_key(|(e, _)| e.id);
    roads.dedup_by_key(|(e, _)| e.id);
    let blocked = heights.is_some_and(|field| {
        field.raycast(from, dir, reach).is_some()
            || (!roads.is_empty() && raycast_roads(field, &roads, from, dir, reach).is_some())
    });
    (
        blocked,
        None,
        Looked {
            tested: looked,
            met: 0,
            boxed,
        },
    )
}

/// Whether a ray meets the shape or the model's collider of `e` within `max_m`, as
/// [`cast_among`] meets them: solid or not. The model's meshes through the placed copies
/// `solids` keeps of them, where it keeps them, else placed again.
#[allow(clippy::too_many_arguments)]
fn stands_in(
    world: &World,
    heights: Option<&HeightField>,
    e: &Entity,
    origin: [f64; 3],
    dir: [f64; 3],
    max_m: f64,
    solids: Option<&Solids>,
) -> bool {
    let met = |cut: Option<Cut>| cut.is_some_and(|cut| cut.hit.distance_m <= max_m);
    if met(e
        .shape()
        .and_then(|shape| cut_shape_on(origin, dir, e, shape, heights)))
    {
        return true;
    }
    if placed::placed_meshes_used()
        && let Some(solids) = solids
        && e.model().is_none_or(|model| model.attachments.is_empty())
        && solids.has_placed_meshes(e.id)
    {
        return solids
            .placed_meshes_of(e.id)
            .any(|mesh| mesh.hit_within(origin, dir, max_m).is_some());
    }
    let mut stands = false;
    world.model_parts_placed(e, &mut |part, _| {
        stands = stands
            || met(match part {
                ModelPart::Box(b) => {
                    cut_box_oriented(origin, dir, b.center, b.half, b.orientation())
                }
                ModelPart::Hull(hull) => cut_convex(origin, dir, hull.points(), hull.faces()),
                ModelPart::Mesh(mesh) => scan_mesh(origin, dir, &mesh),
            });
    });
    stands
}

/// [`cut_mesh`] over a mesh the world placed again for this cast, scanned whole: the way
/// every ray met a mesh before 2026-12-27, kept for what the simulation keeps no placed copy
/// of (a body's, a character's, a door's mesh). Counted
/// ([`crate::placed::ray_meshes_placed`]).
fn scan_mesh(origin: [f64; 3], dir: [f64; 3], mesh: &TriMesh) -> Option<Cut> {
    crate::placed::count_scanned(mesh.triangle_count());
    cut_mesh(origin, dir, mesh)
}

/// [`line_of_sight_in`] among many lines of one moment: the same answer, without a look at
/// every character ([`Standing`]). For the tests: the reference search of the cover casts it,
/// and the tests of the index; a query of the cover asks [`line_of_sight_standing_counted`].
#[cfg(test)]
pub(crate) fn line_of_sight_standing(
    world: &World,
    heights: Option<&HeightField>,
    standing: Option<Standing<'_>>,
    from: [f64; 3],
    to: [f64; 3],
    skip: impl Fn(EntityId) -> bool,
) -> Option<Sight> {
    line_of_sight_standing_counted(world, heights, standing, None, from, to, skip).0
}

/// [`line_of_sight_standing`], and what the line looked at ([`Looked`]): the work, counted.
/// Through the placed meshes of the running world (`solids`,
/// [`Solids::placed_meshes_of`]) where the caller has them: the same sight, and a model's
/// mesh is cut through the triangles the simulation keeps placed instead of being placed
/// again.
#[allow(clippy::too_many_arguments)]
pub(crate) fn line_of_sight_standing_counted(
    world: &World,
    heights: Option<&HeightField>,
    standing: Option<Standing<'_>>,
    solids: Option<&Solids>,
    from: [f64; 3],
    to: [f64; 3],
    skip: impl Fn(EntityId) -> bool,
) -> (Option<Sight>, Looked) {
    line_of_sight_in_rule(
        world,
        heights,
        standing.map(|s| s.index),
        from,
        to,
        &Rules {
            skip: &skip,
            plants: &no_plants,
            standing,
            solids,
        },
    )
}

/// [`line_of_sight_counted`] through the placed meshes of the running world (`solids`,
/// [`Solids::placed_meshes_of`]): the same sight, and a model's mesh is cut through the
/// triangles the simulation keeps placed instead of being placed again.
pub(crate) fn line_of_sight_counted_solids(
    world: &World,
    heights: Option<&HeightField>,
    index: Option<&SpatialIndex>,
    solids: &Solids,
    from: [f64; 3],
    to: [f64; 3],
    skip: impl Fn(EntityId) -> bool,
) -> (Option<Sight>, usize) {
    let (sight, looked) = line_of_sight_in_rule(
        world,
        heights,
        index,
        from,
        to,
        &Rules {
            skip: &skip,
            plants: &no_plants,
            standing: None,
            solids: Some(solids),
        },
    );
    (sight, looked.tested)
}

/// [`line_of_sight_in`], and how many entities were looked at in all.
pub fn line_of_sight_counted(
    world: &World,
    heights: Option<&HeightField>,
    index: Option<&SpatialIndex>,
    from: [f64; 3],
    to: [f64; 3],
    skip: impl Fn(EntityId) -> bool,
) -> (Option<Sight>, usize) {
    let (sight, looked) = line_of_sight_in_rule(
        world,
        heights,
        index,
        from,
        to,
        &Rules {
            skip: &skip,
            plants: &no_plants,
            standing: None,
            solids: None,
        },
    );
    (sight, looked.tested)
}

/// [`line_of_sight_counted`] with plants hit too and nobody skipped, as
/// [`cast_counted_with_plants`] is [`cast_counted`].
pub fn line_of_sight_counted_with_plants(
    world: &World,
    heights: Option<&HeightField>,
    index: Option<&SpatialIndex>,
    from: [f64; 3],
    to: [f64; 3],
    plants: &impl Fn(&Entity) -> Option<PlantCylinder>,
) -> (Option<Sight>, usize) {
    let (sight, looked) = line_of_sight_in_rule(
        world,
        heights,
        index,
        from,
        to,
        &Rules {
            skip: &nobody,
            plants,
            standing: None,
            solids: None,
        },
    );
    (sight, looked.tested)
}

/// [`line_of_sight_counted`] with the entities `rules` names skipped and the plants `rules`
/// says hit, and what the line looked at.
fn line_of_sight_in_rule<'w>(
    world: &'w World,
    heights: Option<&HeightField>,
    index: Option<&SpatialIndex>,
    from: [f64; 3],
    to: [f64; 3],
    rules: &Rules<'_, 'w>,
) -> (Option<Sight>, Looked) {
    let delta = sub(to, from);
    if delta.iter().any(|c| !c.is_finite()) {
        return (None, Looked::default());
    }
    let Some(dir) = normalize(delta) else {
        return (
            Some(Sight {
                distance_m: 0.0,
                blocked_by: None,
                direction: [0.0; 3],
            }),
            Looked::default(),
        );
    };
    // The length along the unit direction, exact for the axis-aligned cases.
    let distance = dot(dir, delta);
    if !distance.is_finite() {
        return (None, Looked::default());
    }
    let reach = distance - LINE_OF_SIGHT_END_TOLERANCE_M;
    let (blocked_by, looked) = if reach > 0.0 {
        let (found, looked) = cast_among_indexed(world, heights, index, from, dir, reach, rules);
        (found.map(Strike::into_found), looked)
    } else {
        // Shorter than the tolerance: only a start inside a shape blocks.
        let (found, looked) = cast_among_indexed(
            world,
            heights,
            index,
            from,
            dir,
            LINE_OF_SIGHT_END_TOLERANCE_M,
            rules,
        );
        (
            found
                .map(Strike::into_found)
                .filter(|f| f.hit.distance_m == 0.0 && f.entity.is_some()),
            looked,
        )
    };
    (
        Some(Sight {
            distance_m: distance,
            blocked_by,
            direction: dir,
        }),
        looked,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn close3(a: [f64; 3], b: [f64; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| close(*x, y))
    }

    #[test]
    fn box_top_side_and_rotation() {
        let h = ray_box([0.0; 3], [0.0, 0.0, 0.0], [0.0; 3], [1.0; 3], 0.0);
        assert_eq!(h, None, "zero direction");
        let h = ray_box(
            [0.2, 10.0, 0.1],
            [0.0, -3.0, 0.0],
            [0.0, 1.0, 0.0],
            [1.0; 3],
            0.0,
        )
        .unwrap();
        assert!(close(h.distance_m, 8.0) && close3(h.normal, [0.0, 1.0, 0.0]));
        let h = ray_box(
            [0.0, 1.0, -9.0],
            [0.0, 0.0, 1.0],
            [0.0, 1.0, 0.0],
            [1.0; 3],
            0.0,
        )
        .unwrap();
        assert!(close(h.distance_m, 8.0) && close3(h.normal, [0.0, 0.0, -1.0]));
        // Turned 90 degrees: the long x side lies along z.
        let h = ray_box(
            [0.0, 0.0, 9.0],
            [0.0, 0.0, -1.0],
            [0.0; 3],
            [2.0, 1.0, 1.0],
            90.0,
        )
        .unwrap();
        assert!(
            close(h.distance_m, 7.0) && close3(h.normal, [0.0, 0.0, 1.0]),
            "{h:?}"
        );
        // Turned 45 degrees: the corner points along +x, at sqrt 2.
        let h = ray_box([5.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0; 3], [1.0; 3], 45.0).unwrap();
        assert!(close(h.distance_m, 5.0 - 2f64.sqrt()), "{h:?}");
        // Misses: beside, behind, parallel outside a slab.
        assert!(ray_box([5.0, 0.0, 3.0], [-1.0, 0.0, 0.0], [0.0; 3], [1.0; 3], 0.0).is_none());
        assert!(ray_box([5.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0; 3], [1.0; 3], 0.0).is_none());
        assert!(ray_box([0.0, 5.0, 0.0], [1.0, 0.0, 0.0], [0.0; 3], [1.0; 3], 0.0).is_none());
    }

    #[test]
    fn a_box_with_only_a_yaw_is_cut_the_same_oriented_and_by_the_yaw() {
        let (center, half) = ([1.0, 0.5, -2.0], [2.0, 1.0, 0.5]);
        let rays = [
            ([0.0, 0.5, 9.0], [0.0, 0.0, -1.0]),
            ([5.0, 0.5, -2.0], [-1.0, 0.0, 0.0]),
            ([1.1, 0.5, -2.0], [1.0, 0.0, 0.0]),
            ([1.2, 10.0, -1.9], [0.0, -3.0, 0.0]),
            ([1.0, 0.5, -9.0], [0.0, 0.0, 1.0]),
        ];
        for (origin, direction) in rays {
            for yaw in [0.0, 30.0, 45.0, 90.0, 213.5, -760.0] {
                let by_yaw = cut_box(origin, direction, center, half, yaw);
                let oriented =
                    cut_box_oriented(origin, direction, center, half, Orientation::yaw(yaw));
                assert_eq!(by_yaw, oriented, "{origin:?} {direction:?} yaw {yaw}");
                assert_eq!(
                    ray_box(origin, direction, center, half, yaw),
                    oriented.map(|cut| cut.hit)
                );
            }
        }
    }

    #[test]
    fn a_tipped_box_is_cut_through_its_own_thickness_with_its_exit() {
        // A slab 6 m long in z and 1 m thick in y, tipped 90 degrees about x: it stands 4 m
        // tall in y, as its length does, and is 1 m deep in z.
        let (half, center) = ([3.0, 0.5, 2.0], [0.0; 3]);
        let tipped = Orientation {
            yaw_deg: 10.0,
            pitch_deg: 90.0,
            roll_deg: 0.0,
        };
        let (origin, up) = ([0.0, -5.0, 0.0], [0.0, 1.0, 0.0]);
        let cut = cut_box_oriented(origin, up, center, half, tipped).unwrap();
        // In at its foot (3 m on) and out at its top (7 m on): the 4 m of its length, not the
        // 1 m of the slab untilted.
        assert!(
            close(cut.hit.distance_m, 3.0) && close3(cut.hit.normal, [0.0, -1.0, 0.0]),
            "{cut:?}"
        );
        assert!(
            close(cut.exit.distance_m, 7.0) && close3(cut.exit.normal, [0.0, 1.0, 0.0]),
            "{cut:?}"
        );
        let flat = cut_box_oriented(origin, up, center, half, Orientation::yaw(10.0)).unwrap();
        assert!(
            close(flat.hit.distance_m, 4.5) && close(flat.exit.distance_m, 5.5),
            "{flat:?}"
        );
        // The entry and the exit lie on the tipped box's surface: in its own frame one
        // coordinate is at a half extent and the others within theirs.
        for hit in [cut.hit, cut.exit] {
            let local = tipped.unturn(sub(along(origin, up, hit.distance_m), center));
            let on_face = (0..3).any(|a| close(local[a].abs(), half[a]));
            let inside = (0..3).all(|a| local[a].abs() <= half[a] + 1e-9);
            assert!(on_face && inside, "{local:?}");
        }
        assert_eq!(
            ray_box_oriented(origin, up, center, half, tipped),
            Some(cut.hit)
        );
        // A ray from inside leaves through the top: in at 0, out 2 m on.
        let cut = cut_box_oriented([0.0, 0.0, 0.0], up, center, half, tipped).unwrap();
        assert!(
            close(cut.hit.distance_m, 0.0) && close(cut.exit.distance_m, 2.0),
            "{cut:?}"
        );
    }

    #[test]
    fn a_tipped_cylinder_is_cut_through_its_side_with_its_exit() {
        // A cylinder 2 m tall tipped 90 degrees about x lies along z: a ray up through the
        // middle of its axis crosses its side, 1 m of it (its diameter).
        let (base, radius, height) = ([0.0; 3], 0.5, 2.0);
        let tipped = Orientation {
            yaw_deg: 0.0,
            pitch_deg: 90.0,
            roll_deg: 0.0,
        };
        let middle = tipped.turn([0.0, height / 2.0, 0.0]);
        let origin = [middle[0], middle[1] - 5.0, middle[2]];
        let up = [0.0, 1.0, 0.0];
        let cut = cut_cylinder_oriented(origin, up, base, radius, height, tipped).unwrap();
        assert!(
            close(cut.hit.distance_m, 4.5) && close3(cut.hit.normal, [0.0, -1.0, 0.0]),
            "{cut:?}"
        );
        assert!(
            close(cut.exit.distance_m, 5.5) && close3(cut.exit.normal, [0.0, 1.0, 0.0]),
            "{cut:?}"
        );
        assert_eq!(
            ray_cylinder_oriented(origin, up, base, radius, height, tipped),
            Some(cut.hit)
        );
        // With only a yaw it is the upright cut: in through the base, out through the top.
        let origin = [0.0, -5.0, 0.0];
        let yawed = cut_cylinder_oriented(origin, up, base, radius, height, Orientation::yaw(20.0));
        assert_eq!(yawed, cut_cylinder(origin, up, base, radius, height));
        let yawed = yawed.unwrap();
        assert!(close(yawed.hit.distance_m, 5.0) && close(yawed.exit.distance_m, 7.0));
    }

    #[test]
    fn inside_is_distance_zero_against_the_ray() {
        let h = ray_box([0.1, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0; 3], [1.0; 3], 30.0).unwrap();
        assert_eq!(h.distance_m, 0.0);
        assert!(close3(h.normal, [-1.0, 0.0, 0.0]));
        let h = ray_sphere([0.1, 0.0, 0.0], [0.0, 2.0, 0.0], [0.0; 3], 1.0).unwrap();
        assert_eq!((h.distance_m, h.normal), (0.0, [-0.0, -1.0, -0.0]));
        let h = ray_cylinder([0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3], 1.0, 2.0).unwrap();
        assert_eq!(h.distance_m, 0.0);
    }

    #[test]
    fn a_mesh_is_cut_by_its_triangles_from_either_side() {
        use gamecraft_world::TriMesh;
        // Two walls across x, each 2 m high and 4 m wide along z: a lone quad at x = 0
        // (facing -x) and one at x = 2 drawn with both sides, 0.2 m apart.
        let quad = |x: f64| vec![[x, 0.0, -2.0], [x, 0.0, 2.0], [x, 2.0, 2.0], [x, 2.0, -2.0]];
        let mut positions = quad(0.0);
        positions.extend(quad(2.0));
        positions.extend(quad(2.2));
        let mesh = TriMesh::new(
            positions,
            vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7, 8, 9, 10, 8, 10, 11],
        );
        // East from x = -5: in at the first triangle met, the lone wall at x = 0, its normal
        // facing the ray; out at the next crossing, the double wall's near side at x = 2,
        // its normal on along the ray: what a round goes through runs from the first
        // triangle to the next, whatever drew them.
        let cut = cut_mesh([-5.0, 1.0, 0.3], [1.0, 0.0, 0.0], &mesh).unwrap();
        assert!(
            close(cut.hit.distance_m, 5.0) && close3(cut.hit.normal, [-1.0, 0.0, 0.0]),
            "{cut:?}"
        );
        assert!(
            close(cut.exit.distance_m, 7.0) && close3(cut.exit.normal, [1.0, 0.0, 0.0]),
            "{cut:?}"
        );
        // A wall drawn once has no far side: out a surface's thickness on, the normal turned.
        let lone = TriMesh::new(quad(0.0), vec![0, 1, 2, 0, 2, 3]);
        let cut = cut_mesh([-5.0, 1.0, 0.3], [1.0, 0.0, 0.0], &lone).unwrap();
        assert!(
            close(cut.hit.distance_m, 5.0) && close3(cut.hit.normal, [-1.0, 0.0, 0.0]),
            "{cut:?}"
        );
        assert!(
            close(cut.exit.distance_m, 5.0 + MESH_SURFACE_M)
                && close3(cut.exit.normal, [1.0, 0.0, 0.0]),
            "{cut:?}"
        );
        // West from x = 5: in at the double wall's near side (x = 2.2), facing the ray; out
        // at its far side (x = 2), along it.
        let cut = cut_mesh([5.0, 1.0, -0.3], [-1.0, 0.0, 0.0], &mesh).unwrap();
        assert!(
            close(cut.hit.distance_m, 2.8) && close3(cut.hit.normal, [1.0, 0.0, 0.0]),
            "{cut:?}"
        );
        assert!(
            close(cut.exit.distance_m, 3.0) && close3(cut.exit.normal, [-1.0, 0.0, 0.0]),
            "{cut:?}"
        );
        assert_eq!(
            ray_mesh([5.0, 1.0, -0.3], [-1.0, 0.0, 0.0], &mesh),
            Some(cut.hit)
        );
        // Over the top, past a wall's end, without a direction, or not finite: a miss.
        assert!(cut_mesh([-5.0, 2.5, 0.0], [1.0, 0.0, 0.0], &mesh).is_none());
        assert!(cut_mesh([-5.0, 1.0, 2.5], [1.0, 0.0, 0.0], &mesh).is_none());
        assert!(cut_mesh([0.0; 3], [0.0; 3], &mesh).is_none());
        assert!(cut_mesh([f64::NAN, 1.0, 0.0], [1.0, 0.0, 0.0], &mesh).is_none());
        // From on a wall: distance 0. Along the diagonal two triangles share: a hit.
        assert!(close(
            cut_mesh([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], &mesh)
                .unwrap()
                .hit
                .distance_m,
            0.0
        ));
        let on_the_diagonal = cut_mesh([-5.0, 1.0, 0.0], [1.0, 0.0, 0.0], &mesh).unwrap();
        assert!(close(on_the_diagonal.hit.distance_m, 5.0));
        // A triangle that is not one (a corner that is not finite, no area, an index past
        // the corners) is skipped, not a crash.
        let junk = TriMesh::new(
            vec![
                [f64::NAN, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [2.0, 0.0, 0.0],
                [0.0, 0.0, 5.0],
            ],
            vec![0, 1, 2, 3, 4, 5, 0, 4, 6],
        );
        assert!(cut_mesh([0.2, 0.0, -5.0], [0.0, 0.0, 1.0], &junk).is_none());
        assert!(cut_mesh([0.0; 3], [0.0, 1.0, 0.0], &TriMesh::default()).is_none());
    }

    #[test]
    fn a_prism_is_cut_through_its_walls_roof_and_floor() {
        use gamecraft_world::prism::rings_of;
        let ell = vec![
            [0.0, 0.0],
            [4.0, 0.0],
            [4.0, 2.0],
            [2.0, 2.0],
            [2.0, 4.0],
            [0.0, 4.0],
        ];
        let (rings, _) = rings_of(&ell, &[], [1.0, 1.0]);
        // Through the long arm: in at x = 0, out at x = 4.
        let cut = cut_prism([-5.0, 1.0, 1.0], [2.0, 0.0, 0.0], &rings, 3.0).unwrap();
        assert!(
            close(cut.hit.distance_m, 5.0) && close3(cut.hit.normal, [-1.0, 0.0, 0.0]),
            "{cut:?}"
        );
        assert!(
            close(cut.exit.distance_m, 9.0) && close3(cut.exit.normal, [1.0, 0.0, 0.0]),
            "{cut:?}"
        );
        assert_eq!(
            ray_prism([-5.0, 1.0, 1.0], [1.0, 0.0, 0.0], &rings, 3.0),
            Some(cut.hit)
        );
        // Through the short arm: out at the inner wall x = 2.
        let cut = cut_prism([-5.0, 1.0, 3.0], [1.0, 0.0, 0.0], &rings, 3.0).unwrap();
        assert!(
            close(cut.hit.distance_m, 5.0)
                && close(cut.exit.distance_m, 7.0)
                && close3(cut.exit.normal, [1.0, 0.0, 0.0]),
            "{cut:?}"
        );
        // Over the missing quadrant: in at z = 2, out at z = 0.
        let cut = cut_prism([3.0, 1.0, 10.0], [0.0, 0.0, -2.0], &rings, 3.0).unwrap();
        assert!(
            close(cut.hit.distance_m, 8.0) && close3(cut.hit.normal, [0.0, 0.0, 1.0]),
            "{cut:?}"
        );
        assert!(
            close(cut.exit.distance_m, 10.0) && close3(cut.exit.normal, [0.0, 0.0, -1.0]),
            "{cut:?}"
        );
        // Down through the roof, out through the floor.
        let cut = cut_prism([1.0, 10.0, 1.0], [0.0, -1.0, 0.0], &rings, 3.0).unwrap();
        assert!(
            close(cut.hit.distance_m, 7.0) && close3(cut.hit.normal, [0.0, 1.0, 0.0]),
            "{cut:?}"
        );
        assert!(
            close(cut.exit.distance_m, 10.0) && close3(cut.exit.normal, [0.0, -1.0, 0.0]),
            "{cut:?}"
        );
        // From inside: in at 0 against the ray, out at x = 4.
        let cut = cut_prism([1.0, 1.0, 1.0], [2.0, 0.0, 0.0], &rings, 3.0).unwrap();
        assert_eq!(cut.hit.distance_m, 0.0);
        assert!(close3(cut.hit.normal, [-1.0, 0.0, 0.0]));
        assert!(close(cut.exit.distance_m, 3.0), "{cut:?}");
        // Misses: away from it, over the roof, through the missing quadrant, no height, no
        // direction, a number that is not finite.
        assert!(cut_prism([3.0, 1.0, 10.0], [0.0, 0.0, 1.0], &rings, 3.0).is_none());
        assert!(cut_prism([1.0, 5.0, 10.0], [0.0, 0.0, -1.0], &rings, 3.0).is_none());
        assert!(cut_prism([3.0, 1.0, 3.0], [1.0, 0.0, 0.0], &rings, 3.0).is_none());
        assert!(cut_prism([-5.0, 1.0, 1.0], [1.0, 0.0, 0.0], &rings, 0.0).is_none());
        assert!(cut_prism([-5.0, 1.0, 1.0], [0.0; 3], &rings, 3.0).is_none());
        assert!(cut_prism([-5.0, 1.0, 1.0], [f64::NAN, 0.0, 0.0], &rings, 3.0).is_none());
        // From very far away: a hit at a distance that is still finite, or none.
        if let Some(cut) = cut_prism([1e300, 1.0, 1.0], [-1.0, 0.0, 0.0], &rings, 3.0) {
            assert!(cut.hit.distance_m.is_finite() && cut.hit.normal.iter().all(|c| c.is_finite()));
        }
    }

    #[test]
    fn a_prism_with_a_courtyard_is_cut_wall_by_wall() {
        use gamecraft_world::prism::rings_of;
        let square = vec![[0.0, 0.0], [6.0, 0.0], [6.0, 6.0], [0.0, 6.0]];
        let (rings, _) = rings_of(
            &square,
            &[vec![[2.0, 2.0], [4.0, 2.0], [4.0, 4.0], [2.0, 4.0]]],
            [1.0, 1.0],
        );
        // In at x = 0 and out at x = 2, the inner wall: the first wall, not the building.
        let cut = cut_prism([-5.0, 1.0, 3.0], [1.0, 0.0, 0.0], &rings, 3.0).unwrap();
        assert!(
            close(cut.hit.distance_m, 5.0) && close(cut.exit.distance_m, 7.0),
            "{cut:?}"
        );
        assert!(close3(cut.exit.normal, [1.0, 0.0, 0.0]), "{cut:?}");
        // Down from above the courtyard, and up from its floor: through the hole, a miss.
        assert!(cut_prism([3.0, 10.0, 3.0], [0.0, -1.0, 0.0], &rings, 3.0).is_none());
        assert!(cut_prism([3.0, 0.5, 3.0], [0.0, 1.0, 0.0], &rings, 3.0).is_none());
        // From the courtyard into the east wall: in at x = 4, out at x = 6.
        let cut = cut_prism([3.0, 1.0, 3.0], [1.0, 0.0, 0.0], &rings, 3.0).unwrap();
        assert!(
            close(cut.hit.distance_m, 1.0) && close3(cut.hit.normal, [-1.0, 0.0, 0.0]),
            "{cut:?}"
        );
        assert!(
            close(cut.exit.distance_m, 3.0) && close3(cut.exit.normal, [1.0, 0.0, 0.0]),
            "{cut:?}"
        );
        // From inside the west wall, west: in at 0 against the ray, out at x = 0.
        let cut = cut_prism([1.0, 1.0, 3.0], [-1.0, 0.0, 0.0], &rings, 3.0).unwrap();
        assert_eq!(cut.hit.distance_m, 0.0);
        assert!(close3(cut.hit.normal, [1.0, 0.0, 0.0]), "{cut:?}");
        assert!(
            close(cut.exit.distance_m, 1.0) && close3(cut.exit.normal, [-1.0, 0.0, 0.0]),
            "{cut:?}"
        );
    }

    #[test]
    fn sphere_through_the_centre_and_misses() {
        let h = ray_sphere([0.0, 0.0, 7.0], [0.0, 0.0, -1.0], [0.0; 3], 2.0).unwrap();
        assert!(close(h.distance_m, 5.0) && close3(h.normal, [0.0, 0.0, 1.0]));
        assert!(ray_sphere([0.0, 3.0, 7.0], [0.0, 0.0, -1.0], [0.0; 3], 2.0).is_none());
        assert!(ray_sphere([0.0, 0.0, 7.0], [0.0, 0.0, 1.0], [0.0; 3], 2.0).is_none());
        assert!(ray_sphere([0.0, 0.0, 7.0], [0.0, 0.0, -1.0], [0.0; 3], 0.0).is_none());
    }

    #[test]
    fn cylinder_side_caps_and_misses() {
        let base = [0.0, 1.0, 0.0];
        let h = ray_cylinder([4.0, 2.0, 0.0], [-1.0, 0.0, 0.0], base, 1.0, 2.0).unwrap();
        assert!(close(h.distance_m, 3.0) && close3(h.normal, [1.0, 0.0, 0.0]));
        let h = ray_cylinder([0.5, 9.0, 0.0], [0.0, -1.0, 0.0], base, 1.0, 2.0).unwrap();
        assert!(close(h.distance_m, 6.0) && close3(h.normal, [0.0, 1.0, 0.0]));
        let h = ray_cylinder([0.0, -4.0, 0.5], [0.0, 1.0, 0.0], base, 1.0, 2.0).unwrap();
        assert!(close(h.distance_m, 5.0) && close3(h.normal, [0.0, -1.0, 0.0]));
        // A slanted ray over the top edge hits the cap, not the side.
        let h = ray_cylinder([3.0, 6.0, 0.0], [-1.0, -1.0, 0.0], base, 1.0, 2.0).unwrap();
        assert!(close(h.distance_m, 3.0 * 2f64.sqrt()), "{h:?}");
        assert!(close3(h.normal, [0.0, 1.0, 0.0]));
        // Above the top, beside, and the side of the infinite cylinder below the base.
        assert!(ray_cylinder([4.0, 3.5, 0.0], [-1.0, 0.0, 0.0], base, 1.0, 2.0).is_none());
        assert!(ray_cylinder([4.0, 2.0, 2.0], [-1.0, 0.0, 0.0], base, 1.0, 2.0).is_none());
        assert!(ray_cylinder([4.0, 0.0, 0.0], [-1.0, 0.0, 0.0], base, 1.0, 2.0).is_none());
    }

    #[test]
    fn capsule_side_caps_inside_and_misses() {
        let (a, b) = ([0.0, 0.3, 0.0], [0.0, 1.5, 0.0]);
        let h = ray_capsule([5.0, 1.0, 0.0], [-1.0, 0.0, 0.0], a, b, 0.3).unwrap();
        assert!(
            close(h.distance_m, 4.7) && close3(h.normal, [1.0, 0.0, 0.0]),
            "{h:?}"
        );
        let h = ray_capsule([0.0, 9.0, 0.0], [0.0, -1.0, 0.0], a, b, 0.3).unwrap();
        assert!(
            close(h.distance_m, 7.2) && close3(h.normal, [0.0, 1.0, 0.0]),
            "{h:?}"
        );
        let h = ray_capsule([0.0, 1.0, 0.1], [1.0, 0.0, 0.0], a, b, 0.3).unwrap();
        assert_eq!(h.distance_m, 0.0);
        assert!(ray_capsule([5.0, 2.0, 0.0], [-1.0, 0.0, 0.0], a, b, 0.3).is_none());
        assert!(ray_capsule([5.0, 1.0, 0.0], [1.0, 0.0, 0.0], a, b, 0.3).is_none());
        // A slanted ray grazing the top cap.
        let h = ray_capsule([3.0, 1.5 + 0.2, 0.0], [-1.0, 0.0, 0.0], a, b, 0.3).unwrap();
        assert!(h.distance_m > 2.7 && h.distance_m < 3.0, "{h:?}");
    }

    #[test]
    fn hostile_numbers_miss_or_hit_finitely() {
        let big = [1e300, -1e300, 1e300];
        for d in [big, [1e-300, 0.0, 0.0], [0.0, -1.0, 0.0]] {
            for o in [big, [0.0, 5.0, 0.0], [f64::MAX, 0.0, 0.0]] {
                for h in [
                    ray_box(o, d, [0.0; 3], [1e300; 3], 1e300),
                    ray_sphere(o, d, big, 1e300),
                    ray_cylinder(o, d, big, 1e300, 1e300),
                    ray_capsule(o, d, big, [0.0; 3], 1e300),
                ]
                .into_iter()
                .flatten()
                {
                    assert!(h.distance_m.is_finite() && h.normal.iter().all(|c| c.is_finite()));
                }
            }
        }
        assert_eq!(normalize([0.0, 0.0, 0.0]), None);
        assert_eq!(normalize([f64::NAN, 0.0, 0.0]), None);
        assert_eq!(normalize([1e-300, 0.0, 0.0]), Some([1.0, 0.0, 0.0]));
        assert_eq!(normalize([0.0, -1e300, 0.0]), Some([0.0, -1.0, 0.0]));
    }
}
