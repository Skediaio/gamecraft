//! Streaming: which cells of a project's grid a host keeps resident around the viewer
//! (`docs/design/streaming.md`; step 1, 2026-12-10). The simulation stays authoritative over
//! the whole document: a replay must hash the same wherever a viewer stands. What a host keeps
//! *drawn and resident* is another matter, and that is decided here, beside the cells it
//! names. The renderer keeps the entities, plants and terrain chunks of the resident cells
//! uploaded and nothing of the others, and a host that loads a project's cells from their
//! files hands the same set to [`crate::Project::load_cells`] (step 2).
//!
//! - **The radius rule.** A cell enters when the nearest of its points on the ground is within
//!   [`StreamingSettings::radius_m`] of the view, and leaves only beyond
//!   `radius_m + band_m`. The band between is hysteresis: a cell at the edge of the view does
//!   not load and unload again and again while the viewer moves a little.
//! - **The order.** Cells enter nearest first; cells as near as each other enter by their
//!   coordinates (x, then z). The same view at the same place gives the same order, on every
//!   run.
//! - **The budget.** A live frame brings in at most [`StreamingSettings::cells_per_frame`]
//!   cells, and until the bytes they upload reach [`StreamingSettings::budget_bytes`] (the
//!   vertex, index and texture bytes of what they add, counted by the host before anything is
//!   uploaded: [`Streamer::update_budgeted`]); one cell at the least, whatever it weighs. The
//!   others wait, nearest first, for the frames after. A picture is settled: every cell within
//!   the radius comes in at once.
//! - **Leaving is free.** Cells beyond the band go at once, whatever the budget: letting go
//!   costs nothing next to building.
//! - **A memory budget chooses the radius** ([`MemoryBudget`], step 2, 2026-12-11): a page has
//!   far less memory than a native host. With [`StreamingSettings::memory_bytes`] the radius in
//!   force is chosen at every update, the largest whole number of cells whose round is taken to
//!   hold at most the budget from what the host told of the cells ([`Streamer::held`]), and a
//!   live frame brings no cell in that would take the resident bytes past it.
//! - **The cells a camera's frustum meets** (2026-12-16): with
//!   [`StreamingSettings::frustum_far_m`] and a look ([`Streamer::look`]) the cells of the
//!   round ahead of the camera come in before those behind it, the cells the frustum meets
//!   beyond the radius come in after the round, within the same budgets, and a resident cell
//!   the frustum meets stays longer ([`crate::frustum`]). The round stays the floor. The
//!   frustum is a wedge on the ground for a camera that takes the horizon in its picture, and
//!   since 2026-12-21 the footprint of the picture for one that looks steeply down, over the
//!   lowest ground the host said of ([`Streamer::ground`]).
//! - **Before the first update** (no view yet) everything is resident: the whole world, as it
//!   always was.

use crate::ProjectError;
use crate::cells::{CELL_SIZE_MAX_M, CELL_SIZE_MIN_M, Cell, DEFAULT_CELL_SIZE_M, MAX_AREA_CELLS};
use crate::frustum::{Sight, ViewLook};
use std::collections::{BTreeMap, BTreeSet};

/// How far from the view a cell still enters, metres: twice the distance a model's own items
/// draw at the most, so a view on foot holds what it can make out.
pub const DEFAULT_RADIUS_M: f64 = 2_000.0;
/// Smallest radius, metres: a cell's smallest side.
pub const MIN_RADIUS_M: f64 = CELL_SIZE_MIN_M;
/// Largest radius, metres: the far plane of a view (a cell beyond it draws nothing anyway).
pub const MAX_RADIUS_M: f64 = 20_000.0;
/// How far beyond the radius a cell stays, metres: a tenth of the radius, more than a view
/// on foot covers in a second.
pub const DEFAULT_BAND_M: f64 = 200.0;
/// Smallest band, metres: none (every step over the radius loads or lets go).
pub const MIN_BAND_M: f64 = 0.0;
/// Largest band, metres.
pub const MAX_BAND_M: f64 = 2_000.0;
/// How many cells a live frame brings in at the most when the host says nothing.
pub const DEFAULT_CELLS_PER_FRAME: u32 = 16;
/// Fewest cells a frame brings in.
pub const MIN_CELLS_PER_FRAME: u32 = 1;
/// Most cells a frame brings in.
pub const MAX_CELLS_PER_FRAME: u32 = 4_096;
/// How many bytes a live frame uploads for the cells it brings in, when the host says
/// nothing: the vertex, index and texture bytes of what they add. About sixteen terrain
/// chunks, or a few models: what a frame of a native host spends without a stutter.
pub const DEFAULT_BUDGET_BYTES: u64 = 8 * 1024 * 1024;
/// Smallest budget, bytes: a frame still brings in one cell, whatever it weighs.
pub const MIN_BUDGET_BYTES: u64 = 1;
/// Largest budget, bytes: more than any frame uploads on any host (64 GiB).
pub const MAX_BUDGET_BYTES: u64 = 64 * 1024 * 1024 * 1024;
/// The most the resident cells may hold when a page learns nothing of its memory, bytes: what
/// a page takes whose browser says nothing of the device (`docs/design/streaming.md`, *The
/// browser*), as a device of 2 GiB does.
pub const DEFAULT_MEMORY_BYTES: u64 = 256 * 1024 * 1024;
/// Smallest memory budget, bytes: a view then holds its own cell, whatever it weighs.
pub const MIN_MEMORY_BYTES: u64 = 1;
/// Largest memory budget, bytes: a tebibyte, more than any host holds for a scene.
pub const MAX_MEMORY_BYTES: u64 = 1 << 40;
/// How far the cells a camera's frustum meets are wanted when the host turns that on and says
/// nothing more, metres: twice the default radius, about what a picture of a view on foot
/// still shows of the ground.
pub const DEFAULT_FRUSTUM_FAR_M: f64 = 4_000.0;
/// Shortest far distance of the frustum, metres: a cell's smallest side.
pub const MIN_FRUSTUM_FAR_M: f64 = CELL_SIZE_MIN_M;
/// Longest far distance of the frustum, metres: the far plane of a view, as the radius's.
pub const MAX_FRUSTUM_FAR_M: f64 = MAX_RADIUS_M;
/// What a cell the host never told of is taken to hold until one is, bytes: a cell of the
/// default side with its terrain at the finest ground (sixteen chunks of 318 KB) and the models
/// of a hamlet. Taken large, as a guess that is wrong safely: a page that guesses low loses
/// its device.
pub const DEFAULT_CELL_BYTES: u64 = 8 * 1024 * 1024;
/// The cells a memory budget remembers the bytes of; when it is full the farthest quarter from
/// the view is forgotten first.
pub const MAX_KNOWN_CELLS: usize = 4096;

/// What a host decides of streaming: its two radii, its budget in cells and in bytes, the side
/// of a cell, and the most the resident cells may hold. Checked by
/// [`StreamingSettings::check`] before a [`Streamer`] is made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StreamingSettings {
    /// A cell enters when its nearest point is this close to the view, metres.
    pub radius_m: f64,
    /// A resident cell leaves only beyond `radius_m + band_m`, metres.
    pub band_m: f64,
    /// The most cells a live frame brings in; the others wait for the frames after.
    pub cells_per_frame: u32,
    /// The most bytes a live frame uploads for the cells it brings in: the vertex, index and
    /// texture bytes of what they add, counted before they are uploaded, never timed. A
    /// frame brings cells in, nearest first, until the next would go over it; one cell at
    /// the least, whatever it weighs. A picture brings every cell in, whatever the bytes.
    pub budget_bytes: u64,
    /// The side of a cell on the ground, metres: a project's `cell_size_m`, from which its
    /// cells are loaded.
    pub cell_m: f64,
    /// The most the resident cells hold on the host, bytes: their parts and the terrain chunks
    /// they touch, counted, never timed. `None`: no budget, and `radius_m` is the radius. With
    /// one the radius in force is chosen at every update ([`MemoryBudget`]), the largest whole
    /// number of cells whose round is taken to hold at most this, and `radius_m` is the most it
    /// may be; a live frame brings no cell in that would take the resident bytes past it. Not
    /// used by a server, which draws nothing.
    pub memory_bytes: Option<u64>,
    /// How far the cells the camera's frustum meets are wanted, metres: the far distance the
    /// picture draws. `None`: the round of the radius alone, as before. With one, and once
    /// the host said where its camera looks ([`Streamer::look`]), the cells of the round that
    /// the frustum meets come in ahead of those behind the camera, the cells it meets beyond
    /// the radius, up to this distance, come in after the round, and a resident cell it meets
    /// stays until it is beyond this distance and the band or out of the wider wedge (or of
    /// the wider footprint, for a camera that looks steeply down). The
    /// round of the radius stays the floor: nothing of it waits for a cell beyond it. Not
    /// used by a server, which has no camera.
    pub frustum_far_m: Option<f64>,
}

impl Default for StreamingSettings {
    fn default() -> Self {
        StreamingSettings {
            radius_m: DEFAULT_RADIUS_M,
            band_m: DEFAULT_BAND_M,
            cells_per_frame: DEFAULT_CELLS_PER_FRAME,
            budget_bytes: DEFAULT_BUDGET_BYTES,
            cell_m: DEFAULT_CELL_SIZE_M,
            memory_bytes: None,
            frustum_far_m: None,
        }
    }
}

impl StreamingSettings {
    /// Whether the settings are whole and within their limits. The error names the parameter,
    /// the value and what to use instead. Together the radii and the cell side decide how many
    /// cells one update looks at (the square round the view of `radius_m + band_m`): at most
    /// [`MAX_AREA_CELLS`], so a view never walks a grid of millions.
    pub fn check(&self) -> Result<(), ProjectError> {
        let StreamingSettings {
            radius_m,
            band_m,
            cells_per_frame,
            budget_bytes,
            cell_m,
            memory_bytes,
            frustum_far_m,
        } = *self;
        if !radius_m.is_finite() || !(MIN_RADIUS_M..=MAX_RADIUS_M).contains(&radius_m) {
            return Err(ProjectError::new(format!(
                "`radius_m` {radius_m} is outside {MIN_RADIUS_M} to {MAX_RADIUS_M} metres; use \
                 for example {DEFAULT_RADIUS_M}"
            )));
        }
        if !band_m.is_finite() || !(MIN_BAND_M..=MAX_BAND_M).contains(&band_m) {
            return Err(ProjectError::new(format!(
                "`band_m` {band_m} is outside {MIN_BAND_M} to {MAX_BAND_M} metres; use for \
                 example {DEFAULT_BAND_M}"
            )));
        }
        if !(MIN_CELLS_PER_FRAME..=MAX_CELLS_PER_FRAME).contains(&cells_per_frame) {
            return Err(ProjectError::new(format!(
                "`cells_per_frame` {cells_per_frame} is outside {MIN_CELLS_PER_FRAME} to \
                 {MAX_CELLS_PER_FRAME}; use for example {DEFAULT_CELLS_PER_FRAME}"
            )));
        }
        if !(MIN_BUDGET_BYTES..=MAX_BUDGET_BYTES).contains(&budget_bytes) {
            return Err(ProjectError::new(format!(
                "`budget_bytes` {budget_bytes} is outside {MIN_BUDGET_BYTES} to {MAX_BUDGET_BYTES} \
                 bytes; use for example {DEFAULT_BUDGET_BYTES}"
            )));
        }
        if !cell_m.is_finite() || !(CELL_SIZE_MIN_M..=CELL_SIZE_MAX_M).contains(&cell_m) {
            return Err(ProjectError::new(format!(
                "`cell_m` {cell_m} is outside {CELL_SIZE_MIN_M} to {CELL_SIZE_MAX_M} metres; \
                 use for example {DEFAULT_CELL_SIZE_M}"
            )));
        }
        if let Some(memory) = memory_bytes
            && !(MIN_MEMORY_BYTES..=MAX_MEMORY_BYTES).contains(&memory)
        {
            return Err(ProjectError::new(format!(
                "`memory_bytes` {memory} is outside {MIN_MEMORY_BYTES} to {MAX_MEMORY_BYTES} \
                 bytes; use for example {DEFAULT_MEMORY_BYTES}, or leave it out"
            )));
        }
        if let Some(far) = frustum_far_m {
            if !far.is_finite() || !(MIN_FRUSTUM_FAR_M..=MAX_FRUSTUM_FAR_M).contains(&far) {
                return Err(ProjectError::new(format!(
                    "`frustum_far_m` {far} is outside {MIN_FRUSTUM_FAR_M} to \
                     {MAX_FRUSTUM_FAR_M} metres; use for example {DEFAULT_FRUSTUM_FAR_M}, or \
                     leave it out"
                )));
            }
            // The square an update looks at reaches the far distance too.
            let side = cells_a_side(far.max(radius_m) + band_m, cell_m);
            let looked = side.saturating_mul(side);
            if far > radius_m && looked > MAX_AREA_CELLS {
                let most = (f64::from(cells_a_side_cap()) - 1.0) * cell_m / 2.0 - band_m - 1.0;
                return Err(ProjectError::new(format!(
                    "`frustum_far_m` {far} with `band_m` {band_m} makes the streamer look at up \
                     to {looked} cells of {cell_m} m at once, over the {MAX_AREA_CELLS} it may; \
                     use at most {most} for `frustum_far_m`, or a larger `cell_m`"
                )));
            }
        }
        let side = cells_a_side(radius_m + band_m, cell_m);
        let looked = side.saturating_mul(side);
        if looked > MAX_AREA_CELLS {
            // The largest radius that stays within the cap with this band and cell: the
            // square's side is under `sqrt(MAX_AREA_CELLS)` cells, so the radius under
            // 255 cells a side at the most.
            let most = (f64::from(cells_a_side_cap()) - 1.0) * cell_m / 2.0 - band_m - 1.0;
            return Err(ProjectError::new(format!(
                "`radius_m` {radius_m} with `band_m` {band_m} makes the streamer look at up to \
                 {looked} cells of {cell_m} m at once, over the {MAX_AREA_CELLS} it may; use at \
                 most {most} for `radius_m`, or a larger `cell_m`"
            )));
        }
        Ok(())
    }
}

/// Most cells on a side of the square an update looks at ([`MAX_AREA_CELLS`] in all).
fn cells_a_side_cap() -> u32 {
    let cap = u32::try_from(MAX_AREA_CELLS).unwrap_or(u32::MAX);
    let mut side = 1_u32;
    while side.saturating_mul(side) <= cap {
        side = side.saturating_add(1);
    }
    side - 1
}

/// The most cells on a side of the square round a view that reaches `reach` metres, whatever
/// the view's place in its own cell.
fn cells_a_side(reach: f64, cell_m: f64) -> usize {
    if !reach.is_finite() || !cell_m.is_finite() || cell_m <= 0.0 {
        return usize::MAX;
    }
    (2.0 * reach / cell_m).floor() as usize + 2
}

/// What a host keeps resident around the viewer: the cells within the radius, by the rule of
/// this module. Made from checked settings ([`Streamer::new`]); nothing else changes them.
#[derive(Clone, Debug)]
pub struct Streamer {
    settings: StreamingSettings,
    /// Where the view stood at the last update; `None` before the first, when everything is
    /// resident.
    point: Option<[f64; 3]>,
    resident: BTreeSet<Cell>,
    /// The cells within the radius that wait for a frame's budget, nearest first.
    pending: Vec<Cell>,
    /// The radius chosen from a memory budget ([`StreamingSettings::memory_bytes`]).
    memory: Option<MemoryBudget>,
    /// Where the camera looks, as the host said last ([`Streamer::look`]).
    look: Option<ViewLook>,
    /// The height of the lowest ground, metres, as the host said last ([`Streamer::ground`]):
    /// what the footprint of a camera that looks steeply down is taken against.
    ground: Option<f64>,
}

impl Streamer {
    /// A streamer with `settings`, everything resident until the first [`Streamer::update`].
    /// The settings are checked first; the error names the parameter.
    pub fn new(settings: StreamingSettings) -> Result<Streamer, ProjectError> {
        settings.check()?;
        let memory = settings.memory_bytes.map(MemoryBudget::new).transpose()?;
        Ok(Streamer {
            settings,
            point: None,
            resident: BTreeSet::new(),
            pending: Vec::new(),
            memory,
            look: None,
            ground: None,
        })
    }

    /// Its settings.
    pub fn settings(&self) -> &StreamingSettings {
        &self.settings
    }

    /// Where the camera looks from now on (`None`: nowhere known, the round alone): used by
    /// the updates after, with [`StreamingSettings::frustum_far_m`]; nothing changes before
    /// one. Turning the camera at the same place changes which cells are wanted first, and
    /// which of those beyond the radius are wanted at all. A look that is not whole is
    /// refused, naming what is wrong, and the look before stays.
    pub fn look(&mut self, look: Option<ViewLook>) -> Result<(), ProjectError> {
        if let Some(look) = look.as_ref() {
            look.check()?;
        }
        self.look = look;
        Ok(())
    }

    /// Where the camera looks, as the host said last.
    pub fn looking(&self) -> Option<ViewLook> {
        self.look
    }

    /// The height of the lowest ground from now on, metres: what the footprint of a camera
    /// that looks steeply down is taken against ([`crate::frustum`]), as the scene's box says
    /// it or the terrain's lowest sample. `None`: not known, and such a camera keeps its
    /// wedge, or its round alone. A height that is not a number is refused, naming it, and
    /// the one before stays. Used by the updates after, with
    /// [`StreamingSettings::frustum_far_m`]; nothing changes before one.
    pub fn ground(&mut self, lowest_y: Option<f64>) -> Result<(), ProjectError> {
        if let Some(y) = lowest_y
            && !y.is_finite()
        {
            return Err(ProjectError::new(format!(
                "`ground` {y} is not a height; give the height of the lowest ground in metres, \
                 for example 0, or leave it out"
            )));
        }
        self.ground = lowest_y;
        Ok(())
    }

    /// The height of the lowest ground, as the host said last.
    pub fn lowest_ground(&self) -> Option<f64> {
        self.ground
    }

