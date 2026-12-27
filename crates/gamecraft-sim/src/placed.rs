//! A model's collision mesh placed once on the world axes, and the grid a ray walks through it.
//!
//! A ray meets the triangles of a `trimesh` collider ([`crate::ray::cut_mesh`]). Until
//! 2026-12-27 every ray placed the mesh again from the document for every cast and tested
//! every one of its triangles: beside a wall of 65,000 triangles that was 1.5 ms a cast,
//! eight casts a tick for one round in flight, in every shot of a town of mesh walls. Now the
//! simulation keeps the placed triangles of every model that stands still once
//! ([`crate::solid::Solids`]), made at a take-over and shared by the copies of a simulation,
//! and a ray walks a grid over them: the cells its way leads through, and of each the
//! triangles filed in it ([`PlacedMesh::cut`]). A mesh that moves (a body's, a character's, a
//! door's) has no placed copy and is placed again as before.
//!
//! **The answer does not change.** The placed triangles are the ones the world places, to the
//! bit; the crossing test is the whole scan's ([`crate::ray::cross`]); and the crossings are
//! sorted by distance and by the index of their triangle, which is the order the whole scan's
//! stable sort gave. A triangle is filed in every cell its box meets, grown by how far the
//! crossing test accepts a crossing outside it ([`crate::ray::MESH_EDGE_TOLERANCE`] of its
//! edges), so every triangle the test can accept lies in a cell the ray leads through. What
//! is left to chance is a ray that runs within about a nanoradian of a triangle's plane from
//! far away: the test's own rounding may then accept a point millimetres beside the triangle,
//! outside its box. No seeded sweep of 130,000 rays met one (`tests/it/ray_mesh.rs`).
//!
//! **Memory.** The triangles are kept once: the solid of a solid model ([`crate::solid`])
//! and the grid share them. Over them the grid costs a `u32` a cell and a `u32` for every
//! cell a triangle is filed in: a few a triangle, said by [`PlacedMesh::grid_bytes`] and
//! bounded by [`GRID_CELLS_MAX`] and [`GRID_ENTRIES_MAX`] (a mesh whose triangles would be
//! filed in more is given a coarser grid, by halvings, until they fit).
//!
//! What a ray looked at is counted ([`ray_meshes_placed`], [`ray_mesh_triangles_tested`],
//! [`ray_mesh_cells_visited`]): a measure for tests that assert a cast costs what it answers
//! and not what stands beside it (AGENTS.md rule 18).

use std::cell::Cell;
use std::sync::Arc;

use crate::ray::{CUT_SAME_POINT_M, Cut, MESH_EDGE_TOLERANCE, RayHit, cross, cut_of, normalize};
use gamecraft_world::{Entity, ModelCollider, TriMesh, World};

/// A triangle on the world axes: its three corners.
pub type Triangle = [[f64; 3]; 3];

/// Most cells of the grid over a placed mesh along an axis.
pub const GRID_AXIS_CELLS_MAX: usize = 256;

/// Most cells of the grid over a placed mesh in all.
pub const GRID_CELLS_MAX: usize = 262_144;

/// Most triangles the cells of a grid name in all, a triangle that crosses several cells
/// named by each: beyond, the grid is made coarser until they fit.
pub const GRID_ENTRIES_MAX: usize = 8 * 65_536;

/// How many times the grid may be made coarser to fit those bounds: from a cell the size of
/// the mesh's triangles to one the size of the mesh.
const GRID_COARSENINGS_MAX: u32 = 12;

/// How far outside the mesh's box, metres, the grid's box lies, and how far past a crossing
/// or a reach the walk may lead a cell before it ends. The grid's box lies this far out so
/// that no cell boundary lies within rounding of a triangle's box: a triangle as wide as a
/// cell then lies in one cell and not in its neighbours' too (a wall, a floor). The walk's
/// guard: the distance a cell is entered at and the distance a crossing is found at come
/// from two sums, and agree far within this. A tenth of a millimetre, which changes no answer.
pub const GRID_MARGIN_M: f64 = 1e-4;

