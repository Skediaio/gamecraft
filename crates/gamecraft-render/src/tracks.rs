//! The tracks wheels compacted into the loose soil of the document (`design/soil.md`,
//! *Compaction by wheels*), since 2026-12-21: one mesh lying on the height field, a quad
//! round every sample of the soil layer with a compacted part (`SoilSample::packed_m` above
//! 0), the soil pressed a little darker and smoother than the loose ground round it, as a
//! wheel track looks: a black quad over the ground at a fifth of its strength (darker) with
//! the roughness of pressed soil (a soft sheen). The adapter reads the soil layer of the
//! world and nothing else: the ruts of a run that are not written into the document yet are
//! the simulation's, and [`crate::ruts`] draws them as the wet troughs they are, over this.
//!
//! The quad of a sample runs half a cell every way from it, so the quads of a track meet
//! without a gap and the track is as wide as the samples the wheels compacted: at the cells
//! of the terrain, not of a tyre. The height field is read at the corners as the ruts read
//! it, and a sample whose quad leaves the terrain is not drawn.

use crate::mesh::MeshData;
use gamecraft_world::{HeightField, SoilLayer};
use visioncraft_render as vc;

/// How far the track lies above the height field, metres: clear of its triangles between
/// two of its points, under the ruts of the run ([`crate::ruts::LIFT_M`]) and over the film
/// of water ([`crate::runoff::LIFT_M`]).
pub const LIFT_M: f64 = 0.012;

/// The colour of the track, linear: black, for the quad is a darkening of the ground's own
/// colour, whatever the terrain is painted there (pressed soil is darker because it is
/// denser, not because it is another colour). A coloured quad would tint a snow track brown.
pub const COLOUR: [f32; 3] = [0.0, 0.0, 0.0];

/// How much of it shows over the ground: a track in dry loose soil is a little darker than
/// the soil round it, not a trough. Kept subtle on purpose: a rut that is wet and broken
/// open is the run's ([`crate::ruts`]), this is the ground as it lies after.
pub const ALPHA: f32 = 0.22;

/// How smooth the pressed soil is, 0 to 1: smoother than the loose ground round it (a
/// terrain layer's 0.9), so it catches the light where the loose ground scatters it; the
/// sheen gives back part of what the darkening takes, which is what pressed dry soil does.
pub const ROUGHNESS: f32 = 0.7;

/// The mesh of the compacted samples of `layer` over `field`, and how many samples it
/// draws; `None` when no sample is compacted. A sample whose compacted part is no positive
/// number, or whose quad has a corner off the terrain, is not drawn.
pub fn mesh(layer: &SoilLayer, field: &HeightField) -> Option<(MeshData, usize)> {
    if layer.is_empty() {
        return None;
    }
    let [mx, mz] = field.min();
    let cell = field.cell_m();
    if !(cell.is_finite() && cell > 0.0) {
        return None;
    }
    let half = cell / 2.0;
    let mut mesh = MeshData {
        positions: Vec::new(),
        normals: Vec::new(),
        indices: Vec::new(),
        uvs: None,
    };
    let mut drawn = 0;
    for sample in layer.iter() {
        if !(sample.packed_m.is_finite() && sample.packed_m > 0.0) {
            continue;
        }
        let x = mx + cell * f64::from(sample.at[0]);
        let z = mz + cell * f64::from(sample.at[1]);
        // Counter-clockwise seen from above, so the face points up.
        let mut corners = [[0.0f32; 3]; 4];
        let mut on_field = true;
        for (corner, (cx, cz)) in corners.iter_mut().zip([
            (x - half, z - half),
            (x - half, z + half),
            (x + half, z + half),
            (x + half, z - half),
        ]) {
            match field.height_at(cx, cz) {
                Some(h) if h.is_finite() => *corner = [cx as f32, (h + LIFT_M) as f32, cz as f32],
                _ => {
                    on_field = false;
                    break;
                }
            }
        }
        if !on_field {
            continue;
        }
        let Ok(base) = u32::try_from(mesh.positions.len()) else {
            break;
        };
        mesh.positions.extend(corners);
        mesh.normals.extend([[0.0, 1.0, 0.0]; 4]);
        mesh.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
        drawn += 1;
    }
    (drawn > 0).then_some((mesh, drawn))
}

