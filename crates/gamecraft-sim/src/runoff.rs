//! Water that runs over the terrain (`docs/design/run-water.md`): the layer of the running
//! world.
//!
//! The ground is a raster of square cells, `cell_m` to a side, over the terrain's square. A
//! cell holds a **volume** of water standing on the ground at its centre and a **wetness**:
//! how full the store of the soil under it is. Water moves between neighbours because the
//! water surface of one cell (ground plus water) is higher than its neighbour's: the
//! storage-cell model of Bates and De Roo (2000), with Manning's uniform-flow law. Over every
//! face the water goes from the higher surface to the lower, whichever side of the face it is
//! on: water runs downhill in every direction, and a world and its mirror image behave alike.
//! Every transfer is computed from the state at the start of the step, no cell gives more
//! than it holds, and each transfer is taken from one cell and given to the other, so water
//! is conserved by construction; no cell gives more than half of what would level it with its
//! neighbour, so the scheme is stable at any step. The design says the rest: the step, the
//! rain's sweep, the caps, how a cell's wetness picks a surface.
//!
//! The layer is state of the running world (AGENTS.md rule 6): it is hashed with it under
//! [`HASH_MARK_RUNOFF`], and the document holds its cells only where a session keeps the
//! result. Its cells are visited in the order of their index, never that of a hash table, and
//! all of it is `f64` with `+`, `-`, `*`, `/` and `sqrt`, and nothing else.

use crate::LayerOrigin;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use gamecraft_math::StateHasher;
use gamecraft_world::limits::{
    RUNOFF_CELLS_MAX, RUNOFF_DRAWN_M, RUNOFF_GIVE_WAY_MAX, SHEET_CELLS_MAX,
};
use gamecraft_world::{
    CHEZY_PER_MANNING, EntityId, HeightField, MovedRect, Runoff as Kept, RunoffCell, WaterArea,
    World, surface_at,
};

use crate::DT;
use crate::profile;
use crate::wetness::towards;

thread_local! {
    /// Cells of a sheet this thread looked at to tell whether it is dry, since it started.
    static DRY_LOOKS: Cell<u64> = const { Cell::new(0) };
}

/// How many cells of a sheet this thread looked at to tell whether anything stands on it
/// ([`Runoff::is_empty`]), since it started: a measure for tests (AGENTS.md rule 18). It
/// never affects a world and is not part of any state.
pub fn sheet_dry_looks() -> u64 {
    DRY_LOOKS.get()
}

/// The stride of the rain's sweep over `cells` cells: every cell is visited once per sweep,
/// as `(n * stride) mod cells`, and the stride lies near 0.618 of the count (a leap of the
/// golden ratio's share, so consecutive visits scatter over the terrain) and shares no factor
/// with it. Integers only. `cells` above 0.
fn sweep_stride(cells: u64) -> u64 {
    if cells <= 1 {
        return 1;
    }
    let target = ((cells as f64 * 0.618) as u64).max(1) | 1;
    let mut stride = target;
    for _ in 0..cells {
        if gcd(stride, cells) == 1 {
            return stride;
        }
        stride = stride.saturating_add(2);
    }
    1
}

/// The greatest common divisor of two positive numbers.
fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let rest = a % b;
        a = b;
        b = rest;
    }
    a
}

/// Every this many ticks the layer steps: 20 times a second. Water that runs over a quarry
/// floor is thin and slow; a third of the tick rate leaves the step its work and the other
/// ticks none.
pub const RUNOFF_STEP_TICKS: u64 = 3;
/// The step's time, seconds.
pub const RUNOFF_STEP_DT: f64 = DT * RUNOFF_STEP_TICKS as f64;
/// How many cells the rain visits a step (*The rain*): the bound on its work, whatever the
/// size of the terrain.
pub const RAIN_VISITS_PER_STEP: usize = 256;
/// A cell less deep than this, metres, does not flow: a film is held by the ground, and only
/// soaks or dries ([`gamecraft_world::limits::RUNOFF_FILM_M`], the depth from which water
/// costs a tyre grip).
pub const FILM_M: f64 = gamecraft_world::limits::RUNOFF_FILM_M;
/// How much faster a dry soil takes water than a soaked one: the rate is
/// `soak_mps * (1 + SUCTION_GAIN * (1 - wetness))`.
pub const SUCTION_GAIN: f64 = 1.0;
/// The mark of the layer in the state hash.
pub const HASH_MARK_RUNOFF: u64 = 0x_5275_6E6F_4DE4_0002;
/// The mark of the sheet in the state hash, after the layer's cells, only while any of its
/// cells holds water or soak.
pub const HASH_MARK_SHEET: u64 = 0x_5275_6E6F_5368_0001;
/// How far the ground drops at the terrain's edge and under a water, metres: what a cell
/// sees of the neighbour it spills into, so water runs off an edge as down a steep bank and
/// not as over a level lip.
pub const LIP_DROP_M: f64 = 1.0;

/// Why a pour was not taken.
#[derive(Clone, Debug, PartialEq)]
pub enum RunoffError {
    /// The world has no terrain.
    NoTerrain,
    /// The point is not on the terrain.
    OffTerrain([f64; 2]),
    /// The point lies under the water of an entity: the water component is the truth there.
    UnderWater(EntityId),
    /// The layer holds its cap of cells.
    Full(usize),
    /// The layer holds its cap of cells and every one of them holds water deep enough to be
    /// drawn: none can give way for water that is placed ([`RUNOFF_DRAWN_M`]).
    FullOfDrawnWater(usize),
    /// The volume is not a positive finite number of cubic metres.
    Volume(f64),
}

impl fmt::Display for RunoffError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RunoffError::NoTerrain => write!(f, "the world has no terrain"),
            RunoffError::OffTerrain(at) => {
                write!(f, "the point {}, {} is not on the terrain", at[0], at[1])
            }
            RunoffError::UnderWater(entity) => {
                write!(f, "the point lies under the water of entity {}", entity.0)
            }
            RunoffError::Full(cap) => {
                write!(f, "the layer is full: it keeps at most {cap} cells")
            }
            RunoffError::FullOfDrawnWater(cap) => write!(
                f,
                "the layer is full: it keeps at most {cap} cells, and every one holds \
                 water {RUNOFF_DRAWN_M} m deep or more, which is drawn, so none can give \
                 way for water that is placed"
            ),
            RunoffError::Volume(v) => write!(f, "the volume {v} is not above 0"),
        }
    }
}

/// What became of water offered to a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Given {
    /// Standing on the cell.
    Cell,
    /// Gone: off the terrain, under a water, or into the empty space of a world without
    /// ground.
    Spilled,
    /// Not taken: the layer is at its cap.
    Refused,
}

/// Why a cell the layer does not hold is needed ([`Runoff::give`]): what may make a cell
/// give way when the layer is full.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Need {
    /// A visit of the rain's sweep. Films do not push out films: at the cap it is refused.
    Rain,
    /// Water that was placed: a pour, a source, the document's cells at a take-over. It
    /// takes the place of the shallowest cell under the drawn depth. (The flow makes its
    /// cells by itself in the step, and makes room there, without coming through
    /// [`Runoff::give`].)
    Placed,
}

impl Need {
    /// Whether water of this kind makes a cell give way when the layer is full.
    fn makes_room(self) -> bool {
        self == Need::Placed
    }
}

/// How far the ground lies under a cell, and what its material does to water, read when the
/// cell entered the layer and again when a take-over changes the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Live {
    /// The water standing on the cell, cubic metres.
    volume_m3: f64,
    /// How full the store of the soil under the cell is, 0 to 1.
    wetness: f64,
    /// The ground at the cell's centre, metres.
    ground_m: f64,
    /// The ground's `soak_mps` once soaked.
    soak_mps: f64,
    /// The ground's Manning's `n`.
    manning_n: f64,
    /// What the step found beside the cell where the layer holds no cell ([`Beside`]):
    /// derived, no part of the state.
    beside: Beside,
}

/// Water on its way to a cell ([`Runoff::give`]): where, how much, how soaked the ground
/// under it is, what needs the cell, and the room that is made for it, if any.
#[derive(Debug)]
struct Offered<'a> {
    /// The point on the ground plane.
    at: [f64; 2],
    /// Cubic metres.
    volume: f64,
    /// How soaked the ground under the water is, 0 to 1.
    wetness: f64,
    /// Why the cell is needed.
    need: Need,
    /// The room made for placed water in this call: `None` for the rain, which makes none.
    room: Option<&'a mut Room>,
}

/// The room made for placed water, for as long as the call that makes it lasts
/// ([`Runoff::give`], [`Runoff::step`]): nothing that decides outlives the call it was made
/// in, so a joiner, a kept run and a replay, which have none of it, choose the same cells.
/// It names the cells the call gave to (they never give way in it), the cells the sources
/// stand on, and how many gave way: at most [`RUNOFF_GIVE_WAY_MAX`] a call.
#[derive(Debug)]
struct Room {
    /// The cells the call gave to, in the order of their index.
    given: Vec<[i64; 2]>,
    /// The cells the sources stand on, in the order of their index.
    fed: Vec<[i64; 2]>,
    /// How many cells gave way in the call.
    gave_way: usize,
    /// The cells that could give way, the least first, as far as the call found them.
    least: Vec<(f64, [i64; 2])>,
    /// Whether the cells were gone through for this call.
    found: bool,
}

/// What lies over one face of a cell, where the layer holds no cell there.
#[derive(Clone, Copy, Debug, Default)]
enum Face {
    /// Not looked at since the ground, the terrain's square or the waters last changed.
    #[default]
    Unknown,
    /// Ground on the terrain that no water stands over, this high at the middle of the cell
    /// that would lie there, metres: water that runs over the face makes a cell.
    Ground(f64),
    /// Off the terrain, under a water or without ground: what runs over the face is spilt.
    Drop,
}

/// What the step found over the four faces of a cell ([`FACES`]) where the layer holds no
/// cell: read from the ground once and kept with the cell, because the ground, the terrain's
/// square and the waters change far more seldom than the layer steps. It is let go when any
/// of them may have changed ([`Runoff::forget_faces`], [`Runoff::forget_faces_near`]) and
/// read again at the next step, so it is always what reading the ground would give.
///
/// Derived, and no part of the state: never hashed, never written to a document or sent,
/// and equal to every other, so two layers that hold the same water are equal whatever they
/// have looked at. A copy of a layer (a snapshot) takes it along as it is, which is right.
#[derive(Clone, Copy, Debug, Default)]
struct Beside([Face; 4]);

impl PartialEq for Beside {
    fn eq(&self, _: &Beside) -> bool {
        true
    }
}

impl Room {
    /// A room for a call, with the cells the sources of the layer stand on.
    fn for_the_call(sources: &[(EntityId, f64)], cell_m: f64, world: &World) -> Room {
        let mut fed: Vec<[i64; 2]> = sources
            .iter()
            .filter_map(|(id, _)| world.entity(*id))
            .filter_map(|entity| Kept::cell_of(cell_m, entity.position[0], entity.position[2]))
            .collect();
        fed.sort_unstable();
        fed.dedup();
        Room {
            given: Vec::new(),
            fed,
            gave_way: 0,
            least: Vec::new(),
            found: false,
        }
    }

    /// Names a cell the call gave to: nothing makes it give way in the call.
    fn given(&mut self, cell: [i64; 2]) {
        if let Err(at) = self.given.binary_search(&cell) {
            self.given.insert(at, cell);
        }
    }

    /// Whether `cell` may give way in the call: no cell the call gave to, nor one a source
    /// stands on.
    fn may_give_way(&self, cell: &[i64; 2]) -> bool {
        self.given.binary_search(cell).is_err() && self.fed.binary_search(cell).is_err()
    }

    /// The cells that could give way in the call, the least water first, ties to the lower
    /// index, at most [`RUNOFF_GIVE_WAY_MAX`] of them: found in one pass over the cells as
    /// they stand, the first time the call asks ([`Self::take`]). Each with what it held
    /// then; the ledger counts what it holds when it leaves.
    fn find(&mut self, cells: &BTreeMap<[i64; 2], Live>, drawn: f64) {
        if self.found {
            return;
        }
        let mut least: Vec<(f64, [i64; 2])> = Vec::with_capacity(RUNOFF_GIVE_WAY_MAX + 1);
        for (cell, live) in cells {
            let holds = live.volume_m3;
            if holds >= drawn || !self.may_give_way(cell) {
                continue;
            }
            if least.len() == RUNOFF_GIVE_WAY_MAX
                && least.last().is_some_and(|most| *most <= (holds, *cell))
            {
                continue;
            }
            let at = least.partition_point(|kept| *kept < (holds, *cell));
            least.insert(at, (holds, *cell));
            if least.len() > RUNOFF_GIVE_WAY_MAX {
                least.pop();
            }
        }
        self.least = least;
        self.found = true;
    }

    /// Takes the cell that gives way first: the least of those found ([`Self::find`]) that
    /// may still give way (the call did not give to it since). Whether one did, and its
    /// water as it stands now.
    fn take(&mut self, cells: &mut BTreeMap<[i64; 2], Live>, store: f64) -> Option<f64> {
        while let Some((_, cell)) = self.least.first().copied() {
            self.least.remove(0);
            if !self.may_give_way(&cell) {
                continue;
            }
            return cells
                .remove(&cell)
                .map(|live| live.volume_m3 + live.wetness * store);
        }
        None
    }
}

/// The step's own arrays, kept from step to step so that a step allocates nothing: the cells
/// in the order of their index, what each holds, and the places in that order of the four
/// cells beside it. [`Arrays::kept`] says whether they are the layer's cells as the map of
/// cells holds them. Then a step takes them as they are, reads again only the cells given to
/// since ([`Arrays::touched`]), and neither copies the map out nor finds the neighbours
/// again: a layer at its cap under rain, where every step moves the water and never a cell,
/// was copied out and linked afresh at every step. Whatever else changes the cells, their
/// ground or what they keep of their faces lets them go.
///
/// Derived, and no part of the state ([`Beside`]): never hashed, never written to a document
/// or sent, and equal to every other. A copy of a layer takes them along as they are.
#[derive(Clone, Debug, Default)]
struct Arrays {
    /// Whether `order` and `lives` are the layer's cells, in the order of their index and as
    /// the map holds them, and `around` the places of their neighbours.
    kept: bool,
    /// The cells of the step, in the order of their index.
    order: Vec<[i64; 2]>,
    /// The cells as they stand, in the order of `order`: as the map holds them between
    /// steps, and as they stood at the start of the flow while it runs.
    lives: Vec<Live>,
    /// For each of `order`, the places in it of the four cells beside it ([`FACES`],
    /// [`NO_CELL`] where the layer holds none).
    around: Vec<[u32; 4]>,
    /// Whether the flow looks at each of `order`: the cell holds the film or more, or a cell
    /// beside it does.
    flowing: Vec<bool>,
    /// The cells the sources, the rain, a pour or the document gave to since the arrays
    /// were last taken, whose water is read again.
    touched: Vec<[i64; 2]>,
    /// The cells the last step left with neither water nor soak: they left the layer.
    gone: Vec<[i64; 2]>,
    /// The cells the flow of the step makes, as the layer will hold them, without water: a
    /// flux that makes one names its place here ([`FlowTo::Made`]), so that a flux is small.
    fresh: Vec<([i64; 2], Live)>,
    /// The cells that give way in the step for a cell the flow makes: chosen where the flow
    /// decided, with their water as it stands then, and removed where the empty cells leave,
    /// where the map and these arrays agree. In the order of their index.
    yielding: Vec<[i64; 2]>,
}

impl PartialEq for Arrays {
    fn eq(&self, _: &Arrays) -> bool {
        true
    }
}

/// The four faces of a cell, in the order the step looks at them: west, east, north, south,
/// as the step to the cell beside.
const FACES: [(i64, i64); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];

/// No cell: the place in the step's order of a neighbour the layer does not hold.
const NO_CELL: u32 = u32::MAX;

/// The water the layer was given and where it went, cubic metres: at any tick
/// `given = on_grid + in_soil + percolated + evaporated + spilled`, to within the rounding of
/// the sums. Not hashed: it is the past.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ledger {
    /// All it was given: sources, pours, the rain, the document's cells.
    pub given_m3: f64,
    /// What went into the ground under the cells.
    pub soaked_m3: f64,
    /// What the ground passed on, soaked as it was.
    pub percolated_m3: f64,
    /// What dried into the air, from the cells and from the ground under them.
    pub evaporated_m3: f64,
    /// What left the terrain's edge or ran into a `water` component.
    pub spilled_m3: f64,
    /// What a source or the rain offered past the cap, and the layer did not take.
    pub refused_m3: f64,
}

/// The work of the last step, counted: what a test bounds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Work {
    /// The cells the layer held.
    pub cells: usize,
    /// The faces looked at: each face between two held cells once, by the cell with the lower
    /// index, and each face to ground the layer holds no cell of, by the cell beside it: at
    /// most four per cell.
    pub edges: usize,
    /// The faces that carried water.
    pub fluxes: usize,
    /// The cells the rain's sweep visited.
    pub visits: usize,
    /// How often the step asked the map of cells for a cell by its index: a lookup costs
    /// with the size of the layer, a cell reached through the step's own order does not.
    pub lookups: usize,
    /// How often the step read the ground at a face to ground the layer holds no cell of:
    /// its height, whether it is on the terrain and whether a water stands over it.
    pub probes: usize,
    /// The cells the flow looked at: that hold the film or more ([`FILM_M`]), or lie beside
    /// one that does. Only they can give over a face or be given to; the flow does not look
    /// at the others, which the soak and the dry still take.
    pub flowed: usize,
    /// How many cells the step went through in its passes over the whole layer: copied out
    /// of the map of cells into the step's arrays, their neighbours found, and written back
    /// from the copy they soak and dry in. A layer at rest in its cells, where nothing makes
    /// or empties one, is gone through once; the cells given to since are looked up one by
    /// one ([`Work::lookups`]) and are no pass.
    pub passes: usize,
    /// How many cells gave way in the step for water that was placed or spread ([`Room`],
    /// [`Arrays::yielding`]):
    /// a layer that is not full, or one the rain alone fills, makes none.
    pub gave_way: usize,
    /// The most water one visit of the rain gave in the step, cubic metres, 0 where none
    /// did: a visit gives the rain of a whole sweep at once, so this grows with the size of
    /// the terrain (`docs/design/run-water.md`, *The sweep*). How much, not how many: the
    /// lump a cell on a large map gets where the rain falls evenly on a small one.
    pub visit_most_m3: f64,
    /// The cells of the sheet the step went through, and how many cell passes it made over
    /// them ([`Work::passes`]); 0 where the map has no sheet.
    pub sheet_cells: usize,
    pub sheet_passed: usize,
    /// The faces of the sheet the step looked at, and those that carried water.
    pub sheet_edges: usize,
    pub sheet_fluxes: usize,
    /// The cells of the sheet the flow looked at, and how often the step asked the sheet's
    /// map of cells for a cell.
    pub sheet_flowed: usize,
    pub sheet_lookups: usize,
    /// The films the step weighed for the give-way rule ([`Room`]): one pass over the layer's
    /// cells when it ran, 0 when it did not. With no lump deep enough to be drawn beside
    /// ground the layer holds no cell of, it does not.
    pub films: usize,
}

/// A cell of the layer as it stands, for a reader.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RunoffRead {
    /// The cell, as `[ix, iz]`.
    pub cell: [i64; 2],
    /// How deep the water stands on the ground, metres.
    pub depth_m: f64,
    /// The water surface, metres: the ground at the cell's centre plus the depth.
    pub level_m: f64,
    /// How soaked the ground under it is, 0 to 1.
    pub wetness: f64,
    /// How far the terrain rises and falls within the cell, metres ([`relief_m`]): the sheet's
    /// cell's, read with its ground; 0 for a cell of the layer. A host drapes a film where the
    /// water is less than this.
    pub relief_m: f64,
}

