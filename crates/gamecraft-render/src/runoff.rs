//! Water on the ground (`design/run-water.md`), handed to [`crate::WorldRenderer::set_runoff`]
//! and drawn over the height field as two things: the water, a sheet over every cell that holds
//! 5 mm deep or more which ends where its surface crosses the ground, so a pond's shoreline
//! follows the ground and not the layer's squares; and the soaked ground, darkened in bands
//! whose edges follow the soak the same way. A film too thin to draw is only the damp it
//! leaves. The terrain itself is not moved: the layer is the running world's, and the document
//! keeps it only when a session keeps the result. The water's mesh carries the depth of the
//! water at every vertex ([`water_material`]): VisionCraft gives a film no waves of its own by
//! it and lets the ground show through, and water from the whole depth on keeps its picture.
//!
//! Where the water meets the ground, a cell is cut into sub-cells ([`shore_divisions`]) and
//! the sheet is the part of them under the surface, found by marching squares on the samples:
//! the crossing on an edge depends on that edge's two samples alone, so neighbouring sub-cells
//! and cells meet without a gap. A cell wholly under the surface is one quad. A dry cell next
//! to a wet one gets the part of the sheet that crosses it and joins its wet neighbour's: a
//! pond's waterline runs through those cells. A dry cell whose centre lies under the surface
//! is where the water has not arrived, and is left alone. A cell that holds only a film is the
//! edge of the open water beside it, and no water on its own.

use crate::mesh::MeshData;
use gamecraft_sim::RunoffView;
use gamecraft_world::{Entity, HeightField, Road, RoadSurfaces, World};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use visioncraft_render as vc;

/// How far the water lies above the ground (or the road it is on) a cell's depth gives,
/// metres: clear of the height field's triangles between two of its points.
pub const LIFT_M: f64 = 0.004;

/// How far above the ground a road's surface may lie for the layer to be laid on it, metres:
/// a road is lifted up to a metre (`road.lift_m`'s range), and water under one lifted to the
/// metre, a bridge, stays on the ground.
pub const ROAD_MAX_LIFT_M: f64 = 0.95;

/// From what depth a cell is drawn as water, metres: a thinner film shows only as the damp
/// ground under it. The number is the world's ([`gamecraft_world::limits::RUNOFF_DRAWN_M`]):
/// the simulation lets water that is placed take the place of a cell that holds less, and
/// may not depend on the renderer.
pub const DRAW_AT_M: f64 = gamecraft_world::limits::RUNOFF_DRAWN_M;

/// The lower bound of each band of soaked ground, metres of wetness (0 to 1). The bands lie
/// one over the other: the ground is in every band whose bound its soak is over.
pub const DAMP_BANDS: [f64; 2] = [0.1, 0.5];

/// How dark the soaked ground is where all the bands up to and including band `i` lie over
/// it, 0 to 1: a darkening of whatever is drawn under it. The bands stack, and each is drawn
/// with the share that brings the stack to this ([`damp_material`]).
pub const DAMP_ALPHAS: [f32; 2] = [0.22, 0.4];

/// The colour of damp ground, linear: the ground's own, darkened, a little towards brown.
pub const DAMP_COLOUR: [f32; 3] = [0.012, 0.009, 0.006];

/// The colour of the water of a puddle, linear: the ponds' own, and how much of the ground
/// shows through it: a puddle is centimetres deep, the ground is seen through it.
pub const WATER_COLOUR: [f32; 3] = [0.004, 0.026, 0.075];
pub const WATER_ALPHA: f32 = 0.5;

/// How finely a cell is cut where its water meets the ground: a sample every
/// [`SHORE_SAMPLE_M`] along the cell's side ([`shore_divisions`]). Inside a sub-cell the
/// waterline is a straight crossing, so a shore is read to about that distance.
pub const SHORE_SAMPLE_M: f64 = 1.0;
/// At most this many samples to a side of a cell, however wide the cell.
pub const SHORE_MAX_DIVISIONS: usize = 8;

/// The sub-cells to a side of a cell of `cell_m` metres whose water is a film over a terrain
/// of `terrain_m` metres between its samples: the film takes the terrain's own level of
/// detail, so it is read at the terrain's samples and nowhere finer (a film finer than the
/// ground under it is wasted, and flickers through it): the cell's side over the terrain's,
/// at least one and at most [`SHORE_MAX_DIVISIONS`]. The terrain has one mesh a chunk of its
/// samples and no distance levels, so this is the same level of detail at every distance; a
/// cell of the sheet of 16 m over 8 m samples is cut 2 by 2, one of 64 m 8 by 8.
pub fn film_divisions(cell_m: f64, terrain_m: f64) -> usize {
    let wanted = if terrain_m.is_finite() && terrain_m > 0.0 {
        (cell_m / terrain_m).ceil()
    } else {
        1.0
    };
    if !(cell_m.is_finite() && wanted.is_finite() && wanted >= 1.0) {
        return 1;
    }
    (wanted as usize).clamp(1, SHORE_MAX_DIVISIONS)
}

/// The sub-cells to a side of a cell of `cell_m` metres: one sample every [`SHORE_SAMPLE_M`],
/// at least one and at most [`SHORE_MAX_DIVISIONS`]; one for a size that is not a number.
pub fn shore_divisions(cell_m: f64) -> usize {
    let wanted = (cell_m / SHORE_SAMPLE_M).ceil();
    if !(cell_m.is_finite() && wanted.is_finite() && wanted >= 1.0) {
        return 1;
    }
    (wanted as usize).clamp(1, SHORE_MAX_DIVISIONS)
}

/// The meshes of the water layer: the water, and one mesh per band of damp ground.
pub struct RunoffMeshes {
    /// The sheet of the water, empty where no cell holds enough.
    pub water: MeshData,
    /// Each band of damp ground, empty where no cell falls in it.
    pub damp: Vec<MeshData>,
    /// How many cells are drawn as water, and how many as damp ground.
    pub water_cells: usize,
    pub damp_cells: usize,
    /// How many dry cells carry a piece of the shore: the part of a wet neighbour's sheet
    /// that crosses them.
    pub shore_cells: usize,
}

impl RunoffMeshes {
    /// How many triangles the layer is.
    pub fn triangles(&self) -> usize {
        let water = self.water.indices.len() / 3;
        water + self.damp.iter().map(|m| m.indices.len() / 3).sum::<usize>()
    }

    /// Takes the meshes of `other` into these: the layer's and the sheet's together, as one
    /// layer's ([`meshes_over`]).
    fn joined_with(mut self, other: RunoffMeshes) -> RunoffMeshes {
        self.water.append(&other.water);
        for (mine, theirs) in self.damp.iter_mut().zip(other.damp) {
            mine.append(&theirs);
        }
        self.water_cells = self.water_cells.saturating_add(other.water_cells);
        self.damp_cells = self.damp_cells.saturating_add(other.damp_cells);
        self.shore_cells = self.shore_cells.saturating_add(other.shore_cells);
        self
    }
}

/// The band a cell `wetness` soaked is drawn in: the highest whose bound it is over.
pub fn damp_band_of(wetness: f64) -> usize {
    let mut band = 0;
    for (i, edge) in DAMP_BANDS.iter().enumerate().skip(1) {
        if wetness >= *edge {
            band = i;
        }
    }
    band
}

fn empty_mesh() -> MeshData {
    MeshData {
        positions: Vec::new(),
        normals: Vec::new(),
        uvs: None,
        indices: Vec::new(),
    }
}

/// The water's mesh, empty: every vertex carries the depth of the water over the ground under
/// it, in metres, as its texture coordinate's x ([`push_vertex`]), as its material says
/// ([`water_material`]). Empty, it already has its coordinates, so the layer's water and the
/// sheet's keep theirs when they are joined ([`MeshData::append`] drops them when either
/// lacks them).
fn empty_water_mesh() -> MeshData {
    MeshData {
        positions: Vec::new(),
        normals: Vec::new(),
        uvs: Some(Vec::new()),
        indices: Vec::new(),
    }
}

/// A point of what is drawn over a cell: where it lies, and the depth of the water over the
/// ground there, metres (0 where the sheet meets the ground). The damp ground's carry 0.
#[derive(Clone, Copy)]
struct Point {
    at: [f64; 3],
    depth: f64,
}

/// Adds `point` to `mesh`, looking up: the water's mesh takes the depth as the vertex's
/// texture coordinate ([`empty_water_mesh`]), the damp ground's takes none.
fn push_vertex(mesh: &mut MeshData, point: Point) {
    let Point {
        at: [x, y, z],
        depth,
    } = point;
    mesh.positions.push([x as f32, y as f32, z as f32]);
    mesh.normals.push([0.0, 1.0, 0.0]);
    if let Some(uvs) = mesh.uvs.as_mut() {
        uvs.push([depth as f32, 0.0]);
    }
}

/// How many heights were asked of the ground since the count was last taken: of the terrain's
/// height field, and of the roads (a raycast, where a road holds the point). A count for the
/// gate of rule 18: the work of a tile is the heights it asks, at every vertex of a drape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HeightAsks {
    /// Heights asked of the terrain's height field.
    pub terrain: u64,
    /// Heights asked of the roads: raycasts.
    pub roads: u64,
}

thread_local! {
    static HEIGHTS_ASKED: std::cell::RefCell<HeightAsks> = const {
        std::cell::RefCell::new(HeightAsks {
            terrain: 0,
            roads: 0,
        })
    };
}

impl HeightAsks {
    /// The heights of both.
    pub fn all(self) -> u64 {
        self.terrain.saturating_add(self.roads)
    }

    /// These and `other` together.
    pub(crate) fn plus(self, other: HeightAsks) -> HeightAsks {
        HeightAsks {
            terrain: self.terrain.saturating_add(other.terrain),
            roads: self.roads.saturating_add(other.roads),
        }
    }
}

/// The heights asked since this was last called; the count starts from nought again.
pub fn take_height_asks() -> HeightAsks {
    HEIGHTS_ASKED.with_borrow_mut(std::mem::take)
}

/// The ground the layer is laid on: the height field, and the roads over it whose surface
/// stands where a road is ([`gamecraft_world::raycast_roads`]: the ground under it lifted by
/// the road's offset, sunk in its ruts).
#[derive(Clone, Copy)]
struct Ground<'a> {
    /// The height field of the terrain as the host has it.
    field: &'a HeightField,
    /// The roads that meet the part of the map the ground is made for, laid out once for all
    /// its heights: laid out anew at every height they were nearly all the time a tile took
    /// (until 2026-12-31).
    roads: &'a RoadSurfaces,
    /// The heights found so far, by the bits of their place: a corner is asked by the four
    /// cells around it, for the water and for every band.
    known: &'a RefCell<HashMap<[u64; 2], Option<f64>>>,
}

impl Ground<'_> {
    /// The height of the ground at `x`, `z`: a road's surface where one lies there (lifted at
    /// most [`ROAD_MAX_LIFT_M`]), else the height field's; `None` off the terrain. Found once
    /// for a place, and counted then in [`HeightAsks`].
    fn height_at(&self, x: f64, z: f64) -> Option<f64> {
        let place = [x.to_bits(), z.to_bits()];
        if let Some(height) = self.known.borrow().get(&place) {
            return *height;
        }
        let height = self.find(x, z);
        self.known.borrow_mut().insert(place, height);
        height
    }

    /// [`Self::height_at`] where it was not asked before.
    fn find(&self, x: f64, z: f64) -> Option<f64> {
        HEIGHTS_ASKED.with_borrow_mut(|asks| asks.terrain = asks.terrain.saturating_add(1));
        let ground = self.field.height_at(x, z).filter(|h| h.is_finite())?;
        if !self.roads.contains(x, z) {
            return Some(ground);
        }
        HEIGHTS_ASKED.with_borrow_mut(|asks| asks.roads = asks.roads.saturating_add(1));
        let top = ground + ROAD_MAX_LIFT_M;
        let hit = self
            .roads
            .below(self.field, [x, top, z], 2.0 * ROAD_MAX_LIFT_M);
        Some(match hit {
            Some((along, _)) => (top - along).max(ground),
            None => ground,
        })
    }
}

/// A cell of the layer as [`meshes_over`] lays it: where it is, the ground under its centre,
/// its level (that ground plus its depth), its depth and its soak.
#[derive(Clone, Copy)]
struct Held {
    cell: [i64; 2],
    centre: f64,
    level: f64,
    depth_m: f64,
    wetness: f64,
    /// The cell's water is a film: less of it than the ground rises and falls within the
    /// cell ([`relief_m`]), so its surface is the ground's own, draped: the real ground at a
    /// sample plus the depth there. Water deeper than the relief lies level, as a pond does.
    film: bool,
    /// The cell is one of the sheet's: its shore, like its film, is read at the terrain's own
    /// samples ([`film_divisions`]) and not at the fine layer's shore.
    sheet: bool,
}

/// Whether a cell says a depth and a soak that are numbers, the depth not under zero: one
/// that does not is no cell of the layer to the picture.
fn said(cell: &gamecraft_sim::RunoffViewCell) -> bool {
    cell.depth_m.is_finite() && cell.wetness.is_finite() && cell.depth_m >= 0.0
}

/// The side of a layer's cells, metres.
#[derive(Clone, Copy)]
struct CellSize {
    cell_m: f64,
}

/// The cells of `cells` over `ground` that have a finite depth and soak and whose centre lies
/// on the terrain, in the order they are given. A cell's level is the ground under its centre as the host has it, plus its depth.
/// With `drape` (the sheet's cells) a cell whose water is less than the ground's relief within
/// it is a film and follows the ground ([`Held::film`]); the layer's cells keep their shore.
fn held<'a>(
    cells: &'a [gamecraft_sim::RunoffViewCell],
    cell_m: f64,
    ground: &'a Ground<'_>,
    drape: bool,
) -> impl Iterator<Item = Held> + 'a {
    let half = 0.5 * cell_m;
    cells.iter().filter_map(move |cell| {
        if !said(cell) {
            return None;
        }
        let x = cell.cell[0] as f64 * cell_m + half;
        let z = cell.cell[1] as f64 * cell_m + half;
        let centre = ground.height_at(x, z).filter(|h| h.is_finite())?;
        let depth = cell.depth_m;
        let film = drape && depth < cell.relief_m;
        Some(Held {
            cell: cell.cell,
            centre,
            level: centre + depth,
            depth_m: depth,
            wetness: cell.wetness,
            film,
            sheet: drape,
        })
    })
}

/// The grid nodes at the corners of a cell, in the order its quad's corners are drawn: (x0,
/// z0), (x0, z1), (x1, z1), (x1, z0).
fn nodes(cell: [i64; 2]) -> [[i64; 2]; 4] {
    let [x, z] = cell;
    [
        [x, z],
        [x, z.saturating_add(1)],
        [x.saturating_add(1), z.saturating_add(1)],
        [x.saturating_add(1), z],
    ]
}

/// The cells of `held` around the grid node `node`, which is a corner of each.
fn around<'a>(held: &'a [Held], node: [i64; 2]) -> impl Iterator<Item = Held> + 'a {
    [-1, 0].into_iter().flat_map(move |dz| {
        [-1, 0].into_iter().filter_map(move |dx| {
            let cell = [node[0] + dx, node[1] + dz];
            held.binary_search_by(|h| h.cell.cmp(&cell))
                .ok()
                .and_then(|at| held.get(at).copied())
        })
    })
}

/// The water's surface at the grid node `node` of the layer's grid: the mean of the levels of
/// the cells that hold water around it (the node is a corner of each), and of `own` where it
/// is a corner of no other. Water stands at one level over a pond, so the cells of a pond
/// give every shared corner the same height and the pond is one surface without a seam.
fn surface_level(held: &[Held], node: [i64; 2], own: f64) -> f64 {
    let mut sum = 0.0;
    let mut count = 0usize;
    for h in around(held, node) {
        if h.depth_m > 0.0 {
            sum += h.level;
            count += 1;
        }
    }
    if count > 0 { sum / count as f64 } else { own }
}

