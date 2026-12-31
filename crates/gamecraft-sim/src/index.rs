//! A spatial index: a uniform grid over the ground plane of what a ray or a character can
//! meet, so that neither walks every entity of a large world.
//!
//! Every entity with a shape, a model's collider boxes, a road or a plant (of a species the
//! index was given, [`SpatialIndex::build_with_plants`]) is a member, entered in each cell of
//! the grid its footprint touches. A plant's footprint is the ground under the whole plant: a
//! ray that hits plants ([`crate::ray::PlantCylinder`]) meets its trunk or the cylinder around
//! it, both inside, and so lies the crown a line of sight crosses for its visibility
//! ([`crate::vegetation`]) inside it; a ray that meets nothing of a plant skips it at once. An
//! index built without the plants ([`SpatialIndex::build`], the simulation's own until the
//! engine hands them over) holds no plant. A ray visits the cells its ground projection
//! crosses and tests only their members; a character takes the members of the cells around it.
//! A road is entered in the cells its own segments touch ([`Entity::road`],
//! `Road::segment_boxes`), so a road that crosses a whole town is looked at only where it
//! runs. An entity whose shape or collider touches more cells than [`MAX_CELLS`], or whose
//! road more than [`MAX_ROAD_CELLS`], is tested always, as is a character (it moves every
//! tick): all three are few.
//!
//! The index changes nothing in what is found: the candidates are a superset of what a walk
//! over every entity would hit, the test of each is the same code, and ties are settled by
//! the lowest id as the walk in id order settled them. It is built once from a world and
//! updated for the entities a change touched ([`SpatialIndex::update`]), from the world's own
//! list of changed entities. Deterministic: a `BTreeMap` of cells, candidates sorted by id
//! where order matters, no hash map in anything that reaches a result.
//!
//! What is found everywhere is kept apart (`everywhere`): every lookup ends with those, and
//! they are few, so a lookup never looks at every member of the index
//! ([`SpatialIndex::near_counted`] says how many it looked at).

use gamecraft_math::{Portable, deg_to_rad};
use gamecraft_world::{Entity, EntityId, Measure, ModelPart, World};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::vegetation::PlantSpecies;

/// The side of a cell, metres. Small enough that a kilometre of ray and a character's
/// surroundings look at a few hundred entities in a district, large enough that a 8 km world
/// is a few ten thousand cells.
pub const CELL_M: f64 = 32.0;
/// Most cells the box around an entity's shape and model collider may touch before the entity
/// is tested always.
pub const MAX_CELLS: usize = 256;
/// Most cells a road is entered in (those its segments' boxes touch, each once) before it is
/// tested always: a road of the longest line the file allows (4096 points), run so that it
/// turns back through more cells than any road of a place. Length alone does not reach it: a
/// straight road of ten kilometres is some three hundred cells.
pub const MAX_ROAD_CELLS: usize = 16_384;

/// The smallest box around what an entity's shape, model collider or road occupies on the
/// ground plane: `(min [x, z], max [x, z])`, or `None` for an entity nothing can meet (no
/// shape, no model with bounds, no road with points), or with a number that is not finite.
/// Conservative: what the simulation collides with and the renderer draws lies inside. A road
/// counts by the box around its whole line here; the index enters it by segment
/// ([`MAX_ROAD_CELLS`]). Without the plants, as an index built by [`SpatialIndex::build`].
pub fn footprint(world: &World, e: &Entity) -> Option<([f64; 2], [f64; 2])> {
    let parts = parts_box(&BTreeMap::new(), world, e);
    let road = e.road().and_then(|road| road.bounds(e));
    let box_ = match (parts, road) {
        (None, None) => return None,
        (Some(b), None) | (None, Some(b)) => b,
        (Some((plo, phi)), Some((rlo, rhi))) => (
            [plo[0].min(rlo[0]), plo[1].min(rlo[1])],
            [phi[0].max(rhi[0]), phi[1].max(rhi[1])],
        ),
    };
    let (lo, hi) = box_;
    (lo.iter().chain(&hi).all(|v| v.is_finite()) && lo[0] <= hi[0] && lo[1] <= hi[1])
        .then_some(box_)
}

/// The smallest box around an entity's shape, model collider and plant (of a species
/// `plants` knows) on the ground plane: `(min [x, z], max [x, z])`, or `None` when it has
/// none.
fn parts_box(
    plants: &BTreeMap<String, PlantSpecies>,
    world: &World,
    e: &Entity,
) -> Option<([f64; 2], [f64; 2])> {
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    let mut grow = |x0: f64, z0: f64, x1: f64, z1: f64| {
        lo[0] = lo[0].min(x0);
        lo[1] = lo[1].min(z0);
        hi[0] = hi[0].max(x1);
        hi[1] = hi[1].max(z1);
    };
    // A box of half extents (hx, hz) turned by `yaw` about (cx, cz).
    let turned = |cx: f64, cz: f64, hx: f64, hz: f64, yaw: f64| {
        let (s, c) = deg_to_rad(yaw).psin_cos();
        let (ex, ez) = (hx * c.abs() + hz * s.abs(), hx * s.abs() + hz * c.abs());
        (cx - ex, cz - ez, cx + ex, cz + ez)
    };
    // A box tipped by a pitch or a roll: the smallest box around its corners on the ground.
    let tipped = |center: [f64; 3], half: [f64; 3], orientation: gamecraft_math::Orientation| {
        let (mut x0, mut z0, mut x1, mut z1) = (
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        );
        for i in 0..8usize {
            let sign = |bit: usize| if i & bit == 0 { -1.0 } else { 1.0 };
            let c = orientation.turn([sign(1) * half[0], sign(2) * half[1], sign(4) * half[2]]);
            x0 = x0.min(center[0] + c[0]);
            z0 = z0.min(center[2] + c[2]);
            x1 = x1.max(center[0] + c[0]);
            z1 = z1.max(center[2] + c[2]);
        }
        (x0, z0, x1, z1)
    };
    let [px, py, pz] = e.position;
    let orientation = e.orientation();
    if let Some(shape) = e.shape() {
        let (half, round) = (e.scale.times(shape.size), e.scale.middle() * shape.size[0]);
        let (x0, z0, x1, z1) = if !orientation.is_upright() {
            // The middle of the shape, turned with it, is where it is centred.
            let [mx, my, mz] = orientation.turn([0.0, half[1] / 2.0, 0.0]);
            let middle = [px + mx, py + my, pz + mz];
            match shape.kind {
                gamecraft_world::ShapeKind::Sphere => (
                    middle[0] - round / 2.0,
                    middle[2] - round / 2.0,
                    middle[0] + round / 2.0,
                    middle[2] + round / 2.0,
                ),
                // A cylinder is as wide along z as along x.
                gamecraft_world::ShapeKind::Cylinder => tipped(
                    middle,
                    [round / 2.0, half[1] / 2.0, round / 2.0],
                    orientation,
                ),
                gamecraft_world::ShapeKind::Box => tipped(
                    middle,
                    [half[0] / 2.0, half[1] / 2.0, half[2] / 2.0],
                    orientation,
                ),
                // A rigid prism that tumbles: the box around its corners, turned as it is.
                gamecraft_world::ShapeKind::Prism => prism_box(e, shape),
            }
        } else {
            match shape.kind {
                gamecraft_world::ShapeKind::Box => {
                    turned(px, pz, half[0] / 2.0, half[2] / 2.0, e.rotation_y_deg)
                }
                gamecraft_world::ShapeKind::Cylinder | gamecraft_world::ShapeKind::Sphere => (
                    px - round / 2.0,
                    pz - round / 2.0,
                    px + round / 2.0,
                    pz + round / 2.0,
                ),
                gamecraft_world::ShapeKind::Prism => prism_box(e, shape),
            }
        };
        grow(x0, z0, x1, z1);
        // A door's panel swings about one of its edges: the box that holds the panel wherever
        // the swing has it, a panel's width and a half around where it stands, so the index
        // needs no update while it moves.
        if let (Some(_), Some(panel)) = (e.door(), gamecraft_world::Door::panel(e)) {
            let reach = panel.width_m * 1.5 + 0.5;
            grow(px - reach, pz - reach, px + reach, pz + reach);
        }
    }
    // The model's collider: its bounding box, each part of its own geometry, or the ground
    // under the corners of each hull of a `convex` collider, of each part of a `decomposed`
    // collider, and each corner of a mesh of a `trimesh` collider.
    world.model_parts_placed(e, &mut |part, _| match part {
        ModelPart::Box(b) => {
            let [cx, _, cz] = b.center;
            let orientation = b.orientation();
            let (x0, z0, x1, z1) = if orientation.is_upright() {
                turned(cx, cz, b.half[0], b.half[2], b.yaw_deg)
            } else {
                tipped(b.center, b.half, orientation)
            };
            grow(x0, z0, x1, z1);
        }
        ModelPart::Hull(hull) => {
            for corner in hull.points() {
                grow(corner[0], corner[2], corner[0], corner[2]);
            }
        }
        ModelPart::Mesh(mesh) => {
            for corner in &mesh.positions {
                grow(corner[0], corner[2], corner[0], corner[2]);
            }
        }
    });
    // Include the rigid collider even when a model uses mesh parts or disables
    // its ordinary model collider. The rigid shape's offset is authoritative. A rigid
    // prism's corners are above, both caps of them: its hull would build for nothing.
    if e.body().is_some()
        && e.shape()
            .is_none_or(|shape| shape.kind != gamecraft_world::ShapeKind::Prism)
        && let Ok(spec) = crate::colliders::dynamic(world, e)
    {
        use crate::physics::Shape;

        let [mx, my, mz] = orientation.turn(spec.at);
        let [cx, cy, cz] = [px + mx, py + my, pz + mz];
        let (x0, z0, x1, z1) = match spec.shape {
            Shape::Cuboid { half } => tipped([cx, cy, cz], half, orientation),
            Shape::Cylinder {
                radius,
                half_height,
            } if !orientation.is_upright() => {
                tipped([cx, cy, cz], [radius, half_height, radius], orientation)
            }
            Shape::Cylinder { radius, .. } | Shape::Ball { radius } => {
                (cx - radius, cz - radius, cx + radius, cz + radius)
            }
            Shape::Convex { hull } => {
                let mut x0 = f64::INFINITY;
                let mut z0 = f64::INFINITY;
                let mut x1 = f64::NEG_INFINITY;
                let mut z1 = f64::NEG_INFINITY;
                for point in hull.points() {
                    let [tx, _, tz] = orientation.turn(*point);
                    let x = cx + tx;
                    let z = cz + tz;
                    x0 = x0.min(x);
                    z0 = z0.min(z);
                    x1 = x1.max(x);
                    z1 = z1.max(z);
                }
                (x0, z0, x1, z1)
            }
            // A body of a decomposed model: the ground under the corner of every part.
            Shape::Decomposed { hulls } => {
                let mut x0 = f64::INFINITY;
                let mut z0 = f64::INFINITY;
                let mut x1 = f64::NEG_INFINITY;
                let mut z1 = f64::NEG_INFINITY;
                for hull in hulls.iter() {
                    for point in hull.points() {
                        let [tx, _, tz] = orientation.turn(*point);
                        let x = cx + tx;
                        let z = cz + tz;
                        x0 = x0.min(x);
                        z0 = z0.min(z);
                        x1 = x1.max(x);
                        z1 = z1.max(z);
                    }
                }
                (x0, z0, x1, z1)
            }
        };
        grow(x0, z0, x1, z1);
    }
    // A plant: the ground under the whole plant, as wide as its mature width, sized by its
    // growth and the entity's scale as the renderer sizes it. A ray that hits plants meets
    // its trunk or the cylinder around it, both inside.
    if let Some(plant) = e.plant()
        && let Some([width_m, _]) = plants.get(&plant.species).map(|s| s.size_m)
    {
        let half = width_m / 2.0 * plant.growth * e.scale.middle();
        if half.is_finite() && half > 0.0 {
            grow(px - half, pz - half, px + half, pz + half);
        }
    }
    let finite = lo.iter().chain(&hi).all(|v| v.is_finite()) && lo[0] <= hi[0] && lo[1] <= hi[1];
    finite.then_some((lo, hi))
}