/// A cell of the layer as a host reads it ([`RunoffView`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RunoffViewCell {
    /// The cell, as `[ix, iz]`.
    pub cell: [i64; 2],
    /// The water surface, metres: the ground at the cell's centre plus the depth.
    pub level_m: f64,
    /// How deep the water stands, metres.
    pub depth_m: f64,
    /// How soaked the ground under it is, 0 to 1.
    pub wetness: f64,
    /// How far the terrain rises and falls within the cell, metres: the sheet's cell's, 0 for
    /// a cell of the layer. The renderer drapes a film where the depth is less than this.
    pub relief_m: f64,
}

/// The layer as a host reads it: every cell with its water surface, its depth and its soak,
/// shared, as it stood when it last changed ([`Runoff::view`]), and the sheet's cells that
/// hold anything, where the map has a sheet.
#[derive(Debug, PartialEq)]
pub struct RunoffView {
    /// The side of a cell, metres.
    pub cell_m: f64,
    /// The layer it was read from ([`Runoff::origin`]).
    pub origin: LayerOrigin,
    /// How many times the layer changed since it was made ([`Runoff::revision`]): two views
    /// of one layer with one revision hold the same water.
    pub revision: u64,
    /// The cells in the order of their index.
    pub cells: Box<[RunoffViewCell]>,
    /// The sheet ([`Runoff::sheet_len`]) where the map has one, `None` on a smaller map.
    pub sheet: Option<Box<SheetView>>,
}

/// The sheet as a host reads it ([`RunoffView::sheet`]): the cells that hold water or soak,
/// at their own size, with their water surface, their depth and their soak.
#[derive(Debug, PartialEq)]
pub struct SheetView {
    /// The side of a cell of the sheet, metres.
    pub cell_m: f64,
    /// The cells in the order of their index.
    pub cells: Box<[RunoffViewCell]>,
}

impl RunoffView {
    /// How many cells it holds.
    pub fn len(&self) -> usize {
        self.cells.len()
    }

    /// Whether it holds none, of the layer or of the sheet.
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
            && self
                .sheet
                .as_ref()
                .is_none_or(|sheet| sheet.cells.is_empty())
    }

    /// The water standing at the point `x`, `z`: its surface and its depth, metres; `None`
    /// where the layer holds no cell there.
    pub fn at(&self, x: f64, z: f64) -> Option<(f64, f64)> {
        Kept::cell_of(self.cell_m, x, z).and_then(|cell| self.in_cell(cell))
    }

    /// The water standing in `cell`: its surface and its depth, metres.
    pub fn in_cell(&self, cell: [i64; 2]) -> Option<(f64, f64)> {
        let at = self.cells.binary_search_by(|c| c.cell.cmp(&cell)).ok()?;
        self.cells.get(at).map(|c| (c.level_m, c.depth_m))
    }
}

/// The sheet's shape: how many cells of the layer one of its cells spans on either axis,
/// the first of its cells, and how many there are on either axis ([`sheet_shape`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SheetShape {
    k: i64,
    first: [i64; 2],
    side: usize,
}

/// The steps a side of the grid a cell of the sheet's relief is read over: 9 by 9 samples
/// through a cell, at most 81 heights a cell, read once for as long as its ground stands.
pub const RELIEF_STEPS: usize = 8;

/// How far the terrain rises and falls within the cell `cell` of `cell_m` metres, from the
/// height field alone: the most less the least of the field over a grid of [`RELIEF_STEPS`]
/// steps a side through the cell. A road is not the terrain (its 2 cm says nothing about a
/// valley), so no road is asked. Water less than this is a film and follows the ground; more
/// is a pond and lies level.
pub fn relief_m(field: &HeightField, cell: [i64; 2], cell_m: f64) -> f64 {
    let x0 = cell[0] as f64 * cell_m;
    let z0 = cell[1] as f64 * cell_m;
    let step = cell_m / RELIEF_STEPS as f64;
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for j in 0..=RELIEF_STEPS {
        for i in 0..=RELIEF_STEPS {
            if let Some(h) = field
                .height_at(x0 + i as f64 * step, z0 + j as f64 * step)
                .filter(|h| h.is_finite())
            {
                lo = lo.min(h);
                hi = hi.max(h);
            }
        }
    }
    if lo.is_finite() && hi.is_finite() {
        (hi - lo).max(0.0)
    } else {
        0.0
    }
}

/// One grid of the water on the ground: its cells, at `cell_m` to a side, and what its step
/// keeps from one step to the next. The layer is a grid that holds a cell only where water
/// stands or the ground under it is soaked, at most `cap` of them, and whose empty cells
/// leave; the sheet ([`Runoff::sheet`]) is a grid over the whole terrain, every cell of it
/// held from the start, which never refuses and never lets one go. The step is the same
/// over either ([`step_grid`]): what differs is the grid's data, its side, its area, its cap,
/// whether its empty cells leave, the ground each of its cells was read from, and whose depth
/// the flow over a face goes with ([`Grid::upstream`]).
#[derive(Clone, Debug, Default, PartialEq)]
struct Grid {
    /// The side of a cell, metres.
    cell_m: f64,
    /// A cell's area, square metres.
    area: f64,
    /// The most cells the grid holds: past it a cell is not made (the layer), or that the
    /// grid covers (the sheet, which holds them all).
    cap: usize,
    /// Whether a cell left with neither water nor soak leaves the grid.
    leaves: bool,
    /// The sheet's cells over the terrain's square; `None` for the layer.
    span: Option<SheetShape>,
    /// Whether the flow over a face goes with the depth of the cell that gives (the sheet)
    /// or with the mean of both cells' depths (the layer, the law as it was pinned). With
    /// the mean, "every cell alike" and "two cells alternating" carry the same flux over a
    /// face, and near an edge the alternating state stands, held by the film (`lipripple`,
    /// `docs/design/run-water.md`); with the giver's depth a deep cell gives more than a
    /// shallow one and the alternation dies out. The steady depth of the closed form is the
    /// same either way.
    upstream: bool,
    /// The cells, by their index: visited in that order.
    cells: BTreeMap<[i64; 2], Live>,
    /// How far the terrain rises and falls within each cell of the sheet, metres (the most
    /// less the least of its height field over a grid of [`RELIEF_STEPS`] steps a side through
    /// the cell): derived from the ground, read when the cell's ground is read, no part of the
    /// state; empty for the layer. A host that drapes a film asks it of the layer instead of
    /// measuring it at every vertex of a drape. At most `cap` entries.
    relief: BTreeMap<[i64; 2], f64>,
    /// The flow's transfers of the step, in the order they were found, and what each cell of
    /// the step's order of cells would give over its faces and then has left to give: empty
    /// between steps, and reused from step to step so the step allocates nothing.
    fluxes: Vec<Flux>,
    demand: Vec<f64>,
    left: Vec<f64>,
    /// The cells of the step as arrays, and what it keeps of them from one step to the next
    /// ([`Arrays`]): the step works on these and asks the map of cells for nothing.
    arrays: Arrays,
}

impl Grid {
    /// An empty grid of cells `cell_m` to a side, at most `cap` of them.
    fn new(cell_m: f64, cap: usize, leaves: bool) -> Grid {
        Grid {
            cell_m,
            area: cell_m * cell_m,
            cap,
            leaves,
            ..Grid::default()
        }
    }

    /// The grid over other cells: its arrays are not its cells as the map holds them.
    fn unkept(&mut self) {
        self.arrays.kept = false;
    }
}

/// The sheet's cells for a terrain `half_m` half a side wide over cells `cell_m` to a side:
/// the smallest whole number `k` of the layer's cells such that the sheet covers the
/// terrain's cells (from the first of the rain's sweep, [`sheet_first`]) with at most
/// [`SHEET_CELLS_MAX`] of its own, with the first of them and how many there are on either
/// axis. A sheet cell spans the layer's cells `j * k` to `j * k + k - 1`, so its index 0 lies
/// where the layer's does.
fn sheet_shape(half_m: f64, cell_m: f64) -> SheetShape {
    let per_side = sheet_side(half_m, cell_m);
    let first_fine = sheet_first(per_side);
    let last_fine = first_fine + per_side - 1;
    let mut k = 1_i64;
    loop {
        let first = [first_fine.div_euclid(k), first_fine.div_euclid(k)];
        let last = last_fine.div_euclid(k);
        let side = usize::try_from(last - first[0] + 1).unwrap_or(usize::MAX);
        if side <= SHEET_CELLS_MAX && side.checked_mul(side).is_some_and(|n| n <= SHEET_CELLS_MAX) {
            return SheetShape { k, first, side };
        }
        // One more cell of the layer a side: at `k` the side of the terrain's cells the
        // sheet is one cell wide, so this ends.
        k = k.saturating_add(1);
    }
}

/// How many cells of the layer cover the terrain's square on either axis, rounded up: what
/// the rain's sweep goes through.
fn sheet_side(half_m: f64, cell_m: f64) -> i64 {
    (2.0 * half_m / cell_m).ceil().max(1.0) as i64
}

/// The first cell of the layer on either axis: the terrain's square in `per_side` cells
/// from it, as the rain's sweep counts them.
fn sheet_first(per_side: i64) -> i64 {
    -((per_side + 1) / 2)
}

/// The last cell of the sheet on either axis, `[x, z]`.
fn span_end(shape: SheetShape) -> [i64; 2] {
    let last = shape.first[0].saturating_add(shape.side as i64 - 1);
    [last, shape.first[1].saturating_add(shape.side as i64 - 1)]
}

/// The ground of a cell of the sheet: the mean of the terrain's samples that lie in its
/// square, so that the mass and the slope of the water over it are right; `None` where the
/// terrain's samples are coarser than the square and none lies in it. The samples are summed
/// in the order of the field, so the mean is the same on every run.
fn mean_ground(heights: &HeightField, cell: [i64; 2], side: f64) -> Option<f64> {
    if !(side.is_finite() && side > 0.0) {
        return None;
    }
    let [x0, z0] = [cell[0] as f64 * side, cell[1] as f64 * side];
    let (x1, z1) = (x0 + side, z0 + side);
    let [mx, mz] = heights.min();
    let sample_m = heights.cell_m();
    if !(sample_m.is_finite() && sample_m > 0.0) {
        return None;
    }
    let col0 = ((x0 - mx) / sample_m).floor().max(0.0) as usize;
    let row0 = ((z0 - mz) / sample_m).floor().max(0.0) as usize;
    let (mut sum, mut count) = (0.0_f64, 0_usize);
    for row in row0..heights.rows() {
        let z = mz + row as f64 * sample_m;
        if z >= z1 {
            break;
        }
        if z < z0 {
            continue;
        }
        for col in col0..heights.cols() {
            let x = mx + col as f64 * sample_m;
            if x >= x1 {
                break;
            }
            if x < x0 {
                continue;
            }
            if let Some(height) = heights.sample(col, row) {
                sum += f64::from(height);
                count += 1;
            }
        }
    }
    (count > 0).then(|| sum / count as f64)
}

/// The water that runs over the terrain, as the running world holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct Runoff {
    /// The layer's numbers as the document gives them.
    settings: Kept,
    /// The side of a cell of the layer, metres.
    cell_m: f64,
    /// A cell of the layer's area, square metres.
    area: f64,
    /// Half the terrain's side, metres: the cells run from `-half_m` to `half_m`.
    half_m: f64,
    /// How many cells the terrain's square holds at the layer's size, for the rain's sweep.
    terrain_cells: f64,
    /// How fast standing water dries, metres a second.
    evaporation_mps: f64,
    /// How much water soaks the ground under a cell, metres of depth.
    store_m: f64,
    /// The layer: the cells where water is placed, runs or pools, at most
    /// [`RUNOFF_CELLS_MAX`] of them.
    fine: Grid,
    /// The sheet: a grid over the whole terrain whose cells are whole multiples of the
    /// layer's, where the rain that ponds stands on a map with more cells than the layer may
    /// hold ([`Runoff::sheet_m`]); `None` on every smaller map, where the rain falls on the
    /// layer as it always did. Its cells are all held from the start, so a step of it is
    /// bounded by [`SHEET_CELLS_MAX`] whatever the map (`docs/design/run-water.md`, *The
    /// sheet*).
    sheet: Option<Grid>,
    /// Whether nothing stands on the sheet and none of its ground is soaked (or there is
    /// none): what its cells say, read from them once after each thing that changes them
    /// ([`Self::note_whether_dry`]). Every character asks it several times a tick, and a dry
    /// sheet tells only after its last cell.
    sheet_dry: bool,
    /// The sources of the running world, in id order: the entity and its rate.
    sources: Vec<(EntityId, f64)>,
    /// The water the layer was given and where it went.
    ledger: Ledger,
    /// How many steps it stepped.
    steps: u64,
    /// How many times the ground under a held cell was read again since the layer was made:
    /// every cell on a take-over that refreshes or re-grids, the moved cells on a dig or a
    /// fill. What proves a dig reads its cells only ([`Runoff::ground_rereads`]).
    rereads: u64,
    /// How many times it changed: what a host compares to know whether to draw again.
    revision: u64,
    /// Which layer the revision counts for; no part of the state.
    origin: LayerOrigin,
    /// The work of the last step.
    work: Work,
}

impl Runoff {
    /// An empty layer over no terrain, at the engine's numbers.
    pub fn empty() -> Runoff {
        Runoff::with(Kept::default(), 0.0)
    }

    /// The layer of a world that starts to play: the document's numbers and its cells, which
    /// the document then keeps no more (the running world's layer is the truth). `heights` is
    /// the ground; without one every cell is spilled.
    pub fn of(world: &mut World, heights: Option<&HeightField>) -> Runoff {
        let settings = world.runoff.clone().unwrap_or_default();
        let half = terrain_half(world);
        let mut layer = Runoff::with(settings.clone(), half);
        layer.settings = settings;
        // The sheet, where the map has more cells than the layer may hold. `of` runs once at
        // the start of a play and is no command on a running world, so it may walk the world
        // for its waters here, as the layer's own reading of the ground below does: a cell of
        // the sheet under a pond, a lake or the sea is not held.
        let areas = gamecraft_world::water_areas(world);
        layer.sheet_fit(world, heights, &areas);
        // With the ground known the document's cells are the layer's at once; without it
        // they wait for the take-over that knows it (the simulation's first).
        if heights.is_some() {
            layer.take_the_document(world, heights, &[]);
        }
        layer.sources_of(world);
        layer.note_whether_dry();
        layer
    }

    fn with(settings: Kept, half_m: f64) -> Runoff {
        let cell_m = settings.cell_size();
        let mut layer = Runoff {
            settings: settings.clone(),
            cell_m,
            area: cell_m * cell_m,
            half_m,
            terrain_cells: 0.0,
            evaporation_mps: settings.evaporation(),
            store_m: settings.store_m(),
            fine: Grid::new(cell_m, RUNOFF_CELLS_MAX, true),
            sheet: None,
            sheet_dry: true,
            sources: Vec::new(),
            ledger: Ledger::default(),
            steps: 0,
            rereads: 0,
            revision: 0,
            origin: LayerOrigin::default(),
            work: Work::default(),
        };
        layer.terrain_cells = layer.cells_of_the_terrain();
        layer
    }

    /// How many cells of the layer's size cover the terrain's square, rounded up.
    fn cells_of_the_terrain(&self) -> f64 {
        if self.cell_m > 0.0 && self.half_m > 0.0 {
            let per_side = (2.0 * self.half_m / self.cell_m).ceil();
            per_side * per_side
        } else {
            0.0
        }
    }

    /// The entities with a `runoff_source`, in id order, with their rates.
    fn sources_of(&mut self, world: &World) {
        self.sources.clear();
        self.sources.extend(world.entities().filter_map(|entity| {
            entity
                .runoff_source()
                .map(|source| (entity.id, source.rate_m3_per_s))
        }));
    }

    /// A take-over ([`gamecraft_sim::Sim::replace_world`]): the numbers of the layer as the
    /// world now gives them, its cells re-gridded where the size changed; the water the
    /// change puts on the ground (`runoff.cells` of the incoming world: what a `water.pour`
    /// wrote) given to the layer, after which the running world's document keeps no cell
    /// again; the sources; and the ground read again: under every cell when `refresh` (the
    /// terrain, the painted layers, the surfaces or the waters changed, or nothing is known
    /// of where it moved), else under the cells over `moved` alone, the rectangles the ground
    /// moved in ([`HeightField::moved_from`]; [`Runoff::ground_moved`]). `since`: the
    /// entities that differ from the world of the take-over before, in id order, when they
    /// can be listed; the sources are then looked for among them alone.
    pub fn take_over(
        &mut self,
        world: &mut World,
        heights: Option<&HeightField>,
        areas: &[WaterArea],
        refresh: bool,
        moved: &[MovedRect],
        since: Option<&[EntityId]>,
    ) {
        // Another world: its ground, its square and its waters may be others, and a source
        // may stand elsewhere or be gone.
        self.forget_faces();
        let settings = world.runoff.clone().unwrap_or_default();
        if settings.cell_size() != self.cell_m {
            self.regrid(settings.cell_size(), heights);
        }
        self.settings = settings;
        self.half_m = terrain_half(world);
        self.terrain_cells = self.cells_of_the_terrain();
        self.evaporation_mps = self.settings.evaporation();
        self.store_m = self.settings.store_m();
        self.sheet_fit(world, heights, areas);
        self.take_the_document(world, heights, areas);
        if refresh {
            self.refresh(world, heights, areas);
            self.sheet_refresh(world, heights, areas);
        } else {
            self.ground_moved(world, heights, areas, moved);
            self.sheet_ground_moved(world, heights, areas, moved);
        }
        match since {
            Some(ids) => self.sources_since(world, ids),
            None => self.sources_of(world),
        }
        self.note_whether_dry();
    }

    /// [`Runoff::sources_of`] for a world that differs from the one the sources were listed
    /// for in the entities `ids` alone (in id order): what each of them was is taken out and
    /// what it is now put in, and nothing is touched when none of them was or is a source.
    fn sources_since(&mut self, world: &World, ids: &[EntityId]) {
        let rate = |id: &EntityId| {
            world
                .entity(*id)
                .and_then(|entity| entity.runoff_source())
                .map(|source| (*id, source.rate_m3_per_s))
        };
        let was = |sources: &[(EntityId, f64)], id: &EntityId| {
            sources
                .binary_search_by_key(id, |(source, _)| *source)
                .is_ok()
        };
        if !ids
            .iter()
            .any(|id| was(&self.sources, id) || rate(id).is_some())
        {
            return;
        }
        self.sources
            .retain(|(id, _)| ids.binary_search(id).is_err());
        self.sources.extend(ids.iter().filter_map(rate));
        self.sources.sort_by_key(|(id, _)| *id);
    }

    /// The water the document puts on the ground (`runoff.cells` of `world`) is given to the
    /// layer, and the document keeps no cell after: while the world plays the layer is the
    /// truth.
    fn take_the_document(
        &mut self,
        world: &mut World,
        heights: Option<&HeightField>,
        areas: &[WaterArea],
    ) {
        let Some(runoff) = world.runoff.as_mut() else {
            return;
        };
        if runoff.cells.is_empty() && runoff.sheet.is_empty() {
            return;
        }
        let kept = std::mem::take(&mut runoff.cells);
        // The document's sheet is the layer's again: its water goes back to the cells of the
        // sheet it names, where the map has one of that size ([`Self::sheet_fit`] made it
        // first); elsewhere it is the layer's, given as placed water.
        let sheet = std::mem::take(&mut runoff.sheet);
        let sheet_m = runoff.sheet_cell_m.take();
        self.take_the_document_sheet(world, heights, areas, sheet, sheet_m);
        // The document's water is placed water: in a full layer it makes room, in one room
        // for the whole take-over, over the cells as they stand at each cell of it.
        let mut room = Room::for_the_call(&self.sources, self.cell_m, world);
        for cell in kept {
            let [x, z] = Kept::centre_of(cell.cell, self.cell_m);
            let volume = cell.depth_m * self.area;
            match self.give(
                world,
                heights,
                areas,
                Offered {
                    at: [x, z],
                    volume,
                    wetness: cell.wetness,
                    need: Need::Placed,
                    room: Some(&mut room),
                },
            ) {
                Given::Cell | Given::Spilled => self.ledger.given_m3 += volume,
                Given::Refused => self.ledger.refused_m3 += volume,
            }
        }
    }

