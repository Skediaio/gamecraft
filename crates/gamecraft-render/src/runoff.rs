//! Water on the ground (`design/run-water.md`), handed to [`crate::WorldRenderer::set_runoff`]
//! and drawn over the height field as two things: a quad per cell that holds water 5 mm deep
//! or more, at the water's surface, and a quad per cell whose ground is soaked, darkening it
//! as wet ground is. A film too thin to draw is only the damp it leaves. The terrain itself is
//! not moved: the layer is the running world's, and the document keeps it only when a session
//! keeps the result.

use crate::mesh::MeshData;
use gamecraft_sim::RunoffView;
use gamecraft_world::{Entity, HeightField, Road, World};
use std::sync::Arc;
use visioncraft_render as vc;

/// How far the water lies above the ground (or the road it is on) a cell's depth gives,
/// metres: clear of the height field's triangles between two of its points.
pub const LIFT_M: f64 = 0.004;

/// How far above the ground a road's surface may lie for the layer to be laid on it, metres:
/// a road is lifted up to a metre (`road.lift_m`'s range), and water under one lifted to the
/// metre, a bridge, stays on the ground.
pub const ROAD_MAX_LIFT_M: f64 = 0.95;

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

/// The ground the layer is laid on: the height field, and the roads over it, whose surface
/// stands where a road is ([`raycast_roads`]: the ground under it lifted by the road's offset,
/// sunk in its ruts).
pub struct Ground<'a> {
    /// The height field of the terrain as the host has it.
    pub field: &'a HeightField,
    /// Every road of the world, each with the entity it is on.
    pub roads: &'a [(&'a Entity, &'a Road)],
}

impl Ground<'_> {
    /// The height of the ground at `x`, `z`: a road's surface where one lies there (lifted at
    /// most [`ROAD_MAX_LIFT_M`]), else the height field's; `None` off the terrain.
    pub fn height_at(&self, x: f64, z: f64) -> Option<f64> {
        let ground = self.field.height_at(x, z).filter(|h| h.is_finite())?;
        if self.roads.is_empty() {
            return Some(ground);
        }
        let top = ground + ROAD_MAX_LIFT_M;
        let hit = gamecraft_world::raycast_roads(
            self.field,
            self.roads,
            [x, top, z],
            [0.0, -1.0, 0.0],
            2.0 * ROAD_MAX_LIFT_M,
        );
        Some(match hit {
            Some((along, _)) => (top - along).max(ground),
            None => ground,
        })
    }
}

/// A cell of the layer as [`meshes_over`] lays it: where it is, the ground under its centre,
/// its level (that ground plus its depth), its depth and its soak.
#[derive(Clone, Copy)]
struct Held {
    cell: [i64; 2],
    centre: f64,
    level: f64,
    depth_m: f64,
    wetness: f64,
}

/// The water surface at the grid node `node` of the layer's grid: the mean of the levels of
/// the cells that hold water around it (the node is a corner of each), and of `own` where it
/// is a corner of no other; never under the ground `under` there. Water stands at one level
/// over a pond, so the cells of a pond give every shared corner the same height and the pond
/// is one surface without a seam; the corners of a thin sheet running down a slope are the
/// mean of the grounds of the cells around them, so the sheet follows the ground as a film
/// of its depth does, without a step at a cell's edge.
fn surface_at(held: &[Held], node: [i64; 2], own: f64, under: f64) -> f64 {
    let mut sum = 0.0;
    let mut count = 0usize;
    for dz in [-1, 0] {
        for dx in [-1, 0] {
            let cell = [node[0] + dx, node[1] + dz];
            if let Ok(at) = held.binary_search_by(|h| h.cell.cmp(&cell))
                && let Some(h) = held.get(at)
                && h.depth_m > 0.0
            {
                sum += h.level;
                count += 1;
            }
        }
    }
    let level = if count > 0 { sum / count as f64 } else { own };
    level.max(under) + LIFT_M
}

/// The height of a corner of a cell's quad from the ground under the corner, the ground under
/// the cell's centre and the corner's node on the layer's grid, metres.
type Corner<'a> = dyn Fn(f64, [i64; 2]) -> f64 + 'a;

