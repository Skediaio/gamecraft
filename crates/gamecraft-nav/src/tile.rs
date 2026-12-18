//! The polygons of one tile and how they meet: each region of the raster cut into rectangles,
//! the rectangles linked by portals along the lines they share, the edges on the tile's border
//! kept for the tiles beside it, and the tile's bytes.
//!
//! A rectangle is a maximal run of columns of one region and one layer, merged over the rows
//! where the run is the same; it keeps the height of every column, so a point's height inside
//! it is read from its own columns. Rectangles cut no corner: a path over them stays inside
//! what the raster found walkable. A rectangle of swum columns (`swim`: the surface an agent
//! that swims floats on, `docs/design/navigation.md`, *Swimming*) is never merged with one of
//! ground beside it, so a search knows what part of a path is swimming.
//!
//! A **vertical** portal lies on a line of x and runs along z, between a rectangle west of
//! the line and one east of it; a **horizontal** portal lies on a line of z and runs along x.
//!
//! An **off-mesh link** ([`OffLink`]) is a directed edge from a rectangle to the rectangle a
//! jump down, a ladder or a vault lands on (`docs/design/navigation.md`, *Off-mesh links*): the
//! jumps down the raster found at the tile's ledges, and the `nav_link` components of the
//! entities on the tile, each placed on the walkable ground its start lies on and kept with the
//! reason when it cannot be ([`RejectedLink`]). A link's landing may lie in another tile: it is
//! found there when a search asks for it. The tile's bytes cover its links.

use crate::raster::{Cell, Raster, TileInput, rasterise};
use crate::{AgentKey, FIXED, MM_PER_M, Solid, VOXEL_M, quantise_mm, to_fixed};
use gamecraft_math::StateHasher;
use gamecraft_world::{EntityId, LinkKind};

/// How far a `nav_link`'s start and end may lie from anything walkable for the agent, metres:
/// the mesh snaps them onto it, or keeps the link as rejected.
pub const LINK_SNAP_M: f64 = 1.0;
/// How far the height of a link's landing may be from the walkable ground there, metres: a
/// point whose ground is farther than this is not on the mesh.
pub const LINK_LANDING_M: f64 = 1.0;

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
    /// Whether its columns are swum: water deeper than the agent wades, where it floats at
    /// the surface. Only for an agent that swims.
    pub swim: bool,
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

    /// Whether the column `c`, the row `r` of the tile (counted from its west and its north
    /// edge) is one of the rectangle's columns. A rectangle stands for all of its columns: a
    /// point anywhere in one of them is on the rectangle, though its bounds end half a voxel
    /// inside them ([`TileMesh::rect_bounds`]).
    pub fn holds(&self, c: i64, r: i64) -> bool {
        i64::from(self.c0) <= c
            && c <= i64::from(self.c1)
            && i64::from(self.r0) <= r
            && r <= i64::from(self.r1)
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

/// An off-mesh link of a tile: a directed edge from the rectangle `from` to the rectangle a
/// jump down, a ladder or a vault lands on, between two points of the ground plane with their
/// heights ([`Point`]). The landing rectangle is kept when it lies in this tile ([`OffLink::to`]);
/// else it is in the tile of [`OffLink::q`], and a search finds it there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OffLink {
    /// What crosses it.
    pub kind: LinkKind,
    /// The rectangle it starts from, into [`TileMesh::rects`].
    pub from: u32,
    /// The rectangle it lands on, into [`TileMesh::rects`], when that lies in this tile.
    pub to: Option<u32>,
    /// Where it starts: on walkable ground, at least the agent's reach from the edge.
    pub p: Point,
    /// Where it lands.
    pub q: Point,
    /// The entity whose `nav_link` declares it, or whose `door` component it is the way
    /// through; `None` for a jump down the raster found.
    pub entity: Option<EntityId>,
}

impl OffLink {
    /// The kind's place among the tile's link counts, as the bytes write it.
    pub(crate) fn kind_index(&self) -> usize {
        match self.kind {
            LinkKind::Drop => 0,
            LinkKind::Ladder => 1,
            LinkKind::Vault => 2,
            LinkKind::Door => 3,
        }
    }
}