/// The smallest box around a prism on the ground: every corner of its rings at its base and
/// at its roof, turned as its entity is (a rigid prism tumbles) and placed at its position.
/// An upright one is the box around its outline, as it always was.
fn prism_box(e: &Entity, shape: &gamecraft_world::Shape) -> (f64, f64, f64, f64) {
    let (mut x0, mut z0, mut x1, mut z1) = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    let orientation = e.orientation();
    let roof = shape.height_m.unwrap_or(0.0) * e.scale.y;
    for point in shape.prism_rings(e.scale).iter().flatten() {
        for y in [0.0, roof] {
            let c = orientation.turn([point[0], y, point[1]]);
            x0 = x0.min(e.position[0] + c[0]);
            z0 = z0.min(e.position[2] + c[2]);
            x1 = x1.max(e.position[0] + c[0]);
            z1 = z1.max(e.position[2] + c[2]);
        }
    }
    (x0, z0, x1, z1)
}

/// The cells a footprint touches: `(cx, cz)` from, inclusive, and to, inclusive.
fn cells_of((lo, hi): ([f64; 2], [f64; 2])) -> Option<([i64; 2], [i64; 2])> {
    let at = |v: [f64; 2]| [(v[0] / CELL_M).floor(), (v[1] / CELL_M).floor()];
    let a = at(lo);
    let b = at(hi);
    let (a0, a1) = (
        i64::try_from(a[0] as i128).ok()?,
        i64::try_from(a[1] as i128).ok()?,
    );
    let (b0, b1) = (
        i64::try_from(b[0] as i128).ok()?,
        i64::try_from(b[1] as i128).ok()?,
    );
    Some(([a0, a1], [b0, b1]))
}

/// How many cells a cell range counts (saturating).
fn cell_count(from: [i64; 2], to: [i64; 2]) -> usize {
    let w = (to[0] as i128 - from[0] as i128 + 1).max(0) as u128;
    let h = (to[1] as i128 - from[1] as i128 + 1).max(0) as u128;
    usize::try_from(w.saturating_mul(h)).unwrap_or(usize::MAX)
}

/// Every cell of the range `from` to `to`, inclusive, in `cells`.
fn push_cells(cells: &mut Vec<[i64; 2]>, from: [i64; 2], to: [i64; 2]) {
    for cx in from[0]..=to[0] {
        for cz in from[1]..=to[1] {
            cells.push([cx, cz]);
        }
    }
}

/// Where an entity goes into the index.
enum Placed {
    /// Nothing a ray or a character can meet: not a member.
    Nothing,
    /// A candidate for every query.
    Everywhere,
    /// In these cells, sorted, each once.
    Cells(Vec<[i64; 2]>),
}

/// Where the index finds an entity ([`SpatialIndex::holds`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// In the cells its footprint touches, sorted, each once.
    Cells(Vec<[i64; 2]>),
    /// A candidate for every query.
    Everywhere,
}

/// Where a member is found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// In the cells its footprint touches.
    Cells,
    /// Its footprint touches too many cells (a shape's or collider's more than [`MAX_CELLS`],
    /// a road's more than [`MAX_ROAD_CELLS`]), or it is a character (which moves every tick):
    /// a candidate for every query.
    Everywhere,
}

/// The box a ray must pass through to meet a member.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Reach {
    /// This box, from the lowest corner to the highest, [`BOX_MARGIN_M`] wider than the
    /// member on every side.
    Within([f64; 3], [f64; 3]),
    /// Not known, or not kept: any ray through its cells may meet it.
    Anywhere,
    /// A plant of a hedge kind and nothing else: leaves, which no line of sight stops at, read
    /// with those of its neighbours in the hedge, from each plant half way to the next
    /// ([`crate::vegetation`]). Any ray through its cells may pass that slab, so it is looked
    /// at wherever its cells are crossed.
    Leaves,
    /// A plant that stands on its own, in this box from the ground it stands on to the top of
    /// its crown: looked at for its leaves and its trunk by a ray that passes through the box,
    /// and no line of sight stops at it.
    Plant([f64; 3], [f64; 3]),
}

/// How much wider than the member its box is, metres: far more than the rounding of a hit.
const BOX_MARGIN_M: f64 = 0.01;

impl Reach {
    /// The box of `e`. Kept only for what the index is told of whenever it moves: a door
    /// swings, an item is picked up and laid down and a character walks without it, so any ray
    /// may meet those; so it may a rigid body, which a query of what moves meets by the
    /// collider of the physics, and a road, whose ground the terrain says. A plant of a
    /// hedge kind is [`Reach::Leaves`]: its leaves are read with those of its neighbours. A
    /// plant that stands on its own gets the box of [`Reach::plant`] where it is put in
    /// ([`SpatialIndex::insert`]), which says no line of sight stops at it.
    fn of(world: &World, e: &Entity, footprint: Option<([f64; 2], [f64; 2])>) -> Reach {
        if e.plant().is_some() && e.shape().is_none() && e.model().is_none() && e.road().is_none() {
            return Reach::Leaves;
        }
        let kept = e.character().is_none()
            && e.item().is_none()
            && e.door().is_none()
            && e.body().is_none()
            && e.road().is_none()
            && e.plant().is_none();
        if kept {
            Reach::around(world, e, footprint)
        } else {
            Reach::Anywhere
        }
    }

    /// The box around `e` as it stands now, over `footprint`.
    fn around(world: &World, e: &Entity, footprint: Option<([f64; 2], [f64; 2])>) -> Reach {
        let (Some((lo, hi)), Some((bottom, top))) = (footprint, height_span(world, e)) else {
            return Reach::Anywhere;
        };
        let m = BOX_MARGIN_M;
        let (lo, hi) = (
            [lo[0] - m, bottom - m, lo[1] - m],
            [hi[0] + m, top + m, hi[1] + m],
        );
        if lo.iter().chain(&hi).all(|v| v.is_finite()) {
            Reach::Within(lo, hi)
        } else {
            Reach::Anywhere
        }
    }

    /// The box a ray must pass through to meet the plant `e`, of the species `species`, where
    /// it stands: its `footprint` on the ground, from the ground it stands on to the top of
    /// its crown ([`crate::vegetation::crown`]) or of its trunk
    /// ([`crate::felling::trunk_of`]), the plant's growth and the entity's scale applied.
    /// Everything a ray reads of the plant lies in it: its crown, its trunk, the cylinder a
    /// query hits a whole plant as. `Anywhere` where that is not so: a trunk wider than the
    /// footprint, or a number that is not one.
    fn plant(e: &Entity, species: &PlantSpecies, footprint: Option<([f64; 2], [f64; 2])>) -> Reach {
        let (Some(plant), Some((lo, hi))) = (e.plant(), footprint) else {
            return Reach::Anywhere;
        };
        let [x, y, z] = e.position;
        let size = plant.growth * e.scale.middle();
        let reach = |of: f64| of * size;
        let [width, height] = species.size_m;
        // The trunk of a species that has one; the footprint is the crown's width.
        let trunk = reach(species.trunk_radius_m.unwrap_or(0.0));
        let top = reach(height).max(reach(species.crown_base_m));
        // The trunk stands within the footprint, on both axes.
        let holds = |from: f64, at: f64, to: f64| at - from >= trunk && to - at >= trunk;
        let m = BOX_MARGIN_M;
        let inside = y.is_finite()
            && top.is_finite()
            && top >= 0.0
            && trunk.is_finite()
            && trunk >= 0.0
            && reach(width).is_finite()
            && holds(lo[0], x, hi[0])
            && holds(lo[1], z, hi[1]);
        if !inside {
            return Reach::Anywhere;
        }
        Reach::Plant(
            [lo[0] - m, y - m, lo[1] - m],
            [hi[0] + m, y + top + m, hi[1] + m],
        )
    }

    /// Whether a line of sight may stop at it: every member but a plant, whose leaves no line
    /// stops at ([`Reach::Leaves`], [`Reach::Plant`]).
    fn stops_a_line(&self) -> bool {
        !matches!(self, Reach::Leaves | Reach::Plant(..))
    }

