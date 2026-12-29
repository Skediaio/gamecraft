//! Water that runs over the terrain (`docs/design/run-water.md`): the document's `runoff`
//! section and the `runoff_source` component of an entity that water comes out of.
//!
//! The document keeps the numbers of the layer (the side of its cells, how hard it rains, how
//! fast water dries, how much the ground under a cell takes before it is soaked) and the water
//! standing on the ground where nobody plays: what `water.pour` wrote, what a hand wrote, or
//! what a run left when `sim.stop` kept its result. While the world plays the document keeps
//! no cell: the layer is the running world's (`gamecraft_sim::runoff`) and is hashed there.
//!
//! The document's cells are in order, no two alike, each on the terrain, and at most
//! [`RUNOFF_CELLS_MAX`] of them; a bad one is refused by name, as everywhere.

use crate::error::Ctx;
use crate::limits::{
    RUNOFF_CELL_INDEX_MAX, RUNOFF_CELL_MAX_M, RUNOFF_CELL_MIN_M, RUNOFF_CELLS_MAX,
    RUNOFF_DEPTH_MAX_M, RUNOFF_EVAPORATION_MAX_MPS, RUNOFF_RAIN_MAX_M_PER_S,
    RUNOFF_SOIL_STORE_MAX_M, RUNOFF_SOURCE_RATE_MAX_M3_PER_S,
};
use crate::surface::{SURFACE_MANNING_DEFAULT_N, SURFACE_SOAK_DEFAULT_MPS};
use crate::{Surface, World, WorldError};
use serde::{Deserialize, Serialize};

/// The side of a cell of the layer where the document says nothing, metres.
pub const RUNOFF_CELL_DEFAULT_M: f64 = 4.0;
/// How deep the rain falls per second at `rain` 1 where the document says nothing, metres:
/// 7.2 cm an hour, a heavy shower.
pub const RAIN_M_PER_S_DEFAULT: f64 = 2.0e-5;
/// How fast standing water dries into the air where the document says nothing, metres a
/// second: a puddle 5 cm deep is gone in seventeen minutes. The engine's clock is the game's.
pub const EVAPORATION_MPS_DEFAULT: f64 = 5.0e-5;
/// How much water the ground under a cell takes before it is soaked where the document says
/// nothing, in metres of depth: the top of the soil, on the game's clock (a loam is soaked
/// by a puddle in two minutes, mud in seven).
pub const SOIL_STORE_M_DEFAULT: f64 = 0.002;

/// A source of runoff water: an entity that water comes out of onto the ground under it
/// (`docs/design/run-water.md`, *The recipe*).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunoffSource {
    /// How much water comes out, cubic metres a second, above 0 and at most
    /// [`RUNOFF_SOURCE_RATE_MAX_M3_PER_S`]. A fire hose gives 0.05, a tank truck emptying 1,
    /// a burst main 5.
    pub rate_m3_per_s: f64,
}

impl RunoffSource {
    /// Checks the rate; `ctx` names the entity and `at` the component in errors.
    pub(crate) fn validate(&self, ctx: Ctx, at: &str) -> Result<(), WorldError> {
        ctx.range(
            format!("{at}.rate_m3_per_s"),
            self.rate_m3_per_s,
            f64::MIN_POSITIVE,
            RUNOFF_SOURCE_RATE_MAX_M3_PER_S,
            "",
        )
    }
}

/// A cell of the layer as the document keeps it: where the water stands, how deep, and how
/// soaked the ground under it is.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunoffCell {
    /// The cell, as `[ix, iz]`: the ground from `ix` to `ix + 1` cells east of the origin and
    /// from `iz` to `iz + 1` cells south of it, at the layer's `cell_m`.
    pub cell: [i64; 2],
    /// How deep the water stands on the ground at the cell's centre, metres, 0 to
    /// [`RUNOFF_DEPTH_MAX_M`].
    pub depth_m: f64,
    /// How full the store of the soil under the cell is, 0 (dry) to 1 (soaked).
    pub wetness: f64,
}

