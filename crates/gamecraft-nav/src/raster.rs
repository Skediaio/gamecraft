//! Voxelise one tile: per column of the ground plane the surfaces the terrain and the solids
//! there give, which of them an agent can stand on, and which columns belong together.
//!
//! The way Recast does it (`rcRasterizeTriangles`, `rcFilterWalkableLowHeightSpans`,
//! `rcErodeWalkableArea`, `rcBuildRegions`), over columns instead of spans of a triangle mesh
//! and in integers:
//!
//! 1. **Ground.** The height of the terrain's triangle under the centre of the column, and
//!    whether the triangle is flat enough for the agent (`max_slope_deg`).
//! 2. **Spans.** Every solid whose footprint holds the centre of a column gives a span from its
//!    bottom to its top there; a door's panel, thinner than a voxel as a rule, every column
//!    whose square it crosses. A sloped triangle of a mesh that the agent walks (its slope
//!    within `max_slope_deg`, the terrain's test) gives one up to the triangle's height at the
//!    column's centre, a surface to stand on; one steeper, the block over its shadow.
//! 3. **Surfaces.** The ground and the top of every box or cylinder is a surface to stand on
//!    when the lowest span not buried under it leaves the agent's height from where it starts,
//!    and the water over it is no deeper than it wades. A span that crosses a surface (a solid
//!    whose base is under the ground and whose top is above it) is not buried: it takes the
//!    ground under it, as a wall standing on the ground does.
//!
//!    **Swimming.** For an agent that swims ([`AgentKey::float_mm`]), a column under water
//!    deeper than it wades gets one more surface, where the agent floats: the water level less
//!    the depth its body hangs at, flat over the whole water. It is a surface like any other
//!    (the room above it must be free: not under a low bridge; a solid whose top rises through
//!    it takes it away, and its top is waded on when the water over it is shallow enough), it
//!    steps to the shore as the simulation lets a swimmer out ([`crate::steppable`]), and it
//!    is flagged `swim` on its cells, so its polygons cost the more in a search. For an agent
//!    that does not swim nothing of this exists, and its raster is the one it always was.
//! 4. **Erosion.** A distance field over the surfaces (half a voxel a step, from every surface
//!    next to a column it cannot step to); a surface closer than the agent's radius is dropped.
//! 5. **Regions.** What remains is grouped, four neighbours at a time, where their heights
//!    differ by at most the climb.
//! 6. **Drops.** At every kept column beside a drop of more than the climb and at most the
//!    agent's `max_drop_m`, the first walkable column beyond it, in the same direction: a
//!    jump down ([`DropCell`]), one way, for the agent that can drop. The columns out to the
//!    edge are each a step from the one before, as a walk to it is: a slope rises column by
//!    column and is no ledge, however far it has risen from where the search started.
//!
//! The raster is larger than the tile by a padding of a few voxels, so the erosion and the
//! regions at the tile's border see the columns of the tiles beside it; only the columns of
//! the tile itself are given out. Every list is in scan order, so the same world gives the same
//! raster on every platform.

use crate::{AgentKey, NavError, Solid, VOXEL_M, WaterBox, quantise_mm, solids_on, steppable};
use gamecraft_world::{EntityId, HeightField, World};
use std::collections::VecDeque;

/// A column without a ground.
pub const NO_HEIGHT: i32 = i32::MIN;
/// A surface the distance field did not reach (far from every edge it counts).
const NO_DIST: u16 = u16::MAX;
/// A surface without a region.
const NO_LABEL: u32 = u32::MAX;
/// The padding of a tile, in voxels, at least this (the erosion of an agent of 0.5 m).
const MIN_PAD: u32 = 4;
/// Most columns along the side of a raster.
const MAX_SIZE: u32 = 2048;

/// What one tile is built from. The engine gathers it: the world (for the colliders of
/// models), the height field of the current world, the entities that may meet the tile and its
/// padding (a superset is fine: the spatial index's answer), and the water areas with their
/// boxes.
pub struct TileInput<'a> {
    /// The tile: `[tx, tz]`, its square from `tx * tile_m` to `(tx + 1) * tile_m`.
    pub tile: [i64; 2],
    /// Voxels along the side of a tile (`tile_m / VOXEL_M`).
    pub n: u32,
    /// The agent, as the mesh keeps it.
    pub key: AgentKey,
    /// The world the tile is built for.
    pub world: &'a World,
    /// Its height field, `None` without terrain.
    pub heights: Option<&'a HeightField>,
    /// The entities whose solids may lie in the tile, in id order.
    pub candidates: &'a [EntityId],
    /// Every water area, with the box around it.
    pub water: &'a [WaterBox],
    /// The entities with a `nav_link` component that may lie in the tile (a superset is
    /// fine), in id order: their ladders and vaults are placed on the tile
    /// ([`crate::tile::TileMesh::build`]).
    pub links: &'a [EntityId],
    /// The entities with a `door` component that may lie in the tile (a superset is fine),
    /// in id order: the way through each is placed on the tile of its panel
    /// ([`crate::tile::TileMesh::build`]).
    pub doors: &'a [EntityId],
}