/// The depth of the water at a grid `node`: the mean of the depths of the cells around it that
/// hold water, or `own` where none does. A film's surface is the ground at a point plus this.
fn surface_depth(held: &[Held], node: [i64; 2], own: f64) -> f64 {
    let mut sum = 0.0;
    let mut count = 0usize;
    for h in around(held, node) {
        if h.depth_m > 0.0 {
            sum += h.depth_m;
            count += 1;
        }
    }
    if count > 0 { sum / count as f64 } else { own }
}

/// The soak at the grid node `node`: the mean of the soak of the cells the layer holds around
/// it, and of `own` where it holds none.
fn wetness_at(held: &[Held], node: [i64; 2], own: f64) -> f64 {
    let mut sum = 0.0;
    let mut count = 0usize;
    for h in around(held, node) {
        sum += h.wetness;
        count += 1;
    }
    if count > 0 { sum / count as f64 } else { own }
}

/// The height of a corner of a cell's quad from the ground under the corner, the ground under
/// the cell's centre and the corner's node on the layer's grid, metres.
type Corner<'a> = dyn Fn(f64, [i64; 2]) -> f64 + 'a;

/// The depth of the water at a corner of a cell's quad from the ground under the corner and
/// the corner's node, metres.
type Depth<'a> = dyn Fn(f64, [i64; 2]) -> f64 + 'a;

/// What the quads of the damp ground say of a depth: none is written ([`push_vertex`]).
fn no_depth(_: f64, _: [i64; 2]) -> f64 {
    0.0
}

/// Adds one quad to `mesh`: the cell's square, each corner where `corner` says of the ground
/// under it and its node (a corner off the terrain takes the height of the cell's centre, so a
/// cell at the edge is drawn whole), carrying the water's `depth` over the ground under it,
/// never under zero.
fn quad(
    mesh: &mut MeshData,
    cell: Held,
    cell_m: f64,
    corner: &Corner<'_>,
    depth: &Depth<'_>,
    ground: &Ground<'_>,
) -> bool {
    let x0 = cell.cell[0] as f64 * cell_m;
    let z0 = cell.cell[1] as f64 * cell_m;
    let (x1, z1) = (x0 + cell_m, z0 + cell_m);
    let corners = [(x0, z0), (x0, z1), (x1, z1), (x1, z0)];
    let nodes = nodes(cell.cell);
    let mut points = Vec::with_capacity(4);
    for ((x, z), node) in corners.into_iter().zip(nodes) {
        let under = ground
            .height_at(x, z)
            .filter(|h| h.is_finite())
            .unwrap_or(cell.centre);
        let y = corner(under, node);
        let d = depth(under, node).max(0.0);
        if !(y.is_finite() && d.is_finite()) {
            return false;
        }
        points.push(Point {
            at: [x, y, z],
            depth: d,
        });
    }
    fan(mesh, &points)
}

/// A cell's square cut into `n` by `n` sub-cells, with the ground at every sample.
struct Field {
    n: usize,
    /// The cell's corner of the smallest coordinates.
    x0: f64,
    z0: f64,
    side: f64,
    /// The ground at each sample, row by row (z), then along x; a sample off the terrain
    /// takes the ground under the cell's centre, as the cell's quad would.
    ground: Vec<f64>,
}

impl Field {
    /// The field of the cell of `cell`, cut `n` to a side, with the ground at every sample
    /// from `ground_at` of the sample's place in the cell (`u`, `v`, 0 to 1) and in the
    /// world (`x`, `z`).
    fn over(
        cell: Held,
        cell_m: f64,
        n: usize,
        ground_at: impl Fn(f64, f64, f64, f64) -> f64,
    ) -> Field {
        let x0 = cell.cell[0] as f64 * cell_m;
        let z0 = cell.cell[1] as f64 * cell_m;
        let count = (n + 1) * (n + 1);
        let mut values = Vec::with_capacity(count);
        for j in 0..=n {
            for i in 0..=n {
                let [x, z] = place(x0, z0, cell_m, n, i, j);
                values.push(ground_at(
                    i as f64 / n.max(1) as f64,
                    j as f64 / n.max(1) as f64,
                    x,
                    z,
                ));
            }
        }
        Field {
            n,
            x0,
            z0,
            side: cell_m,
            ground: values,
        }
    }

    /// The field read from the ground at every sample; a sample off the terrain takes the
    /// ground under the cell's centre, as the cell's quad would.
    fn sampled(cell: Held, cell_m: f64, n: usize, ground: &Ground<'_>) -> Field {
        Field::over(cell, cell_m, n, |_, _, x, z| {
            ground
                .height_at(x, z)
                .filter(|h| h.is_finite())
                .unwrap_or(cell.centre)
        })
    }

    /// The field read at the cell's corners only, as its quad is: every sample lies on the
    /// bilinear surface through the four corners' heights.
    fn corners(cell: Held, cell_m: f64, n: usize, ground: &Ground<'_>) -> Field {
        let x0 = cell.cell[0] as f64 * cell_m;
        let z0 = cell.cell[1] as f64 * cell_m;
        let (x1, z1) = (x0 + cell_m, z0 + cell_m);
        let corners: [f64; 4] = [(x0, z0), (x0, z1), (x1, z1), (x1, z0)].map(|(x, z)| {
            ground
                .height_at(x, z)
                .filter(|h| h.is_finite())
                .unwrap_or(cell.centre)
        });
        Field::over(cell, cell_m, n, |u, v, _, _| bilinear(corners, u, v))
    }

    /// The ground at the sample `i` along x, `j` along z.
    fn at(&self, i: usize, j: usize) -> Option<f64> {
        self.ground.get(j * (self.n + 1) + i).copied()
    }

    /// Where the sample `i`, `j` lies.
    fn place(&self, i: usize, j: usize) -> [f64; 2] {
        place(self.x0, self.z0, self.side, self.n, i, j)
    }
}

/// Where the sample `i` along x, `j` along z lies in a cell of side `side` whose corner of the
/// smallest coordinates is (`x0`, `z0`), cut `n` to a side.
fn place(x0: f64, z0: f64, side: f64, n: usize, i: usize, j: usize) -> [f64; 2] {
    let step = side / n.max(1) as f64;
    [x0 + i as f64 * step, z0 + j as f64 * step]
}

/// What is drawn over a cell's [`Field`]: a value at every sample, drawn where it is above
/// zero, and the height of what is drawn there.
struct Samples<'a> {
    field: &'a Field,
    value: Vec<f64>,
    height: Vec<f64>,
    /// The surface read over the cell at every sample: the water's level, or the ground
    /// itself for the soak. Where the sheet crosses the ground, the two meet.
    level: Vec<f64>,
}

/// The corners' value at the share `u` along x and `v` along z of a cell.
fn bilinear(corners: [f64; 4], u: f64, v: f64) -> f64 {
    let [[c00, c01], [c10, c11]] = [[corners[0], corners[1]], [corners[3], corners[2]]];
    c00 * (1.0 - u) * (1.0 - v) + c10 * u * (1.0 - v) + c01 * (1.0 - u) * v + c11 * u * v
}

/// The share of a cell's own datum in the surface read over it, at the share `t` along a
/// side: all of it at the centre, none along the sides.
fn tent(t: f64) -> f64 {
    (1.0 - (2.0 * t - 1.0).abs()).max(0.0)
}

/// Whether the whole of a cell lies under the water's surface, which is `surface` at its
/// corners and `own` under its centre ([`read`]): read at those, and at the terrain's samples
/// inside the cell (at most [`SHORE_MAX_DIVISIONS`] to a side of them, spread over the cell
/// where there are more). A cell wholly under is one quad: where the ground pokes through the
/// sheet between those points, the terrain hides it. A sample off the terrain is under it.
fn wholly_under(ground: &Ground<'_>, cell: Held, cell_m: f64, surface: [f64; 4]) -> bool {
    let x0 = cell.cell[0] as f64 * cell_m;
    let z0 = cell.cell[1] as f64 * cell_m;
    let (x1, z1) = (x0 + cell_m, z0 + cell_m);
    if !(x0.is_finite() && cell_m.is_finite() && cell_m > 0.0) {
        return false;
    }
    let bump = cell.level - bilinear(surface, 0.5, 0.5);
    let under = |x: f64, z: f64| {
        let (u, v) = ((x - x0) / cell_m, (z - z0) / cell_m);
        let level = bilinear(surface, u, v) + bump * tent(u) * tent(v);
        ground.height_at(x, z).is_none_or(|g| g < level)
    };
    let corners = [(x0, z0), (x0, z1), (x1, z1), (x1, z0)];
    if !corners.into_iter().all(|(x, z)| under(x, z)) {
        return false;
    }
    // The terrain's samples inside the cell, where the ground is highest between the corners.
    let spacing = ground.field.cell_m();
    let min = ground.field.min();
    if !(spacing.is_finite() && spacing > 0.0) {
        return true;
    }
    let (cols, rows) = (ground.field.cols(), ground.field.rows());
    let first = |from: f64, origin: f64| ((from - origin) / spacing).ceil();
    let last = |to: f64, origin: f64, count: usize| {
        (((to - origin) / spacing).floor()).clamp(0.0, count.saturating_sub(1) as f64)
    };
    let span = |first: f64, last: f64| -> Option<(usize, usize)> {
        let first = first.clamp(0.0, f64::MAX);
        if !(first.is_finite() && last.is_finite() && first <= last) {
            return None;
        }
        Some((first as usize, last as usize))
    };
    let Some((col0, col1)) = span(first(x0, min[0]), last(x1, min[0], cols)) else {
        return true;
    };
    let Some((row0, row1)) = span(first(z0, min[1]), last(z1, min[1], rows)) else {
        return true;
    };
    let stride = |count: usize| count.div_ceil(SHORE_MAX_DIVISIONS).max(1);
    let (step_col, step_row) = (stride(col1 - col0 + 1), stride(row1 - row0 + 1));
    for row in (row0..=row1).step_by(step_row) {
        for col in (col0..=col1).step_by(step_col) {
            let (x, z) = (min[0] + col as f64 * spacing, min[1] + row as f64 * spacing);
            if !under(x, z) {
                return false;
            }
        }
    }
    true
}

/// Reads a surface over a cell's [`Field`], sample by sample: the surface is the bilinear one
/// through the cell's `corners` (in the order of [`nodes`]), met in the middle by the cell's
/// own datum `own`. So it is continuous over the cell's sides with its neighbours', and reads
/// each cell's own datum at its centre. Each sample yields its place `i` along x and `j` along
/// z, the surface there and the ground under it (not a number where there is none).
fn read(
    field: &Field,
    corners: [f64; 4],
    own: f64,
) -> impl Iterator<Item = (usize, usize, f64, f64)> + '_ {
    let n = field.n;
    let bump = own - bilinear(corners, 0.5, 0.5);
    (0..=n).flat_map(move |j| {
        (0..=n).map(move |i| {
            let (u, v) = (i as f64 / n.max(1) as f64, j as f64 / n.max(1) as f64);
            (
                i,
                j,
                bilinear(corners, u, v) + bump * tent(u) * tent(v),
                field.at(i, j).unwrap_or(f64::NAN),
            )
        })
    })
}