    /// What the frustum covers of the ground and its far distance, when the settings ask for
    /// the frustum and the host said where the camera looks: the wedge of a look that takes
    /// the horizon, or the footprint of one that looks steeply down over the ground said.
    fn sight(&self) -> Option<(Sight, f64)> {
        let far = self.settings.frustum_far_m?;
        let look = self.look.as_ref()?;
        let point = self.point.unwrap_or([0.0; 3]);
        let sight = Sight::of(look, point, self.ground, far, self.settings.band_m)?;
        Some((sight, far))
    }

    /// What the frustum adds to the round, for a report; `None` while the settings do not
    /// ask for it.
    pub fn frustum_report(&self) -> Option<FrustumReport> {
        let far_m = self.settings.frustum_far_m?;
        let sight = self.sight().map(|(sight, _)| sight);
        let (mut met, mut beyond) = (0_usize, 0_usize);
        if let (Some(sight), Some(point)) = (sight.as_ref(), self.point) {
            let cell_m = self.settings.cell_m;
            let radius_m = self.radius_m();
            let leave = radius_m + self.settings.band_m;
            let keep = far_m + self.settings.band_m;
            for cell in &self.resident {
                if sight.kept(*cell, cell_m, point, keep) {
                    met += 1;
                    if nearest_sq(*cell, cell_m, point) > leave * leave {
                        beyond += 1;
                    }
                }
            }
        }
        // The footprint's corners, from the view's point on the ground to metres of the world.
        let footprint = match (sight.as_ref().and_then(Sight::corners), self.point) {
            (Some(corners), Some([x, _, z])) => {
                Some(corners.iter().map(|[cx, cz]| [cx + x, cz + z]).collect())
            }
            _ => None,
        };
        Some(FrustumReport {
            far_m,
            heading: self.look.as_ref().and_then(ViewLook::heading),
            half_deg: match sight.as_ref() {
                Some(Sight::Wedge(wedge)) => Some(wedge.half_deg),
                _ => None,
            },
            form: sight.as_ref().map(Sight::form),
            footprint,
            resident_met: met,
            resident_beyond: beyond,
        })
    }

    /// The radius in force, metres: the settings' [`StreamingSettings::radius_m`], or with a
    /// memory budget the largest that fits it at the last view ([`Streamer::memory_budget`]).
    pub fn radius_m(&self) -> f64 {
        self.memory
            .as_ref()
            .and_then(MemoryBudget::choice)
            .map_or(self.settings.radius_m, |choice| choice.radius_m)
    }

    /// The memory budget that chooses the radius, when the settings give one.
    pub fn memory_budget(&self) -> Option<&MemoryBudget> {
        self.memory.as_ref()
    }

    /// The memory budget that chooses the radius, to tell it what a cell holds
    /// ([`Streamer::held`] does the same), when the settings give one.
    pub fn memory_budget_mut(&mut self) -> Option<&mut MemoryBudget> {
        self.memory.as_mut()
    }

    /// What the streamer keeps and waits for, for a host's report ([`StreamingReport`]) before
    /// the host fills in what its scene holds: the entities and chunks kept and left out, what
    /// the resident cells hold on it and the cost of the last change are 0 or `None` here.
    pub fn report(&self) -> StreamingReport {
        StreamingReport {
            settings: self.settings,
            point: self.point,
            resident: self.resident.iter().copied().collect(),
            pending: self.pending.to_vec(),
            entities: 0,
            entities_left_out: 0,
            chunks: 0,
            chunks_left_out: 0,
            radius_m: self.radius_m(),
            resident_bytes: 0,
            memory: self.memory_report(),
            frustum: self.frustum_report(),
            last_change: None,
        }
    }

    /// What the budget knows, for a report; `None` without a budget.
    pub fn memory_report(&self) -> Option<MemoryReport> {
        self.memory.as_ref().map(MemoryBudget::report)
    }

    /// Tells the memory budget that `cell` holds `bytes` on the host: what a renderer counts
    /// of the part it built for the cell and the terrain chunks the cell brought. A cell is
    /// taken to hold what it was told last; a cell never told of holds the largest told of
    /// ([`MemoryBudget`]). Does nothing without a budget.
    pub fn held(&mut self, cell: Cell, bytes: u64) {
        if let Some(memory) = self.memory.as_mut() {
            memory.told(cell, bytes);
        }
    }

    /// Where the view stood at the last update; `None` before the first.
    pub fn point(&self) -> Option<[f64; 3]> {
        self.point
    }

    /// Whether a view was given yet ([`Streamer::update`]). Before one everything is
    /// resident: [`Streamer::contains`] is true everywhere and [`Streamer::resident`] is empty.
    pub fn is_placed(&self) -> bool {
        self.point.is_some()
    }

    /// The resident cells, in order (x, then z). Empty before the first update, when the whole
    /// world is resident; that set is for a host that loads cells, which then loads none.
    pub fn resident(&self) -> &BTreeSet<Cell> {
        &self.resident
    }

    /// The cells within the radius that wait for a frame's budget, nearest first; with a
    /// frustum, in its order, and after them the cells it meets beyond the radius that wait
    /// for a frame's budget or for room in the memory budget.
    pub fn pending(&self) -> &[Cell] {
        &self.pending
    }

    /// Whether the place `(x, z)` on the ground stands in a resident cell. A number that is
    /// not finite counts as 0, as a cell file's index does. Before the first update: true.
    pub fn contains(&self, x: f64, z: f64) -> bool {
        match self.point {
            None => true,
            Some(_) => self
                .resident
                .contains(&Cell::of(x, z, self.settings.cell_m)),
        }
    }

    /// Whether a resident cell touches the rectangle from `min` to `max` on the ground
    /// (`[x, z]`, metres, corners in any order): a terrain chunk's square. Before the first
    /// update: true. Work is the smaller of the rectangle's cells and the resident cells.
    pub fn touches(&self, min: [f64; 2], max: [f64; 2]) -> bool {
        if self.point.is_none() {
            return true;
        }
        let size = self.settings.cell_m;
        let (x0, x1) = if min[0] <= max[0] {
            (min[0], max[0])
        } else {
            (max[0], min[0])
        };
        let (z0, z1) = if min[1] <= max[1] {
            (min[1], max[1])
        } else {
            (max[1], min[1])
        };
        let (a, b) = (Cell::of(x0, z0, size), Cell::of(x1, z1, size));
        let across = i64::from(b.x) - i64::from(a.x) + 1;
        let along = i64::from(b.z) - i64::from(a.z) + 1;
        if across.saturating_mul(along) <= self.resident.len() as i64 {
            for x in a.x..=b.x {
                for z in a.z..=b.z {
                    if self.resident.contains(&Cell { x, z }) {
                        return true;
                    }
                }
            }
            false
        } else {
            self.resident.iter().any(|cell| {
                let (lo_x, hi_x) = (f64::from(cell.x) * size, f64::from(cell.x + 1) * size);
                let (lo_z, hi_z) = (f64::from(cell.z) * size, f64::from(cell.z + 1) * size);
                lo_x <= x1 && x0 <= hi_x && lo_z <= z1 && z0 <= hi_z
            })
        }
    }

    /// Brings the cells within the radius in as a live frame does, by both budgets: at most
    /// `cells` of them, and until the bytes they upload reach `bytes`. What a cell would
    /// upload is `cost`'s to say, counted before anything is uploaded: a cell whose cost is
    /// [`CellCost::Unmeasured`] (it needs a file that is not read yet) comes in only as the
    /// frame's first cell. A frame brings one cell in at the least, whatever it weighs, so
    /// nothing starves. With a memory budget the frame brings no cell in that would take the
    /// bytes the resident cells hold past it, its first cell excepted; a frame that is already
    /// over brings nothing in until cells leave. What `cost` says of a cell is told to the
    /// budget, as what the cell holds. Otherwise as [`Streamer::update`]: cells beyond the
    /// band leave at once, the rest enter nearest first and the others wait in
    /// [`Streamer::pending`].
    pub fn update_budgeted(
        &mut self,
        point: [f64; 3],
        cells: u32,
        bytes: u64,
        cost: &mut dyn FnMut(Cell) -> CellCost,
    ) -> bool {
        self.admit(point, Some(cells), Some((bytes, cost)))
    }

    /// The view at `point` updates the resident set and says whether it changed. Cells beyond
    /// `radius_m + band_m` leave at once. Cells within `radius_m` that are not resident enter
    /// nearest first (as near as each other: by x, then z), at most `budget` of them
    /// (`None`: every one, for a picture, which is settled); the others wait in
    /// [`Streamer::pending`]. A point that is not a number changes nothing.
    pub fn update(&mut self, point: [f64; 3], budget: Option<u32>) -> bool {
        self.admit(point, budget, None)
    }

    /// The view at `point` brings in at once every cell within `near_m` of it that is not
    /// resident, and those only: the others wait for the budgets of the frames that follow, as
    /// after any [`Streamer::update`]. Says whether the set changed; when none was missing, nothing
    /// changes. For a host that holds the player until the cells round the start are there. A
    /// memory budget holds here too.
    pub fn update_near(&mut self, point: [f64; 3], near_m: f64) -> bool {
        if point.iter().any(|v| !v.is_finite()) || !near_m.is_finite() {
            return false;
        }
        let StreamingSettings {
            radius_m,
            band_m,
            cell_m,
            ..
        } = self.settings;
        let missing = within(point, near_m.min(radius_m), cell_m, band_m)
            .iter()
            .filter(|(cell, _)| !self.resident.contains(cell))
            .count();
        if missing == 0 {
            return false;
        }
        // The nearest first: a look would put the cells ahead of it before them.
        let look = self.look.take();
        let changed = self.update(point, Some(u32::try_from(missing).unwrap_or(u32::MAX)));
        self.look = look;
        changed
    }

    /// [`Streamer::update`] at `point`, and with `frame` a live frame's budget in bytes too
    /// ([`Streamer::update_budgeted`]): what each cell would upload, by the host's count.
    fn admit(
        &mut self,
        point: [f64; 3],
        budget: Option<u32>,
        frame: Option<(u64, &mut dyn FnMut(Cell) -> CellCost)>,
    ) -> bool {
        if point.iter().any(|v| !v.is_finite()) {
            return false;
        }
        self.point = Some(point);
        let StreamingSettings {
            radius_m: most_m,
            band_m,
            cell_m,
            ..
        } = self.settings;
        // With a memory budget the radius in force is the largest that fits it at this view;
        // it is chosen before anything leaves or comes in, as the settings' is fixed.
        let radius_m = match self.memory.as_mut() {
            Some(memory) => memory.choose(point, band_m, cell_m, most_m).radius_m,
            None => most_m,
        };
        let leave_sq = (radius_m + band_m) * (radius_m + band_m);
        // What the camera's frustum covers of the ground, when the settings ask for it and
        // the host said where the camera looks: the wedge of a look that takes the horizon,
        // the footprint of one that looks steeply down.
        let frustum = self.sight();
        // Leaving: beyond the band, whatever the budget; a cell the frustum meets only once
        // it is beyond the far distance and the band, or out of the wider wedge.
        let before: BTreeSet<Cell> = match frustum {
            Some(_) => self.resident.clone(),
            None => BTreeSet::new(),
        };
        let count_before = self.resident.len();
        self.resident.retain(|cell| {
            nearest_sq(*cell, cell_m, point) <= leave_sq
                || frustum
                    .as_ref()
                    .is_some_and(|(sight, far)| sight.kept(*cell, cell_m, point, far + band_m))
        });
        let mut left = count_before - self.resident.len();
        // Entering: every cell within the radius that is not resident, nearest first
        // (`within`, the list a host reads a project's cells by). With a frustum, those of
        // the round it meets first, then the rest of the round, then the cells it meets
        // beyond the radius: the round is the floor, and nothing of it waits for them.
        let wanted: Vec<(Cell, f64)> = match frustum.as_ref() {
            None => within(point, radius_m, cell_m, band_m),
            Some((sight, far)) => within_frustum(point, radius_m, cell_m, band_m, sight, *far),
        };
        // The floor comes before the frustum under a memory budget: when the cells of the
        // round that are not resident would not fit, the cells kept for the frustum's sake
        // alone (beyond the radius and the band) leave, farthest first, until they do.
        if let (Some(_), Some(memory), Some(limit)) = (
            frustum.as_ref(),
            self.memory.as_ref(),
            self.settings.memory_bytes,
        ) {
            let enter_sq = radius_m * radius_m;
            let missing = wanted
                .iter()
                .filter(|(cell, near)| *near <= enter_sq && !self.resident.contains(cell))
                .fold(0_u64, |sum, (cell, _)| {
                    sum.saturating_add(memory.holds(*cell))
                });
            let mut held = memory.resident_bytes(&self.resident);
            if missing > 0 && held.saturating_add(missing) > limit {
                let mut extra: Vec<(Cell, f64)> = self
                    .resident
                    .iter()
                    .map(|cell| (*cell, nearest_sq(*cell, cell_m, point)))
                    .filter(|(_, near)| *near > leave_sq)
                    .collect();
                extra.sort_by(|p, q| q.1.total_cmp(&p.1).then(q.0.cmp(&p.0)));
                for (cell, _) in extra {
                    if held.saturating_add(missing) <= limit {
                        break;
                    }
                    self.resident.remove(&cell);
                    held = held.saturating_sub(memory.holds(cell));
                }
            }
        }
        let wanted: Vec<(Cell, f64)> = wanted
            .into_iter()
            .filter(|(cell, _)| !self.resident.contains(cell))
            .collect();
        let count = u32::try_from(wanted.len()).unwrap_or(u32::MAX);
        let cap = usize::try_from(budget.unwrap_or(count).min(count)).unwrap_or(usize::MAX);
        let own = Cell::of(point[0], point[2], cell_m);
        // What a live frame may upload and what it says of its cells; a view that is not a
        // frame (a still, a new rule) has neither, and a memory budget takes each cell to hold
        // what it was told and one never told of the largest.
        let (frame_bytes, mut cost) = match frame {
            Some((bytes, cost)) => (Some(bytes), Some(cost)),
            None => (None, None),
        };
        let limit = self.settings.memory_bytes;
        let mut held = self
            .memory
            .as_ref()
            .map_or(0, |memory| memory.resident_bytes(&self.resident));
        let largest = self
            .memory
            .as_ref()
            .map_or(0, |memory| memory.largest_cell_bytes());
        // What was told of the cells looked at, kept until the loop is over: it changes what
        // an unknown cell is taken to hold, which the loop must not shift under itself.
        let mut told = Vec::new();
        let mut taken = 0_usize;
        let mut total = 0_u64;
        for &(cell, _) in wanted.iter().take(cap) {
            let is_own = cell == own;
            // Nearest first, one cell at the least whatever it weighs: each next cell comes in
            // while the bytes it uploads keep a live frame within its budget, and one whose
            // cost is not known only as a frame's first. With a memory budget the view's own
            // cell comes in while the set is within the budget, whatever it weighs, and the
            // others while what they are taken to add keeps it there.
            let measured = cost.as_deref_mut().map(|cost| cost(cell));
            let (bytes, taken_to_hold) = match measured {
                Some(CellCost::Unmeasured) if taken > 0 => break,
                // Not known before its files are read: it comes in as a frame's first, taken
                // to hold the largest told of, and the host tells what it holds once it is
                // built.
                Some(CellCost::Unmeasured) => {
                    if !is_own && limit.is_some_and(|limit| held > limit) {
                        break;
                    }
                    (None, largest)
                }
                Some(CellCost::Bytes(bytes)) => {
                    told.push((cell, bytes));
                    (Some(bytes), bytes)
                }
                None => (
                    None,
                    self.memory.as_ref().map_or(0, |memory| memory.holds(cell)),
                ),
            };
            if let Some(bytes) = bytes {
                if taken > 0
                    && frame_bytes.is_some_and(|budget| bytes > budget.saturating_sub(total))
                {
                    break;
                }
                total = total.saturating_add(bytes);
            }
            if !is_own && limit.is_some_and(|limit| taken_to_hold > limit.saturating_sub(held)) {
                break;
            }
            held = held.saturating_add(taken_to_hold);
            taken += 1;
        }
        let admitted = taken;
        if let Some(memory) = self.memory.as_mut() {
            for (cell, bytes) in told {
                memory.told(cell, bytes);
            }
        }
        // `wanted` names each cell once (`each_within`) and none that was resident when it was
        // filtered, and nothing became resident since: the cells of `later` wait in `pending`
        // and none of them is resident (a cell is one or the other, never both;
        // `a_cell_is_never_both_resident_and_pending`).
        let (now, later) = wanted.split_at(admitted);
        self.resident.extend(now.iter().map(|&(cell, _)| cell));
        self.pending = later.iter().map(|&(cell, _)| cell).collect();
        // With a frustum a cell may leave for the floor and come back in the same update:
        // what changed is the set, not the steps to it.
        if frustum.is_some() {
            left = usize::from(before != self.resident);
        }
        left > 0 || (frustum.is_none() && admitted > 0)
    }
}

/// The cells round several view points, by the rule of [`Streamer`]: a client's resident set
/// (`docs/design/streaming.md`, *A client's resident set*). A cell is resident from when the
/// nearest of its points on the ground is within [`StreamingSettings::radius_m`] of *any*
/// view, and leaves only beyond `radius_m + band_m` of *every* view. That is the hysteresis
/// of the network's relevancy on cells: an entity enters a client's relevant set within
/// `enter_m` of a view point and leaves beyond `leave_m` of all of them
/// (`docs/design/networking.md`, *Relevancy*), so the records of the cells and the entities
/// that move agree on what is round the view. With one view the set is [`Streamer`]'s, step
/// for step.
///
/// Nothing is drawn here, so the settings' frame budgets ([`StreamingSettings::cells_per_frame`],
/// [`StreamingSettings::budget_bytes`]) are not used: every cell of the round comes at once.
/// Nor can a memory budget be: nothing tells what a cell holds, so
/// [`StreamingSettings::memory_bytes`] is refused.
/// Before the first view nothing is placed: a seat that looked at nothing holds everything, as
/// a host that never says where it looks never streams.
#[derive(Clone, Debug)]
pub struct Residency {
    settings: StreamingSettings,
    resident: BTreeSet<Cell>,
    placed: bool,
    entered: Vec<Cell>,
    left: Vec<Cell>,
}