/// A walkable column of the tile, as the polygons are cut from: the column, the height of its
/// surface in millimetres, which surface of the column it is (counted from the lowest), and
/// its region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    /// The column, from the tile's west edge, 0 to `n - 1`.
    pub i: u32,
    /// The row, from the tile's north edge, 0 to `n - 1`.
    pub j: u32,
    /// The height of the surface, millimetres.
    pub h: i32,
    /// Which surface of the column, counted from the lowest standable one.
    pub k: u16,
    /// The region, numbered from 0 in the order the tile's scan meets them.
    pub region: u32,
    /// Whether the column is swum: its surface is where the agent floats in deep water, not
    /// ground it stands on.
    pub swim: bool,
}

/// A jump down the raster found at a ledge (`docs/design/navigation.md`, *Off-mesh links*):
/// a walkable column beside a drop of more than the climb and at most the agent's drop, and
/// the first walkable column beyond it, in the same direction, within the reach of a landing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DropCell {
    /// The column the drop starts from, into [`Raster::cells`].
    pub from: usize,
    /// The landing's column, in voxels from the tile's origin (negative when it lies in the
    /// padding, in another tile).
    pub to: (i64, i64),
    /// The landing's height, millimetres.
    pub to_h: i32,
    /// The landing's column, into [`Raster::cells`], when it lies inside the tile.
    pub to_cell: Option<usize>,
}

/// The raster of one tile: its walkable columns inside the tile, in scan order (rows from
/// north to south, in each row from west to east), the jumps down at its ledges, and counts
/// for `nav.info`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Raster {
    /// Voxels along the side of the tile.
    pub n: u32,
    /// The columns kept, in scan order.
    pub cells: Vec<Cell>,
    /// How many regions the tile keeps.
    pub regions: u32,
    /// The spans the solids gave in the padded raster.
    pub spans: usize,
    /// The surfaces with room to stand and wadeable water (or, for an agent that swims, deep
    /// water to float in), before the erosion.
    pub surfaces: usize,
    /// The jumps down at the tile's ledges ([`DropCell`]), in the scan order of the columns
    /// they start from.
    pub drops: Vec<DropCell>,
}

/// The padded square of columns a tile is rasterised on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid {
    /// Columns along the side of the padded square.
    pub size: u32,
    /// The padding on every side.
    pub pad: u32,
    /// The voxel column of the world the padded square starts at (along x).
    pub origin_x: i64,
    /// The voxel row of the world it starts at (along z).
    pub origin_z: i64,
}

impl Grid {
    /// The grid of `tile` of `n` voxels with the padding an agent of `erode_need` half voxels
    /// needs. `Err` when the numbers do not fit.
    pub fn of(tile: [i64; 2], n: u32, erode_need: u32) -> Result<Grid, NavError> {
        if !(1..=MAX_SIZE).contains(&n) {
            return Err(NavError::OutOfRange(format!(
                "a tile of {n} voxels along the side"
            )));
        }
        let pad = erode_need
            .saturating_div(2)
            .saturating_add(2)
            .max(MIN_PAD)
            .min(n.saturating_mul(2));
        let origin = |t: i64| i64::try_from(t as i128 * n as i128 - pad as i128).ok();
        let (Some(origin_x), Some(origin_z)) = (origin(tile[0]), origin(tile[1])) else {
            return Err(NavError::OutOfRange(format!(
                "the tile [{}, {}]",
                tile[0], tile[1]
            )));
        };
        Ok(Grid {
            size: n.saturating_add(pad.saturating_mul(2)),
            pad,
            origin_x,
            origin_z,
        })
    }

    /// World x of the centre of column `i`.
    pub fn column_x(&self, i: u32) -> f64 {
        (self.origin_x + i64::from(i)) as f64 * VOXEL_M + VOXEL_M / 2.0
    }

    /// World z of the centre of row `j`.
    pub fn column_z(&self, j: u32) -> f64 {
        (self.origin_z + i64::from(j)) as f64 * VOXEL_M + VOXEL_M / 2.0
    }
}

/// The solids of the candidates: every solid shape and solid model of those entities, as the
/// simulation collides with them, each entity's in id order (the candidates are sorted).
pub fn solids(input: &TileInput<'_>) -> Vec<Solid> {
    let mut out = Vec::new();
    for &id in input.candidates {
        if let Some(entity) = input.world.entity(id) {
            solids_on(input.world, entity, input.heights, &mut out);
        }
    }
    out
}

