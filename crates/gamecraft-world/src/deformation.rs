//! The deformation layer: the ruts the wheels of a running world left in soft ground
//! (`docs/design/vehicle-dynamics.md`, *Step 4*), as the document keeps them.
//!
//! The ground a wheel sinks into is a grid of square cells, [`RUT_CELL_M`] to a side, counted
//! from the origin of the ground plane by two whole numbers. A cell that was pressed keeps
//! how deep the ground sank there and the pressure that sank it. The layer belongs to the
//! running world: the simulation hashes it, saves it with the run and recovers it slowly,
//! and the document holds it only where a session kept the result of a run (AGENTS.md rule
//! 6). While the world plays, the document says nothing of it.
//!
//! The document's cells are in order, no two alike, each within [`RUT_DEPTH_MAX_M`] and
//! [`RUT_PRESSURE_MAX_PA`], and at most [`DEFORMATION_CELLS_MAX`] of them; a bad one is
//! refused by name, as everywhere.

use crate::error::Ctx;
use crate::limits::{
    DEFORMATION_CELLS_MAX, RUT_CELL_INDEX_MAX, RUT_CELL_M, RUT_DEPTH_MAX_M, RUT_PRESSURE_MAX_PA,
    SOFT_RECOVERY_MAX_MPS,
};
use crate::{World, WorldError};
use serde::{Deserialize, Serialize};

/// A cell of the ground that a wheel pressed: where, how deep the ground sank, the pressure
/// that sank it, and how fast it springs back.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RutCell {
    /// The cell, as `[ix, iz]`: the ground from `ix` to `ix + 1` cells east of the origin
    /// and from `iz` to `iz + 1` cells south of it, each within
    /// [`RUT_CELL_INDEX_MAX`][crate::limits::RUT_CELL_INDEX_MAX] of it.
    pub cell: [i64; 2],
    /// How deep the ground sank in the cell, metres, above 0 and at most [`RUT_DEPTH_MAX_M`].
    pub depth_m: f64,
    /// The ground pressure that sank it, pascals, above 0 and at most [`RUT_PRESSURE_MAX_PA`]:
    /// a wheel that presses less sinks no further.
    pub pressure_pa: f64,
    /// How fast the rut springs back, metres a second (0 to
    /// [`SOFT_RECOVERY_MAX_MPS`][crate::limits::SOFT_RECOVERY_MAX_MPS]): that of the ground
    /// the wheel stood on. Left out where it is the engine's mud's, so a document that never
    /// heard of it reads the same and its cells take the mud's, whatever ground the wheel
    /// stood on (since 2026-12-21; before, a rut kept on snow or a ploughed field sprang
    /// back at the mud's rate in the next run). Written only when given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery_mps: Option<f64>,
}

/// The deformation layer as the document keeps it: its cells, in order of `cell`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Deformation {
    /// The cells that were pressed, at most [`DEFORMATION_CELLS_MAX`], in order of their
    /// `cell` and no two alike.
    #[serde(default)]
    pub cells: Vec<RutCell>,
}

impl Deformation {
    /// The cell of the ground plane that holds the point `x`, `z`, in metres; `None` for a
    /// point that is not a number or further from the origin than
    /// [`RUT_CELL_INDEX_MAX`][crate::limits::RUT_CELL_INDEX_MAX] cells.
    pub fn cell_of(x: f64, z: f64) -> Option<[i64; 2]> {
        let index = |v: f64| -> Option<i64> {
            if !v.is_finite() {
                return None;
            }
            let cells = (v / RUT_CELL_M).floor();
            if cells.abs() > RUT_CELL_INDEX_MAX as f64 {
                return None;
            }
            Some(cells as i64)
        };
        Some([index(x)?, index(z)?])
    }

    /// The centre of a cell, in metres on the ground plane.
    pub fn centre_of(cell: [i64; 2]) -> [f64; 2] {
        [
            (cell[0] as f64 + 0.5) * RUT_CELL_M,
            (cell[1] as f64 + 0.5) * RUT_CELL_M,
        ]
    }

    /// The cell of a RutCell's index in a sorted list, by binary search; `Err(i)` is where
    /// it would go.
    pub(crate) fn find(&self, cell: [i64; 2]) -> Result<usize, usize> {
        self.cells.binary_search_by(|kept| kept.cell.cmp(&cell))
    }

    /// How deep the ground sank in the cell that holds the point `x`, `z`: 0 where it did
    /// not, and anywhere outside the grid.
    pub fn depth_at(&self, x: f64, z: f64) -> f64 {
        self.depth_in(Deformation::cell_of(x, z))
    }

    /// [`Deformation::depth_at`] of a cell.
    pub fn depth_in(&self, cell: Option<[i64; 2]>) -> f64 {
        cell.and_then(|cell| self.find(cell).ok())
            .and_then(|i| self.cells.get(i))
            .map_or(0.0, |kept| kept.depth_m)
    }

