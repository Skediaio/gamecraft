//! Terrain recipes and the height field derived from them.

use crate::error::Ctx;
use crate::heightmap::{HEIGHTMAP_SIDE_MAX, HEIGHTMAP_SIDE_MIN};
use crate::limits::{
    GRID_SIDE_MAX, GRID_SIDE_MIN, MAX_COORDINATE_M, NOISE_FEATURE_MAX_M, NOISE_FEATURE_MIN_M,
    NOISE_OCTAVES_MAX, NOISE_OCTAVES_MIN, NOISE_RELIEF_MAX_M, NOISE_RELIEF_MIN_M,
    NOISE_ROUGHNESS_MAX, NOISE_ROUGHNESS_MIN, TERRAIN_CELL_MAX_M, TERRAIN_CELL_MIN_M,
    TERRAIN_MAX_SAMPLES_PER_SIDE, TERRAIN_MULTIPLE_TOLERANCE, TERRAIN_SIZE_MAX_M,
    TERRAIN_SIZE_MIN_M,
};
use crate::sculpt::{
    self, Grid, PaintRule, Rect, TerrainEdit, TerrainLayer, WEIGHT_SLOTS, eval_heights,
    eval_weights,
};
use crate::tiles::{all_tiles, tile_rect};
use crate::{GridHeights, Heightmap, WorldError};
use gamecraft_math::noise::fbm2;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::OnceLock;

/// Frequency ratio between successive noise octaves.
const NOISE_LACUNARITY: f64 = 2.0;

/// A list that copies are cheap to take of: a copy of the world shares the list with the
/// original until one of them changes it (then that one copies it: copy on write). The
/// window copies the world every frame, and the terrain's edits and rules are lists of
/// strings and numbers that nothing changes meanwhile. It reads and writes like a `Vec`.
/// So are the prefabs, the triggers and the scripts of a world (2026-12-23). Two lists that
/// are one are equal without a look at what they hold: a world is compared with its copy as
/// often as it is copied.
#[derive(Clone, Debug)]
pub struct Shared<T: Clone>(std::sync::Arc<Vec<T>>);

impl<T: Clone + PartialEq> PartialEq for Shared<T> {
    fn eq(&self, other: &Shared<T>) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0) || *self.0 == *other.0
    }
}

impl<T: Clone + Serialize> Serialize for Shared<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.as_slice().serialize(serializer)
    }
}

impl<'de, T: Clone + Deserialize<'de>> Deserialize<'de> for Shared<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Vec::<T>::deserialize(deserializer).map(Shared::from)
    }
}

impl<T: Clone> Shared<T> {
    /// Whether the list holds nothing.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl<T: Clone> Default for Shared<T> {
    fn default() -> Self {
        Shared(std::sync::Arc::new(Vec::new()))
    }
}

impl<T: Clone> From<Vec<T>> for Shared<T> {
    fn from(list: Vec<T>) -> Self {
        Shared(std::sync::Arc::new(list))
    }
}

impl<T: Clone> std::ops::Deref for Shared<T> {
    type Target = Vec<T>;
    fn deref(&self) -> &Vec<T> {
        &self.0
    }
}

impl<T: Clone> std::ops::DerefMut for Shared<T> {
    fn deref_mut(&mut self) -> &mut Vec<T> {
        std::sync::Arc::make_mut(&mut self.0)
    }
}

impl<T: Clone> PartialEq<Vec<T>> for Shared<T>
where
    T: PartialEq,
{
    fn eq(&self, other: &Vec<T>) -> bool {
        *self.0 == *other
    }
}

impl<'a, T: Clone> IntoIterator for &'a Shared<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}

impl<T: Clone> FromIterator<T> for Shared<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        Shared(std::sync::Arc::new(iter.into_iter().collect()))
    }
}

/// The terrain recipe: a square of side `size_m` centred on the origin (x and z from
/// `-size_m / 2` to `+size_m / 2`), sampled every `cell_m`, its heights from `source` changed
/// by `edits` in order, and its painted `layers` (see [`crate::sculpt`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Terrain {
    /// Side of the square, metres, 8 to 16384; a whole multiple of `cell_m`.
    pub size_m: f64,
    /// Distance between height samples, metres, 0.25 to 64. At most 2049 samples per side.
    pub cell_m: f64,
    /// Where the heights come from.
    pub source: TerrainSource,
    /// The painted materials, at most 8; the first covers what nothing else paints. None: the
    /// renderer shades by slope.
    #[serde(default, skip_serializing_if = "Shared::is_empty")]
    pub layers: Shared<TerrainLayer>,
    /// Automatic paint rules, applied in order before the paint edits.
    #[serde(default, skip_serializing_if = "Shared::is_empty")]
    pub paint_rules: Shared<PaintRule>,
    /// Sculpt and paint edits, applied in order over the source.
    #[serde(default, skip_serializing_if = "Shared::is_empty")]
    pub edits: Shared<TerrainEdit>,
    /// What its ground is made of where a projectile meets it: the name of a material of the
    /// world's `materials` ([`crate::Material`]). The ground has no far side to go through: a
    /// round stops in it, and at a grazing angle it bounces off it when the material says so.
    /// Left out: the ground stops every round. Not written when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
}

fn default_relief_m() -> f64 {
    40.0
}

fn default_feature_m() -> f64 {
    200.0
}

fn default_octaves() -> u32 {
    5
}

fn default_roughness() -> f64 {
    0.5
}

/// Where a terrain's heights come from. In JSON the `kind` field names the variant.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum TerrainSource {
    /// Level ground.
    Flat {
        /// Height of the ground, metres. Default 0.
        #[serde(default)]
        height_m: f64,
    },
    /// Rolling land from fractal value noise:
    /// `height = relief_m / 2 * fbm2(seed, x / feature_m, z / feature_m, octaves, 2, roughness)`
    /// at world x, z, so the height stays within `relief_m / 2` of 0.
    Noise {
        /// Seed of the noise. Default 0.
        #[serde(default)]
        seed: u64,
        /// Peak-to-trough height range, metres, 0 to 5000. Default 40.
        #[serde(default = "default_relief_m")]
        relief_m: f64,
        /// Size of the largest features, metres, 1 to 100000. Default 200.
        #[serde(default = "default_feature_m")]
        feature_m: f64,
        /// Layers of detail, 1 to 10. Default 5.
        #[serde(default = "default_octaves")]
        octaves: u32,
        /// Amplitude ratio between successive layers, 0 (smooth) to 1 (rough). Default 0.5.
        #[serde(default = "default_roughness")]
        roughness: f64,
    },
    /// Real ground as a control grid: a square of `rows` by `cols` height nodes spanning the
    /// whole terrain, reduced from elevation data. Node (col, row) lies at world
    /// `x = -size_m / 2 + col * size_m / (cols - 1)`,
    /// `z = -size_m / 2 + row * size_m / (rows - 1)`; `cell_m` only sets the sampling of the
    /// built field. Heights are interpolated bilinearly; outside the square the edge nodes
    /// hold.
    /// Real ground at full resolution: a heightmap of `cols` by `rows` samples, handed to
    /// the world by the host ([`Heightmap`]; in JSON only `cols`, `rows` and the `content`
    /// hash appear: the samples are too many for the text). Sample `(c, r)` lies as a grid
    /// node, `size_m / (cols - 1)` metres apart; heights are interpolated bilinearly and the
    /// edge samples hold outside. Sculpt edits and paint lie over it as over any source, so
    /// baked features belong in the heightmap.
    Heightmap {
        /// Samples along x, 2 to 2049.
        cols: u32,
        /// Samples along z, 2 to 2049.
        rows: u32,
        /// The hash of the samples, sixteen lowercase hexadecimal digits
        /// ([`Heightmap::content_text`]).
        content: String,
        /// The samples, handed over by the host; never written to the document.
        #[serde(skip)]
        tiles: Heightmap,
    },
    Grid {
        /// Nodes along x, 2 to 513.
        cols: u32,
        /// Nodes along z, 2 to 513.
        rows: u32,
        /// The height of every node, metres, row-major: index `row * cols + col`. Exactly
        /// `cols * rows` numbers, each finite and within ±1000000. Shared between copies of
        /// the terrain.
        heights: GridHeights,
    },
}