impl<'a> Samples<'a> {
    /// The water over a cell: its surface is `surface` at the corners (the water's level
    /// there) and `own` under the centre. The value is the surface over the ground, and the
    /// height is the sheet's: the lift over whichever is higher.
    fn water(field: &'a Field, surface: [f64; 4], own: f64) -> Samples<'a> {
        let mut samples = Samples {
            field,
            value: Vec::new(),
            height: Vec::new(),
            level: Vec::new(),
        };
        for (_, _, level, ground) in read(field, surface, own) {
            samples.value.push(level - ground);
            samples.height.push(level.max(ground) + LIFT_M);
            samples.level.push(level);
        }
        samples
    }

    /// A film of water over a cell ([`Held::film`]): the depth is `depths` at the corners and
    /// `own` under the centre, and the surface at a sample is the real ground there plus the
    /// depth there. So the film lies on the ground's every rise and hollow, and no bank shows
    /// dry where the depth is a film's, and no hollow is hidden under a level that is not there.
    fn film(field: &'a Field, depths: [f64; 4], own: f64) -> Samples<'a> {
        let mut samples = Samples {
            field,
            value: Vec::new(),
            height: Vec::new(),
            level: Vec::new(),
        };
        for (_, _, depth, ground) in read(field, depths, own) {
            let level = ground + depth.max(0.0);
            samples.value.push(level - ground);
            samples.height.push(level + LIFT_M);
            samples.level.push(level);
        }
        samples
    }

    /// The soak over a cell from the band whose bound is `from`: the corners hold the soak
    /// `corners`, the centre `own`. The value is the soak over the bound, and the height the
    /// ground's, with the lift.
    fn soak(field: &'a Field, corners: [f64; 4], own: f64, from: f64) -> Samples<'a> {
        let mut samples = Samples {
            field,
            value: Vec::new(),
            height: Vec::new(),
            level: Vec::new(),
        };
        for (_, _, soak, ground) in read(field, corners, own) {
            samples.value.push(soak - from);
            samples.height.push(ground + LIFT_M);
            samples.level.push(ground);
        }
        samples
    }

    /// Which samples are under what is drawn.
    fn mask(&self) -> Vec<bool> {
        self.value.iter().map(|v| *v > 0.0).collect()
    }
}

/// A sub-cell of a [`Field`]: where its four corners' samples are.
#[derive(Clone, Copy)]
struct SubCell {
    i: usize,
    j: usize,
    /// The samples in a row of the field.
    line: usize,
}

impl SubCell {
    /// The sample at corner `k` of the sub-cell (0: (i, j), 1: (i, j+1), 2: (i+1, j+1),
    /// 3: (i+1, j)); `k` counts round.
    fn sample(self, k: usize) -> Option<usize> {
        let (ci, cj) = match k % 4 {
            0 => (self.i, self.j),
            1 => (self.i, self.j + 1),
            2 => (self.i + 1, self.j + 1),
            _ => (self.i + 1, self.j),
        };
        cj.checked_mul(self.line).and_then(|at| at.checked_add(ci))
    }
}

fn is_wet(mask: &[bool], at: usize) -> bool {
    mask.get(at).copied().unwrap_or(false)
}

/// Where what is drawn crosses the edge between the samples `a` and `b` of `samples`, one of
/// them wet and the other dry: the straight crossing between their values, in the same place
/// from whichever side the edge is met, where the water is 0 deep. `None` where their values
/// give no crossing, or where it falls on the wet sample, which then stands for it.
fn crossing(samples: &Samples<'_>, mask: &[bool], a: usize, b: usize) -> Option<Point> {
    let (wa, wb) = (is_wet(mask, a), is_wet(mask, b));
    let (from, to) = if wa && !wb {
        (a, b)
    } else if wb && !wa {
        (b, a)
    } else {
        return None;
    };
    let v_from = samples.value.get(from).copied()?;
    let v_to = samples.value.get(to).copied()?;
    let t = v_from / (v_from - v_to);
    if !(t.is_finite() && t > 0.0 && t <= 1.0) {
        return None;
    }
    let line = samples.field.n + 1;
    let [xa, za] = samples.field.place(from % line, from / line);
    let [xb, zb] = samples.field.place(to % line, to / line);
    // Where the sheet meets the ground, the surface and the ground are one height there:
    // each read along the edge, not the corners' (the higher of the two at a dry one).
    let (l_from, l_to) = (
        samples.level.get(from).copied()?,
        samples.level.get(to).copied()?,
    );
    let (g_from, g_to) = (
        samples.field.ground.get(from).copied()?,
        samples.field.ground.get(to).copied()?,
    );
    let level = l_from + t * (l_to - l_from);
    let ground = g_from + t * (g_to - g_from);
    Some(Point {
        at: [
            xa + t * (xb - xa),
            level.max(ground) + LIFT_M,
            za + t * (zb - za),
        ],
        depth: 0.0,
    })
}

/// Draws over `mesh` the part of the cell of `samples` whose samples are in `mask`, by
/// marching squares on its sub-cells: around every wet corner, the polygon of its corners and
/// the crossings on the edges out of it, as a fan. A sub-cell with wet corners across each
/// other is two parts when its middle is dry, and one when it is not.
fn contour(mesh: &mut MeshData, samples: &Samples<'_>, mask: &[bool]) {
    let n = samples.field.n;
    let line = n + 1;
    // A sample's depth: the water over the ground there, which is what `value` is for water
    // and for a film (the soak's value is never written: the damp ground carries no depth).
    let point = |at: usize| -> Option<Point> {
        let [x, z] = samples.field.place(at % line, at / line);
        Some(Point {
            at: [x, samples.height.get(at).copied()?, z],
            depth: samples.value.get(at).copied()?,
        })
    };
    for j in 0..n {
        for i in 0..n {
            let sub = SubCell { i, j, line };
            let sample = |k: usize| sub.sample(k);
            let wet = |k: usize| sample(k).is_some_and(|at| is_wet(mask, at));
            let point = |k: usize| sample(k).and_then(point);
            let crossing = |k: usize| {
                sample(k).and_then(|a| sample(k + 1).and_then(|b| crossing(samples, mask, a, b)))
            };
            let corners = (0..4).filter(|k| wet(*k)).collect::<Vec<usize>>();
            let Some(first) = corners.first().copied() else {
                continue;
            };
            let across =
                corners.len() == 2 && (first + 2) % 4 == corners.get(1).copied().unwrap_or(first);
            if across {
                // Across: one part when the middle is wet, two when it is dry.
                let middle = (0..4)
                    .filter_map(|k| sample(k).and_then(|at| samples.value.get(at).copied()))
                    .sum::<f64>()
                    / 4.0;
                if middle <= 0.0 {
                    for k in corners {
                        let part: Vec<Point> = [point(k), crossing(k), crossing(k + 3)]
                            .into_iter()
                            .flatten()
                            .collect();
                        fan(mesh, &part);
                    }
                    continue;
                }
            }
            let mut poly = Vec::with_capacity(6);
            for step in 0..4 {
                let k = (first + step) % 4;
                if wet(k) {
                    poly.push(point(k));
                    if !wet(k + 1) {
                        poly.push(crossing(k));
                    }
                } else if wet(k + 1) {
                    poly.push(crossing(k));
                }
            }
            fan(mesh, &poly.iter().flatten().copied().collect::<Vec<_>>());
        }
    }
}

/// Adds triangles over the polygon `poly` to `mesh`, as a fan from its first corner, wound as
/// a quad's corners are wound; fewer than three points, or one whose place or depth is not a
/// number, draws nothing. Says whether it drew.
fn fan(mesh: &mut MeshData, poly: &[Point]) -> bool {
    let whole = |p: &Point| p.at.iter().all(|c| c.is_finite()) && p.depth.is_finite();
    if poly.len() < 3 || poly.iter().any(|p| !whole(p)) {
        return false;
    }
    let Ok(base) = u32::try_from(mesh.positions.len()) else {
        return false;
    };
    for p in poly {
        push_vertex(mesh, *p);
    }
    // A triangle from the first corner to every pair of neighbours after it.
    for k in 2..poly.len() {
        let (Ok(k), Ok(before)) = (u32::try_from(k), u32::try_from(k - 1)) else {
            return true;
        };
        let (Some(here), Some(previous)) = (base.checked_add(k), base.checked_add(before)) else {
            return true;
        };
        mesh.indices.extend_from_slice(&[base, previous, here]);
    }
    true
}

/// The samples of a dry cell whose value is above zero (where the sheet could lie) and that
/// join the sheet of the wet cells beside it: a flood over the samples above zero, from those
/// on the sides in `sides` (west, north, east, south), through the edges of the sub-cells and
/// through their middles where they are wet. The result is which samples lie under the piece
/// of sheet.
fn joined(field: &Field, value: &[f64], sides: &[bool; 4]) -> Vec<bool> {
    let n = field.n;
    let line = n + 1;
    let above = |at: usize| value.get(at).copied().unwrap_or(0.0) > 0.0;
    let mut reached = vec![false; line * line];
    let mut queue: Vec<usize> = Vec::new();
    let reach = |at: usize, reached: &mut Vec<bool>, queue: &mut Vec<usize>| {
        if let Some(r) = reached.get_mut(at)
            && !*r
            && above(at)
        {
            *r = true;
            queue.push(at);
        }
    };
    for (k, side) in sides.iter().enumerate() {
        if !*side {
            continue;
        }
        for s in 0..=n {
            // West: i = 0; north: j = n; east: i = n; south: j = 0.
            let (i, j) = match k {
                0 => (0, s),
                1 => (s, n),
                2 => (n, s),
                _ => (s, 0),
            };
            reach(j * line + i, &mut reached, &mut queue);
        }
    }
    while let Some(at) = queue.pop() {
        let (i, j) = (at % line, at / line);
        for (di, dj) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            let (Some(ni), Some(nj)) = (i.checked_add_signed(di), j.checked_add_signed(dj)) else {
                continue;
            };
            if ni <= n && nj <= n {
                reach(nj * line + ni, &mut reached, &mut queue);
            }
        }
        // Through the middle of each sub-cell the sample is a corner of, where the middle is
        // not dry between the two.
        for (si, sj) in [
            (i.checked_sub(1), Some(j)),
            (Some(i), j.checked_sub(1)),
            (i.checked_sub(1), j.checked_sub(1)),
            (Some(i), Some(j)),
        ] {
            let (Some(si), Some(sj)) = (si, sj) else {
                continue;
            };
            if si >= n || sj >= n {
                continue;
            }
            let sub = SubCell { i: si, j: sj, line };
            let here = match (i - si, j - sj) {
                (0, 0) => 0,
                (0, 1) => 1,
                (1, 1) => 2,
                _ => 3,
            };
            let corner = |k: usize| sub.sample(k);
            let Some(over) = corner(here + 2) else {
                continue;
            };
            let middle = (0..4)
                .filter_map(|k| corner(k).and_then(|at| value.get(at).copied()))
                .sum::<f64>()
                / 4.0;
            let open = middle > 0.0
                || [here + 1, here + 3]
                    .iter()
                    .any(|k| corner(*k).is_some_and(above));
            if open {
                reach(over, &mut reached, &mut queue);
            }
        }
    }
    reached
}

/// The neighbours of a cell on its four sides: west, north, east, south.
const SIDES: [[i64; 2]; 4] = [[-1, 0], [0, 1], [1, 0], [0, -1]];

/// The mean of the values, where there are any.
fn mean(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    Some(values.iter().sum::<f64>() / values.len() as f64)
}

/// The meshes of the layer as `view` holds it over `field`, its roads under it: the water from
/// [`DRAW_AT_M`] deep, a sheet that ends where its surface crosses the ground; and the damp
/// ground where the soak is at least the first band's (a cell with water included), in bands
/// that end where the soak crosses their bounds. A cell that holds too little water and is not
/// soaked is not drawn.
pub fn meshes_over(
    view: &RunoffView,
    field: &HeightField,
    roads: &[(&Entity, &Road)],
) -> RunoffMeshes {
    let roads = RoadSurfaces::near(roads, [f64::NEG_INFINITY; 2], [f64::INFINITY; 2]);
    let ground = Ground {
        field,
        roads: &roads,
        known: &RefCell::default(),
    };
    let cells: Vec<Held> = held(&view.cells, view.cell_m, &ground, false).collect();
    let layer = meshes_where(cells, view.cell_m, &ground, &|_| true);
    // The sheet by the same code, over its own cells and their size ([`RunoffView::sheet`]).
    match view.sheet.as_deref() {
        Some(sheet) if !sheet.cells.is_empty() => {
            let cells: Vec<Held> = held(&sheet.cells, sheet.cell_m, &ground, true).collect();
            layer.joined_with(meshes_where(cells, sheet.cell_m, &ground, &|_| true))
        }
        _ => layer,
    }
}

/// The part of a layer's meshes that the cells `mine` accepts draw: the water and the damp
/// ground of each such cell, and the piece of shore that crosses it. `cells` are the layer's
/// cells that say so and every cell beside one of them (a side or a corner): what a cell
/// draws is read from itself and those eight, so the parts of a layer cut along any line
/// are, together, the layer's meshes triangle for triangle ([`meshes_over`] accepts all).
fn meshes_where(
    mut cells: Vec<Held>,
    cell_m: f64,
    ground: &Ground<'_>,
    mine: &dyn Fn([i64; 2]) -> bool,
) -> RunoffMeshes {
    let view = CellSize { cell_m };
    let ground = *ground;
    cells.sort_by_key(|h| h.cell);
    let cells = cells.as_slice();
    let n = shore_divisions(view.cell_m);
    // A film is read at the terrain's own samples ([`film_divisions`]): no finer than the
    // ground it lies on, whatever the cell's size.
    let n_film = film_divisions(view.cell_m, ground.field.cell_m());
    let damp_from = DAMP_BANDS.first().copied().unwrap_or(1.0);
    let held_at = |cell: [i64; 2]| {
        cells
            .binary_search_by(|h| h.cell.cmp(&cell))
            .ok()
            .and_then(|at| cells.get(at).copied())
    };
    let drawn = |cell: [i64; 2]| held_at(cell).is_some_and(|h| h.depth_m >= DRAW_AT_M);
    let mut water = empty_water_mesh();
    let mut damp: Vec<MeshData> = DAMP_ALPHAS.iter().map(|_| empty_mesh()).collect();
    // The dry cells next to a drawn one, with their own sides they touch it on.
    let mut ring: Vec<([i64; 2], u8)> = Vec::new();
    let (mut water_cells, mut damp_cells) = (0, 0);
    for cell in cells {
        let wants_water = cell.depth_m >= DRAW_AT_M;
        let grid_nodes = nodes(cell.cell);
        if !mine(cell.cell) {
            // Another part's cell: only the shore it gives the cells beside it is of this one.
            if wants_water {
                for (k, step) in SIDES.iter().enumerate() {
                    let next = [
                        cell.cell[0].saturating_add(step[0]),
                        cell.cell[1].saturating_add(step[1]),
                    ];
                    if mine(next) && !drawn(next) {
                        ring.push((next, 1u8 << ((k + 2) % 4)));
                    }
                }
            }
            continue;
        }
        if wants_water {
            water_cells += 1;
            let surface: [f64; 4] = grid_nodes.map(|node| surface_level(cells, node, cell.level));
            if cell.film {
                // A film follows the ground: the real ground at every sample plus the depth
                // there, so no bank shows dry and no hollow is hidden (`Held::film`), read at
                // the terrain's samples ([`film_divisions`]).
                let depths: [f64; 4] =
                    grid_nodes.map(|node| surface_depth(cells, node, cell.depth_m));
                let grid = Field::sampled(*cell, view.cell_m, n_film, &ground);
                let samples = Samples::film(&grid, depths, cell.depth_m);
                let mask = samples.mask();
                if mask.iter().any(|&m| m) {
                    contour(&mut water, &samples, &mask);
                }
            } else if wholly_under(&ground, *cell, view.cell_m, surface) {
                // The water's depth at a corner: the surface there less the ground under it.
                quad(
                    &mut water,
                    *cell,
                    view.cell_m,
                    &|under, node| surface_level(cells, node, cell.level).max(under) + LIFT_M,
                    &|under, node| surface_level(cells, node, cell.level) - under,
                    &ground,
                );
            } else {
                // The shore runs through this cell: its ground is read at every sample. A
                // cell of the sheet reads them at the terrain's own level of detail
                // ([`film_divisions`]), as its film does: a road's 2 cm stands over a 12 mm
                // film and the water ends against it, but the shore needs the terrain's
                // samples to be read, not the fine layer's shore.
                let grid = Field::sampled(
                    *cell,
                    view.cell_m,
                    if cell.sheet { n_film } else { n },
                    &ground,
                );
                let samples = Samples::water(&grid, surface, cell.level);
                let mask = samples.mask();
                if mask.iter().any(|&m| m) {
                    contour(&mut water, &samples, &mask);
                }
            }
            for (k, step) in SIDES.iter().enumerate() {
                let next = [
                    cell.cell[0].saturating_add(step[0]),
                    cell.cell[1].saturating_add(step[1]),
                ];
                if !drawn(next) {
                    // Joined through the side the two share, which is the neighbour's
                    // opposite: its east, when this cell's west looks at it.
                    ring.push((next, 1u8 << ((k + 2) % 4)));
                }
            }
        }
        if cell.wetness >= damp_from {
            damp_cells += 1;
        }
        // The bands are read over every held cell, not the soaked ones only: the soak at a
        // cell's corners is the mean with the cells around it, so a band runs into the cells
        // beside the soaked ones. The surface read over a cell lies between its lowest and
        // its highest of corners and centre, so a band under all of them has nothing here and
        // one under none of them covers the cell.
        let soak: [f64; 4] = grid_nodes.map(|node| wetness_at(cells, node, cell.wetness));
        let lowest = soak
            .iter()
            .copied()
            .chain([cell.wetness])
            .fold(f64::INFINITY, f64::min);
        let highest = soak
            .iter()
            .copied()
            .chain([cell.wetness])
            .fold(f64::NEG_INFINITY, f64::max);
        if highest >= damp_from {
            let grid = Field::corners(*cell, view.cell_m, n, &ground);
            for (band, mesh) in damp.iter_mut().enumerate() {
                let Some(from) = DAMP_BANDS.get(band).copied() else {
                    continue;
                };
                if highest < from {
                    continue;
                }
                if lowest > from {
                    quad(
                        mesh,
                        *cell,
                        view.cell_m,
                        &|under, _| under + LIFT_M,
                        &no_depth,
                        &ground,
                    );
                    continue;
                }
                let samples = Samples::soak(&grid, soak, cell.wetness, from);
                let mask = samples.mask();
                if mask.iter().any(|&m| m) {
                    contour(mesh, &samples, &mask);
                }
            }
        }
    }
    // The shore: the piece of a wet neighbour's sheet that crosses each dry cell of the ring
    // and joins it. The cells are visited in order, a cell's sides joined.
    ring.sort_by_key(|(cell, _)| *cell);
    let mut shore_cells = 0;
    let mut at = 0;
    while let Some((cell, mut sides)) = ring.get(at).copied() {
        let mut next = at + 1;
        while ring.get(next).is_some_and(|(c, _)| *c == cell) {
            sides |= ring.get(next).map_or(0, |(_, s)| *s);
            next += 1;
        }
        at = next;
        if !mine(cell) {
            continue;
        }
        // The ground under its centre, as a held cell would have it.
        let half = 0.5 * view.cell_m;
        let x = cell[0] as f64 * view.cell_m + half;
        let z = cell[1] as f64 * view.cell_m + half;
        let Some(centre) = ground.height_at(x, z).filter(|h| h.is_finite()) else {
            continue;
        };
        // The levels of the drawn cells it touches: the surface beside a bank.
        let levels: Vec<f64> = SIDES
            .iter()
            .enumerate()
            .filter(|(k, _)| sides & (1 << *k) != 0)
            .filter_map(|(_, step)| {
                held_at([
                    cell[0].saturating_add(step[0]),
                    cell[1].saturating_add(step[1]),
                ])
            })
            .filter(|h| h.depth_m >= DRAW_AT_M)
            .map(|h| h.level)
            .collect();
        // A cell that holds a film too thin to draw by itself is the edge of the open water
        // beside it: its water is read like any cell's. A cell that holds nothing is a bank
        // the water laps only where its centre is over the surface beside it; one whose centre
        // is under that surface has not received the water that would stand there (a pond
        // still filling, a film kept to its course), and gets none.
        let (held, own) = match held_at(cell).filter(|h| h.depth_m > 0.0) {
            Some(film) => (film, film.level),
            None => {
                let Some(own) = mean(&levels).filter(|own| *own <= centre) else {
                    continue;
                };
                (
                    Held {
                        cell,
                        centre,
                        level: own,
                        depth_m: 0.0,
                        wetness: 0.0,
                        film: false,
                        sheet: false,
                    },
                    own,
                )
            }
        };
        // A film at the edge of the open water lies on the ground like its neighbours', at
        // the terrain's samples.
        let grid = Field::sampled(
            held,
            view.cell_m,
            if held.film { n_film } else { n },
            &ground,
        );
        let samples = if held.film {
            let depths: [f64; 4] = nodes(cell).map(|node| surface_depth(cells, node, held.depth_m));
            Samples::film(&grid, depths, held.depth_m)
        } else {
            let surface: [f64; 4] = nodes(cell).map(|node| surface_level(cells, node, own));
            Samples::water(&grid, surface, own)
        };
        let open: [bool; 4] = std::array::from_fn(|k| (sides >> k) & 1 == 1);
        let mask = joined(&grid, &samples.value, &open);
        if mask.iter().any(|&m| m) {
            contour(&mut water, &samples, &mask);
            shore_cells += 1;
        }
    }
    RunoffMeshes {
        water,
        damp,
        water_cells,
        damp_cells,
        shore_cells,
    }
}

/// [`meshes_over`] over a ground without roads.
pub fn meshes(view: &RunoffView, field: &HeightField) -> RunoffMeshes {
    meshes_over(view, field, &[])
}

/// The side of a tile of the layer, cells: the layer is drawn in square tiles of this many
/// cells to a side, each with its own meshes, so water that moves in one place is made again
/// there and nowhere else. Sixteen cells (64 m of the default 4 m cell): a puddle and its
/// soaked rim are one tile or two, and a flooded map of the layer's 32,768 cells is some
/// hundreds of tiles, of which a view meets a few dozen.
pub const TILE_CELLS: i64 = 16;

/// How many cells of out-of-date tiles a live frame's sync reads and makes again, at most
/// (the tile that takes it past this is the last of that sync; one tile is always made). A
/// puddle that runs is a few hundred cells and is level at every sync, as it was. Under a
/// long shower every held cell changes at every step of the simulation, by a micrometre: the
/// whole layer of 32,768 cells is then level again within 64 syncs, about a second, in which
/// a puddle rises a fiftieth of a millimetre. Chosen by the count and by pictures
/// (`tests/rain_cost.rs`): a picture taken while the tiles are brought level and the picture
/// of the layer made whole differ in no pixel under rain, and a renderer that only makes
/// pictures makes every tile at once.
pub const REDRAW_CELLS_PER_SYNC: usize = 512;

/// The most tiles a renderer that draws live frames makes again at one sync, beside the bound
/// in cells ([`REDRAW_CELLS_PER_SYNC`]): each tile is an upload of its meshes and an item
/// put in the place of another, whatever it holds, and the films of a shower are tiles of a
/// few cells each, a hundred of them within the bound in cells.
pub const REDRAW_TILES_PER_SYNC: usize = 16;

/// How many heights of the ground, of the terrain and of the roads together, a live frame's
/// sync asks to make tiles again, at most (the tile that takes it past this is the last of
/// that sync; one tile is always made). The bound in cells ([`REDRAW_CELLS_PER_SYNC`]) does
/// not bound the work: a soaked cell asks two heights and one the shore runs through
/// twenty-five, and a road under them as many again.
pub const REDRAW_HEIGHTS_PER_SYNC: u64 = 6144;

/// How many triangles of tiles made again a live frame's sync uploads, at most (as
/// [`REDRAW_HEIGHTS_PER_SYNC`]: the tile that takes it past this is the last): where a band of
/// soaked ground ends in every cell, as it does all over the map twice in a shower, a tile is
/// some thousands of them and they are most of what it costs.
pub const REDRAW_TRIANGLES_PER_SYNC: usize = 2048;

/// The most cells of a running world's layer a renderer looks at in one frame to find which
/// tiles draw and which changed ([`crate::WorldRenderer::follow_runoff`]); the tile it is
/// looking at is looked at whole. A full layer of 32,768 cells is walked within sixteen
/// frames, about a quarter of a second, whatever the simulation does to it meanwhile.
pub const LOOK_CELLS_PER_SYNC: usize = 2048;

/// The most tiles looked at in one frame, beside the bound in cells
/// ([`LOOK_CELLS_PER_SYNC`]): finding a tile and reading it is a fixed number of lookups in
/// the layer however few cells it holds.
pub const LOOK_TILES_PER_SYNC: usize = 64;

/// The tile a cell lies in. The tiles are centred on the layer's origin (cells -8 to 7 are
/// tile 0), so water around the middle of a small world is one tile.
pub fn tile_of(cell: [i64; 2]) -> [i64; 2] {
    let half = TILE_CELLS / 2;
    [
        cell[0].saturating_add(half).div_euclid(TILE_CELLS),
        cell[1].saturating_add(half).div_euclid(TILE_CELLS),
    ]
}

/// A tile's part of a layer: what its meshes are made from.
#[derive(Clone, Debug, PartialEq)]
pub struct TileCells {
    /// A fingerprint of the cells: two tiles with one fingerprint draw the same.
    pub signature: u64,
    /// The layer's cells in the tile and the ring of cells around it (a cell draws what it
    /// and the eight beside it say), in the order of their index.
    pub cells: Vec<gamecraft_sim::RunoffViewCell>,
    /// The side of one of those cells, metres: the layer's, or the sheet's for a tile of the
    /// sheet ([`RunoffView::sheet`]).
    pub cell_m: f64,
    /// Whether the tile is one of the sheet's, whose films follow the ground
    /// ([`Held::film`]); the layer's keep their shore.
    pub sheet: bool,
}

/// A tile of a layer: in which grid, the layer's or the sheet's, and where in it. The two
/// grids have cells of different sizes, so a tile of the one and a tile of the other may lie
/// over the same ground: they are different tiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TileKey {
    /// Whether the tile is one of the sheet's.
    pub sheet: bool,
    /// The tile, as [`tile_of`] numbers the tiles of a grid.
    pub at: [i64; 2],
}

/// The layer `view` cut into its tiles ([`TILE_CELLS`]): the tiles in which something is
/// drawn, each with the cells its meshes read. A cell draws when it holds water from
/// [`DRAW_AT_M`] deep or is soaked to the first of [`DAMP_BANDS`], and then its eight
/// neighbours may draw their share of its shore and its rim; a tile with no such cell in it
/// or beside it draws nothing and is not listed, so the films of a shower on a road, which
/// are most of a layer for minutes, cost one look each.
pub fn tiles(view: &RunoffView) -> std::collections::BTreeMap<TileKey, TileCells> {
    let mut tiles = grid_tiles(&view.cells, view.cell_m, false);
    if let Some(sheet) = view.sheet.as_deref() {
        for (key, tile) in grid_tiles(&sheet.cells, sheet.cell_m, true) {
            tiles.insert(key, tile);
        }
    }
    tiles
}

/// The tiles of one grid of `cell_m` cells ([`tiles`]), the layer's or the sheet's.
fn grid_tiles(
    cells: &[gamecraft_sim::RunoffViewCell],
    cell_m: f64,
    sheet: bool,
) -> std::collections::BTreeMap<TileKey, TileCells> {
    let damp_from = DAMP_BANDS.first().copied().unwrap_or(1.0);
    let key = |tile: [i64; 2]| TileKey { sheet, at: tile };
    // The tiles a cell is read by: its own, and those whose ring it lies in.
    let readers = |cell: [i64; 2]| {
        let low = tile_of([cell[0].saturating_sub(1), cell[1].saturating_sub(1)]);
        let high = tile_of([cell[0].saturating_add(1), cell[1].saturating_add(1)]);
        (low[0]..=high[0]).flat_map(move |x| (low[1]..=high[1]).map(move |z| [x, z]))
    };
    let mut tiles: std::collections::BTreeMap<TileKey, TileCells> =
        std::collections::BTreeMap::new();
    for cell in cells.iter().filter(|c| said(c)) {
        if cell.depth_m >= DRAW_AT_M || cell.wetness >= damp_from {
            for tile in readers(cell.cell) {
                tiles.entry(key(tile)).or_insert_with(|| TileCells {
                    signature: 0,
                    cells: Vec::new(),
                    cell_m,
                    sheet,
                });
            }
        }
    }
    if tiles.is_empty() {
        return tiles;
    }
    for cell in cells.iter().filter(|c| said(c)) {
        for tile in readers(cell.cell) {
            if let Some(tile) = tiles.get_mut(&key(tile)) {
                tile.cells.push(*cell);
            }
        }
    }
    for tile in tiles.values_mut() {
        tile.cells.sort_by_key(|c| c.cell);
        tile.signature = signature(cell_m, &tile.cells);
    }
    tiles
}

/// The fingerprint of the cells a tile's meshes are made from, in the order of their index,
/// on a layer of `cell_m` cells.
fn signature(cell_m: f64, cells: &[gamecraft_sim::RunoffViewCell]) -> u64 {
    let mut signature = 0xcbf2_9ce4_8422_2325_u64 ^ cell_m.to_bits();
    for cell in cells {
        for bits in [
            cell.cell[0] as u64,
            cell.cell[1] as u64,
            cell.depth_m.to_bits(),
            cell.wetness.to_bits(),
        ] {
            signature = (signature ^ bits).wrapping_mul(0x1000_0000_01b3);
        }
    }
    signature
}

/// How far the depth of a cell of a layer that is followed may move from what its tile was
/// made with before the tile is made again, metres: under a millimetre a sheet of water
/// does not look another. Under rain every held cell moves at every step of the simulation,
/// by micrometres.
pub const REDRAW_DEPTH_M: f64 = 0.001;

/// The same for deep water, as a share of the depth the tile was made with: the greater of
/// the two bounds holds, so a pond half a metre deep is made again when it moved a
/// centimetre.
pub const REDRAW_DEPTH_SHARE: f64 = 0.02;

/// How far the soak of a cell may move from what its tile was made with before the tile is
/// made again, of the 0 to 1 it runs through: the darkening of soaked ground fades over the
/// whole of a band ([`DAMP_BANDS`]).
pub const REDRAW_WETNESS: f64 = 0.02;

/// Whether the cells `now` of a tile would show another picture than the cells `drawn` it
/// was made from: other cells, a cell that began or ended to draw as water
/// ([`DRAW_AT_M`]) or went into another band of soaked ground ([`DAMP_BANDS`]), a depth that
/// moved by more than [`REDRAW_DEPTH_M`] or [`REDRAW_DEPTH_SHARE`] of what was drawn, or a
/// soak that moved by more than [`REDRAW_WETNESS`]. Measured against what was drawn, not
/// against the step before, so that small steps add up until they show.
pub fn shows(
    drawn: &[gamecraft_sim::RunoffViewCell],
    now: &[gamecraft_sim::RunoffViewCell],
) -> bool {
    drawn.len() != now.len()
        || drawn.iter().zip(now).any(|(was, is)| {
            was.cell != is.cell
                || class(was) != class(is)
                || depth_moved(was, is)
                || soak_moved(was, is)
        })
}

/// What a cell draws as: whether as water, and in how many bands of soaked ground.
fn class(cell: &gamecraft_sim::RunoffViewCell) -> (bool, usize) {
    let bands = DAMP_BANDS.iter().filter(|from| cell.wetness >= **from);
    (cell.depth_m >= DRAW_AT_M, bands.count())
}

fn depth_moved(was: &gamecraft_sim::RunoffViewCell, is: &gamecraft_sim::RunoffViewCell) -> bool {
    let bound = REDRAW_DEPTH_M.max(REDRAW_DEPTH_SHARE * was.depth_m);
    (was.depth_m - is.depth_m).abs() > bound
}

fn soak_moved(was: &gamecraft_sim::RunoffViewCell, is: &gamecraft_sim::RunoffViewCell) -> bool {
    (was.wetness - is.wetness).abs() > REDRAW_WETNESS
}

/// Whether a tile made from the cells `drawn` must be made again now that they are `now`:
/// they show another picture ([`shows`]), and what moved is read by something that is drawn.
/// The water's surface reads the depths of a drawn cell and of the cells within two of it (its
/// shore's corners), and the soaked ground ends where the soak crosses a band's bound, which
/// is between cells of different bands. So the depth of a film with no water within two cells
/// draws nothing, and a soak that moves among cells of its own band leaves the ground as dark
/// as it was: under a shower that soaks a whole map that is nearly every tile, dozens of
/// times over.
pub fn remakes(
    drawn: &[gamecraft_sim::RunoffViewCell],
    now: &[gamecraft_sim::RunoffViewCell],
) -> bool {
    if !shows(drawn, now) {
        return false;
    }
    let same = drawn.len() == now.len()
        && drawn
            .iter()
            .zip(now)
            .all(|(was, is)| was.cell == is.cell && class(was) == class(is));
    if !same {
        return true;
    }
    let Some((first, whole)) = now.first().map(|cell| (cell.cell, class(cell))) else {
        return false;
    };
    // Soaked alike and without water, as most tiles are at most times: nothing to look for.
    if !whole.0 && now.iter().all(|cell| class(cell) == whole) {
        return false;
    }
    // The classes of the cells on the square they lie in, a tile and its ring.
    let low = now.iter().fold(first, |low, cell| {
        [low[0].min(cell.cell[0]), low[1].min(cell.cell[1])]
    });
    let side = TILE_CELLS + 2;
    let place = |x: i64, z: i64| -> Option<usize> {
        let (dx, dz) = (x.checked_sub(low[0])?, z.checked_sub(low[1])?);
        let inside = (0..side).contains(&dx) && (0..side).contains(&dz);
        inside.then(|| usize::try_from(dx * side + dz).ok())?
    };
    let mut classes = vec![None; usize::try_from(side * side).unwrap_or(0)];
    for cell in now {
        let at = place(cell.cell[0], cell.cell[1]);
        let Some(slot) = at.and_then(|at| classes.get_mut(at)) else {
            // Wider than a tile: not a tile's cells.
            return true;
        };
        *slot = Some(class(cell));
    }
    let around = |cell: [i64; 2]| {
        let (classes, place) = (&classes, &place);
        (-2..=2).flat_map(move |dx| {
            (-2..=2).filter_map(move |dz| {
                let at = place(cell[0].checked_add(dx)?, cell[1].checked_add(dz)?)?;
                classes.get(at).copied().flatten()
            })
        })
    };
    drawn.iter().zip(now).any(|(was, is)| {
        let (_, bands) = class(is);
        (depth_moved(was, is) && around(is.cell).any(|(water, _)| water))
            || (soak_moved(was, is) && around(is.cell).any(|(_, other)| other != bands))
    })
}

/// The first and the last index along one axis of the cells of the tile `tile` along it:
/// [`TILE_CELLS`] cells, of which [`tile_of`] gives `tile`.
pub fn tile_span(tile: i64) -> (i64, i64) {
    let first = tile
        .saturating_mul(TILE_CELLS)
        .saturating_sub(TILE_CELLS / 2);
    (first, first.saturating_add(TILE_CELLS - 1))
}

/// One tile's part of a layer of `cell_m` cells, from the cells its meshes read: those of
/// the tile and of the ring of cells around it, in the order of their index. What [`tiles`]
/// lists for the tile, signature for signature, found without the rest of the layer; `None`
/// where no cell among them draws, as a tile [`tiles`] does not list.
pub fn tile_cut(
    cell_m: f64,
    sheet: bool,
    cells: Vec<gamecraft_sim::RunoffViewCell>,
) -> Option<TileCells> {
    let damp_from = DAMP_BANDS.first().copied().unwrap_or(1.0);
    let cells: Vec<gamecraft_sim::RunoffViewCell> = cells.into_iter().filter(said).collect();
    cells
        .iter()
        .any(|cell| cell.depth_m >= DRAW_AT_M || cell.wetness >= damp_from)
        .then(|| TileCells {
            signature: signature(cell_m, &cells),
            cells,
            cell_m,
            sheet,
        })
}

/// The meshes of the tile `tile` of a layer of `cells.cell_m` cells, from its cells
/// ([`tiles`]): what the cells of the tile draw. The tiles' meshes together are the layer's
/// ([`meshes_over`]), triangle for triangle; the sheet's tiles are the sheet's
/// ([`meshes_where`], by the same code, over the sheet's wider cells: the water's surface is
/// read at every sample from the cells around it, so no square of a cell shows).
pub fn tile_meshes(
    tile: [i64; 2],
    cells: &TileCells,
    field: &HeightField,
    roads: &[(&Entity, &Road)],
) -> RunoffMeshes {
    // The roads that meet the tile and the ring of cells around it, found once.
    let (first_x, last_x) = tile_span(tile[0]);
    let (first_z, last_z) = tile_span(tile[1]);
    let lo = [
        (first_x as f64 - 1.0) * cells.cell_m,
        (first_z as f64 - 1.0) * cells.cell_m,
    ];
    let hi = [
        (last_x as f64 + 2.0) * cells.cell_m,
        (last_z as f64 + 2.0) * cells.cell_m,
    ];
    let roads = RoadSurfaces::near(roads, lo, hi);
    let ground = Ground {
        field,
        roads: &roads,
        known: &RefCell::default(),
    };
    let held: Vec<Held> = held(&cells.cells, cells.cell_m, &ground, cells.sheet).collect();
    meshes_where(held, cells.cell_m, &ground, &|cell| tile_of(cell) == tile)
}

/// The water the document keeps (`runoff.cells`), as [`meshes`] reads it: `None` where the
/// document keeps none. The view's `level_m` is the depth (the renderer lays the water on the
/// height field itself) and its `revision` is a fingerprint of the cells, so a renderer makes
/// its picture again when they change.
pub fn document_view(world: &World) -> Option<Arc<gamecraft_sim::RunoffView>> {
    let kept = world
        .runoff
        .as_ref()
        .filter(|k| !k.cells.is_empty() || !k.sheet.is_empty())?;
    let cells: Box<[gamecraft_sim::RunoffViewCell]> = kept
        .cells
        .iter()
        .map(|cell| gamecraft_sim::RunoffViewCell {
            cell: cell.cell,
            level_m: cell.depth_m,
            depth_m: cell.depth_m,
            wetness: cell.wetness,
            relief_m: 0.0,
        })
        .collect();
    let mut revision = 0xcbf2_9ce4_8422_2325_u64;
    let sheet = kept.sheet_cell_size().map(|cell_m| {
        let cells: Box<[gamecraft_sim::RunoffViewCell]> = kept
            .sheet
            .iter()
            .map(|cell| gamecraft_sim::RunoffViewCell {
                cell: cell.cell,
                level_m: cell.depth_m,
                depth_m: cell.depth_m,
                wetness: cell.wetness,
                relief_m: 0.0,
            })
            .collect();
        (cell_m, cells)
    });
    for cell in cells
        .iter()
        .chain(sheet.iter().flat_map(|(_, cells)| cells.iter()))
    {
        for bits in [
            cell.cell[0] as u64,
            cell.cell[1] as u64,
            cell.depth_m.to_bits(),
            cell.wetness.to_bits(),
        ] {
            revision = (revision ^ bits).wrapping_mul(0x1000_0000_01b3);
        }
    }
    // The sheet a kept run left, at its own size.
    let sheet = sheet.map(|(cell_m, cells)| Box::new(gamecraft_sim::SheetView { cell_m, cells }));
    Some(Arc::new(RunoffView {
        cell_m: kept.cell_size(),
        origin: Default::default(),
        revision,
        cells,
        sheet,
    }))
}

/// The material of the water: VisionCraft's water, translucent, so the ground shows through a
/// puddle, told that the mesh carries the depth of the water at every vertex
/// ([`empty_water_mesh`]): a film has no waves of its own and the ground is seen through it,
/// and water from the whole depth on is drawn as ever. A pond or a river the document places
/// ([`crate::water::pond_material`]) carries no depth and keeps its picture.
pub fn water_material() -> vc::Material {
    vc::Material {
        base_color: [
            WATER_COLOUR[0],
            WATER_COLOUR[1],
            WATER_COLOUR[2],
            WATER_ALPHA,
        ],
        roughness: 0.05,
        surface: vc::Surface::Water,
        water_depth_in_u: true,
        ..vc::Material::default()
    }
}

/// The material of band `band` of damp ground: its darkening, as opaque as the band's share
/// of the stack of bands over the same ground makes it ([`DAMP_ALPHAS`]), blended, smoother
/// than dry ground.
pub fn damp_material(band: usize) -> vc::Material {
    let dark = DAMP_ALPHAS.get(band).copied().unwrap_or(1.0);
    let under = band
        .checked_sub(1)
        .and_then(|b| DAMP_ALPHAS.get(b).copied())
        .unwrap_or(0.0);
    let alpha = if under < 1.0 {
        ((dark - under) / (1.0 - under)).clamp(0.0, 1.0)
    } else {
        0.0
    };
    vc::Material {
        base_color: [DAMP_COLOUR[0], DAMP_COLOUR[1], DAMP_COLOUR[2], alpha],
        metallic: 0.0,
        roughness: 0.45,
        alpha_mode: vc::AlphaMode::Blend,
        double_sided: false,
        puddles: false,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_sim::RunoffViewCell;

    /// A flat height field, 64 m square at y = 0, sampled every 2 m.
    fn flat() -> HeightField {
        gamecraft_world::Terrain {
            size_m: 64.0,
            cell_m: 2.0,
            source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
            ..gamecraft_world::Terrain::default()
        }
        .build()
        .unwrap()
    }

    #[test]
    fn small_steps_of_a_depth_add_up_until_they_show() {
        let cell = |depth_m: f64, wetness: f64| RunoffViewCell {
            cell: [3, 4],
            level_m: depth_m,
            depth_m,
            wetness,
            relief_m: 0.0,
        };
        // A sheet 2 cm deep rising by 0.15 mm a step: no step shows against the one
        // before, and the seventh shows against what was drawn.
        let drawn = [cell(0.02, 0.3)];
        let mut before = drawn;
        let mut shown_at = None;
        for step in 1..=20 {
            let now = [cell(0.02 + 0.00015 * f64::from(step), 0.3)];
            assert!(!shows(&before, &now), "one step does not show");
            if shown_at.is_none() && shows(&drawn, &now) {
                shown_at = Some(step);
            }
            before = now;
        }
        assert_eq!(shown_at, Some(7));
        // Deep water moves by a share of its depth before it shows.
        assert!(!shows(&[cell(0.5, 1.0)], &[cell(0.509, 1.0)]));
        assert!(shows(&[cell(0.5, 1.0)], &[cell(0.511, 1.0)]));
        // A cell that begins to draw, another band of soak, a soak that moved, another cell
        // and another count of cells show, however little moved.
        assert!(shows(
            &[cell(DRAW_AT_M - 1e-6, 0.0)],
            &[cell(DRAW_AT_M, 0.0)]
        ));
        assert!(shows(&[cell(0.0, 0.099)], &[cell(0.0, 0.1)]));
        assert!(!shows(&[cell(0.0, 0.3)], &[cell(0.0, 0.319)]));
        assert!(shows(&[cell(0.0, 0.3)], &[cell(0.0, 0.321)]));
        let other = RunoffViewCell {
            cell: [3, 5],
            ..cell(0.02, 0.3)
        };
        assert!(shows(&drawn, &[other]));
        assert!(shows(&drawn, &[cell(0.02, 0.3), other]));
        assert!(!shows(&drawn, &drawn));
    }

    /// A tile is made again only for what it draws: where [`remakes`] says that nothing drawn
    /// reads what moved, the meshes of the cells before and after are the same to the bit; and
    /// where water or a band's end is within two cells of what moved, it is made again.
    #[test]
    fn a_tile_is_made_again_only_for_what_it_draws() {
        // A tile and its ring: soaked to `soak`, a film of `film`; a puddle and a drier
        // patch in two corners.
        let tile = |soak: f64, film: f64, puddle: f64, patch: f64| -> Vec<RunoffViewCell> {
            (-9..=8)
                .flat_map(|x| (-9..=8).map(move |z| (x, z)))
                .map(|(x, z)| {
                    let depth = if x >= 5 && z >= 5 { puddle } else { film };
                    let wet = if x <= -6 && z <= -6 { patch } else { soak };
                    cell(x, z, depth, wet)
                })
                .collect()
        };
        let made = |cells: &[RunoffViewCell]| {
            let cut = tile_cut(4.0, false, cells.to_vec()).unwrap();
            let m = tile_meshes([0, 0], &cut, &flat(), &[]);
            let of = |m: &MeshData| (m.positions.clone(), m.uvs.clone(), m.indices.clone());
            (of(&m.water), m.damp.iter().map(of).collect::<Vec<_>>())
        };
        // All in one band, films only: the soak and the films may move as they like.
        let (was, is) = (tile(0.2, 0.0, 0.001, 0.2), tile(0.4, 0.003, 0.004, 0.45));
        assert!(shows(&was, &is));
        assert!(!remakes(&was, &is));
        assert_eq!(made(&was), made(&is));
        // The films far from a puddle that stands, and the soak far from the patch's edge.
        let was = tile(0.6, 0.0, 0.05, 0.2);
        let mut is = was.clone();
        for c in is.iter_mut().filter(|c| c.cell[0] <= 2 && c.cell[0] >= -3) {
            c.depth_m = 0.003;
            c.wetness = 0.9;
        }
        assert!(shows(&was, &is));
        assert!(!remakes(&was, &is));
        assert_eq!(made(&was), made(&is));
        // The puddle rises, a film beside it does, the patch's soak or that beside it moves,
        // a cell comes into another band: made again, for the picture is another.
        let moved = |at: [i64; 2], depth: f64, wet: f64| {
            let mut is = was.clone();
            for c in is.iter_mut().filter(|c| c.cell == at) {
                c.depth_m = depth;
                c.wetness = wet;
            }
            is
        };
        for is in [
            moved([6, 6], 0.06, 0.6),
            moved([4, 6], 0.004, 0.6),
            moved([-6, -7], 0.0, 0.3),
            moved([-5, -7], 0.0, 0.7),
            moved([0, 0], 0.0, 0.4),
        ] {
            assert!(remakes(&was, &is));
            assert_ne!(made(&was), made(&is));
        }
        // Cells that came and went, and more than a tile's.
        assert!(remakes(&was, was.get(1..).unwrap()));
        assert!(!remakes(&was, &was));
        assert!(!remakes(&[], &[]));
        let wide = [cell(0, 0, 0.0, 0.2), cell(i64::MAX, i64::MIN, 0.0, 0.6)];
        let wider = [cell(0, 0, 0.0, 0.3), cell(i64::MAX, i64::MIN, 0.0, 0.6)];
        assert!(remakes(&wide, &wider));
    }

    fn view(cells: Vec<RunoffViewCell>) -> RunoffView {
        RunoffView {
            cell_m: 4.0,
            origin: Default::default(),
            revision: 0,
            cells: cells.into_boxed_slice(),
            sheet: None,
        }
    }

    fn cell(ix: i64, iz: i64, depth_m: f64, wetness: f64) -> RunoffViewCell {
        RunoffViewCell {
            cell: [ix, iz],
            level_m: depth_m,
            depth_m,
            wetness,
            relief_m: 0.0,
        }
    }

    #[test]
    fn water_is_drawn_from_five_millimetres_and_damp_ground_from_a_tenth() {
        let field = flat();
        let meshes = meshes(
            &view(vec![
                cell(0, 0, 0.05, 0.0),
                cell(1, 0, 0.004, 0.3),
                cell(2, 0, 0.0, 0.6),
                cell(3, 0, 0.0, 0.05),
                cell(0, 1, 0.2, 0.7),
            ]),
            &field,
        );
        assert_eq!(meshes.water_cells, 2);
        assert_eq!(meshes.damp_cells, 3);
        // The bands lie one over the other and end where the soak, read at each cell's centre
        // and at the mean of the cells around each corner, crosses their bounds: a cell soaked
        // to 0.6 next to drier ones is dark at its centre and light at its dry corner, and a
        // cell soaked to 0.3 is light only.
        let (light, dark) = (meshes.damp.first().unwrap(), meshes.damp.get(1).unwrap());
        for at in [[6.0, 2.0], [10.0, 2.0], [2.0, 6.0], [11.9, 3.9], [3.5, 3.5]] {
            assert!(covers(light, at[0], at[1]), "the light band misses {at:?}");
        }
        for at in [[14.0, 2.0], [0.5, 0.5]] {
            assert!(!covers(light, at[0], at[1]), "the light band covers {at:?}");
        }
        // Dark around the centres of the cells soaked over half, not towards their drier
        // corners.
        for at in [[9.0, 2.0], [10.0, 2.0], [2.0, 6.0], [3.9, 6.0]] {
            assert!(covers(dark, at[0], at[1]), "the dark band misses {at:?}");
        }
        for at in [
            [6.0, 2.0],
            [0.5, 4.5],
            [3.5, 3.5],
            [8.5, 2.0],
            [11.9, 0.1],
            [11.9, 3.9],
        ] {
            assert!(!covers(dark, at[0], at[1]), "the dark band covers {at:?}");
        }
        // The water of the first cell lies 5 cm and the lift above the ground at its corners.
        let y = meshes
            .water
            .positions
            .first()
            .map(|p| p[1])
            .unwrap_or(f32::NAN);
        assert!((f64::from(y) - 0.05 - LIFT_M).abs() < 1e-6, "{y}");
        let first = meshes.water.positions.first().map(|p| [p[0], p[2]]);
        assert_eq!(first, Some([0.0, 0.0]));
        // The cell with 4 mm beside the puddle draws no film of its own, but it holds water
        // under the puddle's surface: it is the puddle's edge, covered by the surface read
        // over it (the mean with the puddle at the shared corners, its own level between).
        assert_eq!(meshes.shore_cells, 1);
        assert!(
            covers(&meshes.water, 6.0, 2.0),
            "the puddle's edge is not drawn"
        );
        assert!(
            !covers(&meshes.water, 10.0, 2.0),
            "water in the dry cell beyond"
        );
    }

    #[test]
    fn a_cell_at_the_edge_is_drawn_whole_and_one_off_the_terrain_not_at_all() {
        let field = flat();
        // The field spans x and z from -32 to 32: cell [7, 7] runs to the edge, [8, 8] lies
        // off it, [7, 8] has its centre off it.
        let meshes = meshes(
            &view(vec![
                cell(7, 7, 0.1, 0.0),
                cell(8, 8, 0.1, 0.0),
                cell(7, 8, 0.1, 0.0),
                cell(-9, 0, 0.1, 0.0),
            ]),
            &field,
        );
        assert_eq!(meshes.water_cells, 1);
        assert_eq!(meshes.water.indices.len(), 6);
        let ys: Vec<f32> = meshes.water.positions.iter().map(|p| p[1]).collect();
        assert!(
            ys.iter()
                .all(|y| (f64::from(*y) - 0.1 - LIFT_M).abs() < 1e-6),
            "{ys:?}"
        );
    }

    /// A field sloping 5 % down towards +x: 64 m square, 2 m cells, `0.05 * x` high.
    fn slope() -> HeightField {
        let nodes = 33;
        let heights: Vec<f64> = (0..nodes)
            .flat_map(|_| (0..nodes).map(|col| 0.05 * (col as f64 * 2.0 - 32.0)))
            .collect();
        gamecraft_world::Terrain {
            size_m: 64.0,
            cell_m: 2.0,
            source: gamecraft_world::TerrainSource::Grid {
                cols: nodes as u32,
                rows: nodes as u32,
                heights: heights.into(),
            },
            ..gamecraft_world::Terrain::default()
        }
        .build()
        .unwrap()
    }

    #[test]
    fn a_pond_is_one_flat_surface_and_a_film_follows_the_slope() {
        let field = slope();
        let mut view = view(vec![
            // A pond: three cells along the slope (their centres 0.1 m apart on the 5 % slope,
            // at -0.05, 0.05 and 0.15) filled to the one level of 1.45.
            cell(-1, 0, 1.5, 1.0),
            cell(0, 0, 1.4, 1.0),
            cell(1, 0, 1.3, 1.0),
            // A film running down the slope, a row away: the same depth in each, as a uniform
            // sheet.
            cell(-1, 3, 0.01, 0.5),
            cell(0, 3, 0.01, 0.5),
            cell(1, 3, 0.01, 0.5),
        ]);
        view.cell_m = 2.0;
        let meshes = meshes(&view, &field);
        assert_eq!(meshes.water_cells, 6);
        // The height of corner `k` (0: x0 z0, 1: x0 z1, 2: x1 z1, 3: x1 z0) of the quad whose
        // first corner is `at`.
        let y = |at: [f64; 2], k: usize| {
            meshes
                .water
                .positions
                .chunks(4)
                .find(|q| [f64::from(q[0][0]), f64::from(q[0][2])] == at)
                .and_then(|q| q.get(k))
                .map(|p| f64::from(p[1]))
                .unwrap_or(f64::NAN)
        };
        // The pond: every corner of the three cells (x from -2, 0 and 2) at the one level, the
        // lift over it.
        let level = -0.05 + 1.5 + LIFT_M;
        for x0 in [-2.0, 0.0, 2.0] {
            for k in 0..4 {
                let got = y([x0, 0.0], k);
                assert!((got - level).abs() < 1e-5, "cell at {x0} corner {k}: {got}");
            }
        }
        // The film (z from 6): each interior corner is the mean of the grounds of the cells
        // around it, so the quad follows the ground, the depth and the lift over it: the first
        // cell's corners at x = -2 (0.1 below its centre, with no cell to the left: its own
        // level) and x = 0 (the grounds of the two cells around it: 0).
        assert!((y([-2.0, 6.0], 0) - (-0.05 + 0.01 + LIFT_M)).abs() < 1e-5);
        assert!((y([-2.0, 6.0], 2) - (0.0 + 0.01 + LIFT_M)).abs() < 1e-5);
        assert!((y([0.0, 6.0], 0) - (0.0 + 0.01 + LIFT_M)).abs() < 1e-5);
        assert!((y([0.0, 6.0], 2) - (0.1 + 0.01 + LIFT_M)).abs() < 1e-5);
        // The third cell of the film ends inside it, where the ground rises over the level
        // (at x = 3.2 along the middle): the sheet does not lie on the bank up to the cell's
        // corner, and the cells beside it, whose centres are under its level, get no water.
        let most = meshes
            .water
            .positions
            .iter()
            .filter(|p| f64::from(p[2]) >= 6.0)
            .map(|p| f64::from(p[0]))
            .fold(0.0, f64::max);
        assert!((most - 3.2).abs() < 1e-6, "the film reaches x = {most}");
        assert!(
            !covers(&meshes.water, 3.8, 5.0),
            "water in the dry cell beside the film"
        );
        assert_eq!(meshes.shore_cells, 0);
    }

    /// A plane rising to the north at 5 %, 2 km wide, sampled every 8 m: a map with a sheet.
    fn wide_slope() -> HeightField {
        let nodes = 513;
        let size = 2048.0;
        let step = size / (nodes - 1) as f64;
        let heights: Vec<f64> = (0..nodes)
            .flat_map(|row| (0..nodes).map(move |_| 0.05 * (-0.5 * size + row as f64 * step)))
            .collect();
        gamecraft_world::Terrain {
            size_m: size,
            cell_m: 8.0,
            source: gamecraft_world::TerrainSource::Grid {
                cols: nodes as u32,
                rows: nodes as u32,
                heights: heights.into(),
            },
            ..gamecraft_world::Terrain::default()
        }
        .build()
        .unwrap()
    }

    #[test]
    fn the_sheet_is_drawn_by_the_layer_s_code_and_no_square_of_a_cell_shows() {
        let field = wide_slope();
        // The sheet: 16 m cells over the whole map, each with a film of 1 cm, as the
        // simulation leaves it under rain (`docs/design/run-water.md`, *The sheet*).
        let cell_m = 16.0;
        let mut cells = Vec::new();
        for ix in -64..64 {
            for iz in -64..64 {
                let ground = 0.05 * (iz as f64 + 0.5) * cell_m;
                cells.push(RunoffViewCell {
                    cell: [ix, iz],
                    level_m: ground + 0.01,
                    depth_m: 0.01,
                    wetness: 0.0,
                    relief_m: 0.0,
                });
            }
        }
        let view = RunoffView {
            cell_m: 4.0,
            origin: Default::default(),
            revision: 0,
            cells: Box::new([]),
            sheet: Some(Box::new(gamecraft_sim::SheetView {
                cell_m,
                cells: cells.into_boxed_slice(),
            })),
        };
        assert!(!view.is_empty());
        let meshes = meshes(&view, &field);
        assert_eq!(meshes.water_cells, 16_384, "every cell of the sheet draws");
        // The tiles: the sheet's (16 cells of 16 m a side; the cells -64..63 lie over nine
        // tiles an axis, the first and the last half), none of the layer's, each knowing
        // the size of its cells.
        let tiles = tiles(&view);
        assert_eq!(tiles.len(), 81, "{} tiles", tiles.len());
        assert!(tiles.keys().all(|key| key.sheet));
        assert!(tiles.values().all(|tile| tile.cell_m == cell_m));
        let whole = meshes_over(&view, &field, &[]);
        let from_tiles: usize = tiles
            .iter()
            .map(|(key, cells)| tile_meshes(key.at, cells, &field, &[]).triangles())
            .sum();
        assert_eq!(from_tiles, whole.triangles(), "the tiles make the sheet");

        // The water's surface follows the ground with the depth and the lift over it, read
        // at every sample: at the middle of a cell it is the cell's own, at a corner the mean
        // of the cells around it, and nowhere a step the slope does not make. The height of
        // the drawn surface at a point, from the triangles over it.
        let height_at = |x: f64, z: f64| -> Option<f64> {
            let pos = &meshes.water.positions;
            meshes
                .water
                .indices
                .chunks(3)
                .filter_map(|tri| {
                    let a: [f64; 2] = [
                        f64::from(pos[tri[0] as usize][0]),
                        f64::from(pos[tri[0] as usize][2]),
                    ];
                    let b: [f64; 2] = [
                        f64::from(pos[tri[1] as usize][0]),
                        f64::from(pos[tri[1] as usize][2]),
                    ];
                    let c: [f64; 2] = [
                        f64::from(pos[tri[2] as usize][0]),
                        f64::from(pos[tri[2] as usize][2]),
                    ];
                    let d = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
                    if d == 0.0 {
                        return None;
                    }
                    let u = ((b[1] - c[1]) * (x - c[0]) + (c[0] - b[0]) * (z - c[1])) / d;
                    let v = ((c[1] - a[1]) * (x - c[0]) + (a[0] - c[0]) * (z - c[1])) / d;
                    let w = 1.0 - u - v;
                    if u < -1e-9 || v < -1e-9 || w < -1e-9 {
                        return None;
                    }
                    Some(
                        u * f64::from(pos[tri[0] as usize][1])
                            + v * f64::from(pos[tri[1] as usize][1])
                            + w * f64::from(pos[tri[2] as usize][1]),
                    )
                })
                .next()
        };
        // Along a line through the middle of a row of cells, x = 8 (the middle of cell 0),
        // from z = -1000 to 1000 every metre: the surface is the ground there plus the
        // depth and the lift, within the sampling (the field is read at its samples, every
        // 8 m, and between them linearly).
        let mut worst = 0.0_f64;
        let mut n = 0;
        for z in -1000..=1000 {
            let z = f64::from(z);
            let Some(y) = height_at(8.0, z) else {
                continue;
            };
            let ground = field.height_at(8.0, z).unwrap();
            worst = worst.max((y - ground - 0.01 - LIFT_M).abs());
            n += 1;
        }
        println!(
            "SHEET drawn: {} points, the worst difference from the ground plus the film \
             {worst:.3e} m; {} triangles",
            n,
            meshes.triangles()
        );
        assert!(n > 1_500, "the surface is drawn along the line: {n}");
        // The ground is sampled every 8 m and the surface at every 2 m: between two samples
        // the drawn surface may leave the plane by what the field's own interpolation does,
        // which is nothing on a plane. So: within a millimetre.
        assert!(worst < 1e-3, "the sheet follows the ground: {worst}");
    }

    /// A field of 2 km rising 5 % to the south with a valley 64 m wide and 6 m deep along x
    /// every kilometre (the stills' `slope-valley-2km`): the ground a sheet's cell of 16 m
    /// holds as its mean.
    fn slope_and_valley() -> HeightField {
        let nodes = 513;
        let size = 2048.0;
        let step = size / (nodes - 1) as f64;
        let heights: Vec<f64> = (0..nodes)
            .flat_map(|row| {
                (0..nodes).map(move |col| {
                    let x = -0.5 * size + col as f64 * step;
                    let z = -0.5 * size + row as f64 * step;
                    let d = (x.rem_euclid(1024.0) - 512.0).abs();
                    let valley = if d < 32.0 {
                        6.0 * (1.0 - d / 32.0)
                    } else {
                        0.0
                    };
                    0.05 * z - valley
                })
            })
            .collect();
        gamecraft_world::Terrain {
            size_m: size,
            cell_m: 8.0,
            source: gamecraft_world::TerrainSource::Grid {
                cols: nodes as u32,
                rows: nodes as u32,
                heights: gamecraft_world::GridHeights::from(heights),
            },
            ..gamecraft_world::Terrain::default()
        }
        .build()
        .unwrap()
    }

    /// A film of the sheet is draped over the real ground: at every vertex the drawn height
    /// is the ground there plus the depth (to a millimetre), on a bank of the valley as on its
    /// floor, so no bank shows dry where the depth is a film's and no hollow is hidden under
    /// a level that is not there. Water deeper than the relief within a cell lies level.
    #[test]
    fn a_film_of_the_sheet_is_draped_over_the_real_ground_and_a_pond_lies_level() {
        let field = slope_and_valley();
        let cell_m = 16.0;
        // The sheet as the simulation leaves it under 600 s of rain: 12 mm everywhere, its
        // level the mean ground of its cell plus the depth.
        let mut cells = Vec::new();
        let mut pond_cells = Vec::new();
        for ix in -64..64 {
            for iz in -64..64 {
                let (x0, z0) = (ix as f64 * cell_m, iz as f64 * cell_m);
                let mut sum = 0.0;
                for j in 0..8 {
                    for i in 0..8 {
                        sum += field
                            .height_at(
                                x0 + (i as f64 + 0.5) * cell_m / 8.0,
                                z0 + (j as f64 + 0.5) * cell_m / 8.0,
                            )
                            .unwrap_or(0.0);
                    }
                }
                let ground = sum / 64.0;
                // The cell's relief as the layer reads it with its ground.
                let relief = gamecraft_sim::relief_m(&field, [ix, iz], cell_m);
                cells.push(RunoffViewCell {
                    cell: [ix, iz],
                    level_m: ground + 0.012,
                    depth_m: 0.012,
                    wetness: 0.0,
                    relief_m: relief,
                });
                // The pond: the whole sheet filled to 7 m over each cell's mean ground, which
                // is more than the relief within any cell here: it lies level.
                pond_cells.push(RunoffViewCell {
                    cell: [ix, iz],
                    level_m: ground + 7.0,
                    depth_m: 7.0,
                    wetness: 0.0,
                    relief_m: relief,
                });
            }
        }
        let view = RunoffView {
            cell_m: 4.0,
            origin: Default::default(),
            revision: 0,
            cells: Box::new([]),
            sheet: Some(Box::new(gamecraft_sim::SheetView {
                cell_m,
                cells: cells.into_boxed_slice(),
            })),
        };
        let meshes = meshes_over(&view, &field, &[]);
        let pos = &meshes.water.positions;
        println!(
            "DRAPE a film of 12 mm over the valley: {} triangles, {} vertices, {} water cells",
            meshes.triangles(),
            pos.len(),
            meshes.water_cells
        );
        assert_eq!(meshes.water_cells, 16_384, "every cell of the sheet draws");
        // Every vertex: the drawn height less the ground there is the depth and the lift.
        let (mut worst, mut n) = (0.0_f64, 0usize);
        let mut on_a_bank = 0usize;
        for p in pos.iter() {
            let (x, y, z) = (f64::from(p[0]), f64::from(p[1]), f64::from(p[2]));
            let Some(ground) = field.height_at(x, z) else {
                continue;
            };
            let d = ((x.rem_euclid(1024.0) - 512.0).abs() - 32.0).abs();
            if d < 8.0 {
                on_a_bank += 1;
            }
            worst = worst.max((y - ground - 0.012 - LIFT_M).abs());
            n += 1;
        }
        println!(
            "DRAPE {n} vertices, {on_a_bank} on a bank of the valley: the worst difference from \
             the ground plus the film {worst:.3e} m"
        );
        assert!(n > 100_000, "the film is drawn over the whole map: {n}");
        assert!(
            on_a_bank > 1_000,
            "vertices on the banks of the valley: {on_a_bank}"
        );
        assert!(
            worst < 1e-3,
            "the film is the ground plus its depth: {worst}"
        );
        // The mean ground of a cell over the valley's floor is metres under its bank: a level
        // surface at that mean would hide the floor under 3 m that are not there, and leave
        // the bank dry. The drawn film does neither: on the floor it is 12 mm over the floor.
        let floor = field.height_at(512.0, 0.0).unwrap();
        let bank = field.height_at(512.0 + 40.0, 0.0).unwrap();
        assert!(
            bank - floor > 5.9,
            "the valley is 6 m deep: {}",
            bank - floor
        );
        // A pond lies level: the same cell with a depth over the relief (7 m in the valley's
        // cell) is drawn as a level surface, not draped.
        let pond = RunoffView {
            cell_m: 4.0,
            origin: Default::default(),
            revision: 1,
            cells: Box::new([]),
            sheet: Some(Box::new(gamecraft_sim::SheetView {
                cell_m,
                cells: pond_cells.into_boxed_slice(),
            })),
        };
        let meshes = meshes_over(&pond, &field, &[]);
        // Inside the cell of the valley's floor at x 528..544, z -8..8 (the cell 33, 0 with its
        // corners): the water is deeper than the relief within the cell, so it is not draped.
        // It lies as the renderer lays a pond: its level at a corner the mean of the cells
        // around it, over the ground wherever the ground is lower. The ground in the cell
        // falls 6 m into the valley; the surface falls far less, and is not the ground plus
        // 7 m anywhere.
        let (mut lo, mut hi, mut n) = (f64::INFINITY, f64::NEG_INFINITY, 0usize);
        let mut worst_draped = 0.0_f64;
        for p in meshes.water.positions.iter() {
            let (x, y, z) = (f64::from(p[0]), f64::from(p[1]), f64::from(p[2]));
            if (528.0..=544.0).contains(&x) && (-8.0..=8.0).contains(&z) {
                lo = lo.min(y);
                hi = hi.max(y);
                n += 1;
                if let Some(ground) = field.height_at(x, z) {
                    worst_draped = worst_draped.max((y - ground - 7.0 - LIFT_M).abs());
                }
            }
        }
        let ground_fall =
            field.height_at(528.0, 0.0).unwrap() - field.height_at(512.0, 0.0).unwrap();
        println!(
            "DRAPE a pond of 7 m over the valley: {n} vertices in the cell from {lo:.3} to {hi:.3} \
             m (the ground falls {ground_fall:.1} m there); the surface is the ground plus 7 m \
             nowhere: the nearest {worst_draped:.2} m off"
        );
        assert!(n >= 4, "the pond is drawn: {n} vertices");
        // Not draped: a draped 7 m would follow the ground's 3 m fall; this falls 2.25 m, by
        // the renderer's own laying of a pond over cells of different mean ground.
        assert!(
            hi - lo < ground_fall,
            "the pond is not draped: {lo} to {hi}"
        );
        assert!(
            worst_draped > 0.5,
            "the pond is not the ground plus 7 m: {worst_draped}"
        );
    }

    /// Two tiles of a draped film beside each other meet on their shared edge without a gap
    /// and without an overlap: every vertex of the one on the edge has its twin in the other,
    /// to the micrometre. A seam a pixel high showed across the water of the stills where the
    /// tiles met.
    #[test]
    fn two_tiles_of_a_draped_film_meet_on_their_shared_edge_without_a_gap() {
        let field = slope_and_valley();
        let cell_m = 16.0;
        let mut cells = Vec::new();
        for ix in -64..64 {
            for iz in -64..64 {
                let (x0, z0) = (ix as f64 * cell_m, iz as f64 * cell_m);
                let mut sum = 0.0;
                for j in 0..8 {
                    for i in 0..8 {
                        sum += field
                            .height_at(
                                x0 + (i as f64 + 0.5) * cell_m / 8.0,
                                z0 + (j as f64 + 0.5) * cell_m / 8.0,
                            )
                            .unwrap_or(0.0);
                    }
                }
                cells.push(RunoffViewCell {
                    cell: [ix, iz],
                    level_m: sum / 64.0 + 0.012,
                    depth_m: 0.012,
                    wetness: 0.0,
                    relief_m: 0.0,
                });
            }
        }
        let view = RunoffView {
            cell_m: 4.0,
            origin: Default::default(),
            revision: 0,
            cells: Box::new([]),
            sheet: Some(Box::new(gamecraft_sim::SheetView {
                cell_m,
                cells: cells.into_boxed_slice(),
            })),
        };
        let tiles = tiles(&view);
        // The tiles along the line z = 0 (the tile row 0) and the row south of it (-1):
        // their shared edge is z = 0.
        let at_edge = |mesh: &RunoffMeshes, z_edge: f64| -> Vec<[f64; 3]> {
            let mut v: Vec<[f64; 3]> = mesh
                .water
                .positions
                .iter()
                .filter(|p| (f64::from(p[2]) - z_edge).abs() < 1e-6)
                .map(|p| [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])])
                .collect();
            v.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
            v
        };
        let (mut worst, mut twins, mut alone) = (0.0_f64, 0usize, 0usize);
        // A tile of 16 cells holds the cells 16t - 8 .. 16t + 7, so the tiles t and t + 1
        // share the edge z = (16t + 8) * 16 m.
        for tz in -4..4 {
            let z_edge = ((tz * 16 + 8) * 16) as f64;
            let north = tiles
                .get(&TileKey {
                    sheet: true,
                    at: [0, tz + 1],
                })
                .unwrap();
            let south = tiles
                .get(&TileKey {
                    sheet: true,
                    at: [0, tz],
                })
                .unwrap();
            let a = at_edge(&tile_meshes([0, tz + 1], north, &field, &[]), z_edge);
            let b = at_edge(&tile_meshes([0, tz], south, &field, &[]), z_edge);
            println!(
                "SEAM tiles 0,{} and 0,{} on z = {z_edge}: {} and {} vertices on the edge; the \
                 north's first {:?}, the south's first {:?}",
                tz + 1,
                tz,
                a.len(),
                b.len(),
                a.first(),
                b.first()
            );
            for p in &a {
                match b.iter().find(|q| (q[0] - p[0]).abs() < 1e-6) {
                    Some(q) => {
                        worst = worst.max((q[1] - p[1]).abs());
                        twins += 1;
                    }
                    None => alone += 1,
                }
            }
        }
        println!("SEAM {twins} twins, {alone} alone, the worst height difference {worst:.3e} m");
        assert_eq!(alone, 0, "a vertex of the edge without its twin");
        assert!(worst < 1e-6, "the twins differ in height: {worst}");
    }

