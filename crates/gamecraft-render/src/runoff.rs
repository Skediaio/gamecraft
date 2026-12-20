//! Water on the ground (`design/run-water.md`), handed to [`crate::WorldRenderer::set_runoff`]
//! and drawn over the height field as two things: a quad per cell that holds water 5 mm deep
//! or more, at the water's surface, and a quad per cell whose ground is soaked, darkening it
//! as wet ground is. A film too thin to draw is only the damp it leaves. The terrain itself is
//! not moved: the layer is the running world's, and the document keeps it only when a session
//! keeps the result.

use crate::mesh::MeshData;
use gamecraft_sim::RunoffView;
use gamecraft_world::{HeightField, World};
use std::sync::Arc;
use visioncraft_render as vc;

/// How far the water lies above the ground a cell's depth gives, metres: clear of the height
/// field's triangles between two of its points.
pub const LIFT_M: f64 = 0.004;

/// From what depth a cell is drawn as water, metres: a thinner film shows only as the damp
/// ground under it.
pub const DRAW_AT_M: f64 = 0.005;

/// The lower bound of each band of soaked ground, metres of wetness (0 to 1); a cell is drawn
/// in the band its wetness falls in.
pub const DAMP_BANDS: [f64; 2] = [0.1, 0.5];

/// How opaque each band of damp ground is, lightest first: a darkening of whatever is drawn
/// under it.
pub const DAMP_ALPHAS: [f32; 2] = [0.22, 0.4];

/// The colour of damp ground, linear: the ground's own, darkened, a little towards brown.
pub const DAMP_COLOUR: [f32; 3] = [0.012, 0.009, 0.006];

/// The colour of the water of a puddle, linear: the ponds' own, and how much of the ground
/// shows through it: a puddle is centimetres deep, the ground is seen through it.
pub const WATER_COLOUR: [f32; 3] = [0.004, 0.026, 0.075];
pub const WATER_ALPHA: f32 = 0.5;

/// The meshes of the water layer: the water, and one mesh per band of damp ground.
pub struct RunoffMeshes {
    /// The quads of the water, empty where no cell holds enough.
    pub water: MeshData,
    /// The quads of each band of damp ground, empty where no cell falls in it.
    pub damp: Vec<MeshData>,
    /// How many cells are drawn as water, and how many as damp ground.
    pub water_cells: usize,
    pub damp_cells: usize,
}

impl RunoffMeshes {
    /// How many triangles the layer is.
    pub fn triangles(&self) -> usize {
        let water = self.water.indices.len() / 3;
        water + self.damp.iter().map(|m| m.indices.len() / 3).sum::<usize>()
    }
}

/// The band a cell `wetness` soaked is drawn in.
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
        indices: Vec::new(),
        uvs: None,
    }
}

/// Adds one quad to `mesh`: the cell's square on the ground, each corner `lift` above the
/// height field there (a corner off the terrain takes the height of the cell's centre, so a
/// cell at the edge is drawn whole). `None` when even the centre lies off the terrain.
fn quad(
    mesh: &mut MeshData,
    cell: [i64; 2],
    cell_m: f64,
    lift: impl Fn(f64) -> f64,
    field: &HeightField,
) -> Option<()> {
    let x0 = cell[0] as f64 * cell_m;
    let z0 = cell[1] as f64 * cell_m;
    let (x1, z1) = (x0 + cell_m, z0 + cell_m);
    let centre = field
        .height_at(x0 + 0.5 * cell_m, z0 + 0.5 * cell_m)
        .filter(|h| h.is_finite())?;
    let mut corners = [[0.0f32; 3]; 4];
    for (corner, (x, z)) in corners
        .iter_mut()
        .zip([(x0, z0), (x0, z1), (x1, z1), (x1, z0)])
    {
        let ground = field
            .height_at(x, z)
            .filter(|h| h.is_finite())
            .unwrap_or(centre);
        let y = lift(ground);
        if !y.is_finite() {
            return None;
        }
        *corner = [x as f32, y as f32, z as f32];
    }
    let Ok(base) = u32::try_from(mesh.positions.len()) else {
        return None;
    };
    mesh.positions.extend(corners);
    mesh.normals.extend([[0.0, 1.0, 0.0]; 4]);
    mesh.indices
        .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    Some(())
}