    /// The sheet the document keeps ([`gamecraft_world::Runoff::sheet`]) goes back to the
    /// sheet of the running world where its cells are those of the map's sheet, by the cell
    /// each names; elsewhere (no sheet on this map, one of another size, or a cell the map's
    /// sheet does not hold) its water is given to the layer as placed water, by the centre of
    /// its cell, as the document's cells are.
    fn take_the_document_sheet(
        &mut self,
        world: &mut World,
        heights: Option<&HeightField>,
        areas: &[WaterArea],
        sheet: Vec<gamecraft_world::RunoffCell>,
        sheet_m: Option<f64>,
    ) {
        let same = self
            .sheet
            .as_ref()
            .filter(|grid| Some(grid.cell_m) == sheet_m)
            .is_some();
        let cell_m = sheet_m.unwrap_or(self.cell_m);
        for kept in sheet {
            if same && let Some(grid) = self.sheet.as_mut() {
                let volume = kept.depth_m * grid.area;
                if let Some(live) = grid.cells.get_mut(&kept.cell) {
                    live.volume_m3 += volume;
                    live.wetness = live.wetness.max(kept.wetness.clamp(0.0, 1.0));
                    self.ledger.given_m3 += volume;
                    grid.arrays.touched.push(kept.cell);
                    continue;
                }
            }
            self.give_a_sheet_cell(world, heights, areas, kept, cell_m);
        }
        if same && let Some(grid) = self.sheet.as_mut() {
            grid.unkept();
        }
    }

    /// A cell of a kept sheet goes to the layer as placed water, by the centre of its cell.
    fn give_a_sheet_cell(
        &mut self,
        world: &mut World,
        heights: Option<&HeightField>,
        areas: &[WaterArea],
        kept: gamecraft_world::RunoffCell,
        sheet_m: f64,
    ) {
        let [x, z] = Kept::centre_of(kept.cell, sheet_m);
        let volume = kept.depth_m * sheet_m * sheet_m;
        let mut room = Room::for_the_call(&self.sources, self.cell_m, world);
        match self.give(
            world,
            heights,
            areas,
            Offered {
                at: [x, z],
                volume,
                wetness: kept.wetness,
                need: Need::Placed,
                room: Some(&mut room),
            },
        ) {
            Given::Cell | Given::Spilled => self.ledger.given_m3 += volume,
            Given::Refused => self.ledger.refused_m3 += volume,
        }
    }

    /// The same water on cells `to_m` to a side: every cell's water and soak given to the cell
    /// that holds its centre, the ground under each read again where there is a ground.
    pub fn regrid(&mut self, to_m: f64, heights: Option<&HeightField>) {
        if !to_m.is_finite() || to_m <= 0.0 || to_m == self.cell_m {
            return;
        }
        // Other cells altogether.
        self.fine.arrays.kept = false;
        let from_m = self.cell_m;
        let cells = std::mem::take(&mut self.fine.cells);
        self.settings.cell_m = Some(to_m);
        self.cell_m = to_m;
        self.area = to_m * to_m;
        self.fine.cell_m = to_m;
        self.fine.area = self.area;
        self.terrain_cells = self.cells_of_the_terrain();
        // What lands in each new cell: the first old cell's ground, the water of all as a
        // volume, the wetnesses to average and how many there are.
        let mut landed: BTreeMap<[i64; 2], (Live, f64, u32)> = BTreeMap::new();
        for (cell, live) in cells {
            let [x, z] = Kept::centre_of(cell, from_m);
            let Some(to) = Kept::cell_of(to_m, x, z) else {
                self.ledger.spilled_m3 += live.volume_m3;
                continue;
            };
            let ground_m = heights
                .and_then(|h| {
                    let [cx, cz] = Kept::centre_of(to, to_m);
                    h.height_at(cx, cz)
                })
                .unwrap_or(live.ground_m);
            match landed.get_mut(&to) {
                Some((first, wetnesses, count)) => {
                    first.volume_m3 += live.volume_m3;
                    *wetnesses += live.wetness;
                    *count = count.saturating_add(1);
                }
                None => {
                    // On another grid the faces are others.
                    let live = Live {
                        ground_m,
                        beside: Beside::default(),
                        ..live
                    };
                    landed.insert(to, (live, live.wetness, 1));
                }
            }
        }
        self.rereads = self.rereads.saturating_add(landed.len() as u64);
        self.fine.cells = landed
            .into_iter()
            .map(|(cell, (mut live, wetnesses, count))| {
                live.wetness = wetnesses / f64::from(count.max(1));
                (cell, live)
            })
            .collect();
        self.revision = self.revision.wrapping_add(1);
    }

    /// The sheet, where the map has one ([`Runoff::sheet`]): made where the terrain has more
    /// cells than the layer may hold and the ground is known, made again where its cells are
    /// not those of the terrain now (another size of cell, another square), the water of the
    /// old carried by the centre of each of its cells; let go, its water spilt, where the
    /// ground is not known or the map has no more cells than the cap. Nothing done where
    /// the sheet is the terrain's already: the ground under its cells is read again by
    /// [`Self::refresh`] or [`Self::ground_moved`], as the layer's is.
    fn sheet_fit(&mut self, world: &World, heights: Option<&HeightField>, areas: &[WaterArea]) {
        let shape = heights
            .filter(|_| self.terrain_cells > RUNOFF_CELLS_MAX as f64)
            .map(|_| sheet_shape(self.half_m, self.cell_m));
        if shape.is_some() && self.sheet.as_ref().and_then(|sheet| sheet.span) == shape {
            return;
        }
        let old = self.sheet.take();
        let Some(shape) = shape else {
            if let Some(old) = old {
                let spilt: f64 = old.cells.values().map(|live| live.volume_m3).sum();
                self.ledger.spilled_m3 += spilt;
            }
            return;
        };
        // What lands in each new cell: the water of all the old cells whose centres fall in
        // it, their wetnesses to average and how many there are.
        let sheet_m = shape.k as f64 * self.cell_m;
        let mut landed: BTreeMap<[i64; 2], (f64, f64, u32)> = BTreeMap::new();
        if let Some(old) = old {
            for (cell, live) in old.cells {
                if live.volume_m3 <= 0.0 && live.wetness <= 0.0 {
                    continue;
                }
                let [x, z] = Kept::centre_of(cell, old.cell_m);
                match Kept::cell_of(sheet_m, x, z) {
                    Some(to) => match landed.get_mut(&to) {
                        Some((volume, wetnesses, count)) => {
                            *volume += live.volume_m3;
                            *wetnesses += live.wetness;
                            *count = count.saturating_add(1);
                        }
                        None => {
                            landed.insert(to, (live.volume_m3, live.wetness, 1));
                        }
                    },
                    None => self.ledger.spilled_m3 += live.volume_m3,
                }
            }
        }
        self.sheet = Some(Grid {
            cell_m: sheet_m,
            area: sheet_m * sheet_m,
            cap: SHEET_CELLS_MAX,
            leaves: false,
            span: Some(shape),
            upstream: true,
            ..Grid::default()
        });
        let spilt = self.sheet_read_the_ground(world, heights, areas, &landed);
        self.ledger.spilled_m3 += spilt;
        self.rereads = self.rereads.saturating_add(
            self.sheet
                .as_ref()
                .map_or(0, |sheet| sheet.cells.len() as u64),
        );
    }

    /// Reads the ground under every cell of the sheet, and what its material does to water,
    /// into the cells; a cell whose centre lies off the terrain or under a water is not held
    /// (the water is the truth there). `landed`: the water carried to a cell by its centre
    /// ([`Self::sheet_fit`], [`Self::sheet_refresh`]), as a volume, the wetnesses to average
    /// and how many came. What was carried to a cell not held: spilt.
    fn sheet_read_the_ground(
        &mut self,
        world: &World,
        heights: Option<&HeightField>,
        areas: &[WaterArea],
        landed: &BTreeMap<[i64; 2], (f64, f64, u32)>,
    ) -> f64 {
        let Some(heights) = heights else {
            return 0.0;
        };
        let Some(shape) = self.sheet.as_ref().and_then(|sheet| sheet.span) else {
            return 0.0;
        };
        let sheet_m = shape.k as f64 * self.cell_m;
        let mut cells = BTreeMap::new();
        let mut relief = BTreeMap::new();
        let mut spilt = 0.0;
        let end = span_end(shape);
        for jx in shape.first[0]..=end[0] {
            for jz in shape.first[1]..=end[1] {
                let cell = [jx, jz];
                let [cx, cz] = Kept::centre_of(cell, sheet_m);
                let carried = landed.get(&cell).copied();
                let Some(ground) = mean_ground(heights, cell, sheet_m)
                    .filter(|_| self.on_square(cx, cz))
                    .filter(|ground| !under_water(areas, cx, cz, *ground))
                else {
                    if let Some((volume, _, _)) = carried {
                        spilt += volume;
                    }
                    continue;
                };
                let (soak_mps, manning_n) = ground_of(world, Some(heights), cx, cz);
                let (volume_m3, wetness) = match carried {
                    Some((volume, wetnesses, count)) => {
                        (volume, wetnesses / f64::from(count.max(1)))
                    }
                    None => (0.0, 0.0),
                };
                cells.insert(
                    cell,
                    Live {
                        volume_m3,
                        wetness,
                        ground_m: ground,
                        soak_mps,
                        manning_n,
                        beside: Beside::default(),
                    },
                );
                relief.insert(cell, relief_m(heights, cell, sheet_m));
            }
        }
        if let Some(sheet) = self.sheet.as_mut() {
            sheet.relief = relief;
            sheet.cells = cells;
            sheet.arrays = Arrays::default();
        }
        spilt
    }

    /// The ground under the sheet read again after a change of the terrain, its layers, its
    /// surfaces or its waters ([`Self::refresh`]): every cell of it, as the layer's, carrying
    /// what each held.
    fn sheet_refresh(&mut self, world: &World, heights: Option<&HeightField>, areas: &[WaterArea]) {
        if self.sheet.is_none() {
            return;
        }
        let mut landed = BTreeMap::new();
        if let Some(sheet) = self.sheet.as_ref() {
            for (cell, live) in &sheet.cells {
                if live.volume_m3 > 0.0 || live.wetness > 0.0 {
                    landed.insert(*cell, (live.volume_m3, live.wetness, 1));
                }
            }
        }
        let spilt = self.sheet_read_the_ground(world, heights, areas, &landed);
        self.ledger.spilled_m3 += spilt;
        self.rereads = self.rereads.saturating_add(
            self.sheet
                .as_ref()
                .map_or(0, |sheet| sheet.cells.len() as u64),
        );
        if let Some(sheet) = self.sheet.as_mut() {
            sheet.unkept();
        }
    }

    /// The ground moved under `moved` and nowhere else ([`Self::ground_moved`]): the cells
    /// of the sheet whose square meets a rectangle read the ground again, and only those. A
    /// cell whose centre came off the terrain or under a water lets go of what it holds.
    fn sheet_ground_moved(
        &mut self,
        world: &World,
        heights: Option<&HeightField>,
        areas: &[WaterArea],
        moved: &[MovedRect],
    ) {
        let Some(heights) = heights else {
            return;
        };
        let Some((sheet_m, shape)) = self
            .sheet
            .as_ref()
            .and_then(|sheet| Some((sheet.cell_m, sheet.span?)))
        else {
            return;
        };
        let end = span_end(shape);
        let mut read = 0u64;
        let mut spilt = 0.0;
        for rect in moved {
            let (Some(first), Some(last)) = (
                Kept::cell_of(sheet_m, rect.min[0], rect.min[1]),
                Kept::cell_of(sheet_m, rect.max[0], rect.max[1]),
            ) else {
                continue;
            };
            let first = [first[0].max(shape.first[0]), first[1].max(shape.first[1])];
            let last = [last[0].min(end[0]), last[1].min(end[1])];
            if first[0] > last[0] || first[1] > last[1] {
                continue;
            }
            for jx in first[0]..=last[0] {
                for jz in first[1]..=last[1] {
                    let cell = [jx, jz];
                    let [cx, cz] = Kept::centre_of(cell, sheet_m);
                    let on = self.on_square(cx, cz);
                    let Some(sheet) = self.sheet.as_mut() else {
                        break;
                    };
                    let ground = mean_ground(heights, cell, sheet_m)
                        .filter(|_| on)
                        .filter(|ground| !under_water(areas, cx, cz, *ground));
                    let Some(ground) = ground else {
                        if let Some(live) = sheet.cells.remove(&cell) {
                            spilt += live.volume_m3;
                        }
                        sheet.relief.remove(&cell);
                        continue;
                    };
                    let Some(live) = sheet.cells.get_mut(&cell) else {
                        continue;
                    };
                    let (soak_mps, manning_n) = ground_of(world, Some(heights), cx, cz);
                    // The relief of the cell's ground again: the ground moved under it.
                    let relief = relief_m(heights, cell, sheet_m);
                    if live.ground_m != ground
                        || live.soak_mps != soak_mps
                        || live.manning_n != manning_n
                        || sheet.relief.get(&cell).is_none_or(|r| r != &relief)
                    {
                        live.ground_m = ground;
                        live.soak_mps = soak_mps;
                        live.manning_n = manning_n;
                        sheet.relief.insert(cell, relief);
                        self.revision = self.revision.wrapping_add(1);
                    }
                    read += 1;
                }
            }
        }
        self.ledger.spilled_m3 += spilt;
        self.rereads = self.rereads.saturating_add(read);
    }

    /// Reads the ground under every cell again, and what its material does to water; a cell
    /// that left the terrain, or now lies under a water, spills what it holds.
    fn refresh(&mut self, world: &World, heights: Option<&HeightField>, areas: &[WaterArea]) {
        let mut spilled = 0.0;
        let mut read = 0u64;
        let (cell_m, half_m) = (self.cell_m, self.half_m);
        self.fine.cells.retain(|cell, live| {
            let Some(heights) = heights else {
                spilled += live.volume_m3;
                return false;
            };
            match read_under(live, *cell, cell_m, half_m, world, heights, areas) {
                Under::Gone => {
                    spilled += live.volume_m3;
                    false
                }
                Under::Same | Under::Moved => {
                    read += 1;
                    true
                }
            }
        });
        self.ledger.spilled_m3 += spilled;
        self.rereads = self.rereads.saturating_add(read);
    }

    /// The ground moved under `moved` and nowhere else, between two steps
    /// ([`gamecraft_world::HeightField::moved_from`]): the cells over it read the ground
    /// again as [`refresh`] does, and only those. A cell is looked up by its index over each
    /// rectangle, so the work is the cells over the moved ground and not the cells the layer
    /// holds; a rectangle over more cells than the layer holds is gone through in the
    /// layer's own order instead. What left the terrain or came under a water is spilled; a
    /// cell whose ground or material is another keeps its water and stands on it. Every cell
    /// read is counted ([`Runoff::ground_rereads`]), and the revision moves when one changed.
    pub fn ground_moved(
        &mut self,
        world: &World,
        heights: Option<&HeightField>,
        areas: &[WaterArea],
        moved: &[MovedRect],
    ) {
        self.forget_faces_near(moved);
        let Some(heights) = heights else {
            return;
        };
        if moved.is_empty() || self.fine.cells.is_empty() {
            return;
        }
        let (cell_m, half_m) = (self.cell_m, self.half_m);
        // The cells to read, in the order of their index and once each.
        let mut order: Vec<[i64; 2]> = Vec::new();
        for rect in moved {
            let (Some(first), Some(last)) = (
                Kept::cell_of(cell_m, rect.min[0], rect.min[1]),
                Kept::cell_of(cell_m, rect.max[0], rect.max[1]),
            ) else {
                continue;
            };
            // The cells whose centres lie in the rectangle: on an edge that is a cell's
            // border the cell beyond starts there, and its centre is outside.
            let [fx, fz] = Kept::centre_of(first, cell_m);
            let [lx, lz] = Kept::centre_of(last, cell_m);
            let first = [
                if fx < rect.min[0] {
                    first[0].saturating_add(1)
                } else {
                    first[0]
                },
                if fz < rect.min[1] {
                    first[1].saturating_add(1)
                } else {
                    first[1]
                },
            ];
            let last = [
                if lx > rect.max[0] {
                    last[0].saturating_sub(1)
                } else {
                    last[0]
                },
                if lz > rect.max[1] {
                    last[1].saturating_sub(1)
                } else {
                    last[1]
                },
            ];
            if first[0] > last[0] || first[1] > last[1] {
                continue;
            }
            let across = u64::try_from(last[0].saturating_sub(first[0]).saturating_add(1))
                .unwrap_or(u64::MAX);
            let down = u64::try_from(last[1].saturating_sub(first[1]).saturating_add(1))
                .unwrap_or(u64::MAX);
            if across.saturating_mul(down) <= self.fine.cells.len() as u64 {
                for ix in first[0]..=last[0] {
                    for iz in first[1]..=last[1] {
                        order.push([ix, iz]);
                    }
                }
            } else {
                for (cell, _) in self
                    .fine
                    .cells
                    .range([first[0], i64::MIN]..=[last[0], i64::MAX])
                {
                    if cell[1] >= first[1] && cell[1] <= last[1] {
                        order.push(*cell);
                    }
                }
            }
        }
        order.sort_unstable();
        order.dedup();
        let mut spilled = 0.0;
        let mut read = 0u64;
        let mut changed = false;
        let mut i = 0;
        while let Some(cell) = order.get(i).copied() {
            i += 1;
            let Some(live) = self.fine.cells.get_mut(&cell) else {
                continue;
            };
            match read_under(live, cell, cell_m, half_m, world, heights, areas) {
                Under::Gone => {
                    if let Some(live) = self.fine.cells.remove(&cell) {
                        spilled += live.volume_m3;
                    }
                    changed = true;
                }
                Under::Same => read += 1,
                Under::Moved => {
                    read += 1;
                    changed = true;
                }
            }
        }
        self.ledger.spilled_m3 += spilled;
        self.rereads = self.rereads.saturating_add(read);
        if changed {
            self.revision = self.revision.wrapping_add(1);
        }
    }

    /// Lets go of what every cell keeps of the ground beside it ([`Beside`]): the next step
    /// reads it again. The step's arrays go with it ([`Arrays::kept`]): they hold what the
    /// cells kept.
    fn forget_faces(&mut self) {
        self.fine.arrays.kept = false;
        for live in self.fine.cells.values_mut() {
            live.beside = Beside::default();
        }
    }

    /// Lets go of what the cells keep of the ground beside them where the ground moved under
    /// `moved`: a face looks at the ground under the middle of the cell beside, so the cells
    /// within one cell of a rectangle forget. Where a rectangle cannot be placed on the
    /// grid, every cell forgets. The step's arrays go with what the cells forgot
    /// ([`Arrays::kept`]).
    fn forget_faces_near(&mut self, moved: &[MovedRect]) {
        self.fine.arrays.kept = false;
        let cell_m = self.cell_m;
        for rect in moved {
            let (Some(first), Some(last)) = (
                Kept::cell_of(cell_m, rect.min[0] - cell_m, rect.min[1] - cell_m),
                Kept::cell_of(cell_m, rect.max[0] + cell_m, rect.max[1] + cell_m),
            ) else {
                self.forget_faces();
                return;
            };
            if first > last {
                self.forget_faces();
                return;
            }
            let columns = [first[0], i64::MIN]..=[last[0], i64::MAX];
            for (cell, live) in self.fine.cells.range_mut(columns) {
                if cell[1] >= first[1] && cell[1] <= last[1] {
                    live.beside = Beside::default();
                }
            }
        }
    }

    /// How many times the ground under a held cell was read again since the layer was made:
    /// every cell on a take-over that reads them all, the moved cells alone when the ground
    /// moved in places. The proof that a dig reads its cells only.
    pub fn ground_rereads(&self) -> u64 {
        self.rereads
    }

    /// Whether the point lies on the terrain's square.
    fn on_square(&self, x: f64, z: f64) -> bool {
        Self::on_the_square(self.half_m, x, z)
    }