/// The layer as the document keeps it: its numbers and the water standing on the ground.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Runoff {
    /// The side of a cell, metres, [`RUNOFF_CELL_MIN_M`] to [`RUNOFF_CELL_MAX_M`]. Left out:
    /// [`RUNOFF_CELL_DEFAULT_M`]. Not written when left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cell_m: Option<f64>,
    /// How deep the rain falls per second at `rain` 1, metres, above 0 and at most
    /// [`RUNOFF_RAIN_MAX_M_PER_S`]. Left out: [`RAIN_M_PER_S_DEFAULT`]. Not written when left
    /// out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rain_m_per_s: Option<f64>,
    /// How fast standing water dries into the air while it does not rain, metres a second,
    /// above 0 and at most [`RUNOFF_EVAPORATION_MAX_MPS`]. Left out:
    /// [`EVAPORATION_MPS_DEFAULT`]. Not written when left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evaporation_mps: Option<f64>,
    /// How much water the ground under a cell takes before it is soaked, in metres of depth,
    /// above 0 and at most [`RUNOFF_SOIL_STORE_MAX_M`]. Left out: [`SOIL_STORE_M_DEFAULT`].
    /// Not written when left out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub soil_store_m: Option<f64>,
    /// The water standing on the ground, at most [`RUNOFF_CELLS_MAX`] cells, in order of
    /// their `cell` and no two alike. Not written when empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cells: Vec<RunoffCell>,
    /// The water standing on the sheet (`docs/design/run-water.md`, *The sheet*): the rain
    /// that ponds on a map with more cells than the layer may hold, kept where a session
    /// keeps the result, as the layer's cells are. The sheet's own cells, at most
    /// [`crate::limits::SHEET_CELLS_MAX`] of them, in order of their `cell` and no two alike,
    /// each `sheet_cell_m` to a side. Not written when empty.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sheet: Vec<RunoffCell>,
    /// The side of a cell of the sheet, metres, a whole multiple of [`Runoff::cell_size`] of
    /// at most [`RUNOFF_CELL_MAX_M`] times 128. Not written when the sheet is empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sheet_cell_m: Option<f64>,
}

impl Runoff {
    /// The side of a cell, metres: the document's, else the engine's.
    pub fn cell_size(&self) -> f64 {
        self.cell_m.unwrap_or(RUNOFF_CELL_DEFAULT_M)
    }

    /// How deep the rain falls per second at `rain` 1, metres: the document's, else the
    /// engine's.
    pub fn rain_rate(&self) -> f64 {
        self.rain_m_per_s.unwrap_or(RAIN_M_PER_S_DEFAULT)
    }

    /// How fast standing water dries, metres a second: the document's, else the engine's.
    pub fn evaporation(&self) -> f64 {
        self.evaporation_mps.unwrap_or(EVAPORATION_MPS_DEFAULT)
    }

    /// How much water soaks the ground under a cell, metres of depth: the document's, else the
    /// engine's.
    pub fn store_m(&self) -> f64 {
        self.soil_store_m.unwrap_or(SOIL_STORE_M_DEFAULT)
    }

    /// Whether the document says nothing of the layer: no number and no cell, so the file
    /// writes none.
    pub fn is_default(&self) -> bool {
        self.cell_m.is_none()
            && self.rain_m_per_s.is_none()
            && self.evaporation_mps.is_none()
            && self.soil_store_m.is_none()
            && self.cells.is_empty()
            && self.sheet.is_empty()
    }

    /// The cell of side `cell_m` that holds the point `x`, `z`, in metres; `None` for a point
    /// that is not a number or further from the origin than [`RUNOFF_CELL_INDEX_MAX`] cells.
    pub fn cell_of(cell_m: f64, x: f64, z: f64) -> Option<[i64; 2]> {
        Self::cell_at(cell_m, x, z, RUNOFF_CELL_INDEX_MAX)
    }

    /// [`Runoff::cell_of`] with the largest index `max`.
    pub fn cell_at(cell_m: f64, x: f64, z: f64, max: i64) -> Option<[i64; 2]> {
        if !(cell_m.is_finite() && cell_m > 0.0) {
            return None;
        }
        let index = |v: f64| -> Option<i64> {
            if !v.is_finite() {
                return None;
            }
            let cells = (v / cell_m).floor();
            if cells.abs() > max as f64 {
                return None;
            }
            Some(cells as i64)
        };
        Some([index(x)?, index(z)?])
    }