    /// Whether no cell was pressed.
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// Checks the layer (see the module's text); `at` is where it sits in the document.
    pub(crate) fn validate(&self, at: &str) -> Result<(), WorldError> {
        let ctx = Ctx::WORLD;
        if self.cells.len() > DEFORMATION_CELLS_MAX {
            return Err(ctx.invalid(
                format!("{at}.cells"),
                format!("a list of {}", self.cells.len()),
                format!("the deformation layer keeps at most {DEFORMATION_CELLS_MAX} cells"),
            ));
        }
        for (i, kept) in self.cells.iter().enumerate() {
            for axis in kept.cell {
                if axis.unsigned_abs() > RUT_CELL_INDEX_MAX as u64 {
                    return Err(ctx.invalid(
                        format!("{at}.cells[{i}].cell"),
                        format!("{:?}", kept.cell),
                        format!("each index is within {RUT_CELL_INDEX_MAX} cells of the origin"),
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
                f64::MIN_POSITIVE,
                RUT_DEPTH_MAX_M,
                "",
            )?;
            ctx.range(
                format!("{at}.cells[{i}].pressure_pa"),
                kept.pressure_pa,
                f64::MIN_POSITIVE,
                RUT_PRESSURE_MAX_PA,
                "",
            )?;
            if let Some(recovery) = kept.recovery_mps {
                ctx.range(
                    format!("{at}.cells[{i}].recovery_mps"),
                    recovery,
                    0.0,
                    SOFT_RECOVERY_MAX_MPS,
                    "",
                )?;
            }
        }
        Ok(())
    }
}

impl World {
    /// How deep the ground sank where the document keeps a rut, at the point `x`, `z` of
    /// the ground plane: 0 without a deformation layer or where no wheel went.
    pub fn rut_depth_at(&self, x: f64, z: f64) -> f64 {
        self.deformation
            .as_ref()
            .map_or(0.0, |layer| layer.depth_at(x, z))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(x: f64, z: f64) -> [i64; 2] {
        Deformation::cell_of(x, z).unwrap()
    }

    #[test]
    fn a_point_lies_in_the_cell_its_coordinates_are_floored_to() {
        assert_eq!(cell(0.0, 0.0), [0, 0]);
        assert_eq!(cell(0.249, 0.25), [0, 1]);
        assert_eq!(cell(0.25, -0.25), [1, -1]);
        assert_eq!(cell(-0.25, -0.251), [-1, -2]);
        assert_eq!(cell(1_000_000.25, -3.0), [4_000_001, -12]);
        assert_eq!(Deformation::cell_of(f64::NAN, 0.0), None);
        assert_eq!(Deformation::cell_of(0.0, f64::INFINITY), None);
        let far = (RUT_CELL_INDEX_MAX as f64 + 2.0) * RUT_CELL_M;
        assert_eq!(Deformation::cell_of(far, 0.0), None);
        assert_eq!(
            Deformation::centre_of([3, -2]),
            [0.875, -0.375],
            "the middle of a quarter-metre cell"
        );
    }

    #[test]
    fn a_layer_reads_the_depth_of_its_cell_and_nothing_elsewhere() {
        let layer = Deformation {
            cells: vec![
                RutCell {
                    cell: [-1, 0],
                    depth_m: 0.05,
                    pressure_pa: 120_000.0,
                    recovery_mps: None,
                },
                RutCell {
                    cell: [0, 0],
                    depth_m: 0.08,
                    pressure_pa: 130_000.0,
                    recovery_mps: None,
                },
                RutCell {
                    cell: [7, 3],
                    depth_m: 0.02,
                    pressure_pa: 90_000.0,
                    recovery_mps: None,
                },
            ],
        };
        assert_eq!(layer.depth_at(0.1, 0.2), 0.08);
        assert_eq!(layer.depth_at(-0.2, 0.0), 0.05);
        assert_eq!(layer.depth_at(1.9, 0.9), 0.02);
        assert_eq!(layer.depth_at(0.3, 0.1), 0.0, "the next cell east");
        assert_eq!(layer.depth_at(0.1, -0.1), 0.0, "the next cell north");
        assert_eq!(layer.depth_at(f64::NAN, 0.0), 0.0);
        assert_eq!(layer.depth_in(None), 0.0);
        assert!(!layer.is_empty());
        assert!(Deformation::default().is_empty());
        assert_eq!(Deformation::default().depth_at(0.0, 0.0), 0.0);
    }

    #[test]
    fn a_layer_is_written_and_read_as_the_document_keeps_it() {
        let world = World::from_json(
            r#"{"gamecraft": 1, "name": "T", "seed": 1, "next_entity_id": 1,
                "deformation": {"cells": [
                    {"cell": [0, 0], "depth_m": 0.08, "pressure_pa": 130000.0},
                    {"cell": [1, 0], "depth_m": 0.06, "pressure_pa": 125000.0}
                ]}}"#,
        )
        .unwrap();
        assert_eq!(world.rut_depth_at(0.1, 0.1), 0.08);
        assert_eq!(world.rut_depth_at(0.3, 0.1), 0.06);
        let text = world.to_json().unwrap();
        let read: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            read["deformation"],
            serde_json::json!({"cells": [
                {"cell": [0, 0], "depth_m": 0.08, "pressure_pa": 130000.0},
                {"cell": [1, 0], "depth_m": 0.06, "pressure_pa": 125000.0}
            ]})
        );
        assert_eq!(World::from_json(&text).unwrap(), world);
        // A world without a layer writes none.
        let plain =
            World::from_json(r#"{"gamecraft": 1, "name": "T", "seed": 1, "next_entity_id": 1}"#)
                .unwrap();
        assert_eq!(plain.deformation, None);
        assert!(!plain.to_json().unwrap().contains("deformation"));
    }

    #[test]
    fn a_layer_out_of_order_or_out_of_range_is_refused_by_cell() {
        let with = |cells: &str| {
            World::from_json(&format!(
                r#"{{"gamecraft": 1, "name": "T", "seed": 1, "next_entity_id": 1,
                    "deformation": {{"cells": [{cells}]}}}}"#
            ))
        };
        let error = with(
            r#"{"cell": [1, 0], "depth_m": 0.1, "pressure_pa": 1.0},
                {"cell": [0, 0], "depth_m": 0.1, "pressure_pa": 1.0}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("deformation.cells[1].cell"), "{error}");
        let error = with(
            r#"{"cell": [0, 0], "depth_m": 0.1, "pressure_pa": 1.0},
                {"cell": [0, 0], "depth_m": 0.1, "pressure_pa": 1.0}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(error.contains("deformation.cells[1].cell"), "{error}");
        let error = with(r#"{"cell": [0, 0], "depth_m": 0.0, "pressure_pa": 1.0}"#)
            .unwrap_err()
            .to_string();
        assert!(error.contains("deformation.cells[0].depth_m"), "{error}");
        let error = with(r#"{"cell": [0, 0], "depth_m": 5.0, "pressure_pa": 1.0}"#)
            .unwrap_err()
            .to_string();
        assert!(error.contains("deformation.cells[0].depth_m"), "{error}");
        let error = with(r#"{"cell": [0, 0], "depth_m": 0.1, "pressure_pa": 0.0}"#)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("deformation.cells[0].pressure_pa"),
            "{error}"
        );
        let error = with(r#"{"cell": [0, 99999999], "depth_m": 0.1, "pressure_pa": 1.0}"#)
            .unwrap_err()
            .to_string();
        assert!(error.contains("deformation.cells[0].cell"), "{error}");
        let error = with(r#"{"cell": [0, 0], "depth_m": 0.1}"#)
            .unwrap_err()
            .to_string();
        assert!(error.contains("pressure_pa"), "{error}");
        // An empty layer is a layer.
        assert_eq!(with("").unwrap().deformation, Some(Deformation::default()));
    }

    #[test]
    fn a_cell_keeps_how_fast_it_springs_back_and_writes_it_only_where_given() {
        // Since 2026-12-21 a rut says how fast it springs back where that is not the
        // engine's mud's; a document of before, without it, reads the same as it did.
        let with = |cells: &str| {
            World::from_json(&format!(
                r#"{{"gamecraft": 1, "name": "T", "seed": 1, "next_entity_id": 1,
                    "deformation": {{"cells": [{cells}]}}}}"#
            ))
        };
        let snow = with(
            r#"{"cell": [0, 0], "depth_m": 0.1, "pressure_pa": 130000.0, "recovery_mps": 0.002}"#,
        )
        .unwrap();
        let cells = &snow.deformation.as_ref().unwrap().cells;
        assert_eq!(cells.first().unwrap().recovery_mps, Some(0.002));
        let text = snow.to_json().unwrap();
        let read: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            read["deformation"]["cells"][0]["recovery_mps"],
            serde_json::json!(0.002)
        );
        assert_eq!(World::from_json(&text).unwrap(), snow);
        let mud = with(r#"{"cell": [0, 0], "depth_m": 0.1, "pressure_pa": 130000.0}"#).unwrap();
        let cells = &mud.deformation.as_ref().unwrap().cells;
        assert_eq!(cells.first().unwrap().recovery_mps, None);
        assert!(!mud.to_json().unwrap().contains("recovery_mps"));
        // Out of range: refused by field, as a surface's own recovery is.
        for recovery in ["1.0", "-0.001"] {
            let error = with(&format!(
                r#"{{"cell": [0, 0], "depth_m": 0.1, "pressure_pa": 130000.0,
                    "recovery_mps": {recovery}}}"#
            ))
            .unwrap_err()
            .to_string();
            assert!(
                error.contains("deformation.cells[0].recovery_mps"),
                "{recovery}: {error}"
            );
        }
    }
}