    /// Gives `volume` of water, with the ground under it `wetness` soaked, to the cell at the
    /// point `at`, which is needed for `need`: to the cell the layer holds there, else to a
    /// new one where the ground is and no water stands; off the terrain, under a water or
    /// without ground it is spilled. At the cap the rain is refused; water that was placed
    /// makes room (`room`) or is refused when no cell can give way. The cells the call gave
    /// to are named in `room.given`, so that nothing makes them give way in it.
    fn give(
        &mut self,
        world: &World,
        heights: Option<&HeightField>,
        areas: &[WaterArea],
        water: Offered<'_>,
    ) -> Given {
        let Offered {
            at,
            volume,
            wetness,
            need,
            mut room,
        } = water;
        let [x, z] = at;
        if let Some(cell) = Kept::cell_of(self.cell_m, x, z)
            && let Some(live) = self.fine.cells.get_mut(&cell)
        {
            live.volume_m3 += volume;
            live.wetness = live.wetness.max(wetness.clamp(0.0, 1.0));
            // The step's arrays hear of it when they are taken again ([`Arrays::touched`]).
            self.fine.arrays.touched.push(cell);
            if let Some(room) = room {
                room.given(cell);
            }
            return Given::Cell;
        }
        // A new cell: the ground must be there, above no water, and there must be room.
        let Some(cell) = Kept::cell_of(self.cell_m, x, z) else {
            self.ledger.spilled_m3 += volume;
            return Given::Spilled;
        };
        let [cx, cz] = Kept::centre_of(cell, self.cell_m);
        let Some(ground) = heights
            .and_then(|h| h.height_at(cx, cz))
            .filter(|_| self.on_square(cx, cz))
        else {
            self.ledger.spilled_m3 += volume;
            return Given::Spilled;
        };
        if under_water(areas, cx, cz, ground) {
            self.ledger.spilled_m3 += volume;
            return Given::Spilled;
        }
        // At the cap the rain is refused; water that was placed makes room, or is refused
        // where no cell can give way.
        if self.fine.cells.len() >= RUNOFF_CELLS_MAX
            && !(need.makes_room()
                && room
                    .as_deref_mut()
                    .is_some_and(|room| self.take_a_cell(room)))
        {
            return Given::Refused;
        }
        let (soak_mps, manning_n) = ground_of(world, heights, cx, cz);
        self.fine.cells.insert(
            cell,
            Live {
                volume_m3: volume,
                wetness: if wetness.is_finite() {
                    wetness.clamp(0.0, 1.0)
                } else {
                    0.0
                },
                ground_m: ground,
                soak_mps,
                manning_n,
                beside: Beside::default(),
            },
        );
        if let Some(room) = room {
            room.given(cell);
        }
        self.fine.arrays.kept = false;
        self.revision = self.revision.wrapping_add(1);
        Given::Cell
    }

    /// Takes a cell away for water that was placed in a full layer ([`Room`]): the cell
    /// that holds the least water under the drawn depth, ties to the lower index, among
    /// those the call did not give to and no source stands on. Its water, and what its soil
    /// held, go to the air in the ledger, so the ledger closes. This is outside the step,
    /// where the map is the truth and nothing else holds the cells: the step makes room its
    /// own way, where map and arrays agree. Whether a cell gave way.
    fn take_a_cell(&mut self, room: &mut Room) -> bool {
        if room.gave_way >= RUNOFF_GIVE_WAY_MAX {
            return false;
        }
        let drawn = RUNOFF_DRAWN_M * self.area;
        room.find(&self.fine.cells, drawn);
        let Some(lost) = room.take(&mut self.fine.cells, self.store_m * self.area) else {
            return false;
        };
        self.ledger.evaporated_m3 += lost;
        room.gave_way += 1;
        self.work.gave_way += 1;
        self.fine.arrays.kept = false;
        self.revision = self.revision.wrapping_add(1);
        true
    }

    /// Offers `volume` of water to the cell at the point: given, it counts as given; refused
    /// at the cap, as refused (what is spilled was given, and is counted so). Whether
    /// anything was given or refused.
    fn offer(
        &mut self,
        world: &World,
        heights: Option<&HeightField>,
        areas: &[WaterArea],
        water: Offered<'_>,
    ) -> bool {
        let volume = water.volume;
        match self.give(world, heights, areas, water) {
            Given::Cell | Given::Spilled => {
                self.ledger.given_m3 += volume;
                true
            }
            Given::Refused => {
                self.ledger.refused_m3 += volume;
                true
            }
        }
    }
    /// Puts `volume_m3` of water on the ground at the point `at` at once ([`water.pour`]).
    /// With no terrain, off the terrain, under a water or at the cap it is an error and
    /// nothing is given.
    pub fn pour(
        &mut self,
        at: [f64; 2],
        volume_m3: f64,
        world: &World,
        heights: Option<&HeightField>,
        areas: &[WaterArea],
    ) -> Result<(), RunoffError> {
        if !volume_m3.is_finite() || volume_m3 <= 0.0 {
            return Err(RunoffError::Volume(volume_m3));
        }
        let Some(heights) = heights else {
            return Err(RunoffError::NoTerrain);
        };
        let [x, z] = at;
        let Some(cell) = Kept::cell_of(self.cell_m, x, z).filter(|_| self.on_square(x, z)) else {
            return Err(RunoffError::OffTerrain(at));
        };
        let [cx, cz] = Kept::centre_of(cell, self.cell_m);
        let ground = match self.fine.cells.get(&cell) {
            Some(live) => Some(live.ground_m),
            None => heights.height_at(cx, cz),
        };
        let Some(ground) = ground else {
            return Err(RunoffError::OffTerrain(at));
        };
        if let Some(surface) = surface_at(areas, cx, cz)
            && surface.level > ground
        {
            return Err(RunoffError::UnderWater(surface.area.entity));
        }
        // A full layer makes room for the pour ([`Room`]): the pour looks for itself, over
        // the cells as they stand, in a room of its own that ends with this call. Where no
        // cell can give way the pour is refused, and the error says why.
        let full =
            !self.fine.cells.contains_key(&cell) && self.fine.cells.len() >= RUNOFF_CELLS_MAX;
        let mut room = Room::for_the_call(&self.sources, self.cell_m, world);
        if full {
            let drawn = RUNOFF_DRAWN_M * self.area;
            room.find(&self.fine.cells, drawn);
            if room.least.is_empty() {
                let all_drawn = self.fine.cells.values().all(|live| live.volume_m3 >= drawn);
                return Err(if all_drawn {
                    RunoffError::FullOfDrawnWater(RUNOFF_CELLS_MAX)
                } else {
                    RunoffError::Full(RUNOFF_CELLS_MAX)
                });
            }
        }
        self.offer(
            world,
            Some(heights),
            areas,
            Offered {
                at,
                volume: volume_m3,
                wetness: 0.0,
                need: Need::Placed,
                room: Some(&mut room),
            },
        );
        Ok(())
    }