thread_local! {
    /// Meshes the rays of this thread placed again since it started, scanned whole.
    static PLACED: Cell<u64> = const { Cell::new(0) };
    /// Triangles of meshes the rays of this thread tested since it started.
    static TESTED: Cell<u64> = const { Cell::new(0) };
    /// Cells of grids over placed meshes the rays of this thread visited since it started.
    static CELLS: Cell<u64> = const { Cell::new(0) };
    /// Who casts at the moment ([`Caster`]), as its number; `Other` when nobody said.
    static CASTING: Cell<u8> = const { Cell::new(Caster::Other as u8) };
    /// Rays cast at a mesh since this thread started, by who casts them.
    static CASTS: Cell<[u64; 6]> = const { Cell::new([0; 6]) };
    /// Tests only: whether a ray uses the placed meshes the simulation keeps (`true`, as it
    /// does) or places every mesh again and scans it whole, as every ray did before
    /// 2026-12-27 (`false`).
    #[cfg(any(test, feature = "profile"))]
    static USE_PLACED: Cell<bool> = const { Cell::new(true) };
}

/// How many meshes the rays of this thread placed again since it started, and scanned whole:
/// those the simulation keeps no placed copy of (a body's, a character's, a door's). A
/// measure for tests (AGENTS.md rule 18). It never affects a world and is not part of any
/// state.
pub fn ray_meshes_placed() -> u64 {
    PLACED.with(Cell::get)
}

/// How many triangles of meshes the rays of this thread tested since it started: every one of
/// a mesh scanned whole, the few a grid led a ray to.
pub fn ray_mesh_triangles_tested() -> u64 {
    TESTED.with(Cell::get)
}

/// How many cells of grids over placed meshes the rays of this thread visited since it
/// started.
pub fn ray_mesh_cells_visited() -> u64 {
    CELLS.with(Cell::get)
}

/// Who casts a ray at a model's mesh: what the rays of a tick looked at, counted by caller
/// ([`casts_by`]). A measure for tests and measurements (AGENTS.md rule 18); it never affects
/// a world and is not part of any state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caster {
    /// A round in flight: a substep's cast, and what goes through a surface.
    Rounds,
    /// A character's sight: whether one sees another.
    Sight,
    /// The cover questions of the behaviours.
    Cover,
    /// Sound: the ways from a sound to an ear, and the rays of an echo.
    Sound,
    /// The ground under a character's feet.
    Ground,
    /// Anything else that casts without saying who: the engine's queries, a picture's muzzle
    /// check.
    Other,
}

impl Caster {
    /// Its number, as the counters keep them.
    const fn number(self) -> usize {
        match self {
            Caster::Rounds => 0,
            Caster::Sight => 1,
            Caster::Cover => 2,
            Caster::Sound => 3,
            Caster::Ground => 4,
            Caster::Other => 5,
        }
    }

    /// Its name.
    pub const fn name(self) -> &'static str {
        match self {
            Caster::Rounds => "rounds",
            Caster::Sight => "sight",
            Caster::Cover => "cover",
            Caster::Sound => "sound",
            Caster::Ground => "ground",
            Caster::Other => "other",
        }
    }

    /// Every caster, in the order of the counters.
    pub const EVERY: [Caster; 6] = [
        Caster::Rounds,
        Caster::Sight,
        Caster::Cover,
        Caster::Sound,
        Caster::Ground,
        Caster::Other,
    ];
}

/// How many rays this thread cast at a model's mesh since it started while `caster` was the
/// one casting ([`casting`]): a ray against one mesh is one cast, through a grid or scanned
/// whole. A measure for tests (AGENTS.md rule 18). It never affects a world and is not part
/// of any state.
pub fn casts_by(caster: Caster) -> u64 {
    CASTS.with(|casts| casts.get().get(caster.number()).copied().unwrap_or(0))
}

/// Says that the rays cast while the result lives are `caster`'s ([`casts_by`]); the one who
/// cast before is back after. Rays cast while nobody says are `Caster::Other`'s.
pub(crate) fn casting(caster: Caster) -> Casting {
    Casting(Some(CASTING.replace(caster as u8)))
}

/// Gives the caster of the moment back when it ends ([`casting`]).
pub(crate) struct Casting(Option<u8>);

impl Drop for Casting {
    fn drop(&mut self) {
        if let Some(before) = self.0 {
            CASTING.with(|casting| casting.set(before));
        }
    }
}

