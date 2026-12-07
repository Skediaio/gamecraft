//! Tile maps: the `tilemap` component, a grid of cells each showing a frame of a sheet
//! (`docs/design/sprites.md`). The ground of a 2D game seen from above, the walls and roofs of
//! a side view, a parallax layer behind them.
//!
//! **The recipe** is a sheet, a plane, a grid and its tiles: the entity's position is the
//! origin, the corner of cell (0, 0) (the sheet's top-left); `cells` `[columns, rows]` is the
//! grid; `cell_m` `[w, h]` a cell's size in metres before the entity's scale; `tiles` the frame
//! of the sheet each cell shows, row-major from cell (0, 0), [`EMPTY_TILE`] for a cell that
//! shows nothing. The plane says how the grid lies in the entity's own frame: `ground` is flat
//! (columns to +x, rows to +z: a plan read from above, north up the screen) and `wall` stands
//! upright (columns to +x, rows down, -y: a side view), both turned as the entity is.
//!
//! **A tile map is decoration.** It takes no part in the simulation: nothing collides with it,
//! no ray, line of sight or projectile hits it, and nothing stands on it (the ground a
//! character walks on is the terrain's; a wall is a `shape`). A world simulates the same with
//! tile maps as without. The state hash is the hash of the world's text, so a cell changes it;
//! a world without tile maps keeps its hash. The sheet's image is an asset of the pack with
//! its licence record (`gamecraft-project`).
//!
//! How it is drawn (unlit, in its own colours, over the tone-mapped scene, a changed cell
//! costing its chunk of cells alone, by VisionCraft's tile maps) is the renderer's, in
//! `gamecraft-render`.

use crate::entity::Entity;
use crate::error::Ctx;
use crate::limits::{
    MAX_SHEET_NAME_CHARS, TILEMAP_CELL_MAX_M, TILEMAP_CELL_MIN_M, TILEMAP_CELLS_MAX,
    TILEMAP_SIDE_MAX,
};
use crate::sprite::{SpriteAlpha, SpriteFilter};
use crate::{WorldError, is_sheet_name};
use gamecraft_math::{DQuat, DVec3};
use serde::{Deserialize, Serialize};

/// The tile of a cell that shows nothing.
pub const EMPTY_TILE: i32 = -1;

fn white() -> [f32; 3] {
    [1.0; 3]
}

fn one() -> f64 {
    1.0
}

fn same_bits32(v: &[f32; 3]) -> bool {
    [1.0f32; 3]
        .iter()
        .zip(v)
        .all(|(x, y)| x.to_bits() == y.to_bits())
}

fn is_one(v: &f64) -> bool {
    v.to_bits() == 1f64.to_bits()
}

/// The plane a tile map lies on, in its entity's own frame.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum TilePlane {
    /// Flat on the ground: columns to +x, rows to +z (a plan read from above, north up the
    /// screen), at the entity's height. Default.
    #[default]
    Ground,
    /// Upright: columns to +x, rows down (-y), the map facing +z (whoever the entity faces
    /// sees it mirrored; its front is the entity's back). A side view's wall.
    Wall,
}

impl TilePlane {
    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            TilePlane::Ground => "ground",
            TilePlane::Wall => "wall",
        }
    }

    /// The grid's +column and +row axes in the entity's own frame: the image's right and down.
    pub fn axes(self) -> ([f64; 3], [f64; 3]) {
        match self {
            TilePlane::Ground => ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            TilePlane::Wall => ([1.0, 0.0, 0.0], [0.0, -1.0, 0.0]),
        }
    }
}

/// A grid of cells on a plane, each showing a frame of a sheet. The entity's position is the
/// origin: the corner of cell (0, 0), where the sheet's top-left of its first tile lies. It
/// follows its entity, collides with nothing and is hit by no ray.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TileMap {
    /// The sheet's name in the world's `sheets`: its frames are the tiles, by number in rows
    /// from the top-left.
    pub sheet: String,
    /// How the grid lies in the entity's own frame ([`TilePlane`]). Default `ground`; written
    /// only when it is not that.
    #[serde(default, skip_serializing_if = "is_ground")]
    pub plane: TilePlane,
    /// The grid's columns and rows, 1 to [`TILEMAP_SIDE_MAX`] each and at most
    /// [`TILEMAP_CELLS_MAX`] together.
    pub cells: [u32; 2],
    /// A cell's width along the columns and height along the rows, metres, 0.01 to 1000 each,
    /// before the entity's scale.
    pub cell_m: [f64; 2],
    /// The tile of each cell, row-major from cell (0, 0): a frame of the sheet, or -1
    /// ([`EMPTY_TILE`]) for a cell that shows nothing. Exactly `cells[0] * cells[1]` of them.
    pub tiles: Vec<i32>,
    /// Linear RGB every tile is multiplied with, each channel 0 to 1. Default white; written
    /// only when it is not that.
    #[serde(default = "white", skip_serializing_if = "same_bits32")]
    pub tint: [f32; 3],
    /// How opaque the map is, 0 to 1, on top of its frames' own alpha. Default 1; written only
    /// when it is not 1.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub opacity: f64,
    /// `blend` (sorted, soft edges) or `cutout` (a hard edge at half alpha). Default `blend`;
    /// written only when it is not that.
    #[serde(default, skip_serializing_if = "is_blend")]
    pub alpha: SpriteAlpha,
    /// `linear` (smooth) or `nearest` (pixel art). Default `linear`; written only when it is
    /// not that.
    #[serde(default, skip_serializing_if = "is_linear")]
    pub filter: SpriteFilter,
    /// Whether the map is drawn. Default true; written only when it is false.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub visible: bool,
}