    /// The centre of a cell of side `cell_m`, in metres on the ground plane.
    pub fn centre_of(cell: [i64; 2], cell_m: f64) -> [f64; 2] {
        [
            (cell[0] as f64 + 0.5) * cell_m,
            (cell[1] as f64 + 0.5) * cell_m,
        ]
    }

    /// The cell of a [`RunoffCell`]'s index in the list, by binary search; `Err(i)` is where
    /// it would go. The sheet's cells are not in it: [`Runoff::sheet_cell_at`].
    pub fn find(&self, cell: [i64; 2]) -> Result<usize, usize> {
        self.cells.binary_search_by(|kept| kept.cell.cmp(&cell))
    }

    /// The side of a cell of the sheet, metres, where the document keeps a sheet
    /// ([`Runoff::sheet`]); `None` where it keeps none.
    pub fn sheet_cell_size(&self) -> Option<f64> {
        let cell_m = self.sheet_cell_m?;
        (self.sheet.is_empty() || cell_m.is_finite()).then_some(cell_m)
    }

    /// How deep the water stands in the cell that holds the point `x`, `z`, metres: the
    /// layer's cell where the document keeps one, else the sheet's, 0 where it keeps none.
    pub fn depth_at(&self, x: f64, z: f64) -> f64 {
        Runoff::cell_of(self.cell_size(), x, z)
            .and_then(|cell| self.find(cell).ok())
            .and_then(|i| self.cells.get(i))
            .map_or_else(
                || self.sheet_cell_at(x, z).map_or(0.0, |kept| kept.depth_m),
                |kept| kept.depth_m,
            )
    }

    /// How soaked the ground is in the cell that holds the point `x`, `z`, 0 to 1: the
    /// layer's cell where the document keeps one, else the sheet's, 0 where it keeps none.
    pub fn wetness_at(&self, x: f64, z: f64) -> f64 {
        Runoff::cell_of(self.cell_size(), x, z)
            .and_then(|cell| self.find(cell).ok())
            .and_then(|i| self.cells.get(i))
            .map_or_else(
                || self.sheet_cell_at(x, z).map_or(0.0, |kept| kept.wetness),
                |kept| kept.wetness,
            )
    }

    /// The cell of the sheet that holds the point, where the document keeps a sheet and it
    /// keeps one there.
    pub fn sheet_cell_at(&self, x: f64, z: f64) -> Option<&RunoffCell> {
        let cell_m = self.sheet_cell_size()?;
        let cell = Runoff::cell_of(cell_m, x, z)?;
        self.sheet
            .binary_search_by(|kept| kept.cell.cmp(&cell))
            .ok()
            .and_then(|i| self.sheet.get(i))
    }

    /// The same water on cells `to_m` to a side: every cell's water and soak given to the cell
    /// that holds its centre, summed where several fall in one, in order and no two alike. The
    /// numbers other than the cell's side stay. Water that lands off
    /// [`RUNOFF_CELL_INDEX_MAX`] is dropped.
    pub fn regridded(&self, to_m: f64) -> Runoff {
        let from_m = self.cell_size();
        if !(to_m.is_finite() && to_m > 0.0) || to_m == from_m {
            return self.clone();
        }
        let (from_area, to_area) = (from_m * from_m, to_m * to_m);
        // What lands in each new cell: its water as a volume, the wetnesses to average, and
        // how many cells gave to it.
        let mut landed: Vec<([i64; 2], f64, f64, u32)> = Vec::new();
        for kept in &self.cells {
            let centre = Runoff::centre_of(kept.cell, from_m);
            let Some(cell) = Runoff::cell_at(to_m, centre[0], centre[1], RUNOFF_CELL_INDEX_MAX)
            else {
                continue;
            };
            match landed.binary_search_by(|(c, _, _, _)| c.cmp(&cell)) {
                Ok(i) => {
                    // The list is built in order of the old cells, which is the order of
                    // their centres, so the entry exists once the search finds it.
                    if let Some((_, volume, wetnesses, count)) = landed.get_mut(i) {
                        *volume += kept.depth_m * from_area;
                        *wetnesses += kept.wetness;
                        *count = count.saturating_add(1);
                    }
                }
                Err(i) => landed.insert(i, (cell, kept.depth_m * from_area, kept.wetness, 1)),
            }
        }
        Runoff {
            cell_m: Some(to_m),
            rain_m_per_s: self.rain_m_per_s,
            evaporation_mps: self.evaporation_mps,
            soil_store_m: self.soil_store_m,
            sheet: self.sheet.clone(),
            sheet_cell_m: self.sheet_cell_m,
            cells: landed
                .into_iter()
                .map(|(cell, volume, wetnesses, count)| RunoffCell {
                    cell,
                    depth_m: volume / to_area,
                    wetness: wetnesses / f64::from(count.max(1)),
                })
                .collect(),
        }
    }