impl Default for Terrain {
    /// Level ground at 0 m, 256 m across at 2 m cells, without layers, rules or edits.
    fn default() -> Terrain {
        Terrain::new(256.0, 2.0, TerrainSource::Flat { height_m: 0.0 })
    }
}

impl TerrainSource {
    /// `flat`, `noise`, `grid` or `heightmap`: the name of the kind.
    pub fn kind(&self) -> &'static str {
        match self {
            TerrainSource::Flat { .. } => "flat",
            TerrainSource::Noise { .. } => "noise",
            TerrainSource::Grid { .. } => "grid",
            TerrainSource::Heightmap { .. } => "heightmap",
        }
    }
}

impl Terrain {
    /// A terrain of `source` without layers, rules or edits.
    pub fn new(size_m: f64, cell_m: f64, source: TerrainSource) -> Terrain {
        Terrain {
            size_m,
            cell_m,
            source,
            layers: Vec::new().into(),
            paint_rules: Vec::new().into(),
            edits: Vec::new().into(),
            material: None,
        }
    }

    /// Checks the terrain's limits (see [`crate::limits`]): every number finite and in range,
    /// `size_m` a whole multiple of `cell_m`, at most 2049 samples per side, and the layers,
    /// paint rules and edits (every layer they name exists, and building them stays within
    /// [`crate::limits::TERRAIN_EDIT_WORK_MAX`]). Never allocates more than the edit list.
    pub fn validate(&self) -> Result<(), WorldError> {
        self.grid().map(|_| ())
    }

    /// The grid, after checking every rule.
    pub(crate) fn grid(&self) -> Result<Grid, WorldError> {
        let cells = self.cells()?;
        let samples = cells.saturating_add(1);
        let half = self.size_m / 2.0;
        let grid = Grid {
            cols: samples,
            rows: samples,
            cell: self.cell_m,
            min: [-half, -half],
        };
        sculpt::validate(&self.layers, &self.paint_rules, &self.edits, &grid)?;
        if let Some(name) = &self.material
            && !crate::material::is_material_name(name)
        {
            return Err(Ctx::WORLD.invalid(
                "terrain.material",
                name,
                format!(
                    "it must name a material: 1 to {} ASCII letters, digits, `-` and `_`, such \
                     as \"sand\"; the name is an entry of the world's `materials`",
                    crate::limits::MAX_MATERIAL_NAME_CHARS
                ),
            ));
        }
        Ok(grid)
    }

    /// The number of cells per side, after checking every rule.
    pub(crate) fn cells(&self) -> Result<usize, WorldError> {
        let ctx = Ctx::WORLD;
        ctx.range(
            "terrain.size_m",
            self.size_m,
            TERRAIN_SIZE_MIN_M,
            TERRAIN_SIZE_MAX_M,
            " metres",
        )?;
        ctx.range(
            "terrain.cell_m",
            self.cell_m,
            TERRAIN_CELL_MIN_M,
            TERRAIN_CELL_MAX_M,
            " metres",
        )?;
        // Both are in range, so the ratio is at most 65536 and the casts are exact.
        let ratio = self.size_m / self.cell_m;
        let cells = ratio.round();
        let max_cells = TERRAIN_MAX_SAMPLES_PER_SIDE.saturating_sub(1);
        if cells > max_cells as f64 {
            return Err(WorldError::TerrainTooLarge {
                size_m: self.size_m,
                cell_m: self.cell_m,
                samples: cells as u64 + 1,
                max: TERRAIN_MAX_SAMPLES_PER_SIDE,
                fitting_cell_m: self.size_m / max_cells as f64,
            });
        }
        if cells < 1.0 || (ratio - cells).abs() > TERRAIN_MULTIPLE_TOLERANCE * ratio {
            let lower = (ratio.floor()).max(1.0);
            let upper = ratio.ceil().min(max_cells as f64);
            return Err(ctx.invalid(
                "terrain.cell_m",
                self.cell_m,
                format!(
                    "terrain.size_m {} must be a whole multiple of it; use cell_m {} or {} \
                     (or change size_m)",
                    self.size_m,
                    self.size_m / upper,
                    self.size_m / lower
                ),
            ));
        }
        match self.source {
            TerrainSource::Flat { height_m } => {
                ctx.range(
                    "terrain.source.height_m",
                    height_m,
                    -MAX_COORDINATE_M,
                    MAX_COORDINATE_M,
                    " metres",
                )?;
            }
            TerrainSource::Noise {
                seed: _,
                relief_m,
                feature_m,
                octaves,
                roughness,
            } => {
                ctx.range(
                    "terrain.source.relief_m",
                    relief_m,
                    NOISE_RELIEF_MIN_M,
                    NOISE_RELIEF_MAX_M,
                    " metres",
                )?;
                ctx.range(
                    "terrain.source.feature_m",
                    feature_m,
                    NOISE_FEATURE_MIN_M,
                    NOISE_FEATURE_MAX_M,
                    " metres",
                )?;
                if !(NOISE_OCTAVES_MIN..=NOISE_OCTAVES_MAX).contains(&octaves) {
                    return Err(ctx.invalid(
                        "terrain.source.octaves",
                        octaves,
                        format!("it must be from {NOISE_OCTAVES_MIN} to {NOISE_OCTAVES_MAX}"),
                    ));
                }
                ctx.range(
                    "terrain.source.roughness",
                    roughness,
                    NOISE_ROUGHNESS_MIN,
                    NOISE_ROUGHNESS_MAX,
                    "",
                )?;
            }
            TerrainSource::Heightmap {
                ref cols,
                ref rows,
                ref content,
                ..
            } => {
                for (field, n) in [
                    ("terrain.source.cols", *cols),
                    ("terrain.source.rows", *rows),
                ] {
                    if !(HEIGHTMAP_SIDE_MIN..=HEIGHTMAP_SIDE_MAX).contains(&n) {
                        return Err(ctx.invalid(
                            field,
                            n,
                            format!("it must be from {HEIGHTMAP_SIDE_MIN} to {HEIGHTMAP_SIDE_MAX}"),
                        ));
                    }
                }
                let hex = content.len() == 16
                    && content
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
                if !hex {
                    return Err(ctx.invalid(
                        "terrain.source.content",
                        content,
                        "it must be the hash of the heightmap's samples, sixteen lowercase \
                         hexadecimal digits as terrain.import writes it",
                    ));
                }
            }
            TerrainSource::Grid {
                ref cols,
                ref rows,
                ref heights,
            } => {
                if !(GRID_SIDE_MIN..=GRID_SIDE_MAX).contains(cols) {
                    return Err(ctx.invalid(
                        "terrain.source.cols",
                        cols,
                        format!("it must be from {GRID_SIDE_MIN} to {GRID_SIDE_MAX}"),
                    ));
                }
                if !(GRID_SIDE_MIN..=GRID_SIDE_MAX).contains(rows) {
                    return Err(ctx.invalid(
                        "terrain.source.rows",
                        rows,
                        format!("it must be from {GRID_SIDE_MIN} to {GRID_SIDE_MAX}"),
                    ));
                }
                // Both sides are in range, so the product cannot overflow; and
                // GRID_SAMPLES_MAX is GRID_SIDE_MAX squared (limits.rs), so it stays within
                // that too. Check the length before looking at any height.
                let count = *cols as usize * *rows as usize;
                if heights.len() != count {
                    return Err(ctx.invalid(
                        "terrain.source.heights",
                        heights.len(),
                        format!("it must hold exactly {count} heights ({cols} x {rows})"),
                    ));
                }
                for (i, h) in heights.iter().enumerate() {
                    if !h.is_finite() || h.abs() > MAX_COORDINATE_M {
                        return Err(ctx.invalid(
                            "terrain.source.heights",
                            h,
                            format!(
                                "heights[{i}] must be a finite number from {} to {} metres",
                                -MAX_COORDINATE_M, MAX_COORDINATE_M
                            ),
                        ));
                    }
                }
            }
        }
        Ok(cells as usize)
    }

