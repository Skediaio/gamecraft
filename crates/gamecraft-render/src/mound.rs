//! What a load of soil draws as: a mound over the opening of what carries it
//! (`docs/design/soil.md`, *A load is drawn*), since 2026-12-21.
//!
//! An entity that carries soil (a `load`) shows it as a heap standing on the top face of its
//! box: a bucket's opening, the plate of a truck's bed, a wagon's. The heap is the free one of
//! the soil's angle of repose over that face, its plan the face with the corners cut, grown
//! from the middle of the face by the cube root of how full the carrier is ([`Mound::of`]).
//! A free heap over a rectangle always reaches its ridge: a ridge over a long bed, a point
//! over a square bucket's opening, and the mound is the largest that stands within the face
//! when the carrier is full. What the carrier holds out of sight (a bucket's inside, the
//! soil between the walls of a bed) is not drawn: the mound says how much is carried, as a
//! heap over a rim does, and it never stands steeper than the soil heaps.
//!
//! The mesh is made again at every build of the scene, from the document and the running
//! state as the host hands it ([`Mound::mesh`]): derived data, never stored (AGENTS.md, rule
//! 2). Nothing of the simulation reads it, so no state hash moves with it.

use crate::mesh::MeshData;
use gamecraft_math::{Portable, deg_to_rad};
use gamecraft_world::limits::TOOL_CAPACITY_DEFAULT_M3;
use gamecraft_world::{Entity, Scale, Shape, ShapeKind, Soil, SoilLoad, Tool};

/// How far the corners of a mound's plan are cut, as a share of its shorter half-side.
const CORNER_CUT: f64 = 0.5;
/// The steepest angle of repose a mound heaps at, degrees. A soil's may be up to 90, where it
/// stands as dumped; a mound stays a heap at this one, not a tower.
const STEEPEST_REPOSE_DEG: f64 = 80.0;
/// How far a mound's base sinks into its carrier's top face, metres, so that no edge of the
/// one lies on an edge of the other; at most a quarter of the face's height.
const SINK_M: f64 = 0.01;
/// The points of a mound's plan: the opening's rectangle, each corner cut.
const PLAN_POINTS: usize = 8;
/// A mound whose half-side or height stays under this, metres, draws nothing.
const LEAST_M: f64 = 1e-4;
/// Two points of a crown nearer each other than this, metres, are the same point: the ridge
/// a heap closes on is a line, and the sums that put its ends there leave a remainder.
const SAME_POINT_M: f64 = 1e-9;
/// How many times a crown's points are folded into the plan's sides moved in, until each lies
/// within all of them.
const FOLD_PASSES: usize = 4;
/// The most vertices a mound's mesh has ([`Mound::mesh`]): four a side.
pub const MESH_VERTICES: usize = 4 * PLAN_POINTS;
/// The most triangles a mound's mesh has: two a side (a ridge's ends close to one).
pub const MESH_TRIANGLES: usize = 2 * PLAN_POINTS;

/// A heap of soil over the top face of the box that carries it, in the entity's own frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mound {
    /// The middle of the face it stands on: the middle of the box's top, sunk a little into it.
    pub base: [f64; 3],
    /// The unit direction the carrier's edge runs in, over its own x-z plane.
    pub along: [f64; 2],
    /// The half-sides of the plan along the edge and across it, metres.
    pub half: [f64; 2],
    /// The tangent of the angle the sides heap at: the soil's angle of repose.
    pub slope: f64,
    /// How high the mound stands over its base, metres.
    pub height: f64,
}

/// The soil `e` carries, when it is a load the renderer heaps: a `load` on an entity whose
/// `tool` holds one (a bucket, a body) or that has no tool at all (a wagon that `soil.take`
/// filled). A blade's is not: a blade holds nothing.
pub fn carried(e: &Entity) -> Option<&SoilLoad> {
    let load = e.load()?;
    e.tool().is_none_or(Tool::holds).then_some(load)
}