impl Residency {
    /// The residency of `settings`, placed nowhere; the settings are checked first and the
    /// error names the parameter.
    pub fn new(settings: StreamingSettings) -> Result<Residency, ProjectError> {
        settings.check()?;
        if let Some(bytes) = settings.memory_bytes {
            return Err(ProjectError::new(format!(
                "`memory_bytes` {bytes} is for a host that draws its cells and tells what they \
                 hold; a server's residency draws nothing and would send seats more than the \
                 budget allows: leave `memory_bytes` out and set `radius_m` to what a seat may \
                 hold, for example {}",
                settings.radius_m
            )));
        }
        if let Some(far) = settings.frustum_far_m {
            return Err(ProjectError::new(format!(
                "`frustum_far_m` {far} is for a host with a camera; a server's residency has \
                 none and keeps the round of every view: leave `frustum_far_m` out and set \
                 `radius_m` to what a seat may hold, for example {}",
                settings.radius_m
            )));
        }
        Ok(Residency {
            settings,
            resident: BTreeSet::new(),
            placed: false,
            entered: Vec::new(),
            left: Vec::new(),
        })
    }

    /// Its settings.
    pub fn settings(&self) -> &StreamingSettings {
        &self.settings
    }

    /// Whether a view was given yet ([`Residency::update`]). Before the first: nothing is
    /// resident and everything is held, as [`Streamer::is_placed`] means for a host.
    pub fn is_placed(&self) -> bool {
        self.placed
    }

    /// The resident cells, in order (x, then z). Empty before the first view.
    pub fn resident(&self) -> &BTreeSet<Cell> {
        &self.resident
    }

    /// The cells that came in at the last update, in order.
    pub fn entered(&self) -> &[Cell] {
        &self.entered
    }

    /// The cells that went at the last update, in order.
    pub fn left(&self) -> &[Cell] {
        &self.left
    }

    /// Whether `cell` is resident.
    pub fn contains(&self, cell: Cell) -> bool {
        self.resident.contains(&cell)
    }

    /// The views at the points `views` (on the ground; the height is not looked at) update
    /// the resident set and say whether it changed: the cells beyond the band of every view
    /// go, those within the radius of any view come. A point that is not a place is not a
    /// view; without one nothing changes and the cells of the last views hold. The first
    /// view places the residency.
    pub fn update(&mut self, views: &[[f64; 3]]) -> bool {
        self.entered.clear();
        self.left.clear();
        let placed: Vec<[f64; 3]> = views
            .iter()
            .copied()
            .filter(|view| view.iter().all(|v| v.is_finite()))
            .collect();
        if placed.is_empty() {
            return false;
        }
        let StreamingSettings {
            radius_m,
            band_m,
            cell_m,
            ..
        } = self.settings;
        let leave_sq = (radius_m + band_m) * (radius_m + band_m);
        // Leaving: beyond the band of every view, at once.
        self.resident.retain(|cell| {
            let stays = placed
                .iter()
                .any(|view| nearest_sq(*cell, cell_m, *view) <= leave_sq);
            if !stays {
                self.left.push(*cell);
            }
            stays
        });
        // Entering: every cell within the radius of a view (`within`, the list a host reads
        // a project's cells by), in the order of the set.
        for view in &placed {
            for (cell, _) in within(*view, radius_m, cell_m, band_m) {
                if self.resident.insert(cell) {
                    self.entered.push(cell);
                }
            }
        }
        self.entered.sort_unstable();
        self.placed = true;
        !self.entered.is_empty() || !self.left.is_empty()
    }
}

/// What a world's start view is found from ([`start_view`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartFrom {
    /// The player's character: the first character in id order, whom a window follows.
    Character,
    /// The camera the world names with a place of its own (`view.camera.position`).
    Camera,
}

impl StartFrom {
    /// `character` or `camera`, as a result says it.
    pub fn name(self) -> &'static str {
        match self {
            StartFrom::Character => "character",
            StartFrom::Camera => "camera",
        }
    }
}

/// Where a world's start view stands on the ground ([`start_view`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StartView {
    /// `[x, z]` in metres.
    pub at: [f64; 2],
    /// What it was found from.
    pub from: StartFrom,
}

/// Where the start view of `world` stands on the ground: where a window that opens the world
/// looks first, and so the place whose cells a host reads first
/// (`docs/design/streaming.md`, *A window opens at the world's start*). It is the player's
/// character, the first character in id order (whom a window follows unless told otherwise);
/// else the place of the camera the world names (`view.camera.position`); else nothing: the
/// document has no other start, and such a world is opened whole. A place that is not
/// finite is no place.
pub fn start_view(world: &gamecraft_world::World) -> Option<StartView> {
    let finite = |x: f64, z: f64, from| {
        (x.is_finite() && z.is_finite()).then_some(StartView { at: [x, z], from })
    };
    if let Some(player) = world.entities().find(|e| e.character().is_some()) {
        let [x, _, z] = player.position;
        if let Some(start) = finite(x, z, StartFrom::Character) {
            return Some(start);
        }
    }
    let [x, _, z] = world.view.camera.as_ref()?.position?;
    finite(x, z, StartFrom::Camera)
}

/// The cells within `radius_m` of the view at `point` on the ground, nearest first, and as
/// near as each other by x then z: the order a picture brings them in, and so the order a
/// host reads the files of a project's cells round a view (`Project::load_cells`;
/// `docs/design/streaming.md`, *Opening from the cells' files*). The same rule as
/// [`Streamer::update`] with no band: one rule for what is drawn and for what is read. A cell
/// of the round may have no file (the grid is infinite); that is the host's to see. The
/// radius, the view and the side of a cell are checked; the error names what is wrong and
/// what to use instead.
pub fn cells_round(point: [f64; 3], radius_m: f64, cell_m: f64) -> Result<Vec<Cell>, ProjectError> {
    if point.iter().any(|v| !v.is_finite()) {
        return Err(ProjectError::new(format!(
            "`near` {point:?} is not a place on the ground; give [x, y, z] in metres, finite \
             numbers (the height is not looked at)"
        )));
    }
    if !radius_m.is_finite() || !(MIN_RADIUS_M..=MAX_RADIUS_M).contains(&radius_m) {
        return Err(ProjectError::new(format!(
            "`radius_m` {radius_m} is outside {MIN_RADIUS_M} to {MAX_RADIUS_M} metres; use for \
             example {DEFAULT_RADIUS_M}"
        )));
    }
    if !cell_m.is_finite() || !(CELL_SIZE_MIN_M..=CELL_SIZE_MAX_M).contains(&cell_m) {
        return Err(ProjectError::new(format!(
            "the side of a cell is {cell_m} m; a cell is {CELL_SIZE_MIN_M} to \
             {CELL_SIZE_MAX_M} metres on a side ({DEFAULT_CELL_SIZE_M} is usual)"
        )));
    }
    // The square round the view of the radius, one cell beyond on every side (as `admit`).
    let side = cells_a_side(radius_m, cell_m).saturating_add(2);
    let looked = side.saturating_mul(side);
    if looked > MAX_AREA_CELLS {
        let most = (f64::from(cells_a_side_cap()) - 3.0) * cell_m / 2.0;
        return Err(ProjectError::new(format!(
            "`radius_m` {radius_m} with cells of {cell_m} m makes the round hold up to {looked} \
             cells, over the {MAX_AREA_CELLS} it may; use at most {most} for `radius_m`, or a \
             larger cell"
        )));
    }
    Ok(within(point, radius_m, cell_m, 0.0)
        .into_iter()
        .map(|(cell, _)| cell)
        .collect())
}

/// The cells of the grid that are within `radius_m` of the view at `point` (the nearest of
/// each cell's points on the ground), nearest first and as near as each other by x then z,
/// with the square of each one's distance. `band_m` widens the square that is looked at, as
/// the streamer's band does; it does not widen the radius itself.
fn within(point: [f64; 3], radius_m: f64, cell_m: f64, band_m: f64) -> Vec<(Cell, f64)> {
    let mut wanted: Vec<(Cell, f64)> = Vec::new();
    each_within(point, radius_m, cell_m, band_m, |cell, near| {
        wanted.push((cell, near));
    });
    wanted.sort_by(|p, q| p.1.total_cmp(&q.1).then(p.0.cmp(&q.0)));
    wanted
}

/// The cells wanted round the view at `point` with a camera's frustum (`sight`, to `far_m`):
/// the cells within `radius_m` that the frustum meets, nearest first; then the rest of the
/// round, nearest first; then the cells the frustum meets beyond the radius, up to `far_m`,
/// nearest first. As near as each other: by x, then z. Each with the square of the distance
/// to the nearest of its points, as [`within`] gives it.
fn within_frustum(
    point: [f64; 3],
    radius_m: f64,
    cell_m: f64,
    band_m: f64,
    sight: &Sight,
    far_m: f64,
) -> Vec<(Cell, f64)> {
    let enter_sq = radius_m * radius_m;
    let mut wanted: Vec<(u8, Cell, f64)> = Vec::new();
    each_within(point, radius_m.max(far_m), cell_m, band_m, |cell, near| {
        let met = sight.met(cell, cell_m, point, far_m);
        let round = near <= enter_sq;
        let class = match (round, met) {
            (true, true) => 0_u8,
            (true, false) => 1,
            (false, true) => 2,
            (false, false) => return,
        };
        wanted.push((class, cell, near));
    });
    wanted.sort_by(|p, q| p.0.cmp(&q.0).then(p.2.total_cmp(&q.2)).then(p.1.cmp(&q.1)));
    wanted
        .into_iter()
        .map(|(_, cell, near)| (cell, near))
        .collect()
}

/// Calls `found` for every cell of the grid within `radius_m` of the view at `point`, with the
/// square of its distance: the one enumeration the streamer's lists and a memory budget's
/// counts come from, so they cannot disagree on a cell.
fn each_within(
    point: [f64; 3],
    radius_m: f64,
    cell_m: f64,
    band_m: f64,
    mut found: impl FnMut(Cell, f64),
) {
    let enter_sq = radius_m * radius_m;
    let reach = radius_m + band_m;
    // One cell beyond the square of the reach on every side, so that a cell whose
    // nearest point is exactly the radius away is seen too.
    let (a, b) = (
        Cell::of(point[0] - reach, point[2] - reach, cell_m),
        Cell::of(point[0] + reach, point[2] + reach, cell_m),
    );
    let (a, b) = (
        Cell {
            x: a.x.saturating_sub(1),
            z: a.z.saturating_sub(1),
        },
        Cell {
            x: b.x.saturating_add(1),
            z: b.z.saturating_add(1),
        },
    );
    for x in a.x..=b.x {
        for z in a.z..=b.z {
            let cell = Cell { x, z };
            let near = nearest_sq(cell, cell_m, point);
            if near <= enter_sq {
                found(cell, near);
            }
        }
    }
}

/// The square of the distance from `(x, z)` to the nearest point of `cell` on the ground.
fn nearest_sq(cell: Cell, cell_m: f64, [x, _, z]: [f64; 3]) -> f64 {
    let (lo_x, hi_x) = (f64::from(cell.x) * cell_m, f64::from(cell.x + 1) * cell_m);
    let (lo_z, hi_z) = (f64::from(cell.z) * cell_m, f64::from(cell.z + 1) * cell_m);
    let dx = (lo_x - x).max(x - hi_x).max(0.0);
    let dz = (lo_z - z).max(z - hi_z).max(0.0);
    dx * dx + dz * dz
}

/// What a cell would upload as it comes in, for a frame's budget in bytes
/// ([`Streamer::update_budgeted`]): the host that keeps the scene counts it, before anything
/// is uploaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellCost {
    /// The bytes the cell uploads: the vertex, index and texture bytes of what it adds; 0 for
    /// a cell that adds nothing to upload.
    Bytes(u64),
    /// Not known before the cell's files are read (a model or an image that is not resident
    /// yet): the cell comes in only as a frame's first.
    Unmeasured,
}

/// A radius chosen from a memory budget (`docs/design/streaming.md`, *The browser*; step 2,
/// 2026-12-11): a page has far less memory than a native host, and takes the radius its
/// memory allows instead of the host's.
///
/// - **What a cell holds is the host's to tell** ([`MemoryBudget::told`]): a renderer counts
///   what the part it built for a cell holds on the GPU and the terrain chunks the cell brought.
///   A cell never told of is taken to hold the largest cell told of ([`DEFAULT_CELL_BYTES`]
///   before any): the guess that is wrong safely. At most [`MAX_KNOWN_CELLS`] cells are
///   remembered; when that is full the farthest quarter from the view is forgotten.
/// - **The radius in force is the largest that fits** ([`MemoryBudget::choose`]): a whole
///   number of cells up to the most the host allows (and that most itself, when it is not a
///   whole number), whose round, the cells within the radius and the band of the view (the set
///   a cell can be resident in at that view, by the hysteresis rule), is taken to hold at most
///   the budget, each cell by what it was told and the rest by the largest. The round is
///   counted cell by cell by the streamer's own rule (the `within` of this module), and the largest
///   radius is found by a search that halves the candidates: the round only grows with the
///   radius. When not one cell's round fits, one cell is the radius whatever it holds, and
///   the report says so ([`MemoryReport::fits`]).
/// - **Counted, never timed**: the same view with the same tells and the same budget chooses
///   the same radius on every run.
///
/// The streamer chooses at every update ([`Streamer::update`]), before anything leaves or
/// comes in; and a live frame brings no cell in that would take the resident bytes past the
/// budget, its first cell excepted ([`Streamer::update_budgeted`]).
#[derive(Clone, Debug)]
pub struct MemoryBudget {
    bytes: u64,
    /// What each cell the host told of holds, by cell.
    held: BTreeMap<Cell, u64>,
    /// The largest of the cells remembered; `None` before any, and [`DEFAULT_CELL_BYTES`] is
    /// taken then.
    largest: Option<u64>,
    /// The view of the last choice: what the forgotten cells are measured from.
    point: Option<[f64; 3]>,
    /// The choice at the last view.
    choice: Option<Choice>,
}

/// What a memory budget chose at a view: the radius in force, its round and whether the round
/// fits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Choice {
    /// The radius chosen, metres.
    pub radius_m: f64,
    /// The cells of its round: those within the radius and the band of the view.
    pub cells: usize,
    /// What the round is taken to hold, bytes.
    pub bytes: u64,
    /// Whether the round holds within the budget. False only when not even one cell's round
    /// does: the radius is then one cell, whatever it holds.
    pub fits: bool,
}

impl MemoryBudget {
    /// A budget of `bytes` for the resident cells; it is checked, and the error names the
    /// setting. Nothing is told yet: every cell is taken to hold [`DEFAULT_CELL_BYTES`].
    pub fn new(bytes: u64) -> Result<MemoryBudget, ProjectError> {
        if !(MIN_MEMORY_BYTES..=MAX_MEMORY_BYTES).contains(&bytes) {
            return Err(ProjectError::new(format!(
                "`memory_bytes` {bytes} is outside {MIN_MEMORY_BYTES} to {MAX_MEMORY_BYTES} \
                 bytes; use for example {DEFAULT_MEMORY_BYTES}, or leave it out"
            )));
        }
        Ok(MemoryBudget {
            bytes,
            held: BTreeMap::new(),
            largest: None,
            point: None,
            choice: None,
        })
    }

    /// The budget: the most the resident cells may hold.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Tells that `cell` holds `bytes` on the host. The largest told of is what a cell never
    /// told of is taken to hold from then on. Over [`MAX_KNOWN_CELLS`] cells the farthest
    /// quarter from the view is forgotten (the highest coordinates before any view).
    pub fn told(&mut self, cell: Cell, bytes: u64) {
        self.held.insert(cell, bytes);
        self.largest = Some(self.largest.map_or(bytes, |largest| largest.max(bytes)));
        if self.held.len() > MAX_KNOWN_CELLS {
            self.forget();
        }
    }

    /// Forgets the farthest cells until three quarters of [`MAX_KNOWN_CELLS`] are left.
    fn forget(&mut self) {
        let keep = MAX_KNOWN_CELLS - MAX_KNOWN_CELLS / 4;
        let mut far: Vec<(u64, Cell)> = self
            .held
            .keys()
            .map(|cell| {
                let distance = self
                    .point
                    .map_or(0, |p| nearest_sq(*cell, 1.0, p).to_bits());
                (distance, *cell)
            })
            .collect();
        // The farthest first; as far as each other, the higher x then z, so before any view
        // the highest coordinates go.
        far.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
        let gone = self.held.len().saturating_sub(keep);
        for (_, cell) in far.into_iter().take(gone) {
            self.held.remove(&cell);
        }
        self.largest = self.held.values().copied().max();
    }

    /// Remembers what `other` was told of the cells: a rule that starts where another ended,
    /// with a budget of its own, knows what that one knew.
    pub fn remember(&mut self, other: &MemoryBudget) {
        for (cell, bytes) in &other.held {
            self.told(*cell, *bytes);
        }
    }

    /// Whether the budget was told of `cell` and remembers it.
    pub fn is_known(&self, cell: Cell) -> bool {
        self.held.contains_key(&cell)
    }

    /// What `cell` is taken to hold: what it was told, or the largest told of.
    pub fn holds(&self, cell: Cell) -> u64 {
        self.held
            .get(&cell)
            .copied()
            .unwrap_or_else(|| self.largest_cell_bytes())
    }

    /// The largest a cell was told to hold ([`DEFAULT_CELL_BYTES`] before any).
    pub fn largest_cell_bytes(&self) -> u64 {
        self.largest.unwrap_or(DEFAULT_CELL_BYTES)
    }

    /// How many cells the budget remembers.
    pub fn known_cells(&self) -> usize {
        self.held.len()
    }

    /// What the cells of `resident` are taken to hold, counted.
    pub fn resident_bytes(&self, resident: &BTreeSet<Cell>) -> u64 {
        resident
            .iter()
            .fold(0_u64, |sum, cell| sum.saturating_add(self.holds(*cell)))
    }

