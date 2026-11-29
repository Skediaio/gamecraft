//! Baking a terrain's height edits into its source: [`Terrain::bake`].
//!
//! The height field is the ground: the simulation, the queries and the renderer all answer
//! for the triangles through its samples ([`crate::HeightField`]). A bake makes those samples
//! the terrain's source, a [`Heightmap`] of one sample per node of the field, `cell_m` apart,
//! and takes the height edits away. Paint edits, layers and rules stay as they were, over the
//! same heights. Nothing the engine can see changes, sample for sample: the field the document
//! builds before is the field it builds after, to the bit, except where a node's position is a
//! few ulps off its sample in floating point (a cell size that is not a binary fraction), which
//! the bake measures and answers.
//!
//! Why the field's samples, and not the edits worked again at a heightmap's own finer
//! samples: the field is the finest ground there is (nothing reads a heightmap's samples
//! except through it), and a `smooth` reads its neighbours on the grid it runs on, so the same
//! edit on another grid is another edit.

use crate::error::Ctx;
use crate::heightmap::{HEIGHTMAP_HEIGHT_MAX, HEIGHTMAP_SIDE_MAX, Heightmap};
use crate::terrain::{HeightField, Terrain};
use crate::{TerrainEdit, TerrainSource, WorldError};

/// What [`Terrain::bake`] answers.
#[derive(Clone, Debug, PartialEq)]
pub struct Baked {
    /// The terrain after: a heightmap of the ground before as its source, without the height
    /// edits.
    pub terrain: Terrain,
    /// The height field of `terrain`, built: the ground after.
    pub field: HeightField,
    /// The kind of source the terrain had: `flat`, `noise`, `grid` or `heightmap`.
    pub source_before: &'static str,
    /// How many height edits went into the heightmap.
    pub edits_baked: usize,
    /// How many paint edits stay.
    pub edits_kept: usize,
    /// How many tiles of the heightmap hold other samples than the heightmap before did;
    /// every tile when there was none of the same shape.
    pub tiles_changed: usize,
    /// How many samples of the ground before differ from the ground after. None, as a rule.
    pub samples_differing: usize,
    /// The largest difference between the ground before and the ground after, metres.
    pub max_difference_m: f64,
}

