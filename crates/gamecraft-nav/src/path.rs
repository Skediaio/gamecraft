//! A path from one place to another over the tiles: A\* over the polygons, from tile to tile,
//! then the funnel algorithm over the portals the search crossed.
//!
//! The search asks for a tile when it enters it ([`Tiles`]), so only the tiles a path needs are
//! built. Its cost is the length of a walk that crosses each portal where it comes nearest to
//! the crossing before it (a real walk, which the funnel straightens afterwards) and its
//! heuristic the closest the portal crossed comes to the end (a lower bound on what is left),
//! both in metres; the order of equal candidates is the order of their nodes, so the same mesh
//! gives the same path. Until 2026-12-05 the cost was measured between the midpoints of the
//! portals, which misprices a walk that crosses a long portal far from its middle: in a town
//! of streets with many side openings a straight street came out longer than a detour through
//! a courtyard (the patrols of the Courier example walked it). The funnel (the simple, stupid
//! one of Mononen's Detour; the visibility walk of Haines and Amanatides 1988, and Lee and
//! Preparata 1984) runs in integers over the portals' ends and gives the corners.
//!
//! A portal's ends are its **left** and its **right** as seen walking from the polygon behind
//! it into the one ahead: for the direction `d` of that walk and the centre `c` of the polygon
//! behind, an end `p` is on the left when `cross(d, p - c) < 0`, with `cross(a, b) = a.x * b.z
//! - a.z * b.x` (north is -Z, so west is on the left of north).
//!
//! An **off-mesh link** (`docs/design/navigation.md`, *Off-mesh links*) is a one-way portal of
//! no width from the rectangle it starts in to the one it lands on: the search crosses it for
//! the kind's cost, its length times a factor ([`link_cost`]), when the agent `can`, and for a
//! door also the walk to where it starts ([`costs_the_walk`]); the funnel
//! runs over each stretch of walking between two links, so the path goes through both points of
//! a link and cuts no corner across it. The landing of a link that lies in another tile is
//! found there when the search asks for that tile.
//!
//! **Swimming** (`docs/design/navigation.md`, *Swimming*): for an agent that swims, a polygon
//! of deep water is walked like any other, but the distance spent inside it costs its metre of
//! swimming ([`AgentKey::swim_cost`]) against a metre of walking, so a way round is taken when
//! it is shorter than that. A found path says how many metres of it are swum
//! ([`Found::swim_m`]); the simulation floats the character over them by itself.

use crate::tile::{BorderEdge, OffLink, Point, Portal, Rect, TileMesh, opposite};
use crate::tile::{LINK_LANDING_M, LINK_SNAP_M};
use crate::{AgentKey, FIXED, VOXEL_M, steppable};
use gamecraft_world::{EntityId, LinkKind};
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

/// Most polygons a search looks at before it gives up (a path across a large world visits a
/// few thousand).
pub const MAX_EXPANDED: usize = 1_000_000;
/// Most tiles a search enters before it gives up.
pub const MAX_TILES: usize = 4096;
/// How far a place may be from anything walkable, metres, when the caller says nothing.
pub const DEFAULT_SNAP_M: f64 = 2.0;
/// Most a caller may ask for.
pub const MAX_SNAP_M: f64 = 16.0;
/// What a jump down costs per metre of its length, against a metre of walking: a landing
/// hurts from about 1.8 m, and a way round that is this much longer is taken instead.
pub const COST_DROP: f64 = 2.0;
/// What a ladder costs per metre of its length: it is climbed at a ladder's slow speed.
pub const COST_LADDER: f64 = 3.0;
/// What a vault costs per metre of its length: a second or so on the way.
pub const COST_VAULT: f64 = 2.0;
/// What a door costs per metre of its length: opening it and waiting for its swing is a
/// moment on the way, so a way round that is this much longer is not taken.
pub const COST_DOOR: f64 = 2.0;

/// The cost of a link of `kind` per metre of its length (3D), as a multiple of a metre of
/// walking.
pub fn link_cost(kind: LinkKind) -> f64 {
    match kind {
        LinkKind::Drop => COST_DROP,
        LinkKind::Ladder => COST_LADDER,
        LinkKind::Vault => COST_VAULT,
        LinkKind::Door => COST_DOOR,
    }
}

/// Whether a link of `kind` costs the walk to where it starts, besides its length times
/// [`link_cost`]. A door's does: doors often come several in one wall, joining the same two
/// polygons with links as long as each other, and the shorter link is not the nearer door. A
/// drop's, a ladder's and a vault's is costed by its length alone, as their pinned paths are
/// (`docs/design/navigation.md`, *What is not here yet*).
pub fn costs_the_walk(kind: LinkKind) -> bool {
    matches!(kind, LinkKind::Door)
}

/// A portal over a border of a tile: the rectangle on this side, the one beyond, and the
/// portal between them.
pub type Crossing = (u32, u32, Portal);

/// A polygon the search can stand on: a rectangle of a tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Node {
    /// The tile.
    pub tile: [i64; 2],
    /// The rectangle, into [`TileMesh::rects`].
    pub rect: u32,
}

/// Where a path starts or ends: a point of the ground plane (fixed voxels) and, when it
/// matters, the height it should be near (millimetres).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// x, fixed voxels.
    pub x: i64,
    /// z, fixed voxels.
    pub z: i64,
    /// The height to prefer when layers lie above each other; `None` prefers the lowest.
    pub near_h: Option<i32>,
}