    /// One step of the layer ([`RUNOFF_STEP_DT`] seconds), in this order: the sources, the
    /// rain, the flow, the soak and the dry, and the cells left with nothing leave. Where the
    /// map has a sheet the same step runs over it after the layer ([`step_grid`]): its cells
    /// flow, soak and dry by the same rules, on their own size; the layer gets the sources and
    /// the placed water, and each gets the rain as *The sheet* says
    /// (`docs/design/run-water.md`).
    pub fn step(&mut self, world: &World, heights: Option<&HeightField>, areas: &[WaterArea]) {
        self.steps = self.steps.saturating_add(1);
        self.work = Work::default();
        let dt = RUNOFF_STEP_DT;
        let (area, cell_m, half_m) = (self.area, self.cell_m, self.half_m);
        let env = &world.environment;
        let rain = if env.rain.is_finite() {
            env.rain.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let mut changed = false;
        let sheet = self.sheet.is_some();
        // What a step adds to every cell the layer holds for the rain of the step, on a map
        // with a sheet only ([`step_grid`]).
        let mut rain_on_held = 0.0;
        // 1. The sources, in id order: what each gives to the cell it stands on.
        let gives: Vec<([f64; 2], f64)> = self
            .sources
            .iter()
            .filter_map(|(id, rate)| {
                let entity = world.entity(*id)?;
                Some(([entity.position[0], entity.position[2]], rate * dt))
            })
            .collect();
        // The sources' water is placed water: in a full layer it makes room, in one room
        // for the sources of this step. What this step gives to is kept apart
        // (`step_given`): the flow protects those cells, and nothing else. A film a pour
        // between the steps left is a film: it may give way like any other, and a joiner
        // that arrives between a pour and the step chooses as the running layer does.
        let mut room = Room::for_the_call(&self.sources, self.cell_m, world);
        let mut step_given: Vec<[i64; 2]> = Vec::new();
        for ([x, z], volume) in gives {
            changed |= self.offer(
                world,
                heights,
                areas,
                Offered {
                    at: [x, z],
                    volume,
                    wetness: 0.0,
                    need: Need::Placed,
                    room: Some(&mut room),
                },
            );
            step_given = room.given.clone();
        }

        // 2. The rain. On a map the layer can hold whole: at most `RAIN_VISITS_PER_STEP`
        //    cells a step, in the order of the sweep over the terrain's cells, a visit giving
        //    the rain of one whole sweep: on a cell the layer holds it falls as on a pond, on
        //    dry ground only where the ground cannot take it.
        //
        //    On a map with a sheet ([`Self::sheet`], *The sheet*): every cell the layer holds
        //    gets the rain of its own area every step, as a pond does, and the sheet gets none
        //    for that area; and the sweep goes over the cells of the sheet, a visit giving
        //    the rain of one sweep of the sheet (64 steps on every map: a twentieth of a
        //    millimetre) to the cell the sweep names where its ground cannot take it. So the
        //    rain falls evenly over the map, cell for cell, and no cell gets a lump.
        if rain > 0.0 && heights.is_some() {
            let depth = rain * self.settings.rain_rate() * dt;
            let ground_wetness = env.ground_wetness();
            let visits = RAIN_VISITS_PER_STEP;
            let falls = rain * self.settings.rain_rate();
            let sheet = if sheet {
                Some(
                    self.sheet
                        .as_ref()
                        .and_then(|grid| Some((grid.span?, grid.area))),
                )
            } else {
                None
            };
            if sheet.is_some() {
                let held = self.fine.cells.len();
                if held > 0 {
                    // The step adds it to the cells as it takes them ([`Self::step_grid`]),
                    // so the map is not gone through for it and the map and the arrays
                    // agree to the bit.
                    rain_on_held = depth * area;
                    self.ledger.given_m3 += rain_on_held * held as f64;
                    changed = true;
                }
            }
            match sheet {
                // The sweep over the sheet's cells: a square of `side` by `side` from its
                // first cell, every cell once per sweep in the order of the strided sweep
                // ([`sweep_stride`]); a cell is found in the map by its index, one lookup a
                // visit, as the layer's visits find theirs.
                Some(Some((span, sheet_area))) => {
                    let side = span.side as u64;
                    let cells = side * side;
                    let per_visit = depth * sheet_area * (cells as f64 / visits as f64);
                    let stride = sweep_stride(cells);
                    let first = self.steps.wrapping_sub(1) * visits as u64;
                    for j in 0..visits {
                        let n = (first + j as u64 + 1) % cells;
                        let i = (n * stride) % cells;
                        let cell = [
                            span.first[0] + (i % side) as i64,
                            span.first[1] + (i / side) as i64,
                        ];
                        self.work.visits += 1;
                        let Some(live) = self
                            .sheet
                            .as_mut()
                            .and_then(|sheet| sheet.cells.get_mut(&cell))
                        else {
                            // The sheet holds no cell there (off the terrain, under a water).
                            continue;
                        };
                        self.work.sheet_lookups += 1;
                        let takes = live.soak_mps * (1.0 + SUCTION_GAIN * (1.0 - ground_wetness));
                        if falls <= takes {
                            continue;
                        }
                        live.volume_m3 += per_visit;
                        self.ledger.given_m3 += per_visit;
                        self.work.visit_most_m3 = self.work.visit_most_m3.max(per_visit);
                        changed = true;
                        if let Some(sheet) = self.sheet.as_mut() {
                            sheet.arrays.touched.push(cell);
                        }
                    }
                }
                // Said to have a sheet and none is read: the rain of the map is refused, and
                // said so in the ledger.
                Some(None) => {
                    self.ledger.refused_m3 += depth * self.half_m * self.half_m * 4.0;
                    changed = true;
                }
                None => {
                    let cells = (self.terrain_cells as u64).max(1);
                    let per_visit = depth * area * (cells as f64 / visits as f64);
                    let per_side = (2.0 * half_m / cell_m).ceil().max(1.0) as i64;
                    let first_ix = -((per_side + 1) / 2);
                    let first_iz = -((per_side + 1) / 2);
                    let stride = sweep_stride(cells);
                    let first = self.steps.wrapping_sub(1) * visits as u64;
                    for j in 0..visits {
                        let n = (first + j as u64 + 1) % cells;
                        let i = (n * stride) % cells;
                        let x = (first_ix + (i % per_side as u64) as i64) as f64 * cell_m
                            + 0.5 * cell_m;
                        let z = (first_iz + (i / per_side as u64) as i64) as f64 * cell_m
                            + 0.5 * cell_m;
                        self.work.visits += 1;
                        let Some(cell) = Kept::cell_of(cell_m, x, z) else {
                            continue;
                        };
                        let [cx, cz] = Kept::centre_of(cell, cell_m);
                        self.work.lookups += 1;
                        if let Some(live) = self.fine.cells.get_mut(&cell) {
                            live.volume_m3 += per_visit;
                            self.work.visit_most_m3 = self.work.visit_most_m3.max(per_visit);
                            self.ledger.given_m3 += per_visit;
                            changed = true;
                            self.fine.arrays.touched.push(cell);
                            step_given.push(cell);
                            continue;
                        }
                        let Some(ground) = heights
                            .and_then(|h| h.height_at(cx, cz))
                            .filter(|_| self.on_square(cx, cz))
                        else {
                            continue;
                        };
                        if under_water(areas, cx, cz, ground) {
                            continue;
                        }
                        let (soak_mps, _) = ground_of(world, heights, cx, cz);
                        let takes = soak_mps * (1.0 + SUCTION_GAIN * (1.0 - ground_wetness));
                        if falls <= takes {
                            continue;
                        }
                        // The layer is full: the visit is refused, as [`Self::offer`] finds it
                        // after reading the ground here once more, which was read just above.
                        if self.fine.cells.len() >= RUNOFF_CELLS_MAX {
                            self.ledger.refused_m3 += per_visit;
                            changed = true;
                            continue;
                        }
                        // The ground is there, under no water, and the layer has room: the
                        // visit makes the cell ([`Self::give`]).
                        self.work.visit_most_m3 = self.work.visit_most_m3.max(per_visit);
                        changed |= self.offer(
                            world,
                            heights,
                            areas,
                            Offered {
                                at: [cx, cz],
                                volume: per_visit,
                                wetness: 0.0,
                                need: Need::Rain,
                                room: None,
                            },
                        );
                    }
                }
            }
        }
        profile::mark("runoff: sources and rain");
        let mut ledger = self.ledger;
        let mut work = std::mem::take(&mut self.work);
        let mut revision = self.revision;
        let weather = Weather {
            rain,
            evaporation: self.evaporation_mps * area * dt,
            drying: env.drying_rate() * dt,
            dt,
            area,
            store: self.store_m * area,
        };
        let mut grid = std::mem::take(&mut self.fine);
        changed |= Self::step_grid(
            &mut grid,
            world,
            heights,
            areas,
            half_m,
            &weather,
            &self.sources,
            &step_given,
            &mut ledger,
            &mut work,
            rain_on_held,
            &mut revision,
            true,
        );
        self.fine = grid;
        profile::mark("runoff: the layer");
        if let Some(sheet) = self.sheet.as_mut() {
            let weather = Weather {
                rain,
                evaporation: self.evaporation_mps * sheet.area * dt,
                drying: env.drying_rate() * dt,
                dt,
                area: sheet.area,
                store: self.store_m * sheet.area,
            };
            let mut counted = Work::default();
            changed |= Self::step_grid(
                sheet,
                world,
                heights,
                areas,
                half_m,
                &weather,
                &[],
                &[],
                &mut ledger,
                &mut counted,
                0.0,
                &mut revision,
                false,
            );
            work.sheet_cells = counted.cells;
            work.sheet_passed = counted.passes;
            work.sheet_edges = counted.edges;
            work.sheet_fluxes = counted.fluxes;
            work.sheet_flowed = counted.flowed;
            work.sheet_lookups = counted.lookups;
        }
        self.ledger = ledger;
        self.work = work;
        self.revision = revision;
        if changed {
            self.revision = self.revision.wrapping_add(1);
        }
        self.note_whether_dry();
        profile::mark("runoff: the sheet");
    }

    /// Whether the point lies on a square `half_m` half a side wide.
    fn on_the_square(half_m: f64, x: f64, z: f64) -> bool {
        x >= -half_m && x < half_m && z >= -half_m && z < half_m
    }

    /// Stages 3 to 5 of a step over one grid of the water ([`Runoff::step`]): the flow over every
    /// face, then the transfers, the soak and the dry, the write back, the films that give way
    /// and the cells that leave. The same code for the layer and for the sheet: what differs is
    /// the grid's data ([`Grid`]), the weather of its cells (`weather`: a sheet cell is wider,
    /// so it evaporates and stores more), the cells the sources and the rain of the step gave to
    /// (`given`, which never give way), and `rain_on_held`, what the step adds to every cell the
    /// grid held for the rain of the step. `revision` moves where the layer's did; `marks` names
    /// the stages to the profile, for the layer only. Whether anything changed.
    #[allow(clippy::too_many_arguments)]
    fn step_grid(
        grid: &mut Grid,
        world: &World,
        heights: Option<&HeightField>,
        areas: &[WaterArea],
        half_m: f64,
        weather: &Weather,
        sources: &[(EntityId, f64)],
        given: &[[i64; 2]],
        ledger: &mut Ledger,
        work: &mut Work,
        rain_on_held: f64,
        revision: &mut u64,
        marks: bool,
    ) -> bool {
        let (area, cell_m) = (grid.area, grid.cell_m);
        let step_given: Vec<[i64; 2]> = given.to_vec();
        let mut changed = false;
        // 3. The flow, over every face: from the state at the start of the step water goes
        //    from the higher water surface to the lower, whichever side of the face it is on;
        //    no cell gives more than it holds; then every transfer is made. Nothing a cell
        //    receives in the step is given on in it, and the order the cells are gone through
        //    changes no number: a face between two held cells is looked at once, by the cell
        //    with the lower index, a face to ground the layer holds no cell of by the cell
        //    beside it; and only the faces of cells that can give or be given to are looked
        //    at.
        let mut fluxes = std::mem::take(&mut grid.fluxes);
        let mut demand = std::mem::take(&mut grid.demand);
        let mut left = std::mem::take(&mut grid.left);
        let mut arrays = std::mem::take(&mut grid.arrays);
        fluxes.clear();
        demand.clear();
        left.clear();
        arrays.fresh.clear();
        arrays.yielding.clear();
        // The cells as they stand, in the order of their index: the step works on this copy
        // of them and reaches a neighbour by its place in the order, so that it asks the map
        // of cells for nothing (at a full layer that was a quarter of a million lookups a
        // step). Where the arrays are the layer's cells as the map holds them
        // ([`Arrays::kept`]), they are that copy already and only the cells given to since
        // are looked up; else the map is copied out and the neighbours found by one pass
        // over the order. The arithmetic and its order are what they were.
        let kept = arrays.kept && arrays.order.len() == grid.cells.len();
        if kept {
            for cell in arrays.touched.drain(..) {
                work.lookups += 1;
                if let Some(now) = grid.cells.get(&cell)
                    && let Ok(at) = arrays.order.binary_search(&cell)
                    && let Some(live) = arrays.lives.get_mut(at)
                {
                    *live = *now;
                }
            }
        } else {
            arrays.order.clear();
            arrays.lives.clear();
            for (cell, live) in &grid.cells {
                arrays.order.push(*cell);
                arrays.lives.push(*live);
            }
            work.passes += arrays.order.len();
            if marks {
                profile::mark("runoff: copy out");
            }
            neighbours(&arrays.order, &mut arrays.around);
            work.passes += arrays.around.len();
        }
        arrays.touched.clear();
        if marks {
            profile::mark("runoff: neighbours");
        }
        work.cells = arrays.order.len();
        demand.resize(arrays.order.len(), 0.0);
        let held = grid.cells.len();
        // The cells the step will add, for the cap.
        let mut new_cells = 0usize;
        // The cells the flow looks at ([`Work::flowed`]). A cell that holds less than the
        // film gives nothing over any face, and is given nothing by a neighbour that holds
        // less than the film too ([`face_volume`]): where a cell and every cell beside it
        // hold less, none of its faces is looked at, and it only soaks and dries. After the
        // rain a layer of films is so, cell by cell as they dry.
        arrays.flowing.clear();
        arrays.flowing.resize(arrays.order.len(), false);
        for (i, live) in arrays.lives.iter_mut().enumerate() {
            // The rain of the step on every cell the grid held ([`step_grid`]): the same
            // amount to the arrays as the ledger counted, so the map, which is written
            // back from them, and the arrays agree to the bit.
            if rain_on_held > 0.0 {
                live.volume_m3 += rain_on_held;
            }
            if live.volume_m3 / area < FILM_M {
                continue;
            }
            if let Some(flows) = arrays.flowing.get_mut(i) {
                *flows = true;
            }
            if let Some(around) = arrays.around.get(i) {
                for at in around {
                    if *at == NO_CELL {
                        continue;
                    }
                    if let Some(flows) = arrays.flowing.get_mut(*at as usize) {
                        *flows = true;
                    }
                }
            }
        }
        if marks {
            profile::mark("runoff: cells that can flow");
        }
        for (i, cell) in arrays.order.iter().copied().enumerate() {
            if !arrays.flowing.get(i).is_some_and(|flows| *flows) {
                continue;
            }
            let (Some(a), Some(beside)) = (arrays.lives.get(i), arrays.around.get(i).copied())
            else {
                continue;
            };
            work.flowed += 1;
            let (ground_a, manning_a, faces_a) = (a.ground_m, a.manning_n, a.beside);
            let depth_a = a.volume_m3 / area;
            let head_a = ground_a + depth_a;
            for (face, ((dx, dz), at)) in FACES.into_iter().zip(beside).enumerate() {
                // The cell beside, where the layer holds one: its water, its ground and its
                // roughness.
                let b = (at != NO_CELL)
                    .then(|| arrays.lives.get(at as usize))
                    .flatten()
                    .map(|b| (b.volume_m3, b.ground_m, b.manning_n));
                // A face between two held cells is the business of the cell with the lower
                // index: of this cell when the other is east or south of it.
                if b.is_some() && (dx < 0 || dz < 0) {
                    continue;
                }
                work.edges += 1;
                if let Some((volume_b, ground_b, manning_b)) = b {
                    let other = at as usize;
                    let depth_b = volume_b / area;
                    let head_b = ground_b + depth_b;
                    // The higher surface gives.
                    let (from, volume, to) = if head_a > head_b {
                        (
                            i,
                            face_volume(
                                depth_a,
                                ground_a,
                                manning_a,
                                head_b,
                                depth_b,
                                area,
                                cell_m,
                                grid.upstream,
                            ),
                            other,
                        )
                    } else if head_b > head_a {
                        (
                            other,
                            face_volume(
                                depth_b,
                                ground_b,
                                manning_b,
                                head_a,
                                depth_a,
                                area,
                                cell_m,
                                grid.upstream,
                            ),
                            i,
                        )
                    } else {
                        continue;
                    };
                    if volume > 0.0 {
                        fluxes.push(Flux {
                            from,
                            volume_m3: volume,
                            to: FlowTo::Held(to),
                        });
                        if let Some(wants) = demand.get_mut(from) {
                            *wants += volume;
                        }
                    }
                    continue;
                }
                // The ground beside is not held: on the terrain and under no water it takes
                // a new cell; off the terrain or under a water it is a drop, and what runs
                // over it is spilt. What is there was read when the face was first looked
                // at and is kept with the cell ([`Beside`]). The layer being full, a face
                // known to be ground makes no cell and is left there; one not looked at yet
                // is looked at once, to know whether it is a drop, and a drop spills as ever.
                let other = [cell[0].saturating_add(dx), cell[1].saturating_add(dz)];
                let known = faces_a.0.get(face).copied().unwrap_or_default();
                // The layer being full, water deep enough to be drawn still spreads: its
                // new cell takes the place of a film, when there is one to give way
                // ([`Work::gave_way`]); the flow out of a thinner cell is refused, as the
                // rain is ([`Need::Flow`]).
                // Beyond the room the layer has, the faces of drawn-deep cells are looked
                // at still: which cells are made is decided after the share-out, by what
                // each would receive, the most first ([`Arrays::yielding`]). The flow out of
                // a cell under the drawn depth is refused, as the rain is.
                let room = grid.cap.saturating_sub(held);
                let full = new_cells >= room && depth_a < RUNOFF_DRAWN_M;
                if full && matches!(known, Face::Ground(_)) {
                    continue;
                }
                let [cx, cz] = Kept::centre_of(other, cell_m);
                let found = if let Face::Unknown = known {
                    work.probes += 1;
                    let read = heights
                        .and_then(|h| h.height_at(cx, cz))
                        .filter(|_| Self::on_the_square(half_m, cx, cz))
                        .filter(|ground_b| !under_water(areas, cx, cz, *ground_b))
                        .map_or(Face::Drop, Face::Ground);
                    if let Some(kept) = arrays
                        .lives
                        .get_mut(i)
                        .and_then(|live| live.beside.0.get_mut(face))
                    {
                        *kept = read;
                    }
                    read
                } else {
                    known
                };
                let Face::Ground(ground_b) = found else {
                    let volume = face_volume(
                        depth_a,
                        ground_a,
                        manning_a,
                        ground_a - LIP_DROP_M,
                        0.0,
                        area,
                        cell_m,
                        grid.upstream,
                    );
                    if volume > 0.0 {
                        fluxes.push(Flux {
                            from: i,
                            volume_m3: volume,
                            to: FlowTo::Spill,
                        });
                        if let Some(wants) = demand.get_mut(i) {
                            *wants += volume;
                        }
                    }
                    continue;
                };
                if full {
                    continue;
                }
                let volume = face_volume(
                    depth_a,
                    ground_a,
                    manning_a,
                    ground_b,
                    0.0,
                    area,
                    cell_m,
                    grid.upstream,
                );
                if volume <= 0.0 {
                    continue;
                }
                let (soak_mps, manning_n) = ground_of(world, heights, cx, cz);
                new_cells += 1;
                let fresh = arrays.fresh.len();
                arrays.fresh.push((
                    other,
                    Live {
                        volume_m3: 0.0,
                        wetness: 0.0,
                        ground_m: ground_b,
                        soak_mps,
                        manning_n,
                        beside: Beside::default(),
                    },
                ));
                fluxes.push(Flux {
                    from: i,
                    volume_m3: volume,
                    to: FlowTo::Made(fresh),
                });
                if let Some(wants) = demand.get_mut(i) {
                    *wants += volume;
                }
            }
        }
        if marks {
            profile::mark("runoff: faces");
        }
        // No cell gives more than it holds: where what it would give over its faces is more
        // than that, each face carries its share of what it holds, alike, and the last of
        // them no more than what is left.
        left.extend(arrays.lives.iter().map(|live| live.volume_m3));
        for flux in &mut fluxes {
            let (Some(hold), Some(wants)) =
                (left.get(flux.from).copied(), demand.get(flux.from).copied())
            else {
                continue;
            };
            if wants > hold && wants > 0.0 {
                flux.volume_m3 *= hold / wants;
            }
        }
        for flux in &mut fluxes {
            let Some(still) = left.get_mut(flux.from) else {
                continue;
            };
            let volume = flux.volume_m3.min(*still);
            *still -= volume;
            flux.volume_m3 = volume;
            if volume > 0.0 {
                work.fluxes += 1;
                changed = true;
            }
        }
        for (live, still) in arrays.lives.iter_mut().zip(&left) {
            live.volume_m3 = *still;
        }
        // The cells the flow makes over what the layer has room for take the place of
        // films ([`Arrays::yielding`]). Which cells are made is decided here, after the
        // share-out, by what each would receive: the most water first, ties to the lower
        // index. Those the layer has room for are made whatever they would hold; the next
        // take the place of the least films, up to `RUNOFF_GIVE_WAY_MAX` a step, and only
        // while the cell would hold more than the film it displaces: a puddle spreading
        // shows where it goes, and a film smearing into its neighbours by micrometres does
        // not push a film out for nothing. The films that give way are chosen here, over the
        // cells as they stand, and leave where the empty cells leave, at the end of the
        // step, with their water as it stands then: the map is not changed in the middle of
        // the flow, where the arrays still hold every cell.
        let room = grid.cap.saturating_sub(held);
        if arrays.fresh.len() > room {
            let drawn = RUNOFF_DRAWN_M * area;
            // What each cell the flow would make receives, in one pass over the fluxes.
            let mut receives: Vec<([i64; 2], f64)> = Vec::with_capacity(arrays.fresh.len());
            for (cell, _) in &arrays.fresh {
                if receives.last().is_none_or(|(kept, _)| *kept != *cell) {
                    receives.push((*cell, 0.0));
                }
            }
            receives.sort_unstable_by_key(|(cell, _)| *cell);
            receives.dedup_by_key(|(cell, _)| *cell);
            for flux in &fluxes {
                if let FlowTo::Made(at) = flux.to
                    && let Some((to, _)) = arrays.fresh.get(at)
                    && let Ok(index) = receives.binary_search_by(|(c, _)| c.cmp(to))
                    && let Some((_, gets)) = receives.get_mut(index)
                {
                    *gets += flux.volume_m3;
                }
            }
            // The films that would give way, over the cells as they stand, the least water
            // first, ties to the lower index: never a cell the step gave to nor one a source
            // stands on.
            let mut fed_and_given: Vec<[i64; 2]> = step_given.clone();
            let room_here = Room::for_the_call(sources, cell_m, world);
            fed_and_given.extend(room_here.fed.iter().copied());
            fed_and_given.sort_unstable();
            fed_and_given.dedup();
            let mut films: Vec<(f64, [i64; 2])> = grid
                .cells
                .iter()
                .filter(|(cell, live)| {
                    live.volume_m3 < drawn && fed_and_given.binary_search(cell).is_err()
                })
                .map(|(cell, live)| (live.volume_m3, *cell))
                .collect();
            films.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
            work.films = films.len();
            // The cells that are made, the most water first, ties to the lower index. The
            // first, as many as the layer has room for, are made whatever they would hold.
            // The next, up to what the step has left of `RUNOFF_GIVE_WAY_MAX`, take the
            // place of the films in their order (the `k`-th of them takes the place of the
            // `k`-th least film), and only while the cell would hold more than the film it
            // displaces: a puddle spreading shows where it goes, and a film smearing into
            // its neighbours by micrometres does not push a film out for nothing. Where the
            // films run out, or the step's count does, no more cells are made.
            let left_of_max = RUNOFF_GIVE_WAY_MAX.saturating_sub(work.gave_way);
            let mut wanted: Vec<(f64, [i64; 2])> =
                receives.iter().map(|(cell, gets)| (*gets, *cell)).collect();
            wanted.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            let mut kept: Vec<(f64, [i64; 2])> = Vec::with_capacity(wanted.len());
            for (index, candidate) in wanted.into_iter().enumerate() {
                if index < room {
                    kept.push(candidate);
                    continue;
                }
                let k = index - room;
                if k >= left_of_max {
                    break;
                }
                match films.get(k) {
                    Some(film) if candidate.0 > film.0 => kept.push(candidate),
                    _ => break,
                }
            }
            let wanted = kept;
            let made_here = wanted.len().min(room);
            // The films that give way: the first `over` of those, the least water first.
            let over = wanted.len() - made_here;
            if over > 0 {
                films.truncate(over);
                let mut chosen: Vec<[i64; 2]> = films.into_iter().map(|(_, cell)| cell).collect();
                chosen.sort_unstable();
                arrays.yielding = chosen;
                work.gave_way += arrays.yielding.len();
            }
            // A cell that gives way receives nothing in this step either: the fluxes into
            // it carry nothing, and what they would have given stays with the givers. So
            // no water is lost with the film, and the ledger closes with what it held.
            if !arrays.yielding.is_empty() {
                for flux in &mut fluxes {
                    if let FlowTo::Held(to) = flux.to
                        && let Some(cell) = arrays.order.get(to)
                        && arrays.yielding.binary_search(cell).is_ok()
                        && flux.volume_m3 > 0.0
                        && let Some(giver) = left.get_mut(flux.from)
                    {
                        *giver += flux.volume_m3;
                        flux.volume_m3 = 0.0;
                        work.fluxes = work.fluxes.saturating_sub(1);
                    }
                }
                for (live, still) in arrays.lives.iter_mut().zip(&left) {
                    live.volume_m3 = *still;
                }
            }
            // The cells that are not made carry nothing: their faces give their water back
            // to the cells that would have given it, before any transfer is made. The cells
            // that are made are kept sorted by their index, to be found at once.
            let mut made_list: Vec<[i64; 2]> = wanted.iter().map(|(_, cell)| *cell).collect();
            made_list.sort_unstable();
            let unmade: Vec<[i64; 2]> = receives
                .iter()
                .filter(|(cell, _)| made_list.binary_search(cell).is_err())
                .map(|(cell, _)| *cell)
                .collect();
            if !unmade.is_empty() {
                for flux in &mut fluxes {
                    if let FlowTo::Made(at) = flux.to
                        && let Some((to, _)) = arrays.fresh.get(at)
                        && unmade.binary_search(to).is_ok()
                        && flux.volume_m3 > 0.0
                        && let Some(giver) = left.get_mut(flux.from)
                    {
                        *giver += flux.volume_m3;
                        flux.volume_m3 = 0.0;
                        work.fluxes = work.fluxes.saturating_sub(1);
                    }
                }
                for (live, still) in arrays.lives.iter_mut().zip(&left) {
                    live.volume_m3 = *still;
                }
            }
        }
        // Then every transfer is made, in the order it was found: what was taken is given,
        // or spilt. The cells the step makes are few, and are found by their index.
        let mut spilled = 0.0;
        let mut made: BTreeMap<[i64; 2], Live> = BTreeMap::new();
        for flux in &fluxes {
            let volume = flux.volume_m3;
            if volume <= 0.0 {
                continue;
            }
            match flux.to {
                FlowTo::Spill => spilled += volume,
                FlowTo::Held(to) => {
                    if let Some(live) = arrays.lives.get_mut(to) {
                        live.volume_m3 += volume;
                    }
                }
                FlowTo::Made(at) => {
                    work.lookups += 1;
                    if let Some((to, fresh)) = arrays.fresh.get(at) {
                        made.entry(*to)
                            .and_modify(|live| live.volume_m3 += volume)
                            .or_insert(Live {
                                volume_m3: volume,
                                ..*fresh
                            });
                    }
                }
            }
        }
        ledger.spilled_m3 += spilled;
        if marks {
            profile::mark("runoff: transfers");
        }

        // 4. Soak and dry, in the order of the cells' index, and the cells are written back
        //    as they now stand. Where the step made no cell, which is nearly always, the
        //    cells soak and dry in the copy and are written back in one pass over the map,
        //    which notes those left with neither water nor soak: they leave below, and the
        //    map is not gone through again for them. Where it made some, they are written
        //    back first, the new ones join them, and all soak and dry in the map, the new
        //    ones at their places in the order.
        let made_cells = !made.is_empty();
        arrays.gone.clear();
        if !made_cells {
            for live in &mut arrays.lives {
                changed |= soak_and_dry(live, weather, ledger);
            }
            if marks {
                profile::mark("runoff: soak and dry");
            }
            for ((cell, live), now) in grid.cells.iter_mut().zip(&arrays.lives) {
                *live = *now;
                if grid.leaves && !(live.volume_m3 > 0.0 || live.wetness > 0.0) {
                    arrays.gone.push(*cell);
                }
            }
            work.passes += grid.cells.len();
        } else {
            for (live, now) in grid.cells.values_mut().zip(&arrays.lives) {
                *live = *now;
            }
            work.passes += grid.cells.len();
            work.lookups += made.len();
            grid.cells.append(&mut made);
            *revision = revision.wrapping_add(1);
            for (cell, live) in grid.cells.iter_mut() {
                changed |= soak_and_dry(live, weather, ledger);
                if grid.leaves && !(live.volume_m3 > 0.0 || live.wetness > 0.0) {
                    arrays.gone.push(*cell);
                }
            }
        }
        if marks {
            profile::mark("runoff: soak, dry and write back");
        }
        fluxes.clear();
        demand.clear();
        left.clear();
        grid.fluxes = fluxes;
        grid.demand = demand;
        grid.left = left;

        // 5. The films that gave way for the flow's cells leave the layer, with their water
        //    and their soil's as it stands now, after the flow, the soak and the dry: the
        //    map and the arrays agree here, every cell is where it was. Then the cells left
        //    with neither water nor soak leave. Where none did and none was made, the arrays
        //    are the layer's cells as the map holds them, and the next step keeps them.
        if !arrays.yielding.is_empty() {
            for cell in &arrays.yielding {
                if let Some(live) = grid.cells.remove(cell) {
                    ledger.evaporated_m3 += live.volume_m3 + live.wetness * weather.store;
                }
            }
            *revision = revision.wrapping_add(1);
            changed = true;
        }
        if arrays.gone.is_empty() && arrays.yielding.is_empty() {
            arrays.kept = !made_cells;
        } else {
            for cell in &arrays.gone {
                grid.cells.remove(cell);
            }
            arrays.kept = false;
            changed = true;
        }
        grid.arrays = arrays;
        if marks {
            profile::mark("runoff: the empty cells leave");
        }
        changed
    }

    /// Lets go of the step's arrays, as every path that changes the cells, their ground or
    /// what they keep of their faces does ([`Arrays::kept`]); the next step makes them
    /// again. For a test only: it runs one layer that keeps them against one that never
    /// does, over the same things done to both (`tests/it/runoff_twin.rs`). Not hidden from
    /// the crate's users on purpose: nothing it does is wrong, only slower.
    #[doc(hidden)]
    pub fn forget_the_arrays(&mut self) {
        self.fine.arrays.kept = false;
    }

    /// The ground a held cell keeps, metres: for a test that checks it against the
    /// terrain's height at the cell's middle (`tests/it/runoff_twin.rs`).
    #[doc(hidden)]
    pub fn ground_of(&self, cell: [i64; 2]) -> Option<f64> {
        self.fine.cells.get(&cell).map(|live| live.ground_m)
    }

    /// The ground a cell of the sheet keeps, metres: for a test that checks it is the mean
    /// of the terrain's samples in the cell (`tests/it/runoff_sheet.rs`).
    #[doc(hidden)]
    pub fn sheet_ground_of(&self, cell: [i64; 2]) -> Option<f64> {
        self.sheet
            .as_ref()
            .and_then(|sheet| sheet.cells.get(&cell))
            .map(|live| live.ground_m)
    }

    /// The cells as they stand, in the order of their index.
    pub fn read(&self) -> impl Iterator<Item = RunoffRead> + '_ {
        self.fine.cells.iter().map(|(cell, live)| RunoffRead {
            cell: *cell,
            depth_m: live.volume_m3 / self.area,
            level_m: live.ground_m + live.volume_m3 / self.area,
            wetness: live.wetness,
            relief_m: 0.0,
        })
    }

