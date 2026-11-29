//! The polygons of one tile and how they meet: each region of the raster cut into rectangles,
//! the rectangles linked by portals along the lines they share, the edges on the tile's border
//! kept for the tiles beside it, and the tile's bytes.
//!
//! A rectangle is a maximal run of columns of one region and one layer, merged over the rows
//! where the run is the same; it keeps the height of every column, so a point's height inside
//! it is read from its own columns. Rectangles cut no corner: a path over them stays inside
//! what the raster found walkable.
//!
//! A **vertical** portal lies on a line of x and runs along z, between a rectangle west of
//! the line and one east of it; a **horizontal** portal lies on a line of z and runs along x.

use crate::raster::{Cell, Raster, TileInput, rasterise};
use crate::{AgentKey, FIXED, VOXEL_M};
use gamecraft_math::StateHasher;

/// The west border of a tile.
pub const WEST: usize = 0;
/// The east border of a tile.
pub const EAST: usize = 1;
/// The north border of a tile.
pub const NORTH: usize = 2;
/// The south border of a tile.
pub const SOUTH: usize = 3;

/// The border across from `side`.
pub fn opposite(side: usize) -> usize {
    match side {
        WEST => EAST,
        EAST => WEST,
        NORTH => SOUTH,
        _ => NORTH,
    }
}

/// A point of the ground plane in fixed voxels with a height in millimetres.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    /// x, fixed voxels.
    pub x: i64,
    /// z, fixed voxels.
    pub z: i64,
    /// y, millimetres.
    pub h: i32,
}

impl Point {
    /// The origin.
    pub const ZERO: Point = Point { x: 0, z: 0, h: 0 };

    /// In metres: `[x, y, z]`.
    pub fn metres(self) -> [f64; 3] {
        [
            self.x as f64 / FIXED as f64 * VOXEL_M,
            f64::from(self.h) / 1000.0,
            self.z as f64 / FIXED as f64 * VOXEL_M,
        ]
    }

    /// Metres on the ground plane: `[x, z]`.
    pub fn ground(self) -> [f64; 2] {
        [
            self.x as f64 / FIXED as f64 * VOXEL_M,
            self.z as f64 / FIXED as f64 * VOXEL_M,
        ]
    }
}

/// One polygon: a rectangle of columns, from column `c0` to `c1` and row `r0` to `r1` of the
/// tile (all inclusive), with the height of every column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rect {
    /// The first column.
    pub c0: u32,
    /// The first row.
    pub r0: u32,
    /// The last column.
    pub c1: u32,
    /// The last row.
    pub r1: u32,
    /// The region it belongs to.
    pub region: u32,
    /// The layer: which surface of its columns.
    pub k: u16,
    /// The height in millimetres of every column, row by row from `r0`, in each row from
    /// `c0`.
    pub heights: Vec<i32>,
    /// The links to the rectangles beside it, into [`TileMesh::links`].
    pub links: Vec<u32>,
}

impl Rect {
    /// Columns along x.
    pub fn width(&self) -> u32 {
        self.c1.saturating_add(1).saturating_sub(self.c0)
    }

    /// Rows along z.
    pub fn rows(&self) -> u32 {
        self.r1.saturating_add(1).saturating_sub(self.r0)
    }

    /// The height of the column (`c`, `r`) of the tile, `None` outside the rectangle.
    pub fn height(&self, c: u32, r: u32) -> Option<i32> {
        if c < self.c0 || c > self.c1 || r < self.r0 || r > self.r1 {
            return None;
        }
        let index = usize::try_from((r - self.r0) * self.width() + (c - self.c0)).ok()?;
        self.heights.get(index).copied()
    }
}

/// A portal between two polygons: the part from `lo` to `hi` (in voxels of the world) along
/// the line they share, `[(x, z), (x, z)]` in fixed voxels, each end with its height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Portal {
    /// One end.
    pub p: Point,
    /// The other end.
    pub q: Point,
}

impl Portal {
    /// The ends as points of the ground plane.
    pub fn ends(&self) -> [(i64, i64); 2] {
        [(self.p.x, self.p.z), (self.q.x, self.q.z)]
    }
}

