//! The ruts the wheels of the run leave in soft ground (`design/vehicle-dynamics.md`, *Step
//! 4*), handed to [`WorldRenderer::set_ruts`] and drawn as one mesh per depth band: a quad
//! per cell of the simulation's deformation layer, lying on the height field. The terrain
//! itself is not moved (the document keeps the layer only when a session keeps the result): a
//! rut is a dark, wet-looking trough drawn over the ground.

use crate::mesh::MeshData;
use gamecraft_world::HeightField;
use gamecraft_world::limits::RUT_CELL_M;
use visioncraft_render as vc;

/// How far the ruts lie above the height field, metres: clear of its triangles between two
/// of its points on ground a road would cross, low enough to look sunk in it.
pub const LIFT_M: f64 = 0.015;

/// The lower bound of each depth band, metres; the last runs to the deepest rut. A cell is
/// drawn in the band its depth at the tick falls in.
pub const BANDS_M: [f64; 4] = [0.0, 0.04, 0.09, 0.16];

/// How opaque each band is, shallowest first.
pub const ALPHAS: [f32; 4] = [0.6, 0.72, 0.85, 0.95];

/// The colour of the soil a wheel broke open, linear: a dark, wet brown. Darker than it looks
/// in the sun: the ground is lit as a flat meadow at noon, and a brown that reads dark beside
/// it in the shade still drew lighter than the grass.
pub const COLOUR: [f32; 3] = [0.035, 0.022, 0.012];

/// How smooth the broken soil is: wetter than the ground around it.
pub const ROUGHNESS: f32 = 0.5;

/// The band a rut `depth_m` deep is drawn in.
pub fn band_of(depth_m: f64) -> usize {
    let mut band = 0;
    for (i, edge) in BANDS_M.iter().enumerate().skip(1) {
        if depth_m >= *edge {
            band = i;
        }
    }
    band
}

/// The meshes of the ruts: one per depth band, a quad per cell, in the order of the layer.
pub struct RutMeshes {
    /// The mesh of each band, empty where no cell falls in it.
    pub bands: Vec<MeshData>,
    /// How many cells are drawn.
    pub cells: usize,
}

impl RutMeshes {
    /// How many triangles the ruts are.
    pub fn triangles(&self) -> usize {
        self.bands.iter().map(|band| band.indices.len() / 3).sum()
    }
}

/// The meshes of `cells` (each with the depth it is drawn at, metres, as
/// [`gamecraft_sim::Ruts::read`] gives them) over `field`: a cell whose corner lies off the
/// terrain, or whose depth is not a positive number, is not drawn.
pub fn meshes(cells: impl IntoIterator<Item = ([i64; 2], f64)>, field: &HeightField) -> RutMeshes {
    let mut bands: Vec<MeshData> = ALPHAS
        .iter()
        .map(|_| MeshData {
            positions: Vec::new(),
            normals: Vec::new(),
            indices: Vec::new(),
            uvs: None,
        })
        .collect();
    let mut drawn = 0;
    for (cell, depth) in cells {
        if !(depth.is_finite() && depth > 0.0) {
            continue;
        }
        let x0 = cell[0] as f64 * RUT_CELL_M;
        let z0 = cell[1] as f64 * RUT_CELL_M;
        let x1 = x0 + RUT_CELL_M;
        let z1 = z0 + RUT_CELL_M;
        // Counter-clockwise seen from above, so the face points up.
        let mut corners = [[0.0f32; 3]; 4];
        let mut on_field = true;
        for (corner, (x, z)) in corners
            .iter_mut()
            .zip([(x0, z0), (x0, z1), (x1, z1), (x1, z0)])
        {
            match field.height_at(x, z) {
                Some(h) if h.is_finite() => *corner = [x as f32, (h + LIFT_M) as f32, z as f32],
                _ => {
                    on_field = false;
                    break;
                }
            }
        }
        if !on_field {
            continue;
        }
        let Some(mesh) = bands.get_mut(band_of(depth)) else {
            continue;
        };
        let Ok(base) = u32::try_from(mesh.positions.len()) else {
            continue;
        };
        mesh.positions.extend(corners);
        mesh.normals.extend([[0.0, 1.0, 0.0]; 4]);
        mesh.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        drawn += 1;
    }
    RutMeshes {
        bands,
        cells: drawn,
    }
}

/// The material of band `band`: the soil's colour, as opaque as the band is, blended.
pub fn material(band: usize) -> vc::Material {
    let [r, g, b] = COLOUR;
    vc::Material {
        base_color: [r, g, b, ALPHAS.get(band).copied().unwrap_or(1.0)],
        metallic: 0.0,
        roughness: ROUGHNESS,
        alpha_mode: vc::AlphaMode::Blend,
        double_sided: false,
        puddles: false,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bands_follow_the_depth() {
        assert_eq!(band_of(0.0), 0);
        assert_eq!(band_of(0.039), 0);
        assert_eq!(band_of(0.04), 1);
        assert_eq!(band_of(0.09), 2);
        assert_eq!(band_of(0.16), 3);
        assert_eq!(band_of(2.0), 3);
        assert_eq!(band_of(f64::NAN), 0);
    }
}