/// The height of the terrain under (`x`, `z`) and whether it is flat enough: the triangle the
/// renderer draws (see `HeightField::height_at`), read once for both.
fn ground_at(field: &HeightField, x: f64, z: f64, tan2: f64) -> Option<(i32, bool)> {
    let (cols, rows, cell) = (field.cols(), field.rows(), field.cell_m());
    if cols < 2 || rows < 2 || cell <= 0.0 || !x.is_finite() || !z.is_finite() {
        return None;
    }
    let [x0, z0] = field.min();
    let u = (x - x0) / cell;
    let v = (z - z0) / cell;
    if !(0.0..=(cols - 1) as f64).contains(&u) || !(0.0..=(rows - 1) as f64).contains(&v) {
        return None;
    }
    let col = (u.floor() as usize).min(cols - 2);
    let row = (v.floor() as usize).min(rows - 2);
    let (fu, fv) = (u - col as f64, v - row as f64);
    let h = |c: usize, r: usize| field.sample(c, r).map(f64::from);
    let (h00, h10, h01, h11) = (
        h(col, row)?,
        h(col + 1, row)?,
        h(col, row + 1)?,
        h(col + 1, row + 1)?,
    );
    // The cell is cut along the diagonal from (col, row) to (col + 1, row + 1).
    let (du, dv) = if fu >= fv {
        (h10 - h00, h11 - h10)
    } else {
        (h11 - h01, h01 - h00)
    };
    let height = h00 + fu * du + fv * dv;
    let (sx, sz) = (du / cell, dv / cell);
    Some((quantise_mm(height)?, sx * sx + sz * sz <= tan2))
}

/// The highest water level over (`x`, `z`), in millimetres; `None` on dry land. A river's
/// level is the one at the point of its course ([`WaterArea::surface_at`]), so the surface of
/// a tile follows the river's fall.
fn water_level(water: &[WaterBox], x: f64, z: f64) -> Option<i32> {
    let mut best = NO_HEIGHT;
    for box_ in water {
        if box_.may_cover(x, z)
            && let Some((level, _)) = box_.area.surface_at(x, z)
            && let Some(level) = quantise_mm(level)
        {
            best = best.max(level);
        }
    }
    (best != NO_HEIGHT).then_some(best)
}

/// The columns of the padded grid, from `lo` to `hi` in metres along an axis, whose centres
/// lie in that range (inclusive).
fn column_range(lo: f64, hi: f64, origin: i64, size: u32) -> Option<(u32, u32)> {
    let a = (lo / VOXEL_M - origin as f64 - 0.5).ceil();
    let b = (hi / VOXEL_M - origin as f64 - 0.5).floor();
    if !a.is_finite() || !b.is_finite() || b < 0.0 || a > b || a >= size as f64 {
        return None;
    }
    let top = size.saturating_sub(1) as f64;
    Some((a.clamp(0.0, top) as u32, b.clamp(0.0, top) as u32))
}

/// One surface of a column: its height, which surface it is, and whether it is swum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Surface {
    h: i32,
    k: u16,
    swim: bool,
}

/// One span of a column, as sorted: by column, then bottom, then top.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Span {
    col: u32,
    bottom: i32,
    top: i32,
    standable: bool,
}