    /// The height at world `x`, `z` according to the source (no grid, no edits).
    pub(crate) fn source_height(&self, x: f64, z: f64) -> f64 {
        match self.source {
            TerrainSource::Flat { height_m } => height_m,
            TerrainSource::Noise {
                seed,
                relief_m,
                feature_m,
                octaves,
                roughness,
            } => {
                relief_m / 2.0
                    * fbm2(
                        seed,
                        x / feature_m,
                        z / feature_m,
                        octaves,
                        NOISE_LACUNARITY,
                        roughness,
                    )
            }
            TerrainSource::Grid {
                cols,
                rows,
                ref heights,
            } => grid_height(self.size_m, cols, rows, heights, x, z),
            TerrainSource::Heightmap {
                cols,
                rows,
                ref tiles,
                ..
            } => bilinear(self.size_m, cols as usize, rows as usize, x, z, |c, r| {
                tiles.sample(c as u32, r as u32)
            }),
        }
    }

    /// The heightmap's samples when the source is one; `None` for any other source.
    pub fn heightmap(&self) -> Option<&Heightmap> {
        match &self.source {
            TerrainSource::Heightmap { tiles, .. } => Some(tiles),
            _ => None,
        }
    }

    /// Whether the source is a heightmap whose samples the host has not handed over yet.
    pub fn needs_samples(&self) -> bool {
        matches!(self.source, TerrainSource::Heightmap { ref tiles, .. } if tiles.is_empty())
    }

    /// Hands over the heightmap's samples (the host reads them from the project). They must
    /// be what the document names: the same `cols` and `rows` and the same hash of their
    /// content. The document's text does not change. An error for another source, or for
    /// samples of another heightmap.
    pub fn set_heightmap(&mut self, tiles: Heightmap) -> Result<(), WorldError> {
        let TerrainSource::Heightmap {
            cols,
            rows,
            content,
            tiles: own,
        } = &mut self.source
        else {
            return Err(WorldError::Invalid {
                entity: None,
                field: "terrain.source".into(),
                value: self.source.kind().into(),
                expected: "a heightmap, to hand its samples over; terrain.set with kind \
                          \"heightmap\" makes one"
                    .into(),
            });
        };
        let said = Heightmap::content_text(tiles.content_hash());
        if tiles.cols() != *cols || tiles.rows() != *rows || said != *content {
            return Err(WorldError::Invalid {
                entity: None,
                field: "terrain.source.content".into(),
                value: format!("{said} ({} x {})", tiles.cols(), tiles.rows()),
                expected: format!(
                    "the content the document names, {content} ({cols} x {rows}); import the \
                     heightmap again, or name the one these samples belong to"
                ),
            });
        }
        *own = tiles;
        Ok(())
    }

    /// Builds the height field: validates, then samples the source at every grid node, applies
    /// the edits in order and derives the layer weights.
    ///
    /// Node (col, row) lies at world `x = -size_m / 2 + col * cell_m`,
    /// `z = -size_m / 2 + row * cell_m`. The heights depend on the world coordinates only, so
    /// a larger terrain extends the same land.
    pub fn build(&self) -> Result<HeightField, WorldError> {
        let grid = self.grid()?;
        if self.needs_samples() {
            return Err(WorldError::Invalid {
                entity: None,
                field: "terrain.source".into(),
                value: "heightmap".into(),
                expected: "a heightmap needs its samples, which the host hands to the world \
                          from the project's terrain/heightmap folder; terrain.import makes them"
                    .into(),
            });
        }
        let all = grid.all();
        let heights: Vec<f32> =
            eval_heights(&self.edits, &grid, all, |x, z| self.source_height(x, z))
                .into_iter()
                .map(|h| h as f32)
                .collect();
        let mut field = HeightField {
            cols: grid.cols,
            rows: grid.rows,
            cell_m: grid.cell,
            min: grid.min,
            heights,
            layers: 0,
            weights: Vec::new(),
            tops: Tops::default(),
        };
        if !self.layers.is_empty() {
            field.layers = self.layers.len();
            field.weights = vec![[0u8; WEIGHT_SLOTS]; field.heights.len()];
            // Tile by tile: the weights are worked out in f64 shares, eight per sample.
            for tile in crate::tiles::all_tiles(&grid) {
                let rect = crate::tiles::tile_rect(&grid, tile);
                let w = eval_weights(
                    &self.layers,
                    &self.paint_rules,
                    &self.edits,
                    &grid,
                    &field.heights,
                    rect,
                );
                field.put_weights(rect, &w);
            }
        }
        Ok(field)
    }

    /// The height field of this terrain, rebuilt from `field`, the height field of `previous`,
    /// in the tiles the difference touches only (see [`crate::tiles`]). Bit for bit what
    /// [`Terrain::build`] gives. A different size, cell or source, or a `field` of another
    /// grid, builds everything.
    pub fn rebuild(&self, previous: &Terrain, field: &HeightField) -> Result<Rebuilt, WorldError> {
        let grid = self.grid()?;
        let tiles = crate::tiles::tile_count(&grid);
        let total = tiles[0].saturating_mul(tiles[1]);
        let same_grid = self.size_m == previous.size_m
            && self.cell_m == previous.cell_m
            && self.source == previous.source
            && field.cols == grid.cols
            && field.rows == grid.rows
            && field.cell_m == grid.cell
            && field.min == grid.min
            && field.layers == previous.layers.len();
        if !same_grid {
            return Ok(Rebuilt {
                field: self.build()?,
                tiles: crate::tiles::all_tiles(&grid),
                tiles_total: total,
            });
        }
        let dirty = crate::tiles::dirty(previous, self, &grid);
        let mut out = field.clone();
        for &tile in &dirty.heights {
            let rect = crate::tiles::tile_rect(&grid, tile);
            let h = eval_heights(&self.edits, &grid, rect, |x, z| self.source_height(x, z));
            out.put_heights(rect, &h);
        }
        if self.layers.is_empty() {
            out.layers = 0;
            out.weights = Vec::new();
        } else {
            if out.weights.len() != out.heights.len() {
                out.weights = vec![[0u8; WEIGHT_SLOTS]; out.heights.len()];
            }
            out.layers = self.layers.len();
            for &tile in &dirty.weights {
                let rect = crate::tiles::tile_rect(&grid, tile);
                let w = eval_weights(
                    &self.layers,
                    &self.paint_rules,
                    &self.edits,
                    &grid,
                    &out.heights,
                    rect,
                );
                out.put_weights(rect, &w);
            }
        }
        let mut tiles: Vec<[usize; 2]> = dirty.heights;
        tiles.extend(dirty.weights);
        tiles.sort_unstable();
        tiles.dedup();
        Ok(Rebuilt {
            field: out,
            tiles,
            tiles_total: total,
        })
    }