    /// Whether the upright box from the corner `lo` to the corner `hi` may meet it.
    fn meets(&self, lo: [f64; 3], hi: [f64; 3]) -> bool {
        let (low, high) = match self {
            Reach::Within(low, high) | Reach::Plant(low, high) => (low, high),
            _ => return true,
        };
        // Apart on one axis; a corner that is no number is apart from nothing.
        !(lo.iter().zip(high).any(|(lo, high)| lo > high)
            || hi.iter().zip(low).any(|(hi, low)| hi < low))
    }

    /// Whether the segment from `origin` along `dir` up to `max_m` may meet it, with a
    /// division on each axis: what [`Reach::met_along`] answers is held against in the tests.
    #[cfg(test)]
    pub(crate) fn met_by(&self, origin: [f64; 3], dir: [f64; 3], max_m: f64) -> bool {
        self.met_along(&Line::new(origin, dir, max_m))
    }

    /// Whether the line `line` may meet it: where it enters the box and where it leaves, on
    /// each axis, with the line's own numbers worked out once ([`Line`]). The same boxes
    /// [`Reach::met_by`] names, but for a line that passes within a rounding of a box's edge;
    /// every box keeps a centimetre ([`BOX_MARGIN_M`]) around anything a ray can hit, so what
    /// is hit is the same.
    pub(crate) fn met_along(&self, line: &Line) -> bool {
        let (lo, hi) = match self {
            Reach::Within(lo, hi) | Reach::Plant(lo, hi) => (*lo, *hi),
            _ => return true,
        };
        // Axis by axis, with no iterator between them: a line through a district asks
        // hundreds of boxes, and the walk of a chain of zips cost more than the arithmetic.
        let [ox, oy, oz] = line.origin;
        let [dx, dy, dz] = line.dir;
        let [ix, iy, iz] = line.inv;
        let [lx, ly, lz] = lo;
        let [hx, hy, hz] = hi;
        let (mut from, mut to) = (0.0f64, line.max_m);
        slab(ox, dx, ix, lx, hx, &mut from, &mut to)
            && slab(oy, dy, iy, ly, hy, &mut from, &mut to)
            && slab(oz, dz, iz, lz, hz, &mut from, &mut to)
            && from <= to
    }
}

/// A line through the index as its boxes are asked ([`Reach::met_along`]): where it starts,
/// its unit direction, how far it is asked, and on each axis the reciprocal of its direction
/// (0 where the direction is), worked out once for the many boxes a line asks. A box is asked
/// with two multiplications where it was with two divisions (2026-12-26: a line through a
/// district asked 187 boxes and spent two thirds of its time on them).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Line {
    /// Where the line starts.
    pub origin: [f64; 3],
    /// Its unit direction.
    pub dir: [f64; 3],
    /// How far it is asked, metres.
    pub max_m: f64,
    /// `1 / dir` on each axis, 0 where the direction is.
    inv: [f64; 3],
}

impl Line {
    /// The line from `origin` along the unit `dir`, asked up to `max_m`.
    pub(crate) fn new(origin: [f64; 3], dir: [f64; 3], max_m: f64) -> Line {
        let inv = dir.map(|d| if d == 0.0 { 0.0 } else { 1.0 / d });
        Line {
            origin,
            dir,
            max_m,
            inv,
        }
    }
}

/// One axis of the slab test ([`Reach::met_along`]): the line is at `o` on the axis, goes
/// `d` along it (`inv` its reciprocal, 0 where `d` is), and the box spans `lo` to `hi`. The
/// stretch of the line that may lie in the box narrows from `from` to `to` (in metres along
/// the line); `false` where the line is beside the box on this axis.
#[inline]
#[allow(clippy::too_many_arguments)]
fn slab(o: f64, d: f64, inv: f64, lo: f64, hi: f64, from: &mut f64, to: &mut f64) -> bool {
    if d == 0.0 {
        return o >= lo && o <= hi;
    }
    let (a, b) = ((lo - o) * inv, (hi - o) * inv);
    *from = from.max(a.min(b));
    *to = to.min(a.max(b));
    true
}

/// How high what a ray meets of `e` reaches, from its lowest point to its highest: its shape
/// and its model's collider. `None` where it is not said here: a prism, whose walls go down to
/// the ground under them, and a shape that is tipped.
fn height_span(world: &World, e: &Entity) -> Option<(f64, f64)> {
    let (mut bottom, mut top) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut grow = |lo: f64, hi: f64| {
        bottom = bottom.min(lo);
        top = top.max(hi);
    };
    if let Some(shape) = e.shape() {
        if shape.kind == gamecraft_world::ShapeKind::Prism || !e.orientation().is_upright() {
            return None;
        }
        let tall = e.scale.times(shape.size)[1];
        // A ball stands on its height's half and is as tall as it is wide.
        let round = e.scale.middle() * shape.size[0];
        let half = match shape.kind {
            gamecraft_world::ShapeKind::Sphere => tall.max(round) / 2.0,
            _ => tall / 2.0,
        };
        let middle = e.position[1] + tall / 2.0;
        grow(middle - half, middle + half);
    }
    world.model_parts_placed(e, &mut |part, _| match part {
        ModelPart::Box(b) => {
            // However it is turned, no corner is farther from its middle than this.
            let [x, y, z] = b.half;
            let half = if b.orientation().is_upright() {
                y.abs()
            } else {
                (x * x + y * y + z * z).sqrt()
            };
            grow(b.center[1] - half, b.center[1] + half);
        }
        ModelPart::Hull(hull) => {
            for corner in hull.points() {
                grow(corner[1], corner[1]);
            }
        }
        ModelPart::Mesh(mesh) => {
            for corner in &mesh.positions {
                grow(corner[1], corner[1]);
            }
        }
    });
    (bottom <= top).then_some((bottom, top))
}

/// The index as it is asked in one moment, in which nothing moves: with the boxes of what it
/// finds everywhere ([`SpatialIndex::standing_everywhere`]), so that a ray does not look at
/// every character.
#[derive(Clone, Copy)]
pub(crate) struct Standing<'a> {
    pub(crate) index: &'a SpatialIndex,
    pub(crate) everywhere: &'a [(EntityId, Reach)],
}

/// One indexed entity.
#[derive(Clone, Debug)]
struct Member {
    id: EntityId,
    /// The box a ray must pass through to meet it.
    reach: Reach,
    /// The cells it is in (`Place::Cells`).
    cells: Vec<[i64; 2]>,
}

/// A uniform grid over the ground plane of what a ray or a character can meet.
#[derive(Clone, Debug, Default)]
pub struct SpatialIndex {
    cells: BTreeMap<[i64; 2], Vec<u32>>,
    members: Vec<Option<Member>>,
    /// The entity of each member, to find it again when it changes.
    by_entity: BTreeMap<EntityId, u32>,
    /// Slots of members that left, taken first by the next one.
    free: Vec<u32>,
    /// The members found everywhere (`Place::Everywhere`), kept so that a query adds them
    /// without visiting every member.
    everywhere: BTreeSet<EntityId>,
    /// The plant species the index was given ([`PlantSpecies`], their mature sizes among
    /// them), by id: a plant of a species in it is a member. Empty for the simulation's own
    /// index until the engine hands them over.
    plants: Arc<BTreeMap<String, PlantSpecies>>,
}

impl SpatialIndex {
    /// An empty index.
    pub fn new() -> SpatialIndex {
        SpatialIndex::default()
    }

    /// The index of every entity of `world` that a ray or a character can meet, without the
    /// plants: what the simulation builds, whose rays never hit them.
    pub fn build(world: &World) -> SpatialIndex {
        SpatialIndex::build_with_plants(world, Arc::default())
    }

    /// [`SpatialIndex::build`] with the plants too: a plant of a species `plants` lists is a
    /// member over the ground under the whole plant, as wide as its mature width. What a
    /// session builds for its queries, which can hit plants (`plants: true`), and what a
    /// simulation builds once the engine hands its species over
    /// ([`crate::Sim::set_plant_species`]): the crowns then hide.
    pub fn build_with_plants(
        world: &World,
        plants: Arc<BTreeMap<String, PlantSpecies>>,
    ) -> SpatialIndex {
        let mut index = SpatialIndex {
            plants,
            ..SpatialIndex::default()
        };
        for e in world.entities() {
            index.insert(world, e);
        }
        index
    }

    /// Brings the index from `before` (the world it was built or last updated for) to `world`:
    /// the entities the change touched or drove out ([`World::changes_since`]) are taken out
    /// and, those still there, put back. When the two cannot be compared entity by entity
    /// (the prefabs changed, an entity got another parent), or the bounds or the parts of the
    /// assets changed (they are in every model's footprint), it is built again.
    pub fn update(&mut self, before: &World, world: &World) {
        // Built again with the plants it was given: they stay members whatever changed.
        let plants = Arc::clone(&self.plants);
        // Asked of the pieces the worlds hold them in: two worlds that share a piece are
        // told the same there without a look at a triangle (`gamecraft_world::Measured`).
        let footprints = [
            Measure::Bounds,
            Measure::Parts,
            Measure::Hulls,
            Measure::Meshes,
            Measure::Defaults,
        ];
        if !footprints
            .iter()
            .all(|what| world.measured().same(*what, before.measured()))
        {
            *self = SpatialIndex::build_with_plants(world, plants);
            return;
        }
        match world.changes_since(before) {
            Some(changes) => {
                for id in changes.touched() {
                    self.remove(id);
                    if let Some(e) = world.entity(id) {
                        self.insert(world, e);
                    }
                }
            }
            None => *self = SpatialIndex::build_with_plants(world, plants),
        }
    }

    /// What the index holds, entity by entity: each entity and where it is found, in id
    /// order. The same however the index was made or brought up to date, so two of them are
    /// compared on it.
    pub fn holds(&self) -> Vec<(EntityId, Found)> {
        let mut out: Vec<(EntityId, Found)> = self
            .members
            .iter()
            .flatten()
            .map(|m| {
                let found = if self.everywhere.contains(&m.id) {
                    Found::Everywhere
                } else {
                    Found::Cells(m.cells.clone())
                };
                (m.id, found)
            })
            .collect();
        out.sort_by_key(|(id, _)| *id);
        out
    }

    /// How many entities the index holds.
    pub fn len(&self) -> usize {
        self.by_entity.len()
    }