/// A place once it is on the mesh.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Anchored {
    /// The point, with the height of the surface.
    pub point: Point,
    /// The polygon it lies in.
    pub node: Node,
    /// How far it was from the place given, in millionths of a metre.
    pub snapped_um: u32,
}

/// A link on a found path: where it starts (into [`Found::points`]), where it lands, and the
/// entity whose `nav_link` declares it (`None` for a jump down the mesh found).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PathLink {
    /// What crosses it.
    pub kind: LinkKind,
    /// The index of the corner the link starts from, into [`Found::points`]; the corner after
    /// it is where it lands.
    pub at: usize,
    /// Where it starts.
    pub from: Point,
    /// Where it lands.
    pub to: Point,
    /// The entity whose `nav_link` declares it.
    pub entity: Option<EntityId>,
}

/// A path that was found.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// The corners, from `from` to `to`, the two places included. Both points of a link are
    /// corners, one after the other.
    pub points: Vec<Point>,
    /// Its length in metres, over the ground plane.
    pub length_m: f64,
    /// How many metres of it are swum: over the polygons of deep water an agent that swims
    /// crosses. 0 for a path that only walks.
    pub swim_m: f64,
    /// The links on the way, in the order they are crossed; empty for a path that only walks.
    pub links: Vec<PathLink>,
    /// Where it starts, on the mesh.
    pub from: Anchored,
    /// Where it ends.
    pub to: Anchored,
    /// The polygons the path crosses.
    pub polygons: usize,
    /// The tiles the path crosses.
    pub tiles: usize,
    /// The polygons the search looked at.
    pub expanded: usize,
    /// The tiles the search asked for beside the ones it entered.
    pub tiles_asked: usize,
}

/// Why there is no path.
#[derive(Clone, Debug, PartialEq)]
pub struct NotFound {
    /// The reason, a sentence an agent can act on.
    pub reason: String,
    /// The walkable point the search came nearest to `to` with, if it started at all.
    pub nearest: Option<Anchored>,
    /// How far that is from `to`, metres.
    pub nearest_m: Option<f64>,
    /// The polygons the search looked at.
    pub expanded: usize,
    /// The tiles the search entered.
    pub tiles: usize,
    /// The tiles the search asked for beside the ones it entered.
    pub tiles_asked: usize,
}

/// The answer of [`find_path`].
#[derive(Clone, Debug, PartialEq)]
pub enum PathResult {
    /// A path.
    Found(Found),
    /// None, and why.
    NotFound(NotFound),
}

/// Where the tiles of a search come from: built when missing, by the agent of the search.
pub trait Tiles {
    /// The side of the tiles, metres.
    fn tile_m(&self) -> f64;
    /// The mesh of the tile, built first when it is missing or stale. `None` when it cannot be
    /// built (an error of the raster); a tile with nothing walkable is a mesh without polygons.
    fn tile(&mut self, tile: [i64; 2]) -> Option<&TileMesh>;
    /// Two tiles that both exist ([`Tiles::tile`] was called for them).
    fn pair(&self, a: [i64; 2], b: [i64; 2]) -> Option<(&TileMesh, &TileMesh)>;
}

/// The tiles beside `tile` on its four sides: [`crate::tile::WEST`], [`crate::tile::EAST`],
/// [`crate::tile::NORTH`], [`crate::tile::SOUTH`].
pub fn neighbour(tile: [i64; 2], side: usize) -> [i64; 2] {
    match side {
        crate::tile::WEST => [tile[0].saturating_sub(1), tile[1]],
        crate::tile::EAST => [tile[0].saturating_add(1), tile[1]],
        crate::tile::NORTH => [tile[0], tile[1].saturating_sub(1)],
        _ => [tile[0], tile[1].saturating_add(1)],
    }
}

/// Metres between two points of the ground plane in fixed voxels.
pub fn distance(a: (i64, i64), b: (i64, i64)) -> f64 {
    let (dx, dz) = (a.0 - b.0, a.1 - b.1);
    ((dx * dx + dz * dz) as f64).sqrt() / FIXED as f64 * VOXEL_M
}

/// Where a walk from a point of the ground plane crosses a portal: its point nearest to that
/// point, in fixed voxels (a portal whose ends coincide is a point); its height is that of
/// the nearer end.
fn nearest_crossing(a: (i64, i64), portal: &Portal) -> Point {
    let (px, pz) = (portal.p.x, portal.p.z);
    let (dx, dz) = (portal.q.x - px, portal.q.z - pz);
    let long2 = i128::from(dx) * i128::from(dx) + i128::from(dz) * i128::from(dz);
    let t = if long2 == 0 {
        0.0
    } else {
        let along = i128::from(a.0 - px) * i128::from(dx) + i128::from(a.1 - pz) * i128::from(dz);
        (along as f64 / long2 as f64).clamp(0.0, 1.0)
    };
    let near = |v: i64, d: i64| (v as f64 + t * d as f64).round() as i64;
    Point {
        x: near(px, dx),
        z: near(pz, dz),
        h: if t <= 0.5 { portal.p.h } else { portal.q.h },
    }
}

/// Metres from a point of the ground plane to the nearest point of a portal: the least any
/// walk from the point to the portal can be.
fn near_portal(a: (i64, i64), portal: &Portal) -> f64 {
    let at = nearest_crossing(a, portal);
    distance(a, (at.x, at.z))
}

/// `cross(a, b) = a.x * b.z - a.z * b.x`, in 128 bits: the ends are up to 2^32 apart.
fn cross(a: (i128, i128), b: (i128, i128)) -> i128 {
    a.0 * b.1 - a.1 * b.0
}