    /// The index of the layer named `name`.
    pub fn layer_index(&self, name: &str) -> Option<usize> {
        self.layers.iter().position(|l| l.name == name)
    }
}

/// A rectangle of the ground plane, metres, that holds every point whose ground moved between
/// two fields of one grid ([`HeightField::moved_from`]): `min` and `max` are its corners, and
/// both lie on it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MovedRect {
    /// The corner with the smallest coordinates, `[x, z]`.
    pub min: [f64; 2],
    /// The corner with the largest coordinates, `[x, z]`.
    pub max: [f64; 2],
}

impl MovedRect {
    /// Whether the point of the ground plane lies in the rectangle, corners included.
    pub fn contains(&self, x: f64, z: f64) -> bool {
        x >= self.min[0] && x <= self.max[0] && z >= self.min[1] && z <= self.max[1]
    }
}

/// A height field rebuilt from an earlier one ([`Terrain::rebuild`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Rebuilt {
    /// The new height field.
    pub field: HeightField,
    /// The tiles `[x, z]` whose heights or weights were computed again, in order.
    pub tiles: Vec<[usize; 2]>,
    /// How many tiles the terrain has.
    pub tiles_total: usize,
}

/// The ground as a grid of height samples, derived from a [`Terrain`] by [`Terrain::build`].
///
/// Samples are stored row-major: index `row * cols + col`, columns along +x and rows along
/// +z, node (col, row) at world `min + (col, row) * cell_m`.
///
/// **The surface is made of triangles.** Each cell is split along the diagonal from sample
/// (col, row) to sample (col + 1, row + 1): one triangle holds (col, row), (col + 1, row) and
/// (col + 1, row + 1), the other (col, row), (col, row + 1) and (col + 1, row + 1). The
/// renderer draws exactly these triangles, so the ground a character stands on is the ground
/// that is drawn. [`HeightField::height_at`], [`HeightField::normal_at`] and
/// [`HeightField::raycast`] all answer for this triangle surface.
#[derive(Clone, Debug, PartialEq)]
pub struct HeightField {
    cols: usize,
    rows: usize,
    cell_m: f64,
    min: [f64; 2],
    heights: Vec<f32>,
    /// How many layers the weights hold (0: no weights).
    layers: usize,
    /// Per sample the weights of up to eight layers, summing to 255; empty without layers.
    weights: Vec<[u8; WEIGHT_SLOTS]>,
    /// How high the ground reaches, block by block: what [`HeightField::raycast`] asks first.
    tops: Tops,
}

/// Cells along a side of a block of [`Tops`].
const TOP_CELLS: usize = 16;

/// How far above the highest ground under it a line must pass to be let through without a look
/// at the cells, metres: far more than the rounding of a height.
const TOP_MARGIN_M: f64 = 0.001;

/// For every block of [`TOP_CELLS`] by [`TOP_CELLS`] cells a height no sample of it is above,
/// row-major; worked out at the first ray. A sample that is written raises its blocks and never
/// lowers them. It follows from the heights and only saves work, so two fields are the same
/// whatever it holds.
#[derive(Clone, Debug, Default)]
struct Tops(OnceLock<Vec<f32>>);

impl PartialEq for Tops {
    fn eq(&self, _: &Tops) -> bool {
        true
    }
}

/// The blocks along one axis that hold sample `i`: one, or two on their shared edge.
fn top_blocks(i: usize) -> std::ops::RangeInclusive<usize> {
    i.saturating_sub(1) / TOP_CELLS..=i / TOP_CELLS
}

impl Tops {
    /// The sample (`col`, `row`) of a field `cols` wide is `height` now.
    fn raise(&mut self, cols: usize, col: usize, row: usize, height: f32) {
        if let Some(tops) = self.0.get_mut() {
            raise_blocks(tops, cols, col, row, height);
        }
    }
}

/// Blocks along x of a field `cols` samples wide.
fn tops_wide(cols: usize) -> usize {
    cols / TOP_CELLS + 1
}

/// Lifts the blocks that hold the sample (`col`, `row`) to at least `height`.
fn raise_blocks(tops: &mut [f32], cols: usize, col: usize, row: usize, height: f32) {
    for block_row in top_blocks(row) {
        for block_col in top_blocks(col) {
            if let Some(top) = tops.get_mut(block_row * tops_wide(cols) + block_col) {
                *top = top.max(height);
            }
        }
    }
}

/// Where a point falls in the grid: its cell and its position inside it, 0 to 1 per axis.
#[derive(Clone, Copy, Debug)]
struct CellPoint {
    col: usize,
    row: usize,
    fu: f64,
    fv: f64,
}

/// The triangle under a point: its height there and its slopes, in metres per metre.
#[derive(Clone, Copy, Debug)]
struct Facet {
    height: f64,
    slope_x: f64,
    slope_z: f64,
}

impl HeightField {
    /// Samples along x (cells + 1).
    pub fn cols(&self) -> usize {
        self.cols
    }

    /// Samples along z (cells + 1).
    pub fn rows(&self) -> usize {
        self.rows
    }

    /// Distance between samples, metres.
    pub fn cell_m(&self) -> f64 {
        self.cell_m
    }

    /// World `[x, z]` of sample (0, 0), the corner with the smallest coordinates.
    pub fn min(&self) -> [f64; 2] {
        self.min
    }

    /// World `[x, z]` of the last sample, the corner with the largest coordinates.
    pub fn max(&self) -> [f64; 2] {
        let [x, z] = self.min;
        [
            x + self.cols.saturating_sub(1) as f64 * self.cell_m,
            z + self.rows.saturating_sub(1) as f64 * self.cell_m,
        ]
    }

    /// All heights, metres, row-major: index `row * cols + col`.
    pub fn heights(&self) -> &[f32] {
        &self.heights
    }

    /// The height of sample (`col`, `row`), or `None` outside the grid.
    pub fn sample(&self, col: usize, row: usize) -> Option<f32> {
        if col >= self.cols || row >= self.rows {
            return None;
        }
        let index = row.checked_mul(self.cols)?.checked_add(col)?;
        self.heights.get(index).copied()
    }

    /// The unit upward vertex normal at sample (`col`, `row`), from central differences of the
    /// neighbouring samples (one-sided at the border); +Y where it cannot be computed. The
    /// renderer shades the terrain with these, and a road lying on it with the same.
    pub fn sample_normal(&self, col: usize, row: usize) -> [f64; 3] {
        let h = |c: usize, r: usize| self.sample(c, r).map_or(0.0, f64::from);
        let cell = self.cell_m;
        let (c0, c1) = (
            col.saturating_sub(1),
            (col + 1).min(self.cols.saturating_sub(1)),
        );
        let (r0, r1) = (
            row.saturating_sub(1),
            (row + 1).min(self.rows.saturating_sub(1)),
        );
        let dx = if c1 > c0 {
            (h(c1, row) - h(c0, row)) / ((c1 - c0) as f64 * cell)
        } else {
            0.0
        };
        let dz = if r1 > r0 {
            (h(col, r1) - h(col, r0)) / ((r1 - r0) as f64 * cell)
        } else {
            0.0
        };
        let v = [-dx, 1.0, -dz];
        let len = (dx * dx + 1.0 + dz * dz).sqrt();
        if len.is_finite() && len > 0.0 {
            v.map(|c| c / len)
        } else {
            [0.0, 1.0, 0.0]
        }
    }

    /// How many painted layers the terrain has (0: none, the weights are empty).
    pub fn layer_count(&self) -> usize {
        self.layers
    }

    /// Per sample, row-major like [`HeightField::heights`], the weights of the terrain's
    /// layers (unused slots 0), summing to 255. Empty when the terrain has no layers.
    pub fn weights(&self) -> &[[u8; WEIGHT_SLOTS]] {
        &self.weights
    }