/// Why the soil `e` carries is not drawn, when [`carried`] says it should be and it cannot
/// be: `None` when it can, or when the numbers say nothing (a dusting, a number that is not
/// one: nothing is said of what there is to see).
pub fn unheaped(e: &Entity) -> Option<String> {
    carried(e)?;
    let shape = e.shape();
    let shape = match shape {
        Some(shape) if shape.visible => shape,
        Some(_) => {
            return Some(
                "has a hidden shape, and a load is heaped on a box that is drawn".to_owned(),
            );
        }
        None => return Some("has no shape, and a load is heaped on a box".to_owned()),
    };
    if shape.kind != ShapeKind::Box {
        return Some(format!(
            "is drawn as a {}, and a load is heaped on a box",
            shape.kind.name()
        ));
    }
    None
}

impl Mound {
    /// The mound `load` draws as over the top face of `shape` (a box; `None` for any other
    /// kind), scaled by `scale`: [`None`] for a tool that holds nothing, for a volume that is
    /// not a positive number, and for a mound too small to see.
    ///
    /// - **How full:** the volume over the capacity, the tool's ([`Tool::capacity_m3`]) or
    ///   [`TOOL_CAPACITY_DEFAULT_M3`] without a tool, kept to at most 1.
    /// - **How big:** the largest heap the face holds at the soil's angle of repose (`soil`;
    ///   the engine's earth where the world knows none), grown from the middle of the face by
    ///   the cube root of how full: its plan and its height alike, so what it draws is a
    ///   share of what the face heaps.
    /// - **The way of the edge:** the plan runs along the tool's edge, a bucket's cutting edge
    ///   or a body's tail, as the face's axis that is nearer to it, and is as wide as that
    ///   edge where it is shorter than the face; without an edge (no tool, or one that stands
    ///   upright), along the face's longer side.
    pub fn of(
        load: &SoilLoad,
        tool: Option<&Tool>,
        shape: &Shape,
        scale: Scale,
        soil: Option<Soil>,
    ) -> Option<Mound> {
        if tool.is_some_and(|t| !t.holds()) || shape.kind != ShapeKind::Box {
            return None;
        }
        let size = scale.times(shape.size);
        if size.iter().any(|v| !v.is_finite() || *v <= 0.0) {
            return None;
        }
        let capacity = tool.map_or(TOOL_CAPACITY_DEFAULT_M3, Tool::capacity_m3);
        if !(capacity.is_finite() && capacity > 0.0) {
            return None;
        }
        if !(load.volume_m3.is_finite() && load.volume_m3 > 0.0) {
            return None;
        }
        let full = (load.volume_m3 / capacity).clamp(0.0, 1.0);
        if !(full.is_finite() && full > 0.0) {
            return None;
        }
        // The face's half-sides along x and along z.
        let (long_x, long_z) = (size[0] / 2.0, size[2] / 2.0);
        // The edge's way in the scaled frame, as the axis it lies nearer to, and how wide it
        // is on that axis: a tool's edge, else the face's longer side.
        let over_the_face = tool.and_then(|tool| {
            let [a, b] = tool.edge;
            let way = [(b[0] - a[0]) * scale.x, (b[2] - a[2]) * scale.z];
            ((way[0].abs() > 1e-9 || way[1].abs() > 1e-9)
                && way[0].is_finite()
                && way[1].is_finite())
            .then_some(way)
        });
        let (along, along_x, across_x) = match over_the_face {
            Some(way) if way[0].abs() >= way[1].abs() => {
                ([1.0, 0.0], long_x.min(way[0].abs() / 2.0), long_z)
            }
            Some(way) => ([0.0, 1.0], long_z.min(way[1].abs() / 2.0), long_x),
            None if long_x < long_z => ([0.0, 1.0], long_z, long_x),
            None => ([1.0, 0.0], long_x, long_z),
        };
        let grown = full.pcbrt();
        let half = [along_x * grown, across_x * grown];
        let repose = soil.map_or(Soil::EARTH.repose_deg, |s| s.repose_deg);
        let repose = if repose.is_finite() {
            repose.clamp(1.0, STEEPEST_REPOSE_DEG)
        } else {
            Soil::EARTH.repose_deg
        };
        let slope = deg_to_rad(repose).ptan();
        let height = grown * along_x.min(across_x) * slope;
        let sink = SINK_M.min(size[1] / 4.0);
        let base = [0.0, size[1] - sink, 0.0];
        let mound = Mound {
            base,
            along,
            half,
            slope,
            height,
        };
        let seen = half.iter().all(|h| h.is_finite() && *h > LEAST_M)
            && along_x.is_finite()
            && across_x.is_finite()
            && height.is_finite()
            && height > LEAST_M;
        seen.then_some(mound)
    }