/// The meshes of the layer as `view` holds it over `field`: the water from [`DRAW_AT_M`], at
/// the ground plus its depth plus [`LIFT_M`] (a sheet as deep as the cell, following the
/// ground); the damp ground where the soak is at least the first band's, a cell with water
/// included. A cell that holds too little water and is not soaked is not drawn.
pub fn meshes(view: &RunoffView, field: &HeightField) -> RunoffMeshes {
    let mut water = empty_mesh();
    let mut damp: Vec<MeshData> = DAMP_ALPHAS.iter().map(|_| empty_mesh()).collect();
    let (mut water_cells, mut damp_cells) = (0, 0);
    for cell in view.cells.iter() {
        let at = cell.cell;
        let cell_m = view.cell_m;
        if cell.depth_m.is_finite() && cell.depth_m >= DRAW_AT_M {
            let depth = cell.depth_m;
            if quad(
                &mut water,
                at,
                cell_m,
                |ground| ground + depth + LIFT_M,
                field,
            )
            .is_some()
            {
                water_cells += 1;
            }
        }
        let damp_from = DAMP_BANDS.first().copied().unwrap_or(1.0);
        if cell.wetness.is_finite()
            && cell.wetness >= damp_from
            && let Some(mesh) = damp.get_mut(damp_band_of(cell.wetness))
            && quad(mesh, at, cell_m, |ground| ground + LIFT_M, field).is_some()
        {
            damp_cells += 1;
        }
    }
    RunoffMeshes {
        water,
        damp,
        water_cells,
        damp_cells,
    }
}

/// The water the document keeps (`runoff.cells`), as [`meshes`] reads it: `None` where the
/// document keeps none. The view's `level_m` is the depth (the renderer lays the water on the
/// height field itself) and its `revision` is a fingerprint of the cells, so a renderer makes
/// its picture again when they change.
pub fn document_view(world: &World) -> Option<Arc<gamecraft_sim::RunoffView>> {
    let kept = world.runoff.as_ref().filter(|k| !k.cells.is_empty())?;
    let cells: Box<[gamecraft_sim::RunoffViewCell]> = kept
        .cells
        .iter()
        .map(|cell| gamecraft_sim::RunoffViewCell {
            cell: cell.cell,
            level_m: cell.depth_m,
            depth_m: cell.depth_m,
            wetness: cell.wetness,
        })
        .collect();
    let mut revision = 0xcbf2_9ce4_8422_2325_u64;
    for cell in cells.iter() {
        for bits in [
            cell.cell[0] as u64,
            cell.cell[1] as u64,
            cell.depth_m.to_bits(),
            cell.wetness.to_bits(),
        ] {
            revision = (revision ^ bits).wrapping_mul(0x1000_0000_01b3);
        }
    }
    Some(Arc::new(RunoffView {
        cell_m: kept.cell_size(),
        revision,
        cells,
    }))
}

/// The material of the water: VisionCraft's water, translucent, so the ground shows through a
/// puddle.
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
        ..vc::Material::default()
    }
}

/// The material of band `band` of damp ground: its darkening, as opaque as the band is,
/// blended, smoother than dry ground.
pub fn damp_material(band: usize) -> vc::Material {
    vc::Material {
        base_color: [
            DAMP_COLOUR[0],
            DAMP_COLOUR[1],
            DAMP_COLOUR[2],
            DAMP_ALPHAS.get(band).copied().unwrap_or(1.0),
        ],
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

    fn view(cells: Vec<RunoffViewCell>) -> RunoffView {
        RunoffView {
            cell_m: 4.0,
            revision: 0,
            cells: cells.into_boxed_slice(),
        }
    }

    fn cell(ix: i64, iz: i64, depth_m: f64, wetness: f64) -> RunoffViewCell {
        RunoffViewCell {
            cell: [ix, iz],
            level_m: depth_m,
            depth_m,
            wetness,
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
        assert_eq!(meshes.water.indices.len(), 12);
        assert_eq!(meshes.damp.first().map(|m| m.indices.len()), Some(6));
        assert_eq!(meshes.damp.get(1).map(|m| m.indices.len()), Some(12));
        assert_eq!(meshes.triangles(), 10);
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
}