    /// Whether the index holds nothing.
    pub fn is_empty(&self) -> bool {
        self.by_entity.is_empty()
    }

    /// How many cells hold something.
    pub fn cells(&self) -> usize {
        self.cells.len()
    }

    /// How many members are found everywhere: the characters, and what is too large for the
    /// grid. A large world should have few: every ray and every step looks at each of them.
    pub fn found_everywhere(&self) -> usize {
        self.everywhere.len()
    }

    /// Puts `e` in (replacing what it had).
    pub(crate) fn insert(&mut self, world: &World, e: &Entity) {
        self.remove(e.id);
        // An item in a slot has no place in the world: nothing meets it.
        if world.is_stowed(e.id) {
            return;
        }
        let footprint = parts_box(&self.plants, world, e);
        // A character moves every tick, and what has more cells than the grid holds for it
        // has no place: both are found everywhere.
        let (place, cells) = match Self::cells_of_entity(footprint, e) {
            Placed::Nothing => return,
            _ if e.character().is_some() => (Place::Everywhere, Vec::new()),
            Placed::Everywhere => (Place::Everywhere, Vec::new()),
            Placed::Cells(cells) => (Place::Cells, cells),
        };
        // A plant and nothing else: of a hedge kind its leaves are one slab with those of its
        // neighbours, so any ray through its cells may read it; on its own it is met through
        // the box around its crown, as a shape is through its box, so a leaf line looks at
        // the plants whose box it passes only (2026-12-26: before, every plant of every cell
        // it crossed).
        let alone = e
            .plant()
            .filter(|_| e.shape().is_none() && e.model().is_none() && e.road().is_none())
            .and_then(|plant| self.plants.get(&plant.species))
            .filter(|species| !species.hedge);
        let reach = match alone {
            Some(species) => Reach::plant(e, species, footprint),
            None => Reach::of(world, e, footprint),
        };
        // The world holds at most a million entities: a member always fits.
        let Some(slot) = self
            .free
            .pop()
            .or_else(|| u32::try_from(self.members.len()).ok())
        else {
            return;
        };
        if slot as usize == self.members.len() {
            self.members.push(None);
        }
        for &cell in &cells {
            self.cells.entry(cell).or_default().push(slot);
        }
        if let Some(member) = self.members.get_mut(slot as usize) {
            *member = Some(Member {
                id: e.id,
                reach,
                cells,
            });
            self.by_entity.insert(e.id, slot);
            if place == Place::Everywhere {
                self.everywhere.insert(e.id);
            }
        }
    }

    /// Where `e` goes: nothing to meet, everywhere, or in these cells sorted and each once.
    /// The box around its shape, model collider and plant ([`parts_box`]) counts as one
    /// `footprint`, at most [`MAX_CELLS`] cells. A road counts by its segments: the cells each
    /// segment's box ([`gamecraft_world::Road::segment_boxes`]) touches, at most
    /// [`MAX_ROAD_CELLS`] in all.
    fn cells_of_entity(footprint: Option<([f64; 2], [f64; 2])>, e: &Entity) -> Placed {
        let mut cells = Vec::new();
        if let Some((lo, hi)) = footprint {
            let Some((from, to)) = cells_of((lo, hi)) else {
                return Placed::Everywhere;
            };
            if cell_count(from, to) > MAX_CELLS {
                return Placed::Everywhere;
            }
            push_cells(&mut cells, from, to);
        }
        let Some(road) = e.road() else {
            return if cells.is_empty() {
                Placed::Nothing
            } else {
                Placed::Cells(cells)
            };
        };
        // The work is bounded before the cells are counted once: a road of many long segments
        // is found everywhere after a few of them.
        let mut work = 0usize;
        for (lo, hi) in road.segment_boxes(e) {
            let Some((from, to)) = cells_of((lo, hi)) else {
                return Placed::Everywhere;
            };
            work = work.saturating_add(cell_count(from, to));
            if work > MAX_ROAD_CELLS.saturating_mul(4) {
                return Placed::Everywhere;
            }
            push_cells(&mut cells, from, to);
        }
        cells.sort_unstable();
        cells.dedup();
        if cells.len() > MAX_ROAD_CELLS {
            return Placed::Everywhere;
        }
        Placed::Cells(cells)
    }

    /// Takes the entity `id` out.
    fn remove(&mut self, id: EntityId) {
        let Some(slot) = self.by_entity.remove(&id) else {
            return;
        };
        self.everywhere.remove(&id);
        if let Some(member) = self.members.get_mut(slot as usize).and_then(Option::take) {
            for cell in member.cells {
                if let Some(list) = self.cells.get_mut(&cell) {
                    list.retain(|&s| s != slot);
                    if list.is_empty() {
                        self.cells.remove(&cell);
                    }
                }
            }
        }
        self.free.push(slot);
    }

    /// The members in the cells the box `(lo, hi)` touches, as they come (an entity in two
    /// of its cells twice; [`SpatialIndex::near`] sorts and deduplicates), and how many it
    /// looked at to find them. `None` when the box touches more cells than there are
    /// members to look at, four times over.
    fn members_in_box(&self, lo: [f64; 2], hi: [f64; 2]) -> Option<(Vec<EntityId>, usize)> {
        let mut out = Vec::new();
        let mut looked = 0usize;
        self.walk_box(lo, hi, |list| {
            looked = looked.saturating_add(list.len());
            out.extend(list.iter().map(|&s| self.entity_of(s)));
            true
        })?;
        Some((out, looked))
    }

    /// The slots of each cell the box `(lo, hi)` touches, to `visit`, which says whether to go
    /// on. `None` when the box touches more cells than walking them is worth.
    fn walk_box(
        &self,
        lo: [f64; 2],
        hi: [f64; 2],
        mut visit: impl FnMut(&[u32]) -> bool,
    ) -> Option<()> {
        let (from, to) = cells_of((lo, hi))?;
        if cell_count(from, to) > self.len().saturating_mul(4).max(64) {
            return None;
        }
        for cx in from[0]..=to[0] {
            for cz in from[1]..=to[1] {
                if let Some(slots) = self.cells.get(&[cx, cz])
                    && !visit(slots)
                {
                    return Some(());
                }
            }
        }
        Some(())
    }

    /// The entity of a member.
    fn entity_of(&self, slot: u32) -> EntityId {
        self.members
            .get(slot as usize)
            .and_then(Option::as_ref)
            .map_or(EntityId(u64::MAX), |m| m.id)
    }

    /// The candidates for a ray from `origin` along the unit `dir` up to `max_m`: every entity
    /// whose footprint could meet the segment (a superset of what it hits), sorted by id, each
    /// once: those of the cells it crosses whose box it passes through ([`Reach`]). `None` when
    /// walking the cells would be more work than looking at every entity.
    pub fn ray_candidates(
        &self,
        origin: [f64; 3],
        dir: [f64; 3],
        max_m: f64,
    ) -> Option<Vec<EntityId>> {
        self.ray_candidates_counted(origin, dir, max_m).0
    }

    /// [`SpatialIndex::ray_candidates`], and how many boxes the cells it crossed asked
    /// ([`Reach::met_by`]): what a line costs beside the entities it tests. What is found
    /// everywhere is added without a box: the index keeps none for it ([`Standing`] does).
    pub(crate) fn ray_candidates_counted(
        &self,
        origin: [f64; 3],
        dir: [f64; 3],
        max_m: f64,
    ) -> (Option<Vec<EntityId>>, usize) {
        let (found, boxed) = self.candidates_counted(self.everywhere(), origin, dir, max_m);
        (found.map(|(ids, _)| ids), boxed)
    }

    /// [`SpatialIndex::ray_candidates`] with `everywhere` for what is found everywhere, and
    /// how many boxes the cells crossed asked: `None` (and no count) when walking the cells
    /// would be more work than looking at every entity.
    fn candidates_counted(
        &self,
        everywhere: impl Iterator<Item = EntityId>,
        origin: [f64; 3],
        dir: [f64; 3],
        max_m: f64,
    ) -> (Option<(Vec<EntityId>, usize)>, usize) {
        let mut out = Vec::new();
        let mut boxed = 0usize;
        let line = Line::new(origin, dir, max_m);
        let walked = self.walk(origin, dir, max_m, |slots| {
            out.extend(
                self.members_of(slots)
                    .filter(|m| {
                        boxed += 1;
                        m.reach.met_along(&line)
                    })
                    .map(|m| m.id),
            );
            true
        });
        if walked.is_none() {
            return (None, boxed);
        }
        out.extend(everywhere);
        out.sort_unstable();
        out.dedup();
        (Some((out, boxed)), boxed)
    }

    /// The members in the cells a ray from `origin` along the unit `dir` up to `max_m` crosses,
    /// cell by cell from its start, that a line of sight may stop at and whose box it passes
    /// through, to `visit`, which says whether to go on; one in two cells comes twice. Those
    /// found everywhere are not among them ([`SpatialIndex::standing_everywhere`]). `None` when
    /// walking the cells would be more work than looking at every entity: then what it visited
    /// is not all.
    pub(crate) fn along_counted(
        &self,
        origin: [f64; 3],
        dir: [f64; 3],
        max_m: f64,
        mut visit: impl FnMut(EntityId) -> bool,
    ) -> (Option<()>, usize) {
        let mut boxed = 0usize;
        let line = Line::new(origin, dir, max_m);
        let walked = self.walk(origin, dir, max_m, |slots| {
            self.members_of(slots)
                .filter(|m| {
                    m.reach.stops_a_line() && {
                        boxed += 1;
                        m.reach.met_along(&line)
                    }
                })
                .all(|m| visit(m.id))
        });
        (walked, boxed)
    }

    /// The members found everywhere, each with its box: for a character the one around it as it
    /// stands in `world` now, so for the lines of sight of one moment, in which nothing moves.
    pub(crate) fn standing_everywhere(&self, world: &World) -> Vec<(EntityId, Reach)> {
        self.standing_where(world, |_| true)
    }