/// The material of a track: the pressed soil's colour, as translucent as [`ALPHA`], blended,
/// and smoother than the ground.
pub fn material() -> vc::Material {
    let [r, g, b] = COLOUR;
    vc::Material {
        base_color: [r, g, b, ALPHA],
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
    use gamecraft_world::{SoilSample, Terrain, TerrainSource};

    /// A flat field of 32 m at 2 m cells.
    fn field() -> HeightField {
        Terrain::new(32.0, 2.0, TerrainSource::Flat { height_m: 0.0 })
            .build()
            .unwrap()
    }

    #[test]
    fn a_quad_round_every_compacted_sample_lying_on_the_field() {
        // Three samples of a track along x at row 8: (6, 8) and (7, 8) compacted 10 cm, (8, 8)
        // loose, and (9, 8) with a compacted part that is not a number.
        let field = field();
        let mut layer = SoilLayer::new();
        for col in 6..=9 {
            layer.put(SoilSample::new([col, 8], 0.0, 1.0, Some("earth")));
        }
        layer.compact([6, 8], 0.1, 0.8);
        layer.compact([7, 8], 0.1, 0.8);
        layer.put(SoilSample::compacted(
            [9, 8],
            0.0,
            1.0,
            Some("earth"),
            f64::NAN,
            0.0,
        ));
        let (mesh, drawn) = mesh(&layer, &field).unwrap();
        assert_eq!(
            drawn, 2,
            "the loose sample and the one that is not a number are not drawn"
        );
        assert_eq!(mesh.positions.len(), 8);
        assert_eq!(mesh.indices.len(), 12);
        // The field's corner is at (−16, −16): the sample (6, 8) is at (−4, 0) and its quad
        // runs from x −5 to −3 and z −1 to 1, a hair above the ground; the sample (7, 8)
        // ends at x −1, and the two meet at x −3 without a gap.
        assert_eq!(
            mesh.positions.first().unwrap(),
            &[-5.0, LIFT_M as f32, -1.0]
        );
        assert_eq!(mesh.positions.get(3).unwrap(), &[-3.0, LIFT_M as f32, -1.0]);
        assert_eq!(mesh.positions.get(4).unwrap(), &[-3.0, LIFT_M as f32, -1.0]);
        assert_eq!(mesh.positions.last().unwrap(), &[-1.0, LIFT_M as f32, -1.0]);
        // Every triangle faces up.
        for i in mesh.indices.as_chunks::<3>().0 {
            let (a, b, c) = (
                mesh.positions[i[0] as usize],
                mesh.positions[i[1] as usize],
                mesh.positions[i[2] as usize],
            );
            let (u, v) = (
                [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
                [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
            );
            let up = u[2] * v[0] - u[0] * v[2];
            assert!(up > 0.0, "{i:?}");
        }
        assert!(mesh.uvs.is_none());
    }

    #[test]
    fn nothing_is_drawn_without_a_compacted_sample_or_with_one_at_the_terrain_s_corner() {
        let field = field();
        assert!(mesh(&SoilLayer::new(), &field).is_none());
        // Loose soil alone draws nothing.
        let mut layer = SoilLayer::new();
        layer.put(SoilSample::new([6, 8], 0.0, 1.0, Some("earth")));
        assert!(mesh(&layer, &field).is_none());
        // A compacted sample in the terrain's corner: its quad leaves the terrain, so it is
        // not drawn, and neither is one that is only cut.
        layer.put(SoilSample::compacted([0, 0], 0.0, 1.0, None, 0.1, 0.0));
        assert!(mesh(&layer, &field).is_none());
        layer.put(SoilSample::new([6, 9], 0.5, 0.0, None));
        assert!(mesh(&layer, &field).is_none());
        // Any other compacted sample is drawn, as many as there are.
        layer.put(SoilSample::compacted([6, 9], 0.0, 0.5, None, 0.1, 0.0));
        let (_, drawn) = mesh(&layer, &field).unwrap();
        assert_eq!(drawn, 1);
    }
}