fn default_true() -> bool {
    true
}

fn is_true(v: &bool) -> bool {
    *v
}

fn is_ground(v: &TilePlane) -> bool {
    *v == TilePlane::Ground
}

fn is_blend(v: &SpriteAlpha) -> bool {
    *v == SpriteAlpha::Blend
}

fn is_linear(v: &SpriteFilter) -> bool {
    *v == SpriteFilter::Linear
}

impl TileMap {
    /// A map of `cells` `[columns, rows]` cells of `cell_m` metres on `plane`, showing `tiles`
    /// (row-major) of the sheet `sheet`, white, opaque, blended and smooth.
    pub fn new(
        sheet: impl Into<String>,
        plane: TilePlane,
        cells: [u32; 2],
        cell_m: [f64; 2],
        tiles: Vec<i32>,
    ) -> TileMap {
        TileMap {
            sheet: sheet.into(),
            plane,
            cells,
            cell_m,
            tiles,
            tint: white(),
            opacity: 1.0,
            alpha: SpriteAlpha::Blend,
            filter: SpriteFilter::Linear,
            visible: true,
        }
    }

    /// A map of `cells` cells of `cell_m` metres on the ground, every cell empty (showing
    /// nothing) until one is set: `tilemap.set_cells` fills it.
    pub fn empty(
        sheet: impl Into<String>,
        plane: TilePlane,
        cells: [u32; 2],
        cell_m: [f64; 2],
    ) -> TileMap {
        let count = (cells[0].saturating_mul(cells[1]) as usize).min(TILEMAP_CELLS_MAX as usize);
        TileMap::new(sheet, plane, cells, cell_m, vec![EMPTY_TILE; count])
    }

    /// How many cells the grid holds.
    pub fn cell_count(&self) -> usize {
        (self.cells[0].saturating_mul(self.cells[1])) as usize
    }

    /// How many cells show a tile.
    pub fn filled(&self) -> usize {
        self.tiles.iter().filter(|&&t| t != EMPTY_TILE).count()
    }

    /// Whether `cell` is one of the grid's.
    pub fn has_cell(&self, cell: [u32; 2]) -> bool {
        cell[0] < self.cells[0] && cell[1] < self.cells[1]
    }

    /// The tile at `cell`; `None` outside the grid.
    pub fn tile_at(&self, cell: [u32; 2]) -> Option<i32> {
        if !self.has_cell(cell) {
            return None;
        }
        let index = cell[1] as usize * self.cells[0] as usize + cell[0] as usize;
        self.tiles.get(index).copied()
    }

    /// The grid's +column and +row axes in the entity's own frame (the image's right and
    /// down).
    pub fn axes(&self) -> ([f64; 3], [f64; 3]) {
        self.plane.axes()
    }

    /// The centre of `cell` in the entity's own frame, unscaled metres from its position;
    /// `None` outside the grid.
    pub fn cell_centre(&self, cell: [u32; 2]) -> Option<[f64; 3]> {
        if !self.has_cell(cell) {
            return None;
        }
        let (right, down) = self.axes();
        let centre = DVec3::from(right) * (f64::from(cell[0]) + 0.5) * self.cell_m[0]
            + DVec3::from(down) * (f64::from(cell[1]) + 0.5) * self.cell_m[1];
        Some(centre.to_array())
    }

    /// The cell a point of the entity's own frame lies on (unscaled metres from its
    /// position): the cell round it, the nearest one; `None` beside the grid, or farther than
    /// `within_m` off the map's plane.
    pub fn cell_at(&self, local: [f64; 3], within_m: f64) -> Option<[u32; 2]> {
        let [x, y, z] = local;
        if ![x, y, z, within_m].iter().all(|v| v.is_finite()) {
            return None;
        }
        // Columns run along x; the rows along z on the ground and down (-y) on a wall; the
        // third axis is the plane's.
        let (row, off) = match self.plane {
            TilePlane::Ground => (z, y),
            TilePlane::Wall => (-y, z),
        };
        if off.abs() > within_m {
            return None;
        }
        self.cell_of(x, row)
    }