    /// The layer weights of sample (`col`, `row`); `None` outside the grid or without layers.
    pub fn weight(&self, col: usize, row: usize) -> Option<[u8; WEIGHT_SLOTS]> {
        if col >= self.cols || row >= self.rows {
            return None;
        }
        let index = row.checked_mul(self.cols)?.checked_add(col)?;
        self.weights.get(index).copied()
    }

    /// The layer weights at world `x`, `z`: those of the nearest sample. `None` outside the
    /// terrain, for non-finite input or without layers.
    pub fn weight_at(&self, x: f64, z: f64) -> Option<[u8; WEIGHT_SLOTS]> {
        let p = self.locate(x, z)?;
        let col = p.col + usize::from(p.fu >= 0.5);
        let row = p.row + usize::from(p.fv >= 0.5);
        self.weight(col, row)
    }

    /// The index of the terrain layer that covers world `x`, `z` most: the one with the
    /// greatest weight at the nearest sample, the first of equal weights; `None` outside the
    /// terrain, without layers, or where every weight is 0 (nothing painted).
    pub fn top_layer_at(&self, x: f64, z: f64) -> Option<usize> {
        let weights = self.weight_at(x, z)?;
        let (index, top) = weights
            .iter()
            .enumerate()
            .max_by_key(|&(i, w)| (*w, usize::MAX - i))?;
        (index < self.layers && *top > 0).then_some(index)
    }

    /// Writes `values` (row-major over `rect`) into the heights.
    pub(crate) fn put_heights(&mut self, rect: Rect, values: &[f64]) {
        let cols = self.cols;
        for ((c, r), v) in rect_samples(rect).zip(values) {
            if let Some(slot) = self.heights.get_mut(r * cols + c) {
                *slot = *v as f32;
                self.tops.raise(cols, c, r, *v as f32);
            }
        }
    }

    /// Takes the heights and the weights of the samples of `rect` from `other`, a field of
    /// the same grid (samples outside either are skipped).
    pub(crate) fn copy_tile(&mut self, other: &HeightField, rect: Rect) {
        for (c, r) in rect_samples(rect) {
            if let (Some(slot), Some(v)) = (
                row_col_mut(&mut self.heights, self.cols, c, r),
                other.sample(c, r),
            ) {
                *slot = v;
                self.tops.raise(self.cols, c, r, v);
            }
            if self.weights.len() == self.heights.len()
                && let (Some(slot), Some(v)) = (
                    row_col_mut(&mut self.weights, self.cols, c, r),
                    other.weight(c, r),
                )
            {
                *slot = v;
            }
        }
    }

    /// Writes one sample's height, metres; a non-finite value or a sample outside the grid
    /// changes nothing.
    pub(crate) fn set_sample(&mut self, col: usize, row: usize, height: f64) {
        if !height.is_finite() {
            return;
        }
        let index = row.checked_mul(self.cols).and_then(|i| i.checked_add(col));
        if let Some(slot) = index.and_then(|i| self.heights.get_mut(i)) {
            *slot = height as f32;
            self.tops.raise(self.cols, col, row, height as f32);
        }
    }

    /// Writes one sample's layer weights; a sample outside the grid, or a field without
    /// layers, changes nothing.
    pub(crate) fn set_weight(&mut self, col: usize, row: usize, weight: [u8; WEIGHT_SLOTS]) {
        if self.weights.len() != self.heights.len() {
            return;
        }
        let index = row.checked_mul(self.cols).and_then(|i| i.checked_add(col));
        if let Some(slot) = index.and_then(|i| self.weights.get_mut(i)) {
            *slot = weight;
        }
    }

    /// Writes `values` (row-major over `rect`) into the weights.
    pub(crate) fn put_weights(&mut self, rect: Rect, values: &[[u8; WEIGHT_SLOTS]]) {
        let cols = self.cols;
        for ((c, r), v) in rect_samples(rect).zip(values) {
            if let Some(slot) = self.weights.get_mut(r * cols + c) {
                *slot = *v;
            }
        }
    }

    /// Where the ground moved from `before` to this field, for what else is derived from the
    /// ground and kept up to date in place, as the water on it is (`gamecraft_sim`'s `runoff`):
    /// for each tile of `tiles`, the tiles whose heights or weights were computed again to
    /// make this field ([`crate::Ground::tiles`]; every tile of the grid when the list is
    /// empty), the bounding rectangle of the samples whose height or weights differ from
    /// `before`, grown by one cell on every side. A sample carries the four facets round it:
    /// inside that rectangle the ground may be another height than it was, and outside it is
    /// the same. One rectangle over the whole field when the two are not fields of one grid
    /// (another cell, another size, another corner, other layers), or when the tiles are not
    /// the fields' to compare: everything moved then. The tiles are visited in order and a
    /// tile named twice is looked at once. Nothing differs: nothing is named.
    pub fn moved_from(&self, before: &HeightField, tiles: &[[usize; 2]]) -> Vec<MovedRect> {
        let whole = MovedRect {
            min: self.min,
            max: self.max(),
        };
        if self.cols != before.cols
            || self.rows != before.rows
            || self.cell_m != before.cell_m
            || self.min != before.min
            || self.layers != before.layers
            || self.heights.len() != before.heights.len()
            || self.weights.len() != before.weights.len()
        {
            return vec![whole];
        }
        let grid = Grid {
            cols: self.cols,
            rows: self.rows,
            cell: self.cell_m,
            min: self.min,
        };
        let tiles: BTreeSet<[usize; 2]> = if tiles.is_empty() {
            all_tiles(&grid).into_iter().collect()
        } else {
            tiles.iter().copied().collect()
        };
        let (cols, cell, [x0, z0]) = (self.cols, self.cell_m, self.min);
        let mut out = Vec::new();
        for tile in tiles {
            let rect = tile_rect(&grid, tile);
            let mut moved: Option<Rect> = None;
            for (c, r) in rect_samples(rect) {
                let i = r.saturating_mul(cols).saturating_add(c);
                let same = |now: &[f32], was: &[f32]| matches!((now.get(i), was.get(i)), (Some(a), Some(b)) if a == b);
                let height_same = same(&self.heights, &before.heights);
                // No weights on either side is no difference (a terrain without layers).
                let weights_same = match (self.weights.get(i), before.weights.get(i)) {
                    (Some(a), Some(b)) => a == b,
                    (None, None) => true,
                    _ => false,
                };
                if height_same && weights_same {
                    continue;
                }
                moved = Some(match moved {
                    Some(m) => Rect {
                        c0: m.c0.min(c),
                        r0: m.r0.min(r),
                        c1: m.c1.max(c),
                        r1: m.r1.max(r),
                    },
                    None => Rect {
                        c0: c,
                        r0: r,
                        c1: c,
                        r1: r,
                    },
                });
            }
            if let Some(m) = moved {
                // Grown by the cell: a sample carries the facets round it.
                let (c0, r0, c1, r1) = (m.c0 as f64, m.r0 as f64, m.c1 as f64, m.r1 as f64);
                out.push(MovedRect {
                    min: [x0 + (c0 - 1.0) * cell, z0 + (r0 - 1.0) * cell],
                    max: [x0 + (c1 + 1.0) * cell, z0 + (r1 + 1.0) * cell],
                });
            }
        }
        out
    }

    /// An empty field of `grid` with `layers` layers, to fill tile by tile.
    pub(crate) fn blank(grid: &Grid, layers: usize) -> HeightField {
        let n = grid.cols.saturating_mul(grid.rows);
        HeightField {
            cols: grid.cols,
            rows: grid.rows,
            cell_m: grid.cell,
            min: grid.min,
            heights: vec![0.0; n],
            layers,
            weights: if layers == 0 {
                Vec::new()
            } else {
                vec![[0u8; WEIGHT_SLOTS]; n]
            },
            tops: Tops::default(),
        }
    }