impl Terrain {
    /// Bakes the height edits into the source. `field` is this terrain's height field, the
    /// ground as it stands with every edit ([`Terrain::build`] makes it; a session has it):
    /// its samples become a heightmap of one sample per node, `cell_m` apart, the terrain's
    /// new source, named in the document by its shape and content, and the height edits
    /// (`raise`, `lower`, `flatten`, `smooth`, `ramp`, `noise`) go. The paint edits, the
    /// layers and the rules stay. The ground after is the ground before at every sample
    /// ([`Baked::samples_differing`] says where it is not).
    ///
    /// The samples ride in the terrain ([`TerrainSource::Heightmap`]): a host writes them to
    /// the project's files when it saves the document, never before, since the document on
    /// disk names its own content until then. An error for a terrain that has no ground (a
    /// heightmap without its samples), for a field of another grid, and for ground beyond
    /// what a heightmap holds.
    pub fn bake(&self, field: &HeightField) -> Result<Baked, WorldError> {
        let grid = self.grid()?;
        if self.needs_samples() {
            return Err(Ctx::WORLD.invalid(
                "terrain.source",
                "heightmap",
                "a heightmap needs its samples, which the host hands to the world from the \
                 project's terrain/heightmap folder; terrain.import makes them",
            ));
        }
        let own = format!(
            "the ground of this terrain, {} x {} samples {} m apart",
            grid.cols, grid.rows, grid.cell
        );
        if field.cols() != grid.cols
            || field.rows() != grid.rows
            || field.cell_m() != grid.cell
            || field.min() != grid.min
        {
            return Err(Ctx::WORLD.invalid(
                "terrain",
                format!(
                    "a height field of {} x {} samples {} m apart",
                    field.cols(),
                    field.rows(),
                    field.cell_m()
                ),
                format!("{own}, as Terrain::build gives it"),
            ));
        }
        let source_before = self.source.kind();
        let (low, high) = field.height_range();
        if low < -HEIGHTMAP_HEIGHT_MAX || high > HEIGHTMAP_HEIGHT_MAX {
            return Err(Ctx::WORLD.invalid(
                "terrain.edits",
                format!("ground from {low} to {high} m"),
                format!(
                    "a bake makes a heightmap of the ground, whose samples lie within plus or \
                     minus {HEIGHTMAP_HEIGHT_MAX} m; take away the edits that stack height \
                     (terrain.remove_edit) and bake again"
                ),
            ));
        }
        // The grid is validated: 2 to 2049 samples a side, so these cannot fail; an error
        // still, never a panic.
        let side = |n: usize, field: &str| {
            u32::try_from(n)
                .map_err(|_| Ctx::WORLD.invalid(field, n, format!("at most {HEIGHTMAP_SIDE_MAX}")))
        };
        let (cols, rows) = (
            side(grid.cols, "terrain.source.cols")?,
            side(grid.rows, "terrain.source.rows")?,
        );
        let sample = |c: u32, r: u32| match (usize::try_from(c), usize::try_from(r)) {
            (Ok(c), Ok(r)) => field.sample(c, r).map_or(0.0, f64::from),
            _ => 0.0,
        };
        let tiles = Heightmap::from_samples(cols, rows, sample).map_err(|e| {
            Ctx::WORLD.invalid(
                "terrain",
                format!("ground for a heightmap of {cols} x {rows} samples"),
                e,
            )
        })?;
        let edits: Vec<TerrainEdit> = self
            .edits
            .iter()
            .filter(|e| e.is_paint())
            .cloned()
            .collect();
        let edits_kept = edits.len();
        let terrain = Terrain {
            size_m: self.size_m,
            cell_m: self.cell_m,
            source: TerrainSource::Heightmap {
                cols,
                rows,
                content: Heightmap::content_text(tiles.content_hash()),
                tiles,
            },
            layers: self.layers.clone(),
            paint_rules: self.paint_rules.clone(),
            edits: edits.into(),
            material: self.material.clone(),
        };
        terrain.validate()?;
        let baked = terrain.build()?;
        let (samples_differing, max_difference_m) = difference(field, &baked);
        let tiles_changed = match (&self.source, &terrain.source) {
            (
                TerrainSource::Heightmap {
                    cols: old_cols,
                    rows: old_rows,
                    tiles: old,
                    ..
                },
                TerrainSource::Heightmap { tiles: new, .. },
            ) if *old_cols == cols && *old_rows == rows => new
                .tiles()
                .iter()
                .filter(|(place, tile)| {
                    old.tiles()
                        .get(*place)
                        .is_none_or(|before| !same_samples(before, tile))
                })
                .count(),
            (_, TerrainSource::Heightmap { tiles: new, .. }) => new.tiles().len(),
            _ => 0,
        };
        Ok(Baked {
            field: baked,
            terrain,
            source_before,
            edits_baked: self.edits.len().saturating_sub(edits_kept),
            edits_kept,
            tiles_changed,
            samples_differing,
            max_difference_m,
        })
    }
}

/// Whether two tiles hold the same samples, to the bit.
fn same_samples(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}

/// How many samples of two height fields differ, and by how much at the most (metres).
fn difference(before: &HeightField, after: &HeightField) -> (usize, f64) {
    let (a, b) = (before.heights(), after.heights());
    let mut differing = a.len().abs_diff(b.len());
    let mut max = 0.0f64;
    for (x, y) in a.iter().zip(b) {
        if x != y {
            differing += 1;
            max = max.max((f64::from(*x) - f64::from(*y)).abs());
        }
    }
    (differing, max)
}