/// A portal inside a tile: the part `lo` to `hi` (in voxels of the world, along the border
/// line) that the rectangles `a` and `b` share. A vertical portal lies on a line of x
/// (`line`) and runs along z; a horizontal one on a line of z, along x.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Link {
    /// One of the two rectangles (the lower index).
    pub a: u32,
    /// The other.
    pub b: u32,
    /// On a line of x (`true`) or of z (`false`).
    pub vertical: bool,
    /// The x of a vertical portal, the z of a horizontal one, in voxels of the world.
    pub line: i64,
    /// Where the portal starts along its line (z, or x), in voxels of the world.
    pub lo: i64,
    /// Where it ends.
    pub hi: i64,
}

impl Link {
    /// The ends of the portal in fixed voxels: `[(x, z), (x, z)]`. A vertical portal lies on
    /// the line between the centres of the two columns it joins, and runs from the centre of
    /// its first row to that of its last; a horizontal one the same, turned.
    pub fn ends(&self) -> [(i64, i64); 2] {
        let (line, lo, hi) = (
            self.line * FIXED,
            self.lo * FIXED + FIXED / 2,
            self.hi * FIXED - FIXED / 2,
        );
        if self.vertical {
            [(line, lo), (line, hi)]
        } else {
            [(lo, line), (hi, line)]
        }
    }
}

/// An edge of a rectangle on the border of its tile: the part from `lo` to `hi` (in voxels of
/// the world) along that border. Ordered by where it starts, then where it ends, then its
/// rectangle: a border is listed by place, as the sweep that pairs it with the border across
/// moves forward over both (a list by rectangle skipped pairs: found on a large map,
/// 2026-11-29).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct BorderEdge {
    /// Where the edge starts along the border.
    pub lo: i64,
    /// Where it ends.
    pub hi: i64,
    /// The rectangle.
    pub rect: u32,
}

/// The mesh of one tile for one agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TileMesh {
    /// The tile.
    pub tile: [i64; 2],
    /// Voxels along the side.
    pub n: u32,
    /// The agent.
    pub key: AgentKey,
    /// The epoch of the cache when it was built (stale when the cache moved on).
    pub epoch: u64,
    /// The polygons, rows from north to south, in each row from west to east.
    pub rects: Vec<Rect>,
    /// The portals between them, by line, then position.
    pub links: Vec<Link>,
    /// The edges on each border of the tile ([`WEST`], [`EAST`], [`NORTH`], [`SOUTH`]), by
    /// place on the border, then by rectangle.
    pub border: [Vec<BorderEdge>; 4],
    /// The walkable columns of the tile.
    pub cells: u32,
    /// The regions of the tile.
    pub regions: u32,
    /// The spans the solids gave in the padded raster.
    pub spans: usize,
    /// The surfaces with room to stand before the erosion.
    pub surfaces: usize,
    /// How long the tile took to build, microseconds; 0 when nobody timed it. Not part of the
    /// bytes or the hash.
    pub micros: u64,
}

/// A run of columns in one row: a rectangle being grown, or one of the row above.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Run {
    c0: u32,
    c1: u32,
    region: u32,
    k: u16,
    rect: u32,
}

impl TileMesh {
    /// A tile with nothing in it.
    pub fn empty(tile: [i64; 2], n: u32, key: AgentKey) -> TileMesh {
        TileMesh {
            tile,
            n,
            key,
            epoch: 0,
            rects: Vec::new(),
            links: Vec::new(),
            border: [Vec::new(), Vec::new(), Vec::new(), Vec::new()],
            cells: 0,
            regions: 0,
            spans: 0,
            surfaces: 0,
            micros: 0,
        }
    }

    /// Builds the tile of `input`: rasterised, cut into rectangles, linked.
    pub fn build(input: &TileInput<'_>) -> Result<TileMesh, crate::NavError> {
        let solids = crate::raster::solids(input);
        let raster = rasterise(input, &solids)?;
        Ok(TileMesh::from_raster(
            input.tile, input.n, input.key, &raster,
        ))
    }