    /// The lowest and highest sample, metres.
    pub fn height_range(&self) -> (f32, f32) {
        let mut it = self.heights.iter().copied();
        let first = it.next().unwrap_or(0.0);
        it.fold((first, first), |(lo, hi), h| (lo.min(h), hi.max(h)))
    }

    /// Whether the segment between two points over the field stays above all the ground under
    /// it by the blocks of [`Tops`]: then no ray along it meets the ground. `false` says
    /// nothing.
    fn passes_over(&self, [from, to]: [[f64; 3]; 2]) -> bool {
        let tops = self.tops.0.get_or_init(|| {
            let blocks = tops_wide(self.cols) * tops_wide(self.rows);
            let mut tops = vec![f32::NEG_INFINITY; blocks];
            for (i, height) in self.heights.iter().enumerate() {
                raise_blocks(&mut tops, self.cols, i % self.cols, i / self.cols, *height);
            }
            tops
        });
        // The block column (or row) under a coordinate; the far edge belongs to the last cell.
        let block = |v: f64, min: f64, samples: usize| {
            let cell = ((v - min) / self.cell_m).max(0.0) as usize;
            cell.min(samples.saturating_sub(2)) / TOP_CELLS
        };
        let wide = tops_wide(self.cols);
        let run = (to[0] - from[0]).abs().max((to[2] - from[2]).abs());
        // Pieces no longer than a block, each against every block its ends span.
        let pieces = (run / (self.cell_m * TOP_CELLS as f64)).ceil().max(1.0);
        if pieces.is_nan() || pieces > TERRAIN_MAX_SAMPLES_PER_SIDE as f64 {
            return false;
        }
        let point = |k: f64| {
            let share = k / pieces;
            [0, 1, 2].map(|axis: usize| match (from.get(axis), to.get(axis)) {
                (Some(a), Some(b)) => a + (b - a) * share,
                _ => f64::NAN,
            })
        };
        // A coordinate on a grid line may round to either side of it.
        let slack = self.cell_m * 1e-6;
        (0..pieces as usize).all(|k| {
            let ([ax, ay, az], [bx, by, bz]) = (point(k as f64), point(k as f64 + 1.0));
            let low = ay.min(by) - TOP_MARGIN_M;
            let cols = block(ax.min(bx) - slack, self.min[0], self.cols)
                ..=block(ax.max(bx) + slack, self.min[0], self.cols);
            let rows = block(az.min(bz) - slack, self.min[1], self.rows)
                ..=block(az.max(bz) + slack, self.min[1], self.rows);
            rows.into_iter().all(|row| {
                cols.clone().all(|col| {
                    tops.get(row * wide + col)
                        .is_some_and(|top| low > f64::from(*top))
                })
            })
        })
    }

    /// Locates world `x`, `z` in the grid; `None` outside it or for non-finite input.
    fn locate(&self, x: f64, z: f64) -> Option<CellPoint> {
        if !x.is_finite() || !z.is_finite() || self.cols < 2 || self.rows < 2 {
            return None;
        }
        let [x0, z0] = self.min;
        let u = (x - x0) / self.cell_m;
        let v = (z - z0) / self.cell_m;
        let max_u = (self.cols - 1) as f64;
        let max_v = (self.rows - 1) as f64;
        if !(0.0..=max_u).contains(&u) || !(0.0..=max_v).contains(&v) {
            return None;
        }
        // The far edge belongs to the last cell.
        let col = (u.floor() as usize).min(self.cols - 2);
        let row = (v.floor() as usize).min(self.rows - 2);
        Some(CellPoint {
            col,
            row,
            fu: u - col as f64,
            fv: v - row as f64,
        })
    }

    /// The triangle under a located point (see the split in the type's documentation).
    fn facet(&self, p: CellPoint) -> Option<Facet> {
        let h = |c: usize, r: usize| self.sample(c, r).map(f64::from);
        let h00 = h(p.col, p.row)?;
        let h10 = h(p.col + 1, p.row)?;
        let h01 = h(p.col, p.row + 1)?;
        let h11 = h(p.col + 1, p.row + 1)?;
        // Per-cell gradients (metres per cell) of the triangle the point is in.
        let (du, dv) = if p.fu >= p.fv {
            // (col, row), (col + 1, row), (col + 1, row + 1)
            (h10 - h00, h11 - h10)
        } else {
            // (col, row), (col, row + 1), (col + 1, row + 1)
            (h11 - h01, h01 - h00)
        };
        Some(Facet {
            height: h00 + p.fu * du + p.fv * dv,
            slope_x: du / self.cell_m,
            slope_z: dv / self.cell_m,
        })
    }

    /// The ground height at world `x`, `z`, metres, on the triangle surface: inside a cell
    /// it is the plane of the triangle the point lies in (the diagonal runs from sample
    /// (col, row) to (col + 1, row + 1)); at a sample it is that sample. `None` outside the
    /// terrain or for non-finite input.
    pub fn height_at(&self, x: f64, z: f64) -> Option<f64> {
        self.facet(self.locate(x, z)?).map(|f| f.height)
    }

    /// The three samples of the triangle under world `x`, `z`, the one [`Self::height_at`]
    /// takes the height from, each with its share in the point (the shares sum to 1): what
    /// another per-sample number of the ground, as the loose soil lying on it
    /// (`crate::soil::World::loose_soil_at`), shares between them to follow the ground's own
    /// surface. `None` outside the terrain or for non-finite input.
    pub fn triangle_at(&self, x: f64, z: f64) -> Option<[([usize; 2], f64); 3]> {
        let p = self.locate(x, z)?;
        let (c, r) = (p.col, p.row);
        if p.fu >= p.fv {
            Some([
                ([c, r], 1.0 - p.fu),
                ([c + 1, r], p.fu - p.fv),
                ([c + 1, r + 1], p.fv),
            ])
        } else {
            Some([
                ([c, r], 1.0 - p.fv),
                ([c, r + 1], p.fv - p.fu),
                ([c + 1, r + 1], p.fu),
            ])
        }
    }

    /// The unit upward normal of the triangle under world `x`, `z` (see
    /// [`HeightField::height_at`] for the split; on the diagonal itself the triangle holding
    /// (col + 1, row) is used). `None` outside the terrain or for non-finite input.
    pub fn normal_at(&self, x: f64, z: f64) -> Option<[f64; 3]> {
        let f = self.facet(self.locate(x, z)?)?;
        let (nx, nz) = (-f.slope_x, -f.slope_z);
        let len = (nx * nx + 1.0 + nz * nz).sqrt();
        if !len.is_finite() {
            return None;
        }
        Some([nx / len, 1.0 / len, nz / len])
    }

    /// The ground height under a point clamped into the terrain.
    pub(crate) fn clamped_height(&self, x: f64, z: f64) -> Option<f64> {
        let [x0, z0] = self.min;
        let [x1, z1] = self.max();
        self.height_at(x.clamp(x0, x1), z.clamp(z0, z1))
    }