    /// Checks the layer (see the module's text); `at` is where it sits in the document.
    /// Whether a cell lies on the terrain the world says ([`World::validate`]).
    pub(crate) fn validate(&self, at: &str) -> Result<(), WorldError> {
        let ctx = Ctx::WORLD;
        if let Some(cell_m) = self.cell_m {
            ctx.range(
                format!("{at}.cell_m"),
                cell_m,
                RUNOFF_CELL_MIN_M,
                RUNOFF_CELL_MAX_M,
                "m",
            )?;
        }
        if let Some(rain) = self.rain_m_per_s {
            ctx.range(
                format!("{at}.rain_m_per_s"),
                rain,
                f64::MIN_POSITIVE,
                RUNOFF_RAIN_MAX_M_PER_S,
                "",
            )?;
        }
        if let Some(evaporation) = self.evaporation_mps {
            ctx.range(
                format!("{at}.evaporation_mps"),
                evaporation,
                f64::MIN_POSITIVE,
                RUNOFF_EVAPORATION_MAX_MPS,
                "",
            )?;
        }
        if let Some(store) = self.soil_store_m {
            ctx.range(
                format!("{at}.soil_store_m"),
                store,
                f64::MIN_POSITIVE,
                RUNOFF_SOIL_STORE_MAX_M,
                "m",
            )?;
        }
        if self.cells.len() > RUNOFF_CELLS_MAX {
            return Err(ctx.invalid(
                format!("{at}.cells"),
                format!("{} cells", self.cells.len()),
                format!("the layer keeps at most {RUNOFF_CELLS_MAX} cells"),
            ));
        }
        for (i, kept) in self.cells.iter().enumerate() {
            for axis in kept.cell {
                if axis.unsigned_abs() > RUNOFF_CELL_INDEX_MAX as u64 {
                    return Err(ctx.invalid(
                        format!("{at}.cells[{i}].cell"),
                        format!("{:?}", kept.cell),
                        format!("each index is within {RUNOFF_CELL_INDEX_MAX} cells of the origin"),
                    ));
                }
            }
            if i > 0
                && self
                    .cells
                    .get(i - 1)
                    .is_some_and(|before| kept.cell <= before.cell)
            {
                return Err(ctx.invalid(
                    format!("{at}.cells[{i}].cell"),
                    format!("{:?}", kept.cell),
                    "the cells are in order and no two are the same",
                ));
            }
            ctx.range(
                format!("{at}.cells[{i}].depth_m"),
                kept.depth_m,
                0.0,
                RUNOFF_DEPTH_MAX_M,
                "m",
            )?;
            ctx.range(
                format!("{at}.cells[{i}].wetness"),
                kept.wetness,
                0.0,
                1.0,
                "",
            )?;
            if kept.depth_m == 0.0 && kept.wetness == 0.0 {
                return Err(ctx.invalid(
                    format!("{at}.cells[{i}]"),
                    "no water and no soak",
                    "a cell keeps water standing on it, a soaked ground, or both",
                ));
            }
        }
        self.validate_sheet(at)?;
        Ok(())
    }