/// The four orthogonal directions.
const CROSS: [(i64, i64); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
/// How far beyond a ledge, in voxels, the landing of a jump down is looked for: the erosion
/// takes up to the agent's radius beside a wall, and a jump clears a little more.
pub const DROP_REACH_VOXELS: i64 = 6;
/// The four diagonal directions.
const DIAGONAL: [(i64, i64); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];

/// Rasterises the tile of `input` over `solids` ([`solids`]).
pub fn rasterise(input: &TileInput<'_>, solids: &[Solid]) -> Result<Raster, NavError> {
    let n = input.n;
    let key = input.key;
    let grid = Grid::of(input.tile, n, key.erode_need)?;
    let size = grid.size;
    let columns = usize::try_from(size)
        .ok()
        .and_then(|s| s.checked_mul(s))
        .ok_or_else(|| NavError::OutOfRange(format!("a raster of {size} by {size} columns")))?;
    let climb = key.climb_mm as i64;
    let height = i64::from(key.height_mm);
    let depth = key.depth_mm as i64;
    // The depth the agent's body hangs at under the surface it floats on; 0: it does not swim.
    let float = i64::from(key.float_mm);

    // 1. The ground and the water under every column.
    let tan2 = if key.cos_q == 0 {
        f64::INFINITY
    } else {
        let c = key.cos_q as f64 / 1.0e6;
        (1.0 - c * c) / (c * c)
    };
    let mut ground = vec![NO_HEIGHT; columns];
    // The bed under every column, steep or not: what the depth of the water is measured from
    // for a swimmer (a steep bank under water is nothing to the surface it floats on).
    let mut bed = vec![NO_HEIGHT; columns];
    let mut level = vec![NO_HEIGHT; columns];
    if input.heights.is_some() || !input.water.is_empty() {
        for j in 0..size {
            let z = grid.column_z(j);
            for i in 0..size {
                let x = grid.column_x(i);
                let Some(idx) = usize::try_from(j * size + i).ok() else {
                    continue;
                };
                if let Some((h, flat)) = input.heights.and_then(|f| ground_at(f, x, z, tan2)) {
                    if let Some(slot) = bed.get_mut(idx) {
                        *slot = h;
                    }
                    if flat && let Some(slot) = ground.get_mut(idx) {
                        *slot = h;
                    }
                }
                if let Some(w) = water_level(input.water, x, z)
                    && let Some(slot) = level.get_mut(idx)
                {
                    *slot = w;
                }
            }
        }
    }

    // 2. The spans.
    let mut spans: Vec<Span> = Vec::new();
    // How thick the span under a sloped triangle the agent walks on is, in millimetres: as a
    // flat one's.
    let slope_span = quantise_mm(crate::FLAT_SPAN_M).unwrap_or(20);
    for solid in solids {
        // A slope the agent walks ([`crate::Agent::max_slope_deg`], the terrain's test) is
        // stood on where its triangle is over each column; one it cannot walk is the block
        // of the solid's own bottom and top, as a tipped box's.
        let slope = solid.slope.as_ref().filter(|slope| slope.within(tan2));
        let (Some(bottom), Some(top)) = (quantise_mm(solid.bottom), quantise_mm(solid.top)) else {
            continue;
        };
        if top <= bottom {
            continue;
        }
        let ([xlo, zlo], [xhi, zhi]) = solid.footprint.bounds();
        // A door's panel takes every column whose square it crosses: thinner than a voxel, it
        // would hold the centre of none, and a way would be planned straight through the
        // closed door.
        let reach = if solid.panel { VOXEL_M / 2.0 } else { 0.0 };
        let (Some((ia, ib)), Some((ja, jb))) = (
            column_range(xlo - reach, xhi + reach, grid.origin_x, size),
            column_range(zlo - reach, zhi + reach, grid.origin_z, size),
        ) else {
            continue;
        };
        for j in ja..=jb {
            let z = grid.column_z(j);
            for i in ia..=ib {
                let x = grid.column_x(i);
                if !solid.footprint.contains(x, z)
                    && !(solid.panel && solid.footprint.meets_square(x, z, VOXEL_M / 2.0))
                {
                    continue;
                }
                let Some(col) = u32::try_from(j as usize * size as usize + i as usize).ok() else {
                    continue;
                };
                let (bottom, top, standable) = match slope {
                    // The triangle's height at the column's centre, and a span under it as
                    // thick as a flat triangle's: nothing walks under a ramp that leaves the
                    // agent no room, and the ground under one high enough is walked on.
                    Some(slope) => {
                        let top = quantise_mm(slope.height_at(x, z, solid.bottom, solid.top))
                            .map_or(top, |h| h.clamp(bottom, top));
                        (top.saturating_sub(slope_span), top, true)
                    }
                    None => (bottom, top, solid.standable),
                };
                spans.push(Span {
                    col,
                    bottom,
                    top,
                    standable,
                });
            }
        }
    }
    spans.sort_unstable();
    let span_count = spans.len();

    // 3. The surfaces: the ground and the standable tops with room above and wadeable water,
    //    and for a swimmer the surface it floats on where the water over the bed is too deep
    //    to wade.
    let mut cells: Vec<Surface> = Vec::new();
    let mut col_start: Vec<u32> = Vec::with_capacity(columns.saturating_add(1));
    let mut col_of: Vec<u32> = Vec::new();
    let mut span_at = 0usize;
    let mut tops: Vec<i32> = Vec::new();
    let mut ordered: Vec<(i32, bool)> = Vec::new();
    let column_count = u32::try_from(columns).unwrap_or(u32::MAX);
    for col in 0..column_count {
        col_start.push(cells.len() as u32);
        let col_usize = col as usize;
        let (h_ground, water) = (
            ground.get(col_usize).copied().unwrap_or(NO_HEIGHT),
            level.get(col_usize).copied().unwrap_or(NO_HEIGHT),
        );
        while spans.get(span_at).is_some_and(|s| s.col < col) {
            span_at += 1;
        }
        let start = span_at;
        while spans.get(span_at).is_some_and(|s| s.col == col) {
            span_at += 1;
        }
        let end = span_at;
        tops.clear();
        for s in spans.get(start..end).into_iter().flatten() {
            if s.standable {
                tops.push(s.top);
            }
        }
        // A top at or below the ground is inside the terrain: no surface to stand on.
        tops.retain(|&t| h_ground == NO_HEIGHT || t > h_ground);
        tops.sort_unstable();
        let mut next = start;
        // The surfaces to try, from the lowest: the ground, the tops, and for a swimmer in
        // water over the bed too deep to wade, the level it floats at ([`float_level`]), put
        // in by its height. The first two rise already (a top at or below the ground is
        // dropped above); the float level goes after any surface as high as it, which is
        // stood on there (a submerged top at the float level is waded on, not swum over).
        ordered.clear();
        ordered.push((h_ground, false));
        ordered.extend(tops.iter().map(|&t| (t, false)));
        if let Some(h) = float_level(
            float,
            bed.get(col_usize).copied().unwrap_or(NO_HEIGHT),
            water,
            depth,
        ) && !ordered.iter().any(|&(t, _)| t == h)
        {
            let at = ordered.partition_point(|&(t, _)| t <= h);
            ordered.insert(at, (h, true));
        }
        let candidates = ordered.iter().copied();
        let mut k = 0u16;
        for (h, swim) in candidates {
            if h == NO_HEIGHT {
                continue;
            }
            // The lowest span not buried under this surface: one that ends at or below it
            // lies inside the ground (or under a top) and is no obstacle. One that crosses the
            // surface, as a wall with its base a little under the ground, counts from where it
            // starts: the ground under it has no room, as under a wall standing on the ground
            // (the simulation holds a character back with either).
            while let Some(s) = spans.get(next)
                && i64::from(s.top) <= i64::from(h)
            {
                next += 1;
            }
            // Only this column's spans count (the next column's may already follow).
            let room = next >= end
                || spans
                    .get(next)
                    .is_none_or(|s| i64::from(s.bottom) - i64::from(h) >= height);
            // Ground and tops are stood on when the water over them is wadeable; the float level
            // is swum on whatever its depth.
            let dry = swim || water == NO_HEIGHT || i64::from(water) - i64::from(h) <= depth;
            if room && dry {
                cells.push(Surface { h, k, swim });
                col_of.push(col);
                k += 1;
            }
        }
    }
    col_start.push(cells.len() as u32);
    drop(ground);
    drop(bed);
    drop(level);
    let surface_count = cells.len();

    let coords = |idx: usize| -> Option<(i64, i64)> {
        let col = col_of.get(idx).copied()?;
        Some((i64::from(col % size), i64::from(col / size)))
    };
    let step = |i: i64, j: i64| -> Option<u32> {
        (i >= 0 && j >= 0 && (i as u32) < size && (j as u32) < size)
            .then(|| j as u32 * size + i as u32)
    };
    // The surfaces of the column a step away that this surface can step to.
    let compatibles = |a: usize, ncol: u32| compatibles(&cells, &col_start, a, ncol, climb, float);
    // The one it stands on after it steps there: the first of them.
    let step_on = |a: usize, ncol: u32| compatibles(a, ncol).next();

    // 4. The distance field in half voxels: 1 next to a column the surface cannot step to,
    //    two more per step. A surface closer than the agent's radius is dropped.
    let mut dist = vec![NO_DIST; cells.len()];
    let mut queue: VecDeque<usize> = VecDeque::new();
    for idx in 0..cells.len() {
        let Some((i, j)) = coords(idx) else {
            continue;
        };
        // A surface beside what it cannot step to, also diagonally: the corner of a wall
        // is as much in the agent's way as its side.
        let boundary = CROSS.iter().chain(DIAGONAL.iter()).any(|&(di, dj)| {
            step(i + di, j + dj).is_none_or(|ncol| compatibles(idx, ncol).next().is_none())
        });
        if boundary && let Some(slot) = dist.get_mut(idx) {
            *slot = 1;
            queue.push_back(idx);
        }
    }
    let reach = key
        .erode_need
        .saturating_add(4)
        .min(u32::from(u16::MAX) - 2);
    while let Some(idx) = queue.pop_front() {
        let d = u32::from(dist.get(idx).copied().unwrap_or(NO_DIST));
        if d + 2 > reach {
            continue;
        }
        let Some((i, j)) = coords(idx) else {
            continue;
        };
        for &(di, dj) in CROSS.iter().chain(DIAGONAL.iter()) {
            let Some(ncol) = step(i + di, j + dj) else {
                continue;
            };
            for other in compatibles(idx, ncol) {
                if dist.get(other).copied() == Some(NO_DIST)
                    && let Some(slot) = dist.get_mut(other)
                {
                    *slot = (d + 2) as u16;
                    queue.push_back(other);
                }
            }
        }
    }
    // What the field did not reach is farther from every edge than it was asked to count.
    let walkable: Vec<bool> = dist
        .iter()
        .map(|&d| d == NO_DIST || u32::from(d) >= key.erode_need)
        .collect();
    drop(dist);

    // 5. The regions: four neighbours whose heights differ by at most the climb.
    let mut region = vec![NO_LABEL; cells.len()];
    let mut labels = 0u32;
    let mut stack: Vec<usize> = Vec::new();
    for idx in 0..cells.len() {
        if !walkable.get(idx).copied().unwrap_or(false) || region.get(idx) != Some(&NO_LABEL) {
            continue;
        }
        let Some(label) = labels.checked_add(1) else {
            return Err(NavError::OutOfRange("the regions of a tile".into()));
        };
        labels = label;
        if let Some(slot) = region.get_mut(idx) {
            *slot = label - 1;
        }
        stack.push(idx);
        while let Some(c) = stack.pop() {
            let Some((i, j)) = coords(c) else {
                continue;
            };
            for &(di, dj) in CROSS.iter() {
                let Some(ncol) = step(i + di, j + dj) else {
                    continue;
                };
                for other in compatibles(c, ncol) {
                    if walkable.get(other).copied().unwrap_or(false)
                        && region.get(other) == Some(&NO_LABEL)
                        && let Some(slot) = region.get_mut(other)
                    {
                        *slot = label - 1;
                        stack.push(other);
                    }
                }
            }
        }
    }

    // 6. Inside the tile: the regions with enough ground, numbered as the scan meets them.
    let pad = grid.pad;
    let inside_of = |idx: usize| -> Option<(u32, u32)> {
        let (ci, cj) = coords(idx)?;
        let inside = i64::from(pad);
        (ci >= inside && cj >= inside).then_some(((ci - inside) as u32, (cj - inside) as u32))
    };
    let mut inside = vec![0u32; labels as usize];
    for idx in 0..cells.len() {
        let (Some((ci, cj)), Some(walk)) = (inside_of(idx), walkable.get(idx).copied()) else {
            continue;
        };
        let r = region.get(idx).copied().unwrap_or(NO_LABEL);
        if walk
            && ci < n
            && cj < n
            && r != NO_LABEL
            && let Some(count) = inside.get_mut(r as usize)
        {
            *count = count.saturating_add(1);
        }
    }
    let min_cells = min_region_cells();
    let mut number: Vec<u32> = vec![NO_LABEL; labels as usize];
    let mut kept = 0u32;
    let mut out = Vec::new();
    // Which column of the padded raster became which kept cell, for the drops.
    let mut kept_of: Vec<Option<usize>> = vec![None; cells.len()];
    for idx in 0..cells.len() {
        let (Some((ci, cj)), true) = (inside_of(idx), walkable.get(idx).copied().unwrap_or(false))
        else {
            continue;
        };
        if ci >= n || cj >= n {
            continue;
        }
        let r = region.get(idx).copied().unwrap_or(NO_LABEL);
        if r == NO_LABEL || inside.get(r as usize).copied().unwrap_or(0) < min_cells {
            continue;
        }
        let Some(slot) = number.get_mut(r as usize) else {
            continue;
        };
        if *slot == NO_LABEL {
            kept = kept.saturating_add(1);
            *slot = kept - 1;
        }
        let value = *slot;
        let cell = cells.get(idx).copied().unwrap_or(Surface {
            h: NO_HEIGHT,
            k: 0,
            swim: false,
        });
        if let Some(place) = kept_of.get_mut(idx) {
            *place = Some(out.len());
        }
        out.push(Cell {
            i: ci,
            j: cj,
            h: cell.h,
            k: cell.k,
            region: value,
            swim: cell.swim,
        });
    }

    // 7. The jumps down at the tile's ledges.
    let drops = find_drops(
        key.drop_mm,
        climb,
        grid.pad,
        &cells,
        &col_start,
        &walkable,
        &coords,
        &step,
        &step_on,
        &kept_of,
    );
    Ok(Raster {
        n,
        cells: out,
        regions: kept,
        spans: span_count,
        surfaces: surface_count,
        drops,
    })
}

#[allow(clippy::too_many_arguments)]
fn find_drops(
    drop_mm: u32,
    climb: i64,
    pad: u32,
    cells: &[Surface],
    col_start: &[u32],
    walkable: &[bool],
    coords: &dyn Fn(usize) -> Option<(i64, i64)>,
    step: &dyn Fn(i64, i64) -> Option<u32>,
    steps_to: &dyn Fn(usize, u32) -> Option<usize>,
    kept_of: &[Option<usize>],
) -> Vec<DropCell> {
    let mut out = Vec::new();
    if drop_mm == 0 {
        return out;
    }
    let drop = i64::from(drop_mm);
    let reach = DROP_REACH_VOXELS;
    let range = |col: u32| -> std::ops::Range<usize> {
        let from = col_start.get(col as usize).copied().unwrap_or(0) as usize;
        let to = col_start.get(col as usize + 1).copied().unwrap_or(0) as usize;
        from..to
    };
    let band =
        |h: i32, other: i32| climb < h as i64 - other as i64 && h as i64 - other as i64 <= drop;
    for (idx, kept) in kept_of.iter().enumerate() {
        let Some(&from) = kept.as_ref() else {
            continue;
        };
        if cells.get(idx).is_none() {
            continue;
        }
        let Some((ci, cj)) = coords(idx) else {
            continue;
        };
        for &(di, dj) in CROSS.iter() {
            // The edge of the ledge: the first column out that is not a step from the
            // surface the walk stands on after the columns before it. Each is a step from
            // the one before, as a walk to the edge is: a slope rises column by column and
            // is no ledge however far it has risen from `from`. Measured from `from` alone,
            // four columns up a ramp of 20 degrees were more than a climb above it, and the
            // ground under the ramp's top, where there is room, a landing through the ramp:
            // a drop no character could take (2026-12-21).
            let mut k = 1;
            let mut on = idx;
            let mut edge = None;
            while k <= reach {
                let Some(col) = step(ci + k * di, cj + k * dj) else {
                    break;
                };
                match steps_to(on, col) {
                    Some(next) => on = next,
                    None => {
                        edge = Some(col);
                        break;
                    }
                }
                k += 1;
            }

            // No ledge within reach, or nothing to land on beside it: the drop is measured
            // from where the walk stands at the edge.
            let Some(ncol) = edge else {
                continue;
            };
            let Some(at) = cells.get(on).map(|c| c.h) else {
                continue;
            };
            let lower = range(ncol).any(|b| cells.get(b).is_some_and(|c| band(at, c.h)));
            if !lower {
                continue;
            }
            for m in k..k.saturating_add(reach) {
                let Some(col) = step(ci + m * di, cj + m * dj) else {
                    break;
                };
                // The highest walkable surface of the column in the band.
                let mut landed: Option<(usize, i32)> = None;
                for b in range(col) {
                    if walkable.get(b).copied().unwrap_or(false)
                        && let Some(c) = cells.get(b)
                        && band(at, c.h)
                    {
                        landed = Some((b, c.h));
                    }
                }
                if let Some((b, to_h)) = landed {
                    out.push(DropCell {
                        from,
                        to: (ci + m * di - i64::from(pad), cj + m * dj - i64::from(pad)),
                        to_h,
                        to_cell: kept_of.get(b).copied().flatten(),
                    });
                    break;
                }
            }
        }
    }
    out
}

/// The surfaces of the column `ncol` whose height is within `climb` of that of the surface
/// `a` of `cells`, in the column's order.
fn compatibles<'a>(
    cells: &'a [Surface],
    col_start: &'a [u32],
    a: usize,
    ncol: u32,
    climb: i64,
    float: i64,
) -> impl Iterator<Item = usize> + 'a {
    let from = col_start.get(ncol as usize).copied().unwrap_or(0) as usize;
    let to = col_start.get(ncol as usize + 1).copied().unwrap_or(0) as usize;
    let (h, swim) = cells.get(a).map_or((NO_HEIGHT, false), |c| (c.h, c.swim));
    (from..to).filter(move |&b| {
        cells
            .get(b)
            .is_some_and(|c| steppable(h, swim, c.h, c.swim, climb, float))
    })
}