    /// Distance in metres along the ray from `origin` in `direction` (any non-zero length) to
    /// the first point where it passes from above the ground to on or below it, within
    /// `max_m`.
    ///
    /// The test is exact for the triangle surface: the ray is cut where it crosses grid lines
    /// and cell diagonals, the height difference is linear between those cuts, and the first
    /// sign change is solved in closed form. A ray that starts below the ground hits only
    /// after it has come up above it. `None` for a miss, a ray that never passes over the
    /// terrain, or bad input (non-finite numbers, a zero direction, `max_m` not finite and
    /// positive).
    pub fn raycast(&self, origin: [f64; 3], direction: [f64; 3], max_m: f64) -> Option<f64> {
        let [ox, oy, oz] = origin;
        let [dx, dy, dz] = direction;
        if !(ox.is_finite() && oy.is_finite() && oz.is_finite()) {
            return None;
        }
        if !(max_m.is_finite() && max_m > 0.0) {
            return None;
        }
        let len = (dx * dx + dy * dy + dz * dz).sqrt();
        if !(len.is_finite() && len > 0.0) {
            return None;
        }
        let (dx, dy, dz) = (dx / len, dy / len, dz / len);

        // Clip to the terrain's square.
        let [x0, z0] = self.min;
        let [x1, z1] = self.max();
        let mut t0: f64 = 0.0;
        let mut t1: f64 = max_m;
        for (o, d, lo, hi) in [(ox, dx, x0, x1), (oz, dz, z0, z1)] {
            if d == 0.0 {
                if o < lo || o > hi {
                    return None;
                }
            } else {
                let a = (lo - o) / d;
                let b = (hi - o) / d;
                t0 = t0.max(a.min(b));
                t1 = t1.min(a.max(b));
            }
        }
        if !t0.is_finite() || !t1.is_finite() || t0 > t1 {
            return None;
        }

        let at = |t: f64| [ox + t * dx, oy + t * dy, oz + t * dz];
        if self.passes_over([at(t0), at(t1)]) {
            return None;
        }

        // Cut points: where the ray crosses x and z grid lines and cell diagonals.
        let c = self.cell_m;
        let (u0, du) = ((ox - x0) / c, dx / c);
        let (v0, dv) = ((oz - z0) / c, dz / c);
        let mut cuts = vec![t0, t1];
        push_crossings(&mut cuts, u0, du, t0, t1);
        push_crossings(&mut cuts, v0, dv, t0, t1);
        push_crossings(&mut cuts, u0 - v0, du - dv, t0, t1);
        cuts.sort_by(f64::total_cmp);

        let gap = |t: f64| -> Option<f64> {
            let ground = self.clamped_height(ox + t * dx, oz + t * dz)?;
            Some(oy + t * dy - ground)
        };
        let mut above = false;
        let mut prev: Option<(f64, f64)> = None;
        for &t in &cuts {
            let g = gap(t)?;
            if let Some((ta, ga)) = prev
                && above
                && g <= 0.0
            {
                let hit = if ga > 0.0 {
                    ta + (t - ta) * (ga / (ga - g))
                } else {
                    ta
                };
                return Some(hit.clamp(ta, t));
            }
            if g > 0.0 {
                above = true;
            }
            prev = Some((t, g));
        }
        None
    }
}

/// The sample (`col`, `row`) of a row-major buffer of `cols` columns.
fn row_col_mut<T>(buffer: &mut [T], cols: usize, col: usize, row: usize) -> Option<&mut T> {
    buffer.get_mut(row.checked_mul(cols)?.checked_add(col)?)
}

/// The samples of `rect`, row by row.
pub(crate) fn rect_samples(rect: Rect) -> impl Iterator<Item = (usize, usize)> {
    (rect.r0..=rect.r1).flat_map(move |r| (rect.c0..=rect.c1).map(move |c| (c, r)))
}

/// The bilinear height at world `x`, `z` of a control grid of `cols` x `rows` `heights`
/// (row-major) spanning the square of side `size_m` centred on the origin. Outside the square
/// the nearest edge node's bilinear value holds; non-finite coordinates give the first height
/// of a guard path rather than NaN (a validated document never meets this). `heights` holds
/// `cols * rows` samples, as a validated document guarantees (`validate` refuses another
/// length); one beyond them reads as 0, so a document that skipped validation still gets a
/// number and never a panic.
fn grid_height(size_m: f64, cols: u32, rows: u32, heights: &[f64], x: f64, z: f64) -> f64 {
    bilinear(size_m, cols as usize, rows as usize, x, z, |c, r| {
        heights.get(r * cols as usize + c).copied().unwrap_or(0.0)
    })
}

/// The bilinear height at world `x`, `z` of the samples `at(c, r)` of `cols` by `rows`
/// spanning the square of side `size_m` centred on the origin; the control grid and the
/// heightmap share it. A validated document gives a `size_m` that is finite and positive and
/// sides of at least 2 (`Terrain::validate`: the terrain's size, the source's sides). A
/// degenerate square, or a side under 2, still gives a height that is a number, never a panic:
/// every place is the first node's, as a coordinate that is not a number is.
fn bilinear(
    size_m: f64,
    cols: usize,
    rows: usize,
    x: f64,
    z: f64,
    at: impl Fn(usize, usize) -> f64,
) -> f64 {
    let square = size_m.is_finite() && size_m > 0.0;
    let half = size_m / 2.0;
    let (across, down) = (cols.saturating_sub(1) as f64, rows.saturating_sub(1) as f64);
    // Fractional node coordinates, clamped to the square.
    let u = if square && x.is_finite() {
        ((x + half) / size_m * across).clamp(0.0, across)
    } else {
        0.0
    };
    let v = if square && z.is_finite() {
        ((z + half) / size_m * down).clamp(0.0, down)
    } else {
        0.0
    };
    let c0 = (u.floor() as usize).min(cols.saturating_sub(2));
    let r0 = (v.floor() as usize).min(rows.saturating_sub(2));
    let fu = u - c0 as f64;
    let fv = v - r0 as f64;
    let h00 = at(c0, r0);
    let h10 = at(c0 + 1, r0);
    let h01 = at(c0, r0 + 1);
    let h11 = at(c0 + 1, r0 + 1);
    h00 * (1.0 - fu) * (1.0 - fv) + h10 * fu * (1.0 - fv) + h01 * (1.0 - fu) * fv + h11 * fu * fv
}