    /// The tile of a raster: its columns cut into rectangles, the rectangles linked.
    pub fn from_raster(tile: [i64; 2], n: u32, key: AgentKey, raster: &Raster) -> TileMesh {
        let mut rects = cut_rectangles(&raster.cells);
        let links = link_rectangles(tile, n, &rects);
        for (index, link) in links.iter().enumerate() {
            let Some(index) = u32::try_from(index).ok() else {
                break;
            };
            for side in [link.a, link.b] {
                if let Some(list) = usize::try_from(side).ok().and_then(|r| rects.get_mut(r)) {
                    list.links.push(index);
                }
            }
        }
        let border = border_edges(tile, n, &rects);
        TileMesh {
            tile,
            n,
            key,
            epoch: 0,
            rects,
            links,
            border,
            cells: u32::try_from(raster.cells.len()).unwrap_or(u32::MAX),
            regions: raster.regions,
            spans: raster.spans,
            surfaces: raster.surfaces,
            micros: 0,
        }
    }

    /// Whether the tile has no polygon.
    pub fn is_empty(&self) -> bool {
        self.rects.is_empty()
    }

    /// How many polygons (rectangles) and corners the tile has.
    pub fn counts(&self) -> (usize, usize) {
        (self.rects.len(), self.rects.len().saturating_mul(4))
    }

    /// The voxel of the world of the tile's column `i` (0 is the west edge).
    pub fn voxel_x(&self, i: i64) -> i64 {
        self.tile[0]
            .saturating_mul(i64::from(self.n))
            .saturating_add(i)
    }

    /// The voxel of the world of the tile's row `j` (0 is the north edge).
    pub fn voxel_z(&self, j: i64) -> i64 {
        self.tile[1]
            .saturating_mul(i64::from(self.n))
            .saturating_add(j)
    }

    /// The square of the tile in fixed voxels: `[x0, z0, x1, z1]`.
    pub fn bounds(&self) -> [i64; 4] {
        let (x0, z0) = (self.voxel_x(0), self.voxel_z(0));
        [
            x0 * FIXED,
            z0 * FIXED,
            (x0 + i64::from(self.n)) * FIXED,
            (z0 + i64::from(self.n)) * FIXED,
        ]
    }

    /// The square of a rectangle in fixed voxels: `[x0, z0, x1, z1]`, from the centre of its
    /// first column to the centre of its last. A polygon ends half a voxel inside its columns,
    /// where the erosion was counted: a point on its edge is as far from what is not walkable
    /// as the columns it was made of.
    pub fn rect_bounds(&self, rect: &Rect) -> [i64; 4] {
        let half = FIXED / 2;
        [
            self.voxel_x(i64::from(rect.c0)) * FIXED + half,
            self.voxel_z(i64::from(rect.r0)) * FIXED + half,
            self.voxel_x(i64::from(rect.c1)) * FIXED + half,
            self.voxel_z(i64::from(rect.r1)) * FIXED + half,
        ]
    }

    /// Whether the point (`x`, `z`), in fixed voxels, lies in the rectangle, its edges
    /// included (two rectangles of one layer never share an edge: a voxel lies between them).
    pub fn contains(&self, rect: &Rect, x: i64, z: i64) -> bool {
        let [x0, z0, x1, z1] = self.rect_bounds(rect);
        x >= x0 && x <= x1 && z >= z0 && z <= z1
    }

    /// The height of the surface at (`x`, `z`) in fixed voxels inside or on the edge of
    /// `rect`: the heights of the four columns around the point, interpolated between their
    /// centres (the point clamped into the rectangle), in millimetres.
    pub fn height_at(&self, rect: &Rect, x: i64, z: i64) -> Option<i32> {
        let [x0, z0, _x1, _z1] = self.rect_bounds(rect);
        let (w, h) = (rect.width(), rect.rows());
        if w == 0 || h == 0 {
            return None;
        }
        let p = (x - x0).clamp(0, i64::from(w - 1) * FIXED);
        let q = (z - z0).clamp(0, i64::from(h - 1) * FIXED);
        let (i0, tu) = (p / FIXED, p % FIXED);
        let (j0, tv) = (q / FIXED, q % FIXED);
        let (ci, cj) = (i0 as u32, j0 as u32);
        let (i1, j1) = (ci.min(w - 1), cj.min(h - 1));
        let at = |c: u32, r: u32| -> Option<i64> {
            Some(i64::from(rect.height(rect.c0 + c, rect.r0 + r)?))
        };
        let (h00, h10, h01, h11) = (at(ci, cj)?, at(i1, cj)?, at(ci, j1)?, at(i1, j1)?);
        let f = FIXED;
        let top = h00 * (f - tu) + h10 * tu;
        let bottom = h01 * (f - tu) + h11 * tu;
        // FIXED squared; a negative sum rounds away from zero like the heights came in.
        let sum = top * (f - tv) + bottom * tv;
        let scale = f * f;
        Some(i32::try_from(sum.div_euclid(scale)).unwrap_or(i32::MAX))
    }