/// A rectangle of the mesh as the search keeps it: its node, its centre, and whether it is
/// swum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Span {
    node: Node,
    centre: (i64, i64),
    swim: bool,
}

/// The rectangle `rect` of the mesh and its centre.
fn span_of(mesh: &TileMesh, tile: [i64; 2], rect: u32) -> Option<Span> {
    let rect_ref = mesh.rects.get(rect as usize)?;
    let [x0, z0, x1, z1] = mesh.rect_bounds(rect_ref);
    Some(Span {
        node: Node { tile, rect },
        centre: ((x0 + x1) / 2, (z0 + z1) / 2),
        swim: rect_ref.swim,
    })
}

/// The length of a link in metres, its two heights included.
fn link_length(p: &Point, q: &Point) -> f64 {
    // Heights are millimetres, points quarter millimetres: four per millimetre.
    let (dx, dz, dy) = (q.x - p.x, q.z - p.z, (i64::from(q.h) - i64::from(p.h)) * 4);
    ((dx * dx + dz * dz + dy * dy) as f64).sqrt() / FIXED as f64 * VOXEL_M
}

/// The polygon a link lands on: the one holding the landing point, or the nearest within
/// [`LINK_SNAP_M`] whose ground there is within [`LINK_LANDING_M`] of the point's height, in
/// the tile of the point (asked for when missing). `None` when the landing is not on the mesh:
/// the link is dead for this agent.
fn landing(tiles: &mut dyn Tiles, q: Point) -> Option<Span> {
    let side = ((tiles.tile_m() / VOXEL_M).round() as i64).saturating_mul(FIXED);
    let tile_of =
        |v: i64| -> Option<i64> { i64::try_from((v as i128).div_euclid(side as i128)).ok() };
    let tile = [tile_of(q.x)?, tile_of(q.z)?];
    let mesh = tiles.tile(tile)?;
    let snap = (LINK_SNAP_M / VOXEL_M * FIXED as f64).round() as i64;
    let landing = (LINK_LANDING_M * crate::MM_PER_M).round() as i64;
    let (rect, point) = mesh.snap_point(q.x, q.z, q.h, snap)?;
    ((i64::from(point.h) - i64::from(q.h)).abs() <= landing)
        .then(|| span_of(mesh, tile, rect))
        .flatten()
}

/// The closest point of the rectangle to (`x`, `z`), and its distance in metres.
fn closest(mesh: &TileMesh, rect: &Rect, x: i64, z: i64) -> Option<((i64, i64), f64)> {
    let [x0, z0, x1, z1] = mesh.rect_bounds(rect);
    let cx = x.clamp(x0, x1);
    let cz = z.clamp(z0, z1);
    Some(((cx, cz), distance((cx, cz), (x, z))))
}

/// Finds the polygon a place is on: the one holding it, or the nearest within `snap_m`. Of
/// several layers, the one whose height is nearest [`Place::near_h`], the lowest without it.
fn snap(tiles: &mut dyn Tiles, place: Place, snap_m: f64) -> Option<Anchored> {
    let tile_fixed = ((tiles.tile_m() / VOXEL_M).round() as i64).saturating_mul(FIXED);
    let tile_of =
        |v: i64| -> Option<i64> { i64::try_from((v as i128).div_euclid(tile_fixed as i128)).ok() };
    let reach = ((snap_m / VOXEL_M) * FIXED as f64).round() as i64;
    let (Some(fx), Some(fz), Some(tx), Some(tz)) = (
        tile_of(place.x - reach),
        tile_of(place.z - reach),
        tile_of(place.x + reach),
        tile_of(place.z + reach),
    ) else {
        return None;
    };
    let snap_um = (snap_m * 1.0e6).round();
    let mut best: Option<(f64, i64, Node, Anchored)> = None;
    for tx in fx..=tx {
        for tz in fz..=tz {
            let tile = [tx, tz];
            let Some(mesh) = tiles.tile(tile) else {
                continue;
            };
            for (index, rect) in mesh.rects.iter().enumerate() {
                let Some(index) = u32::try_from(index).ok() else {
                    break;
                };
                let Some(((cx, cz), far)) = closest(mesh, rect, place.x, place.z) else {
                    continue;
                };
                if far > snap_m {
                    continue;
                }
                let Some(h) = mesh.height_at(rect, cx, cz) else {
                    continue;
                };
                let rank_h = place
                    .near_h
                    .map_or(i64::from(h), |want| (i64::from(h) - i64::from(want)).abs());
                let better = best.is_none_or(|(bf, bh, _, _)| (far, rank_h) < (bf, bh));
                if better {
                    best = Some((
                        far,
                        rank_h,
                        Node { tile, rect: index },
                        Anchored {
                            point: Point { x: cx, z: cz, h },
                            node: Node { tile, rect: index },
                            snapped_um: (far * 1.0e6).round().min(snap_um) as u32,
                        },
                    ));
                }
            }
        }
    }
    best.map(|(_, _, _, anchored)| anchored)
}

/// Whether the tile lies before the line of its border `side`: west of a line of x, north of
/// a line of z. Its columns beside the line are then its last ones.
fn side_before(side: usize) -> bool {
    matches!(side, crate::tile::EAST | crate::tile::SOUTH)
}