/// A `nav_link` of an entity on the tile that could not be placed on the mesh, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RejectedLink {
    /// The entity, which the reason names.
    pub entity: EntityId,
    /// Why, a sentence an agent can act on.
    pub reason: String,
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
    /// The off-mesh links that start in the tile: the jumps down its ledges, in the scan
    /// order of the columns they start from, then those of the `nav_link` components on it,
    /// in the order of their entities and directions.
    pub offmesh: Vec<OffLink>,
    /// The `nav_link` components on the tile that could not be placed, in the order of their
    /// entities. Not part of the bytes or the hash: nothing is placed for them.
    pub rejected: Vec<RejectedLink>,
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
    swim: bool,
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
            offmesh: Vec::new(),
            rejected: Vec::new(),
            cells: 0,
            regions: 0,
            spans: 0,
            surfaces: 0,
            micros: 0,
        }
    }

    /// Builds the tile of `input`: rasterised, cut into rectangles, linked, and its off-mesh
    /// links placed (the jumps down of the raster and the `nav_link` components of
    /// [`TileInput::links`]).
    pub fn build(input: &TileInput<'_>) -> Result<TileMesh, crate::NavError> {
        let solids = crate::raster::solids(input);
        let raster = rasterise(input, &solids)?;
        let mut mesh = TileMesh::from_raster(input.tile, input.n, input.key, &raster);
        mesh.place_links(input);
        mesh.place_doors(input);
        Ok(mesh)
    }

    /// [`TileMesh::build`] with `extra` solids the world does not hold, kept out of the tile
    /// for this one build: the footprints of what holds a character back
    /// (`docs/design/navigation.md`, *Held back by what the mesh does not know*). They come
    /// after the world's solids, and the raster sorts its spans, so the order changes nothing.
    pub fn build_without(
        input: &TileInput<'_>,
        extra: &[Solid],
    ) -> Result<TileMesh, crate::NavError> {
        let mut solids = crate::raster::solids(input);
        solids.extend(extra.iter().cloned());
        let raster = rasterise(input, &solids)?;
        let mut mesh = TileMesh::from_raster(input.tile, input.n, input.key, &raster);
        mesh.place_links(input);
        mesh.place_doors(input);
        Ok(mesh)
    }

    /// Places the doors of [`TileInput::doors`] on the tile: a way through each, both ways,
    /// from the walkable ground before the panel to the ground behind it, each a metre or so
    /// from the panel ([`Door::sides`]), as [`LinkKind::Door`] links that name the door. A
    /// side that is not walkable ground for this agent within [`LINK_SNAP_M`] keeps the door
    /// as [`RejectedLink`] with its reason, once per direction. Each direction is placed by
    /// the tile its start lies in, so a door on a tile's border gives the tile before it one
    /// way and the tile behind it the other.
    fn place_doors(&mut self, input: &TileInput<'_>) {
        let snap = (LINK_SNAP_M / VOXEL_M * FIXED as f64).round() as i64;
        // Where a character stands to go through: clear of the panel by its own radius.
        let radius = f64::from(self.key.erode_need) * VOXEL_M / 2.0;
        for &id in input.doors {
            let Some(entity) = input.world.entity(id) else {
                continue;
            };
            let Some(door) = entity.door() else {
                continue;
            };
            let Some(panel) = gamecraft_world::Door::panel(entity) else {
                continue;
            };
            let stand_m = radius + panel.thickness_m / 2.0 + 2.0 * VOXEL_M;
            let Some([front, back]) = door.sides(entity, stand_m) else {
                self.reject(
                    id,
                    "the place before its panel is not within 1000000 m of the origin",
                );
                continue;
            };
            for (start, end) in [(front, back), (back, front)] {
                let (Some(sx), Some(sz), Some(ex), Some(ez)) = (
                    to_fixed(start[0]),
                    to_fixed(start[2]),
                    to_fixed(end[0]),
                    to_fixed(end[2]),
                ) else {
                    continue;
                };
                // The tile the start lies in places this direction.
                if self.tile_of_fixed(sx, sz) != Some(self.tile) {
                    continue;
                }
                let near = quantise_mm(start[1]).unwrap_or(0);
                let Some((from, p)) = self.snap_point(sx, sz, near, snap) else {
                    self.reject(
                        id,
                        &format!(
                            "the ground before its panel, at [{}, {}, {}], is not walkable for \
                             this agent within {LINK_SNAP_M} m: leave the character's width \
                             free on both sides of a door",
                            start[0], start[1], start[2]
                        ),
                    );
                    continue;
                };
                let q = Point {
                    x: ex,
                    z: ez,
                    h: quantise_mm(end[1]).unwrap_or(0),
                };
                let to = if self.tile_of_fixed(ex, ez) == Some(self.tile) {
                    self.snap_point(ex, ez, q.h, snap).map(|(rect, _)| rect)
                } else {
                    None
                };
                self.offmesh.push(OffLink {
                    kind: LinkKind::Door,
                    from,
                    to,
                    p,
                    q,
                    entity: Some(id),
                });
            }
        }
    }

    /// The tile of a raster: its columns cut into rectangles, the rectangles linked, and a
    /// link for every jump down the raster found.
    pub fn from_raster(tile: [i64; 2], n: u32, key: AgentKey, raster: &Raster) -> TileMesh {
        let (mut rects, rect_of) = cut_rectangles(&raster.cells);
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
        // The jumps down at the ledges: from the rectangle of the column they start from to
        // the rectangle of the landing when it lies inside the tile.
        let origin = [
            tile[0].saturating_mul(i64::from(n)),
            tile[1].saturating_mul(i64::from(n)),
        ];
        let mut offmesh = Vec::with_capacity(raster.drops.len());
        for drop in &raster.drops {
            let Some(&from) = rect_of.get(drop.from) else {
                continue;
            };
            let to = drop
                .to_cell
                .and_then(|cell| rect_of.get(cell).copied())
                .filter(|r| *r != u32::MAX);
            let Some(from_cell) = raster.cells.get(drop.from) else {
                continue;
            };
            let p = column_point(
                origin,
                (i64::from(from_cell.i), i64::from(from_cell.j)),
                from_cell.h,
            );
            let q = column_point(origin, drop.to, drop.to_h);
            offmesh.push(OffLink {
                kind: LinkKind::Drop,
                from,
                to,
                p,
                q,
                entity: None,
            });
        }
        TileMesh {
            tile,
            n,
            key,
            epoch: 0,
            rects,
            links,
            border,
            offmesh,
            rejected: Vec::new(),
            cells: u32::try_from(raster.cells.len()).unwrap_or(u32::MAX),
            regions: raster.regions,
            spans: raster.spans,
            surfaces: raster.surfaces,
            micros: 0,
        }
    }

    /// Places the `nav_link` components of [`TileInput::links`] on the tile: each direction of
    /// each link whose start lies in the tile becomes an [`OffLink`] from the polygon its
    /// start snaps to, within [`LINK_SNAP_M`]; a start that cannot be placed, or an end in
    /// this tile that cannot, is kept as [`RejectedLink`] with its reason. A link whose start
    /// lies in another tile is placed there.
    fn place_links(&mut self, input: &TileInput<'_>) {
        let snap = (LINK_SNAP_M / VOXEL_M * FIXED as f64).round() as i64;
        let landing = quantise_mm(LINK_LANDING_M).unwrap_or(1000);
        for &id in input.links {
            let Some(entity) = input.world.entity(id) else {
                continue;
            };
            let Some(link) = entity.nav_link() else {
                continue;
            };
            let Some(placed) = link.placed(entity) else {
                self.reject(
                    id,
                    "its points are not finite numbers within 1000000 m of the origin, in its \
                     entity's frame",
                );
                continue;
            };
            let ways = [(placed.from, placed.to), (placed.to, placed.from)];
            for (start, end) in ways.into_iter().take(if link.both_ways { 2 } else { 1 }) {
                let (Some(sx), Some(sz), Some(ex), Some(ez)) = (
                    to_fixed(start[0]),
                    to_fixed(start[2]),
                    to_fixed(end[0]),
                    to_fixed(end[2]),
                ) else {
                    self.reject(
                        id,
                        "a point of the link is beyond a million metres from the origin",
                    );
                    continue;
                };
                if self.tile_of_fixed(sx, sz) != Some(self.tile) {
                    continue;
                }
                let near = quantise_mm(start[1]).unwrap_or(0);
                let Some((from, p)) = self.snap_point(sx, sz, near, snap) else {
                    self.reject(
                        id,
                        &format!(
                            "its start [{}, {}, {}] is not on walkable ground for this agent \
                             within {LINK_SNAP_M} m: move it onto the ground the character \
                             stands on before the link",
                            start[0], start[1], start[2]
                        ),
                    );
                    continue;
                };
                let h = quantise_mm(end[1]).unwrap_or(0);
                let q = Point { x: ex, z: ez, h };
                let to = if self.tile_of_fixed(ex, ez) == Some(self.tile) {
                    match self.snap_point(ex, ez, h, snap) {
                        Some((rect, point))
                            if (i64::from(point.h) - i64::from(h)).abs() <= i64::from(landing) =>
                        {
                            Some(rect)
                        }
                        _ => {
                            self.reject(
                                id,
                                &format!(
                                    "its end [{}, {}, {}] is not on walkable ground for this \
                                     agent within {LINK_SNAP_M} m and {LINK_LANDING_M} m of \
                                     its height: put it on the ground the character lands on",
                                    end[0], end[1], end[2]
                                ),
                            );
                            continue;
                        }
                    }
                } else {
                    None
                };
                self.offmesh.push(OffLink {
                    kind: link.kind,
                    from,
                    to,
                    p,
                    q,
                    entity: Some(id),
                });
            }
        }
    }

    /// Keeps a `nav_link` of entity `id` as not placed, with its reason.
    fn reject(&mut self, id: EntityId, reason: &str) {
        self.rejected.push(RejectedLink {
            entity: id,
            reason: reason.to_owned(),
        });
    }

    /// The tile a point of the ground plane (fixed voxels) lies in.
    pub fn tile_of_fixed(&self, x: i64, z: i64) -> Option<[i64; 2]> {
        let side = i64::from(self.n).saturating_mul(FIXED);
        if side <= 0 {
            return None;
        }
        let at = |v: i64| i64::try_from((v as i128).div_euclid(side as i128)).ok();
        Some([at(x)?, at(z)?])
    }

    /// The polygon a point of the ground plane (fixed voxels) is on: the one holding it, else
    /// the nearest within `snap` (fixed voxels); of several, the one whose height there is
    /// nearest `near_h`. A polygon whose ground there is farther than [`LINK_LANDING_M`] from
    /// `near_h` does not count: a link's point is on the ground at the height it names. The
    /// point as placed: clamped into the polygon, with the height of the ground there.
    pub fn snap_point(&self, x: i64, z: i64, near_h: i32, snap: i64) -> Option<(u32, Point)> {
        let mut best: Option<(i64, i64, u32, Point)> = None;
        let landing = (LINK_LANDING_M * MM_PER_M).round() as i64;
        for (index, rect) in self.rects.iter().enumerate() {
            let [x0, z0, x1, z1] = self.rect_bounds(rect);
            let (cx, cz) = (x.clamp(x0, x1), z.clamp(z0, z1));
            let far = (cx - x) * (cx - x) + (cz - z) * (cz - z);
            if far > snap * snap {
                continue;
            }
            let Some(h) = self.height_at(rect, cx, cz) else {
                continue;
            };
            let dh = (i64::from(h) - i64::from(near_h)).abs();
            if dh > landing {
                continue;
            }
            let rank = (far, (i64::from(h) - i64::from(near_h)).abs());
            let better = best.is_none_or(|(bf, bh, _, _)| (far, rank.1) < (bf, bh));
            if better && let Some(index) = u32::try_from(index).ok() {
                best = Some((far, rank.1, index, Point { x: cx, z: cz, h }));
            }
        }
        best.map(|(_, _, index, point)| (index, point))
    }

    /// How many off-mesh links of each kind the tile holds: drops, ladders, vaults, doors.
    pub fn link_counts(&self) -> [usize; 4] {
        let mut out = [0usize; 4];
        for link in &self.offmesh {
            if let Some(slot) = out.get_mut(link.kind_index()) {
                *slot = slot.saturating_add(1);
            }
        }
        out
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

    /// The column of the tile a point of the ground plane (fixed voxels) lies in: its column
    /// counted from the tile's west edge and its row from the north edge; `None` outside the
    /// tile. A point on the line between two columns lies in the eastern (the southern) one.
    pub fn column_of(&self, x: i64, z: i64) -> Option<(i64, i64)> {
        let at = |v: i64, origin: i64| -> Option<i64> {
            let voxel = i64::try_from((v as i128).div_euclid(i128::from(FIXED))).ok()?;
            let index = voxel.saturating_sub(origin);
            (0..i64::from(self.n)).contains(&index).then_some(index)
        };
        Some((at(x, self.voxel_x(0))?, at(z, self.voxel_z(0))?))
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

    /// The bytes of the tile: one layout for the same tile, whatever built it. The links are
    /// in them since layout 2 (`GCNAV02`): a tile without any has the same polygons, portals
    /// and borders as before, and another hash.
    ///
    /// Layout 3 (`GCNAV03`) is written for a tile with a swum polygon (an agent that swims,
    /// over deep water): the same as 2, with a flag per polygon saying whether it is swum,
    /// and the agent's float depth and swim cost at the end. Every other tile is written as it
    /// was, in 2, and keeps its bytes and its hash.
    pub fn bytes(&self) -> Vec<u8> {
        fn u32s(out: &mut Vec<u8>, v: u32) {
            out.extend_from_slice(&v.to_le_bytes());
        }
        fn i64s(out: &mut Vec<u8>, v: i64) {
            out.extend_from_slice(&v.to_le_bytes());
        }
        fn point(out: &mut Vec<u8>, p: &Point) {
            i64s(out, p.x);
            i64s(out, p.z);
            out.extend_from_slice(&p.h.to_le_bytes());
        }
        let mut out = Vec::new();
        // Layout 3 only where something of the swim is in the tile: for any other agent the
        // bytes are what they were.
        let swimming = self.key.float_mm > 0 && self.rects.iter().any(|rect| rect.swim);
        out.extend_from_slice(if swimming { b"GCNAV03\0" } else { b"GCNAV02\0" });
        i64s(&mut out, self.tile[0]);
        i64s(&mut out, self.tile[1]);
        u32s(&mut out, self.n);
        u32s(&mut out, self.key.erode_need);
        u32s(&mut out, self.key.height_mm);
        u32s(&mut out, self.key.climb_mm);
        u32s(&mut out, self.key.cos_q);
        u32s(&mut out, self.key.depth_mm);
        u32s(&mut out, self.key.drop_mm);
        u32s(&mut out, u32::from(self.key.can));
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
            if swimming {
                u32s(&mut out, u32::from(rect.swim));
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
        u32s(&mut out, self.offmesh.len() as u32);
        for link in &self.offmesh {
            u32s(&mut out, link.kind_index() as u32);
            u32s(&mut out, link.from);
            u32s(&mut out, link.to.unwrap_or(u32::MAX));
            point(&mut out, &link.p);
            point(&mut out, &link.q);
            out.extend_from_slice(&link.entity.map_or(u64::MAX, |id| id.0).to_le_bytes());
        }
        if swimming {
            u32s(&mut out, self.key.float_mm);
            u32s(&mut out, self.key.swim_cost_q);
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

/// The point at the centre of a column of the tile, in fixed voxels, with a height:
/// `column` in voxels from the tile's origin (negative when it lies in the padding).
fn column_point(origin: [i64; 2], column: (i64, i64), h: i32) -> Point {
    Point {
        x: origin[0].saturating_add(column.0).saturating_mul(FIXED) + FIXED / 2,
        z: origin[1].saturating_add(column.1).saturating_mul(FIXED) + FIXED / 2,
        h,
    }
}

/// Cuts the columns of a raster into rectangles: each row's runs of one region and layer,
/// merged over the rows where the run is the same. Also gives, for every column of the raster,
/// the rectangle it ended up in (`u32::MAX` for none).
fn cut_rectangles(cells: &[Cell]) -> (Vec<Rect>, Vec<u32>) {
    let mut rects: Vec<Rect> = Vec::new();
    let mut rect_of: Vec<u32> = Vec::with_capacity(cells.len());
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
                if next.k != first.k
                    || next.region != first.region
                    || next.swim != first.swim
                    || next.i != last.i + 1
                {
                    break;
                }
                run_end += 1;
            }
            let c1 = cells.get(run_end - 1).map_or(first.i, |c| c.i);
            // The run of the row above with the same columns, region and layer.
            let same = prev.iter().find(|r| {
                r.c0 == first.i
                    && r.c1 == c1
                    && r.region == first.region
                    && r.k == first.k
                    && r.swim == first.swim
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
                        swim: first.swim,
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
                swim: first.swim,
                rect,
            });
            rect_of.extend(cells.get(at..run_end).into_iter().flatten().map(|_| rect));
            at = run_end;
        }
        prev = cur;
        row_start = row_end;
    }
    (rects, rect_of)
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