    /// The cells from the index `from` to the index `to`, both included, as they stand, in
    /// the order of their index (the first index, then the second): a part of [`Self::read`]
    /// found without passing the cells before it, for a host that follows a large layer a
    /// part at a time. Nothing where `from` lies after `to`.
    pub fn read_between(
        &self,
        from: [i64; 2],
        to: [i64; 2],
    ) -> impl Iterator<Item = RunoffRead> + '_ {
        // An empty range, not a refused one, where the ends are the wrong way round.
        let none = from > to;
        let to = to.max(from);
        self.fine
            .cells
            .range(from..=to)
            .filter(move |_| !none)
            .map(|(cell, live)| RunoffRead {
                cell: *cell,
                depth_m: live.volume_m3 / self.area,
                level_m: live.ground_m + live.volume_m3 / self.area,
                wetness: live.wetness,
                relief_m: 0.0,
            })
    }

    /// The cell that holds the point `x`, `z`, as it stands; `None` where the layer holds
    /// none. The sheet's cell of the point is [`Self::sheet_read_at`].
    pub fn read_at(&self, x: f64, z: f64) -> Option<RunoffRead> {
        let live = self.cell_at(x, z)?;
        Some(RunoffRead {
            cell: Kept::cell_of(self.cell_m, x, z)?,
            depth_m: live.volume_m3 / self.area,
            level_m: live.ground_m + live.volume_m3 / self.area,
            wetness: live.wetness,
            relief_m: 0.0,
        })
    }

    /// The side of the cell the point `x`, `z` is read at: the layer's where it holds one
    /// there, else the sheet's where the map has one, else the layer's. What a host names as
    /// a point's cell (`query.water_depth`).
    pub fn read_cell_m_at(&self, x: f64, z: f64) -> f64 {
        if self.cell_at(x, z).is_none()
            && let Some(sheet) = self.sheet.as_ref()
        {
            return sheet.cell_m;
        }
        self.cell_m
    }

    /// How deep the water stands at the point `x`, `z`, metres: the layer's cell where it
    /// holds one, else the sheet's ([`Self::sheet`]), 0 where neither does.
    pub fn depth_at(&self, x: f64, z: f64) -> f64 {
        match self.cell_at(x, z) {
            Some(live) => live.volume_m3 / self.area,
            None => self
                .sheet_cell_at(x, z)
                .map_or(0.0, |(sheet, live)| live.volume_m3 / sheet.area),
        }
    }

    /// How soaked the ground is at the point `x`, `z`, 0 to 1: the layer's cell where it
    /// holds one, else the sheet's, 0 where neither does.
    pub fn wetness_at(&self, x: f64, z: f64) -> f64 {
        match self.cell_at(x, z) {
            Some(live) => live.wetness,
            None => self
                .sheet_cell_at(x, z)
                .map_or(0.0, |(_, live)| live.wetness),
        }
    }

    /// The water surface at the point `x`, `z`, metres, where water stands: the layer's cell
    /// where it holds one, else the sheet's. `None` over a cell without water, soaked or not:
    /// its ground is the mean of a square, and no water stands at it. The sheet holds every
    /// cell of the terrain, dry ones too.
    fn level_at(&self, x: f64, z: f64) -> Option<f64> {
        let (live, area) = match self.cell_at(x, z) {
            Some(live) => (live, self.area),
            None => {
                let (sheet, live) = self.sheet_cell_at(x, z)?;
                (live, sheet.area)
            }
        };
        (live.volume_m3 > 0.0).then(|| live.ground_m + live.volume_m3 / area)
    }

    fn cell_at(&self, x: f64, z: f64) -> Option<&Live> {
        Kept::cell_of(self.cell_m, x, z).and_then(|cell| self.fine.cells.get(&cell))
    }

    /// The sheet and the cell of it that holds the point, where the map has a sheet and it
    /// holds one there.
    fn sheet_cell_at(&self, x: f64, z: f64) -> Option<(&Grid, &Live)> {
        let sheet = self.sheet.as_ref()?;
        let cell = Kept::cell_of(sheet.cell_m, x, z)?;
        Some((sheet, sheet.cells.get(&cell)?))
    }

    /// Whether nothing stands on the ground and no ground is soaked: no cell of the layer,
    /// and no cell of the sheet with water or soak.
    pub fn is_empty(&self) -> bool {
        self.fine.cells.is_empty() && self.sheet_dry
    }

    /// How many cells the layer holds, of the cap ([`Runoff::cap`]). The sheet's are
    /// [`Self::sheet_len`].
    pub fn len(&self) -> usize {
        self.fine.cells.len()
    }

    /// The most cells the layer keeps.
    pub const fn cap() -> usize {
        RUNOFF_CELLS_MAX
    }

    /// The side of a cell of the layer, metres.
    pub fn cell_m(&self) -> f64 {
        self.cell_m
    }

    /// The side of a cell of the sheet, metres, where the map has one ([`Self::sheet_len`]);
    /// `None` on a map small enough for the layer to hold every cell of it.
    pub fn sheet_cell_m(&self) -> Option<f64> {
        self.sheet.as_ref().map(|sheet| sheet.cell_m)
    }

    /// The first cell of the sheet and how many cells it counts to a side, where the map has
    /// one: a square from `first` over `side` cells on each axis, so a host that walks the
    /// sheet tile by tile knows its tiles without looking for them ([`Self::sheet_len`]).
    /// `None` where the map has no sheet.
    pub fn sheet_span(&self) -> Option<([i64; 2], usize)> {
        self.sheet
            .as_ref()
            .and_then(|sheet| Some((sheet.span?.first, sheet.span?.side)))
    }

    /// How many cells of the sheet hold water or soak, 0 where the map has none. The sheet
    /// holds a cell over the whole terrain; these are the ones something stands in.
    pub fn sheet_len(&self) -> usize {
        self.sheet.as_ref().map_or(0, |sheet| {
            sheet.cells.values().filter(|live| holds(live)).count()
        })
    }

    /// Reads from the cells of the sheet whether anything stands on it: at the end of each
    /// call that may change them ([`Self::of`], [`Self::take_over`], [`Self::step`]).
    fn note_whether_dry(&mut self) {
        let mut looks = 0;
        let dry = self.sheet.as_ref().is_none_or(|sheet| {
            sheet.cells.values().all(|live| {
                looks += 1;
                !holds(live)
            })
        });
        DRY_LOOKS.set(DRY_LOOKS.get().saturating_add(looks));
        self.sheet_dry = dry;
    }

    /// The cells of the sheet that hold water or soak, in the order of their index; nothing
    /// where the map has none.
    pub fn sheet_read(&self) -> impl Iterator<Item = RunoffRead> + '_ {
        self.sheet.iter().flat_map(|sheet| {
            sheet
                .cells
                .iter()
                .filter(|(_, live)| holds(live))
                .map(|(cell, live)| RunoffRead {
                    cell: *cell,
                    depth_m: live.volume_m3 / sheet.area,
                    level_m: live.ground_m + live.volume_m3 / sheet.area,
                    wetness: live.wetness,
                    relief_m: sheet.relief.get(cell).copied().unwrap_or(0.0),
                })
        })
    }

    /// The sheet's cells from the index `from` to the index `to`, both included, that hold
    /// water or soak, in the order of their index ([`Self::read_between`], for a host that
    /// follows the sheet a part at a time). Nothing where the map has none.
    pub fn sheet_read_between(
        &self,
        from: [i64; 2],
        to: [i64; 2],
    ) -> impl Iterator<Item = RunoffRead> + '_ {
        let none = from > to;
        let to = to.max(from);
        self.sheet.iter().flat_map(move |sheet| {
            sheet
                .cells
                .range(from..=to)
                .filter(move |(_, live)| !none && holds(live))
                .map(move |(cell, live)| RunoffRead {
                    cell: *cell,
                    depth_m: live.volume_m3 / sheet.area,
                    level_m: live.ground_m + live.volume_m3 / sheet.area,
                    wetness: live.wetness,
                    relief_m: sheet.relief.get(cell).copied().unwrap_or(0.0),
                })
        })
    }

    /// The sheet's cell that holds the point `x`, `z`, where the map has a sheet and it holds
    /// one there with water or soak.
    pub fn sheet_read_at(&self, x: f64, z: f64) -> Option<RunoffRead> {
        let (sheet, live) = self.sheet_cell_at(x, z)?;
        let cell = Kept::cell_of(sheet.cell_m, x, z)?;
        holds(live).then_some(RunoffRead {
            cell,
            depth_m: live.volume_m3 / sheet.area,
            level_m: live.ground_m + live.volume_m3 / sheet.area,
            relief_m: sheet.relief.get(&cell).copied().unwrap_or(0.0),
            wetness: live.wetness,
        })
    }

    /// The water the layer was given and where it went.
    pub fn ledger(&self) -> Ledger {
        self.ledger
    }

    /// The water standing on the cells of the layer and of the sheet, cubic metres.
    pub fn on_grid_m3(&self) -> f64 {
        self.fine
            .cells
            .values()
            .map(|live| live.volume_m3)
            .sum::<f64>()
            + self
                .sheet
                .iter()
                .flat_map(|sheet| sheet.cells.values())
                .map(|live| live.volume_m3)
                .sum::<f64>()
    }

    /// The water standing on the cells of the sheet, cubic metres.
    pub fn sheet_standing_m3(&self) -> f64 {
        self.sheet
            .iter()
            .flat_map(|sheet| sheet.cells.values())
            .map(|live| live.volume_m3)
            .sum()
    }

    /// The water in the soil under the cells of the layer and of the sheet, cubic metres.
    pub fn in_soil_m3(&self) -> f64 {
        self.fine
            .cells
            .values()
            .map(|live| live.wetness * self.store_m * self.area)
            .sum::<f64>()
            + self
                .sheet
                .iter()
                .flat_map(|sheet| {
                    sheet
                        .cells
                        .values()
                        .map(move |live| live.wetness * self.store_m * sheet.area)
                })
                .sum::<f64>()
    }

    /// How many steps it stepped.
    pub fn steps(&self) -> u64 {
        self.steps
    }

    /// How many times it changed since it was made.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Which layer [`Runoff::revision`] counts for: a host that holds a view compares both
    /// before it asks for another.
    pub fn origin(&self) -> &LayerOrigin {
        &self.origin
    }

    /// The work of the last step.
    pub fn work(&self) -> Work {
        self.work
    }

    /// The state of the cell at the point `x`, `z` ([`gamecraft_world::cell_state`]): the
    /// wetter of its wetness and the rain's, its water, and the ground's being soft or firm.
    /// How deep water stands over the point `x`, `z` of the ground plane above `feet`,
    /// metres: the water surface there less `feet`, and 0 where none stands or `feet` is
    /// above the water.
    pub fn depth_above(&self, x: f64, z: f64, feet: f64) -> f64 {
        self.level_at(x, z)
            .map_or(0.0, |level| (level - feet).max(0.0))
    }

    pub fn state_at(
        &self,
        x: f64,
        z: f64,
        soft: bool,
        ground_wetness: f64,
    ) -> gamecraft_world::CellState {
        gamecraft_world::cell_state(
            self.wetness_at(x, z),
            self.depth_at(x, z),
            soft,
            ground_wetness,
        )
    }

    /// The layer as a host reads it, shared: every cell with its water surface and its depth,
    /// and the sheet's cells that hold water or soak at their own size ([`RunoffView::sheet`]).
    /// `None` while nothing stands anywhere.
    pub fn view(&self) -> Option<Arc<RunoffView>> {
        if self.is_empty() {
            return None;
        }
        let cell_of = |read: RunoffRead| RunoffViewCell {
            cell: read.cell,
            level_m: read.level_m,
            depth_m: read.depth_m,
            wetness: read.wetness,
            relief_m: read.relief_m,
        };
        Some(Arc::new(RunoffView {
            cell_m: self.cell_m,
            origin: self.origin.shared(),
            revision: self.revision,
            cells: self.read().map(cell_of).collect(),
            sheet: self.sheet.as_ref().map(|sheet| {
                Box::new(SheetView {
                    cell_m: sheet.cell_m,
                    cells: self.sheet_read().map(cell_of).collect(),
                })
            }),
        }))
    }

    /// The layer as the document keeps it when a session keeps the result: its cells as they
    /// stand, `None` where none is held and nothing is said. The sheet's water is not kept:
    /// the document's cells are the layer's (`docs/design/run-water.md`, *Open*).
    pub fn document(&self) -> Option<Kept> {
        let mut kept = Kept {
            cells: self
                .read()
                .map(|read| RunoffCell {
                    cell: read.cell,
                    depth_m: read.depth_m,
                    wetness: read.wetness,
                })
                .collect(),
            ..self.settings.clone()
        };
        kept.sheet = self
            .sheet
            .iter()
            .flat_map(|grid| grid.cells.iter())
            .filter(|(_, live)| holds(live))
            .map(|(cell, live)| RunoffCell {
                cell: *cell,
                depth_m: live.volume_m3 / self.sheet.as_ref().map_or(1.0, |grid| grid.area),
                wetness: live.wetness,
            })
            .collect();
        kept.sheet_cell_m =
            (!kept.sheet.is_empty()).then_some(self.sheet.as_ref().map_or(0.0, |grid| grid.cell_m));
        (!kept.is_default()).then_some(kept)
    }

    /// Feeds the layer to `hasher`: every cell in the order of its index with its two indices,
    /// the bits of its volume and the bits of its wetness; then, only while any of its cells
    /// holds water or soak, the sheet under a mark of its own, its cells that hold anything
    /// in the order of their index with theirs. A world whose sheet is dry, or that has none,
    /// hashes as it always did.
    pub fn write_hash(&self, hasher: &mut StateHasher) {
        hasher.write_u64(self.fine.cells.len() as u64);
        for (cell, live) in &self.fine.cells {
            hasher.write_i64(cell[0]);
            hasher.write_i64(cell[1]);
            hasher.write_f64(live.volume_m3);
            hasher.write_f64(live.wetness);
        }
        let Some(sheet) = self.sheet.as_ref().filter(|_| !self.sheet_dry) else {
            return;
        };
        hasher.write_u64(HASH_MARK_SHEET);
        hasher.write_u64(self.sheet_len() as u64);
        for (cell, live) in &sheet.cells {
            if !holds(live) {
                continue;
            }
            hasher.write_i64(cell[0]);
            hasher.write_i64(cell[1]);
            hasher.write_f64(live.volume_m3);
            hasher.write_f64(live.wetness);
        }
    }
}

/// Whether a cell holds anything: water standing on it, or soak in the ground under it.
fn holds(live: &Live) -> bool {
    live.volume_m3 > 0.0 || live.wetness > 0.0
}

/// A transfer the flow of a step found over one face ([`Runoff::step`]): every one of them
/// is found from the state at the start of the step before any is made, and each is taken
/// from one cell and given to the other. Kept small, two words and where the water goes: a
/// step of a full layer of films finds tens of thousands, and the cell one makes is named by
/// its place in [`Arrays::fresh`] instead of being carried along.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Flux {
    /// The cell that gives, by its place in the step's order of cells.
    from: usize,
    /// What it gives over the face, cubic metres: its share of what it holds.
    volume_m3: f64,
    /// Where the water goes.
    to: FlowTo,
}

/// Where the water of a face goes.
#[derive(Clone, Copy, Debug, PartialEq)]
enum FlowTo {
    /// Off the terrain or under a water: spilt, and the ledger counts it.
    Spill,
    /// A cell the layer holds, by its place in the step's order of cells.
    Held(usize),
    /// Ground the layer holds no cell of yet: the place, in the step's list of the cells it
    /// makes ([`Arrays::fresh`]), of the cell as the layer will make it, without water.
    Made(usize),
}

/// What soaks and dries a cell in one step: the same for every cell of the step.
struct Weather {
    /// The rain, 0 to 1.
    rain: f64,
    /// What standing water loses to the air in the step, cubic metres a cell.
    evaporation: f64,
    /// How far the soak of the ground dries in the step.
    drying: f64,
    /// The step's length, seconds, and a cell's area, square metres.
    dt: f64,
    area: f64,
    /// What the soil under a cell stores, cubic metres.
    store: f64,
}

/// One cell soaks and dries for a step: its water goes into the ground under it, standing
/// water dries when it does not rain, and the soak of the ground dries towards the rain's.
/// The ledger counts where the water went. Whether anything changed.
fn soak_and_dry(live: &mut Live, weather: &Weather, ledger: &mut Ledger) -> bool {
    let mut changed = false;
    let store = weather.store;
    let wetness = live.wetness;
    if live.volume_m3 > 0.0 && live.soak_mps > 0.0 {
        let rate = live.soak_mps * (1.0 + SUCTION_GAIN * (1.0 - wetness));
        let taken = (rate * weather.dt * weather.area).min(live.volume_m3);
        let stored = taken.min((store * (1.0 - wetness)).max(0.0));
        live.volume_m3 -= taken;
        live.wetness = (wetness + stored / store).min(1.0);
        ledger.soaked_m3 += taken;
        ledger.percolated_m3 += taken - stored;
        changed = true;
    }
    if weather.rain == 0.0 && weather.evaporation > 0.0 {
        let dried = weather.evaporation.min(live.volume_m3);
        if dried > 0.0 {
            live.volume_m3 -= dried;
            ledger.evaporated_m3 += dried;
            changed = true;
        }
    }
    // The ground dries towards the rain's own wetness, as the whole ground does; it never
    // wets from the rain here (the rain's own wetting is the environment's).
    let next = towards(live.wetness, weather.rain, 0.0, weather.drying);
    if next < live.wetness {
        ledger.evaporated_m3 += (live.wetness - next) * store;
        live.wetness = next;
        changed = true;
    }
    changed
}

/// For each cell of `order` (the cells in the order of their index: by the first index, then
/// by the second) the places in `order` of the four cells beside it ([`FACES`]), [`NO_CELL`]
/// where there is none: written into `around`, which is emptied first. One pass over the
/// order and no search: the cells north and south of a cell are its neighbours in the order,
/// and those west and east are found by walking two columns that lie side by side together.
fn neighbours(order: &[[i64; 2]], around: &mut Vec<[u32; 4]>) {
    around.clear();
    around.resize(order.len(), [NO_CELL; 4]);
    // A place in the order as the table keeps it; a layer never holds so many cells that
    // one would not fit ([`RUNOFF_CELLS_MAX`]), and one that did not would be no neighbour.
    let place = |i: usize| u32::try_from(i).unwrap_or(NO_CELL);
    let set = |around: &mut Vec<[u32; 4]>, of: usize, face: usize, to: u32| {
        if let Some(slot) = around.get_mut(of).and_then(|slots| slots.get_mut(face)) {
            *slot = to;
        }
    };
    // North and south: the cell before and the cell after in the order, when they are in
    // the same column and one row away.
    for (i, pair) in order.windows(2).enumerate() {
        let (Some(north), Some(south)) = (pair.first(), pair.get(1)) else {
            continue;
        };
        if north[0] == south[0] && north[1].checked_add(1) == Some(south[1]) {
            set(around, i, 3, place(i + 1));
            set(around, i + 1, 2, place(i));
        }
    }
    // West and east: a column and the column after it, where that is one further east,
    // walked together by their rows.
    let mut west = 0usize;
    while let Some(first) = order.get(west) {
        let column = first[0];
        let mut east = west;
        while order.get(east).is_some_and(|cell| cell[0] == column) {
            east += 1;
        }
        // `east` is where the next column begins.
        let next_starts = east;
        if order
            .get(east)
            .is_some_and(|cell| column.checked_add(1) == Some(cell[0]))
        {
            let (mut w, mut e) = (west, east);
            while let (Some(a), Some(b)) = (order.get(w), order.get(e)) {
                if a[0] != column || column.checked_add(1) != Some(b[0]) {
                    break;
                }
                match a[1].cmp(&b[1]) {
                    std::cmp::Ordering::Less => w += 1,
                    std::cmp::Ordering::Greater => e += 1,
                    std::cmp::Ordering::Equal => {
                        set(around, w, 1, place(e));
                        set(around, e, 0, place(w));
                        w += 1;
                        e += 1;
                    }
                }
            }
        }
        west = next_starts;
    }
}