    /// The portal of a link of this tile: its two ends with their heights, the height at each
    /// end the higher of what the two rectangles have in the columns beside it.
    pub fn portal(&self, link: &Link) -> Option<Portal> {
        let a = self.rects.get(link.a as usize)?;
        let b = self.rects.get(link.b as usize)?;
        // Which rectangle lies before the line: `a` when its far side is the line.
        let (west, east, north, south) = if link.vertical {
            let line = i64::from(a.c1) + 1 == link.line - self.voxel_x(0);
            let (w, e) = if line { (a, b) } else { (b, a) };
            (Some(w), Some(e), None, None)
        } else {
            let line = i64::from(a.r1) + 1 == link.line - self.voxel_z(0);
            let (n, s) = if line { (a, b) } else { (b, a) };
            (None, None, Some(n), Some(s))
        };
        let first = if link.vertical {
            u32::try_from(link.lo - self.voxel_z(0)).ok()
        } else {
            u32::try_from(link.lo - self.voxel_x(0)).ok()
        }?;
        let last = if link.vertical {
            u32::try_from(link.hi - 1 - self.voxel_z(0)).ok()
        } else {
            u32::try_from(link.hi - 1 - self.voxel_x(0)).ok()
        }?;
        let pair = |along: u32| -> Option<(i32, i32)> {
            if link.vertical {
                Some((
                    west?.height(west?.c1, along)?,
                    east?.height(east?.c0, along)?,
                ))
            } else {
                Some((
                    north?.height(along, north?.r1)?,
                    south?.height(along, south?.r0)?,
                ))
            }
        };
        let (h0, h1) = pair(first)?;
        let (h2, h3) = pair(last)?;
        let ends = link.ends();
        Some(Portal {
            p: Point {
                x: ends[0].0,
                z: ends[0].1,
                h: h0.max(h1),
            },
            q: Point {
                x: ends[1].0,
                z: ends[1].1,
                h: h2.max(h3),
            },
        })
    }

    /// The bytes of the tile: one layout for the same tile, whatever built it.
    pub fn bytes(&self) -> Vec<u8> {
        fn u32s(out: &mut Vec<u8>, v: u32) {
            out.extend_from_slice(&v.to_le_bytes());
        }
        fn i64s(out: &mut Vec<u8>, v: i64) {
            out.extend_from_slice(&v.to_le_bytes());
        }
        let mut out = Vec::new();
        out.extend_from_slice(b"GCNAV01\0");
        i64s(&mut out, self.tile[0]);
        i64s(&mut out, self.tile[1]);
        u32s(&mut out, self.n);
        u32s(&mut out, self.key.erode_need);
        u32s(&mut out, self.key.height_mm);
        u32s(&mut out, self.key.climb_mm);
        u32s(&mut out, self.key.cos_q);
        u32s(&mut out, self.key.depth_mm);
        u32s(&mut out, self.cells);
        u32s(&mut out, self.regions);
        u32s(&mut out, u32::try_from(self.spans).unwrap_or(u32::MAX));
        u32s(&mut out, u32::try_from(self.surfaces).unwrap_or(u32::MAX));
        u32s(&mut out, self.rects.len() as u32);
        for rect in &self.rects {
            u32s(&mut out, rect.c0);
            u32s(&mut out, rect.r0);
            u32s(&mut out, rect.c1);
            u32s(&mut out, rect.r1);
            u32s(&mut out, rect.region);
            u32s(&mut out, u32::from(rect.k));
            u32s(&mut out, rect.heights.len() as u32);
            for &h in &rect.heights {
                out.extend_from_slice(&h.to_le_bytes());
            }
        }
        u32s(&mut out, self.links.len() as u32);
        for link in &self.links {
            u32s(&mut out, link.a);
            u32s(&mut out, link.b);
            u32s(&mut out, u32::from(link.vertical));
            i64s(&mut out, link.line);
            i64s(&mut out, link.lo);
            i64s(&mut out, link.hi);
        }
        for side in &self.border {
            u32s(&mut out, side.len() as u32);
            for edge in side {
                u32s(&mut out, edge.rect);
                i64s(&mut out, edge.lo);
                i64s(&mut out, edge.hi);
            }
        }
        out
    }