    #[test]
    fn water_on_a_road_lies_on_the_road_and_under_a_bridge_on_the_ground() {
        let field = flat();
        let mut world = World::new("lane", 1);
        let mut road = gamecraft_world::Road::new(vec![[-32.0, 0.0], [32.0, 0.0]]);
        road.width_m = 4.0;
        road.lift_m = 0.1;
        let mut bridge = gamecraft_world::Road::new(vec![[-32.0, 20.0], [32.0, 20.0]]);
        bridge.width_m = 4.0;
        bridge.lift_m = 1.0;
        for road in [road, bridge] {
            world
                .add_entity(gamecraft_world::EntityDraft {
                    components: vec![gamecraft_world::Component::Road(road)],
                    ..gamecraft_world::EntityDraft::default()
                })
                .unwrap();
        }
        let roads: Vec<(&Entity, &Road)> = world
            .entities()
            .filter_map(|e| Some((e, e.road()?)))
            .collect();
        assert_eq!(roads.len(), 2);
        // Cells of 2 m: two with their centres on the lane (x = -1 and 1, z = 1), two with
        // theirs on the bridge's course (z = 21), and one on the grass between.
        let cells: Vec<RunoffViewCell> = [(-1i64, 0i64), (0, 0), (-1, 10), (0, 10), (5, 5)]
            .into_iter()
            .map(|(ix, iz)| cell(ix, iz, 0.06, 0.0))
            .collect();
        let mut view = view(cells);
        view.cell_m = 2.0;
        let meshes = meshes_over(&view, &field, &roads);
        assert_eq!(meshes.water_cells, 5);
        // The first corner's height of the quad whose first corner is `at`.
        let y = |at: [f64; 2]| {
            meshes
                .water
                .positions
                .chunks(4)
                .find(|q| [f64::from(q[0][0]), f64::from(q[0][2])] == at)
                .map(|q| f64::from(q[0][1]))
                .unwrap_or(f64::NAN)
        };
        // On the road: its surface (0.1) plus the depth and the lift.
        assert!((y([-2.0, 0.0]) - 0.1 - 0.06 - LIFT_M).abs() < 1e-5);
        assert!((y([0.0, 0.0]) - 0.1 - 0.06 - LIFT_M).abs() < 1e-5);
        // Under the bridge (lifted to the metre): the ground.
        assert!((y([-2.0, 20.0]) - 0.06 - LIFT_M).abs() < 1e-5);
        assert!((y([0.0, 20.0]) - 0.06 - LIFT_M).abs() < 1e-5);
        // On the grass.
        assert!((y([10.0, 10.0]) - 0.06 - LIFT_M).abs() < 1e-5);
    }