/// The portals over the border `side` of `a` into its neighbour `b`: where an edge of a
/// rectangle of `a` and one of `b` overlap, and the columns beside the line are a step at both
/// ends of the overlap ([`steppable`]: the climb, or the swimmer's way out onto a bank). In
/// the order of the edges.
pub fn across(a: &TileMesh, side: usize, b: &TileMesh, key: AgentKey) -> Vec<Crossing> {
    let climb_mm = key.climb_mm;
    let float_mm = key.float_mm;
    let mut out = Vec::new();
    let vertical = matches!(side, crate::tile::WEST | crate::tile::EAST);
    let line = if vertical {
        a.voxel_x(if side == crate::tile::EAST {
            i64::from(a.n)
        } else {
            0
        })
    } else {
        a.voxel_z(if side == crate::tile::SOUTH {
            i64::from(a.n)
        } else {
            0
        })
    };
    // The height in the column of the rectangle beside the line, at `along` on the line.
    let height = |mesh: &TileMesh, edge: &BorderEdge, mine: bool, along: i64| -> Option<i32> {
        let rect = mesh.rects.get(edge.rect as usize)?;
        if vertical {
            let c = if side_before(side) == mine {
                rect.c1
            } else {
                rect.c0
            };
            rect.height(c, u32::try_from(along - mesh.voxel_z(0)).ok()?)
        } else {
            let r = if side_before(side) == mine {
                rect.r1
            } else {
                rect.r0
            };
            rect.height(u32::try_from(along - mesh.voxel_x(0)).ok()?, r)
        }
    };
    let (Some(here), Some(there)) = (a.border.get(side), b.border.get(opposite(side))) else {
        return out;
    };
    let mut j = 0usize;
    for edge in here {
        while there.get(j).is_some_and(|e| e.hi <= edge.lo) {
            j += 1;
        }
        let mut k = j;
        while let Some(other) = there.get(k) {
            if other.lo >= edge.hi {
                break;
            }
            k += 1;
            let (lo, hi) = (edge.lo.max(other.lo), edge.hi.min(other.hi));
            if lo >= hi {
                continue;
            }
            let mut ends = [(0i32, 0i32); 2];
            let mut joined = true;
            let swum_a = a
                .rects
                .get(edge.rect as usize)
                .is_some_and(|rect| rect.swim);
            let swum_b = b
                .rects
                .get(other.rect as usize)
                .is_some_and(|rect| rect.swim);
            for (n, along) in [lo, hi - 1].into_iter().enumerate() {
                match (height(a, edge, true, along), height(b, other, false, along)) {
                    (Some(ha), Some(hb))
                        if steppable(
                            ha,
                            swum_a,
                            hb,
                            swum_b,
                            i64::from(climb_mm),
                            i64::from(float_mm),
                        ) =>
                    {
                        if let Some(slot) = ends.get_mut(n) {
                            *slot = (ha, hb);
                        }
                    }
                    _ => joined = false,
                }
            }
            if !joined {
                continue;
            }
            // Between the centres of the columns on either side of the line, from the centre
            // of the first row (column) of the overlap to that of the last.
            let (a, b) = (lo * FIXED + FIXED / 2, hi * FIXED - FIXED / 2);
            let (p, q) = if vertical {
                ((line * FIXED, a), (line * FIXED, b))
            } else {
                ((a, line * FIXED), (b, line * FIXED))
            };
            let h0 = ends.first().map_or(0, |e| e.0.max(e.1));
            let h1 = ends.get(1).map_or(0, |e| e.0.max(e.1));
            out.push((
                edge.rect,
                other.rect,
                Portal {
                    p: Point {
                        x: p.0,
                        z: p.1,
                        h: h0,
                    },
                    q: Point {
                        x: q.0,
                        z: q.1,
                        h: h1,
                    },
                },
            ));
        }
    }
    out
}

/// An entry of the open list: a node reached through a portal or over a link.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Open {
    f: f64,
    g: f64,
    node: Node,
    portal: Portal,
    /// Where the node was reached: the start, the crossing of the portal, or a link's landing.
    at: Point,
    /// The link it was reached over, when it was.
    link: Option<LinkUse>,
}

impl Eq for Open {}

impl Ord for Open {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        // The heap pops the greatest: the smallest f, and on a tie the lowest node.
        self.f
            .total_cmp(&other.f)
            .reverse()
            .then(self.node.cmp(&other.node).reverse())
    }
}

impl PartialOrd for Open {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// A link as the search crosses it: its kind and the entity that declares it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LinkUse {
    kind: LinkKind,
    entity: Option<EntityId>,
}

/// How a node was reached from the one before it: through a portal (its ends as seen walking
/// on), or over a link (both its points, and what it is).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hop {
    Portal(Point, Point),
    Link(Point, Point, LinkKind, Option<EntityId>),
}

/// What a search keeps between its steps.
struct Search<'a> {
    tiles: &'a mut dyn Tiles,
    key: AgentKey,
    /// Whether the agent may open the door `entity`: a door it may not open is no way, and
    /// the search goes round it or finds no path.
    opens: &'a dyn Fn(EntityId) -> bool,
    /// The portals over a border, by tile and side, found once per search.
    across: BTreeMap<([i64; 2], usize), Vec<Crossing>>,
    /// The tiles entered.
    entered: BTreeSet<[i64; 2]>,
    /// The tiles asked for beside those.
    asked: BTreeSet<[i64; 2]>,
}