    /// The hash of the tile: the engine's state hash over [`TileMesh::bytes`].
    pub fn hash(&self) -> u64 {
        let mut hasher = StateHasher::new();
        hasher.write_bytes(&self.bytes());
        hasher.finish()
    }
}

/// Cuts the columns of a raster into rectangles: each row's runs of one region and layer,
/// merged over the rows where the run is the same.
fn cut_rectangles(cells: &[Cell]) -> Vec<Rect> {
    let mut rects: Vec<Rect> = Vec::new();
    let mut prev: Vec<Run> = Vec::new();
    let mut row_start = 0usize;
    while row_start < cells.len() {
        let row = cells.get(row_start).map_or(0, |c| c.j);
        let mut row_end = row_start;
        while cells.get(row_end).is_some_and(|c| c.j == row) {
            row_end += 1;
        }
        let mut cur: Vec<Run> = Vec::new();
        let mut at = row_start;
        while at < row_end {
            let first = match cells.get(at) {
                Some(c) => c,
                None => break,
            };
            let mut run_end = at + 1;
            while let (Some(next), Some(last)) = (cells.get(run_end), cells.get(run_end - 1)) {
                if next.k != first.k || next.region != first.region || next.i != last.i + 1 {
                    break;
                }
                run_end += 1;
            }
            let c1 = cells.get(run_end - 1).map_or(first.i, |c| c.i);
            // The run of the row above with the same columns, region and layer.
            let same = prev.iter().find(|r| {
                r.c0 == first.i && r.c1 == c1 && r.region == first.region && r.k == first.k
            });
            let rect = match same {
                Some(above) => above.rect,
                None => {
                    rects.push(Rect {
                        c0: first.i,
                        r0: row,
                        c1,
                        r1: row,
                        region: first.region,
                        k: first.k,
                        heights: Vec::new(),
                        links: Vec::new(),
                    });
                    u32::try_from(rects.len().saturating_sub(1)).unwrap_or(u32::MAX)
                }
            };
            if let Some(rect) = usize::try_from(rect).ok().and_then(|r| rects.get_mut(r)) {
                rect.r1 = row;
                for cell in cells.get(at..run_end).into_iter().flatten() {
                    rect.heights.push(cell.h);
                }
            }
            cur.push(Run {
                c0: first.i,
                c1,
                region: first.region,
                k: first.k,
                rect,
            });
            at = run_end;
        }
        prev = cur;
        row_start = row_end;
    }
    rects
}

/// An edge of a rectangle on a line of the tile, as sorted for the sweep.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Edge {
    line: u32,
    lo: u32,
    hi: u32,
    rect: u32,
    /// The rectangle lies east or south of the line (it is the rectangle's west or north
    /// edge).
    after: bool,
}

/// Links, along every line of the group, the rectangle east (south) of the line with the one
/// west (north) of it where they overlap and belong to the same region.
fn sweep(edges: &[Edge], rects: &[Rect], vertical: bool, out: &mut Vec<Link>) {
    let mut at = 0usize;
    while at < edges.len() {
        let line = edges.get(at).map_or(0, |e| e.line);
        let mut end = at;
        while edges.get(end).is_some_and(|e| e.line == line) {
            end += 1;
        }
        let group = edges.get(at..end).unwrap_or(&[]);
        // Both lists are sorted by where the edge starts; for each edge after the line the
        // ones before it that overlap it follow in order.
        for east in group.iter().filter(|e| e.after) {
            for west in group.iter().filter(|e| !e.after) {
                if west.hi <= east.lo {
                    continue;
                }
                if west.lo >= east.hi {
                    break;
                }
                let (Some(ra), Some(rb)) =
                    (rects.get(west.rect as usize), rects.get(east.rect as usize))
                else {
                    continue;
                };
                if ra.region != rb.region {
                    continue;
                }
                out.push(Link {
                    a: west.rect.min(east.rect),
                    b: west.rect.max(east.rect),
                    vertical,
                    line: i64::from(line),
                    lo: i64::from(west.lo.max(east.lo)),
                    hi: i64::from(west.hi.min(east.hi)),
                });
            }
        }
        at = end;
    }
}