/// Counts a ray cast at a mesh by whoever casts at the moment.
fn count_cast() {
    let who = CASTING.get();
    CASTS.with(|casts| {
        let mut now = casts.get();
        if let Some(slot) = now.get_mut(who as usize) {
            *slot = slot.saturating_add(1);
        }
        casts.set(now);
    });
}

/// Tests only: whether from now on a ray cuts a model's mesh through the placed copy the
/// simulation keeps and its grid (`true`, as the simulation does), or places the mesh again
/// and tests every triangle, as every ray did before 2026-12-27 (`false`). The old way is
/// kept for the tests that compare the two.
#[cfg(any(test, feature = "profile"))]
pub fn use_placed_meshes(use_them: bool) {
    USE_PLACED.with(|cell| cell.set(use_them));
}

/// Whether a ray uses the placed meshes the simulation keeps.
#[cfg(any(test, feature = "profile"))]
pub(crate) fn placed_meshes_used() -> bool {
    USE_PLACED.with(Cell::get)
}

/// Whether a ray uses the placed meshes the simulation keeps: always, outside the tests.
#[cfg(not(any(test, feature = "profile")))]
pub(crate) fn placed_meshes_used() -> bool {
    true
}

/// Counts a mesh a ray placed again and scanned whole: a cast, and its `triangles` tested.
pub(crate) fn count_scanned(triangles: usize) {
    count_cast();
    PLACED.with(|placed| placed.set(placed.get().saturating_add(1)));
    count_tested(triangles);
}

/// Counts `triangles` a ray tested.
pub(crate) fn count_tested(triangles: usize) {
    TESTED.with(|tested| tested.set(tested.get().saturating_add(triangles as u64)));
}

/// Counts `cells` of a grid a ray visited.
pub(crate) fn count_cells(cells: usize) {
    CELLS.with(|visited| visited.set(visited.get().saturating_add(cells as u64)));
}

/// The component `k` of `v` (0 is x): 0 for a `k` that is none.
fn at(v: [f64; 3], k: usize) -> f64 {
    v.get(k).copied().unwrap_or(0.0)
}

/// The element `k` of `v`: 0 for a `k` that is none.
fn at_usize(v: [usize; 3], k: usize) -> usize {
    v.get(k).copied().unwrap_or(0)
}

/// Writes `value` into the element `k` of `v`.
fn put_usize(v: &mut [usize; 3], k: usize, value: usize) {
    if let Some(slot) = v.get_mut(k) {
        *slot = value;
    }
}

/// The element `k` of `v`: 0 for a `k` that is none.
fn at_i64(v: [i64; 3], k: usize) -> i64 {
    v.get(k).copied().unwrap_or(0)
}

/// Writes `value` into the component `k` of `v`.
fn put(v: &mut [f64; 3], k: usize, value: f64) {
    if let Some(slot) = v.get_mut(k) {
        *slot = value;
    }
}

/// The collision mesh of a model placed once on the world axes, as the world places it for
/// an entity ([`TriMesh::placed`]), with a grid over its triangles for a ray to walk
/// ([`PlacedMesh::cut`]). Its triangles are shared with the solid of the model
/// ([`crate::solid::Footprint::Mesh`]), so a solid model keeps them once.
#[derive(Clone, Debug)]
pub struct PlacedMesh {
    /// The triangles, in the order of the mesh's indices: the order a whole scan tests them
    /// in, and the second key of the crossings' order.
    triangles: Arc<[Triangle]>,
    /// The grid over them.
    grid: Grid,
    /// What the mesh is made of, as its node names it in the asset.
    material: Option<Arc<str>>,
}

impl PlacedMesh {
    /// Whether a ray cuts the model of `e` through a placed copy: its model's collider is
    /// `trimesh` and the host handed the asset's meshes over (else the model meets as its
    /// box, [`World::model_mesh_trouble`]). The copy is made for an entity that stands still
    /// only: a body, a character and a door move without a change to their entity
    /// ([`crate::solid::Fixed::filling`]).
    pub(crate) fn kept_for(world: &World, e: &Entity) -> bool {
        world.model_collider(e) == Some(&ModelCollider::Trimesh)
            && e.model()
                .is_some_and(|model| !world.model_meshes_of(&model.asset).is_empty())
    }