    /// The mound as a mesh in the entity's own frame, in metres: eight sides heaped at the
    /// angle of repose, smooth round the plan, up to the ridge or the point its plan closes
    /// on. Triangles are counter-clockwise seen from outside; the base is open (it lies on
    /// the carrier's face) and so is a ridge, too thin to draw. At most 16 triangles and 32
    /// vertices.
    pub fn mesh(&self) -> MeshData {
        let [along_x, along_z] = self.along;
        let across = [-along_z, along_x];
        let [x, _, z] = self.base;
        let place = |u: f64, w: f64, y: f64| {
            [
                x + along_x * u + across[0] * w,
                y,
                z + along_z * u + across[1] * w,
            ]
        };
        // The plan: the rectangle of the face's half-sides, its corners cut, gone round with
        // the outside on the right of the way (seen from above).
        let [a, b] = self.half;
        let cut = CORNER_CUT * a.min(b);
        let plan = [
            [a, b - cut],
            [a, -b + cut],
            [a - cut, -b],
            [-a + cut, -b],
            [-a, -b + cut],
            [-a, b - cut],
            [-a + cut, b],
            [a - cut, b],
        ];
        let crown = inset(&plan, self.height / self.slope);
        let [_, y0, _] = self.base;
        let y1 = y0 + self.height;
        let foot: Vec<[f64; 3]> = plan.iter().map(|&[u, w]| place(u, w, y0)).collect();
        // The crown's points, each the same as an earlier one it lies on: a ridge's ends are
        // one point each, so the sides that meet there close exactly.
        let mut top: Vec<[f64; 3]> = Vec::with_capacity(PLAN_POINTS);
        for &[u, w] in &crown {
            let at = place(u, w, y1);
            let same = top.iter().copied().find(|p| near(*p, at));
            top.push(same.unwrap_or(at));
        }
        // Each side's normal; a side that closed entirely has none.
        let sides: Vec<[f64; 3]> = (0..PLAN_POINTS)
            .map(|i| {
                unit(cross(
                    sub(ring(&foot, i + 1), ring(&foot, i)),
                    sub(ring(&top, i), ring(&foot, i)),
                ))
            })
            .collect();
        let mut mesh = MeshData::default();
        let vertex = |mesh: &mut MeshData, at: [f64; 3], normal: [f64; 3]| {
            mesh.positions.push(at.map(|v| v as f32));
            mesh.normals.push(normal.map(|v| v as f32));
            u32::try_from(mesh.positions.len().saturating_sub(1)).unwrap_or(u32::MAX)
        };
        // A corner's normal: the two sides that meet there, smoothed.
        let smooth = |i: usize| {
            let before = ring(&sides, i + PLAN_POINTS - 1);
            let after = ring(&sides, i);
            match (before == [0.0; 3], after == [0.0; 3]) {
                (true, true) => [0.0, 1.0, 0.0],
                (true, false) => after,
                (false, true) => before,
                _ => unit([
                    before[0] + after[0],
                    before[1] + after[1],
                    before[2] + after[2],
                ]),
            }
        };
        for i in 0..PLAN_POINTS {
            if ring(&sides, i) == [0.0; 3] {
                continue;
            }
            let (f, t) = (ring(&foot, i), ring(&top, i));
            let (f_next, t_next) = (ring(&foot, i + 1), ring(&top, i + 1));
            let v00 = vertex(&mut mesh, f, smooth(i));
            let v10 = vertex(&mut mesh, f_next, smooth(i + 1));
            let v01 = vertex(&mut mesh, t, smooth(i));
            let v11 = vertex(&mut mesh, t_next, smooth(i + 1));
            triangle(&mut mesh, [v00, v10, v11], [f, f_next, t_next]);
            triangle(&mut mesh, [v00, v11, v01], [f, t_next, t]);
        }
        mesh
    }