    /// The round of `radius_m` at `point`: how many cells lie within the radius and the band
    /// of the view, and what they are taken to hold, each by what it was told and the rest by
    /// the largest.
    pub fn predict(
        &self,
        point: [f64; 3],
        radius_m: f64,
        band_m: f64,
        cell_m: f64,
    ) -> (usize, u64) {
        // The round by the streamer's own enumeration (`within`): every cell whose nearest
        // point is within the radius and the band of the view.
        let reach = radius_m + band_m;
        let mut cells = 0_usize;
        each_within(point, reach, cell_m, 0.0, |_, _| cells += 1);
        // The told cells among them: the map is the shorter list to walk.
        let reach_sq = reach * reach;
        let (mut told, mut told_cells) = (0_u64, 0_usize);
        for (cell, bytes) in &self.held {
            if nearest_sq(*cell, cell_m, point) <= reach_sq {
                told = told.saturating_add(*bytes);
                told_cells += 1;
            }
        }
        let rest = cells.saturating_sub(told_cells) as u64;
        (
            cells,
            told.saturating_add(rest.saturating_mul(self.largest_cell_bytes())),
        )
    }

    /// The choice at the last view; `None` before one.
    pub fn choice(&self) -> Option<Choice> {
        self.choice
    }

    /// What the budget knows and chose, for a report.
    pub fn report(&self) -> MemoryReport {
        let choice = self.choice.unwrap_or(Choice {
            radius_m: 0.0,
            cells: 0,
            bytes: 0,
            fits: true,
        });
        MemoryReport {
            bytes: self.bytes,
            radius_m: choice.radius_m,
            round_cells: choice.cells,
            round_bytes: choice.bytes,
            fits: choice.fits,
            largest_cell_bytes: self.largest_cell_bytes(),
            known_cells: self.held.len(),
        }
    }

    /// Chooses the radius in force for the view at `point`, with a band of `band_m` and cells
    /// of `cell_m` metres, at most `most_m`: the largest whole number of cells (and `most_m`
    /// itself when it is not one) whose round is taken to hold at most the budget
    /// ([`MemoryBudget::predict`]); when not one cell's round does, one cell, or `most_m`
    /// when that is below one cell, whatever it holds. The view is kept, as what forgotten
    /// cells are measured from.
    pub fn choose(&mut self, point: [f64; 3], band_m: f64, cell_m: f64, most_m: f64) -> Choice {
        self.point = Some(point);
        let whole = (most_m / cell_m).floor().max(0.0) as usize;
        let top_is_whole = whole as f64 * cell_m == most_m;
        let candidate = |index: usize| {
            if index < whole {
                (index + 1) as f64 * cell_m
            } else {
                most_m
            }
        };
        let count = whole.max(1) + usize::from(whole > 0 && !top_is_whole);
        let fits =
            |index: usize| self.predict(point, candidate(index), band_m, cell_m).1 <= self.bytes;
        // The last candidate that fits, by halving: a candidate's round contains every smaller
        // one's, so what does not fit is never followed by what does. None: the first.
        let (mut low, mut high) = (0_usize, count);
        if fits(0) {
            while high - low > 1 {
                let middle = low + (high - low) / 2;
                if fits(middle) {
                    low = middle;
                } else {
                    high = middle;
                }
            }
        }
        let radius_m = candidate(low);
        let (cells, bytes) = self.predict(point, radius_m, band_m, cell_m);
        let choice = Choice {
            radius_m,
            cells,
            bytes,
            fits: bytes <= self.bytes,
        };
        self.choice = Some(choice);
        choice
    }
}

/// What a memory budget knows and chose, for a host's report ([`StreamingReport::memory`]):
/// plain numbers, nothing of a document.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MemoryReport {
    /// The budget: the most the resident cells may hold, bytes.
    pub bytes: u64,
    /// The radius in force at the last view, metres; 0 before any view, as nothing was chosen
    /// yet and the settings' [`StreamingSettings::radius_m`] is.
    pub radius_m: f64,
    /// The cells of its round: those within the radius and the band of the view.
    pub round_cells: usize,
    /// What the round is taken to hold: each cell by what the host told of it, the rest by the
    /// largest told of.
    pub round_bytes: u64,
    /// Whether the round holds within the budget. False only when not even one cell's round
    /// does: the radius is then one cell, whatever it holds.
    pub fits: bool,
    /// The largest a cell was told to hold ([`DEFAULT_CELL_BYTES`] before any).
    pub largest_cell_bytes: u64,
    /// How many cells the budget remembers.
    pub known_cells: usize,
}

/// What the camera's frustum adds to the round, for a host's report
/// ([`StreamingReport::frustum`]): plain numbers, nothing of a document.
#[derive(Clone, Debug, PartialEq)]
pub struct FrustumReport {
    /// How far the cells the frustum meets are wanted, metres.
    pub far_m: f64,
    /// The look's direction on the ground, `[x, z]` of length 1; `None` while the host said
    /// no look, or one straight down or up.
    pub heading: Option<[f64; 2]>,
    /// Half the angle of the wedge of the ground a cell enters in, degrees: wider than half
    /// the field of view when the camera is pitched. `None` as `heading`, and for a footprint.
    pub half_deg: Option<f64>,
    /// Which form the frustum takes on the ground, as a host sees it: `"wedge"` for a look
    /// whose picture takes the horizon, `"footprint"` for one that looks steeply down over
    /// ground the host said of; `None` while the host said no look, or the look has no
    /// direction on the ground and no footprint either: the round alone is kept then.
    pub form: Option<&'static str>,
    /// The corners of the footprint, `[x, z]` in metres, in order round it; `None` for a
    /// wedge, and while nothing is taken.
    pub footprint: Option<Vec<[f64; 2]>>,
    /// The resident cells the frustum meets (in the wider wedge a cell stays in, to the far
    /// distance and the band).
    pub resident_met: usize,
    /// Those of them beyond the radius and the band: the cells that are resident for the
    /// frustum's sake alone.
    pub resident_beyond: usize,
}

/// What a renderer's streamer keeps, for a host and its commands (`view.streaming`): the
/// settings, where the view stands, the resident cells and those that wait, and what the last
/// build drew of the world and left out for the streamer's sake. Plain numbers and cells:
/// nothing of it is in a document or hashed.
#[derive(Clone, Debug, PartialEq)]
pub struct StreamingReport {
    /// The settings in force.
    pub settings: StreamingSettings,
    /// Where the view stood at the streamer's last update; `None` before the first.
    pub point: Option<[f64; 3]>,
    /// The resident cells, in order.
    pub resident: Vec<Cell>,
    /// The cells within the radius that wait for a frame's budget, nearest first.
    pub pending: Vec<Cell>,
    /// Entities of the resident cells the last build kept of the world: those that stand in a
    /// resident cell, drawn or not.
    pub entities: usize,
    /// Entities the last build left out: their cells are not resident (a cable's, or one of
    /// its ends').
    pub entities_left_out: usize,
    /// Terrain chunks the last build uploaded.
    pub chunks: usize,
    /// Terrain chunks the last build left out: no resident cell touches them.
    pub chunks_left_out: usize,
    /// The radius in force, metres: the settings' [`StreamingSettings::radius_m`], or with a
    /// memory budget the largest that fits it at the last view.
    pub radius_m: f64,
    /// What the resident cells hold on the host, counted by it: the bytes of their parts and of
    /// the terrain chunks they touch, as the last build left them. A host that keeps no scene
    /// says 0.
    pub resident_bytes: u64,
    /// What the memory budget knows and chose; `None` without one.
    pub memory: Option<MemoryReport>,
    /// What the camera's frustum adds to the round; `None` while the settings do not ask for
    /// it ([`StreamingSettings::frustum_far_m`]).
    pub frustum: Option<FrustumReport>,
    /// What the last change of the resident cells cost ([`StreamCost`]); `None` before any,
    /// and while nothing is streamed.
    pub last_change: Option<StreamCost>,
}

/// What a change of the resident cells cost the host that keeps the scene, counted and never
/// timed (`docs/design/streaming.md`): for `view.streaming`'s report, so an agent can read
/// what a frame spent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StreamCost {
    /// Cells the change brought in.
    pub cells_added: usize,
    /// Cells it let go (letting go uploads nothing).
    pub cells_dropped: usize,
    /// Bytes uploaded for the cells that came in: their terrain chunks, their entities'
    /// geometry and the files they first showed (vertex, index and texture bytes). This is
    /// what a live frame's [`StreamingSettings::budget_bytes`] bounds.
    pub cells_bytes: u64,
    /// Bytes uploaded for the rest of the scene over the same change, which follows from the
    /// cells that changed and is not bounded: the far levels of the cells whose content
    /// changed, the roads' chunks, the characters.
    pub scene_bytes: u64,
    /// Whether the cells came in by a live frame's budgets (in cells and in bytes), and not at
    /// once: a picture brings every cell in, and so does a whole build (the first, or one
    /// after the world itself changed).
    pub budgeted: bool,
}