impl<'a> Search<'a> {
    /// The polygons beside `node`, each with the portal from `node` into it and, over an
    /// off-mesh link, what it is: through the links of its tile, over the borders its
    /// rectangle reaches, and over the off-mesh links that start in it.
    fn beside(&mut self, node: Node) -> Vec<(Span, Portal, Option<LinkUse>)> {
        let mut out = Vec::new();
        let mut sides: Vec<(usize, [i64; 2])> = Vec::new();
        let mut links: Vec<OffLink> = Vec::new();
        {
            let Some(mesh) = self.tiles.tile(node.tile) else {
                return out;
            };
            let Some(rect) = mesh.rects.get(node.rect as usize) else {
                return out;
            };
            for &index in &rect.links {
                let Some(link) = mesh.links.get(index as usize) else {
                    continue;
                };
                let other = if link.a == node.rect { link.b } else { link.a };
                if let (Some(there), Some(portal)) =
                    (span_of(mesh, node.tile, other), mesh.portal(link))
                {
                    out.push((there, portal, None));
                }
            }
            for link in mesh.offmesh.iter().filter(|l| l.from == node.rect) {
                let crosses = match link.kind {
                    LinkKind::Door => link.entity.is_some_and(self.opens),
                    _ => self.key.can().has(link.kind),
                };
                if crosses {
                    links.push(*link);
                }
            }
            for (side, list) in mesh.border.iter().enumerate() {
                if list.iter().any(|edge| edge.rect == node.rect) {
                    sides.push((side, neighbour(node.tile, side)));
                }
            }
        }
        for (side, next) in sides {
            if self.tiles.tile(next).is_none() {
                continue;
            }
            self.asked.insert(next);
            if !self.across.contains_key(&(node.tile, side)) {
                let portals = match self.tiles.pair(node.tile, next) {
                    Some((a, b)) => across(a, side, b, self.key),
                    None => Vec::new(),
                };
                self.across.insert((node.tile, side), portals);
            }
            let Some(portals) = self.across.get(&(node.tile, side)) else {
                continue;
            };
            for &(rect_a, rect_b, portal) in portals {
                if rect_a != node.rect {
                    continue;
                }
                if let Some(next_mesh) = self.tiles.tile(next)
                    && let Some(there) = span_of(next_mesh, next, rect_b)
                {
                    out.push((there, portal, None));
                }
            }
        }
        for link in links {
            // The landing: the rectangle kept with the link, or the one in the tile of its
            // point, asked for here.
            let there = match link.to {
                Some(rect) => self
                    .tiles
                    .tile(node.tile)
                    .and_then(|mesh| span_of(mesh, node.tile, rect)),
                None => {
                    let tile = tile_of_fixed(self.tiles.tile_m(), link.q.x, link.q.z);
                    if let Some(tile) = tile.filter(|t| *t != node.tile) {
                        self.asked.insert(tile);
                    }
                    landing(self.tiles, link.q)
                }
            };
            let Some(there) = there else {
                continue;
            };
            out.push((
                there,
                Portal {
                    p: link.p,
                    q: link.q,
                },
                Some(LinkUse {
                    kind: link.kind,
                    entity: link.entity,
                }),
            ));
        }
        out
    }
}

/// The tile a point of the ground plane (fixed voxels) lies in for tiles of `tile_m` metres.
pub fn tile_of_fixed(tile_m: f64, x: i64, z: i64) -> Option<[i64; 2]> {
    let side = ((tile_m / VOXEL_M).round() as i64).saturating_mul(FIXED);
    let at = |v: i64| i64::try_from((v as i128).div_euclid(side as i128)).ok();
    Some([at(x)?, at(z)?])
}

/// Orders the ends of a portal as seen walking from `from` into `to`: `(left, right)`.
fn orient(from: (i64, i64), to: (i64, i64), portal: &Portal) -> (Point, Point) {
    let d = (i128::from(to.0 - from.0), i128::from(to.1 - from.1));
    let side = |p: &Point| -> i128 {
        let v = (
            i128::from(p.x) - i128::from(from.0),
            i128::from(p.z) - i128::from(from.1),
        );
        cross(d, v)
    };
    // Left is the smaller cross (negative is the left).
    if side(&portal.p) <= side(&portal.q) {
        (portal.p, portal.q)
    } else {
        (portal.q, portal.p)
    }
}

/// The corners of a path from `start` through the portals to `end` (the funnel algorithm).
/// Each portal is `(left, right)` as seen walking along the path.
fn funnel(start: Point, portals: &[(Point, Point)], end: Point) -> Vec<Point> {
    let xz = |p: &Point| (i128::from(p.x), i128::from(p.z));
    // Twice the signed area of the triangle (a, b, c): negative when c is on the left of
    // the line a to b, positive on its right.
    let area = |a: &Point, b: &Point, c: &Point| -> i128 {
        let ab = (xz(b).0 - xz(a).0, xz(b).1 - xz(a).1);
        let ac = (xz(c).0 - xz(a).0, xz(c).1 - xz(a).1);
        cross(ab, ac)
    };
    let same = |a: &Point, b: &Point| a.x == b.x && a.z == b.z;
    let mut out = vec![start];
    let (mut apex, mut left, mut right) = (start, start, start);
    let (mut left_at, mut right_at) = (0usize, 0usize);
    // The end is a portal of no width, so the last legs close on it.
    let count = portals.len();
    let mut i = 0usize;
    loop {
        let (lp, rp) = if i < count {
            match portals.get(i) {
                Some(&pair) => pair,
                None => break,
            }
        } else if i == count {
            (end, end)
        } else {
            break;
        };
        // The right leg tightens while the new right end stays inside the funnel.
        if area(&apex, &right, &rp) <= 0 {
            if same(&apex, &right) || area(&apex, &left, &rp) > 0 {
                right = rp;
                right_at = i;
            } else {
                // The new right end lies beyond the left leg: the left end is a corner, and
                // the scan restarts one portal after the new apex.
                out.push(left);
                apex = left;
                i = left_at;
                left = apex;
                right = apex;
                left_at = i;
                right_at = i;
                i += 1;
                continue;
            }
        }
        // The left leg tightens while the new left end stays inside the funnel.
        if area(&apex, &left, &lp) >= 0 {
            if same(&apex, &left) || area(&apex, &right, &lp) < 0 {
                left = lp;
                left_at = i;
            } else {
                out.push(right);
                apex = right;
                i = right_at;
                left = apex;
                right = apex;
                left_at = i;
                right_at = i;
                i += 1;
                continue;
            }
        }
        i += 1;
    }
    if out.last().is_none_or(|p| !same(p, &end)) {
        out.push(end);
    }
    // A point that lies where the previous one does, or on the line through its neighbours,
    // is no corner.
    let mut kept: Vec<Point> = Vec::with_capacity(out.len());
    for p in out {
        if kept.last().is_some_and(|prev| same(prev, &p)) {
            continue;
        }
        if let [Some(a), Some(b)] = [
            kept.len().checked_sub(2).and_then(|k| kept.get(k)),
            kept.last(),
        ] {
            let ab = (xz(b).0 - xz(a).0, xz(b).1 - xz(a).1);
            let ac = (xz(&p).0 - xz(a).0, xz(&p).1 - xz(a).1);
            if cross(ab, ac) == 0 {
                kept.pop();
            }
        }
        kept.push(p);
    }
    kept
}