    #[test]
    fn the_document_view_follows_the_document() {
        let mut world = World::new("field", 1);
        assert!(document_view(&world).is_none());
        world.runoff = Some(gamecraft_world::Runoff {
            cell_m: Some(8.0),
            cells: vec![gamecraft_world::RunoffCell {
                cell: [1, 2],
                depth_m: 0.1,
                wetness: 0.5,
            }],
            ..gamecraft_world::Runoff::default()
        });
        let view = document_view(&world).unwrap();
        assert_eq!(view.cell_m, 8.0);
        assert_eq!(view.len(), 1);
        assert_eq!(view.cells.first().map(|c| c.cell), Some([1, 2]));
        assert_eq!(view.cells.first().map(|c| c.depth_m), Some(0.1));
        assert_eq!(view.cells.first().map(|c| c.wetness), Some(0.5));
        world.runoff.as_mut().unwrap().cells[0].depth_m = 0.2;
        let moved = document_view(&world).unwrap();
        assert_ne!(view.revision, moved.revision);
        world.runoff.as_mut().unwrap().cells.clear();
        assert!(document_view(&world).is_none());
    }

    #[test]
    fn nothing_held_draws_nothing() {
        let field = flat();
        let meshes = meshes(&view(vec![]), &field);
        assert_eq!(meshes.triangles(), 0);
        assert!(meshes.water.positions.is_empty());
        assert!(meshes.damp.iter().all(|m| m.positions.is_empty()));
        assert_eq!(damp_band_of(0.1), 0);
        assert_eq!(damp_band_of(0.49), 0);
        assert_eq!(damp_band_of(0.5), 1);
    }