    /// The placed `mesh` of a model, made of `material`: its triangles as they are, and the
    /// grid over them.
    pub fn of(mesh: &TriMesh, material: Option<&str>) -> PlacedMesh {
        let triangles: Arc<[Triangle]> = mesh.triangles().collect();
        let grid = Grid::over(&triangles);
        PlacedMesh {
            grid,
            triangles,
            material: material.map(Arc::from),
        }
    }

    /// Its triangles, shared with the solid of the model.
    pub fn triangles(&self) -> &[Triangle] {
        &self.triangles
    }

    /// What it is made of, as its node names it.
    pub fn material(&self) -> Option<&str> {
        self.material.as_deref()
    }

    /// How many triangles it holds.
    pub fn triangle_count(&self) -> usize {
        self.triangles.len()
    }

    /// How many bytes the grid over it takes, without the triangles (which it shares): its
    /// cells and the triangles they name.
    pub fn grid_bytes(&self) -> usize {
        self.grid.bytes()
    }

    /// How many cells its grid has, and how many triangles they name in all (a triangle that
    /// crosses several cells is named by each).
    pub fn grid_shape(&self) -> (usize, usize) {
        self.grid.shape()
    }

    /// The triangles, as an owned pointer (what the solid of the model shares).
    pub(crate) fn shared(&self) -> Arc<[Triangle]> {
        Arc::clone(&self.triangles)
    }

    /// [`crate::ray::cut_mesh`] over the placed triangles through the grid: where the ray
    /// from `origin` along `direction` enters the mesh and where it leaves it again, the
    /// cut the whole scan gives, to the bit. `None` for a ray that crosses no triangle.
    pub fn cut(&self, origin: [f64; 3], direction: [f64; 3]) -> Option<Cut> {
        self.cut_within(origin, direction, f64::INFINITY)
    }

    /// [`PlacedMesh::cut`] for a ray that is asked only up to `max_m`: the same cut when its
    /// entry lies that near (its exit may lie beyond, and is the whole scan's), `None` when
    /// the ray crosses no triangle within `max_m`. The walk stops at the reach when nothing
    /// is met by there: a crossing beyond it is never an answer. A reach that is not a
    /// number, or negative, meets nothing.
    pub fn cut_within(&self, origin: [f64; 3], direction: [f64; 3], max_m: f64) -> Option<Cut> {
        let dir = normalize(direction)?;
        if max_m.is_nan() || max_m < 0.0 {
            return None;
        }
        let mut hits = Vec::new();
        self.lead(origin, dir, max_m, &mut hits, false);
        if !hits.iter().any(|(_, hit)| hit.distance_m <= max_m) {
            return None;
        }
        cut_of(&mut hits, dir)
    }

    /// Whether the placed triangles are met within `max_m` of the ray from `origin` along
    /// `direction`: `Some` exactly where the entry of [`PlacedMesh::cut`] lies that near, the
    /// nearest crossing within the reach when there is one. For a question that asks whether
    /// anything is met within a reach and no more. A reach that is not a number, or negative,
    /// meets nothing; an infinite one meets whatever the ray meets.
    pub fn hit_within(&self, origin: [f64; 3], direction: [f64; 3], max_m: f64) -> Option<RayHit> {
        let dir = normalize(direction)?;
        if max_m.is_nan() || max_m < 0.0 {
            return None;
        }
        let mut hits = Vec::new();
        self.lead(origin, dir, max_m, &mut hits, true);
        hits.iter()
            .filter(|(_, hit)| hit.distance_m <= max_m)
            .map(|(_, hit)| *hit)
            .min_by(|a, b| a.distance_m.total_cmp(&b.distance_m))
    }