    /// Checks the sheet's cells as the layer's, at their own size, which must be a whole
    /// multiple of the layer's cell and cover a map with at most
    /// [`crate::limits::SHEET_CELLS_MAX`] of them.
    fn validate_sheet(&self, at: &str) -> Result<(), WorldError> {
        let ctx = Ctx::WORLD;
        if self.sheet.is_empty() {
            return Ok(());
        }
        let Some(cell_m) = self.sheet_cell_m else {
            return Err(ctx.invalid(
                format!("{at}.sheet"),
                "cells without a size",
                "name the side of a cell of the sheet in sheet_cell_m",
            ));
        };
        let fine = self.cell_size();
        let whole = cell_m / fine;
        if !(cell_m.is_finite() && cell_m > 0.0 && whole >= 1.0 && whole.fract() == 0.0) {
            return Err(ctx.invalid(
                format!("{at}.sheet_cell_m"),
                format!("{cell_m}"),
                format!("a whole multiple of the layer's cell ({fine} m)"),
            ));
        }
        if self.sheet.len() > crate::limits::SHEET_CELLS_MAX {
            return Err(ctx.invalid(
                format!("{at}.sheet"),
                format!("{} cells", self.sheet.len()),
                format!(
                    "the sheet keeps at most {} cells",
                    crate::limits::SHEET_CELLS_MAX
                ),
            ));
        }
        for (i, kept) in self.sheet.iter().enumerate() {
            for axis in kept.cell {
                if axis.unsigned_abs() > RUNOFF_CELL_INDEX_MAX as u64 {
                    return Err(ctx.invalid(
                        format!("{at}.sheet[{i}].cell"),
                        format!("{:?}", kept.cell),
                        format!("each index is within {RUNOFF_CELL_INDEX_MAX} cells of the origin"),
                    ));
                }
            }
            if i > 0
                && self
                    .sheet
                    .get(i - 1)
                    .is_some_and(|before| kept.cell <= before.cell)
            {
                return Err(ctx.invalid(
                    format!("{at}.sheet[{i}].cell"),
                    format!("{:?}", kept.cell),
                    "the cells are in order and no two are the same",
                ));
            }
            ctx.range(
                format!("{at}.sheet[{i}].depth_m"),
                kept.depth_m,
                0.0,
                RUNOFF_DEPTH_MAX_M,
                "m",
            )?;
            ctx.range(
                format!("{at}.sheet[{i}].wetness"),
                kept.wetness,
                0.0,
                1.0,
                "",
            )?;
            if kept.depth_m == 0.0 && kept.wetness == 0.0 {
                return Err(ctx.invalid(
                    format!("{at}.sheet[{i}]"),
                    "no water and no soak",
                    "a cell keeps water standing on it, a soaked ground, or both",
                ));
            }
        }
        Ok(())
    }
}

/// How wet a cell makes the ground of a material: the three states `query.water_depth` names.
/// `wetness` is the cell's own and `ground_wetness` the rain's (the environment's), and the
/// wetter of the two counts; `depth_m` is the water standing on the cell; `soft` whether the
/// surface gives way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellState {
    /// Drier than [`WET_AT`], with no water standing.
    Dry,
    /// Wet from [`WET_AT`], or with water standing on it.
    Wet,
    /// Soft ground at [`MUD_AT`] or wetter, or under more than [`STANDING_GRIP_DEPTH_M`] of
    /// water: weakened, as wet soil is.
    Mud,
}

impl CellState {
    /// The name as `query.water_depth` writes it.
    pub const fn name(self) -> &'static str {
        match self {
            CellState::Dry => "dry",
            CellState::Wet => "wet",
            CellState::Mud => "mud",
        }
    }
}

/// From this wetness on, a cell is wet: a tenth of soaked.
pub const WET_AT: f64 = 0.1;
/// From this wetness on, soft ground is mud.
pub const MUD_AT: f64 = 0.5;
/// The share of its grip a tyre loses in water [`STANDING_GRIP_DEPTH_M`] deep or deeper.
pub const STANDING_GRIP_LOSS: f64 = 0.25;
/// The depth of standing water that costs a tyre [`STANDING_GRIP_LOSS`] of its grip, metres;
/// shallower water costs in proportion.
pub const STANDING_GRIP_DEPTH_M: f64 = 0.02;
/// What standing water adds to a surface's rolling resistance from
/// [`STANDING_ROLLING_DEPTH_M`] of water on.
pub const STANDING_ROLLING: f64 = 0.02;
/// The depth of standing water that adds [`STANDING_ROLLING`] to the rolling resistance, metres.
pub const STANDING_ROLLING_DEPTH_M: f64 = 0.1;
/// Chézy's coefficient, in metres to the half power per second, of a sheet
/// [`MANNING_REFERENCE_M`] deep of Manning's `n` 1: `C = h^(1/6) / n` there. The flow uses it in
/// place of Manning's own `h^(5/3)`, which needs a power whose last bits differ by platform
/// (`docs/design/run-water.md`, *The model*).
pub const CHEZY_PER_MANNING: f64 = 0.606_962_231;
/// The depth at which the flow's law agrees with Manning's, metres.
pub const MANNING_REFERENCE_M: f64 = 0.05;