    #[test]
    fn the_shore_is_read_every_metre_and_at_most_eight_to_a_side() {
        assert_eq!(shore_divisions(4.0), 4);
        assert_eq!(shore_divisions(2.5), 3);
        assert_eq!(shore_divisions(0.5), 1);
        assert_eq!(shore_divisions(100.0), SHORE_MAX_DIVISIONS);
        assert_eq!(shore_divisions(f64::NAN), 1);
        assert_eq!(shore_divisions(0.0), 1);
        assert_eq!(shore_divisions(f64::INFINITY), 1);
    }

    #[test]
    fn the_bands_of_damp_ground_stack_to_their_darkness() {
        // One over the other: the first band is as dark as it says, the second adds what the
        // stack lacks, so the ground under both is as dark as DAMP_ALPHAS says of it.
        let first = f64::from(damp_material(0).base_color[3]);
        let second = f64::from(damp_material(1).base_color[3]);
        assert!((first - f64::from(DAMP_ALPHAS[0])).abs() < 1e-6, "{first}");
        let stacked = first + (1.0 - first) * second;
        assert!(
            (stacked - f64::from(DAMP_ALPHAS[1])).abs() < 1e-5,
            "the stack is {stacked}"
        );
    }

    /// A meadow of 64 m sampled every metre, its ground `height` (a control grid as fine as
    /// the samples, so the field is `height` at every sample).
    fn meadow(height: impl Fn(f64, f64) -> f64) -> HeightField {
        let height = &height;
        let heights: Vec<f64> = (-32..=32)
            .flat_map(|row| (-32..=32).map(move |col| height(f64::from(col), f64::from(row))))
            .collect();
        gamecraft_world::Terrain {
            size_m: 64.0,
            cell_m: 1.0,
            source: gamecraft_world::TerrainSource::Grid {
                cols: 65,
                rows: 65,
                heights: heights.into(),
            },
            ..gamecraft_world::Terrain::default()
        }
        .build()
        .unwrap()
    }