    /// Leads the ray from `origin` along the unit `dir` through the cells of the grid, testing
    /// every triangle filed in them ([`crate::ray::cross`]) and gathering the crossings in
    /// `hits`, each with its triangle's index. A crossing within `reach` lies in a cell the
    /// way enters by the reach (and the grid's margin, for the rounding of a cell), so the
    /// walk ends there when nothing is met by then. With `first_only`, the walk ends at the
    /// first cell after which a crossing lies within the reach; without, it ends when the
    /// entry and the exit of the cut are found and the way has left the exit behind by more
    /// than the margin (every crossing nearer than that lies in a cell the way led through
    /// already), wherever the exit lies: the exit is the whole scan's, beyond the reach too.
    fn lead(
        &self,
        origin: [f64; 3],
        dir: [f64; 3],
        reach: f64,
        hits: &mut Vec<(u32, RayHit)>,
        first_only: bool,
    ) {
        // As a whole scan: a ray from where nothing is finite crosses nothing.
        if !origin.iter().all(|c| c.is_finite()) {
            return;
        }
        count_cast();
        let mut candidates: Vec<u32> = Vec::new();
        let mut cells = 0usize;
        self.grid
            .walk(origin, dir, f64::INFINITY, &mut |t_enter, entries| {
                cells = cells.saturating_add(1);
                candidates.clear();
                candidates.extend_from_slice(entries);
                candidates.sort_unstable();
                candidates.dedup();
                count_tested(candidates.len());
                for &n in &candidates {
                    if let Some(triangle) = self.triangles.get(n as usize)
                        && let Some(hit) = cross(origin, dir, triangle)
                    {
                        hits.push((n, hit));
                    }
                }
                if !hits.iter().any(|(_, hit)| hit.distance_m <= reach) {
                    // Nothing met by the reach: on while a cell may still hold a crossing within
                    // it, no further.
                    return t_enter <= reach + GRID_MARGIN_M;
                }
                if first_only {
                    // A crossing within the reach is what was asked for.
                    return false;
                }
                if hits.len() < 2 {
                    return true;
                }
                hits.sort_by(crossing_order);
                let Some(entry) = hits.first().map(|(_, hit)| hit.distance_m) else {
                    return true;
                };
                match hits
                    .iter()
                    .find(|(_, hit)| hit.distance_m > entry + CUT_SAME_POINT_M)
                {
                    Some((_, exit)) => t_enter <= exit.distance_m + GRID_MARGIN_M,
                    None => true,
                }
            });
        count_cells(cells);
    }
}

/// The order of the crossings: by distance, then by the index of the triangle. The order a
/// whole scan's stable sort gave its crossings, which it gathered in index order.
fn crossing_order(x: &(u32, RayHit), y: &(u32, RayHit)) -> std::cmp::Ordering {
    x.1.distance_m
        .total_cmp(&y.1.distance_m)
        .then_with(|| x.0.cmp(&y.0))
}

/// A grid of cubic cells over the box around a mesh's triangles: for each cell, in
/// row-major order (x, then y, then z), the triangles whose box, grown by the margin, meets
/// it, in index order. A ray walks the cells its way leads through ([`Grid::walk`]).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Grid {
    /// The cells along x, y and z.
    counts: [usize; 3],
    /// The side of a cell, metres.
    cell: f64,
    /// The corner of the grid with the lowest coordinates.
    lo: [f64; 3],
    /// For each cell, where its triangles start in `entries`; one more at the end, so the
    /// difference of two neighbours is the cell's count.
    starts: Vec<u32>,
    /// The triangles of each cell, in index order.
    entries: Vec<u32>,
}