/// How many metres of a path are swum: of every stretch between two corners, the share of
/// samples along it (half a voxel apart) that lie in a swum polygon among `nodes`, the
/// polygons the path crosses. A sample lies in a polygon when the polygon contains it or when
/// it lies in one of its columns ([`TileMesh::column_of`], [`Rect::holds`]): a polygon ends
/// half a voxel inside its columns, and the polygons of two tiles leave a voxel-wide strip
/// along their common border that is nobody's while every column of it is somebody's. A way
/// that crosses a tile border on the slant (a corner on the border, then a corner in the tile
/// beyond) runs in that strip for the length of a leg: until 2026-12-10 no sample of such a
/// leg lay in a polygon, and a river 12 m wide lost the 3.8 m east of its centre line. A
/// sample in no polygon of the way (under a jump down) is as the sample before it in its
/// stretch, else as the one after it; a stretch with none is as the last sample that lay in
/// one.
fn swim_m(tiles: &mut dyn Tiles, points: &[Point], nodes: &[Node]) -> f64 {
    let tile_m = tiles.tile_m();
    let under = |tiles: &mut dyn Tiles, x: i64, z: i64| -> Option<bool> {
        let tile = tile_of_fixed(tile_m, x, z)?;
        let mesh = tiles.tile(tile)?;
        let column = mesh.column_of(x, z);
        // The polygon that contains the sample, else the first of the way whose column the
        // sample lies in.
        let mut by_column: Option<bool> = None;
        for rect in nodes
            .iter()
            .filter(|node| node.tile == tile)
            .filter_map(|node| mesh.rects.get(node.rect as usize))
        {
            if mesh.contains(rect, x, z) {
                return Some(rect.swim);
            }
            if by_column.is_none() && column.is_some_and(|(c, r)| rect.holds(c, r)) {
                by_column = Some(rect.swim);
            }
        }
        by_column
    };
    let half = FIXED / 2;
    let mut swim = 0.0;
    // The last sample that lay in a polygon of the way: for a stretch that lies in none.
    let mut last: Option<bool> = None;
    for pair in points.windows(2) {
        let [a, b] = pair else {
            continue;
        };
        let length = distance((a.x, a.z), (b.x, b.z));
        let steps = ((i128::from(b.x - a.x))
            .abs()
            .max((i128::from(b.z - a.z)).abs())
            / i128::from(half))
        .clamp(1, 1_000_000);
        let (mut wet, mut dry) = (0u64, 0u64);
        // The samples before the first one that lies in a polygon of the way, and whether
        // one did.
        let (mut lead, mut lain) = (0u64, false);
        for i in 0..=steps {
            let x = a.x as i128 + i128::from(b.x - a.x) * i / steps;
            let z = a.z as i128 + i128::from(b.z - a.z) * i / steps;
            let (Some(x), Some(z)) = (i64::try_from(x).ok(), i64::try_from(z).ok()) else {
                continue;
            };
            match under(tiles, x, z) {
                Some(swum) => {
                    // The samples before it, in the crack at the corner the stretch starts
                    // from, are as it is.
                    lain = true;
                    let all = lead.saturating_add(1);
                    if swum {
                        wet = wet.saturating_add(all);
                    } else {
                        dry = dry.saturating_add(all);
                    }
                    lead = 0;
                    last = Some(swum);
                }
                None if lain => match last {
                    Some(true) => wet = wet.saturating_add(1),
                    Some(false) => dry = dry.saturating_add(1),
                    None => {}
                },
                None => lead = lead.saturating_add(1),
            }
        }
        // A stretch in no polygon of the way at all (a jump down): as the last sample that
        // lay in one.
        if !lain && lead > 0 {
            match last {
                Some(true) => wet = lead,
                Some(false) => dry = lead,
                None => {}
            }
        }
        if wet + dry > 0 {
            swim += length * wet as f64 / (wet + dry) as f64;
        }
    }
    swim
}