    /// [`SpatialIndex::standing_everywhere`] for the rounds of one tick, without the
    /// characters no ray of theirs can stop at: one with no shape, no model, no plant and no
    /// road has nothing a cast meets ([`crate::ray::strike_in_solids`]), and its body is found
    /// another way ([`crate::cells`]). Every substep of every round used to look at each of
    /// them. A round changes neither where a character stands nor what it is made of, so the
    /// boxes hold for the whole flight of the tick.
    pub(crate) fn standing_for_rounds(&self, world: &World) -> Vec<(EntityId, Reach)> {
        self.standing_where(world, |e| {
            e.character().is_none()
                || e.shape().is_some()
                || e.model().is_some()
                || e.plant().is_some()
                || e.road().is_some()
        })
    }

    fn standing_where(
        &self,
        world: &World,
        keep: impl Fn(&Entity) -> bool,
    ) -> Vec<(EntityId, Reach)> {
        self.everywhere()
            .filter_map(|id| {
                let slot = *self.by_entity.get(&id)?;
                let kept = self.members.get(slot as usize)?.as_ref()?.reach;
                let e = world.entity(id).filter(|e| keep(e))?;
                let reach = if e.character().is_some() && e.road().is_none() {
                    Reach::around(world, e, parts_box(&self.plants, world, e))
                } else {
                    kept
                };
                Some((id, reach))
            })
            .collect()
    }

    /// The members in the slots `slots`.
    fn members_of<'a>(&'a self, slots: &'a [u32]) -> impl Iterator<Item = &'a Member> {
        slots
            .iter()
            .filter_map(|&s| self.members.get(s as usize)?.as_ref())
    }

    /// The slots of each cell that the ground projection of a ray crosses, cell by cell from
    /// its start, to `visit`, which says whether to go on. `None` when there are more cells
    /// than walking them is worth.
    fn walk(
        &self,
        origin: [f64; 3],
        dir: [f64; 3],
        max_m: f64,
        mut visit: impl FnMut(&[u32]) -> bool,
    ) -> Option<()> {
        // The ground projection of the segment.
        let (ox, oz) = (origin[0], origin[2]);
        let (dx, dz) = (dir[0], dir[2]);
        let end = [ox + dx * max_m, oz + dz * max_m];
        if ![ox, oz, end[0], end[1]].iter().all(|v| v.is_finite()) {
            return None;
        }
        // Fewer cells along the ray than a share of the members per cell it crosses: worth it.
        let span = (((end[0] - ox) / CELL_M).abs() + ((end[1] - oz) / CELL_M).abs()).ceil();
        let cells_along = (span as usize).saturating_add(2);
        if cells_along > self.len().saturating_mul(4).max(64) {
            return None;
        }
        let at = |x: f64, z: f64| [(x / CELL_M).floor() as i128, (z / CELL_M).floor() as i128];
        let cell = |c: [i128; 2]| -> Option<[i64; 2]> {
            Some([i64::try_from(c[0]).ok()?, i64::try_from(c[1]).ok()?])
        };
        // Whether to go on after the members of the cell `c`.
        let mut enter = |c: [i128; 2]| match cell(c).and_then(|key| self.cells.get(&key)) {
            Some(slots) => visit(slots),
            None => true,
        };
        // Amanatides and Woo's walk: the parameter of the next crossing of each grid line.
        let (mut t_max_x, mut t_max_z, mut t_delta_x, mut t_delta_z, mut step_x, mut step_z) = (
            f64::INFINITY,
            f64::INFINITY,
            f64::INFINITY,
            f64::INFINITY,
            0i128,
            0i128,
        );
        let mut c = at(ox, oz);
        if dx != 0.0 {
            step_x = if dx > 0.0 { 1 } else { -1 };
            let next = if dx > 0.0 {
                c[0].saturating_add(1) as f64 * CELL_M
            } else {
                c[0] as f64 * CELL_M
            };
            t_max_x = ((next - ox) / dx / max_m).clamp(0.0, 1.0);
            t_delta_x = (CELL_M / dx.abs() / max_m).abs();
        }
        if dz != 0.0 {
            step_z = if dz > 0.0 { 1 } else { -1 };
            let next = if dz > 0.0 {
                c[1].saturating_add(1) as f64 * CELL_M
            } else {
                c[1] as f64 * CELL_M
            };
            t_max_z = ((next - oz) / dz / max_m).clamp(0.0, 1.0);
            t_delta_z = (CELL_M / dz.abs() / max_m).abs();
        }
        // A vertical ray stays in one cell; a finite one stops at `max_m`.
        let mut guard = 0usize;
        if !enter(c) {
            return Some(());
        }
        // A ray that keeps to one grid row (or column) never crosses the other's lines: its
        // parameter stays infinite, and the first of the two decides.
        while t_max_x.min(t_max_z) <= 1.0 {
            if t_max_x < t_max_z {
                c[0] = c[0].saturating_add(step_x);
                t_max_x += t_delta_x;
            } else {
                c[1] = c[1].saturating_add(step_z);
                t_max_z += t_delta_z;
            }
            if !enter(c) {
                return Some(());
            }
            guard += 1;
            if guard > cells_along.saturating_mul(2).max(64) {
                // More cells than the span promised (a diagonal of rounding): every member.
                return None;
            }
        }
        Some(())
    }

    /// The members found everywhere (too large for the grid, or characters).
    fn everywhere(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.everywhere.iter().copied()
    }

    /// The entities a character at `p` (x, z) with `reach` metres around it could meet in a
    /// tick: the members of the cells the square touches, and those found everywhere. Sorted
    /// by id, each once (the order in which solids are applied changes a push).
    pub fn near(&self, p: [f64; 2], reach: f64) -> Vec<EntityId> {
        self.near_counted(p, reach).0
    }

    /// [`SpatialIndex::near`] and how many members it looked at: the work, counted (AGENTS.md
    /// rule 18). The members of the cells the square touches, each once for each cell, and
    /// those found everywhere: never every member of a large index, whatever the place.
    pub fn near_counted(&self, p: [f64; 2], reach: f64) -> (Vec<EntityId>, usize) {
        let (mut out, looked) =
            match self.members_in_box([p[0] - reach, p[1] - reach], [p[0] + reach, p[1] + reach]) {
                Some(found) => found,
                None => {
                    // More cells than members: every member, looked at once each.
                    let all: Vec<EntityId> = self.members.iter().flatten().map(|m| m.id).collect();
                    let looked = all.len();
                    (all, looked)
                }
            };
        out.extend(self.everywhere());
        out.sort_unstable();
        out.dedup();
        (out, looked.saturating_add(self.everywhere.len()))
    }

    /// The entities that may meet the upright box from the corner `lo` to the corner `hi`, in
    /// id order, each once, and how many entries were looked at: those of the cells it lies over
    /// whose own box it meets ([`Reach`]), its height counted, and those found everywhere.
    pub(crate) fn within(&self, lo: [f64; 3], hi: [f64; 3]) -> (Vec<EntityId>, usize) {
        let mut out = Vec::new();
        let mut looked = 0usize;
        let mut take = |m: &Member| {
            looked = looked.saturating_add(1);
            if m.reach.meets(lo, hi) {
                out.push(m.id);
            }
        };
        let walked = self.walk_box([lo[0], lo[2]], [hi[0], hi[2]], |slots| {
            self.members_of(slots).for_each(&mut take);
            true
        });
        if walked.is_none() {
            // More cells than members: every member, looked at once each.
            self.members.iter().flatten().for_each(&mut take);
        }
        out.extend(self.everywhere());
        out.sort_unstable();
        out.dedup();
        (out, looked.saturating_add(self.everywhere.len()))
    }
}