/// The state of a cell of wetness `wetness` under `depth_m` of standing water, on ground that
/// is soft or firm, with the rain's own wetness `ground_wetness` (`CellState`). Numbers that
/// are not finite read as dry.
pub fn cell_state(wetness: f64, depth_m: f64, soft: bool, ground_wetness: f64) -> CellState {
    if !wetness.is_finite() {
        return CellState::Dry;
    }
    let wetness = wetness.max(if ground_wetness.is_finite() {
        ground_wetness
    } else {
        0.0
    });
    let depth_m = if depth_m.is_finite() { depth_m } else { 0.0 };
    if soft && (wetness >= MUD_AT || depth_m > STANDING_GRIP_DEPTH_M) {
        CellState::Mud
    } else if wetness >= WET_AT || depth_m > 0.0 {
        CellState::Wet
    } else {
        CellState::Dry
    }
}

impl Surface {
    /// The same surface on ground a cell of the layer wetted (`docs/design/run-water.md`,
    /// *Grip and footing*). `cell_wetness` is how soaked the cell under the wheel is and
    /// `ground_wetness` the rain's own wetting of the ground
    /// ([`crate::Environment::ground_wetness`]): the tyre's grip is [`Surface::wet`] at the
    /// wetter of the two, less still where water stands over the film a cell holds
    /// ([`crate::limits::RUNOFF_FILM_M`]: a quarter of it from [`STANDING_GRIP_DEPTH_M`] of
    /// water beyond the film, in proportion below), with more rolling resistance where the
    /// surface names one; its soft ground is weakened by the cell's wetness alone
    /// ([`SoftGround::softened`]), so the rain's own wetting changes how nothing sinks. In no
    /// more than the film the tyre keeps the wet ground's grip, to the bit: the film is the
    /// ground being wet under a shower, not a puddle.
    pub fn in_runoff(self, cell_wetness: f64, ground_wetness: f64, depth_m: f64) -> Surface {
        let cell_wetness = if cell_wetness.is_finite() {
            cell_wetness.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let wet = self.wet(cell_wetness.max(if ground_wetness.is_finite() {
            ground_wetness
        } else {
            0.0
        }));
        let softened = cell_wetness > 0.0;
        let standing = if depth_m.is_finite() {
            (depth_m - crate::limits::RUNOFF_FILM_M).max(0.0)
        } else {
            0.0
        };
        if standing <= 0.0 && !softened {
            return wet;
        }
        Surface {
            friction: wet.friction
                * (1.0 - STANDING_GRIP_LOSS * (standing / STANDING_GRIP_DEPTH_M).min(1.0)),
            rolling_resistance: wet.rolling_resistance.map(|rolling| {
                rolling + STANDING_ROLLING * (standing / STANDING_ROLLING_DEPTH_M).min(1.0)
            }),
            soft: wet.soft.map(|ground| ground.softened(cell_wetness)),
            soak_mps: self.soak_mps,
            manning_n: self.manning_n,
        }
    }

    /// How fast the ground takes water once it is soaked, metres a second: the surface's own,
    /// else the engine's for any material it does not name.
    pub fn soak_mps(self) -> f64 {
        self.soak_mps.unwrap_or(SURFACE_SOAK_DEFAULT_MPS)
    }

    /// Manning's roughness of a sheet of water over the ground: the surface's own, else the
    /// engine's for any material it does not name.
    pub fn manning_n(self) -> f64 {
        self.manning_n.unwrap_or(SURFACE_MANNING_DEFAULT_N)
    }
}

impl World {
    /// The layer's water as the document keeps it: `None` where the document says nothing of
    /// it. A running world keeps no cell here (`gamecraft_sim::Sim::runoff` is its layer).
    pub fn runoff_layer(&self) -> Option<&Runoff> {
        self.runoff.as_ref()
    }
}