/// What a cell gives over one face in a step ([`RUNOFF_STEP_DT`] seconds; `run-water.md`,
/// *The flow*): it stands `depth_a` deep over ground `ground_a`, of a roughness `manning_n`
/// to a sheet of water, and the water surface beside it is `head_b`, `depth_b` deep. Nothing
/// when it is less deep than the film ([`FILM_M`]), when its roughness is not above 0, or
/// when the surface beside is not lower; else what the uniform-flow law carries, never more
/// than half of what would level the two. A cell's own limit of what it holds is not here:
/// the step shares it out over its faces.
#[allow(clippy::too_many_arguments)]
fn face_volume(
    depth_a: f64,
    ground_a: f64,
    manning_n: f64,
    head_b: f64,
    depth_b: f64,
    area: f64,
    cell_m: f64,
    upstream: bool,
) -> f64 {
    if depth_a < FILM_M || !manning_n.is_finite() || manning_n <= 0.0 {
        return 0.0;
    }
    let dh = ground_a + depth_a - head_b;
    if !dh.is_finite() || dh <= 0.0 {
        return 0.0;
    }
    // The depth the flow goes with: the giver's (the sheet), or the mean of both cells'
    // (the layer, as pinned).
    let h = if upstream {
        depth_a
    } else {
        0.5 * (depth_a + depth_b)
    };
    let q = cell_m * (CHEZY_PER_MANNING / manning_n) * h * (h * dh / cell_m).sqrt();
    let volume = (q * RUNOFF_STEP_DT).min(0.5 * dh * area);
    if volume.is_finite() && volume > 0.0 {
        volume
    } else {
        0.0
    }
}

/// Half the side of the world's terrain, metres: 0 without one.
fn terrain_half(world: &World) -> f64 {
    world
        .terrain
        .as_ref()
        .map_or(0.0, |terrain| terrain.size_m * 0.5)
}

/// Whether a `water` component stands over the point, its surface above `ground`.
fn under_water(areas: &[WaterArea], x: f64, z: f64, ground: f64) -> bool {
    surface_at(areas, x, z).is_some_and(|surface| surface.level > ground)
}

/// What reading the ground under a cell again found.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Under {
    /// The ground and the material the cell had: it stays as it is.
    Same,
    /// Another ground, or another material under it: the cell keeps its water and stands on
    /// it.
    Moved,
    /// No ground there any more, or a water over it: the cell is let go and what it held is
    /// spilt.
    Gone,
}

/// Reads the ground under the centre of the cell again, and what its material does to water,
/// into the cell: it keeps its water and stands on the ground as it is now.
fn read_under(
    live: &mut Live,
    cell: [i64; 2],
    cell_m: f64,
    half_m: f64,
    world: &World,
    heights: &HeightField,
    areas: &[WaterArea],
) -> Under {
    let [x, z] = Kept::centre_of(cell, cell_m);
    let on_square = x >= -half_m && x < half_m && z >= -half_m && z < half_m;
    let Some(ground) = heights.height_at(x, z).filter(|_| on_square) else {
        return Under::Gone;
    };
    if under_water(areas, x, z, ground) {
        return Under::Gone;
    }
    let (soak_mps, manning_n) = ground_of(world, Some(heights), x, z);
    let under =
        if live.ground_m == ground && live.soak_mps == soak_mps && live.manning_n == manning_n {
            Under::Same
        } else {
            Under::Moved
        };
    live.ground_m = ground;
    live.soak_mps = soak_mps;
    live.manning_n = manning_n;
    under
}