    /// Where the mound's top is highest, in the entity's own frame: over the middle of its base.
    pub fn apex(&self) -> [f64; 3] {
        let [x, y, z] = self.base;
        [x, y + self.height, z]
    }
}

/// The point `i` of a ring of [`PLAN_POINTS`], round to the first; a ring's index is never
/// out of it, so the fallback is not reached.
fn ring<T: Copy + Default>(points: &[T], i: usize) -> T {
    points.get(i % PLAN_POINTS).copied().unwrap_or_default()
}

/// The convex polygon `points`, gone round with the outside on the right of the way, moved in
/// by `distance` on every side: the lines of its sides, each moved in, and where they meet.
/// A heap at its angle of repose closes on a ridge or a point, and where sides meet there
/// their lines cross outside the polygon the others make (a miter's overshoot): every point
/// is folded into the sides moved in until it lies within all of them, so the crown never
/// opens the other way. A distance that is not a positive number moves nothing.
fn inset(points: &[[f64; 2]; PLAN_POINTS], distance: f64) -> [[f64; 2]; PLAN_POINTS] {
    if !(distance.is_finite() && distance > 0.0) {
        return *points;
    }
    let mut moved: Vec<[f64; 2]> = (0..PLAN_POINTS)
        .map(|i| {
            let before = ring(points, i + PLAN_POINTS - 1);
            let here = ring(points, i);
            let after = ring(points, i + 1);
            let n0 = outward(before, here);
            let n1 = outward(here, after);
            let (denom, miter) = match (n0, n1) {
                (Some(n0), Some(n1)) => {
                    let denom = 1.0 + (n0[0] * n1[0] + n0[1] * n1[1]);
                    (denom, [n0[0] + n1[0], n0[1] + n1[1]])
                }
                (Some(only), None) | (None, Some(only)) => (1.0, only),
                (None, None) => (1.0, [0.0; 2]),
            };
            let by = if denom > 1e-9 {
                distance / denom
            } else {
                distance
            };
            [here[0] - miter[0] * by, here[1] - miter[1] * by]
        })
        .collect();
    for _ in 0..FOLD_PASSES {
        for m in moved.iter_mut() {
            for i in 0..PLAN_POINTS {
                let a = ring(points, i);
                if let Some(n) = outward(a, ring(points, i + 1)) {
                    // How far `m` lies beyond the side moved in by `distance`: back onto it.
                    let over = (m[0] - a[0]) * n[0] + (m[1] - a[1]) * n[1] + distance;
                    if over > 0.0 {
                        *m = [m[0] - n[0] * over, m[1] - n[1] * over];
                    }
                }
            }
        }
    }
    // A point that still left the sides moved in says the crown is nothing: all close onto
    // the middle.
    let middle = points.iter().fold([0.0; 2], |m, p| {
        [
            m[0] + p[0] / PLAN_POINTS as f64,
            m[1] + p[1] / PLAN_POINTS as f64,
        ]
    });
    let inside = |m: [f64; 2]| {
        (0..PLAN_POINTS).all(|i| {
            let a = ring(points, i);
            match outward(a, ring(points, i + 1)) {
                Some(n) => (m[0] - a[0]) * n[0] + (m[1] - a[1]) * n[1] + distance <= 1e-9,
                None => true,
            }
        })
    };
    if moved.iter().all(|&m| inside(m)) {
        std::array::from_fn(|i| ring(&moved, i))
    } else {
        [middle; PLAN_POINTS]
    }
}