/// The portals between the rectangles of a tile: along every line of the tile, where the run
/// of one region ends and the same region goes on. Lines and ends in voxels of the world.
fn link_rectangles(tile: [i64; 2], n: u32, rects: &[Rect]) -> Vec<Link> {
    let mut lines_of_x: Vec<Edge> = Vec::new();
    let mut lines_of_z: Vec<Edge> = Vec::new();
    for (index, rect) in rects.iter().enumerate() {
        let Some(index) = u32::try_from(index).ok() else {
            break;
        };
        let (rows, cols) = ((rect.r0, rect.r1 + 1), (rect.c0, rect.c1 + 1));
        // Lines of x inside the tile: the rectangle's west edge (it lies east of the line)
        // and its east edge.
        if rect.c0 > 0 {
            lines_of_x.push(Edge {
                line: rect.c0,
                lo: rows.0,
                hi: rows.1,
                rect: index,
                after: true,
            });
        }
        if rect.c1 + 1 < n {
            lines_of_x.push(Edge {
                line: rect.c1 + 1,
                lo: rows.0,
                hi: rows.1,
                rect: index,
                after: false,
            });
        }
        // Lines of z: the north edge and the south edge.
        if rect.r0 > 0 {
            lines_of_z.push(Edge {
                line: rect.r0,
                lo: cols.0,
                hi: cols.1,
                rect: index,
                after: true,
            });
        }
        if rect.r1 + 1 < n {
            lines_of_z.push(Edge {
                line: rect.r1 + 1,
                lo: cols.0,
                hi: cols.1,
                rect: index,
                after: false,
            });
        }
    }
    lines_of_x.sort_unstable();
    lines_of_z.sort_unstable();
    let mut out = Vec::new();
    sweep(&lines_of_x, rects, true, &mut out);
    sweep(&lines_of_z, rects, false, &mut out);
    let (ox, oz) = (
        tile[0].saturating_mul(i64::from(n)),
        tile[1].saturating_mul(i64::from(n)),
    );
    for link in &mut out {
        if link.vertical {
            link.line += ox;
            link.lo += oz;
            link.hi += oz;
        } else {
            link.line += oz;
            link.lo += ox;
            link.hi += ox;
        }
    }
    out
}

/// The edges of the rectangles on the four borders of the tile, by position.
fn border_edges(tile: [i64; 2], n: u32, rects: &[Rect]) -> [Vec<BorderEdge>; 4] {
    let mut out = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    let (ox, oz) = (
        tile[0].saturating_mul(i64::from(n)),
        tile[1].saturating_mul(i64::from(n)),
    );
    for (index, rect) in rects.iter().enumerate() {
        let Some(rect_index) = u32::try_from(index).ok() else {
            break;
        };
        let along = |lo: u32, hi: u32| BorderEdge {
            rect: rect_index,
            lo: oz + i64::from(lo),
            hi: oz + i64::from(hi),
        };
        let across = |lo: u32, hi: u32| BorderEdge {
            rect: rect_index,
            lo: ox + i64::from(lo),
            hi: ox + i64::from(hi),
        };
        if rect.c0 == 0
            && let Some(list) = out.get_mut(WEST)
        {
            list.push(along(rect.r0, rect.r1 + 1));
        }
        if rect.c1 + 1 == n
            && let Some(list) = out.get_mut(EAST)
        {
            list.push(along(rect.r0, rect.r1 + 1));
        }
        if rect.r0 == 0
            && let Some(list) = out.get_mut(NORTH)
        {
            list.push(across(rect.c0, rect.c1 + 1));
        }
        if rect.r1 + 1 == n
            && let Some(list) = out.get_mut(SOUTH)
        {
            list.push(across(rect.c0, rect.c1 + 1));
        }
    }
    for list in &mut out {
        list.sort_unstable();
    }
    out
}