/// What the ground at the point is made of, as the layer needs it: its `soak_mps` and its
/// Manning's `n`.
fn ground_of(world: &World, heights: Option<&HeightField>, x: f64, z: f64) -> (f64, f64) {
    let surface = world.surface(heights.and_then(|h| world.ground_material_at(h, x, z)));
    (surface.soak_mps(), surface.manning_n())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_math::StateHasher;
    use gamecraft_world::limits::RUNOFF_CELL_INDEX_MAX;
    use gamecraft_world::{Component, EntityDraft, GridHeights, Terrain, TerrainSource, Water};

    #[test]
    fn a_layer_s_views_are_of_its_origin_and_a_copy_is_another_layer() {
        let layer = Runoff::empty();
        let other = Runoff::empty();
        assert!(layer.origin().is(layer.origin()));
        assert!(layer.origin().is(&layer.origin().shared()));
        // Another layer at the same revision is another layer, and so is a copy: it goes its
        // own way from the number it was copied at.
        assert_eq!(layer.revision(), other.revision());
        assert!(!layer.origin().is(other.origin()));
        let copy = layer.clone();
        assert_eq!(copy.revision(), layer.revision());
        assert!(!copy.origin().is(layer.origin()));
        // The origin is no state: the layers are equal.
        assert_eq!(layer, other);
        assert_eq!(layer, copy);
    }

    /// A world whose terrain is a control grid of `sample_m` metres over a square of `size`
    /// metres, with the ground `height` gives, made of `material`.
    fn site(
        size: f64,
        sample_m: f64,
        material: Option<&str>,
        height: impl Fn(f64, f64) -> f64,
    ) -> (World, HeightField) {
        let mut world = World::new("site", 7);
        let n = (size / sample_m) as usize + 1;
        let mut heights = Vec::with_capacity(n * n);
        for row in 0..n {
            for col in 0..n {
                let x = -0.5 * size + col as f64 * sample_m;
                let z = -0.5 * size + row as f64 * sample_m;
                heights.push(height(x, z));
            }
        }
        let mut terrain = Terrain::new(
            size,
            sample_m,
            TerrainSource::Grid {
                cols: n as u32,
                rows: n as u32,
                heights: GridHeights::from(heights),
            },
        );
        terrain.material = material.map(str::to_owned);
        world.terrain = Some(terrain);
        let field = world.terrain.as_ref().unwrap().build().unwrap();
        (world, field)
    }

    /// A flat square of 64 m of asphalt: nothing soaks, so only the flow is seen.
    fn flat(material: Option<&str>) -> (World, HeightField) {
        site(64.0, 2.0, material, |_, _| 0.0)
    }

    /// A square pit: the floor 0.5 m down inside `rim` metres of the origin, the ground level
    /// outside it. With `dam_at`, a dam of ground `dam_m` high one sample wide at that x,
    /// across the pit.
    fn pit(material: Option<&str>, rim: f64, dam_at: Option<(f64, f64)>) -> (World, HeightField) {
        site(64.0, 2.0, material, |x, z| {
            if x.abs() <= rim && z.abs() <= rim {
                if dam_at.is_some_and(|(at, _)| x == at) {
                    dam_at.map_or(0.0, |(_, dam)| dam)
                } else {
                    -0.5
                }
            } else {
                0.0
            }
        })
    }

    /// The bowl of the levelling oracles: the floor 2 m down inside 8 m of the origin, the
    /// ground level outside it. 16 m3 poured into one corner cell of it stand a metre deep, a
    /// metre under the rim, and stay in. The bowl was the half-metre [`pit`] until 2026-12-21:
    /// that pour stood half a metre over its rim, and once the flow looked west and north too
    /// it slopped over it on those sides as well, so the oracles keep their one pour over a
    /// deeper bowl rather than pour a cubic metre at a time.
    fn bowl(material: Option<&str>) -> (World, HeightField) {
        site(64.0, 2.0, material, |x, z| {
            if x.abs() <= 8.0 && z.abs() <= 8.0 {
                -2.0
            } else {
                0.0
            }
        })
    }

    /// A 5 % slope, downhill towards +x, of asphalt.
    fn slope() -> (World, HeightField) {
        site(64.0, 2.0, Some("asphalt"), |x, _| 0.05 * (32.0 - x))
    }

    /// `world` whose standing water never dries: only the flow and the soak are seen.
    fn never_drying(world: &mut World) {
        world.runoff = Some(Kept {
            evaporation_mps: Some(f64::MIN_POSITIVE),
            ..world.runoff.clone().unwrap_or_default()
        });
    }

    /// Pours `volume` a cubic metre at a time over the cells of the column `x` holds, down
    /// the rows `z` names, ten steps between pours, so that no cell is ever deep.
    fn pour_gently(
        layer: &mut Runoff,
        world: &World,
        heights: &HeightField,
        x: f64,
        rows: &[f64],
        volume: f64,
    ) {
        for i in 0..(volume as usize) {
            let z = rows.get(i % rows.len()).copied().unwrap_or(0.0);
            pour(layer, world, heights, [x, z], 1.0);
            run(layer, world, heights, 10);
        }
    }

    /// A pond in the world: an entity with a `water` component, `side` metres square, its
    /// surface `level_m` over the ground, centred at `at`.
    fn pond(world: &mut World, at: [f64; 2], side: f64, level_m: f64) -> EntityId {
        world
            .add_entity(EntityDraft {
                name: "Pond".into(),
                position: [at[0], 0.0, at[1]],
                components: vec![Component::Water(Water {
                    level_m,
                    outline: vec![
                        [-0.5 * side, -0.5 * side],
                        [0.5 * side, -0.5 * side],
                        [0.5 * side, 0.5 * side],
                        [-0.5 * side, 0.5 * side],
                    ],
                    ..Water::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap()
    }

    /// A source of `rate` cubic metres a second standing at `at`.
    fn source(world: &mut World, at: [f64; 2], rate: f64) -> EntityId {
        world
            .add_entity(EntityDraft {
                name: "Spring".into(),
                position: [at[0], 0.0, at[1]],
                components: vec![Component::RunoffSource(gamecraft_world::RunoffSource {
                    rate_m3_per_s: rate,
                })],
                ..EntityDraft::default()
            })
            .unwrap()
    }

    /// The layer of `world`, with its ground and its waters, and the areas of those.
    fn layer_of(world: &mut World) -> (Runoff, HeightField) {
        let field = world.terrain.as_ref().unwrap().build().unwrap();
        (Runoff::of(world, Some(&field)), field)
    }

    fn areas(world: &World) -> Vec<WaterArea> {
        gamecraft_world::water_areas(world)
    }

    fn run(layer: &mut Runoff, world: &World, heights: &HeightField, steps: u64) {
        let areas = areas(world);
        for _ in 0..steps {
            layer.step(world, Some(heights), &areas);
        }
    }

    fn pour(layer: &mut Runoff, world: &World, heights: &HeightField, at: [f64; 2], v: f64) {
        layer
            .pour(at, v, world, Some(heights), &areas(world))
            .unwrap();
    }

    /// The identity of the ledger, as a relative error: `given - (on grid + in soil +
    /// percolated + evaporated + spilled)`, over the larger of 1 m3 and what was given.
    fn leak(layer: &Runoff) -> f64 {
        let l = layer.ledger();
        let stored = layer.on_grid_m3() + layer.in_soil_m3();
        let gone = l.percolated_m3 + l.evaporated_m3 + l.spilled_m3;
        (l.given_m3 - stored - gone).abs() / l.given_m3.max(1.0)
    }

    fn hash_of(layer: &Runoff) -> u64 {
        let mut hasher = StateHasher::new();
        layer.write_hash(&mut hasher);
        hasher.finish()
    }

    #[test]
    fn the_cells_beside_a_cell_are_found_as_a_search_finds_them() {
        // Scattered cells with runs, gaps, lone ones and columns that are not side by side:
        // every third index of a mixing sequence over a square, in the order of the index.
        let mut cells: Vec<[i64; 2]> = (0..4000_i64)
            .map(|n| [(n * 37) % 61 - 30, (n * 91) % 53 - 26])
            .filter(|cell| (cell[0] * 7 + cell[1] * 3).rem_euclid(5) != 0)
            .collect();
        cells.push([200, 0]);
        cells.push([202, 0]);
        cells.sort_unstable();
        cells.dedup();
        assert!(cells.len() > 1000);
        let mut around = vec![[0u32; 4]; 3];
        neighbours(&cells, &mut around);
        assert_eq!(around.len(), cells.len());
        let mut beside = 0;
        for (i, cell) in cells.iter().enumerate() {
            for (face, (dx, dz)) in FACES.into_iter().enumerate() {
                let found = cells
                    .binary_search(&[cell[0] + dx, cell[1] + dz])
                    .ok()
                    .map_or(NO_CELL, |at| at as u32);
                assert_eq!(around[i][face], found, "cell {cell:?}, face {face}");
                beside += usize::from(found != NO_CELL);
            }
        }
        assert!(beside > 2000, "the case has neighbours: {beside}");
        // No cell, and one cell.
        neighbours(&[], &mut around);
        assert!(around.is_empty());
        neighbours(&[[3, 4]], &mut around);
        assert_eq!(around, vec![[NO_CELL; 4]]);
    }

    #[test]
    fn a_part_of_the_layer_is_read_by_its_indices() {
        let (mut world, _heights) = bowl(Some("asphalt"));
        let (mut layer, heights) = layer_of(&mut world);
        pour(&mut layer, &world, &heights, [-6.0, -6.0], 16.0);
        run(&mut layer, &world, &heights, 600);
        let all: Vec<RunoffRead> = layer.read().collect();
        assert!(all.len() > 4, "the pit holds cells: {}", all.len());
        // Every cell from the least index to the greatest is the whole layer, in its order.
        let whole: Vec<RunoffRead> = layer
            .read_between([i64::MIN, i64::MIN], [i64::MAX, i64::MAX])
            .collect();
        assert_eq!(whole, all);
        // Both ends are included, and what lies outside is not read.
        let (first, last) = (all[1].cell, all[all.len() - 2].cell);
        let part: Vec<RunoffRead> = layer.read_between(first, last).collect();
        assert_eq!(part.as_slice(), &all[1..all.len() - 1]);
        // Ends the wrong way round read nothing, and so does a range no cell lies in.
        assert_eq!(layer.read_between(last, first).count(), 0);
        assert_eq!(
            layer.read_between(first, [first[0], first[1] - 1]).count(),
            0
        );
        assert_eq!(
            layer.read_between([i64::MAX - 1, 0], [i64::MAX, 0]).count(),
            0
        );
    }

    #[test]
    fn a_bowl_fills_to_a_flat_level() {
        let (mut world, _heights) = bowl(Some("asphalt"));
        // No drying, so that only the flow is seen.
        world.runoff = Some(Kept {
            evaporation_mps: Some(f64::MIN_POSITIVE),
            ..Kept::default()
        });
        let (mut layer, heights) = layer_of(&mut world);
        pour(&mut layer, &world, &heights, [-6.0, -6.0], 16.0);
        assert_eq!(layer.len(), 1, "the pour made one cell");
        // The floor of the pit: the 4 x 4 cells whose centres lie at -6, -2, 2 and 6.
        let floor = |layer: &Runoff| -> Vec<f64> {
            [-6.0, -2.0, 2.0, 6.0]
                .iter()
                .flat_map(|x| [-6.0, -2.0, 2.0, 6.0].map(|z| (*x, z)))
                .map(|(x, z)| layer.read_at(x, z).map_or(f64::NAN, |r| r.level_m))
                .collect()
        };
        run(&mut layer, &world, &heights, 600);
        let levels = floor(&layer);
        let (low, high) = levels
            .iter()
            .fold((f64::MAX, f64::MIN), |(a, b), l| (a.min(*l), b.max(*l)));
        assert!(
            levels.iter().all(|l| l.is_finite()),
            "the floor is wet everywhere: {levels:?}"
        );
        assert!(high - low < 1e-3, "flat within a millimetre: {low} {high}");
        // Nothing came over the rim.
        for (x, z) in [(10.0, 0.0), (-10.0, 0.0), (0.0, 10.0), (0.0, -10.0)] {
            assert_eq!(layer.depth_at(x, z), 0.0, "dry at {x:?}");
        }
        assert_eq!(layer.len(), 16);
        assert!(leak(&layer) < 1e-9);
    }

    #[test]
    fn the_level_of_a_bowl_is_the_closed_form() {
        let (mut world, _heights) = bowl(Some("asphalt"));
        world.runoff = Some(Kept {
            evaporation_mps: Some(f64::MIN_POSITIVE),
            ..Kept::default()
        });
        let (mut layer, heights) = layer_of(&mut world);
        // 16 m3 over 16 cells of 16 m2: 6.25 cm deep, a level of -1.9375.
        pour(&mut layer, &world, &heights, [-6.0, -6.0], 16.0);
        run(&mut layer, &world, &heights, 1200);
        let closed_form = -2.0 + 16.0 / (16.0 * 16.0);
        for read in layer.read() {
            assert!(
                (read.level_m - closed_form).abs() < 2e-3,
                "{:?}: {} against {closed_form}",
                read.cell,
                read.level_m
            );
        }
        assert_eq!(layer.len(), 16);
        assert!((layer.on_grid_m3() - 16.0).abs() < 1e-9);
    }

    #[test]
    fn a_slope_drains_off_the_edge() {
        let (mut world, _heights) = slope();
        never_drying(&mut world);
        let (mut layer, heights) = layer_of(&mut world);
        pour(&mut layer, &world, &heights, [-22.0, -2.0], 32.0);
        run(&mut layer, &world, &heights, 1200);
        // The upper half of the slope holds less than a film in every cell, and what was
        // poured mostly ran off the edge.
        for read in layer.read() {
            let x = (read.cell[0] as f64 + 0.5) * 4.0;
            if x < 0.0 {
                assert!(read.depth_m < FILM_M, "{:?}: {}", read.cell, read.depth_m);
            }
        }
        let ledger = layer.ledger();
        // What did not run off is the film the ground holds, over the cells it spread to.
        assert!(ledger.spilled_m3 > 0.8 * 32.0, "{ledger:?}");
        assert!(
            (ledger.spilled_m3 + layer.on_grid_m3() - 32.0).abs() < 1e-9,
            "{ledger:?}"
        );
        let deep: Vec<RunoffRead> = layer.read().filter(|r| r.depth_m > FILM_M).collect();
        assert!(deep.is_empty(), "{deep:?}");
        assert!(leak(&layer) < 1e-9, "{ledger:?}");
    }

    #[test]
    fn a_dam_holds_until_the_water_is_over_its_top() {
        // A pit of 16 m of rim with a dam 0.4 m above its floor at x = 6.
        let (mut world, _heights) = pit(Some("asphalt"), 14.0, Some((6.0, -0.1)));
        never_drying(&mut world);
        let (mut layer, heights) = layer_of(&mut world);
        // 100 m3 over the 40 cells west of the dam: 15.6 cm deep, a level of -0.34, under the
        // dam's top. Poured a cubic metre at a time, so no cell is ever deep enough to cross.
        let rows = [-14.0, -10.0, -6.0, -2.0, 2.0, 6.0, 10.0, 14.0];
        pour_gently(&mut layer, &world, &heights, -10.0, &rows, 100.0);
        run(&mut layer, &world, &heights, 1200);
        for z in [-14.0, -2.0, 14.0] {
            assert_eq!(layer.depth_at(10.0, z), 0.0, "dry east of the dam");
            assert_eq!(layer.depth_at(6.0, z), 0.0, "dry on the dam");
        }
        assert!((layer.on_grid_m3() - 100.0).abs() < 1e-9);
        // 200 m3 more: the level west would be -0.03, over the dam's top.
        pour_gently(&mut layer, &world, &heights, -10.0, &rows, 200.0);
        run(&mut layer, &world, &heights, 200);
        assert!(
            layer.depth_at(10.0, 0.0) > 0.01,
            "water east of the dam: {}",
            layer.depth_at(10.0, 0.0)
        );
        assert!(leak(&layer) < 1e-9);
    }

    #[test]
    fn rain_ponds_only_where_the_ground_cannot_take_it() {
        // Sand takes any shower: no cell, and no flow work.
        let (mut world, _heights) = flat(Some("sand"));
        world.environment.rain = 1.0;
        world.environment.wetness = Some(1.0);
        let (mut layer, heights) = layer_of(&mut world);
        run(&mut layer, &world, &heights, 100);
        assert!(layer.is_empty());
        assert_eq!(
            layer.work(),
            Work {
                cells: 0,
                edges: 0,
                fluxes: 0,
                visits: 256,
                // The sweep's visits fall on cells of the grid, and none is held.
                lookups: 256,
                probes: 0,
                flowed: 0,
                passes: 0,
                gave_way: 0,
                visit_most_m3: 0.0,
                sheet_cells: 0,
                sheet_passed: 0,
                sheet_edges: 0,
                sheet_fluxes: 0,
                sheet_flowed: 0,
                sheet_lookups: 0,
                films: 0,
            }
        );
        assert_eq!(
            layer.ledger(),
            Ledger {
                given_m3: 0.0,
                ..Ledger::default()
            }
        );
        // Asphalt takes none: every cell of the 64 m square (16 x 16 of 4 m) ponds in one
        // sweep, and each got the rain of a whole step over the terrain.
        let (mut world, _heights) = flat(Some("asphalt"));
        world.environment.rain = 0.5;
        world.environment.wetness = Some(0.0);
        let (mut layer, heights) = layer_of(&mut world);
        run(&mut layer, &world, &heights, 1);
        assert_eq!(layer.len(), 256);
        assert_eq!(layer.work().visits, 256);
        let over_terrain = 0.5 * 2.0e-5 * RUNOFF_STEP_DT * 64.0 * 64.0;
        assert!(
            (layer.on_grid_m3() - over_terrain).abs() < 1e-12,
            "{}",
            layer.on_grid_m3()
        );
        // The next sweep rains on cells the layer holds: once, as much again, and no more.
        run(&mut layer, &world, &heights, 1);
        assert!(
            (layer.on_grid_m3() - 2.0 * over_terrain).abs() < 1e-12,
            "{}",
            layer.on_grid_m3()
        );
        // The engine's default ground takes a shower once it is soaked: a drizzle on dry
        // ground ponds nothing, and a heavy rain on soaked ground ponds.
        let (mut world, _heights) = flat(None);
        let (mut layer, heights) = layer_of(&mut world);
        world.environment.rain = 0.4;
        world.environment.wetness = Some(0.0);
        run(&mut layer, &world, &heights, 10);
        assert!(layer.is_empty(), "a drizzle soaks in");
        world.environment.rain = 1.0;
        world.environment.wetness = Some(1.0);
        run(&mut layer, &world, &heights, 1);
        assert_eq!(layer.len(), 256, "a heavy rain on soaked ground ponds");
        // No rain, no visits.
        let (mut world, _heights) = flat(Some("asphalt"));
        let (mut layer, heights) = layer_of(&mut world);
        run(&mut layer, &world, &heights, 1);
        assert_eq!(layer.work().visits, 0);
    }

    #[test]
    fn water_is_conserved_through_sources_rain_pours_soak_and_spills() {
        // The default ground, which soaks; rain; a spring; a pond at the foot of the slope
        // the water runs into; and the edge of the terrain.
        let (mut world, _heights) = site(64.0, 2.0, None, |x, _| 0.05 * (32.0 - x));
        world.environment.rain = 0.6;
        world.environment.wetness = Some(0.6);
        // A thin store, so that the ground under a puddle is soon soaked and what it takes
        // percolates.
        world.runoff = Some(Kept {
            soil_store_m: Some(0.002),
            ..Kept::default()
        });
        pond(&mut world, [24.0, 0.0], 12.0, 0.05);
        source(&mut world, [-24.0, 10.0], 2.0);
        let (mut layer, heights) = layer_of(&mut world);
        pour(&mut layer, &world, &heights, [-20.0, -10.0], 8.0);
        for i in 0..6000 {
            layer.step(&world, Some(&heights), &areas(&world));
            if i % 100 == 0 {
                assert!(leak(&layer) < 1e-9, "step {i}: {:?}", layer.ledger());
            }
        }
        let ledger = layer.ledger();
        assert!(
            ledger.given_m3 > 8.0 + 2.0 * RUNOFF_STEP_DT * 6000.0 - 1.0,
            "{ledger:?}"
        );
        assert!(ledger.spilled_m3 > 0.0, "{ledger:?}");
        assert!(ledger.soaked_m3 > 0.0, "{ledger:?}");
        assert!(ledger.percolated_m3 > 0.0, "{ledger:?}");
        assert!(leak(&layer) < 1e-9, "{ledger:?}");
        // No cell is held under the pond.
        for read in layer.read() {
            let [x, z] = Kept::centre_of(read.cell, layer.cell_m());
            assert!(
                surface_at(&areas(&world), x, z)
                    .is_none_or(|s| s.level <= read.level_m - read.depth_m),
                "a cell under the pond: {:?}",
                read.cell
            );
        }
        // The work of a step is the cells and their four faces, never more.
        assert!(layer.work().edges <= 4 * layer.work().cells);
        assert!(layer.work().visits <= RAIN_VISITS_PER_STEP);
    }

    #[test]
    fn a_source_feeds_the_cell_under_it_wherever_it_stands() {
        let (mut world, _heights) = flat(Some("asphalt"));
        world.runoff = Some(Kept {
            evaporation_mps: Some(f64::MIN_POSITIVE),
            ..Kept::default()
        });
        let spring = source(&mut world, [-6.0, 0.0], 20.0);
        let (mut layer, heights) = layer_of(&mut world);
        run(&mut layer, &world, &heights, 10);
        assert!(
            (layer.on_grid_m3() - 10.0).abs() < 1e-9,
            "{}",
            layer.on_grid_m3()
        );
        assert!(layer.depth_at(-6.0, 0.0) > 0.0);
        // The spring moves: the take-over finds it, and it feeds the cell it stands on now.
        let field = heights;
        world
            .entity_mut(spring)
            .unwrap()
            .position
            .copy_from_slice(&[14.0, 0.0, 14.0]);
        let waters = areas(&world);
        layer.take_over(&mut world, Some(&field), &waters, false, &[], None);
        run(&mut layer, &world, &field, 10);
        assert!(layer.depth_at(14.0, 14.0) > 0.0);
        assert!(
            (layer.on_grid_m3() - 20.0).abs() < 1e-9,
            "{}",
            layer.on_grid_m3()
        );
        // A source over a pond feeds the pond: the water is spilled into it.
        pond(&mut world, [26.0, -26.0], 8.0, 0.1);
        world
            .entity_mut(spring)
            .unwrap()
            .position
            .copy_from_slice(&[26.0, 0.0, -26.0]);
        let waters = areas(&world);
        layer.take_over(&mut world, Some(&field), &waters, true, &[], None);
        run(&mut layer, &world, &field, 10);
        let ledger = layer.ledger();
        assert!((ledger.spilled_m3 - 10.0).abs() < 1e-9, "{ledger:?}");
        assert!(
            (layer.on_grid_m3() - 20.0).abs() < 1e-9,
            "{}",
            layer.on_grid_m3()
        );
    }

    #[test]
    fn a_pour_names_what_is_wrong_and_gives_nothing() {
        let (mut world, heights) = flat(Some("asphalt"));
        pond(&mut world, [20.0, 0.0], 8.0, 0.1);
        let pond_id = world.entities().next().map(|e| e.id).unwrap();
        let mut layer = Runoff::of(&mut world, Some(&heights));
        let areas = areas(&world);
        let e = layer
            .pour([0.0, 0.0], 1.0, &world, None, &areas)
            .unwrap_err();
        assert_eq!(e, RunoffError::NoTerrain);
        let e = layer
            .pour([100.0, 0.0], 1.0, &world, Some(&heights), &areas)
            .unwrap_err();
        assert_eq!(e, RunoffError::OffTerrain([100.0, 0.0]));
        let e = layer
            .pour([20.0, 0.0], 1.0, &world, Some(&heights), &areas)
            .unwrap_err();
        assert_eq!(e, RunoffError::UnderWater(pond_id));
        let e = layer
            .pour([0.0, 0.0], 0.0, &world, Some(&heights), &areas)
            .unwrap_err();
        assert_eq!(e, RunoffError::Volume(0.0));
        let e = layer
            .pour([0.0, 0.0], f64::NAN, &world, Some(&heights), &areas)
            .unwrap_err();
        assert!(matches!(e, RunoffError::Volume(v) if v.is_nan()));
        assert!(layer.is_empty());
        assert_eq!(layer.ledger(), Ledger::default());
        assert!(
            layer
                .pour([0.0, 0.0], 1.0, &world, Some(&heights), &areas)
                .is_ok()
        );
    }

    #[test]
    fn the_hash_writes_the_cells_and_nothing_else() {
        let (mut world, _heights) = flat(Some("asphalt"));
        let (mut layer, heights) = layer_of(&mut world);
        let mut bare = StateHasher::new();
        bare.write_u64(0);
        let mut hasher = StateHasher::new();
        layer.write_hash(&mut hasher);
        assert_eq!(
            hasher.finish(),
            bare.finish(),
            "nothing held: only the count"
        );
        pour(&mut layer, &world, &heights, [2.0, 2.0], 1.0);
        let first = hash_of(&layer);
        let (mut bare_world, _heights) = flat(Some("asphalt"));
        let (mut other, heights2) = layer_of(&mut bare_world);
        assert_ne!(first, hash_of(&other));
        pour(&mut other, &world, &heights2, [2.0, 2.0], 1.0);
        assert_eq!(first, hash_of(&other), "the same water: the same hash");
        run(&mut layer, &world, &heights, 1);
        assert_ne!(first, hash_of(&layer), "a step moved it");
        assert_ne!(hash_of(&layer), hash_of(&other));
    }

    #[test]
    fn the_cells_regrid_and_keep_their_water() {
        let (mut world, heights) = flat(Some("asphalt"));
        let (mut layer, _heights) = layer_of(&mut world);
        pour(&mut layer, &world, &heights, [2.0, 2.0], 4.0);
        pour(&mut layer, &world, &heights, [6.0, 2.0], 4.0);
        assert_eq!(layer.len(), 2);
        layer.regrid(8.0, Some(&heights));
        assert_eq!(layer.cell_m(), 8.0);
        assert_eq!(layer.len(), 1);
        assert!((layer.on_grid_m3() - 8.0).abs() < 1e-12);
        assert_eq!(layer.depth_at(4.0, 4.0), 8.0 / 64.0);
        // The same size changes nothing, and no number changes nothing.
        let before = layer.clone();
        layer.regrid(8.0, Some(&heights));
        layer.regrid(0.0, Some(&heights));
        assert_eq!(layer, before);
        assert_eq!(RUNOFF_CELL_INDEX_MAX, 1 << 24);
    }

    #[test]
    fn a_cell_soaks_the_ground_under_it_and_dries() {
        // The default ground, which soaks: a puddle sinks into the soil, which is soaked
        // after it, and dries on the ground's own clock.
        let (mut world, _heights) = flat(None);
        world.runoff = Some(Kept {
            evaporation_mps: Some(f64::MIN_POSITIVE),
            ..Kept::default()
        });
        let (mut layer, heights) = layer_of(&mut world);
        // 1 mm over the cell: 0.016 m3, as much as the store takes (2 mm) halves it. It
        // sinks at 0.000015 to 0.00003 m/s: within 70 s, 1400 steps.
        pour(&mut layer, &world, &heights, [2.0, 2.0], 0.016);
        assert_eq!(layer.wetness_at(2.0, 2.0), 0.0);
        run(&mut layer, &world, &heights, 4000);
        assert_eq!(layer.depth_at(2.0, 2.0), 0.0, "the puddle sank whole");
        // Half of the store, less what dried while it sank.
        let wet = layer.wetness_at(2.0, 2.0);
        assert!(wet > 0.1 && wet <= 0.5, "{wet}");
        assert!((layer.ledger().soaked_m3 - 0.016).abs() < 1e-12);
        assert_eq!(layer.ledger().percolated_m3, 0.0);
        // The ground dries at the engine's rate, a 600th a second, and the cell leaves.
        run(&mut layer, &world, &heights, 600 * 60 / 3 * 10);
        assert!(
            layer.is_empty(),
            "dry: {:?}",
            layer.read().collect::<Vec<_>>()
        );
        assert!(
            (layer.ledger().evaporated_m3 - 0.016).abs() < 1e-9,
            "{:?}",
            layer.ledger()
        );
        assert!(leak(&layer) < 1e-9);
    }

    #[test]
    fn standing_water_dries_into_the_air_while_it_does_not_rain() {
        let (mut world, _heights) = flat(Some("asphalt"));
        let (mut layer, heights) = layer_of(&mut world);
        pour(&mut layer, &world, &heights, [2.0, 2.0], 0.16);
        // 1 cm of water over the cell dries at 5e-5 m/s: 200 s, 4000 steps.
        run(&mut layer, &world, &heights, 4000);
        assert!(
            layer.depth_at(2.0, 2.0) < 1e-3,
            "{}",
            layer.depth_at(2.0, 2.0)
        );
        assert!(layer.is_empty(), "and the cell leaves");
        assert!((layer.ledger().evaporated_m3 - 0.16).abs() < 1e-9);
        // While it rains nothing dries: the rain adds to the standing water instead.
        let (mut world, _heights) = flat(Some("asphalt"));
        let (mut layer, heights) = layer_of(&mut world);
        pour(&mut layer, &world, &heights, [2.0, 2.0], 0.16);
        world.environment.rain = 0.1;
        world.environment.wetness = Some(0.0);
        let before = layer.on_grid_m3();
        run(&mut layer, &world, &heights, 20);
        assert!(layer.on_grid_m3() > before, "the rain adds, nothing dries");
        assert_eq!(layer.ledger().evaporated_m3, 0.0);
    }

    #[test]
    fn the_view_and_the_document_say_what_stands() {
        let (mut world, heights) = flat(Some("asphalt"));
        let (mut layer, _h) = layer_of(&mut world);
        assert!(layer.view().is_none());
        pour(&mut layer, &world, &heights, [2.0, 2.0], 0.8);
        let view = layer.view().unwrap();
        assert_eq!(view.at(2.0, 2.0), Some((0.05, 0.05)));
        assert_eq!(view.at(3.9, 2.2), Some((0.05, 0.05)));
        assert_eq!(view.at(4.0, 2.0), None);
        let kept = layer.document().unwrap();
        assert_eq!(
            kept.cells,
            vec![RunoffCell {
                cell: [0, 0],
                depth_m: 0.05,
                wetness: 0.0
            }]
        );
        // The document's cells are a run's from its first step, and the document keeps none
        // after.
        world.runoff = Some(kept);
        let mut again = Runoff::of(&mut world, Some(&heights));
        assert!(world.runoff.as_ref().unwrap().cells.is_empty());
        assert_eq!(again.depth_at(2.0, 2.0), 0.05);
        assert_eq!(again.len(), 1);
        assert_eq!(
            again.state_at(2.0, 2.0, false, 0.0),
            gamecraft_world::CellState::Wet
        );
        assert_eq!(
            again.state_at(50.0, 50.0, false, 0.0),
            gamecraft_world::CellState::Dry
        );
        again.fine.cells.clear();
        assert!(again.document().is_none());
    }

    #[test]
    fn a_take_over_reads_the_ground_again_and_spills_what_left_it() {
        let (mut world, _heights) = flat(Some("asphalt"));
        let (mut layer, heights) = layer_of(&mut world);
        pour(&mut layer, &world, &heights, [20.0, 0.0], 0.16);
        pour(&mut layer, &world, &heights, [2.0, 0.0], 0.16);
        // A pond appears over the first cell.
        pond(&mut world, [20.0, 0.0], 8.0, 0.1);
        let field = world.terrain.as_ref().unwrap().build().unwrap();
        let waters = areas(&world);
        layer.take_over(&mut world, Some(&field), &waters, true, &[], None);
        assert_eq!(layer.depth_at(20.0, 0.0), 0.0, "under the pond: spilled");
        assert!((layer.ledger().spilled_m3 - 0.16).abs() < 1e-12);
        assert_eq!(layer.len(), 1);
        // A pour written on the incoming document is given to the layer and forgotten.
        world.runoff = Some(Kept {
            cells: vec![RunoffCell {
                cell: [1, 0],
                depth_m: 0.1,
                wetness: 0.2,
            }],
            ..Kept::default()
        });
        let waters = areas(&world);
        layer.take_over(&mut world, Some(&field), &waters, false, &[], None);
        assert!(world.runoff.as_ref().unwrap().cells.is_empty());
        assert!((layer.depth_at(6.0, 0.0) - 0.1).abs() < 1e-12);
        assert_eq!(layer.wetness_at(6.0, 0.0), 0.2);
        assert!((layer.ledger().given_m3 - 0.32 - 0.1 * 16.0).abs() < 1e-9);
    }

    /// The four cells round the cell `[0, 0]`, west, east, north and south.
    const SIDES: [[f64; 2]; 4] = [[-2.0, 2.0], [6.0, 2.0], [2.0, -2.0], [2.0, 6.0]];

    #[test]
    fn a_cell_on_level_ground_gives_alike_to_its_four_sides() {
        let (mut world, _heights) = flat(Some("asphalt"));
        never_drying(&mut world);
        let (mut layer, heights) = layer_of(&mut world);
        pour(&mut layer, &world, &heights, [2.0, 2.0], 1.0);
        run(&mut layer, &world, &heights, 1);
        // The same water over the same ground on every side: the same transfer, to the bit.
        let got: Vec<f64> = SIDES.iter().map(|[x, z]| layer.depth_at(*x, *z)).collect();
        assert!(got[0] > 0.0, "{got:?}");
        for d in &got[1..] {
            assert_eq!(d.to_bits(), got[0].to_bits(), "alike: {got:?}");
        }
        assert_eq!(layer.len(), 5, "the cell and its four sides");
        assert!((layer.on_grid_m3() - 1.0).abs() < 1e-12);
        assert!(leak(&layer) < 1e-12);
        assert_eq!(layer.work().edges, 4);
        assert_eq!(layer.work().fluxes, 4);
    }

    #[test]
    fn a_deep_puddle_on_a_pillar_gives_no_more_than_it_holds_alike_on_every_side() {
        // The sample under the centre of the cell `[0, 0]` stands a metre over level ground:
        // a pillar of one cell.
        let (mut world, _heights) = site(64.0, 2.0, Some("asphalt"), |x, z| {
            if x == 2.0 && z == 2.0 { 1.0 } else { 0.0 }
        });
        never_drying(&mut world);
        let (mut layer, heights) = layer_of(&mut world);
        // 3 m of water on the pillar, over ground a metre lower on every side: the law would
        // carry more over its four faces, uncapped, than the cell holds.
        pour(&mut layer, &world, &heights, [2.0, 2.0], 48.0);
        assert_eq!(layer.depth_at(2.0, 2.0), 3.0);
        run(&mut layer, &world, &heights, 1);
        // It gives what it holds, and no more: its share to each side, alike.
        assert!(
            layer.depth_at(2.0, 2.0) <= 1e-12,
            "the pillar still holds {}",
            layer.depth_at(2.0, 2.0)
        );
        let got: Vec<f64> = SIDES
            .iter()
            .map(|[x, z]| layer.depth_at(*x, *z) * layer.area)
            .collect();
        for v in &got {
            assert!(
                (v - 12.0).abs() < 1e-9,
                "a fourth of 48 m3 to a side: {got:?}"
            );
        }
        // The pillar's cell is left with nothing but the rounding of the shares, and a cell
        // left with nothing leaves the layer.
        assert!(layer.len() == 4 || layer.len() == 5, "{}", layer.len());
        assert!((layer.on_grid_m3() - 48.0).abs() < 1e-9);
        assert!(leak(&layer) < 1e-12);
    }

    #[test]
    fn a_step_moves_the_water_one_cell() {
        let (mut world, _heights) = slope();
        never_drying(&mut world);
        let (mut layer, heights) = layer_of(&mut world);
        // 2 m of water on the cell `[-7, -1]`, a cell in from the high edge: deep enough to
        // give on in its first step, with its four neighbours on the terrain.
        pour(&mut layer, &world, &heights, [-26.0, -2.0], 32.0);
        run(&mut layer, &world, &heights, 1);
        // What a cell receives in a step is not given on in that step: the water stands on
        // the cell and on the four round it, on all of them (it stands above the higher
        // ground west of it too), and on nothing further down the slope.
        let wet: Vec<[i64; 2]> = layer.read().map(|read| read.cell).collect();
        assert_eq!(
            wet,
            vec![[-8, -1], [-7, -2], [-7, -1], [-7, 0], [-6, -1]],
            "one step, one cell"
        );
        assert_eq!(layer.depth_at(-18.0, -2.0), 0.0, "two cells east");
        assert!((layer.on_grid_m3() - 32.0).abs() < 1e-9);
        assert_eq!(layer.ledger().spilled_m3, 0.0);
        assert!(leak(&layer) < 1e-12);
    }
}