/// A path not found, with nothing searched.
fn no_path(reason: String) -> NotFound {
    NotFound {
        reason,
        nearest: None,
        nearest_m: None,
        expanded: 0,
        tiles: 0,
        tiles_asked: 0,
    }
}

/// Finds a path from `from` to `to` for the agent over the tiles, through every door on
/// the way: a search that knows the world takes the doors apart
/// ([`find_path_opening`]).
pub fn find_path(
    tiles: &mut dyn Tiles,
    key: AgentKey,
    from: Place,
    to: Place,
    snap_m: f64,
) -> PathResult {
    find_path_opening(tiles, key, from, to, snap_m, &|_: EntityId| true)
}

/// Finds a path from `from` to `to` for the agent over the tiles, through the doors `opens`
/// lets it open (by the entity of their `door` component): a locked door it holds no key of
/// is no way, and the search goes round it, or finds no path. Everything else is as
/// [`find_path`].
pub fn find_path_opening(
    tiles: &mut dyn Tiles,
    key: AgentKey,
    from: Place,
    to: Place,
    snap_m: f64,
    opens: &dyn Fn(EntityId) -> bool,
) -> PathResult {
    let snap_m = if snap_m.is_finite() && snap_m > 0.0 {
        snap_m.min(MAX_SNAP_M)
    } else {
        DEFAULT_SNAP_M
    };
    let off = |which: &str| {
        format!(
            "there is nothing walkable within {snap_m} m of `{which}` for this agent: move it \
             nearer to walkable ground, raise `snap_m` (at most {MAX_SNAP_M}), or build the \
             tiles around it with nav.build; a wall, deep water, a steep slope or a drop may \
             be all there is"
        )
    };
    let Some(start) = snap(tiles, from, snap_m) else {
        return PathResult::NotFound(no_path(off("from")));
    };
    let Some(goal) = snap(tiles, to, snap_m) else {
        let mut miss = no_path(off("to"));
        miss.nearest = Some(start);
        miss.nearest_m = Some(distance((start.point.x, start.point.z), (to.x, to.z)));
        return PathResult::NotFound(miss);
    };
    let (sx, sz) = (start.point.x, start.point.z);
    let (ex, ez) = (goal.point.x, goal.point.z);
    let asked = |search: &Search<'_>, extra: usize| search.asked.len().saturating_add(extra);
    if start.node == goal.node {
        let direct = [start.point, goal.point];
        return PathResult::Found(Found {
            length_m: distance((sx, sz), (ex, ez)),
            swim_m: swim_m(tiles, &direct, &[start.node]),
            points: vec![start.point, goal.point],
            links: Vec::new(),
            from: start,
            to: goal,
            polygons: 1,
            tiles: 1,
            expanded: 0,
            tiles_asked: 0,
        });
    }
    let mut search = Search {
        tiles,
        key,
        opens,
        across: BTreeMap::new(),
        entered: BTreeSet::new(),
        asked: BTreeSet::new(),
    };
    let mut open = BinaryHeap::new();
    let mut best: BTreeMap<Node, f64> = BTreeMap::new();
    let mut came: BTreeMap<Node, (Node, Hop)> = BTreeMap::new();
    let start_portal = Portal {
        p: start.point,
        q: start.point,
    };
    open.push(Open {
        f: distance((sx, sz), (ex, ez)),
        g: 0.0,
        node: start.node,
        portal: start_portal,
        at: start.point,
        link: None,
    });
    best.insert(start.node, 0.0);
    let mut expanded = 0usize;
    // The polygon reached that lies nearest to `to`, for the answer when there is no path.
    let mut nearest = (distance((sx, sz), (ex, ez)), start.node, start.point);
    while let Some(current) = open.pop() {
        if best.get(&current.node).is_some_and(|g| *g < current.g) {
            continue;
        }
        if current.node == goal.node {
            // Walk back to the start; the crossings from there to here, in order.
            let mut chain: Vec<Hop> = Vec::new();
            let mut nodes = vec![goal.node];
            let mut at = goal.node;
            let mut guard = 0usize;
            while let Some((parent, crossing)) = came.get(&at) {
                chain.push(*crossing);
                nodes.push(*parent);
                at = *parent;
                guard += 1;
                if at == start.node || guard > MAX_EXPANDED {
                    break;
                }
            }
            if at != start.node {
                let mut miss = no_path("the path was lost on its way back".into());
                miss.expanded = expanded;
                miss.tiles_asked = asked(&search, 0);
                return PathResult::NotFound(miss);
            }
            chain.reverse();
            nodes.dedup();
            // The corners: the funnel runs over each stretch of walking between two links,
            // and both points of a link are corners, one after the other.
            let mut points = vec![start.point];
            let mut links = Vec::new();
            let mut leg: Vec<(Point, Point)> = Vec::new();
            // The funnel from the last corner over the portals of `leg` to `end`.
            fn run_to(points: &mut Vec<Point>, leg: &[(Point, Point)], start: Point, end: Point) {
                let from = points.last().copied().unwrap_or(start);
                let run = funnel(from, leg, end);
                points.extend(run.into_iter().skip(1));
            }
            for crossing in chain {
                match crossing {
                    Hop::Portal(left, right) => leg.push((left, right)),
                    Hop::Link(p, q, kind, entity) => {
                        run_to(&mut points, &leg, start.point, p);
                        leg.clear();
                        let at = points.len().saturating_sub(1);
                        links.push(PathLink {
                            kind,
                            at,
                            from: p,
                            to: q,
                            entity,
                        });
                        points.push(q);
                    }
                }
            }
            run_to(&mut points, &leg, start.point, goal.point);
            let mut length = 0.0;
            for pair in points.windows(2) {
                if let [a, b] = pair {
                    length += distance((a.x, a.z), (b.x, b.z));
                }
            }
            let swum = swim_m(search.tiles, &points, &nodes);
            let tiles = nodes.iter().map(|n| n.tile).collect::<BTreeSet<_>>().len();
            return PathResult::Found(Found {
                length_m: length,
                swim_m: swum,
                points,
                links,
                from: start,
                to: goal,
                polygons: nodes.len(),
                tiles,
                expanded,
                tiles_asked: asked(&search, 0),
            });
        }
        expanded += 1;
        if expanded > MAX_EXPANDED || search.entered.len() > MAX_TILES {
            let why = if expanded > MAX_EXPANDED {
                format!(
                    "the search looked at {MAX_EXPANDED} polygons without reaching `to`: it is \
                     far away or behind a long detour; ask for a path in legs"
                )
            } else {
                format!(
                    "the search entered {MAX_TILES} tiles without reaching `to`: ask for a \
                     path in legs"
                )
            };
            let mut miss = no_path(why);
            miss.expanded = expanded;
            miss.tiles = search.entered.len();
            miss.tiles_asked = asked(&search, 0);
            return PathResult::NotFound(miss);
        }
        search.entered.insert(current.node.tile);
        // Where this node was reached.
        let here = (current.at.x, current.at.z);
        let far = distance(here, (ex, ez));
        if far < nearest.0 {
            let h = current.portal.p.h.max(current.portal.q.h);
            nearest = (
                far,
                current.node,
                Point {
                    x: here.0,
                    z: here.1,
                    h,
                },
            );
        }
        let Some(here_span) = search
            .tiles
            .tile(current.node.tile)
            .and_then(|m| span_of(m, current.node.tile, current.node.rect))
        else {
            continue;
        };
        let next = search.beside(current.node);
        for (there, portal, link) in next {
            // A link costs its length (heights included) times its kind's factor, and a door's
            // link ([`costs_the_walk`]) the walk to where it starts besides; it lands where it
            // ends. A portal is crossed where the walk from the last crossing comes nearest to
            // it, and costs that walk, counted as swimming when the polygon it crosses is swum.
            let (cost, at) = match link {
                Some(use_) => {
                    let walk = if costs_the_walk(use_.kind) {
                        distance(here, (portal.p.x, portal.p.z))
                    } else {
                        0.0
                    };
                    (
                        walk + link_length(&portal.p, &portal.q) * link_cost(use_.kind),
                        portal.q,
                    )
                }
                None => {
                    let at = nearest_crossing(here, &portal);
                    let swim = if here_span.swim { key.swim_cost() } else { 1.0 };
                    (distance(here, (at.x, at.z)) * swim, at)
                }
            };
            let g = current.g + cost;
            if best.get(&there.node).is_some_and(|b| *b <= g) {
                continue;
            }
            let crossing = match link {
                Some(use_) => Hop::Link(portal.p, portal.q, use_.kind, use_.entity),
                None => {
                    let (left, right) = orient(here_span.centre, there.centre, &portal);
                    Hop::Portal(left, right)
                }
            };
            // What is still ahead, at the very least: from the portal crossed to the end.
            let ahead = if link.is_some() {
                distance((at.x, at.z), (ex, ez))
            } else {
                near_portal((ex, ez), &portal)
            };
            best.insert(there.node, g);
            came.insert(there.node, (current.node, crossing));
            open.push(Open {
                f: g + ahead,
                g,
                node: there.node,
                portal,
                at,
                link,
            });
        }
    }
    // Nothing is left to look at: `to` is not reached from `from`.
    let (far, node, point) = nearest;
    let mut miss = no_path(format!(
        "`from` and `to` are not connected for this agent: the search looked at {expanded} \
         polygons in {} tiles and came no nearer to `to` than {far:.1} m. A wall, a drop, \
         water deeper than max_depth_m or a slope steeper than max_slope_deg separates them, \
         or the tiles between are not walkable for this agent",
        search.entered.len()
    ));
    miss.expanded = expanded;
    miss.tiles = search.entered.len();
    miss.tiles_asked = asked(&search, 0);
    miss.nearest = Some(Anchored {
        point,
        node,
        snapped_um: 0,
    });
    miss.nearest_m = Some(far);
    PathResult::NotFound(miss)
}

/// Tiles kept in a map and never built on demand: for the tests, and for a host that builds
/// every tile ahead of a search.
#[derive(Clone, Debug, Default)]
pub struct TileSet {
    /// The side of the tiles, metres.
    pub tile_m: f64,
    /// The meshes by tile.
    pub meshes: BTreeMap<[i64; 2], TileMesh>,
    /// The tiles asked for, in order.
    pub asked: Vec<[i64; 2]>,
}

impl TileSet {
    /// An empty set of tiles of `tile_m`.
    pub fn new(tile_m: f64) -> TileSet {
        TileSet {
            tile_m,
            ..TileSet::default()
        }
    }
}

impl Tiles for TileSet {
    fn tile_m(&self) -> f64 {
        self.tile_m
    }

    fn tile(&mut self, tile: [i64; 2]) -> Option<&TileMesh> {
        self.asked.push(tile);
        self.meshes.get(&tile)
    }

    fn pair(&self, a: [i64; 2], b: [i64; 2]) -> Option<(&TileMesh, &TileMesh)> {
        Some((self.meshes.get(&a)?, self.meshes.get(&b)?))
    }
}