    /// A bowl 2 m deep over 24 m in a meadow at the rim's height, filled to the waterline 20 m
    /// from its centre: the level is the ground there.
    const BOWL_RIM_M: f64 = 2.0;
    const BOWL_R_M: f64 = 24.0;
    const WATERLINE_M: f64 = 20.0;
    const LEVEL_M: f64 = BOWL_RIM_M * (WATERLINE_M / BOWL_R_M) * (WATERLINE_M / BOWL_R_M);

    fn bowl(x: f64, z: f64) -> f64 {
        let r = (x * x + z * z).sqrt();
        let share = (r / BOWL_R_M).min(1.0);
        BOWL_RIM_M * share * share
    }

    /// The bowl's layer at rest: every cell of 4 m whose centre is under the level holds water
    /// up to it.
    fn bowl_view() -> RunoffView {
        let mut cells = Vec::new();
        for ix in -8i32..8 {
            for iz in -8i32..8 {
                let under = bowl(4.0 * f64::from(ix) + 2.0, 4.0 * f64::from(iz) + 2.0);
                if under < LEVEL_M {
                    cells.push(cell(i64::from(ix), i64::from(iz), LEVEL_M - under, 0.0));
                }
            }
        }
        cells.sort_by_key(|c| c.cell);
        RunoffView {
            cell_m: 4.0,
            origin: Default::default(),
            revision: 0,
            cells: cells.into_boxed_slice(),
            sheet: None,
        }
    }

    /// Whether the point `x`, `z` lies in a triangle of `mesh`, seen from above.
    fn covers(mesh: &MeshData, x: f64, z: f64) -> bool {
        let at = |i: u32| {
            mesh.positions
                .get(i as usize)
                .map(|v| [f64::from(v[0]), f64::from(v[2])])
        };
        let cross = |u: [f64; 2], v: [f64; 2]| u[0] * v[1] - u[1] * v[0];
        mesh.indices.as_chunks::<3>().0.iter().any(|tri| {
            let (Some(a), Some(b), Some(c)) = (
                tri.first().copied().and_then(at),
                tri.get(1).copied().and_then(at),
                tri.get(2).copied().and_then(at),
            ) else {
                return false;
            };
            let sides = [
                cross([b[0] - a[0], b[1] - a[1]], [x - a[0], z - a[1]]),
                cross([c[0] - b[0], c[1] - b[1]], [x - b[0], z - b[1]]),
                cross([a[0] - c[0], a[1] - c[1]], [x - c[0], z - c[1]]),
            ];
            sides.iter().all(|s| *s >= -1e-9) || sides.iter().all(|s| *s <= 1e-9)
        })
    }

    #[test]
    fn a_pond_in_a_bowl_ends_where_its_water_meets_the_ground() {
        let field = meadow(bowl);
        let view = bowl_view();
        let meshes = meshes(&view, &field);
        assert_eq!(meshes.water_cells, view.len());
        assert!(meshes.water_cells > 60, "{}", meshes.water_cells);
        // Every vertex of the water stands where the ground is not above the level.
        for v in &meshes.water.positions {
            let (x, z) = (f64::from(v[0]), f64::from(v[2]));
            assert!(
                bowl(x, z) <= LEVEL_M + 1e-6,
                "vertex at ({x}, {z}) is on the bank"
            );
        }
        // The water is the disc of the waterline: covered a metre inside it, point by point,
        // and nothing beyond it, and no vertex over the lift above the level.
        let (mut covered, mut inside) = (0, 0);
        let mut holes: Vec<(i64, i64, usize)> = Vec::new();
        for ix in -80..80 {
            for iz in -80..80 {
                let (x, z) = (ix as f64 * 0.25 + 0.125, iz as f64 * 0.25 + 0.125);
                let r = (x * x + z * z).sqrt();
                let wet = covers(&meshes.water, x, z);
                if r < WATERLINE_M - 1.0 {
                    inside += 1;
                    covered += usize::from(wet);
                    if !wet {
                        // For the report: the cell the dry point lies in and how many lie in it.
                        let cell = ((x / 4.0).floor() as i64, (z / 4.0).floor() as i64);
                        match holes.iter_mut().find(|h| (h.0, h.1) == cell) {
                            Some(h) => h.2 += 1,
                            None => holes.push((cell.0, cell.1, 1)),
                        }
                    }
                } else if r > WATERLINE_M + 0.05 {
                    assert!(!wet, "water at ({x}, {z}), {r:.2} m from the centre");
                }
            }
        }
        assert_eq!(
            covered, inside,
            "holes inside the waterline, in cells (ix, iz, points): {holes:?}"
        );
        for v in &meshes.water.positions {
            let y = f64::from(v[1]);
            assert!((y - LEVEL_M - LIFT_M).abs() < 1e-6, "vertex at {y}");
        }
    }