/// Adds one quad to `mesh`: the cell's square, each corner where `corner` says of the ground
/// under it and its node (a corner off the terrain takes the height of the cell's centre, so a
/// cell at the edge is drawn whole).
fn quad(
    mesh: &mut MeshData,
    cell: Held,
    cell_m: f64,
    corner: &Corner<'_>,
    ground: &Ground<'_>,
) -> bool {
    let x0 = cell.cell[0] as f64 * cell_m;
    let z0 = cell.cell[1] as f64 * cell_m;
    let (x1, z1) = (x0 + cell_m, z0 + cell_m);
    let mut corners = [[0.0f32; 3]; 4];
    for (corner_at, ((x, z), node)) in
        corners
            .iter_mut()
            .zip([(x0, z0), (x0, z1), (x1, z1), (x1, z0)].into_iter().zip([
                cell.cell,
                [cell.cell[0], cell.cell[1] + 1],
                [cell.cell[0] + 1, cell.cell[1] + 1],
                [cell.cell[0] + 1, cell.cell[1]],
            ]))
    {
        let under = ground
            .height_at(x, z)
            .filter(|h| h.is_finite())
            .unwrap_or(cell.centre);
        let y = corner(under, node);
        if !y.is_finite() {
            return false;
        }
        *corner_at = [x as f32, y as f32, z as f32];
    }
    let Ok(base) = u32::try_from(mesh.positions.len()) else {
        return false;
    };
    mesh.positions.extend(corners);
    mesh.normals.extend([[0.0, 1.0, 0.0]; 4]);
    mesh.indices
        .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    true
}

/// The cells of `view` over `ground` that have a finite depth and soak and whose centre lies
/// on the terrain, in the order of their index (the order [`surface_at`] looks cells up in).
fn held<'a>(view: &'a RunoffView, ground: &'a Ground<'_>) -> impl Iterator<Item = Held> + 'a {
    let half = 0.5 * view.cell_m;
    view.cells.iter().filter_map(move |cell| {
        if !(cell.depth_m.is_finite() && cell.wetness.is_finite() && cell.depth_m >= 0.0) {
            return None;
        }
        let x = cell.cell[0] as f64 * view.cell_m + half;
        let z = cell.cell[1] as f64 * view.cell_m + half;
        let centre = ground.height_at(x, z).filter(|h| h.is_finite())?;
        Some(Held {
            cell: cell.cell,
            centre,
            level: centre + cell.depth_m,
            depth_m: cell.depth_m,
            wetness: cell.wetness,
        })
    })
}