/// The unit normal of the side from `a` to `b` that points away from a polygon gone round
/// with the outside on the right; `None` for a side without length.
fn outward(a: [f64; 2], b: [f64; 2]) -> Option<[f64; 2]> {
    let e = [b[0] - a[0], b[1] - a[1]];
    let length = (e[0] * e[0] + e[1] * e[1]).sqrt();
    (length.is_finite() && length > 0.0).then(|| [-e[1] / length, e[0] / length])
}

/// Whether two points lie within [`SAME_POINT_M`] of each other, on every axis.
fn near(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() <= SAME_POINT_M)
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// A unit vector along `v`, or the zero vector for one without length.
fn unit(v: [f64; 3]) -> [f64; 3] {
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if length.is_finite() && length > 0.0 {
        v.map(|c| c / length)
    } else {
        [0.0; 3]
    }
}

/// Adds the triangle of the vertices `of` to `mesh` unless its corners `at` lie on one line
/// (a side that closed).
fn triangle(mesh: &mut MeshData, of: [u32; 3], at: [[f64; 3]; 3]) {
    let [[a0, a1, a2], [b0, b1, b2], [c0, c1, c2]] = at;
    if cross([b0 - a0, b1 - a1, b2 - a2], [c0 - a0, c1 - a1, c2 - a2]) == [0.0; 3] {
        return;
    }
    mesh.indices.extend(of);
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAND: Soil = Soil {
        repose_deg: 32.0,
        ..Soil::SAND
    };
    /// The bucket of the tool-dig scene: a box of 1 m, its edge along its front bottom.
    fn bucket() -> (Shape, Tool) {
        (
            Shape {
                kind: ShapeKind::Box,
                size: [1.0; 3],
                ..Shape::default()
            },
            Tool::bucket([[0.5, 0.0, -0.5], [0.5, 0.0, 0.5]]),
        )
    }
    /// The bed of the dump-body scene: a plate 2.4 by 0.2 by 5.6 m, its tail along x.
    fn bed() -> (Shape, Tool) {
        let mut tool = Tool::body([[-1.2, 0.1, 2.8], [1.2, 0.1, 2.8]]);
        tool.capacity_m3 = Some(4.0);
        (
            Shape {
                kind: ShapeKind::Box,
                size: [2.4, 0.2, 5.6],
                ..Shape::default()
            },
            tool,
        )
    }

    fn heap(volume: f64, tool: Option<&Tool>, shape: &Shape, soil: Option<Soil>) -> Option<Mound> {
        Mound::of(
            &SoilLoad::new(volume, "sand", None),
            tool,
            shape,
            Scale::ONE,
            soil,
        )
    }

    fn close(got: f64, want: f64, within: f64) -> bool {
        (got - want).abs() <= within
    }

    fn repose_tan(deg: f64) -> f64 {
        deg_to_rad(deg).ptan()
    }

    #[test]
    fn a_full_bucket_is_a_pyramid_over_its_opening_at_its_angle_of_repose() {
        let (shape, mut tool) = bucket();
        tool.capacity_m3 = Some(0.6);
        let mound = heap(0.6, Some(&tool), &shape, Some(SAND)).expect("a full bucket heaps");
        // The opening is the top of the box; its half-sides are the face's; the height is
        // half the shorter side times the tangent of 32 degrees.
        assert!(close(mound.base[1], 0.99, 1e-9), "{:?}", mound.base);
        assert_eq!(mound.half, [0.5, 0.5]);
        assert!(close(mound.height, 0.5 * repose_tan(32.0), 1e-12));
        // The edge runs along z.
        assert_eq!(mound.along, [0.0, 1.0]);
        // The crown closes on a point over the middle: eight sides, each one triangle.
        let mesh = mound.mesh();
        assert_eq!(mesh.triangle_count(), 8, "four sides and four cut corners");
        assert_eq!(mesh.positions.len(), 32);
        let apex = mesh
            .positions
            .iter()
            .copied()
            .max_by(|a, b| a[1].total_cmp(&b[1]))
            .expect("not empty");
        assert!(close(f64::from(apex[1]), mound.apex()[1], 1e-6));
        assert!(f64::from(apex[0]).abs() <= 1e-6 && f64::from(apex[2]).abs() <= 1e-6);
    }

    #[test]
    fn a_laden_bed_is_a_ridge_as_large_as_the_share_it_is_full() {
        let (shape, tool) = bed();
        let mound = heap(1.2, Some(&tool), &shape, Some(SAND)).expect("a laden bed heaps");
        let grown = (1.2_f64 / 4.0).cbrt();
        assert!(close(mound.half[0], 1.2 * grown, 1e-12));
        assert!(close(mound.half[1], 2.8 * grown, 1e-12));
        assert!(
            close(mound.height, grown * 1.2 * repose_tan(32.0), 1e-12),
            "{}",
            mound.height
        );
        // The tail runs along x: the plan's along is x, and the ridge runs down the bed.
        assert_eq!(mound.along, [1.0, 0.0]);
        let mesh = mound.mesh();
        // Two long sides of two triangles, six ends and hips of one.
        assert_eq!(mesh.triangle_count(), 10);
        // Fuller: bigger every way; the same load in a bigger body: lower.
        let full = heap(4.0, Some(&tool), &shape, Some(SAND)).expect("a full bed heaps");
        assert!(full.height > mound.height && full.half[0] > mound.half[0]);
        let mut bigger = tool.clone();
        bigger.capacity_m3 = Some(8.0);
        let low = heap(1.2, Some(&bigger), &shape, Some(SAND)).expect("it heaps");
        assert!(low.height < mound.height);
        // More than the capacity heaps as a full one.
        let over = heap(9.0, Some(&tool), &shape, Some(SAND)).expect("it heaps");
        assert_eq!(over, full);
    }

    #[test]
    fn nothing_is_heaped_on_what_cannot_be_seen_or_stand() {
        let (shape, mut tool) = bucket();
        tool.capacity_m3 = Some(0.6);
        let load = SoilLoad::new(0.6, "sand", None);
        assert!(heap(0.6, Some(&tool), &shape, Some(SAND)).is_some());
        // A blade holds nothing.
        let blade = Tool::blade([[0.5, 0.0, -0.5], [0.5, 0.0, 0.5]]);
        assert!(Mound::of(&load, Some(&blade), &shape, Scale::ONE, Some(SAND)).is_none());
        // Not a box.
        let sphere = Shape {
            kind: ShapeKind::Sphere,
            size: [1.0; 3],
            ..Shape::default()
        };
        assert!(Mound::of(&load, Some(&tool), &sphere, Scale::ONE, Some(SAND)).is_none());
        // A volume that is not a positive number, and a load too small to see.
        for volume in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            let load = SoilLoad::new(volume, "sand", None);
            assert!(Mound::of(&load, Some(&tool), &shape, Scale::ONE, Some(SAND)).is_none());
        }
        let mut huge = tool.clone();
        huge.capacity_m3 = Some(1e9);
        assert!(heap(1e-9, Some(&huge), &shape, Some(SAND)).is_none());
        // A soil whose angle is not a number heaps as earth's; one of 90 degrees heaps at
        // the steepest angle drawn; no soil known: earth's.
        let steep = Soil {
            repose_deg: 90.0,
            ..SAND
        };
        let mound = Mound::of(&load, Some(&tool), &shape, Scale::ONE, Some(steep)).unwrap();
        assert!(close(mound.height, 0.5 * repose_tan(80.0), 1e-12));
        let odd = Soil {
            repose_deg: f64::NAN,
            ..SAND
        };
        let mound = Mound::of(&load, Some(&tool), &shape, Scale::ONE, Some(odd)).unwrap();
        assert!(close(mound.height, 0.5 * repose_tan(35.0), 1e-12));
        let earth = Mound::of(&load, Some(&tool), &shape, Scale::ONE, None).unwrap();
        assert_eq!(earth, mound);
        // An edge that stands upright says no way: the heap runs along the longer side.
        let (shape, mut upright) = bed();
        upright.edge = [[0.0, 0.1, 2.8], [0.0, 1.1, 2.8]];
        let mound = heap(1.2, Some(&upright), &shape, Some(SAND)).unwrap();
        assert_eq!(mound.along, [0.0, 1.0]);
        assert_eq!(
            mound.half,
            [2.8 * (1.2_f64 / 4.0).cbrt(), 1.2 * (1.2_f64 / 4.0).cbrt()]
        );
    }

    #[test]
    fn the_mesh_faces_out_and_heaps_within_the_face() {
        // Plates and boxes of many proportions, as full as a heap gets and less.
        for &(sx, sz) in &[
            (2.4, 5.6),
            (5.6, 2.4),
            (1.0, 1.0),
            (1.0, 3.0),
            (3.0, 1.0),
            (0.8, 0.9),
        ] {
            let shape = Shape {
                kind: ShapeKind::Box,
                size: [sx, 0.2, sz],
                ..Shape::default()
            };
            let mut tool = Tool::body([[-sx / 2.0, 0.1, sz / 2.0], [sx / 2.0, 0.1, sz / 2.0]]);
            for &capacity in &[4.0, 1.0] {
                tool.capacity_m3 = Some(capacity);
                for share in [0.02, 0.3, 0.7, 0.999, 1.0] {
                    let volume = capacity * share;
                    let mound = heap(volume, Some(&tool), &shape, Some(SAND)).unwrap();
                    let mesh = mound.mesh();
                    assert!(
                        (8..=16).contains(&mesh.triangle_count()),
                        "{}",
                        mesh.triangle_count()
                    );
                    assert_eq!(mesh.normals.len(), mesh.positions.len());
                    assert!(mesh.uvs.is_none());
                    let position = |i: u32| mesh.positions[i as usize].map(f64::from);
                    let normal = |i: u32| mesh.normals[i as usize].map(f64::from);
                    for triangle in mesh.triangles() {
                        let [a, b, c] = triangle.map(position);
                        let facing = unit(cross(sub(b, a), sub(c, a)));
                        // Every triangle lies off one line (the closed ones are left out),
                        // its winding faces up and away from the middle, and each corner's
                        // normal agrees with its face.
                        assert!(facing != [0.0; 3], "{triangle:?}");
                        assert!(facing[1] > 0.0, "{facing:?}");
                        let middle = [(a[0] + b[0] + c[0]) / 3.0, 0.0, (a[2] + b[2] + c[2]) / 3.0];
                        assert!(
                            facing[0] * middle[0] + facing[2] * middle[2] >= -1e-9,
                            "{facing:?} at {middle:?}"
                        );
                        for &i in &triangle {
                            let n = normal(i);
                            assert!(close(n[0] * n[0] + n[1] * n[1] + n[2] * n[2], 1.0, 1e-5));
                            assert!(
                                n[1] > 0.0
                                    && n[0] * facing[0] + n[1] * facing[1] + n[2] * facing[2] > 0.0
                            );
                        }
                    }
                    // Within the face, on it and up to its height: the bounds of the plan.
                    let (low, high) = mesh.bounds().unwrap();
                    assert!(
                        f64::from(low[0]) >= -sx / 2.0 - 1e-6
                            && f64::from(high[0]) <= sx / 2.0 + 1e-6
                    );
                    assert!(
                        f64::from(low[2]) >= -sz / 2.0 - 1e-6
                            && f64::from(high[2]) <= sz / 2.0 + 1e-6
                    );
                    assert!(close(f64::from(low[1]), mound.base[1], 1e-6));
                    assert!(close(f64::from(high[1]), mound.apex()[1], 1e-6));
                    // No side stands steeper than the soil heaps: the top is never higher
                    // than the base's farthest point allows at the angle of repose.
                    let (dx, dz) = (f64::from(high[0] - low[0]), f64::from(high[2] - low[2]));
                    assert!(mound.height <= dx.max(dz) / 2.0 * mound.slope * 1.001);
                }
            }
        }
    }

    #[test]
    fn a_load_without_a_tool_heaps_as_a_tools_would() {
        // A wagon `soil.take` filled: a box of 1.2 by 0.6 by 2 m with 0.5 m3 of sand, no tool:
        // half full against the default capacity of 1 m3, along its longer side.
        let shape = Shape {
            kind: ShapeKind::Box,
            size: [1.2, 0.6, 2.0],
            ..Shape::default()
        };
        let mound = heap(0.5, None, &shape, Some(SAND)).unwrap();
        assert_eq!(mound.along, [0.0, 1.0]);
        assert!(close(mound.half[0], 1.0 * 0.5_f64.cbrt(), 1e-12));
        assert!(close(mound.half[1], 0.6 * 0.5_f64.cbrt(), 1e-12));
        assert!(close(mound.base[1], 0.59, 1e-9));
        // A bucket's edge that is shorter than its box is as wide as the heap: a 0.6 m edge
        // on the 1 m box heaps over 0.6 m of it.
        let (shape, mut narrow) = bucket();
        narrow.edge = [[0.5, 0.0, -0.3], [0.5, 0.0, 0.3]];
        narrow.capacity_m3 = Some(0.6);
        let mound = heap(0.6, Some(&narrow), &shape, Some(SAND)).unwrap();
        assert_eq!(mound.along, [0.0, 1.0]);
        assert_eq!(mound.half, [0.3, 0.5]);
        // The same box scaled: the heap with it.
        let (shape, mut tool) = bucket();
        tool.capacity_m3 = Some(0.6);
        let scaled = Mound::of(
            &SoilLoad::new(0.6, "sand", None),
            Some(&tool),
            &shape,
            Scale::per_axis(2.0, 1.0, 1.0),
            Some(SAND),
        )
        .unwrap();
        assert_eq!(scaled.half, [0.5, 1.0]);
    }

    #[test]
    fn the_crown_folds_into_the_sides_moved_in() {
        let square = [
            [1.0, 1.0],
            [1.0, -1.0],
            [-1.0, -1.0],
            [-1.0, 1.0],
            [1.0, 1.0],
            [1.0, -1.0],
            [-1.0, -1.0],
            [-1.0, 1.0],
        ];
        for m in inset(&square, 0.25) {
            assert!(
                m[0].abs() <= 0.75 + 1e-9 && m[1].abs() <= 0.75 + 1e-9,
                "{m:?}"
            );
        }
        // Too far to fit: every point is the polygon's middle, never the other side.
        for m in inset(&square, 5.0) {
            assert_eq!(m, [0.0, 0.0]);
        }
        // Exactly the inradius: the sides meet in the middle.
        for m in inset(&square, 1.0) {
            assert!(m[0].abs() <= 1e-9 && m[1].abs() <= 1e-9, "{m:?}");
        }
        // A mound's crown, whatever the load, lies within its plan and on the lines of its
        // sides moved in by its own distance.
        let (shape, tool) = bed();
        for volume in [0.001, 0.3, 1.2, 3.999, 4.0] {
            let mound = heap(volume, Some(&tool), &shape, Some(SAND)).unwrap();
            let [a, b] = mound.half;
            let cut = CORNER_CUT * a.min(b);
            let plan = [
                [a, b - cut],
                [a, -b + cut],
                [a - cut, -b],
                [-a + cut, -b],
                [-a, -b + cut],
                [-a, b - cut],
                [-a + cut, b],
                [a - cut, b],
            ];
            let distance = mound.height / mound.slope;
            for m in inset(&plan, distance) {
                assert!(m[0].abs() <= a - distance + 1e-9, "{m:?} of {plan:?}");
                assert!(m[1].abs() <= b - distance + 1e-9, "{m:?} of {plan:?}");
            }
        }
    }
}