impl Grid {
    /// The grid over `triangles`: a cell about the size of a triangle, over the box around
    /// them grown by the margin, made coarser (by halvings of the resolution) until it has at
    /// most [`GRID_CELLS_MAX`] cells and names at most [`GRID_ENTRIES_MAX`] triangles. A
    /// triangle is filed in the cells its box meets, grown by how far outside the triangle
    /// the crossing test still accepts a crossing ([`MESH_EDGE_TOLERANCE`] of its edges); the
    /// grid's own box lies [`GRID_MARGIN_M`] further out still, so no cell boundary lies
    /// within rounding of a triangle's box: on a mesh whose triangles are as wide as its
    /// cells (a wall, a floor), each lies in one cell and not in its neighbours'. A triangle
    /// with a corner that is not finite is filed nowhere: the crossing test never accepts
    /// one.
    fn over(triangles: &[Triangle]) -> Grid {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        let mut reach = 0.0f64;
        let mut extent_sum = 0.0f64;
        let mut sized = 0usize;
        let mut boxes: Vec<([f64; 3], [f64; 3])> = Vec::with_capacity(triangles.len());
        for triangle in triangles {
            let [[ax, ay, az], [bx, by, bz], [cx, cy, cz]] = *triangle;
            if [ax, ay, az, bx, by, bz, cx, cy, cz]
                .iter()
                .any(|v| !v.is_finite())
            {
                boxes.push(([f64::NAN; 3], [f64::NAN; 3]));
                continue;
            }
            let box_lo = [ax.min(bx).min(cx), ay.min(by).min(cy), az.min(bz).min(cz)];
            let box_hi = [ax.max(bx).max(cx), ay.max(by).max(cy), az.max(bz).max(cz)];
            // How far outside the triangle the crossing test still accepts a crossing: the
            // edge tolerance of the way between its corners.
            let (e1, e2) = ([bx - ax, by - ay, bz - az], [cx - ax, cy - ay, cz - az]);
            let reach_here = MESH_EDGE_TOLERANCE
                * ((e1[0] * e1[0] + e1[1] * e1[1] + e1[2] * e1[2]).sqrt()
                    + (e2[0] * e2[0] + e2[1] * e2[1] + e2[2] * e2[2]).sqrt());
            reach = reach.max(reach_here);
            lo = [
                lo[0].min(box_lo[0]),
                lo[1].min(box_lo[1]),
                lo[2].min(box_lo[2]),
            ];
            hi = [
                hi[0].max(box_hi[0]),
                hi[1].max(box_hi[1]),
                hi[2].max(box_hi[2]),
            ];
            let extent = (box_hi[0] - box_lo[0])
                .max(box_hi[1] - box_lo[1])
                .max(box_hi[2] - box_lo[2]);
            extent_sum += extent;
            sized += 1;
            boxes.push((
                [
                    box_lo[0] - reach_here,
                    box_lo[1] - reach_here,
                    box_lo[2] - reach_here,
                ],
                [
                    box_hi[0] + reach_here,
                    box_hi[1] + reach_here,
                    box_hi[2] + reach_here,
                ],
            ));
        }
        let whole = (hi[0] - lo[0]).max(hi[1] - lo[1]).max(hi[2] - lo[2]);
        if sized == 0
            || ![lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]]
                .iter()
                .all(|v| v.is_finite())
            || !(whole.is_finite() && whole > 0.0)
        {
            // Nothing to file, or a box that is no box: a grid without cells.
            return Grid {
                counts: [1; 3],
                cell: 1.0,
                lo: [0.0; 3],
                starts: vec![0, 0],
                entries: Vec::new(),
            };
        }
        // The grid's box: the mesh's grown by more than any triangle's box is, so that no
        // cell boundary lies within rounding of a triangle's box.
        let grown = GRID_MARGIN_M + reach;
        let (lo, hi) = (
            [lo[0] - grown, lo[1] - grown, lo[2] - grown],
            [hi[0] + grown, hi[1] + grown, hi[2] + grown],
        );
        // A cell about the size of the mesh's triangles.
        let mean = extent_sum / sized as f64;
        let mut side = if mean.is_finite() && mean > 0.0 {
            mean
        } else {
            whole
        };
        if !(side.is_finite() && side > 0.0) {
            side = whole;
        }
        // The grid of that cell, and coarser ones while it has too many cells or names too
        // many triangles: each halving of the resolution is a cell twice as wide.
        let mut grid = Grid::filed(&boxes, lo, hi, side);
        for _ in 0..GRID_COARSENINGS_MAX {
            if grid.fits() {
                return grid;
            }
            side *= 2.0;
            grid = Grid::filed(&boxes, lo, hi, side);
        }
        // Coarser than every bound allows: one cell, the whole mesh, naming each triangle once.
        Grid::filed(&boxes, lo, hi, whole)
    }

    /// Whether the grid is within its bounds: at most [`GRID_CELLS_MAX`] cells, naming at most
    /// [`GRID_ENTRIES_MAX`] triangles.
    fn fits(&self) -> bool {
        self.starts.len() <= GRID_CELLS_MAX.saturating_add(1)
            && self.entries.len() <= GRID_ENTRIES_MAX
    }

    /// The grid of cells of `side` over the box `lo` to `hi` (as many along an axis as the
    /// box is wide, at least one, at most [`GRID_AXIS_CELLS_MAX`]), with the triangles whose
    /// grown boxes `boxes` meet each cell, filed by a count per cell. The grid's box is as
    /// wide as its cells along an axis make it: never narrower than the mesh's.
    fn filed(boxes: &[([f64; 3], [f64; 3])], lo: [f64; 3], hi: [f64; 3], side: f64) -> Grid {
        let counts: [usize; 3] = std::array::from_fn(|k| {
            let along = ((at(hi, k) - at(lo, k)) / side).ceil();
            let n = if along.is_finite() {
                usize::try_from(along.max(1.0) as i64).unwrap_or(GRID_AXIS_CELLS_MAX)
            } else {
                GRID_AXIS_CELLS_MAX
            };
            n.clamp(1, GRID_AXIS_CELLS_MAX)
        });
        // A cell the box's narrowest axis makes wide enough to cover it with its count.
        let cell = (0..3)
            .map(|k| (at(hi, k) - at(lo, k)) / at_usize(counts, k) as f64)
            .fold(side, |m, e| m.max(e));
        let [nx, ny, nz] = counts;
        let cells = nx.saturating_mul(ny).saturating_mul(nz);
        let column = |v: f64, k: usize| -> usize {
            let at = ((v - at(lo, k)) / cell).floor();
            let at = if at.is_finite() { at } else { 0.0 };
            usize::try_from(at.max(0.0) as i64)
                .unwrap_or(0)
                .min(at_usize(counts, k).saturating_sub(1))
        };
        // The cell range of each triangle's grown box, closed at both ends: a box that ends
        // on a cell's boundary is in the next cell too, where a way that runs in that
        // boundary is answered as crossing. A triangle that is not finite is filed nowhere.
        let mut ranges: Vec<Option<([usize; 3], [usize; 3])>> = Vec::with_capacity(boxes.len());
        let mut starts = vec![0u32; cells.saturating_add(1)];
        let mut total = 0usize;
        for (box_lo, box_hi) in boxes {
            let finite = |v: [f64; 3]| [v[0], v[1], v[2]].iter().all(|c| c.is_finite());
            if !finite(*box_lo) || !finite(*box_hi) {
                ranges.push(None);
                continue;
            }
            let from = std::array::from_fn(|k| column(at(*box_lo, k), k));
            let to = std::array::from_fn(|k| column(at(*box_hi, k), k));
            ranges.push(Some((from, to)));
            let [fx, fy, fz] = from;
            let [tx, ty, tz] = to;
            for z in fz..=tz {
                for y in fy..=ty {
                    for x in fx..=tx {
                        if let Some(slot) = starts.get_mut(x + nx * (y + ny * z)) {
                            *slot = slot.saturating_add(1);
                            total = total.saturating_add(1);
                        }
                    }
                }
            }
        }
        // The counts become the starts: each cell's start is the sum of the counts before
        // it, and the last is the count of all the entries.
        let mut running = 0u32;
        for slot in starts.iter_mut() {
            let count = *slot;
            *slot = running;
            running = running.saturating_add(count);
        }
        let mut entries = vec![0u32; total];
        let mut next = starts.clone();
        for (n, range) in ranges.iter().enumerate() {
            let Some((from, to)) = range else {
                continue;
            };
            let Ok(n) = u32::try_from(n) else {
                break;
            };
            let [fx, fy, fz] = *from;
            let [tx, ty, tz] = *to;
            for z in fz..=tz {
                for y in fy..=ty {
                    for x in fx..=tx {
                        if let Some(at) = next.get_mut(x + nx * (y + ny * z))
                            && let Some(slot) = entries.get_mut(*at as usize)
                        {
                            *slot = n;
                            *at = (*at).saturating_add(1);
                        }
                    }
                }
            }
        }
        Grid {
            counts,
            cell,
            lo,
            starts,
            entries,
        }
    }

    /// How many bytes the grid takes: its cells' starts and the triangles they name.
    pub(crate) fn bytes(&self) -> usize {
        (self.starts.len() + self.entries.len()) * std::mem::size_of::<u32>()
    }

    /// How many cells it has, and how many triangles they name in all.
    pub(crate) fn shape(&self) -> (usize, usize) {
        (self.starts.len().saturating_sub(1), self.entries.len())
    }

    /// The triangles of the cell `c`, in index order.
    fn cell_entries(&self, c: [usize; 3]) -> &[u32] {
        let [nx, ny, _] = self.counts;
        let [cx, cy, cz] = c;
        let at = cx + nx * (cy + ny * cz);
        let from = self.starts.get(at).copied().unwrap_or(0) as usize;
        let to = self.starts.get(at + 1).copied().unwrap_or(0) as usize;
        self.entries.get(from..to).unwrap_or(&[])
    }

    /// Leads `visit` through the cells the ray from `origin` along the unit `dir` passes
    /// through, from where it enters the grid's box (or from the origin, inside it) up to
    /// `t_end`, each with the distance along the ray where the way enters it and the
    /// triangles filed in it; `visit` returns `false` to stop. How many cells it visited.
    /// A ray that misses the box visits none.
    fn walk(
        &self,
        origin: [f64; 3],
        dir: [f64; 3],
        t_end: f64,
        visit: &mut impl FnMut(f64, &[u32]) -> bool,
    ) -> usize {
        // The way cut to the grid's box.
        let mut t0 = 0.0f64;
        let mut t1 = t_end;
        for k in 0..3 {
            let low = at(self.lo, k);
            let high = low + at_usize(self.counts, k) as f64 * self.cell;
            let (d, o) = (at(dir, k), at(origin, k));
            if d == 0.0 {
                if o < low || o > high {
                    return 0;
                }
                continue;
            }
            let ta = (low - o) / d;
            let tb = (high - o) / d;
            let (near, far) = if ta <= tb { (ta, tb) } else { (tb, ta) };
            t0 = t0.max(near);
            t1 = t1.min(far);
        }
        // (A way that does not reach the box, or a number that is not one, visits nothing.)
        if t0 > t1 || t0.is_nan() || t1.is_nan() {
            return 0;
        }
        let o = [
            origin[0] - self.lo[0],
            origin[1] - self.lo[1],
            origin[2] - self.lo[2],
        ];
        let c: [usize; 3] = std::array::from_fn(|k| {
            let at = (at(o, k) + at(dir, k) * t0) / self.cell;
            let at = if at.is_finite() { at } else { 0.0 };
            usize::try_from(at.max(0.0).floor() as i64)
                .unwrap_or(0)
                .min(at_usize(self.counts, k).saturating_sub(1))
        });
        let step: [i64; 3] = std::array::from_fn(|k| {
            let d = at(dir, k);
            if d > 0.0 {
                1
            } else if d < 0.0 {
                -1
            } else {
                0
            }
        });
        // Where the way crosses the boundary the cell ends with, along each axis it moves on.
        let mut t_max: [f64; 3] = std::array::from_fn(|k| {
            let (d, s) = (at(dir, k), at_i64(step, k));
            if s > 0 {
                ((at_usize(c, k) + 1) as f64 * self.cell - at(o, k)) / d
            } else if s < 0 {
                (at_usize(c, k) as f64 * self.cell - at(o, k)) / d
            } else {
                f64::INFINITY
            }
        });
        let mut c = c;
        let mut visited = 0usize;
        // However the numbers fall, a way leaves a grid after it visited every cell once.
        let most = self.starts.len().saturating_sub(1).saturating_add(2);
        let mut t_enter = t0;
        loop {
            visited += 1;
            if !visit(t_enter, self.cell_entries(c)) {
                break;
            }
            // The axis whose boundary comes first; of equals, the lowest.
            let mut first = 3usize;
            let mut t_next = f64::INFINITY;
            for k in 0..3 {
                let t_max_k = at(t_max, k);
                if at_i64(step, k) != 0 && t_max_k < t_next {
                    t_next = t_max_k;
                    first = k;
                }
            }
            if first == 3 || t_next > t1 || t_next.is_nan() {
                break;
            }
            t_enter = t_next;
            let next = at_usize(c, first) as i64 + at_i64(step, first);
            if next < 0 || next as usize >= at_usize(self.counts, first) {
                break;
            }
            put_usize(&mut c, first, next as usize);
            let boundary = if at_i64(step, first) > 0 {
                (next + 1) as f64
            } else {
                next as f64
            };
            put(
                &mut t_max,
                first,
                (boundary * self.cell - at(o, first)) / at(dir, first),
            );
            if visited >= most {
                break;
            }
        }
        visited
    }
}