/// The meshes of the layer as `view` holds it over `field`, its roads under it: the water from
/// [`DRAW_AT_M`] at the surface [`surface_at`] gives, laid on a road's surface where a road is
/// under a cell; the damp ground where the soak is at least the first band's, a cell with
/// water included. A cell that holds too little water and is not soaked is not drawn.
pub fn meshes_over(
    view: &RunoffView,
    field: &HeightField,
    roads: &[(&Entity, &Road)],
) -> RunoffMeshes {
    let ground = Ground { field, roads };
    let mut cells: Vec<Held> = held(view, &ground).collect();
    cells.sort_by_key(|h| h.cell);
    let cells = cells.as_slice();
    let mut water = empty_mesh();
    let mut damp: Vec<MeshData> = DAMP_ALPHAS.iter().map(|_| empty_mesh()).collect();
    let (mut water_cells, mut damp_cells) = (0, 0);
    for cell in cells {
        if cell.depth_m >= DRAW_AT_M
            && quad(
                &mut water,
                *cell,
                view.cell_m,
                &|under, node| surface_at(cells, node, cell.level, under),
                &ground,
            )
        {
            water_cells += 1;
        }
        let damp_from = DAMP_BANDS.first().copied().unwrap_or(1.0);
        if cell.wetness >= damp_from
            && let Some(mesh) = damp.get_mut(damp_band_of(cell.wetness))
            && quad(
                mesh,
                *cell,
                view.cell_m,
                &|under, _| under + LIFT_M,
                &ground,
            )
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

/// [`meshes_over`] over a ground without roads.
pub fn meshes(view: &RunoffView, field: &HeightField) -> RunoffMeshes {
    meshes_over(view, field, &[])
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

    /// A field sloping 5 % down towards +x: 64 m square, 2 m cells, `0.05 * x` high.
    fn slope() -> HeightField {
        let nodes = 33;
        let heights: Vec<f64> = (0..nodes)
            .flat_map(|_| (0..nodes).map(|col| 0.05 * (col as f64 * 2.0 - 32.0)))
            .collect();
        gamecraft_world::Terrain {
            size_m: 64.0,
            cell_m: 2.0,
            source: gamecraft_world::TerrainSource::Grid {
                cols: nodes as u32,
                rows: nodes as u32,
                heights: heights.into(),
            },
            ..gamecraft_world::Terrain::default()
        }
        .build()
        .unwrap()
    }

    #[test]
    fn a_pond_is_one_flat_surface_and_a_film_follows_the_slope() {
        let field = slope();
        let mut view = view(vec![
            // A pond: three cells along the slope (their centres 0.1 m apart on the 5 % slope,
            // at -0.05, 0.05 and 0.15) filled to the one level of 1.45.
            cell(-1, 0, 1.5, 1.0),
            cell(0, 0, 1.4, 1.0),
            cell(1, 0, 1.3, 1.0),
            // A film running down the slope, a row away: the same depth in each, as a uniform
            // sheet.
            cell(-1, 3, 0.01, 0.5),
            cell(0, 3, 0.01, 0.5),
            cell(1, 3, 0.01, 0.5),
        ]);
        view.cell_m = 2.0;
        let meshes = meshes(&view, &field);
        assert_eq!(meshes.water_cells, 6);
        // The height of corner `k` (0: x0 z0, 1: x0 z1, 2: x1 z1, 3: x1 z0) of the quad whose
        // first corner is `at`.
        let y = |at: [f64; 2], k: usize| {
            meshes
                .water
                .positions
                .chunks(4)
                .find(|q| [f64::from(q[0][0]), f64::from(q[0][2])] == at)
                .and_then(|q| q.get(k))
                .map(|p| f64::from(p[1]))
                .unwrap_or(f64::NAN)
        };
        // The pond: every corner of the three cells (x from -2, 0 and 2) at the one level, the
        // lift over it.
        let level = -0.05 + 1.5 + LIFT_M;
        for x0 in [-2.0, 0.0, 2.0] {
            for k in 0..4 {
                let got = y([x0, 0.0], k);
                assert!((got - level).abs() < 1e-5, "cell at {x0} corner {k}: {got}");
            }
        }
        // The film (z from 6): each interior corner is the mean of the grounds of the cells
        // around it, so the quad follows the ground, the depth and the lift over it: the first
        // cell's corners at x = -2 (0.1 below its centre, with no cell to the left: its own
        // level) and x = 0 (the grounds of the two cells around it: 0).
        assert!((y([-2.0, 6.0], 0) - (-0.05 + 0.01 + LIFT_M)).abs() < 1e-5);
        assert!((y([-2.0, 6.0], 2) - (0.0 + 0.01 + LIFT_M)).abs() < 1e-5);
        assert!((y([0.0, 6.0], 0) - (0.0 + 0.01 + LIFT_M)).abs() < 1e-5);
        assert!((y([0.0, 6.0], 2) - (0.1 + 0.01 + LIFT_M)).abs() < 1e-5);
        // Where the ground rises over the water's level (a bank), the water lies on the ground.
        assert!((surface_at(&[], [0, 0], 0.1, 0.5) - (0.5 + LIFT_M)).abs() < 1e-9);
    }

    #[test]
    fn water_on_a_road_lies_on_the_road_and_under_a_bridge_on_the_ground() {
        let field = flat();
        let mut world = World::new("lane", 1);
        let mut road = gamecraft_world::Road::new(vec![[-32.0, 0.0], [32.0, 0.0]]);
        road.width_m = 4.0;
        road.lift_m = 0.1;
        let mut bridge = gamecraft_world::Road::new(vec![[-32.0, 20.0], [32.0, 20.0]]);
        bridge.width_m = 4.0;
        bridge.lift_m = 1.0;
        for road in [road, bridge] {
            world
                .add_entity(gamecraft_world::EntityDraft {
                    components: vec![gamecraft_world::Component::Road(road)],
                    ..gamecraft_world::EntityDraft::default()
                })
                .unwrap();
        }
        let roads: Vec<(&Entity, &Road)> = world
            .entities()
            .filter_map(|e| Some((e, e.road()?)))
            .collect();
        assert_eq!(roads.len(), 2);
        // Cells of 2 m: two with their centres on the lane (x = -1 and 1, z = 1), two with
        // theirs on the bridge's course (z = 21), and one on the grass between.
        let cells: Vec<RunoffViewCell> = [(-1i64, 0i64), (0, 0), (-1, 10), (0, 10), (5, 5)]
            .into_iter()
            .map(|(ix, iz)| cell(ix, iz, 0.06, 0.0))
            .collect();
        let mut view = view(cells);
        view.cell_m = 2.0;
        let meshes = meshes_over(&view, &field, &roads);
        assert_eq!(meshes.water_cells, 5);
        // The first corner's height of the quad whose first corner is `at`.
        let y = |at: [f64; 2]| {
            meshes
                .water
                .positions
                .chunks(4)
                .find(|q| [f64::from(q[0][0]), f64::from(q[0][2])] == at)
                .map(|q| f64::from(q[0][1]))
                .unwrap_or(f64::NAN)
        };
        // On the road: its surface (0.1) plus the depth and the lift.
        assert!((y([-2.0, 0.0]) - 0.1 - 0.06 - LIFT_M).abs() < 1e-5);
        assert!((y([0.0, 0.0]) - 0.1 - 0.06 - LIFT_M).abs() < 1e-5);
        // Under the bridge (lifted to the metre): the ground.
        assert!((y([-2.0, 20.0]) - 0.06 - LIFT_M).abs() < 1e-5);
        assert!((y([0.0, 20.0]) - 0.06 - LIFT_M).abs() < 1e-5);
        // On the grass.
        assert!((y([10.0, 10.0]) - 0.06 - LIFT_M).abs() < 1e-5);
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
