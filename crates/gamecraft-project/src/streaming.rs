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
//! - **Before the first update** (no view yet) everything is resident: the whole world, as it
//!   always was.

use crate::ProjectError;
use crate::cells::{CELL_SIZE_MAX_M, CELL_SIZE_MIN_M, Cell, DEFAULT_CELL_SIZE_M, MAX_AREA_CELLS};
use std::collections::BTreeSet;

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

/// What a host decides of streaming: its two radii, its budget in cells and in bytes, and
/// the side of a cell. Checked by [`StreamingSettings::check`] before a [`Streamer`] is made.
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
}

impl Default for StreamingSettings {
    fn default() -> Self {
        StreamingSettings {
            radius_m: DEFAULT_RADIUS_M,
            band_m: DEFAULT_BAND_M,
            cells_per_frame: DEFAULT_CELLS_PER_FRAME,
            budget_bytes: DEFAULT_BUDGET_BYTES,
            cell_m: DEFAULT_CELL_SIZE_M,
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
}

impl Streamer {
    /// A streamer with `settings`, everything resident until the first [`Streamer::update`].
    /// The settings are checked first; the error names the parameter.
    pub fn new(settings: StreamingSettings) -> Result<Streamer, ProjectError> {
        settings.check()?;
        Ok(Streamer {
            settings,
            point: None,
            resident: BTreeSet::new(),
            pending: Vec::new(),
        })
    }

    /// Its settings.
    pub fn settings(&self) -> &StreamingSettings {
        &self.settings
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

    /// The cells within the radius that wait for a frame's budget, nearest first.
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
    /// nothing starves. Otherwise as [`Streamer::update`]: cells beyond the band leave at
    /// once, the rest enter nearest first and the others wait in [`Streamer::pending`].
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
            radius_m,
            band_m,
            cell_m,
            ..
        } = self.settings;
        let leave_sq = (radius_m + band_m) * (radius_m + band_m);
        // Leaving: beyond the band, whatever the budget.
        let before = self.resident.len();
        self.resident
            .retain(|cell| nearest_sq(*cell, cell_m, point) <= leave_sq);
        let left = before - self.resident.len();
        // Entering: every cell within the radius that is not resident, nearest first
        // (`within`, the list a host reads a project's cells by).
        let wanted: Vec<(Cell, f64)> = within(point, radius_m, cell_m, band_m)
            .into_iter()
            .filter(|(cell, _)| !self.resident.contains(cell))
            .collect();
        let count = u32::try_from(wanted.len()).unwrap_or(u32::MAX);
        let cap = usize::try_from(budget.unwrap_or(count).min(count)).unwrap_or(usize::MAX);
        let admitted = match frame {
            None => cap,
            Some((bytes, cost)) => {
                // Nearest first, one cell at the least whatever it weighs: each next cell
                // comes in while the bytes it uploads keep the frame within its budget, and
                // one whose cost is not known only as the frame's first.
                let (mut taken, mut total) = (0_usize, 0_u64);
                for &(cell, _) in wanted.iter().take(cap) {
                    match cost(cell) {
                        CellCost::Bytes(cell_bytes) => {
                            if taken > 0 && cell_bytes > bytes.saturating_sub(total) {
                                break;
                            }
                            total = total.saturating_add(cell_bytes);
                        }
                        CellCost::Unmeasured if taken > 0 => break,
                        CellCost::Unmeasured => {}
                    }
                    taken += 1;
                }
                taken
            }
        };
        let (now, later) = wanted.split_at(admitted);
        self.resident.extend(now.iter().map(|&(cell, _)| cell));
        self.pending = later.iter().map(|&(cell, _)| cell).collect();
        let changed = left > 0 || admitted > 0;
        debug_assert!(
            self.pending
                .iter()
                .all(|cell| !self.resident.contains(cell))
        );
        changed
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
    let mut wanted: Vec<(Cell, f64)> = Vec::new();
    for x in a.x..=b.x {
        for z in a.z..=b.z {
            let cell = Cell { x, z };
            let near = nearest_sq(cell, cell_m, point);
            if near <= enter_sq {
                wanted.push((cell, near));
            }
        }
    }
    wanted.sort_by(|p, q| p.1.total_cmp(&q.1).then(p.0.cmp(&q.0)));
    wanted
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

    fn settings(radius_m: f64, band_m: f64, cell_m: f64) -> StreamingSettings {
        StreamingSettings {
            radius_m,
            band_m,
            cell_m,
            cells_per_frame: DEFAULT_CELLS_PER_FRAME,
            budget_bytes: DEFAULT_BUDGET_BYTES,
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
}