    /// The cell whose column and row hold `along_columns` and `along_rows` metres along the
    /// grid's axes; `None` beside the grid.
    fn cell_of(&self, along_columns: f64, along_rows: f64) -> Option<[u32; 2]> {
        let [cw, ch] = self.cell_m;
        if !(cw.is_finite() && cw > 0.0 && ch.is_finite() && ch > 0.0) {
            return None;
        }
        let c = along_columns / cw;
        let r = along_rows / ch;
        if c < 0.0 || r < 0.0 || c >= self.cells[0] as f64 || r >= self.cells[1] as f64 {
            return None;
        }
        Some([c as u32, r as u32])
    }

    /// The cell a world point lies on when the map is its entity's, at the entity's pose and
    /// scale: the point in the entity's own frame ([`TileMap::cell_at`]). `None` beside the
    /// grid, off the plane or at a number that is not one.
    pub fn cell_at_world(
        &self,
        entity: &Entity,
        point: [f64; 3],
        within_m: f64,
    ) -> Option<[u32; 2]> {
        let p = point;
        let position = entity.position;
        if !p.iter().chain(position.iter()).all(|v| v.is_finite()) {
            return None;
        }
        let scale = entity.scale;
        if !(scale.x.is_finite()
            && scale.x > 0.0
            && scale.y.is_finite()
            && scale.y > 0.0
            && scale.z.is_finite()
            && scale.z > 0.0)
        {
            return None;
        }
        let d = DVec3::new(p[0] - position[0], p[1] - position[1], p[2] - position[2]);
        let turn: DQuat = entity.orientation().quaternion();
        let local = turn.conjugate() * d;
        self.cell_at(
            [local.x / scale.x, local.y / scale.y, local.z / scale.z],
            within_m,
        )
    }

    /// The first tile that is not a frame of `sheet` (which has `frames` frames), with its
    /// index: negative below -1, or at or above the frame count.
    pub(crate) fn tile_out_of_range(&self, frames: u32) -> Option<(usize, i32)> {
        self.tiles
            .iter()
            .enumerate()
            .find(|(_, t)| **t < EMPTY_TILE || **t >= frames as i32)
            .map(|(i, t)| (i, *t))
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        if !is_sheet_name(&self.sheet) {
            return Err(ctx.invalid(
                "tilemap.sheet",
                format!(
                    "{:?}",
                    self.sheet
                        .chars()
                        .take(MAX_SHEET_NAME_CHARS + 8)
                        .collect::<String>()
                ),
                format!(
                    "it must name a sheet of the world's `sheets`: 1 to {MAX_SHEET_NAME_CHARS} \
                     ASCII letters, digits, `-` and `_`, such as \"town\" (sheet.add)"
                ),
            ));
        }
        for (axis, &v) in self.cells.iter().enumerate() {
            if v == 0 || v > TILEMAP_SIDE_MAX {
                return Err(ctx.invalid(
                    || format!("tilemap.cells[{axis}]"),
                    v,
                    format!("it must be a whole number from 1 to {TILEMAP_SIDE_MAX}"),
                ));
            }
        }
        let count = self.cells[0].saturating_mul(self.cells[1]);
        if count > TILEMAP_CELLS_MAX {
            return Err(ctx.invalid(
                "tilemap.cells",
                format!("{} x {}", self.cells[0], self.cells[1]),
                format!(
                    "a tile map holds at most {TILEMAP_CELLS_MAX} cells together ({} x {} is \
                     {count})",
                    self.cells[0], self.cells[1]
                ),
            ));
        }
        for (axis, &v) in self.cell_m.iter().enumerate() {
            ctx.range(
                || format!("tilemap.cell_m[{axis}]"),
                v,
                TILEMAP_CELL_MIN_M,
                TILEMAP_CELL_MAX_M,
                " metres",
            )?;
        }
        if self.tiles.len() != count as usize {
            return Err(ctx.invalid(
                "tilemap.tiles",
                format!("a list of {}", self.tiles.len()),
                format!(
                    "{} tiles for a {} x {} map (expected {count}); -1 for an empty cell",
                    self.tiles.len(),
                    self.cells[0],
                    self.cells[1]
                ),
            ));
        }
        if let Some((i, t)) = self
            .tiles
            .iter()
            .enumerate()
            .find(|(_, t)| **t < EMPTY_TILE)
        {
            return Err(ctx.invalid(
                || format!("tilemap.tiles[{i}]"),
                *t,
                "a tile is a frame of the sheet, or -1 for an empty cell",
            ));
        }
        for (channel, &c) in self.tint.iter().enumerate() {
            ctx.range(
                || format!("tilemap.tint[{channel}]"),
                f64::from(c),
                0.0,
                1.0,
                " (linear RGB)",
            )?;
        }
        ctx.range("tilemap.opacity", self.opacity, 0.0, 1.0, "")?;
        Ok(())
    }
}