    #[test]
    fn a_cell_half_on_a_bank_draws_its_wet_half() {
        // Level ground at 0 up to x = 2, a bank rising a metre a metre from there.
        let field = meadow(|x, _| (x - 2.0).clamp(0.0, 3.0));
        let mut view = view(vec![cell(0, 0, 0.5, 0.0), cell(-5, 0, 0.004, 0.0)]);
        view.cell_m = 4.0;
        let meshes = meshes(&view, &field);
        assert_eq!(meshes.water_cells, 1);
        // A film of 4 mm on its own, beside no open water, draws no water.
        assert!(!covers(&meshes.water, -18.0, 2.0), "a film drew water");
        // The water's level is 0.5: the ground rises over it at x = 2.5, and the sheet ends
        // there. It does not lie on the bank up to the cell's corner at x = 4.
        let most = meshes
            .water
            .positions
            .iter()
            .map(|v| f64::from(v[0]))
            .fold(0.0, f64::max);
        assert!((most - 2.5).abs() < 1e-9, "the water reaches x = {most}");
        for (x, wet) in [(0.5, true), (2.4, true), (3.0, false), (3.9, false)] {
            assert_eq!(covers(&meshes.water, x, 2.0), wet, "water at ({x}, 2)");
        }
        // The cells beside it hold no water and their centres are under its level: the water
        // has not arrived there, and none is drawn.
        assert!(!covers(&meshes.water, 1.0, -2.0) && !covers(&meshes.water, 1.0, 6.0));
        assert_eq!(meshes.shore_cells, 0);
    }

    #[test]
    fn the_soaked_rim_s_bands_nest_and_their_edges_are_contours() {
        let field = flat();
        // Three cells soaked to 0.9 under water, two soaked to 0.3, one held and dry (0).
        let mut cells = Vec::new();
        for ix in -3..2 {
            cells.push(cell(
                ix,
                0,
                if ix < 0 { 0.1 } else { 0.0 },
                if ix < 0 { 0.9 } else { 0.3 },
            ));
        }
        cells.push(cell(2, 0, 0.0, 0.0));
        let meshes = meshes(&view(cells), &field);
        assert_eq!(meshes.damp_cells, 5);
        let (light, dark) = (meshes.damp.first().unwrap(), meshes.damp.get(1).unwrap());
        // The dark band is where the soak is at least half: the three cells, and a sixth of
        // the way into the first cell soaked to 0.3 (its corners are the mean with its
        // neighbours, 0.6 and 0.3, and its centre its own 0.3), not its whole square.
        assert!(covers(dark, -2.0, 2.0));
        assert!(covers(dark, 0.5, 2.0));
        assert!(
            !covers(dark, 1.0, 2.0),
            "the dark band covers a cell soaked to 0.3"
        );
        assert!(
            dark.positions
                .iter()
                .any(|v| (f64::from(v[0]) - 2.0 / 3.0).abs() < 1e-6),
            "the dark band has no vertex where the soak crosses half"
        );
        // The light band lies under the dark one (the bands stack to their darkness) and ends
        // where the soak crosses a tenth: a sixth of the way into the dry cell, whose corners
        // are the mean with its neighbours.
        assert!(covers(light, -2.0, 2.0));
        assert!(covers(light, 2.0, 2.0));
        assert!(covers(light, 8.5, 2.0));
        assert!(
            !covers(light, 9.0, 2.0),
            "the light band runs to the dry cell's corner"
        );
        assert!(
            light
                .positions
                .iter()
                .any(|v| (f64::from(v[0]) - 26.0 / 3.0).abs() < 1e-6),
            "the light band has no vertex where the soak crosses a tenth"
        );
    }

    #[test]
    fn the_shore_is_bounded_work() {
        let field = meadow(bowl);
        let view = bowl_view();
        let meshes = meshes(&view, &field);
        let n = 8;
        // A cell is at most 8 x 8 sub-cells of at most four triangles, and a dry cell next to
        // a wet one the same; there are at most four of those per wet cell.
        assert!(
            meshes.triangles() <= view.len() * 5 * 4 * n * n,
            "{} triangles for {} cells",
            meshes.triangles(),
            view.len()
        );
        println!(
            "the bowl: {} cells, {} water triangles, {} damp triangles",
            view.len(),
            meshes.water.indices.len() / 3,
            meshes
                .damp
                .iter()
                .map(|m| m.indices.len() / 3)
                .sum::<usize>()
        );
    }
    /// The triangles of a mesh, each as the bits of its corners, sorted: two meshes with the
    /// same list draw the same.
    fn triangles_of(meshes: &[&MeshData]) -> Vec<[[u32; 3]; 3]> {
        let mut all = Vec::new();
        for mesh in meshes {
            for tri in mesh.indices.as_chunks::<3>().0 {
                all.push(tri.map(|i| mesh.positions[i as usize].map(f32::to_bits)));
            }
        }
        all.sort_unstable();
        all
    }

    /// A layer over rolling ground that crosses the tiles' borders on every side: ponds,
    /// films, soaked and dry cells, scattered by a fixed sequence.
    fn scattered() -> (HeightField, RunoffView) {
        let field = meadow(|x, z| 0.002 * x * x - 0.0015 * z * z + 0.01 * x + 0.004 * x * z);
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut cells = Vec::new();
        for ix in -15..15 {
            for iz in -14..15 {
                let kind = next();
                let (depth_m, wetness) = if kind < 0.35 {
                    continue;
                } else if kind < 0.6 {
                    (0.02 + 0.3 * next(), next())
                } else if kind < 0.8 {
                    (0.003 * next(), next())
                } else {
                    (0.0, next())
                };
                cells.push(cell(ix, iz, depth_m, wetness));
            }
        }
        cells.sort_by_key(|c| c.cell);
        let layer = RunoffView {
            cell_m: 2.0,
            origin: Default::default(),
            revision: 0,
            cells: cells.into_boxed_slice(),
            sheet: None,
        };
        (field, layer)
    }

    #[test]
    fn the_tiles_of_a_layer_are_its_meshes_triangle_for_triangle() {
        let (field, view) = scattered();
        let whole = meshes(&view, &field);
        assert!(whole.triangles() > 1000, "{} triangles", whole.triangles());
        let cut = tiles(&view);
        assert!(cut.len() >= 4, "{} tiles", cut.len());
        let parts: Vec<RunoffMeshes> = cut
            .iter()
            .map(|(tile, cells)| tile_meshes(tile.at, cells, &field, &[]))
            .collect();
        assert_eq!(
            triangles_of(&parts.iter().map(|p| &p.water).collect::<Vec<_>>()),
            triangles_of(&[&whole.water]),
            "the water"
        );
        for band in 0..DAMP_BANDS.len() {
            assert_eq!(
                triangles_of(&parts.iter().map(|p| &p.damp[band]).collect::<Vec<_>>()),
                triangles_of(&[&whole.damp[band]]),
                "band {band} of the soaked ground"
            );
        }
        assert_eq!(
            parts.iter().map(|p| p.water_cells).sum::<usize>(),
            whole.water_cells
        );
        assert_eq!(
            parts.iter().map(|p| p.damp_cells).sum::<usize>(),
            whole.damp_cells
        );
        assert_eq!(
            parts.iter().map(|p| p.shore_cells).sum::<usize>(),
            whole.shore_cells
        );
    }

    #[test]
    fn a_tile_is_listed_for_what_is_drawn_in_it_and_signed_by_what_it_reads() {
        // Films and dry ground alone draw nothing: no tile, however many cells.
        let films: Vec<RunoffViewCell> = (-40..40)
            .flat_map(|ix| (-40..40).map(move |iz| cell(ix, iz, 0.004, 0.05)))
            .collect();
        assert!(tiles(&view(films.clone())).is_empty());
        // One puddle among them: its tile alone, with its cells and the ring round it.
        let mut with = films;
        with.push(cell(100, 100, 0.05, 0.0));
        with.push(cell(-40, 3, 0.05, 0.0));
        with.sort_by_key(|c| c.cell);
        let cut = tiles(&view(with.clone()));
        // The far puddle's tile; and the near one's, which lies on a tile's west edge and so
        // has the tile beside it read it too.
        let near = tile_of([-40, 3]);
        let key = |at: [i64; 2]| TileKey { sheet: false, at };
        assert_eq!(
            cut.keys().copied().collect::<Vec<_>>(),
            vec![
                key([near[0] - 1, near[1]]),
                key(near),
                key(tile_of([100, 100]))
            ]
        );
        assert_eq!(cut[&key(tile_of([100, 100]))].cells.len(), 1);
        let side = TILE_CELLS as usize;
        assert!(cut[&key(near)].cells.len() <= (side + 2) * (side + 2));
        // A film that deepens far from the puddles changes no listed tile's fingerprint; one
        // in a listed tile changes that tile's alone.
        let mut far = with.clone();
        for c in far.iter_mut().filter(|c| c.cell == [30, 30]) {
            c.depth_m = 0.0045;
        }
        assert_eq!(tiles(&view(far)), cut);
        let mut inside = with.clone();
        for c in inside.iter_mut().filter(|c| c.cell == [-38, 5]) {
            c.depth_m = 0.0045;
        }
        let moved = tiles(&view(inside));
        assert_ne!(moved[&key(near)].signature, cut[&key(near)].signature);
        assert_eq!(
            moved[&key(tile_of([100, 100]))].signature,
            cut[&key(tile_of([100, 100]))].signature
        );
        // A cell that says no number is no cell.
        let mut bad = with;
        bad.push(cell(100, 101, f64::NAN, 0.9));
        bad.push(cell(i64::MAX, i64::MIN, 0.5, 0.9));
        let cut = tiles(&view(bad));
        assert_eq!(cut[&key(tile_of([100, 100]))].cells.len(), 1);
        assert!(cut.contains_key(&key(tile_of([i64::MAX, i64::MIN]))));
    }
    /// The water's vertices with the depth each carries: a depth for every vertex, and none
    /// on the damp ground.
    fn carried(meshes: &RunoffMeshes) -> Vec<([f64; 3], f64)> {
        let water = &meshes.water;
        let uvs = water.uvs.as_deref().unwrap_or(&[]);
        assert_eq!(
            uvs.len(),
            water.positions.len(),
            "a depth for every vertex of the water: {} for {}",
            uvs.len(),
            water.positions.len()
        );
        for mesh in &meshes.damp {
            assert!(mesh.uvs.is_none(), "the damp ground carries a depth");
        }
        water
            .positions
            .iter()
            .zip(uvs)
            .map(|(p, uv)| {
                (
                    [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])],
                    f64::from(uv[0]),
                )
            })
            .collect()
    }

    /// Every vertex of the water's mesh carries the depth of the water over the ground under
    /// it, in metres, as its texture coordinate's x, and the material says so
    /// ([`water_material`]): VisionCraft gives a film no waves of its own by it, and lets the
    /// ground show through. A film's is the depth there; water that lies level has its level
    /// less the ground under the vertex (the mean of the levels around a corner the cells
    /// share); where the sheet meets the ground it is 0. The damp bands carry none, and a
    /// pond the document places gives no depth: its picture stays.
    #[test]
    fn every_vertex_of_the_water_carries_its_depth_and_the_damp_ground_none() {
        assert!(
            water_material().water_depth_in_u,
            "the material says the mesh carries the depth"
        );
        assert!(
            !crate::water::pond_material().water_depth_in_u,
            "a pond the document places keeps its picture"
        );

        // Water that lies level on flat ground: two cells of 10 and of 20 cm, one quad each.
        // The corner the two share carries the mean of their depths, 15 cm.
        let field = flat();
        let drawn = meshes(
            &view(vec![cell(0, 0, 0.1, 1.0), cell(1, 0, 0.2, 1.0)]),
            &field,
        );
        assert_eq!(drawn.water_cells, 2);
        let vertices = carried(&drawn);
        assert_eq!(vertices.len(), 8, "two quads");
        for z in [0.0, 4.0] {
            for (x, depth) in [(0.0, 0.1), (4.0, 0.15), (8.0, 0.2)] {
                let got = vertices
                    .iter()
                    .find(|([px, _, pz], _)| *px == x && *pz == z)
                    .map(|(_, d)| *d)
                    .unwrap_or(f64::NAN);
                assert!(
                    (got - depth).abs() < 1e-6,
                    "at ({x}, {z}): {got}, not {depth}"
                );
            }
        }

        // A pond in a bowl ends where its water meets the ground, and the sheet's film of
        // 12 mm lies over the bowl and the meadow: the layer's water and the sheet's, joined.
        // The pond's depth is its level less the ground under the vertex; a crossing, where
        // the sheet meets the ground, carries 0; the film's is the depth everywhere.
        let field = meadow(bowl);
        let mut sheet = Vec::new();
        for ix in -2..2 {
            for iz in -2..2 {
                sheet.push(RunoffViewCell {
                    cell: [ix, iz],
                    level_m: 0.012,
                    depth_m: 0.012,
                    wetness: 0.0,
                    relief_m: gamecraft_sim::relief_m(&field, [ix, iz], 16.0),
                });
            }
        }
        let both = RunoffView {
            sheet: Some(Box::new(gamecraft_sim::SheetView {
                cell_m: 16.0,
                cells: sheet.into_boxed_slice(),
            })),
            ..bowl_view()
        };
        let drawn = meshes_over(&both, &field, &[]);
        let vertices = carried(&drawn);
        let (mut film, mut pond, mut crossings) = (0usize, 0usize, 0usize);
        for ([x, y, z], depth) in &vertices {
            let ground = bowl(*x, *z);
            assert!(depth.is_finite() && *depth >= 0.0, "depth {depth}");
            if (y - LEVEL_M - LIFT_M).abs() < 1e-6 {
                // The pond lies at its level (in its own cells and in the dry ring beside,
                // where its sheet crosses): its depth is the level less the ground under the
                // vertex, 0 where the sheet meets the ground.
                if *depth == 0.0 {
                    crossings += 1;
                    assert!(
                        (LEVEL_M - ground).abs() < 2e-3,
                        "a crossing at ({x}, {z}), {} m over the waterline",
                        LEVEL_M - ground
                    );
                } else {
                    pond += 1;
                    assert!(
                        (depth - (LEVEL_M - ground)).abs() < 1e-5,
                        "the pond at ({x}, {z}): {depth} deep, not {}; drawn at {y}",
                        LEVEL_M - ground
                    );
                }
            } else {
                // The film lies on the ground, the depth over it.
                film += 1;
                assert!(
                    (depth - 0.012).abs() < 1e-6 && (y - ground - 0.012 - LIFT_M).abs() < 1e-5,
                    "the film at ({x}, {z}): {depth} deep, drawn at {y} over {ground}"
                );
            }
        }
        println!(
            "DEPTH the pond and the film: {} vertices, {pond} of the pond, {crossings} on its \
             waterline, {film} of the film",
            vertices.len()
        );
        assert!(pond > 100 && crossings > 0 && film > 100);
        // The tiles: each one's water carries a depth a vertex.
        for (tile, cells) in tiles(&both) {
            let part = tile_meshes(tile.at, &cells, &field, &[]);
            let _ = carried(&part);
        }

        // The shore through a cell that lies half on a bank: the water is 50 cm deep up to
        // where the ground rises over its level (at x = 2.5), and the crossing carries 0.
        let field = meadow(|x, _| (x - 2.0).clamp(0.0, 3.0));
        let drawn = meshes(&view(vec![cell(0, 0, 0.5, 0.0)]), &field);
        assert_eq!(drawn.water_cells, 1);
        let vertices = carried(&drawn);
        let (mut deep, mut edge) = (0usize, 0usize);
        for ([x, _, _], depth) in &vertices {
            if *depth == 0.0 {
                edge += 1;
                assert!((x - 2.5).abs() < 1e-9, "a crossing at x = {x}");
            } else {
                deep += 1;
                assert!(
                    (depth - 0.5).abs() < 1e-6 && *x < 2.5,
                    "at x = {x}: {depth}"
                );
            }
        }
        println!("DEPTH the shore on a bank: {deep} vertices of 50 cm, {edge} on the waterline");
        assert!(deep > 0 && edge > 0);
    }
}