impl StreamCost {
    /// All the change uploaded.
    pub fn bytes_uploaded(&self) -> u64 {
        self.cells_bytes.saturating_add(self.scene_bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_math::Portable;

    /// The start view is the first character in id order, else the camera the world names
    /// with a place, else nothing.
    #[test]
    fn the_start_view_is_the_player_then_the_worlds_camera_then_nothing() {
        use gamecraft_world::{Component, EntityDraft, World, WorldCamera};
        let mut world = World::new("Start", 1);
        assert_eq!(start_view(&world), None);
        // A camera without a place of its own is no start.
        world.view.camera = Some(WorldCamera::default());
        assert_eq!(start_view(&world), None);
        world.view.camera = Some(WorldCamera {
            position: Some([300.0, 40.0, -200.0]),
            ..WorldCamera::default()
        });
        assert_eq!(
            start_view(&world),
            Some(StartView {
                at: [300.0, -200.0],
                from: StartFrom::Camera
            })
        );
        // The player comes before the camera, and is the first character of several.
        for (name, x) in [("Crate", 5.0), ("First", 70.0), ("Second", -900.0)] {
            world
                .add_entity(EntityDraft {
                    name: name.into(),
                    position: [x, 2.0, 11.0],
                    components: if name == "Crate" {
                        Vec::new()
                    } else {
                        vec![Component::Character(Default::default())]
                    },
                    ..EntityDraft::default()
                })
                .unwrap();
        }
        let start = start_view(&world).unwrap();
        assert_eq!((start.at, start.from.name()), ([70.0, 11.0], "character"));
    }

    fn settings(radius_m: f64, band_m: f64, cell_m: f64) -> StreamingSettings {
        StreamingSettings {
            radius_m,
            band_m,
            cell_m,
            cells_per_frame: DEFAULT_CELLS_PER_FRAME,
            budget_bytes: DEFAULT_BUDGET_BYTES,
            memory_bytes: None,
            frustum_far_m: None,
        }
    }

    fn cell(x: i32, z: i32) -> Cell {
        Cell { x, z }
    }

    /// The distance from `(x, z)` to the nearest point of the cell of side `size` at
    /// `(cx, cz)`, by its own arithmetic: the oracle of the rule.
    fn near(cx: f64, cz: f64, size: f64, x: f64, z: f64) -> f64 {
        let dx = if x < cx * size {
            cx * size - x
        } else if x > (cx + 1.0) * size {
            x - (cx + 1.0) * size
        } else {
            0.0
        };
        let dz = if z < cz * size {
            cz * size - z
        } else if z > (cz + 1.0) * size {
            z - (cz + 1.0) * size
        } else {
            0.0
        };
        (dx * dx + dz * dz).sqrt()
    }

    /// Every cell of the block round `(x, z)` whose nearest point is within `reach`: the
    /// closed form of the resident set.
    fn within(reach: f64, size: f64, x: f64, z: f64) -> BTreeSet<Cell> {
        let mut out = BTreeSet::new();
        let span = (reach / size).ceil() as i32 + 1;
        let (x0, z0) = ((x / size).floor() as i32, (z / size).floor() as i32);
        for cx in x0 - span..=x0 + span {
            for cz in z0 - span..=z0 + span {
                if near(f64::from(cx), f64::from(cz), size, x, z) <= reach {
                    out.insert(cell(cx, cz));
                }
            }
        }
        out
    }

    fn settled(s: &mut Streamer, x: f64, z: f64) {
        s.update([x, 0.0, z], None);
    }

    /// The cells near a start come at once, the rest of the round by the frames' budgets, and
    /// a look ahead does not put others before them.
    #[test]
    fn the_cells_near_a_start_come_at_once_and_only_those() {
        let mut s = Streamer::new(StreamingSettings {
            frustum_far_m: Some(900.0),
            ..settings(600.0, 50.0, 100.0)
        })
        .unwrap();
        settled(&mut s, 0.0, 0.0);
        assert!(!s.update_near([20.0, 0.0, 0.0], 250.0), "all of them there");
        assert_eq!(s.point(), Some([0.0, 0.0, 0.0]), "nothing changed");
        s.look(look_along([1.0, 0.0, 0.0])).unwrap();
        assert!(s.update_near([5000.0, 0.0, 0.0], 250.0));
        assert_eq!(*s.resident(), within(250.0, 100.0, 5000.0, 0.0));
        assert!(!s.pending().is_empty(), "the rest waits");
        assert!(s.looking().is_some(), "the look is kept");
        assert!(!s.update_near([f64::NAN, 0.0, 0.0], 250.0));
        assert!(!s.update_near([0.0, 0.0, 0.0], f64::NAN));
    }

    #[test]
    fn before_the_first_update_everything_is_resident() {
        let mut s = Streamer::new(settings(300.0, 50.0, 100.0)).unwrap();
        assert!(!s.is_placed());
        assert!(s.resident().is_empty());
        assert!(s.contains(1e6, -1e6), "the whole world is resident");
        assert!(s.touches([-5e5, -5e5], [5e5, 5e5]));
        assert_eq!(s.point(), None);
        assert!(
            !s.update([f64::NAN, 0.0, 0.0], None),
            "not a place: nothing changes"
        );
        assert!(!s.is_placed());
    }

    #[test]
    fn the_resident_set_is_every_cell_within_the_radius() {
        // The eye at (250, 250), cells of 100 m: the closed form by the oracle above.
        let mut s = Streamer::new(settings(300.0, 50.0, 100.0)).unwrap();
        assert!(s.update([250.0, 5.0, 250.0], None));
        assert_eq!(s.resident(), &within(300.0, 100.0, 250.0, 250.0));
        assert_eq!(s.pending(), &[] as &[Cell], "settled: nothing waits");
        // By hand: the cells round the eye, one more out along each axis (250 m: the
        // cell (5, 2) spans x 500 to 600, the eye is at x 250), and diagonally (212 m);
        // 350 m and 381 m are beyond the radius.
        for c in [
            cell(2, 2),
            cell(1, 1),
            cell(0, 0),
            cell(-1, 2),
            cell(2, 5),
            cell(5, 2),
        ] {
            assert!(s.resident().contains(&c), "{c:?} is within 300 m");
        }
        assert!(
            !s.resident().contains(&cell(-2, 2)),
            "350 m is beyond the radius"
        );
        assert!(
            !s.resident().contains(&cell(0, 6)),
            "381 m is beyond the radius"
        );
        assert!(s.contains(250.0, 250.0));
        assert!(s.contains(10.0, 10.0));
        assert!(!s.contains(-150.0, 250.0));
        // An update at the same place changes nothing.
        assert!(!s.update([250.0, 5.0, 250.0], None));
    }

    #[test]
    fn a_cell_leaves_only_beyond_the_band() {
        let (size, x) = (100.0, 250.0);
        let mut s = Streamer::new(settings(300.0, 150.0, size)).unwrap();
        settled(&mut s, x, 250.0);
        let stays = cell(1, 5);
        let never = cell(-1, 5);
        assert!(
            near(1.0, 5.0, size, x, 250.0) <= 300.0,
            "within the radius at first"
        );
        assert!(
            near(-1.0, 5.0, size, x, 250.0) > 300.0,
            "beyond the radius at first"
        );
        assert!(s.resident().contains(&stays));
        assert!(!s.resident().contains(&never));
        // The eye walks 100 m away from both: 354 m and 430 m, both in the band (300 to 450).
        settled(&mut s, x, 150.0);
        for cz in [1.0, -1.0] {
            let d = near(cz, 5.0, size, x, 150.0);
            assert!(d > 300.0 && d <= 450.0, "in the band: {d}");
        }
        assert!(s.resident().contains(&stays), "in the band it stays");
        assert!(
            !s.resident().contains(&never),
            "a cell that was never within the radius does not enter in the band"
        );
        // 110 m on: 463 m, beyond the band: it goes.
        settled(&mut s, x, 40.0);
        assert!(near(1.0, 5.0, size, x, 40.0) > 450.0);
        assert!(!s.resident().contains(&stays), "beyond the band it leaves");
        // What is left is what was resident before and is still within the band: every
        // cell within the radius, and none beyond the band.
        let near_set = within(300.0, size, x, 40.0);
        let band_set = within(450.0, size, x, 40.0);
        assert!(
            near_set.is_subset(s.resident()),
            "every cell within the radius is resident"
        );
        assert!(
            s.resident().is_subset(&band_set),
            "no cell beyond the band is resident: {:?}",
            s.resident().difference(&band_set).collect::<Vec<_>>()
        );
    }

    #[test]
    fn the_resident_set_of_a_path_is_the_cells_within_the_radius() {
        // A walk along x with a step of 7 m across 30 cells, settled at every step. Without
        // a band the resident set at each place is the closed form, and it changes exactly
        // when the place crosses into cells that change it.
        let (radius, size) = (350.0, 100.0);
        let place = |step: i32| -> (f64, f64) {
            let x = -150.0 + 7.0 * f64::from(step);
            (x, 40.0 + 3.0 * (x / 500.0))
        };
        let mut s = Streamer::new(settings(radius, 0.0, size)).unwrap();
        for step in 0..=430 {
            let (x, z) = place(step);
            let changed = s.update([x, 1.7, z], None);
            let want = within(radius, size, x, z);
            assert_eq!(s.resident(), &want, "at step {step} ({x}, {z})");
            let before = within(radius, size, place(step - 1).0, place(step - 1).1);
            assert_eq!(changed, step == 0 || want != before);
        }
        // With a band the set keeps what it had: at each place every cell within the radius
        // is resident, and nothing beyond the band.
        let (band, mut previous) = (75.0, BTreeSet::new());
        let mut t = Streamer::new(settings(radius, band, size)).unwrap();
        for step in 0..=430 {
            let (x, z) = place(step);
            t.update([x, 1.7, z], None);
            let near_set = within(radius, size, x, z);
            let band_set = within(radius + band, size, x, z);
            assert!(
                near_set.is_subset(t.resident()),
                "step {step}: within the radius"
            );
            assert!(
                t.resident().is_subset(&band_set),
                "step {step}: nothing beyond the band"
            );
            // A cell that is still within the radius was resident the step before, or
            // entered now: it never left and came back while it stayed within.
            for c in near_set.intersection(&previous) {
                assert!(t.resident().contains(c), "step {step}: {c:?} stayed");
            }
            previous = t.resident().clone();
        }
    }

    #[test]
    fn a_cell_at_the_edge_does_not_flap() {
        // The eye sways 30 m to and fro across the radius of the cell (1, 5): at z = 220
        // the cell is 284 m away, at z = 190 it is 314 m. With a band of 50 m it comes in
        // once and stays; without one it goes and comes back at every step.
        let watched = cell(1, 5);
        let sway = |s: &mut Streamer| -> (usize, usize) {
            let (mut entered, mut left, mut was) = (0, 0, false);
            for step in 0..200 {
                let z = if step % 2 == 0 { 220.0 } else { 190.0 };
                s.update([250.0, 0.0, z], Some(10_000));
                let is = s.resident().contains(&watched);
                entered += usize::from(is && !was);
                left += usize::from(was && !is);
                was = is;
            }
            (entered, left)
        };
        assert!(near(1.0, 5.0, 100.0, 250.0, 220.0) <= 300.0);
        assert!(near(1.0, 5.0, 100.0, 250.0, 190.0) > 300.0);
        let mut s = Streamer::new(settings(300.0, 50.0, 100.0)).unwrap();
        assert_eq!(
            sway(&mut s),
            (1, 0),
            "with the band it enters once and stays"
        );
        let mut t = Streamer::new(settings(300.0, 0.0, 100.0)).unwrap();
        let (entered, left) = sway(&mut t);
        assert!(
            entered > 90 && left > 90,
            "without the band it flaps: {entered} in, {left} out"
        );
    }

    #[test]
    fn cells_enter_nearest_first_and_by_coordinate() {
        // A streamer with one cell a frame, placed at the middle of a cell: the four cells
        // off its sides are as near as each other (50 m) and enter by x, then z, then its
        // four corners (71 m).
        let mut s = Streamer::new(settings(100.0, 0.0, 100.0)).unwrap();
        assert!(s.update([50.0, 0.0, 50.0], Some(1)));
        assert_eq!(s.resident(), &BTreeSet::from([cell(0, 0)]));
        let sides = [cell(-1, 0), cell(0, -1), cell(0, 1), cell(1, 0)];
        assert_eq!(
            &s.pending()[..4],
            &sides[..],
            "the sides first, by x then z"
        );
        let mut order = vec![cell(0, 0)];
        loop {
            let before = s.resident().clone();
            if !s.update([50.0, 0.0, 50.0], Some(1)) {
                break;
            }
            let new: Vec<Cell> = s.resident().difference(&before).copied().collect();
            assert_eq!(new.len(), 1, "one cell a frame");
            order.extend(new);
        }
        assert_eq!(s.pending(), &[] as &[Cell]);
        assert_eq!(
            order,
            vec![
                cell(0, 0),
                cell(-1, 0),
                cell(0, -1),
                cell(0, 1),
                cell(1, 0),
                cell(-1, -1),
                cell(-1, 1),
                cell(1, -1),
                cell(1, 1),
            ],
            "the whole 3 by 3 block round the eye, nearest first"
        );
    }

    #[test]
    fn a_frame_admits_the_budget_and_the_rest_wait_nearest_first() {
        let mut s = Streamer::new(settings(2_000.0, 200.0, 512.0)).unwrap();
        assert!(s.update([0.0, 0.0, 0.0], Some(4)));
        assert_eq!(s.resident().len(), 4, "a frame's budget");
        let waiting = s.pending().len();
        assert!(waiting > 20, "{waiting} cells wait");
        let first: Vec<Cell> = s.pending().to_vec();
        // Nearer cells first: the square of each pending cell's distance never falls.
        let distance = |c: Cell| near(f64::from(c.x), f64::from(c.z), 512.0, 0.0, 0.0);
        assert!(first.windows(2).all(|w| distance(w[0]) <= distance(w[1])));
        assert!(first.iter().all(|c| distance(*c) <= 2_000.0));
        assert!(first.iter().all(|c| !s.resident().contains(c)));
        // Frame after frame the budget brings the rest in, in the order they waited.
        let mut frames = 1;
        let mut admitted = Vec::new();
        loop {
            let before = s.resident().clone();
            if !s.update([0.0, 0.0, 0.0], Some(4)) {
                break;
            }
            frames += 1;
            admitted.extend(
                s.resident()
                    .difference(&before)
                    .copied()
                    .collect::<Vec<_>>(),
            );
        }
        assert_eq!(s.pending(), &[] as &[Cell]);
        assert_eq!(admitted, first, "the waiting order is the entering order");
        assert_eq!(frames, 1 + first.len().div_ceil(4));
        assert_eq!(s.resident().len(), within(2_000.0, 512.0, 0.0, 0.0).len());
    }

    #[test]
    fn a_frame_admits_cells_until_their_bytes_reach_the_budget() {
        // The 3 by 3 block of 100 m cells round an eye at the middle of (0, 0): the cell it
        // stands in, the four off its sides (50 m) and the four corners (71 m). What each
        // would upload is the test's: 100 bytes for the middle, 60 for a side, 40 for a
        // corner. A frame of 200 bytes brings cells in until the next would go over it.
        let mut cost = |c: Cell| -> CellCost {
            CellCost::Bytes(match (c.x.abs() + c.z.abs(), c.x, c.z) {
                (0, _, _) => 100,
                (1, _, _) => 60,
                _ => 40,
            })
        };
        let mut s = Streamer::new(settings(100.0, 0.0, 100.0)).unwrap();
        assert!(s.update_budgeted([50.0, 0.0, 50.0], 16, 200, &mut cost));
        assert_eq!(s.resident(), &BTreeSet::from([cell(0, 0), cell(-1, 0)]));
        assert_eq!(
            s.pending()[..4],
            [cell(0, -1), cell(0, 1), cell(1, 0), cell(-1, -1)]
        );
        assert!(s.update_budgeted([50.0, 0.0, 50.0], 16, 200, &mut cost));
        assert_eq!(
            s.resident().len(),
            5,
            "60 + 60 + 60: the next (40) would make 220"
        );
        assert!(s.update_budgeted([50.0, 0.0, 50.0], 16, 200, &mut cost));
        assert_eq!(s.resident().len(), 9, "the four corners: 160");
        assert_eq!(s.pending(), &[] as &[Cell]);
        assert!(!s.update_budgeted([50.0, 0.0, 50.0], 16, 200, &mut cost));

        // A budget no cell fits in: one cell a frame, the nearest, so nothing starves.
        let mut t = Streamer::new(settings(100.0, 0.0, 100.0)).unwrap();
        let mut frames = Vec::new();
        while t.update_budgeted([50.0, 0.0, 50.0], 16, 50, &mut cost) {
            frames.push(t.resident().len());
        }
        assert_eq!(frames, [1, 2, 3, 4, 5, 6, 7, 8, 9], "one cell a frame");

        // The cells a frame may bring in hold too, whatever the bytes.
        let mut u = Streamer::new(settings(100.0, 0.0, 100.0)).unwrap();
        assert!(u.update_budgeted([50.0, 0.0, 50.0], 3, u64::MAX, &mut cost));
        assert_eq!(u.resident().len(), 3);
        assert!(u.update_budgeted([50.0, 0.0, 50.0], 3, u64::MAX, &mut cost));
        assert_eq!(u.resident().len(), 6);

        // Cells that upload nothing (a cell of shapes whose meshes are resident) cost 0:
        // a budget of one byte brings them all in.
        let mut v = Streamer::new(settings(100.0, 0.0, 100.0)).unwrap();
        assert!(v.update_budgeted([50.0, 0.0, 50.0], 16, 1, &mut |_| CellCost::Bytes(0)));
        assert_eq!(v.resident().len(), 9);
    }

    #[test]
    fn a_cell_whose_cost_is_not_known_enters_only_as_a_frames_first() {
        // The cell (1, 0) needs a file that is not read yet: its bytes are not known before
        // it comes in. It never holds the cells after it back for long: it waits as the nearest
        // until it is a frame's first cell, which comes in whatever it weighs.
        let mut cost = |c: Cell| -> CellCost {
            if c == cell(1, 0) {
                CellCost::Unmeasured
            } else {
                CellCost::Bytes(10)
            }
        };
        let mut s = Streamer::new(settings(100.0, 0.0, 100.0)).unwrap();
        assert!(s.update_budgeted([50.0, 0.0, 50.0], 16, 1_000, &mut cost));
        assert_eq!(
            s.resident(),
            &BTreeSet::from([cell(0, 0), cell(-1, 0), cell(0, -1), cell(0, 1)])
        );
        assert_eq!(
            s.pending()[0],
            cell(1, 0),
            "it is still the nearest that waits"
        );
        // A frame that finds it first brings it in, then the rest as the budget allows.
        assert!(s.update_budgeted([50.0, 0.0, 50.0], 16, 1_000, &mut cost));
        assert!(s.resident().contains(&cell(1, 0)));
        assert_eq!(s.resident().len(), 9);
        assert_eq!(s.pending(), &[] as &[Cell]);
        // The cells that leave go at once, whatever their cost or the budget.
        let mut far = |_: Cell| CellCost::Unmeasured;
        assert!(s.update_budgeted([1e6, 0.0, 1e6], 16, 1, &mut far));
        assert_eq!(s.resident().len(), 1, "the one cell a frame brings in");
        // The eye stands on a corner of four cells, as near as each other: the lowest x, then
        // the lowest z, comes first.
        assert_eq!(
            s.resident().first(),
            Some(&cell(9999, 9999)),
            "{:?}",
            s.resident()
        );
        assert!(s.pending().len() > 5);
        // A point that is not a number changes nothing.
        let before = s.resident().clone();
        assert!(!s.update_budgeted([f64::NAN, 0.0, 0.0], 16, 1, &mut far));
        assert_eq!(s.resident(), &before);
    }

    fn residency(radius_m: f64, band_m: f64, cell_m: f64) -> Residency {
        Residency::new(settings(radius_m, band_m, cell_m)).unwrap()
    }

    #[test]
    fn before_the_first_view_nothing_is_placed_and_a_view_that_is_not_a_place_changes_nothing() {
        let mut r = residency(300.0, 50.0, 100.0);
        assert!(
            !r.is_placed(),
            "a seat that looked at nothing holds everything"
        );
        assert!(r.resident().is_empty());
        assert!(!r.update(&[]), "no view: nothing changes");
        assert!(!r.is_placed());
        assert!(
            !r.update(&[[f64::NAN, 0.0, 0.0], [f64::INFINITY, 0.0, 0.0]]),
            "views that are not places change nothing"
        );
        assert!(!r.is_placed());
        assert_eq!(r.settings().cell_m, 100.0);
    }

    #[test]
    fn a_residency_of_one_view_is_the_streamer_s_resident_set_at_every_step_of_a_path() {
        // A walk along x with a step of 7 m across 30 cells, with a band: at each place the
        // cells round the one view are `Streamer`'s, step for step, and what came and went
        // is the difference from the step before.
        let (radius, band, size) = (350.0, 75.0, 100.0);
        let place = |step: i32| -> (f64, f64) {
            let x = -150.0 + 7.0 * f64::from(step);
            (x, 40.0 + 3.0 * (x / 500.0))
        };
        let mut s = Streamer::new(settings(radius, band, size)).unwrap();
        let mut r = residency(radius, band, size);
        let mut previous = BTreeSet::new();
        for step in 0..=430 {
            let (x, z) = place(step);
            s.update([x, 1.7, z], None);
            let changed = r.update(&[[x, 1.7, z]]);
            assert!(r.is_placed());
            assert_eq!(r.resident(), s.resident(), "at step {step} ({x}, {z})");
            let now = r.resident().clone();
            let entered: BTreeSet<Cell> = now.difference(&previous).copied().collect();
            let left: BTreeSet<Cell> = previous.difference(&now).copied().collect();
            assert_eq!(
                r.entered(),
                entered.iter().copied().collect::<Vec<_>>(),
                "step {step}"
            );
            assert_eq!(
                r.left(),
                left.iter().copied().collect::<Vec<_>>(),
                "step {step}"
            );
            assert_eq!(
                changed,
                !entered.is_empty() || !left.is_empty(),
                "step {step}"
            );
            assert!(
                now.iter().all(|c| r.contains(*c)) && !r.contains(cell(9_999, 9_999)),
                "step {step}"
            );
            previous = now;
        }
    }

    #[test]
    fn a_residency_of_two_views_holds_what_either_sees_and_leaves_only_beyond_both() {
        // Two views 700 m apart: a cell is resident within the radius of either, and stays
        // until it is beyond the band of both.
        let (radius, band, size) = (300.0, 50.0, 100.0);
        let (a, b) = ([250.0, 0.0, 250.0], [950.0, 0.0, 250.0]);
        let mut r = residency(radius, band, size);
        assert!(r.update(&[a, b]));
        let near_a = within(radius, size, a[0], a[2]);
        let near_b = within(radius, size, b[0], b[2]);
        let band_a = within(radius + band, size, a[0], a[2]);
        let band_b = within(radius + band, size, b[0], b[2]);
        assert!(
            near_a.union(&near_b).all(|c| r.contains(*c)),
            "within the radius of either"
        );
        assert!(
            r.resident()
                .iter()
                .all(|c| band_a.contains(c) || band_b.contains(c)),
            "beyond neither band"
        );
        assert_eq!(r.resident().len(), near_a.union(&near_b).count());
        assert_eq!(
            r.entered().len(),
            r.resident().len(),
            "all came at the first view"
        );
        assert!(r.left().is_empty());
        // The first view walks 700 m further east, away from the cells it saw: those beyond
        // the band of both leave, those of the second view stay.
        let far = [1_650.0, 0.0, 250.0];
        assert!(r.update(&[far, b]));
        let band_far = within(radius + band, size, far[0], far[2]);
        assert!(
            near_b.iter().all(|c| r.contains(*c)),
            "the second view's cells stay"
        );
        assert!(
            r.resident()
                .iter()
                .all(|c| band_far.contains(c) || band_b.contains(c)),
            "nothing beyond both bands: {:?}",
            r.resident()
                .iter()
                .filter(|c| !band_far.contains(c) && !band_b.contains(c))
                .count()
        );
        assert!(
            within(radius, size, far[0], far[2])
                .iter()
                .all(|c| r.contains(*c))
        );
        assert_eq!(
            r.left().len(),
            near_a
                .iter()
                .filter(|c| !band_far.contains(c) && !band_b.contains(c))
                .count()
        );
        // An update at the same views changes nothing, and says so.
        assert!(!r.update(&[far, b]));
        assert!(r.entered().is_empty() && r.left().is_empty());
        // A view that is not a place is no view: alone, it changes nothing, and the cells
        // of the last views hold.
        let before = r.resident().clone();
        assert!(!r.update(&[[f64::NAN; 3], [f64::INFINITY, 0.0, 0.0]]));
        assert_eq!(r.resident(), &before);
    }

    #[test]
    fn a_cell_at_an_edge_of_a_residency_does_not_flap() {
        // The view sways 30 m to and fro across the radius of the cell (1, 5): at z = 220
        // the cell is 284 m away, at z = 190 it is 314 m. With a band of 50 m it comes once
        // and stays; without one it goes and comes back at every step.
        let watched = cell(1, 5);
        let sway = |r: &mut Residency| -> (usize, usize) {
            let (mut entered, mut left, mut was) = (0, 0, false);
            for step in 0..200 {
                let z = if step % 2 == 0 { 220.0 } else { 190.0 };
                r.update(&[[250.0, 0.0, z]]);
                let is = r.contains(watched);
                entered += usize::from(is && !was);
                left += usize::from(was && !is);
                was = is;
            }
            (entered, left)
        };
        assert_eq!(
            sway(&mut residency(300.0, 50.0, 100.0)),
            (1, 0),
            "with the band"
        );
        let (entered, left) = sway(&mut residency(300.0, 0.0, 100.0));
        assert!(
            entered > 90 && left > 90,
            "without the band it flaps: {entered} in, {left} out"
        );
        assert!(
            Residency::new(settings(8.0, 50.0, 100.0)).is_err(),
            "the settings are checked"
        );
    }

    #[test]
    fn two_streamers_on_one_path_admit_the_same_cells_in_the_same_order() {
        let mut a = Streamer::new(StreamingSettings::default()).unwrap();
        let mut b = Streamer::new(StreamingSettings::default()).unwrap();
        let log = |s: &mut Streamer| -> Vec<Vec<Cell>> {
            let mut out = Vec::new();
            for step in 0..60 {
                let (x, z) = (
                    3_000.0 * f64::from((step * 7) % 13) / 13.0,
                    3_000.0 * f64::from((step * 5) % 11) / 11.0,
                );
                let before = s.resident().clone();
                s.update([x, 2.0, z], Some(3));
                out.push(s.resident().difference(&before).copied().collect());
            }
            out
        };
        let (la, lb) = (log(&mut a), log(&mut b));
        assert_eq!(la, lb);
        assert!(
            la.iter().flatten().count() > 30,
            "the path crossed many cells"
        );
        assert_eq!(a.resident(), b.resident());
    }

    #[test]
    fn a_far_view_leaves_every_cell_and_brings_in_the_new_ones() {
        let mut s = Streamer::new(settings(300.0, 50.0, 100.0)).unwrap();
        settled(&mut s, 0.0, 0.0);
        assert_eq!(s.resident().len(), within(300.0, 100.0, 0.0, 0.0).len());
        let old: Vec<Cell> = s.resident().iter().copied().collect();
        assert!(s.update([1e6, 0.0, 1e6], Some(2)));
        assert!(
            old.iter().all(|c| !s.resident.contains(c)),
            "the old cells all left"
        );
        assert_eq!(s.resident().len(), 2, "the budget holds after a jump");
        assert!(s.pending().len() > 10, "the rest waits");
        assert!(
            !s.touches([-100.0, -100.0], [100.0, 100.0]),
            "nothing of the old place"
        );
        assert!(s.touches([1e6 - 200.0, 1e6 - 200.0], [1e6 + 200.0, 1e6 + 200.0]));
    }

    #[test]
    fn touches_follows_the_resident_cells_whatever_the_side_of_the_rectangle() {
        let mut s = Streamer::new(settings(300.0, 50.0, 100.0)).unwrap();
        settled(&mut s, 250.0, 250.0);
        // A chunk of 128 m at the origin: the cells (0, 0) and (1, 1) are resident.
        assert!(s.touches([0.0, 0.0], [128.0, 128.0]));
        assert!(
            s.touches([128.0, 128.0], [0.0, 0.0]),
            "corners in any order"
        );
        // One far away: x from -600 to -472 is beyond the radius (the eye is at 250).
        assert!(!s.touches([-600.0, 250.0], [-472.0, 378.0]));
        // A rectangle so wide that the resident cells are the fewer to walk: the whole world.
        assert!(s.touches([-1e9, -1e9], [1e9, 1e9]));
        assert!(
            !s.touches([-1e9, 5e3], [1e9, 1e9]),
            "north of everything resident"
        );
    }

    #[test]
    fn bad_settings_are_refused_naming_the_parameter() {
        let ok = StreamingSettings::default();
        assert!(ok.check().is_ok());
        let message = |settings: StreamingSettings| settings.check().unwrap_err().to_string();
        let mut s = ok;
        s.radius_m = 8.0;
        assert_eq!(
            message(s),
            "`radius_m` 8 is outside 16 to 20000 metres; use for example 2000"
        );
        s.radius_m = f64::NAN;
        assert!(message(s).starts_with("`radius_m` NaN is outside 16 to 20000 metres"));
        s = ok;
        s.band_m = -1.0;
        assert!(
            message(s).starts_with("`band_m` -1 is outside 0 to 2000 metres; use for example 200")
        );
        s.band_m = 9_000.0;
        assert!(message(s).starts_with("`band_m` 9000 is outside 0 to 2000 metres"));
        s = ok;
        s.cells_per_frame = 0;
        assert!(
            message(s).starts_with("`cells_per_frame` 0 is outside 1 to 4096; use for example 16")
        );
        s = ok;
        s.cell_m = 15.0;
        assert!(
            message(s)
                .starts_with("`cell_m` 15 is outside 16 to 16384 metres; use for example 512")
        );
        s = ok;
        assert_eq!(s.budget_bytes, DEFAULT_BUDGET_BYTES);
        s.budget_bytes = 0;
        assert_eq!(
            message(s),
            "`budget_bytes` 0 is outside 1 to 68719476736 bytes; use for example 8388608"
        );
        s.budget_bytes = MAX_BUDGET_BYTES.saturating_add(1);
        assert!(
            message(s).starts_with("`budget_bytes` 68719476737 is outside 1 to 68719476736 bytes")
        );
        s.budget_bytes = MAX_BUDGET_BYTES;
        assert!(s.check().is_ok(), "the largest budget a frame may have");
        s = ok;
        assert_eq!(s.memory_bytes, None, "no budget unless one is given");
        s.memory_bytes = Some(0);
        assert_eq!(
            message(s),
            "`memory_bytes` 0 is outside 1 to 1099511627776 bytes; use for example 268435456, or \
             leave it out"
        );
        s.memory_bytes = Some(MAX_MEMORY_BYTES.saturating_add(1));
        assert!(
            message(s)
                .starts_with("`memory_bytes` 1099511627777 is outside 1 to 1099511627776 bytes")
        );
        s.memory_bytes = Some(MAX_MEMORY_BYTES);
        assert!(s.check().is_ok(), "the largest memory budget");
        assert!(MemoryBudget::new(0).is_err());
        assert!(MemoryBudget::new(MAX_MEMORY_BYTES.saturating_add(1)).is_err());
        // Together: a radius that makes the streamer look at more cells than it may.
        s = settings(2_000.0, 200.0, 16.0);
        let m = message(s);
        assert!(
            m.starts_with("`radius_m` 2000 with `band_m` 200 makes the streamer look at up to"),
            "{m}"
        );
        assert!(m.contains("over the 65536 it may"), "{m}");
        // The radius it names as the most is accepted.
        let most: f64 = m
            .split("use at most ")
            .nth(1)
            .and_then(|t| t.split(' ').next())
            .and_then(|v| v.parse().ok())
            .unwrap();
        s.radius_m = most;
        assert!(s.check().is_ok(), "{most}");
        s.radius_m += 2.0;
        assert!(s.check().is_err());
        // The default cell side and the largest radius fit; the largest band does not
        // shrink them below the cap either.
        assert!(
            settings(MAX_RADIUS_M, MAX_BAND_M, DEFAULT_CELL_SIZE_M)
                .check()
                .is_ok()
        );
        assert!(Streamer::new(settings(8.0, 0.0, 100.0)).is_err());
        let max = settings(MAX_RADIUS_M, MAX_BAND_M, CELL_SIZE_MAX_M);
        assert!(Streamer::new(max).is_ok());
    }

    #[test]
    fn the_square_round_a_view_counts_its_cells_whatever_its_place() {
        // At most `cells_a_side` cells on a side, for every offset of the view in its cell.
        for (reach, size) in [(2_200.0, 512.0), (350.0, 100.0), (50.0, 16.0)] {
            let side = cells_a_side(reach, size);
            for step in 0..100 {
                let x = f64::from(step) / 100.0 * size;
                let (a, b) = (
                    Cell::of(x - reach, 0.0, size),
                    Cell::of(x + reach, 0.0, size),
                );
                let count = (b.x - a.x + 1) as usize;
                assert!(count <= side, "{reach}/{size}: {count} > {side}");
            }
        }
        assert_eq!(cells_a_side(f64::NAN, 512.0), usize::MAX);
        assert!(cells_a_side_cap() * cells_a_side_cap() <= MAX_AREA_CELLS as u32);
    }

    /// A streamer whose radius is at most `radius_m`, chosen from a memory budget of
    /// `memory_bytes` (`docs/design/streaming.md`, *The browser*).
    fn budgeted(radius_m: f64, band_m: f64, cell_m: f64, memory_bytes: u64) -> Streamer {
        let mut s = settings(radius_m, band_m, cell_m);
        s.memory_bytes = Some(memory_bytes);
        Streamer::new(s).unwrap()
    }

    /// What each cell holds in the tests of the budget, by its coordinates: 1 KiB to 50 KiB, so
    /// that neighbours differ and nothing is symmetric.
    fn table(c: Cell) -> u64 {
        let v = (i64::from(c.x) * 7 + i64::from(c.z) * 13).rem_euclid(50);
        1_000 * (1 + v as u64)
    }

    /// The round of `radius` at `(x, z)`: its cells by the closed form, and their bytes by
    /// `table`.
    fn round_of_table(radius: f64, cell_m: f64, x: f64, z: f64) -> (usize, u64) {
        let round = within(radius, cell_m, x, z);
        let bytes = round.iter().copied().map(table).sum();
        (round.len(), bytes)
    }

    /// The largest radius that is a whole number of `cell_m` metres (or `most`, when it is not
    /// one) whose round at `(x, z)`, the cells within the radius and the band, holds at most
    /// `bytes` by `what`: the closed form of a budget's choice, the smallest candidate when
    /// nothing fits.
    fn largest_that_fits(
        bytes: u64,
        most: f64,
        cell_m: f64,
        band_m: f64,
        x: f64,
        z: f64,
        what: impl Fn(Cell) -> u64,
    ) -> f64 {
        let mut candidates: Vec<f64> = (1..)
            .map(|k| k as f64 * cell_m)
            .take_while(|r| *r <= most)
            .collect();
        if candidates.last().is_none_or(|r| *r != most) {
            candidates.push(most);
        }
        candidates
            .iter()
            .rev()
            .copied()
            .find(|r| {
                within(*r + band_m, cell_m, x, z)
                    .iter()
                    .copied()
                    .map(&what)
                    .sum::<u64>()
                    <= bytes
            })
            .unwrap_or(most.min(cell_m))
    }

    /// The cells a view that is not a frame makes resident at `(x, z)` with `radius`: those
    /// within the radius, nearest first as the streamer orders them, while they hold within
    /// `bytes`; the first whatever it holds.
    fn fitting_prefix(
        bytes: u64,
        radius: f64,
        cell_m: f64,
        x: f64,
        z: f64,
        what: impl Fn(Cell) -> u64,
    ) -> BTreeSet<Cell> {
        let mut order: Vec<(Cell, f64)> = within(radius, cell_m, x, z)
            .into_iter()
            .map(|cell| (cell, nearest_sq(cell, cell_m, [x, 0.0, z])))
            .collect();
        order.sort_by(|p, q| p.1.total_cmp(&q.1).then(p.0.cmp(&q.0)));
        let (mut held, mut out) = (0_u64, BTreeSet::new());
        for (cell, _) in order {
            if !out.is_empty() && what(cell) > bytes.saturating_sub(held) {
                break;
            }
            held = held.saturating_add(what(cell));
            out.insert(cell);
        }
        out
    }

    #[test]
    fn a_radius_is_chosen_from_the_budget_the_largest_whole_number_of_cells_that_fits() {
        // Every cell round each view was told beforehand, as a host that built them tells. The
        // radius in force is the largest whole number of 100 m cells (or the most, 2000) whose
        // round, the cells within the radius and the band, holds at most the budget by the
        // table; one cell more is over. A view makes the cells of the round resident when they
        // fit, and the nearest of them while they do, the rest waiting.
        let (most, size, band) = (2_000.0, 100.0, 50.0);
        for (x, z) in [
            (250.0, 250.0),
            (300.0, 300.0),
            (-1_050.0, 770.0),
            (0.0, 0.0),
        ] {
            for bytes in [300_000_u64, 2_000_000, 50_000_000] {
                let mut s = budgeted(most, band, size, bytes);
                let told = within(most + band + size, size, x, z);
                assert!(told.len() < MAX_KNOWN_CELLS);
                for cell in &told {
                    s.held(*cell, table(*cell));
                }
                assert!(s.update([x, 0.0, z], None));
                let want = largest_that_fits(bytes, most, size, band, x, z, table);
                assert_eq!(s.radius_m(), want, "at ({x}, {z}) with {bytes} bytes");
                let within_radius = within(want, size, x, z);
                let settled = fitting_prefix(bytes, want, size, x, z, table);
                assert_eq!(s.resident(), &settled, "the nearest cells that fit");
                let (cells, held) = round_of_table(want + band, size, x, z);
                if held <= bytes {
                    assert_eq!(
                        settled, within_radius,
                        "every cell within the radius in force is resident"
                    );
                    assert!(s.pending().is_empty());
                } else {
                    // The round, band included, is over the budget; the cells within the
                    // radius may still fit, and then all of them are resident.
                    assert!(settled.len() <= within_radius.len());
                }
                assert_eq!(
                    s.pending().len(),
                    within_radius.len() - settled.len(),
                    "the rest waits for room"
                );
                let report = s.memory_report().unwrap();
                assert_eq!(
                    (
                        report.radius_m,
                        report.round_cells,
                        report.round_bytes,
                        report.fits
                    ),
                    (want, cells, held, held <= bytes)
                );
                assert_eq!(
                    (report.bytes, report.known_cells, report.largest_cell_bytes),
                    (
                        bytes,
                        told.len(),
                        told.iter().copied().map(table).max().unwrap()
                    )
                );
                if want < most && want + size <= most {
                    assert!(
                        round_of_table(want + size + band, size, x, z).1 > bytes,
                        "one cell more is over the budget"
                    );
                }
            }
        }
    }

    #[test]
    fn the_resident_bytes_stay_within_the_budget_as_the_view_moves() {
        // A walk along x across 30 cells, a live frame at every step: four cells a frame, no
        // frame budget in bytes, and a count that says the table's bytes before each cell comes
        // in. At every step the resident cells hold within the budget, over it by the cell the
        // view stands in alone when that came in; a frame that is over brings nothing else in
        // until cells leave. Standing still, everything within the radius in force comes in and
        // the resident cells hold within the budget.
        let (most, size) = (2_000.0, 100.0);
        let budget = 500_000_u64;
        let mut s = budgeted(most, 0.0, size, budget);
        let place = |step: i32| -> (f64, f64) {
            let x = -150.0 + 7.0 * f64::from(step);
            (x, 40.0 + 3.0 * (x / 500.0))
        };
        let held_of = |cells: &BTreeSet<Cell>| cells.iter().copied().map(table).sum::<u64>();
        let mut widest = 0.0_f64;
        for step in 0..=430 {
            let (x, z) = place(step);
            let own = Cell::of(x, z, size);
            let before = s.resident().clone();
            s.update_budgeted([x, 1.7, z], 4, u64::MAX, &mut |c| CellCost::Bytes(table(c)));
            let after = s.resident();
            let came_own = !before.contains(&own) && after.contains(&own);
            let held = held_of(after);
            let room = if came_own {
                budget + table(own)
            } else {
                budget
            };
            widest = widest.max(s.radius_m());
            assert!(
                held <= room,
                "step {step} ({x}, {z}): {} resident cells hold {held}, over {room}: {:?}",
                after.len(),
                after
            );
            if !came_own {
                // Nothing else comes in while the set is over.
                let stayed = held_of(&before.intersection(after).copied().collect());
                assert!(
                    after.len() == before.len() || stayed <= budget,
                    "step {step}: a frame that is over brings nothing in"
                );
            }
        }
        assert!(widest < most, "the budget binds the radius: {widest}");
        let (x, z) = place(430);
        for _ in 0..50 {
            if !s.update_budgeted([x, 1.7, z], 4, u64::MAX, &mut |c| CellCost::Bytes(table(c))) {
                break;
            }
        }
        let after = s.resident().clone();
        assert!(
            s.pending().is_empty(),
            "everything within the radius came in"
        );
        assert!(within(s.radius_m(), size, x, z).is_subset(&after));
        assert!(held_of(&after) <= budget, "{} bytes", held_of(&after));
        assert!(s.memory_report().unwrap().fits);
    }

    #[test]
    fn along_a_walk_the_radius_in_force_is_the_largest_that_fits_what_the_streamer_was_told() {
        // The streamer is told of a cell when a frame counts it before it comes in. So at every
        // step the radius in force is the largest that fits the budget by what was told until
        // the step before, each cell by its bytes and the rest by the largest told (8 MiB
        // before any), at the step's own place: the test's own statement of the rule.
        let (most, size) = (700.0, 100.0);
        let budget = 800_000_u64;
        let mut s = budgeted(most, 50.0, size, budget);
        let mut asked: BTreeSet<Cell> = BTreeSet::new();
        let place = |step: i32| -> (f64, f64) {
            let x = -50.0 + 9.0 * f64::from(step);
            (x, 150.0 + 7.0 * (x / 300.0))
        };
        for step in 0..=120 {
            let (x, z) = place(step);
            let largest = asked
                .iter()
                .copied()
                .map(table)
                .max()
                .unwrap_or(DEFAULT_CELL_BYTES);
            let known = asked.clone();
            let want = largest_that_fits(budget, most, size, 50.0, x, z, |c| {
                if known.contains(&c) {
                    table(c)
                } else {
                    largest
                }
            });
            s.update_budgeted([x, 1.7, z], 16, u64::MAX, &mut |c| {
                asked.insert(c);
                CellCost::Bytes(table(c))
            });
            assert_eq!(
                s.radius_m(),
                want,
                "step {step} ({x}, {z}) with {} cells told",
                known.len()
            );
        }
        assert!(asked.len() > 30, "{} cells were counted", asked.len());
        assert!(s.radius_m() < most, "the budget binds the radius");
    }

    #[test]
    fn two_streamers_with_one_budget_choose_the_same_radius_at_every_step_of_one_walk() {
        let walk = |s: &mut Streamer| {
            let mut radii = Vec::new();
            for step in 0..200 {
                let (x, z) = (
                    1_300.0 * f64::from((step * 7) % 13) / 13.0,
                    900.0 * f64::from((step * 5) % 11) / 11.0,
                );
                s.update_budgeted([x, 2.0, z], 3, 1 << 20, &mut |c| CellCost::Bytes(table(c)));
                radii.push(s.radius_m());
            }
            radii
        };
        let mut a = budgeted(2_000.0, 100.0, 100.0, 1_500_000);
        let mut b = budgeted(2_000.0, 100.0, 100.0, 1_500_000);
        let (ra, rb) = (walk(&mut a), walk(&mut b));
        assert_eq!(ra, rb);
        assert!(ra.iter().any(|r| *r < 2_000.0), "the budget binds");
        assert_eq!(a.resident(), b.resident());
    }

    #[test]
    fn a_view_that_is_not_a_frame_keeps_within_the_memory_budget_too() {
        // A still or a new rule counts nothing: every cell is taken to hold what it was told
        // and one never told of the largest. Before anything was told that is the default, as
        // much as the budget holds of one cell: the view's own cell, whatever it weighs.
        let mut s = budgeted(100.0, 0.0, 100.0, DEFAULT_CELL_BYTES);
        assert!(s.update([50.0, 0.0, 50.0], None));
        assert_eq!(s.radius_m(), 100.0);
        assert_eq!(s.resident(), &BTreeSet::from([cell(0, 0)]));
        assert_eq!(s.pending().len(), 8);
        // Told that each holds a sixth of the budget, the round of one cell (thirteen) does
        // not fit: within the radius (nine cells) the view's cell and the five nearest come in,
        // in the streamer's order, and the other three wait.
        for c in within(150.0, 100.0, 50.0, 50.0) {
            s.held(c, DEFAULT_CELL_BYTES / 6);
        }
        assert!(s.update([50.0, 0.0, 50.0], None));
        assert_eq!(s.radius_m(), 100.0);
        assert_eq!(s.resident().len(), 6);
        assert_eq!(s.pending().len(), 3);
        // In the streamer's order: nearest first, then by x and z.
        let wanted: Vec<Cell> = super::within([50.0, 0.0, 50.0], 100.0, 100.0, 0.0)
            .into_iter()
            .map(|(cell, _)| cell)
            .collect();
        assert_eq!(wanted.len(), 9);
        assert_eq!(s.pending(), &wanted[6..]);
        let nearest: BTreeSet<Cell> = wanted[..6].iter().copied().collect();
        assert_eq!(s.resident(), &nearest);
        assert!(s.memory_report().unwrap().round_bytes > DEFAULT_CELL_BYTES);
        assert!(!s.memory_report().unwrap().fits);
    }

    #[test]
    fn a_cell_never_told_of_holds_the_largest_told_and_the_own_cell_comes_in_whatever_it_holds() {
        // Nothing told: every cell is taken to hold 8 MiB, and a budget of half that holds no
        // round: the radius is one cell, the report says the round is over, and the frame's
        // first cell, the one the view stands in, comes in whatever it weighs; the others wait,
        // and keep waiting.
        let bytes = DEFAULT_CELL_BYTES / 2;
        let mut s = budgeted(2_000.0, 0.0, 100.0, bytes);
        let report = s.memory_report().unwrap();
        assert_eq!(
            (report.bytes, report.known_cells, report.largest_cell_bytes),
            (bytes, 0, DEFAULT_CELL_BYTES)
        );
        assert!(
            s.update_budgeted([50.0, 0.0, 50.0], 16, u64::MAX, &mut |_| CellCost::Bytes(
                5_000_000
            ))
        );
        assert_eq!(s.radius_m(), 100.0);
        let report = s.memory_report().unwrap();
        assert_eq!(
            (report.round_cells, report.round_bytes, report.fits),
            (9, 9 * DEFAULT_CELL_BYTES, false)
        );
        assert_eq!(s.resident(), &BTreeSet::from([cell(0, 0)]));
        assert_eq!(s.pending().len(), 8);
        // Told: the cell holds 5 MB, half again over the budget. The round is as it was taken
        // when the radius was chosen; the next view takes every cell to hold the largest told
        // of, and the set is over: nothing more comes in.
        assert_eq!(
            s.memory_report().unwrap().round_bytes,
            9 * DEFAULT_CELL_BYTES,
            "the round as it was taken when the radius was chosen"
        );
        assert_eq!(s.memory_report().unwrap().largest_cell_bytes, 5_000_000);
        assert!(
            !s.update_budgeted([50.0, 0.0, 50.0], 16, u64::MAX, &mut |_| CellCost::Bytes(
                5_000_000
            ))
        );
        assert_eq!(s.resident().len(), 1);
        assert_eq!(
            s.memory_report().unwrap().round_bytes,
            9 * 5_000_000,
            "every cell is taken to hold the largest told of"
        );

        // A budget that holds four of them: the frame brings the view's cell and three more
        // in, nearest first by x then z, as it counts them; the fifth would pass the budget
        // and waits, and keeps waiting.
        let mut t = budgeted(2_000.0, 0.0, 100.0, 20_000_000);
        assert!(
            t.update_budgeted([50.0, 0.0, 50.0], 16, u64::MAX, &mut |_| CellCost::Bytes(
                5_000_000
            ))
        );
        assert_eq!(
            t.resident(),
            &BTreeSet::from([cell(0, 0), cell(-1, 0), cell(0, -1), cell(0, 1)])
        );
        assert_eq!(t.pending()[0], cell(1, 0));
        assert!(
            !t.update_budgeted([50.0, 0.0, 50.0], 16, u64::MAX, &mut |_| CellCost::Bytes(
                5_000_000
            ))
        );
        assert_eq!(t.resident().len(), 4);
        assert_eq!(
            (t.radius_m(), t.memory_report().unwrap().fits),
            (100.0, false)
        );
        // The view moves on into the cell that waited: it is the view's own now, and comes in.
        assert!(
            t.update_budgeted([150.0, 0.0, 50.0], 16, u64::MAX, &mut |_| CellCost::Bytes(
                5_000_000
            ))
        );
        assert!(t.resident().contains(&cell(1, 0)));

        // A budget that holds the round of the most: the radius is the most.
        let mut u = budgeted(1_500.0, 0.0, 100.0, MAX_MEMORY_BYTES);
        assert!(
            u.update_budgeted([50.0, 0.0, 50.0], 16, u64::MAX, &mut |_| CellCost::Bytes(
                5_000_000
            ))
        );
        assert_eq!((u.radius_m(), u.resident().len()), (1_500.0, 16));
        assert_eq!(
            u.memory_report().unwrap().round_cells,
            within(1_500.0, 100.0, 50.0, 50.0).len()
        );
    }

    #[test]
    fn the_radius_in_force_never_passes_the_most_the_host_allows() {
        // A budget that holds anything: the radius is the most, a whole number of cells or the
        // most itself; below one cell, the most is the only candidate.
        let mut s = budgeted(2_000.0, 0.0, 512.0, MAX_MEMORY_BYTES);
        assert_eq!(s.radius_m(), 2_000.0, "before any view: the settings'");
        assert!(s.update([256.0, 0.0, 256.0], None));
        assert_eq!(s.radius_m(), 2_000.0);
        assert_eq!(
            s.resident().len(),
            within(2_000.0, 512.0, 256.0, 256.0).len()
        );
        for most in [1_536.0, 300.0, 16.0] {
            let mut s = budgeted(most, 0.0, 512.0, MAX_MEMORY_BYTES);
            s.update([256.0, 0.0, 256.0], None);
            assert_eq!(s.radius_m(), most, "the most is {most}");
            assert_eq!(s.resident(), &within(most, 512.0, 256.0, 256.0));
        }
    }

    #[test]
    fn what_was_told_of_a_cell_is_remembered_up_to_a_bound_the_farthest_first() {
        // A square of cells told from its edge inwards, more than the budget remembers: at
        // every full moment it forgets the farthest quarter, so what it keeps in the end is
        // the nearest cells, and never more than the bound. The largest follows what is kept.
        let mut m = MemoryBudget::new(MAX_MEMORY_BYTES).unwrap();
        assert_eq!(m.holds(cell(3, 4)), DEFAULT_CELL_BYTES);
        m.choose([0.5, 0.0, 0.5], 0.0, 1.0, 10.0);
        let mut told = Vec::new();
        for ring in (0..50).rev() {
            for x in -ring..=ring {
                told.push(cell(x, -ring));
                told.push(cell(x, ring));
            }
            for z in -ring + 1..ring {
                told.push(cell(-ring, z));
                told.push(cell(ring, z));
            }
        }
        assert!(told.len() > MAX_KNOWN_CELLS * 2, "{} told", told.len());
        for cell in &told {
            let ring = cell.x.unsigned_abs().max(cell.z.unsigned_abs());
            m.told(*cell, 1_000 + 10 * u64::from(ring));
            assert!(m.known_cells() <= MAX_KNOWN_CELLS);
        }
        assert!(m.known_cells() >= MAX_KNOWN_CELLS - MAX_KNOWN_CELLS / 4);
        for ring in 0..=16 {
            for x in -ring..=ring {
                for z in [-ring, ring] {
                    assert!(m.is_known(cell(x, z)), "{:?}", cell(x, z));
                }
            }
        }
        assert_eq!(
            m.holds(cell(0, 0)),
            1_000,
            "the nearest, by what it was told"
        );
        for c in [cell(49, 49), cell(-49, 40), cell(40, -40), cell(0, 45)] {
            assert!(!m.is_known(c), "forgotten: {c:?}");
            assert_eq!(m.holds(c), m.largest_cell_bytes());
        }
        // From the full moment at ring 24 on, more cells within ring 40 were told than the
        // budget keeps, and such a moment follows: none of ring 40 or out is kept.
        assert!(
            m.largest_cell_bytes() < 1_000 + 10 * 40,
            "{}",
            m.largest_cell_bytes()
        );
        // Before any view the highest coordinates go.
        let mut m = MemoryBudget::new(MAX_MEMORY_BYTES).unwrap();
        let mut told = 0_usize;
        let mut full = false;
        'tell: for x in -50..=50 {
            for z in -50..=50 {
                m.told(cell(x, z), 1_000);
                told += 1;
                if m.known_cells() < told {
                    full = true;
                    break 'tell;
                }
            }
        }
        assert!(full, "the square of cells overflows what the budget keeps");
        assert_eq!(
            m.known_cells(),
            MAX_KNOWN_CELLS - MAX_KNOWN_CELLS / 4,
            "the first full moment leaves three quarters"
        );
        assert!(m.is_known(cell(-50, -50)));
        assert!(!m.is_known(cell(49, 50)));
    }

    #[test]
    fn a_servers_residency_refuses_a_memory_budget() {
        // Nothing tells a server what a cell holds: the budget could not be kept, and is not
        // silently dropped.
        let error = Residency::new(*budgeted(100.0, 0.0, 100.0, 1 << 20).settings())
            .err()
            .unwrap();
        assert!(error.to_string().contains("`memory_bytes`"), "{error}");
        assert!(error.to_string().contains("radius_m"), "{error}");
        assert!(Residency::new(settings(100.0, 0.0, 100.0)).is_ok());
    }
    // The cells a camera's frustum meets (`docs/design/streaming.md`).

    /// Cells of 100 m, a round of 150 m with no band, the frustum to 600 m.
    fn frustum_settings() -> StreamingSettings {
        StreamingSettings {
            frustum_far_m: Some(600.0),
            ..settings(150.0, 0.0, 100.0)
        }
    }

    fn look_along(forward: [f64; 3]) -> Option<ViewLook> {
        // 100 degrees across: 50 to each side, so no cell of these tests lies on a side.
        Some(ViewLook {
            forward,
            fov_deg: 100.0,
            fov_y_deg: 60.0,
        })
    }

    /// The middle of the cell (0, 0).
    const EYE: [f64; 3] = [50.0, 1.7, 50.0];

    #[test]
    fn a_camera_along_x_wants_the_cells_ahead_and_not_those_behind() {
        let mut round = Streamer::new(settings(150.0, 0.0, 100.0)).unwrap();
        round.update(EYE, None);
        assert_eq!(round.resident().len(), 13);

        // Asked for, but no look said yet: the round alone.
        let mut streamer = Streamer::new(frustum_settings()).unwrap();
        streamer.update(EYE, None);
        assert_eq!(streamer.resident(), round.resident());

        streamer.look(look_along([1.0, 0.0, 0.0])).unwrap();
        assert!(streamer.update(EYE, None));
        let resident = streamer.resident();
        // The round is the floor: every cell of it, those behind the camera too.
        assert!(round.resident().iter().all(|c| resident.contains(c)));
        assert!(resident.contains(&cell(-2, 0)));
        // Ahead, to the far distance: (6, 0) starts 550 m on, (7, 0) 650 m.
        for x in 3..=6 {
            assert!(resident.contains(&cell(x, 0)), "({x}, 0)");
        }
        assert!(!resident.contains(&cell(7, 0)));
        // Within 50 degrees of the look: the nearest of (3, 3) within is 354 m on.
        assert!(resident.contains(&cell(3, 3)));
        assert!(resident.contains(&cell(3, -3)));
        // Behind the camera and beside it, beyond the radius: not wanted.
        for not in [
            cell(-3, 0),
            cell(-5, 0),
            cell(0, 3),
            cell(0, -4),
            cell(-3, 3),
            cell(1, 4),
        ] {
            assert!(!resident.contains(&not), "{not}");
        }
        assert!(streamer.pending().is_empty());
        // Nothing behind the eye beyond the radius, by the rule's own arithmetic.
        for c in resident {
            let behind = f64::from(c.x + 1) * 100.0 <= EYE[0];
            let near = near(f64::from(c.x), f64::from(c.z), 100.0, EYE[0], EYE[2]);
            assert!(!behind || near <= 150.0, "{c}");
            assert!(near <= 600.0, "{c}");
        }
        // The same settings without the frustum hold the round alone, with or without a look.
        let mut plain = Streamer::new(settings(150.0, 0.0, 100.0)).unwrap();
        plain.look(look_along([1.0, 0.0, 0.0])).unwrap();
        plain.update(EYE, None);
        assert_eq!(plain.resident(), round.resident());
        assert_eq!(plain.report().frustum, None);
    }

    /// No cell is both resident and pending, whatever the view does: `wanted` names each cell
    /// once and none that is resident, so a wanted cell that does not come in this frame waits
    /// in `pending` and never counts as resident (with a frustum a cell may leave for the
    /// floor and come back in one update).
    #[test]
    fn a_cell_is_never_both_resident_and_pending() {
        let mut streamer = Streamer::new(frustum_settings()).unwrap();
        streamer.look(look_along([1.0, 0.0, 0.0])).unwrap();
        for (x, z) in [
            (EYE[0], EYE[2]),
            (250.0, 50.0),
            (250.0, 450.0),
            (EYE[0], EYE[2]),
            (1_000_000.0, 1_000_000.0),
            (EYE[0], EYE[2]),
        ] {
            // A few frames of two cells: some cells of the view come in, the rest wait.
            for _ in 0..8 {
                streamer.update([x, EYE[1], z], Some(2));
                for pending in streamer.pending() {
                    assert!(
                        !streamer.resident().contains(pending),
                        "{pending} at ({x}, {z})"
                    );
                }
            }
        }
    }

    #[test]
    fn the_frustum_orders_the_round_ahead_first_and_the_cells_beyond_it_last() {
        let mut streamer = Streamer::new(frustum_settings()).unwrap();
        streamer.look(look_along([1.0, 0.0, 0.0])).unwrap();
        let mut order = Vec::new();
        let mut seen = BTreeSet::new();
        for _ in 0..500 {
            if !streamer.update(EYE, Some(1)) {
                break;
            }
            let new: Vec<Cell> = streamer.resident().difference(&seen).copied().collect();
            assert_eq!(new.len(), 1, "one cell a frame");
            order.extend(new.iter().copied());
            seen.extend(new);
        }
        assert!(streamer.pending().is_empty());
        let at = |c: Cell| order.iter().position(|o| *o == c).unwrap();
        // The view's own cell first.
        assert_eq!(order.first(), Some(&cell(0, 0)));
        // As near as each other, the one ahead before the one behind.
        assert!(at(cell(1, 0)) < at(cell(-1, 0)));
        assert!(at(cell(2, 0)) < at(cell(-1, 0)), "farther, but ahead");
        assert!(at(cell(2, 0)) < at(cell(-2, 0)));
        // The whole round before any cell beyond it.
        let in_round =
            |c: &Cell| near(f64::from(c.x), f64::from(c.z), 100.0, EYE[0], EYE[2]) <= 150.0;
        let last_of_round = order.iter().rposition(in_round).unwrap();
        let first_beyond = order.iter().position(|c| !in_round(c)).unwrap();
        assert_eq!(last_of_round, 12);
        assert_eq!(first_beyond, 13);
        // Beyond the round: nearest first.
        assert_eq!(order.get(13), Some(&cell(1, -2)));
        // The same view gives the same order again.
        let mut again = Streamer::new(frustum_settings()).unwrap();
        again.look(look_along([1.0, 0.0, 0.0])).unwrap();
        again.update(EYE, Some(1));
        let waiting: Vec<Cell> = again.pending().to_vec();
        assert_eq!(waiting, order.get(1..).unwrap());
    }

    #[test]
    fn turning_the_camera_changes_what_is_wanted_and_a_small_turn_keeps_its_cells() {
        let mut streamer = Streamer::new(frustum_settings()).unwrap();
        streamer.look(look_along([1.0, 0.0, 0.0])).unwrap();
        streamer.update(EYE, None);
        assert!(streamer.resident().contains(&cell(5, 0)));
        assert!(streamer.resident().contains(&cell(3, 3)));
        // Twenty degrees towards -z: (3, 3) is out of the wedge a cell enters in (its lowest
        // bearing is atan(250 / 350) = 35.5 degrees, the side is at 30), and stays, since a
        // resident cell stays 15 degrees wider.
        let (sin, cos) = gamecraft_math::deg_to_rad(20.0).psin_cos();
        let turned = look_along([cos, 0.0, -sin]);
        let mut fresh = Streamer::new(frustum_settings()).unwrap();
        fresh.look(turned).unwrap();
        fresh.update(EYE, None);
        assert!(!fresh.resident().contains(&cell(3, 3)));
        streamer.look(turned).unwrap();
        streamer.update(EYE, None);
        assert!(streamer.resident().contains(&cell(3, 3)));
        // About face, at the same place: what was ahead leaves, what was behind comes.
        streamer.look(look_along([-1.0, 0.0, 0.0])).unwrap();
        assert!(streamer.update(EYE, None));
        assert!(!streamer.resident().contains(&cell(5, 0)));
        assert!(!streamer.resident().contains(&cell(3, 3)));
        assert!(streamer.resident().contains(&cell(-5, 0)));
        // The order turns with it.
        let mut live = Streamer::new(frustum_settings()).unwrap();
        live.look(look_along([-1.0, 0.0, 0.0])).unwrap();
        live.update(EYE, Some(1));
        assert_eq!(live.pending().first(), Some(&cell(-1, 0)));
        live.look(look_along([1.0, 0.0, 0.0])).unwrap();
        live.update(EYE, Some(0));
        assert_eq!(live.pending().first(), Some(&cell(0, -1)));
        // The same look again changes nothing.
        assert!(!streamer.update(EYE, None));
        // No look any more: the round alone.
        streamer.look(None).unwrap();
        assert!(streamer.update(EYE, None));
        assert_eq!(streamer.resident().len(), 13);
    }

    #[test]
    fn the_frustum_stays_within_the_memory_budget_and_the_round_comes_first() {
        // Twenty cells of the 8 MiB a cell is taken to hold: the round of 13 and seven more.
        let limit = 20 * DEFAULT_CELL_BYTES;
        let with_memory = StreamingSettings {
            memory_bytes: Some(limit),
            ..frustum_settings()
        };
        let mut streamer = Streamer::new(with_memory).unwrap();
        streamer.look(look_along([1.0, 0.0, 0.0])).unwrap();
        streamer.update(EYE, None);
        assert_eq!(streamer.radius_m(), 150.0);
        let round_at = |eye: [f64; 3]| {
            let mut round = Streamer::new(settings(150.0, 0.0, 100.0)).unwrap();
            round.update(eye, None);
            round.resident().clone()
        };
        let holds = |streamer: &Streamer| {
            streamer
                .memory_budget()
                .unwrap()
                .resident_bytes(streamer.resident())
        };
        assert_eq!(streamer.resident().len(), 20);
        assert!(holds(&streamer) <= limit);
        assert!(
            round_at(EYE)
                .iter()
                .all(|c| streamer.resident().contains(c))
        );
        // The seven more are the nearest the frustum meets beyond the round; the rest wait.
        assert!(streamer.resident().contains(&cell(3, 0)));
        assert!(!streamer.pending().is_empty());
        let report = streamer.report().frustum.unwrap();
        assert_eq!(report.resident_beyond, 7);
        // A step on, into the next cell: the round there comes in whole, and cells kept for
        // the frustum's sake make room for it.
        let next = [150.0, 1.7, 50.0];
        streamer.update(next, None);
        assert!(holds(&streamer) <= limit, "{}", streamer.resident().len());
        assert!(
            round_at(next)
                .iter()
                .all(|c| streamer.resident().contains(c))
        );
        // And by live frames, a cell at a time, never over the budget on the way.
        let far = [2050.0, 1.7, 50.0];
        for _ in 0..200 {
            let changed = streamer.update(far, Some(1));
            assert!(holds(&streamer) <= limit);
            if !changed {
                break;
            }
        }
        assert!(
            round_at(far)
                .iter()
                .all(|c| streamer.resident().contains(c))
        );
        assert_eq!(streamer.resident().len(), 20);
    }

    #[test]
    fn the_frustum_is_reported() {
        let mut streamer = Streamer::new(frustum_settings()).unwrap();
        let report = streamer.report().frustum.unwrap();
        assert_eq!(report.far_m, 600.0);
        assert_eq!((report.heading, report.half_deg), (None, None));
        assert_eq!((report.form, report.footprint), (None, None));
        streamer.look(look_along([2.0, 0.0, 0.0])).unwrap();
        streamer.update(EYE, None);
        let report = streamer.report().frustum.unwrap();
        assert_eq!(report.heading, Some([1.0, 0.0]));
        assert!((report.half_deg.unwrap() - 50.0).abs() < 1e-9);
        assert_eq!(report.form, Some("wedge"));
        assert_eq!(report.footprint, None);
        let beyond = streamer.resident().len() - 13;
        assert!(beyond > 0);
        assert_eq!(report.resident_beyond, beyond);
        assert!(report.resident_met > beyond);
        // Straight down, and the host said nothing of the ground: no direction on the
        // ground and no footprint, the round alone.
        streamer.look(look_along([0.0, -1.0, 0.0])).unwrap();
        streamer.update(EYE, None);
        assert_eq!(streamer.resident().len(), 13);
        let report = streamer.report().frustum.unwrap();
        assert_eq!(
            (report.heading, report.form, report.footprint),
            (None, None, None)
        );
    }

    /// A camera pitched `deg` down towards +x, 90 degrees across and 60 up its picture.
    fn steep_look(deg: f64) -> Option<ViewLook> {
        let (sin, cos) = gamecraft_math::deg_to_rad(deg).psin_cos();
        Some(ViewLook {
            forward: [cos, -sin, 0.0],
            fov_deg: 90.0,
            fov_y_deg: 60.0,
        })
    }

    /// The cells of 64 m, a round of one cell's reach (64 m) with no band, the frustum to
    /// 2000 m: what a picture from high above needs.
    fn steep_settings() -> StreamingSettings {
        StreamingSettings {
            frustum_far_m: Some(2_000.0),
            ..settings(64.0, 0.0, 64.0)
        }
    }

    /// The middle of the cell (15, 7) of 64 m: (992, 480).
    const HIGH_EYE: [f64; 3] = [992.0, 300.0, 480.0];

    /// The cell of 64 m holding `(x, z)`.
    fn cell_at(x: f64, z: f64) -> Cell {
        Cell::of(x, z, 64.0)
    }

    /// The round of the radius at `(x, z)`, by a streamer without a frustum.
    fn round_at(x: f64, z: f64) -> BTreeSet<Cell> {
        let mut round = Streamer::new(settings(64.0, 0.0, 64.0)).unwrap();
        round.update([x, 300.0, z], None);
        round.resident().clone()
    }

    /// A camera 300 m up, pitched 75 degrees down over flat ground: its picture lands from
    /// 80 m behind the point under it (the bottom row, 15 degrees past the vertical) to 300 m
    /// ahead of it (the top row, 45 degrees down), 367 m to each side at its top and 269 m
    /// at its bottom. Every cell that trapezoid covers is resident, the round is the floor,
    /// and nothing else is: not the ground far to the side, far ahead or far behind, which a
    /// wedge from the point under the camera would want, and nothing beyond the far distance.
    #[test]
    fn a_camera_that_looks_steeply_down_holds_the_cells_its_picture_lands_on() {
        let mut streamer = Streamer::new(steep_settings()).unwrap();
        streamer.ground(Some(0.0)).unwrap();
        streamer.look(steep_look(75.0)).unwrap();
        assert!(streamer.update(HIGH_EYE, None));
        let resident = streamer.resident().clone();
        // The round is the floor.
        let round = round_at(HIGH_EYE[0], HIGH_EYE[2]);
        assert_eq!(round.len(), 9);
        assert!(
            round.iter().all(|c| resident.contains(c)),
            "the round is the floor"
        );
        // The picture's ground footprint, by closed forms: the four corners of the picture
        // on the ground. A corner ray is the look, turned 45 degrees to its side and 30
        // degrees up or down its picture; it meets the ground where it has fallen 300 m.
        let (sin, cos) = gamecraft_math::deg_to_rad(75.0).psin_cos();
        let side = tan_of(45.0);
        let row = tan_of(30.0);
        let (top, bottom) = (300.0 / (sin - row * cos), 300.0 / (sin + row * cos));
        let corners = [
            [
                HIGH_EYE[0] + top * (cos + row * sin),
                HIGH_EYE[2] - top * side,
            ],
            [
                HIGH_EYE[0] + bottom * (cos - row * sin),
                HIGH_EYE[2] - bottom * side,
            ],
            [
                HIGH_EYE[0] + bottom * (cos - row * sin),
                HIGH_EYE[2] + bottom * side,
            ],
            [
                HIGH_EYE[0] + top * (cos + row * sin),
                HIGH_EYE[2] + top * side,
            ],
        ];
        for row in 0..=20 {
            for column in 0..=20 {
                let (t, u) = (f64::from(row) / 20.0, f64::from(column) / 20.0);
                let low = [
                    corners[1][0] + t * (corners[0][0] - corners[1][0]),
                    corners[1][1] + t * (corners[0][1] - corners[1][1]),
                ];
                let high = [
                    corners[2][0] + t * (corners[3][0] - corners[2][0]),
                    corners[2][1] + t * (corners[3][1] - corners[2][1]),
                ];
                let at = cell_at(
                    low[0] + u * (high[0] - low[0]),
                    low[1] + u * (high[1] - low[1]),
                );
                assert!(
                    resident.contains(&at),
                    "the picture's ground, {at} ({t}, {u})"
                );
            }
        }
        // 300 m ahead and 367 m to each side of the point under the camera: resident, though
        // the round reaches 64 m.
        assert!(resident.contains(&cell_at(1292.0, 112.0)));
        assert!(resident.contains(&cell_at(1292.0, 848.0)));
        // Far to the side, far ahead, far behind, and beyond the far distance: not.
        for not in [
            cell_at(992.0, -600.0),
            cell_at(992.0, 1600.0),
            cell_at(2600.0, 480.0),
            cell_at(300.0, 480.0),
            cell_at(3100.0, 480.0),
        ] {
            assert!(!resident.contains(&not), "{not}");
        }
        for c in &resident {
            assert!(
                near(
                    f64::from(c.x),
                    f64::from(c.z),
                    64.0,
                    HIGH_EYE[0],
                    HIGH_EYE[2]
                ) <= 2000.0,
                "{c}"
            );
        }
        assert!(streamer.pending().is_empty());
        // The report says which form was taken, and the footprint's corners.
        let report = streamer.report().frustum.unwrap();
        assert_eq!(report.form, Some("footprint"));
        assert_eq!(report.half_deg, None);
        assert_eq!(report.heading, Some([1.0, 0.0]));
        assert!(report.resident_beyond > 0);
        assert_eq!(
            report.resident_beyond,
            resident.len() - round_at(HIGH_EYE[0], HIGH_EYE[2]).len()
        );
        let footprint = report.footprint.unwrap();
        assert_eq!(footprint.len(), 4, "{footprint:?}");
        for want in [
            [1292.0, 112.6],
            [1292.0, 847.4],
            [911.6, 211.0],
            [911.6, 749.0],
        ] {
            assert!(
                footprint
                    .iter()
                    .any(|c| (c[0] - want[0]).abs() < 0.5 && (c[1] - want[1]).abs() < 0.5),
                "{want:?} in {footprint:?}"
            );
        }
        // By live frames: the view's own cell first, the cells ahead of the point under the
        // camera before those behind it, and every cell of the footprint in the end.
        let mut live = Streamer::new(steep_settings()).unwrap();
        live.ground(Some(0.0)).unwrap();
        live.look(steep_look(75.0)).unwrap();
        let mut order = Vec::new();
        let mut seen = BTreeSet::new();
        for _ in 0..500 {
            if !live.update(HIGH_EYE, Some(1)) {
                break;
            }
            let new: Vec<Cell> = live.resident().difference(&seen).copied().collect();
            assert_eq!(new.len(), 1, "one cell a frame");
            order.extend(new.iter().copied());
            seen.extend(new);
        }
        assert_eq!(live.resident(), &resident);
        assert_eq!(order.first(), Some(&cell_at(HIGH_EYE[0], HIGH_EYE[2])));
        // The whole round comes first, then the nearest cell beyond it that the footprint
        // meets.
        assert_eq!(
            order.iter().take(9).copied().collect::<BTreeSet<Cell>>(),
            round
        );
        assert_eq!(order.get(9), Some(&cell(15, 5)));
        // Under a memory budget of twenty cells the round is kept and nothing more fits.
        let with_memory = StreamingSettings {
            memory_bytes: Some(20 * DEFAULT_CELL_BYTES),
            ..steep_settings()
        };
        let mut budgeted = Streamer::new(with_memory).unwrap();
        budgeted.ground(Some(0.0)).unwrap();
        budgeted.look(steep_look(75.0)).unwrap();
        budgeted.update(HIGH_EYE, None);
        assert!(budgeted.resident().len() <= 20);
        assert!(round.iter().all(|c| budgeted.resident().contains(c)));
        assert!(!budgeted.pending().is_empty());
    }

    /// A camera straight down from 500 m, 90 degrees across and 60 up its picture, holds a
    /// rectangle of 500 m to each side and 289 m before and behind the point under it: a look
    /// that had no wedge at all.
    #[test]
    fn a_camera_straight_down_holds_the_rectangle_round_the_point_under_it() {
        let mut streamer = Streamer::new(steep_settings()).unwrap();
        streamer.ground(Some(0.0)).unwrap();
        streamer.look(steep_look(90.0)).unwrap();
        let eye = [992.0, 500.0, 480.0];
        assert!(streamer.update(eye, None));
        let resident = streamer.resident().clone();
        assert!(
            round_at(eye[0], eye[2])
                .iter()
                .all(|c| resident.contains(c)),
            "the round is the floor"
        );
        let half = 500.0 * tan_of(30.0);
        for row in 0..=20 {
            for column in 0..=20 {
                let x = 492.0 + f64::from(row) * 1000.0 / 20.0;
                let z = 480.0 - half + f64::from(column) * 2.0 * half / 20.0;
                assert!(resident.contains(&cell_at(x, z)), "({x}, {z})");
            }
        }
        // Beyond the rectangle on every side: not.
        for not in [
            cell_at(416.0, 480.0),
            cell_at(1568.0, 480.0),
            cell_at(992.0, 96.0),
            cell_at(992.0, 896.0),
            cell_at(2400.0, 480.0),
        ] {
            assert!(!resident.contains(&not), "{not}");
        }
        let report = streamer.report().frustum.unwrap();
        assert_eq!(report.form, Some("footprint"));
        assert_eq!(report.heading, None);
        assert_eq!(report.half_deg, None);
        let footprint = report.footprint.unwrap();
        assert_eq!(footprint.len(), 4, "{footprint:?}");
        for want in [
            [492.0, 480.0 - half],
            [492.0, 480.0 + half],
            [1492.0, 480.0 - half],
            [1492.0, 480.0 + half],
        ] {
            assert!(
                footprint
                    .iter()
                    .any(|c| (c[0] - want[0]).abs() < 1e-6 && (c[1] - want[1]).abs() < 1e-6),
                "{want:?} in {footprint:?}"
            );
        }
        assert!(report.resident_beyond > 0);
    }

    fn tan_of(deg: f64) -> f64 {
        gamecraft_math::deg_to_rad(deg).ptan()
    }

    /// A steep camera keeps its cells over a small turn, as a level one does, and loses them
    /// over a big one; and until the host says where the lowest ground lies, a steep camera
    /// has its wedge, as before its footprint.
    #[test]
    fn a_steep_camera_keeps_its_cells_over_a_small_turn_and_keeps_its_wedge_without_ground() {
        let mut streamer = Streamer::new(steep_settings()).unwrap();
        streamer.ground(Some(0.0)).unwrap();
        streamer.look(steep_look(75.0)).unwrap();
        streamer.update(HIGH_EYE, None);
        let before = streamer.resident().clone();
        // Ten degrees towards +z: every cell stays (the footprint of a field of view 15
        // degrees wider), and the cells the turn brings in come.
        let (sin, cos) = gamecraft_math::deg_to_rad(10.0).psin_cos();
        let turned = Some(ViewLook {
            forward: [cos * 0.2588, -0.9659, sin * 0.2588],
            fov_deg: 90.0,
            fov_y_deg: 60.0,
        });
        streamer.look(turned).unwrap();
        streamer.update(HIGH_EYE, None);
        assert!(
            before.iter().all(|c| streamer.resident().contains(c)),
            "a small turn keeps its cells"
        );
        // Towards -z instead, 150 degrees, a turn about face: the cells that were far to the
        // +z side of the picture leave (the keep reaches 112 degrees to each side).
        let (sin, cos) = gamecraft_math::deg_to_rad(150.0).psin_cos();
        streamer
            .look(Some(ViewLook {
                forward: [cos * 0.2588, -0.9659, -sin * 0.2588],
                fov_deg: 90.0,
                fov_y_deg: 60.0,
            }))
            .unwrap();
        assert!(streamer.update(HIGH_EYE, None));
        assert!(!streamer.resident().contains(&cell_at(1292.0, 848.0)));
        // Pitched ten degrees further down: the cells the top row showed stay (the footprint
        // of a field of view 15 degrees wider reaches farther than the top row did).
        let mut down = Streamer::new(steep_settings()).unwrap();
        down.ground(Some(0.0)).unwrap();
        down.look(steep_look(75.0)).unwrap();
        down.update(HIGH_EYE, None);
        let ahead = down.resident().clone();
        down.look(steep_look(85.0)).unwrap();
        down.update(HIGH_EYE, None);
        assert!(
            ahead.iter().all(|c| down.resident().contains(c)),
            "a small tilt keeps its cells"
        );

        // Without the ground said, a steep camera has its wedge: the cells ahead to the far
        // distance within it, and the report says so.
        let mut wedge = Streamer::new(steep_settings()).unwrap();
        wedge.look(steep_look(75.0)).unwrap();
        wedge.update(HIGH_EYE, None);
        assert!(wedge.resident().contains(&cell_at(2240.0, 480.0)));
        assert!(!wedge.resident().contains(&cell_at(928.0, 211.0)));
        let report = wedge.report().frustum.unwrap();
        assert_eq!(report.form, Some("wedge"));
        assert_eq!(report.footprint, None);
        // A height that is not a number is refused, and the ground before stays.
        let err = wedge.ground(Some(f64::NAN)).unwrap_err().to_string();
        assert!(err.contains("`ground`"), "{err}");
        assert_eq!(wedge.lowest_ground(), None);
        wedge.ground(Some(0.0)).unwrap();
        assert_eq!(wedge.lowest_ground(), Some(0.0));
        assert!(wedge.update(HIGH_EYE, None));
        assert_eq!(wedge.report().frustum.unwrap().form, Some("footprint"));
        assert!(!wedge.resident().contains(&cell_at(2240.0, 480.0)));
        // A view at the ground's lowest height: no footprint, the wedge again.
        wedge.ground(Some(300.0)).unwrap();
        wedge.update(HIGH_EYE, None);
        assert_eq!(wedge.report().frustum.unwrap().form, Some("wedge"));
    }

    #[test]
    fn a_bad_frustum_is_refused_by_name() {
        for far in [0.0, 5.0, 30_000.0, f64::NAN, f64::INFINITY] {
            let err = StreamingSettings {
                frustum_far_m: Some(far),
                ..StreamingSettings::default()
            }
            .check()
            .unwrap_err()
            .to_string();
            assert!(err.contains("`frustum_far_m`"), "{err}");
        }
        // A far distance that would walk a grid of millions.
        let err = StreamingSettings {
            frustum_far_m: Some(20_000.0),
            ..settings(100.0, 0.0, 16.0)
        }
        .check()
        .unwrap_err()
        .to_string();
        assert!(
            err.contains("`frustum_far_m`") && err.contains("cells"),
            "{err}"
        );
        // A look that is not whole: refused, and the look before stays.
        let mut streamer = Streamer::new(frustum_settings()).unwrap();
        streamer.look(look_along([1.0, 0.0, 0.0])).unwrap();
        let err = streamer.look(look_along([0.0; 3])).unwrap_err().to_string();
        assert!(err.contains("`forward`"), "{err}");
        assert_eq!(streamer.looking(), look_along([1.0, 0.0, 0.0]));
        // A point that is not a number changes nothing, with a frustum as without.
        streamer.update(EYE, None);
        let before = streamer.resident().clone();
        assert!(!streamer.update([f64::NAN, 0.0, 0.0], None));
        assert_eq!(streamer.resident(), &before);
        // A server has no camera.
        let err = Residency::new(frustum_settings()).unwrap_err().to_string();
        assert!(err.contains("`frustum_far_m`"), "{err}");
    }
}