impl Standing<'_> {
    /// Whether `test` says yes to a member that may meet the upright box from the corner `lo` to
    /// the corner `hi`: asked only of those whose box it meets ([`Reach`]), in no order, until
    /// the first yes; one in two cells may be asked twice.
    pub(crate) fn any_in(
        &self,
        lo: [f64; 3],
        hi: [f64; 3],
        mut test: impl FnMut(EntityId) -> bool,
    ) -> bool {
        let mut asked = |id: EntityId, reach: &Reach| reach.meets(lo, hi) && test(id);
        let mut found = false;
        let walked = self
            .index
            .walk_box([lo[0], lo[2]], [hi[0], hi[2]], |slots| {
                found = self.index.members_of(slots).any(|m| asked(m.id, &m.reach));
                !found
            });
        // More cells than members: every member.
        found
            || (walked.is_none()
                && self
                    .index
                    .members
                    .iter()
                    .flatten()
                    .any(|m| asked(m.id, &m.reach)))
            || self.everywhere.iter().any(|(id, reach)| asked(*id, reach))
    }

    /// [`SpatialIndex::ray_candidates`], and of those found everywhere only the ones whose box
    /// the ray passes through.
    pub(crate) fn ray_candidates(
        &self,
        origin: [f64; 3],
        dir: [f64; 3],
        max_m: f64,
    ) -> (Option<Vec<EntityId>>, usize) {
        // The boxes asked: those found everywhere, then those of the cells crossed.
        let mut boxed = 0usize;
        let line = Line::new(origin, dir, max_m);
        let near = self
            .everywhere
            .iter()
            .filter(|(_, reach)| {
                boxed += 1;
                reach.met_along(&line)
            })
            .map(|(id, _)| *id);
        let (found, cells) = self.index.candidates_counted(near, origin, dir, max_m);
        (found.map(|(ids, _)| ids), boxed.saturating_add(cells))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{Component, EntityDraft, Plant, Scale, Shape, ShapeKind};

    /// 300 solids of every kind over 180 m: turned, tipped, scaled and raised.
    fn strewn(rng: &mut gamecraft_math::Rng) -> World {
        let mut world = World::new("boxes", 1);
        for i in 0..300 {
            let (wide, tall) = (rng.range(0.2, 8.0), rng.range(0.2, 9.0));
            let (kind, size) = match i % 3 {
                0 => (ShapeKind::Box, [wide, tall, rng.range(0.1, 5.0)]),
                1 => (ShapeKind::Cylinder, [wide, tall, wide]),
                _ => (ShapeKind::Sphere, [wide; 3]),
            };
            let tipped = i % 5 == 0;
            world
                .add_entity(EntityDraft {
                    position: [
                        rng.range(-90.0, 90.0),
                        rng.range(-3.0, 6.0),
                        rng.range(-90.0, 90.0),
                    ],
                    rotation_y_deg: rng.range(0.0, 360.0),
                    pitch_deg: if tipped { rng.range(-80.0, 80.0) } else { 0.0 },
                    scale: Scale::uniform(if i % 7 == 0 { rng.range(0.3, 3.0) } else { 1.0 }),
                    components: vec![Component::Shape(Shape {
                        kind,
                        size,
                        solid: true,
                        ..Shape::default()
                    })],
                    ..EntityDraft::default()
                })
                .unwrap();
        }
        world
    }

    /// A box that a ray misses only leaves out what the ray misses: every hit through the index
    /// is the one a walk over every entity finds, among solids of every kind, turned, tipped,
    /// scaled and raised, near and far, level, steep and straight up and down.
    #[test]
    fn a_ray_through_the_boxes_hits_what_a_walk_hits() {
        let mut rng = gamecraft_math::Rng::new(7);
        let world = strewn(&mut rng);
        let index = SpatialIndex::build(&world);
        let (mut hits, mut looked, mut walked) = (0, 0, 0);
        for i in 0..3000 {
            let origin = [
                rng.range(-100.0, 100.0),
                rng.range(-4.0, 12.0),
                rng.range(-100.0, 100.0),
            ];
            let toward = match i % 10 {
                0 => [0.0, -1.0, 0.0],
                1 => [1.0, 0.0, 0.0],
                2 => [0.0, 0.0, -1.0],
                _ => [
                    rng.range(-1.0, 1.0),
                    rng.range(-0.3, 0.3),
                    rng.range(-1.0, 1.0),
                ],
            };
            let dir = crate::ray::normalize(toward).unwrap();
            let max_m = rng.range(0.5, 150.0);
            let ask = |index| {
                crate::ray::cast_counted(&world, None, index, origin, dir, max_m, |_| false)
            };
            let ((through, some), (all, every)) = (ask(Some(&index)), ask(None));
            assert_eq!(through, all, "ray {i}: {origin:?} {dir:?} {max_m}");
            // Only whether something is in the way: the same yes or no, whatever it begins with.
            let to = [0, 1, 2].map(|k| origin[k] + dir[k] * max_m);
            let sight = crate::ray::line_of_sight(&world, None, origin, to, |_| false).unwrap();
            for last in [
                None,
                sight.blocked_by.as_ref().and_then(|f| f.entity),
                Some(EntityId(9)),
            ] {
                let between = crate::ray::Between {
                    skip: &|_| false,
                    everywhere: &index.standing_everywhere(&world),
                    last,
                    solids: None,
                };
                let (blocked, _, _) =
                    crate::ray::is_blocked(&world, None, &index, origin, to, &between);
                assert_eq!(
                    blocked,
                    sight.blocked_by.is_some(),
                    "line {i}, first {last:?}"
                );
            }
            hits += usize::from(all.is_some());
            looked += some;
            walked += every;
        }
        assert!(hits > 500, "{hits} hits");
        assert!(looked * 20 < walked, "{looked} looked at, {walked} walked");
    }

    /// Among men who walked since the index was built, a line asked with the boxes of its
    /// moment names what a walk over every entity names, and looks at few of them.
    #[test]
    fn a_line_among_walking_men_names_what_a_walk_names() {
        let mut rng = gamecraft_math::Rng::new(11);
        let mut place = || [rng.range(-60.0, 60.0), 0.0, rng.range(-60.0, 60.0)];
        let mut world = World::new("men", 1);
        for i in 0..120 {
            let man = i % 2 == 0;
            let mut components = vec![Component::Shape(Shape {
                kind: ShapeKind::Box,
                size: if man {
                    [0.5, 1.8, 0.3]
                } else {
                    [3.0, 2.0, 0.4]
                },
                ..Shape::default()
            })];
            if man {
                components.push(Component::Character(gamecraft_world::Character::default()));
            }
            world
                .add_entity(EntityDraft {
                    position: place(),
                    components,
                    ..EntityDraft::default()
                })
                .unwrap();
        }
        let index = SpatialIndex::build(&world);
        let men: Vec<EntityId> = index.everywhere().collect();
        assert_eq!(men.len(), 60);
        let (mut by_a_man, mut looked, mut without) = (0, 0, 0);
        for _ in 0..20 {
            for id in &men {
                world.entity_mut(*id).unwrap().position = place();
            }
            let everywhere = &index.standing_everywhere(&world);
            let standing = Standing {
                index: &index,
                everywhere,
            };
            for _ in 0..200 {
                let (mut from, mut to) = (place(), place());
                (from[1], to[1]) = (1.6, 1.2);
                let me = men[0];
                let skip = |id| id == me;
                let all = crate::ray::line_of_sight(&world, None, from, to, skip);
                let quick = crate::ray::line_of_sight_standing(
                    &world,
                    None,
                    Some(standing),
                    from,
                    to,
                    skip,
                );
                assert_eq!(quick, all, "{from:?} to {to:?}");
                let hit = all.and_then(|s| s.blocked_by).and_then(|f| f.entity);
                by_a_man += usize::from(hit.is_some_and(|id| men.contains(&id)));
                let dir = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
                let max_m = dir.iter().map(|v| v * v).sum::<f64>().sqrt();
                let dir = dir.map(|v| v / max_m);
                looked += standing.ray_candidates(from, dir, max_m).0.unwrap().len();
                without += index.ray_candidates(from, dir, max_m).unwrap().len();
            }
        }
        assert!(by_a_man > 100, "{by_a_man} lines stop at a man");
        assert!(looked * 10 < without, "{looked} of {without}");
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn footprints_hold_what_they_describe() {
        let mut world = World::new("w", 1);
        let add = |world: &mut World, kind: ShapeKind, size: [f64; 3], yaw: f64| {
            world
                .add_entity(EntityDraft {
                    position: [10.0, 0.0, -4.0],
                    rotation_y_deg: yaw,
                    components: vec![Component::Shape(Shape {
                        visible: true,
                        kind,
                        size,
                        ..Shape::default()
                    })],
                    ..EntityDraft::default()
                })
                .unwrap()
        };
        let mut box_ = |kind, size, yaw| {
            let id = add(&mut world, kind, size, yaw);
            footprint(&world, world.entity(id).unwrap()).unwrap()
        };
        // An axis-aligned box: exactly its extents.
        let (lo, hi) = box_(ShapeKind::Box, [2.0, 1.0, 6.0], 0.0);
        assert!(
            close(lo[0], 9.0) && close(hi[0], 11.0) && close(lo[1], -7.0) && close(hi[1], -1.0),
            "{lo:?} {hi:?}"
        );
        // Turned 90 degrees: the long side lies along x.
        let (lo, hi) = box_(ShapeKind::Box, [2.0, 1.0, 6.0], 90.0);
        assert!(
            close(lo[0], 7.0) && close(hi[0], 13.0) && close(lo[1], -5.0) && close(hi[1], -3.0),
            "{lo:?} {hi:?}"
        );
        // A sphere: as wide along z as along x.
        let (lo, hi) = box_(ShapeKind::Sphere, [2.0, 2.0, 2.0], 0.0);
        assert!(close(hi[1] - lo[1], 2.0));
        // Nothing to meet.
        let id = world.add_entity(EntityDraft::default()).unwrap();
        assert!(footprint(&world, world.entity(id).unwrap()).is_none());
    }

    #[test]
    fn a_plant_is_met_once_its_species_size_is_known() {
        let mut world = World::new("w", 1);
        let id = world
            .add_entity(EntityDraft {
                position: [100.0, 0.0, 50.0],
                scale: Scale {
                    x: 2.0,
                    y: 2.0,
                    z: 2.0,
                },
                components: vec![Component::Plant(Plant {
                    species: "palm".into(),
                    seed: 0,
                    growth: 0.5,
                    leaf_density_per_m: None,
                    felled: None,
                })],
                ..EntityDraft::default()
            })
            .unwrap();
        // Without the species a plant is nothing a ray or a character can meet.
        assert!(footprint(&world, world.entity(id).unwrap()).is_none());
        assert_eq!(SpatialIndex::build(&world).len(), 0);
        // With them: the ground under the whole plant, 8 m wide, half grown, scaled twice.
        let mut plants = BTreeMap::new();
        plants.insert(
            "palm".to_string(),
            PlantSpecies {
                size_m: [8.0, 10.0],
                crown_base_m: 0.0,
                trunk_radius_m: None,
                density_per_m: 0.0,
                deciduous: false,
                hedge: false,
            },
        );
        let plants = Arc::new(plants);
        let (lo, hi) = parts_box(&plants, &world, world.entity(id).unwrap()).unwrap();
        assert!(
            close(lo[0], 96.0) && close(hi[0], 104.0) && close(lo[1], 46.0) && close(hi[1], 54.0),
            "{lo:?} {hi:?}"
        );
        let index = SpatialIndex::build_with_plants(&world, Arc::clone(&plants));
        assert_eq!(index.len(), 1);
        assert_eq!(
            index.ray_candidates([90.0, 2.0, 50.0], [1.0, 0.0, 0.0], 20.0),
            Some(vec![id])
        );
        // A plant of a species the table does not list stays out.
        let other = world
            .add_entity(EntityDraft {
                position: [0.0, 0.0, 0.0],
                components: vec![Component::Plant(Plant {
                    species: "unknown".into(),
                    seed: 0,
                    growth: 1.0,
                    leaf_density_per_m: None,
                    felled: None,
                })],
                ..EntityDraft::default()
            })
            .unwrap();
        assert!(footprint(&world, world.entity(other).unwrap()).is_none());
    }

    /// A plant that stands on its own is met through the box around its crown: a line for the
    /// leaves looks at the plants whose box it passes, not at every plant of the cells it
    /// crosses (2026-12-26: before, every plant of every 32 m cell it crossed, 23 where 3 were
    /// on the line), and reads what a walk over every plant reads, to the bit. A plant of a
    /// hedge kind is looked at wherever its cells are crossed still: its leaves are one slab
    /// with those of its neighbours, and a line between two of them is read the same.
    #[test]
    fn a_line_for_the_leaves_looks_at_the_plants_whose_box_it_passes() {
        let bush = PlantSpecies {
            size_m: [3.0, 3.0],
            crown_base_m: 0.0,
            trunk_radius_m: None,
            density_per_m: 4.0,
            deciduous: false,
            hedge: false,
        };
        let hedge = PlantSpecies {
            size_m: [0.6, 1.8],
            crown_base_m: 0.0,
            trunk_radius_m: None,
            density_per_m: 6.0,
            deciduous: false,
            hedge: true,
        };
        let mut species = BTreeMap::from([("bush".to_string(), bush)]);
        let mut world = World::new("wood", 3);
        let plant = |world: &mut World, species: &str, at: [f64; 3]| {
            world
                .add_entity(EntityDraft {
                    position: at,
                    components: vec![Component::Plant(Plant {
                        species: species.to_string(),
                        seed: 0,
                        growth: 1.0,
                        leaf_density_per_m: None,
                        felled: None,
                    })],
                    ..EntityDraft::default()
                })
                .unwrap()
        };
        // Twenty bushes over the three cells the line crosses, in rows clear of it, and three
        // on it.
        for i in 0..5 {
            for z in [3.0, 8.0, 23.0, 28.0] {
                plant(&mut world, "bush", [-8.0 + 10.0 * f64::from(i), 0.0, z]);
            }
        }
        for x in [-4.0, 9.0, 25.0] {
            plant(&mut world, "bush", [x, 0.0, 16.0]);
        }
        let index = SpatialIndex::build_with_plants(&world, Arc::new(species.clone()));
        let (from, to) = ([-10.0, 1.2, 16.0], [42.0, 1.2, 16.0]);
        let (seen, looked) =
            crate::vegetation::visibility_counted(&world, Some(&index), &species, from, to);
        assert_eq!(
            looked.tested, 3,
            "the bushes on the line, not those around it"
        );
        assert_eq!(looked.met, 3, "and the line goes into each of the three");
        assert_eq!(
            seen,
            crate::vegetation::visibility(&world, None, &species, from, to)
        );
        // A line over the rows beside it: no bush at all.
        let beside = ([-10.0, 1.2, 13.5], [42.0, 1.2, 13.5]);
        let (seen, looked) = crate::vegetation::visibility_counted(
            &world,
            Some(&index),
            &species,
            beside.0,
            beside.1,
        );
        assert_eq!((looked.tested, seen), (0, 1.0));
        // A hedge of segments 0.8 m apart with one missing (a gap of 1.6 m: one hedge still,
        // [`crate::vegetation::HEDGE_GAP_M`]), and a line that crosses it aslant, one through
        // the gap and one along it.
        species.insert("hedge".to_string(), hedge);
        for k in 0..24 {
            if k == 10 {
                continue;
            }
            plant(&mut world, "hedge", [-6.0 + 0.8 * f64::from(k), 0.0, 24.0]);
        }
        let index = SpatialIndex::build_with_plants(&world, Arc::new(species.clone()));
        for (from, to) in [
            ([-10.0, 1.0, 20.0], [42.0, 1.0, 27.0]),
            ([2.0, 1.0, 27.0], [2.0, 1.0, 20.0]),
            ([-10.0, 1.0, 24.0], [42.0, 1.0, 24.0]),
        ] {
            let seen = crate::vegetation::visibility(&world, Some(&index), &species, from, to);
            assert_eq!(
                seen,
                crate::vegetation::visibility(&world, None, &species, from, to),
                "{from:?} to {to:?}"
            );
        }
        let seen = crate::vegetation::visibility(
            &world,
            Some(&index),
            &species,
            [-10.0, 1.0, 24.0],
            [42.0, 1.0, 24.0],
        );
        assert!(seen < 0.5, "along a hedge little is seen: {seen}");
    }

    /// A box asked with the line's reciprocals ([`Reach::met_along`]) is the box asked with
    /// its divisions ([`Reach::met_by`]): over lines of every kind, a line that starts inside
    /// the box, one that runs along a face, one beside it, one behind it, one on the axes.
    #[test]
    fn a_box_is_the_same_asked_with_the_reciprocals_of_the_line() {
        let mut rng = gamecraft_math::Rng::new(5);
        fn place(rng: &mut gamecraft_math::Rng) -> [Reach; 4] {
            let c = [
                rng.range(-50.0, 50.0),
                rng.range(-3.0, 12.0),
                rng.range(-50.0, 50.0),
            ];
            let half = [
                rng.range(0.0, 9.0),
                rng.range(0.0, 5.0),
                rng.range(0.0, 9.0),
            ];
            let (lo, hi) = (
                [c[0] - half[0], c[1] - half[1], c[2] - half[2]],
                [c[0] + half[0], c[1] + half[1], c[2] + half[2]],
            );
            [
                Reach::Within(lo, hi),
                Reach::Plant(lo, hi),
                Reach::Anywhere,
                Reach::Leaves,
            ]
        }
        let mut asked = 0;
        for i in 0..20_000 {
            let boxes = place(&mut rng);
            let mut from = [
                rng.range(-60.0, 60.0),
                rng.range(-5.0, 15.0),
                rng.range(-60.0, 60.0),
            ];
            let mut to = [
                rng.range(-60.0, 60.0),
                rng.range(-5.0, 15.0),
                rng.range(-60.0, 60.0),
            ];
            match i % 7 {
                // On an axis, and the other two.
                1 => to = [from[0] + rng.range(-70.0, 70.0), from[1], from[2]],
                2 => to = [from[0], from[1] + rng.range(-20.0, 20.0), from[2]],
                3 => to = [from[0], from[1], from[2] + rng.range(-70.0, 70.0)],
                // Into the first box, and from inside it.
                4 => {
                    let Reach::Within(lo, hi) = boxes[0] else {
                        continue;
                    };
                    to = [
                        (lo[0] + hi[0]) / 2.0,
                        (lo[1] + hi[1]) / 2.0,
                        (lo[2] + hi[2]) / 2.0,
                    ];
                }
                5 => {
                    let Reach::Within(lo, hi) = boxes[0] else {
                        continue;
                    };
                    let inside = [
                        (lo[0] + hi[0]) / 2.0,
                        (lo[1] + hi[1]) / 2.0,
                        (lo[2] + hi[2]) / 2.0,
                    ];
                    to = [inside[0] + 30.0, inside[1] + 0.5, inside[2] - 20.0];
                }
                // Along a face of the first box: half a centimetre within its margin and
                // a centimetre without.
                6 => {
                    let Reach::Within(lo, hi) = boxes[0] else {
                        continue;
                    };
                    let y = lo[1] - if i % 14 == 6 { 0.005 } else { 0.02 };
                    let z = (lo[2] + hi[2]) / 2.0;
                    from = [lo[0] - 20.0, y, z];
                    to = [hi[0] + 20.0, y, z];
                }
                _ => {}
            }
            let Some(dir) =
                crate::ray::normalize([to[0] - from[0], to[1] - from[1], to[2] - from[2]])
            else {
                continue;
            };
            let reach = rng.range(0.0, 200.0);
            let line = Line::new(from, dir, reach);
            for reach_of in boxes {
                assert_eq!(
                    reach_of.met_by(from, dir, reach),
                    reach_of.met_along(&line),
                    "{reach_of:?} from {from:?} along {dir:?} up to {reach}"
                );
                asked += 1;
            }
        }
        assert!(asked > 70_000, "{asked}");
    }

    /// What a line through a district costs, part by part (`MEN` characters with a shape stand
    /// in it; 0 without): the walk over the cells, their members' boxes, the characters' boxes,
    /// and the whole line. A measurement for a report, not asserted: a shared build server's
    /// clock is not one. The members' boxes are asked twice, with the divisions
    /// ([`Reach::met_by`]) and with the line's reciprocals ([`Reach::met_along`]), on the same
    /// lines.
    #[test]
    #[ignore = "a measurement"]
    fn what_a_line_through_a_district_costs() {
        use gamecraft_math::Rng;
        use std::time::Instant;
        let mut world = World::new("district", 5);
        let mut rng = Rng::new(11);
        let solid = |world: &mut World, size: [f64; 3], at: [f64; 2]| {
            world
                .add_entity(EntityDraft {
                    position: [at[0], 0.0, at[1]],
                    components: vec![Component::Shape(Shape {
                        kind: ShapeKind::Box,
                        size,
                        solid: true,
                        ..Shape::default()
                    })],
                    ..EntityDraft::default()
                })
                .unwrap();
        };
        for i in -5..5 {
            for j in -5..5 {
                let (cx, cz) = ((f64::from(i) + 0.5) * 20.0, (f64::from(j) + 0.5) * 20.0);
                solid(&mut world, [12.0, 6.0, 12.0], [cx, cz]);
                for _ in 0..12 {
                    let along = rng.range(-7.5, 7.5);
                    let off = if rng.range(0.0, 1.0) < 0.5 { -7.5 } else { 7.5 };
                    let at = if rng.range(0.0, 1.0) < 0.5 {
                        [cx + along, cz + off]
                    } else {
                        [cx + off, cz + along]
                    };
                    let tall = if rng.range(0.0, 1.0) < 0.5 { 1.0 } else { 1.9 };
                    solid(&mut world, [rng.range(0.5, 2.0), tall, 0.4], at);
                }
            }
        }
        let men = std::env::var("MEN")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        for _ in 0..men {
            world
                .add_entity(EntityDraft {
                    position: [rng.range(-95.0, 95.0), 0.0, rng.range(-95.0, 95.0)],
                    components: vec![
                        Component::Character(gamecraft_world::Character::default()),
                        Component::Shape(Shape {
                            kind: ShapeKind::Box,
                            size: [0.5, 1.8, 0.3],
                            solid: false,
                            ..Shape::default()
                        }),
                    ],
                    ..EntityDraft::default()
                })
                .unwrap();
        }
        let index = SpatialIndex::build(&world);
        let everywhere = index.standing_everywhere(&world);
        let standing = Standing {
            index: &index,
            everywhere: &everywhere,
        };
        let mut lines = Vec::new();
        for _ in 0..2000 {
            let from = [
                rng.range(-95.0, 95.0),
                rng.range(0.8, 2.2),
                rng.range(-95.0, 95.0),
            ];
            let to = [
                rng.range(-95.0, 95.0),
                rng.range(0.8, 2.2),
                rng.range(-95.0, 95.0),
            ];
            let Some(dir) =
                crate::ray::normalize([to[0] - from[0], to[1] - from[1], to[2] - from[2]])
            else {
                continue;
            };
            let (dx, dy, dz) = (to[0] - from[0], to[1] - from[1], to[2] - from[2]);
            let reach = (dx * dx + dy * dy + dz * dz).sqrt();
            lines.push((from, to, dir, reach));
        }
        let full = |from: [f64; 3], to: [f64; 3]| {
            crate::ray::line_of_sight_standing_counted(
                &world,
                None,
                Some(standing),
                None,
                from,
                to,
                |_| false,
            )
        };
        let candidates =
            |from: [f64; 3], dir: [f64; 3], reach: f64| standing.ray_candidates(from, dir, reach);
        let men_only = |from: [f64; 3], dir: [f64; 3], reach: f64| {
            standing
                .everywhere
                .iter()
                .filter(|(_, r)| r.met_by(from, dir, reach))
                .count()
        };
        let walk_only =
            |from: [f64; 3], dir: [f64; 3], reach: f64| index.walk(from, dir, reach, |_| true);
        let walk_members = |from: [f64; 3], dir: [f64; 3], reach: f64| {
            index.walk(from, dir, reach, |slots| {
                for m in slots
                    .iter()
                    .filter_map(|s| index.members.get(*s as usize).and_then(Option::as_ref))
                {
                    std::hint::black_box(m.reach.met_by(from, dir, reach));
                }
                true
            })
        };
        let walk_members_recip = |from: [f64; 3], dir: [f64; 3], reach: f64| {
            let line = Line::new(from, dir, reach);
            index.walk(from, dir, reach, |slots| {
                for m in slots
                    .iter()
                    .filter_map(|s| index.members.get(*s as usize).and_then(Option::as_ref))
                {
                    std::hint::black_box(m.reach.met_along(&line));
                }
                true
            })
        };
        let men_recip = |from: [f64; 3], dir: [f64; 3], reach: f64| {
            let line = Line::new(from, dir, reach);
            standing
                .everywhere
                .iter()
                .filter(|(_, r)| r.met_along(&line))
                .count()
        };
        let (mut boxed, mut tested, mut hits, mut candidates_n) = (0usize, 0usize, 0usize, 0usize);
        for &(from, to, dir, reach) in &lines {
            let (c, b) = candidates(from, dir, reach);
            boxed += b;
            candidates_n += c.map_or(0, |c| c.len());
            let (_, looked) = full(from, to);
            tested += looked.tested;
            hits += usize::from(looked.met > 0);
        }
        let n = lines.len();
        println!(
            "LINECOST {} solids, {} men, {n} lines: a line asks {:.1} boxes, {} candidates, tests {:.2} entities, blocked {:.0} %",
            index.len(),
            men,
            boxed as f64 / n as f64,
            candidates_n as f64 / n as f64,
            tested as f64 / n as f64,
            100.0 * hits as f64 / n as f64
        );
        fn time(name: &str, n: usize, mut part: impl FnMut(usize)) {
            let mut best = f64::INFINITY;
            for _ in 0..7 {
                let from = Instant::now();
                for i in 0..n {
                    part(i);
                }
                let us = from.elapsed().as_secs_f64() * 1e6 / n as f64;
                best = best.min(us);
            }
            println!("LINECOST   {name}: {:.3} us a line", best);
        }
        time("the whole line", n, |i| {
            std::hint::black_box(full(lines[i].0, lines[i].1));
        });
        time("candidates (men, cells, members, sort)", n, |i| {
            std::hint::black_box(candidates(lines[i].0, lines[i].2, lines[i].3));
        });
        time("men only", n, |i| {
            std::hint::black_box(men_only(lines[i].0, lines[i].2, lines[i].3));
        });
        time("the walk over cells only", n, |i| {
            std::hint::black_box(walk_only(lines[i].0, lines[i].2, lines[i].3));
        });
        time("the walk and the members' boxes, divided", n, |i| {
            std::hint::black_box(walk_members(lines[i].0, lines[i].2, lines[i].3));
        });
        time("the walk and the members' boxes, reciprocals", n, |i| {
            std::hint::black_box(walk_members_recip(lines[i].0, lines[i].2, lines[i].3));
        });
        time("men only, reciprocals", n, |i| {
            std::hint::black_box(men_recip(lines[i].0, lines[i].2, lines[i].3));
        });
    }

    #[test]
    fn hostile_rays_and_places_do_not_panic() {
        // A ray from beyond any world (its cell coordinate saturates), or with a direction
        // or a reach that is extreme: an answer, never a panic.
        let mut world = World::new("w", 1);
        world
            .add_entity(EntityDraft {
                position: [0.0, 0.0, 0.0],
                components: vec![Component::Shape(Shape {
                    visible: true,
                    kind: ShapeKind::Box,
                    size: [4.0, 3.0, 4.0],
                    ..Shape::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap();
        let index = SpatialIndex::build(&world);
        let _ = index.ray_candidates(
            [f64::MAX, 1.0, f64::MIN_POSITIVE],
            [f64::MIN_POSITIVE, 0.0, -f64::MAX],
            f64::MAX,
        );
        let _ = index.ray_candidates([-f64::MAX; 3], [0.0, -1.0, 0.0], 1e300);
        let _ = index.ray_candidates([0.0; 3], [1e-300, 0.0, 1e300], 100.0);
        let _ = index.ray_candidates([0.5, 0.0, 0.5], [0.0, 0.0, 0.0], 100.0);
        let _ = index.near([f64::MAX, -f64::MAX], f64::MAX);
        let _ = index.near([0.0, 0.0], f64::NAN);
        // On the entity, the honest rays still find it.
        assert_eq!(
            index.ray_candidates([-10.0, 1.5, 0.0], [1.0, 0.0, 0.0], 20.0),
            Some(vec![EntityId(1)])
        );
    }

    #[test]
    fn a_ray_meets_the_same_as_a_walk_over_every_entity() {
        let mut world = World::new("w", 1);
        let mut ids = Vec::new();
        for i in 0..40 {
            let x = -300.0 + 15.0 * (i as f64);
            let id = world
                .add_entity(EntityDraft {
                    position: [x, 0.0, 20.0 * ((i % 3) as f64 - 1.0)],
                    components: vec![Component::Shape(Shape {
                        visible: true,
                        kind: ShapeKind::Box,
                        size: [4.0, 3.0, 4.0],
                        ..Shape::default()
                    })],
                    ..EntityDraft::default()
                })
                .unwrap();
            ids.push(id);
        }
        let index = SpatialIndex::build(&world);
        assert_eq!(index.len(), 40);
        // A ray along the row z = 0: the boxes on that row, and none of those 20 m beside it,
        // in its cells (since 2026-12-24 a ray must pass through a member's box) or below.
        let c = index
            .ray_candidates([-400.0, 1.0, 0.0], [1.0, 0.0, 0.0], 1000.0)
            .unwrap();
        assert_eq!(c.len(), 13, "{c:?}");
        for (i, id) in ids.iter().enumerate() {
            assert_eq!(c.contains(id), i % 3 == 1, "box {i}");
        }
        // The same length looking down the column x = -300: the one box in its cell, none
        // of the next column's.
        let c = index
            .ray_candidates([-300.0, 1.0, 500.0], [0.0, 0.0, -1.0], 1000.0)
            .unwrap();
        assert_eq!(c, vec![ids[0]], "{c:?}");
        // A slanted ray crosses rows and columns.
        let c = index
            .ray_candidates(
                [-320.0, 1.0, -40.0],
                [1.0, 0.0, 1.0].map(|v| v / 2f64.sqrt()),
                500.0,
            )
            .unwrap();
        assert!(
            c.iter().all(|id| ids.contains(id)) && !c.is_empty(),
            "{c:?}"
        );
        // A ray away from the row has no candidate.
        let c = index
            .ray_candidates([-400.0, 1.0, 500.0], [1.0, 0.0, 0.0], 100.0)
            .unwrap();
        assert!(c.is_empty());
        // A vertical ray sees the cell under it only: straight over the first box, it.
        let c = index
            .ray_candidates([-300.0, 50.0, -20.0], [0.0, -1.0, 0.0], 60.0)
            .unwrap();
        assert_eq!(c, vec![ids[0]], "{c:?}");
        let c = index
            .ray_candidates([-300.0, 50.0, 0.0], [0.0, -1.0, 0.0], 60.0)
            .unwrap();
        assert!(
            c.is_empty(),
            "nothing stands at z = 0 on that column: {c:?}"
        );
    }

    /// Whether a character may stand somewhere is what every solid of the world says, and it is
    /// asked of the few whose box it stands in, on the ground, on them, in them and under them.
    #[test]
    fn a_place_is_free_through_the_boxes_where_a_walk_finds_it_free() {
        let mut rng = gamecraft_math::Rng::new(11);
        let world = strewn(&mut rng);
        let mut solids = crate::solid::Solids::default();
        for e in world.entities() {
            solids.add(&world, e);
        }
        let index = SpatialIndex::build(&world);
        let everywhere = index.standing_everywhere(&world);
        let standing = Standing {
            index: &index,
            everywhere: &everywhere,
        };
        let (mut taken, mut asked) = (0, 0);
        for i in 0..6000 {
            let [x, y, z] = [
                rng.range(-95.0, 95.0),
                rng.range(-4.0, 10.0),
                rng.range(-95.0, 95.0),
            ];
            let (radius, tall) = (0.3, rng.range(0.4, 1.9));
            let meets = |id: EntityId| {
                solids
                    .of_owner(id)
                    .any(|s| s.push([x, z], radius, y, tall).is_some())
            };
            let walked = world.entities().any(|e| meets(e.id));
            let through = standing.any_in(
                [x - radius, y, z - radius],
                [x + radius, y + tall, z + radius],
                |id| {
                    asked += 1;
                    meets(id)
                },
            );
            assert_eq!(through, walked, "place {i}: {x} {y} {z}, {tall} tall");
            taken += usize::from(walked);
        }
        assert!(taken > 300, "{taken} places taken");
        assert!(asked < 6000 * 6, "{asked} asked");
    }
}