/// Appends the parameters `t` in `[t0, t1]` where `w0 + dw * t` is a whole number.
fn push_crossings(cuts: &mut Vec<f64>, w0: f64, dw: f64, t0: f64, t1: f64) {
    if dw == 0.0 || !dw.is_finite() {
        return;
    }
    let wa = w0 + dw * t0;
    let wb = w0 + dw * t1;
    let first = wa.min(wb).ceil();
    let last = wa.max(wb).floor();
    // The span is at most two grid sizes (diagonals), so this bound is never reached by a
    // valid height field; it guards against arithmetic surprises.
    let cap = TERRAIN_MAX_SAMPLES_PER_SIDE.saturating_mul(4);
    let mut k = first;
    let mut n = 0;
    while k <= last && n < cap {
        cuts.push(((k - w0) / dw).clamp(t0, t1));
        k += 1.0;
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A control grid with fewer samples than `cols x rows` still gives a height: the sample
    /// beyond them reads as 0. A validated document never has one (`validate` refuses it), so
    /// nothing may panic on it.
    #[test]
    fn a_short_control_grid_gives_a_finite_height() {
        let h = grid_height(100.0, 4, 4, &[10.0; 5], 3.0, 7.0);
        assert_eq!(h, 0.0, "every sample it reads lies beyond the five given");
    }

    /// A square of no size, one that is not a number, and a grid of one node: a height that
    /// is a number, never a panic. A validated document never has either (`validate`).
    #[test]
    fn a_degenerate_bilinear_square_gives_a_finite_height() {
        let squares = [
            (0.0, 2_usize, 2_usize),
            (f64::NAN, 2, 2),
            (f64::INFINITY, 2, 2),
            (-100.0, 2, 2),
            (100.0, 1, 1),
        ];
        for (size_m, cols, rows) in squares {
            for (x, z) in [(0.0, 0.0), (30.0, -70.0), (f64::NAN, 1.0)] {
                let h = bilinear(size_m, cols, rows, x, z, |c, r| c as f64 + r as f64);
                assert!(
                    h.is_finite(),
                    "size {size_m}, {cols} x {rows}, at ({x}, {z}): {h}"
                );
            }
        }
    }

    /// The look at the blocks first changes no answer: over hills, through them and dug and
    /// heaped up since, a ray meets the ground where it does cell by cell.
    #[test]
    fn a_ray_that_passes_over_the_blocks_misses_the_ground() {
        let mut rng = gamecraft_math::Rng::new(3);
        let mut field = flat(512.0, 2.0, 0);
        for row in 0..field.rows() {
            for col in 0..field.cols() {
                let (x, z) = (col as f64 / 23.0, row as f64 / 31.0);
                field.set_sample(col, row, 12.0 * (x.fract() - 0.5) * (z.fract() - 0.5));
            }
        }
        // A field whose blocks say nothing walks every cell.
        let blind = |field: &HeightField| {
            let mut blind = field.clone();
            let blocks = tops_wide(field.cols) * tops_wide(field.rows);
            blind.tops = Tops(OnceLock::from(vec![f32::INFINITY; blocks]));
            blind
        };
        let (mut over, mut hits) = (0, 0);
        for round in 0..4 {
            // Written after the blocks were made: a hill higher than any, and a hole.
            for _ in 0..20 {
                let (col, row) = (rng.range(0.0, 256.9), rng.range(0.0, 256.9));
                let height = rng.range(-20.0, 20.0) * f64::from(round);
                field.set_sample(col as usize, row as usize, height);
            }
            let walked = blind(&field);
            for i in 0..2000 {
                let near = |v: f64, by: f64, rng: &mut gamecraft_math::Rng| v + rng.range(-by, by);
                let from = [
                    near(0.0, 280.0, &mut rng),
                    rng.range(-2.0, 12.0),
                    near(0.0, 280.0, &mut rng),
                ];
                let dir = match i % 8 {
                    0 => [0.0, -1.0, 0.0],
                    1 => [1.0, 0.0, 0.0],
                    2 => [0.0, 0.0, -1.0],
                    3 => [1.0, 0.0, 1.0],
                    _ => [
                        rng.range(-1.0, 1.0),
                        rng.range(-0.05, 0.05),
                        rng.range(-1.0, 1.0),
                    ],
                };
                let max_m = rng.range(1.0, 400.0);
                let hit = field.raycast(from, dir, max_m);
                assert_eq!(
                    hit,
                    walked.raycast(from, dir, max_m),
                    "{from:?} {dir:?} {max_m}"
                );
                hits += usize::from(hit.is_some());
                let to = [0, 1, 2].map(|k: usize| from[k] + dir[k] * max_m.min(50.0));
                let inside = |p: [f64; 3]| p[0].abs() < 256.0 && p[2].abs() < 256.0;
                over += usize::from(inside(from) && inside(to) && field.passes_over([from, to]));
            }
        }
        assert!(
            hits > 1000 && over > 1000,
            "{hits} hits, {over} passed over"
        );
    }

    /// A flat field of `size_m` metres in cells of `cell_m`, from `-size_m / 2`, with
    /// `layers` painted layers (so that it keeps weights).
    fn flat(size_m: f64, cell_m: f64, layers: usize) -> HeightField {
        let mut terrain = Terrain::new(size_m, cell_m, TerrainSource::Flat { height_m: 1.5 });
        terrain.layers = (0..layers)
            .map(|i| TerrainLayer {
                name: format!("layer{i}"),
                color: [0.5, 0.5, 0.5],
                roughness: 0.8,
                material: None,
                made_of: None,
            })
            .collect::<Vec<_>>()
            .into();
        terrain.build().unwrap()
    }

    /// A sample moved, and only that one, is named by one rectangle round it, a cell wide on
    /// every side; and it says the truth: outside it no point of the ground is another than
    /// it was.
    #[test]
    fn a_moved_sample_is_named_by_the_rectangle_round_it() {
        let before = flat(16.0, 2.0, 0);
        let mut after = before.clone();
        after.set_sample(4, 5, 7.0);
        let moved = after.moved_from(&before, &[]);
        assert_eq!(
            moved,
            vec![MovedRect {
                min: [-2.0, 0.0],
                max: [2.0, 4.0]
            }],
            "sample (4, 5) is at (0, 2)"
        );
        assert_eq!(after.height_at(0.0, 2.0), Some(7.0));
        assert_eq!(before.height_at(0.0, 2.0), Some(1.5));
        // Outside the rectangle the ground is the same, on a lattice over the whole field.
        let cell = 0.25;
        let mut points = 0;
        let mut x = -8.0;
        while x <= 8.0 {
            let mut z = -8.0;
            while z <= 8.0 {
                if !moved[0].contains(x, z) {
                    assert_eq!(
                        after.height_at(x, z),
                        before.height_at(x, z),
                        "at ({x}, {z})"
                    );
                    points += 1;
                }
                z += cell;
            }
            x += cell;
        }
        assert!(points > 3000, "{points} points looked at");
    }

    /// Nothing that differs names nothing; and a weight that differs alone is named as a
    /// sample that moved is (the material under the water is another then).
    #[test]
    fn what_differs_is_named_and_nothing_else() {
        let before = flat(16.0, 2.0, 1);
        let same = before.clone();
        assert!(same.moved_from(&before, &[]).is_empty());

        let mut repainted = before.clone();
        repainted.put_weights(
            Rect {
                c0: 6,
                r0: 2,
                c1: 6,
                r1: 2,
            },
            &[[0, 255, 0, 0, 0, 0, 0, 0]],
        );
        assert_eq!(
            repainted.heights, before.heights,
            "a weight alone moves no ground"
        );
        let moved = repainted.moved_from(&before, &[]);
        assert_eq!(
            moved,
            vec![MovedRect {
                min: [2.0, -6.0],
                max: [6.0, -2.0]
            }],
            "sample (6, 2) is at (4, -4)"
        );
    }

    /// Two samples moved in two tiles are two rectangles, in the order of their tile; only
    /// the tiles named are compared, for they are the ones that were computed again; and two
    /// fields of another grid (another cell) are one rectangle over everything.
    #[test]
    fn moved_ground_is_named_tile_by_tile() {
        let before = flat(300.0, 1.0, 0);
        let mut after = before.clone();
        after.set_sample(10, 10, 9.0);
        after.set_sample(290, 10, 9.0);
        let grid = Grid {
            cols: before.cols(),
            rows: before.rows(),
            cell: before.cell_m(),
            min: before.min(),
        };
        assert_eq!(
            all_tiles(&grid).len(),
            9,
            "301 samples of 128 cells a tile: 3 by 3"
        );
        let moved = after.moved_from(&before, &[]);
        assert_eq!(moved.len(), 2, "{moved:?}");
        assert!(moved[0].max[0] < moved[1].min[0], "{moved:?}");
        assert!(moved[0].contains(-140.0, -140.0) && moved[1].contains(140.0, -140.0));
        // Named twice, looked at once; and a tile not named is not looked at.
        assert_eq!(
            after.moved_from(&before, &[[0, 0], [2, 0], [2, 0]]).len(),
            2
        );
        assert_eq!(after.moved_from(&before, &[[0, 0]]).len(), 1);
        assert!(after.moved_from(&before, &[[1, 0]]).is_empty());

        let other = flat(300.0, 2.0, 0);
        let whole = other.moved_from(&before, &[]);
        assert_eq!(whole.len(), 1);
        assert_eq!(whole[0].min, other.min());
        assert_eq!(whole[0].max, other.max());
    }
}