/// Where an agent that hangs `float` millimetres under the surface floats in the column, in
/// millimetres: the water level less that depth, when there is a bed (`under`), water over it
/// (`water`), and more of it than the agent wades (`depth`). `None` on dry or wadeable ground,
/// and for an agent that does not swim (`float` 0).
fn float_level(float: i64, under: i32, water: i32, depth: i64) -> Option<i32> {
    (float > 0
        && under != NO_HEIGHT
        && water != NO_HEIGHT
        && i64::from(water) - i64::from(under) > depth)
        .then(|| i32::try_from(i64::from(water) - float).ok())
        .flatten()
}

/// Fewest walkable columns a region keeps inside a tile ([`crate::MIN_REGION_M2`] of ground).
fn min_region_cells() -> u32 {
    let cells = crate::MIN_REGION_M2 / (VOXEL_M * VOXEL_M);
    cells.round().clamp(1.0, 1.0e6) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Agent;
    use gamecraft_world::{
        Component, EntityDraft, Shape, ShapeKind, Terrain, TerrainSource, World,
    };

    fn flat(size_m: f64) -> (World, HeightField) {
        let mut world = World::new("raster", 1);
        world.terrain = Some(Terrain::new(
            size_m,
            1.0,
            TerrainSource::Flat { height_m: 0.0 },
        ));
        let field = world.terrain.clone().unwrap().build().unwrap();
        (world, field)
    }

    fn input<'a>(
        world: &'a World,
        field: &'a HeightField,
        tile: [i64; 2],
        ids: &'a [EntityId],
    ) -> TileInput<'a> {
        TileInput {
            tile,
            n: 128,
            key: Agent::new().key().unwrap(),
            world,
            heights: Some(field),
            candidates: ids,
            water: &[],
            links: &[],
            doors: &[],
        }
    }

    #[test]
    fn a_flat_world_is_walkable_wherever_there_is_ground() {
        let (world, field) = flat(40.0);
        let ids: Vec<EntityId> = Vec::new();
        for tile in [[0, 0], [0, -1], [-1, 0], [-1, -1]] {
            let input = input(&world, &field, tile, &ids);
            let raster = rasterise(&input, &[]).unwrap();
            // 80 voxels of ground on each axis, less the two edge rows within the agent's
            // reach of the drop at the rim of the terrain: 79 by 79 columns.
            assert_eq!(raster.cells.len(), 6241, "{tile:?}");
            assert_eq!(raster.surfaces, 7056, "{tile:?}");
            assert_eq!(raster.regions, 1, "{tile:?}");
        }
        // A solid box takes the ground under it, and only there: the columns before it in
        // the raster's order keep theirs.
        let mut world = world;
        world
            .add_entity(EntityDraft {
                position: [0.0, 0.0, 0.5],
                components: vec![Component::Shape(Shape {
                    kind: ShapeKind::Box,
                    size: [4.0, 0.3, 1.0],
                    solid: true,
                    ..Shape::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap();
        let ids: Vec<EntityId> = world.entities().map(|e| e.id).collect();
        for (tile, ground) in [
            ([0, 0], 5800usize),
            ([0, -1], 6241),
            ([-1, 0], 5800),
            ([-1, -1], 6241),
        ] {
            let input = input(&world, &field, tile, &ids);
            let raster = rasterise(&input, &solids(&input)).unwrap();
            assert!(
                raster.cells.len() >= ground,
                "{tile:?}: {}",
                raster.cells.len()
            );
            assert_eq!(raster.spans, 48, "{tile:?}: {}", raster.spans);
        }
    }

    #[test]
    fn a_solid_sunk_into_the_ground_blocks_like_one_standing_on_it() {
        let (_, field) = flat(40.0);
        let raster_of = |y: f64, size: [f64; 3]| {
            let mut world = World::new("raster", 1);
            world
                .add_entity(EntityDraft {
                    position: [8.0, y, 8.0],
                    components: vec![Component::Shape(Shape {
                        kind: ShapeKind::Box,
                        size,
                        solid: true,
                        ..Shape::default()
                    })],
                    ..EntityDraft::default()
                })
                .unwrap();
            let ids: Vec<EntityId> = world.entities().map(|e| e.id).collect();
            let input = input(&world, &field, [0, 0], &ids);
            rasterise(&input, &solids(&input)).unwrap()
        };
        // A wall 3 m tall, too thin to stand on: standing on the ground, and with its base
        // 5 cm under the ground (a wall laid out along a slope, at its upper end). In both the
        // ground under it has no room, and the columns one can walk are the same. Found on a
        // large map (2026-11-29): the sunk wall gave the ground under it room, so the way was
        // planned through it and the character, held back by the solid, stood still for good.
        let standing = raster_of(0.0, [4.0, 3.0, 0.4]);
        let sunk = raster_of(-0.05, [4.0, 3.05, 0.4]);
        // 16 columns along x, 2 along z: the tile's padded raster holds the whole wall.
        assert_eq!(standing.spans, 32, "{}", standing.spans);
        // Nobody walks the wall's columns: not the ground under it, nor its thin top. A cell's
        // column is 0.25 m from the tile's edge, its centre 0.125 m on: x from 6 to 10 is
        // columns 24 to 39, z from 7.8 to 8.2 rows 31 and 32.
        let in_wall = |c: &Cell| (24..=39).contains(&c.i) && (31..=32).contains(&c.j);
        assert!(
            standing.cells.iter().all(|c| !in_wall(c)),
            "{} walkable columns in the wall",
            standing.cells.iter().filter(|c| in_wall(c)).count()
        );
        assert!(standing.regions == 1, "{}", standing.regions);
        assert_eq!(
            (sunk.spans, sunk.surfaces, sunk.regions, sunk.cells.len()),
            (
                standing.spans,
                standing.surfaces,
                standing.regions,
                standing.cells.len()
            ),
            "a wall sunk into the ground is still a wall (spans, surfaces, regions, cells)"
        );
        assert_eq!(sunk.cells, standing.cells, "the same columns one can walk");
        // A kerb 30 cm high, a step onto: its top is the surface to stand on and the ground
        // under it is not. Sunk 5 cm, with 5 cm more to stand on, it is the same step.
        let kerb = raster_of(0.0, [4.0, 0.3, 4.0]);
        let kerb_sunk = raster_of(-0.05, [4.0, 0.35, 4.0]);
        assert!(
            kerb.cells.iter().any(|c| c.h == 300),
            "the kerb's top is walked on: {} cells of 300 mm",
            kerb.cells.iter().filter(|c| c.h == 300).count()
        );
        assert_eq!(
            (
                kerb_sunk.spans,
                kerb_sunk.surfaces,
                kerb_sunk.regions,
                kerb_sunk.cells.len()
            ),
            (kerb.spans, kerb.surfaces, kerb.regions, kerb.cells.len()),
            "a kerb sunk into the ground is still a step (spans, surfaces, regions, cells)"
        );
        assert_eq!(
            kerb_sunk.cells, kerb.cells,
            "the same columns one can step on"
        );
    }
}
