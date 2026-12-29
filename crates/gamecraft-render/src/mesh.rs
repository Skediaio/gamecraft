//! The GPU-free half of the adapter: triangle meshes in plain arrays.
//!
//! - [`terrain_chunks`]: a height field as chunks of at most [`TERRAIN_CHUNK_CELLS`] cells per
//!   side, each cell split along the diagonal from sample (col, row) to (col + 1, row + 1), the
//!   same two triangles `HeightField::height_at` interpolates over, with the terrain's painted
//!   layer weights, or (a terrain without layers) grass, earth and rock by slope.
//! - [`terrain_apron`]: a ring of extra mesh round the terrain that eases its edge down (or up)
//!   to the endless ground plane. It is scenery only, **not walkable ground**: the height field
//!   and the simulation know nothing of it, and nothing may stand on it or be placed by it.
//! - [`unit_box`], [`unit_sphere`], [`unit_cylinder`]: the shapes, one metre across and tall,
//!   standing on the origin (base at y = 0), to be scaled per entity.
//! - [`decal_quad`]: the quad every decal is drawn with, a metre square facing +Z.
//! - [`character`]: a character's body and the visor that shows where it faces.
//! - [`water_polygon`], [`water_fan`]: a flat water surface over an outline (a pond).
//! - [`water_strip`]: the surface of a river along its course, where the simulation says the
//!   water is and how high.
//!
//! Triangles are counter-clockwise seen from outside (from above, for the terrain); normals
//! are unit length.

use gamecraft_math::Portable;
use gamecraft_world::{Character, HeightField, RiverCourse};
use glam::{DMat4, DVec3};

/// Most cells along one side of a terrain chunk.
pub const TERRAIN_CHUNK_CELLS: usize = 64;
/// Terrain layer of gentle ground (grass).
pub const LAYER_GRASS: usize = 0;
/// Terrain layer between gentle and steep ground (bare earth).
pub const LAYER_EARTH: usize = 1;
/// Terrain layer of steep ground (rock).
pub const LAYER_ROCK: usize = 2;
/// How many terrain layers the weights use.
pub const TERRAIN_LAYERS: usize = 3;
/// Up to this slope (degrees) the ground is all grass; grass is gone at `GRASS_END_DEG`.
pub const GRASS_FULL_DEG: f64 = 20.0;
/// The slope (degrees) where grass has given way.
pub const GRASS_END_DEG: f64 = 35.0;
/// The slope (degrees) where rock starts to show.
pub const ROCK_START_DEG: f64 = 30.0;
/// From this slope (degrees) the ground is all rock.
pub const ROCK_FULL_DEG: f64 = 45.0;

/// Segments round the sphere and the cylinder.
const ROUND_SEGMENTS: usize = 32;
/// Rings from pole to pole of the sphere.
const SPHERE_RINGS: usize = 16;
/// Head radius as a share of a character's height (capped by its radius).
const HEAD_SHARE: f64 = 0.12;
/// The visor's width, height and depth as shares of the head radius.
const VISOR_SIZE: [f64; 3] = [1.4, 0.5, 0.6];

/// A triangle mesh in plain arrays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshData {
    /// Vertex positions, metres.
    pub positions: Vec<[f32; 3]>,
    /// Unit vertex normals, one per position.
    pub normals: Vec<[f32; 3]>,
    /// Three indices per triangle, counter-clockwise seen from outside.
    pub indices: Vec<u32>,
    /// Texture coordinates, one per position, when the mesh has any.
    pub uvs: Option<Vec<[f32; 2]>>,
}

impl MeshData {
    /// How many triangles the mesh holds.
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// The smallest and largest coordinates of the positions; `None` for an empty mesh.
    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        let mut it = self.positions.iter();
        let first = *it.next()?;
        Some(it.fold(
            (first, first),
            |([lx, ly, lz], [hx, hy, hz]), &[x, y, z]| {
                (
                    [lx.min(x), ly.min(y), lz.min(z)],
                    [hx.max(x), hy.max(y), hz.max(z)],
                )
            },
        ))
    }

    /// The triangles as index triples.
    pub fn triangles(&self) -> impl Iterator<Item = [u32; 3]> + '_ {
        // A trailing incomplete triangle is ignored.
        self.indices.as_chunks::<3>().0.iter().copied()
    }

    /// Adds a vertex and returns its index.
    fn vertex(&mut self, position: [f64; 3], normal: [f64; 3]) -> u32 {
        let index = u32::try_from(self.positions.len()).unwrap_or(u32::MAX);
        self.positions.push(position.map(|v| v as f32));
        self.normals.push(normal.map(|v| v as f32));
        index
    }

    /// Appends `other` as it is, beside what the mesh holds: two meshes over the same
    /// ground in the same frame become one. Texture coordinates are kept when both have
    /// them, and dropped when either lacks them.
    pub fn append(&mut self, other: &MeshData) {
        let base = u32::try_from(self.positions.len()).unwrap_or(u32::MAX);
        self.positions.extend_from_slice(&other.positions);
        self.normals.extend_from_slice(&other.normals);
        self.indices
            .extend(other.indices.iter().map(|i| i.saturating_add(base)));
        self.uvs = match (self.uvs.as_mut(), other.uvs.as_ref()) {
            (Some(mine), Some(theirs)) => Some({
                mine.extend_from_slice(theirs);
                std::mem::take(mine)
            }),
            _ => None,
        };
    }

    /// Appends `other`, moved by `transform` (a turn and a move, no scale): the normals
    /// are turned with it.
    fn append_turned(&mut self, other: &MeshData, transform: glam::DMat4) {
        let base = u32::try_from(self.positions.len()).unwrap_or(u32::MAX);
        for (p, n) in other.positions.iter().zip(&other.normals) {
            let p = transform.transform_point3(DVec3::new(
                f64::from(p[0]),
                f64::from(p[1]),
                f64::from(p[2]),
            ));
            let n = transform.transform_vector3(DVec3::new(
                f64::from(n[0]),
                f64::from(n[1]),
                f64::from(n[2]),
            ));
            self.vertex(p.to_array(), normalised(n.to_array()));
        }
        self.indices
            .extend(other.indices.iter().map(|i| i.saturating_add(base)));
    }

    /// Adds a triangle.
    fn triangle(&mut self, a: u32, b: u32, c: u32) {
        self.indices.extend([a, b, c]);
    }

    /// Appends `other`, scaled per axis and then moved by `offset`. Normals follow the scale
    /// (divided by it and normalised), so a stretched shape still shades right.
    fn append_transformed(&mut self, other: &MeshData, scale: [f64; 3], offset: [f64; 3]) {
        let base = u32::try_from(self.positions.len()).unwrap_or(u32::MAX);
        for (p, n) in other.positions.iter().zip(&other.normals) {
            let position = [0, 1, 2].map(|k| {
                f64::from(p.get(k).copied().unwrap_or(0.0)) * scale.get(k).copied().unwrap_or(1.0)
                    + offset.get(k).copied().unwrap_or(0.0)
            });
            let bent = [0, 1, 2].map(|k| {
                f64::from(n.get(k).copied().unwrap_or(0.0)) / scale.get(k).copied().unwrap_or(1.0)
            });
            self.vertex(position, normalised(bent));
        }
        self.indices
            .extend(other.indices.iter().map(|i| i.saturating_add(base)));
    }
}

/// A unit vector along `v`, or +Y for a zero or non-finite one.
fn normalised(v: [f64; 3]) -> [f64; 3] {
    let [x, y, z] = v;
    let len = (x * x + y * y + z * z).sqrt();
    if len.is_finite() && len > 0.0 {
        v.map(|c| c / len)
    } else {
        [0.0, 1.0, 0.0]
    }
}

/// One terrain chunk: its mesh and the layer weights of its vertices.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TerrainChunkMesh {
    /// The height field column of the chunk's first vertex.
    pub first_col: usize,
    /// The height field row of the chunk's first vertex.
    pub first_row: usize,
    /// Positions in world coordinates, normals from the height field.
    pub mesh: MeshData,
    /// Per vertex the weights of up to eight layers, summing to 255: the height field's
    /// painted weights, or [`layer_weights`] by slope without layers.
    pub weights: Vec<[u8; 8]>,
}

/// The height field as chunks of at most [`TERRAIN_CHUNK_CELLS`] x [`TERRAIN_CHUNK_CELLS`]
/// cells, in row-major chunk order.
///
/// Every sample is a vertex; neighbouring chunks share the samples on their border (the same
/// positions, normals and weights). Each cell is split along the diagonal from sample
/// (col, row) to (col + 1, row + 1), so the mesh is exactly the surface `height_at` answers
/// for. A field with fewer than two samples per side gives no chunks.
pub fn terrain_chunks(heights: &HeightField) -> Vec<TerrainChunkMesh> {
    terrain_chunks_kept(heights, &mut |_| true)
}

/// [`terrain_chunks`] of the chunks `kept` wants: each is asked, before its mesh is made,
/// with its square on the ground as `[min x, min z, max x, max z]`, metres. A host that
/// streams cells keeps the chunks of its resident cells and no other (`docs/design/streaming.md`).
pub fn terrain_chunks_kept(
    heights: &HeightField,
    kept: &mut dyn FnMut([f64; 4]) -> bool,
) -> Vec<TerrainChunkMesh> {
    let (cols, rows) = (heights.cols(), heights.rows());
    if cols < 2 || rows < 2 {
        return Vec::new();
    }
    let (cells_x, cells_z) = (cols - 1, rows - 1);
    let [x0, z0] = heights.min();
    let cell = heights.cell_m();
    let mut chunks = Vec::new();
    for first_row in (0..cells_z).step_by(TERRAIN_CHUNK_CELLS) {
        for first_col in (0..cells_x).step_by(TERRAIN_CHUNK_CELLS) {
            let nx = TERRAIN_CHUNK_CELLS.min(cells_x - first_col);
            let nz = TERRAIN_CHUNK_CELLS.min(cells_z - first_row);
            let box_xz = [
                x0 + first_col as f64 * cell,
                z0 + first_row as f64 * cell,
                x0 + (first_col + nx) as f64 * cell,
                z0 + (first_row + nz) as f64 * cell,
            ];
            if kept(box_xz) {
                chunks.push(terrain_chunk(heights, first_col, first_row, nx, nz));
            }
        }
    }
    chunks
}

/// The bytes VisionCraft packs a vertex of a mesh into, whoever uploads it: position, normal,
/// face id, uv and wind. What a host counts for a mesh's upload, with four bytes an index.
pub const GPU_VERTEX_BYTES: u64 = 44;

/// The bytes a mesh uploads as ([`terrain_chunk_bytes`] for a terrain chunk): its vertices,
/// packed by the renderer, and its indices.
pub fn mesh_bytes(mesh: &MeshData) -> u64 {
    packed_bytes(mesh.positions.len(), mesh.indices.len())
}

/// The bytes `vertices` vertices and `indices` indices upload as ([`mesh_bytes`]).
pub fn packed_bytes(vertices: usize, indices: usize) -> u64 {
    vertices as u64 * GPU_VERTEX_BYTES + indices as u64 * 4
}

/// The bytes a terrain chunk uploads as: its vertices with the layers' weights (eight bytes a
/// vertex) and its indices.
pub fn terrain_chunk_bytes(chunk: &TerrainChunkMesh) -> u64 {
    mesh_bytes(&chunk.mesh) + chunk.weights.len() as u64 * 8
}

/// The bytes the chunk of `nx` x `nz` cells uploads as, before its mesh is made.
pub fn chunk_bytes(nx: usize, nz: usize) -> u64 {
    let vertices = (nx + 1) * (nz + 1);
    vertices as u64 * (GPU_VERTEX_BYTES + 8) + (nx * nz * 6) as u64 * 4
}

/// The bytes the chunk that starts at sample (`first_col`, `first_row`) of a field of `cols` by
/// `rows` samples uploads as, before it is made.
pub fn chunk_bytes_of(cols: usize, rows: usize, first_col: usize, first_row: usize) -> u64 {
    let nx = TERRAIN_CHUNK_CELLS.min(cols.saturating_sub(1).saturating_sub(first_col));
    let nz = TERRAIN_CHUNK_CELLS.min(rows.saturating_sub(1).saturating_sub(first_row));
    chunk_bytes(nx, nz)
}

/// The bytes the chunk that starts at sample (`first_col`, `first_row`) uploads as, before it
/// is made.
pub fn chunk_cost(heights: &HeightField, first_col: usize, first_row: usize) -> u64 {
    chunk_bytes_of(heights.cols(), heights.rows(), first_col, first_row)
}

/// The cells along x of the chunk that starts at column `first_col`.
fn chunk_nx(heights: &HeightField, first_col: usize) -> usize {
    TERRAIN_CHUNK_CELLS.min(heights.cols().saturating_sub(1).saturating_sub(first_col))
}

/// The cells along z of the chunk that starts at row `first_row`.
fn chunk_nz(heights: &HeightField, first_row: usize) -> usize {
    TERRAIN_CHUNK_CELLS.min(heights.rows().saturating_sub(1).saturating_sub(first_row))
}

/// The chunk of the grid of [`terrain_chunks`] that starts at sample (`first_col`,
/// `first_row`), `None` for a sample no chunk starts at.
pub fn terrain_chunk_at(
    heights: &HeightField,
    first_col: usize,
    first_row: usize,
) -> Option<TerrainChunkMesh> {
    let (cells_x, cells_z) = (
        heights.cols().checked_sub(1)?,
        heights.rows().checked_sub(1)?,
    );
    if first_col >= cells_x || first_row >= cells_z {
        return None;
    }
    let nx = chunk_nx(heights, first_col);
    let nz = chunk_nz(heights, first_row);
    Some(terrain_chunk(heights, first_col, first_row, nx, nz))
}

/// The chunks of the grid of [`terrain_chunks`] whose square meets the rectangle from `min`
/// to `max` on the ground (`[x, z]`, metres, the corners in either order), as the column and
/// row of the sample each starts at, in (column, row) order: over a field of `cols` by `rows`
/// samples, `cell_m` metres apart, whose first sample is at `origin`. For a host that streams
/// cells and keeps a chunk while a resident cell touches it (`docs/design/streaming.md`).
pub fn chunk_starts(
    cols: usize,
    rows: usize,
    cell_m: f64,
    origin: [f64; 2],
    min: [f64; 2],
    max: [f64; 2],
) -> Vec<[usize; 2]> {
    if cols < 2 || rows < 2 {
        return Vec::new();
    }
    let (cells_x, cells_z) = (cols - 1, rows - 1);
    if !cell_m.is_finite() || cell_m <= 0.0 {
        return Vec::new();
    }
    // The chunks along an axis that meet the rectangle from `lo` to `hi`: by the chunk of
    // each edge, the first sample of which lies in it (the far edge lies on the first sample
    // outside the rectangle, and does not reach into the next chunk).
    let span =
        |lo: f64, hi: f64, start: f64, cells: usize| -> Option<std::ops::RangeInclusive<usize>> {
            let (lo, hi) = if lo <= hi { (lo, hi) } else { (hi, lo) };
            let most = (cells - 1) / TERRAIN_CHUNK_CELLS;
            let chunk_of =
                |metres: f64| ((metres - start) / cell_m / TERRAIN_CHUNK_CELLS as f64).floor();
            let (first, mut last) = (chunk_of(lo), chunk_of(hi));
            // The far edge is the first sample outside the rectangle: where it is a chunk's
            // first sample, exactly (a number, not a hair off it), that chunk is not reached.
            let samples = (hi - start) / cell_m;
            if hi > lo
                && samples.fract() == 0.0
                && (samples / TERRAIN_CHUNK_CELLS as f64).fract() == 0.0
            {
                last -= 1.0;
            }
            if !first.is_finite() || !last.is_finite() || last < 0.0 || first > most as f64 {
                return None;
            }
            let first = usize::try_from(first.max(0.0) as i64)
                .unwrap_or(0)
                .min(most);
            let last = usize::try_from(last as i64).unwrap_or(most).min(most);
            Some(first..=last)
        };
    let mut out = Vec::new();
    if let Some(cols) = span(min[0], max[0], origin[0], cells_x)
        && let Some(rows) = span(min[1], max[1], origin[1], cells_z)
    {
        for col in cols {
            for row in rows.clone() {
                // The sample each starts at ([`terrain_chunk_at`]), in (column, row) order.
                out.push([col * TERRAIN_CHUNK_CELLS, row * TERRAIN_CHUNK_CELLS]);
            }
        }
    }
    out
}

/// The chunks of the grid of [`terrain_chunks`] whose square meets the rectangle from `min`
/// to `max` on the ground: [`chunk_starts`] over `heights`.
pub fn terrain_chunks_in(heights: &HeightField, min: [f64; 2], max: [f64; 2]) -> Vec<[usize; 2]> {
    chunk_starts(
        heights.cols(),
        heights.rows(),
        heights.cell_m(),
        heights.min(),
        min,
        max,
    )
}

/// How many chunks [`terrain_chunks`] cuts `heights` into, however many are kept.
pub fn terrain_chunk_count(heights: &HeightField) -> usize {
    let (cols, rows) = (heights.cols(), heights.rows());
    if cols < 2 || rows < 2 {
        return 0;
    }
    (cols - 1).div_ceil(TERRAIN_CHUNK_CELLS) * (rows - 1).div_ceil(TERRAIN_CHUNK_CELLS)
}

/// The chunk of `nx` x `nz` cells starting at sample (`first_col`, `first_row`).
fn terrain_chunk(
    heights: &HeightField,
    first_col: usize,
    first_row: usize,
    nx: usize,
    nz: usize,
) -> TerrainChunkMesh {
    let [x0, z0] = heights.min();
    let cell = heights.cell_m();
    let mut mesh = MeshData::default();
    let mut weights = Vec::with_capacity((nx + 1) * (nz + 1));
    for r in 0..=nz {
        for c in 0..=nx {
            let (col, row) = (first_col + c, first_row + r);
            let h = heights.sample(col, row).map_or(0.0, f64::from);
            // The same formula as the height field's node position, so the bits agree.
            let x = x0 + col as f64 * cell;
            let z = z0 + row as f64 * cell;
            let normal = terrain_normal(heights, col, row);
            mesh.vertex([x, h, z], normal);
            weights.push(vertex_weights(heights, col, row, normal));
        }
    }
    let stride = u32::try_from(nx + 1).unwrap_or(u32::MAX);
    for r in 0..nz {
        for c in 0..nx {
            let i00 = u32::try_from(r * (nx + 1) + c).unwrap_or(u32::MAX);
            let i10 = i00.saturating_add(1);
            let i01 = i00.saturating_add(stride);
            let i11 = i01.saturating_add(1);
            // (col, row), (col + 1, row + 1), (col + 1, row) and (col, row), (col, row + 1),
            // (col + 1, row + 1): the height field's two triangles, wound to face up.
            mesh.triangle(i00, i11, i10);
            mesh.triangle(i00, i01, i11);
        }
    }
    TerrainChunkMesh {
        first_col,
        first_row,
        mesh,
        weights,
    }
}

/// Rings of vertices of the apron beyond the terrain's own border ring.
pub const APRON_RINGS: usize = 6;
/// The narrowest apron, metres.
pub const APRON_MIN_WIDTH_M: f64 = 16.0;
/// The apron's width as a share of the terrain's size.
pub const APRON_WIDTH_SHARE: f64 = 0.15;

/// How wide the apron round `heights` is, metres: `max(16 m, 15 % of the size)`.
pub fn apron_width_m(heights: &HeightField) -> f64 {
    let [x0, z0] = heights.min();
    let [x1, z1] = heights.max();
    let size = (x1 - x0).max(z1 - z0);
    APRON_MIN_WIDTH_M.max(APRON_WIDTH_SHARE * size)
}

/// `t` eased: 0 at 0, 1 at 1, flat at both ends.
fn smoothstep(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A ring of mesh round the height field that blends its border down (or up) to the endless
/// ground plane at `plane_height_m`, so the terrain does not end in a wall.
///
/// Ring 0 is the terrain's border samples, bit for bit (same positions, normals and weights as
/// [`terrain_chunks`]); ring [`APRON_RINGS`] lies [`apron_width_m`] outside the square at the
/// plane's height with the first layer (grass, or the terrain's first painted layer). In
/// between the height follows a smoothstep from the border height to the plane height, and
/// the layer weights fade to the first layer the same way.
/// Normals come from the apron's own surface (the terrain's at ring 0). The mesh is one chunk
/// at (0, 0); an empty chunk when the field has fewer than two samples per side.
///
/// The apron is scenery, **not walkable ground**: the height field and the simulation are
/// unchanged and know nothing of it.
pub fn terrain_apron(heights: &HeightField, plane_height_m: f64) -> TerrainChunkMesh {
    let (cols, rows) = (heights.cols(), heights.rows());
    if cols < 2 || rows < 2 {
        return TerrainChunkMesh::default();
    }
    let (lc, lr) = (cols - 1, rows - 1);
    // The border samples clockwise seen from above, starting at the north-west corner, each
    // with its outward direction (diagonal at the corners).
    let mut ring: Vec<(usize, usize, [f64; 2])> = Vec::new();
    let out = |c: usize, r: usize| {
        let ox = if c == 0 {
            -1.0
        } else if c == lc {
            1.0
        } else {
            0.0
        };
        let oz = if r == 0 {
            -1.0
        } else if r == lr {
            1.0
        } else {
            0.0
        };
        [ox, oz]
    };
    for c in 0..lc {
        ring.push((c, 0, out(c, 0)));
    }
    for r in 0..lr {
        ring.push((lc, r, out(lc, r)));
    }
    for c in (1..=lc).rev() {
        ring.push((c, lr, out(c, lr)));
    }
    for r in (1..=lr).rev() {
        ring.push((0, r, out(0, r)));
    }
    let per = ring.len();
    let width = apron_width_m(heights);
    let [x0, z0] = heights.min();
    let cell = heights.cell_m();
    let mut positions: Vec<[f64; 3]> = Vec::with_capacity(per * (APRON_RINGS + 1));
    let mut border_weights: Vec<[u8; 8]> = Vec::with_capacity(per);
    for k in 0..=APRON_RINGS {
        let t = k as f64 / APRON_RINGS as f64;
        let s = smoothstep(t);
        for &(c, r, [ox, oz]) in &ring {
            let h = heights.sample(c, r).map_or(0.0, f64::from);
            // The same formula as the terrain's vertices, so ring 0 agrees bit for bit.
            let x = x0 + c as f64 * cell;
            let z = z0 + r as f64 * cell;
            if k == 0 {
                let normal = terrain_normal(heights, c, r);
                border_weights.push(vertex_weights(heights, c, r, normal));
                positions.push([x, h, z]);
            } else {
                positions.push([
                    x + ox * width * t,
                    h + (plane_height_m - h) * s,
                    z + oz * width * t,
                ]);
            }
        }
    }
    // Triangles: quads between ring k and k + 1, wound to face up.
    let idx = |k: usize, i: usize| u32::try_from(k * per + i % per).unwrap_or(u32::MAX);
    let mut tris: Vec<[u32; 3]> = Vec::new();
    for k in 0..APRON_RINGS {
        for i in 0..per {
            let (a, b) = (idx(k, i), idx(k, i + 1));
            let (c, d) = (idx(k + 1, i), idx(k + 1, i + 1));
            tris.push([a, b, d]);
            tris.push([a, d, c]);
        }
    }
    // Normals: area-weighted from the apron's triangles; the terrain's own on ring 0.
    let mut sums = vec![[0.0f64; 3]; positions.len()];
    for tri in &tris {
        let p = tri.map(|i| positions.get(i as usize).copied().unwrap_or([0.0; 3]));
        let [a, b, c] = p;
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        for i in tri {
            if let Some(sum) = sums.get_mut(*i as usize) {
                for (s, n) in sum.iter_mut().zip(n) {
                    *s += n;
                }
            }
        }
    }
    let mut mesh = MeshData::default();
    let mut weights = Vec::with_capacity(positions.len());
    for (n, (position, sum)) in positions.iter().zip(&sums).enumerate() {
        let (k, i) = (n / per, n % per);
        let normal = match (k, ring.get(i)) {
            (0, Some(&(c, r, _))) => terrain_normal(heights, c, r),
            _ => normalised(*sum),
        };
        let w = if k == 0 {
            border_weights.get(i).copied().unwrap_or([0; 8])
        } else {
            let base = match ring.get(i) {
                Some(&(c, r, _)) if heights.layer_count() > 0 => {
                    heights.weight(c, r).unwrap_or(FIRST_LAYER)
                }
                _ => {
                    let [_, ny, _] = normal;
                    layer_weights(ny)
                }
            };
            fade_to_first(base, smoothstep(k as f64 / APRON_RINGS as f64))
        };
        mesh.vertex(*position, normal);
        weights.push(w);
    }
    for [a, b, c] in tris {
        mesh.triangle(a, b, c);
    }
    TerrainChunkMesh {
        first_col: 0,
        first_row: 0,
        mesh,
        weights,
    }
}

/// All weight on the first layer (grass, or the terrain's first painted layer).
const FIRST_LAYER: [u8; 8] = [255, 0, 0, 0, 0, 0, 0, 0];

/// The layer weights of the vertex at sample (`col`, `row`): the terrain's painted weights
/// when it has layers, else grass, earth and rock by the slope of `normal`.
fn vertex_weights(heights: &HeightField, col: usize, row: usize, normal: [f64; 3]) -> [u8; 8] {
    if heights.layer_count() > 0 {
        return heights.weight(col, row).unwrap_or(FIRST_LAYER);
    }
    let [_, normal_y, _] = normal;
    layer_weights(normal_y)
}

/// `weights` moved `share` (0 to 1) of the way to all of the first layer, still summing to
/// 255.
fn fade_to_first(weights: [u8; 8], share: f64) -> [u8; 8] {
    let keep = 1.0 - share.clamp(0.0, 1.0);
    let mut out = [0u8; 8];
    let mut rest: u8 = 255;
    for (o, w) in out.iter_mut().zip(weights).skip(1) {
        *o = (f64::from(w) * keep).round().clamp(0.0, 255.0) as u8;
        rest = rest.saturating_sub(*o);
    }
    out[0] = rest;
    out
}

/// The unit upward normal of the height field at sample (`col`, `row`), from central
/// differences of the neighbouring samples (one-sided at the border).
pub fn terrain_normal(heights: &HeightField, col: usize, row: usize) -> [f64; 3] {
    heights.sample_normal(col, row)
}

/// The layer weights of ground whose normal has `normal_y` as its upward part: grass up to
/// 20 degrees fading out by 35, rock from 30 degrees full at 45, bare earth in between. The
/// weights sum to 255 exactly; layers past [`TERRAIN_LAYERS`] are 0.
pub fn layer_weights(normal_y: f64) -> [u8; 8] {
    let slope_deg = normal_y.clamp(-1.0, 1.0).acos().to_degrees();
    let grass =
        1.0 - ((slope_deg - GRASS_FULL_DEG) / (GRASS_END_DEG - GRASS_FULL_DEG)).clamp(0.0, 1.0);
    let rock = ((slope_deg - ROCK_START_DEG) / (ROCK_FULL_DEG - ROCK_START_DEG)).clamp(0.0, 1.0);
    let to_byte = |w: f64| (w * 255.0).round().clamp(0.0, 255.0) as u8;
    let (g, r) = (to_byte(grass), to_byte(rock));
    let e = 255u8.saturating_sub(g).saturating_sub(r);
    // Rounding cannot overshoot (grass and rock never both exceed a third), but keep the sum.
    let r = 255u8.saturating_sub(g).saturating_sub(e);
    let mut weights = [0u8; 8];
    for (layer, w) in [(LAYER_GRASS, g), (LAYER_EARTH, e), (LAYER_ROCK, r)] {
        if let Some(slot) = weights.get_mut(layer) {
            *slot = w;
        }
    }
    weights
}

/// A flat water surface: the polygon `outline` (`[x, z]`, world axes, a closed line whose last
/// point joins its first) at the height `level`, facing up, one vertex per point and three
/// indices per triangle, by ear clipping: a pond is drawn as a mesh item with a water material
/// (`water.rs`). An outline that is not a simple polygon (fewer than three distinct points, or
/// no ear to cut: self-intersecting or degenerate) is an error that says so; the caller draws
/// it as a fan and names it.
pub fn water_polygon(outline: &[[f64; 2]], level: f64) -> Result<MeshData, String> {
    // Distinct points only: consecutive points closer than a millimetre are one.
    let mut points: Vec<[f64; 2]> = Vec::with_capacity(outline.len());
    for &p in outline {
        if p.iter().any(|v| !v.is_finite()) {
            return Err("an outline holds a number that is not finite".into());
        }
        if points.last().is_none_or(|q| dist2(p, *q) > 1e-6) {
            points.push(p);
        }
    }
    if let (Some(first), Some(last)) = (points.first(), points.last())
        && points.len() > 1
        && dist2(*first, *last) <= 1e-6
    {
        points.pop();
    }
    if points.len() < 3 {
        return Err(format!(
            "an outline needs at least three distinct points; this one has {}",
            points.len()
        ));
    }
    // Counter-clockwise in the (x, z) plane as the algebra counts it: the clipping's
    // convention. (Such a triangle faces down; the triangles are written reversed.)
    let area: f64 = (0..points.len())
        .map(|i| {
            let a = points.get(i).copied().unwrap_or_default();
            let b = points
                .get((i + 1) % points.len())
                .copied()
                .unwrap_or_default();
            a[0] * b[1] - b[0] * a[1]
        })
        .sum();
    if area < 0.0 {
        points.reverse();
    }
    let mut rest: Vec<usize> = (0..points.len()).collect();
    let mut triangles: Vec<[usize; 3]> = Vec::with_capacity(points.len().saturating_sub(2));
    // Ear clipping: a convex corner whose triangle holds none of the other points.
    while rest.len() > 3 {
        let n = rest.len();
        let ear = (0..n).find(|&k| {
            let tri = corner(&rest, &points, k);
            cross(tri[0], tri[1], tri[2]) > 1e-12
                && (0..n).all(|j| {
                    (j == k || j == (k + 1) % n || j == (k + n - 1) % n)
                        || !inside(
                            points
                                .get(rest.get(j).copied().unwrap_or(0))
                                .copied()
                                .unwrap_or_default(),
                            tri,
                        )
                })
        });
        match ear {
            Some(k) => {
                triangles.push([
                    rest.get((k + n - 1) % n).copied().unwrap_or(0),
                    rest.get(k).copied().unwrap_or(0),
                    rest.get((k + 1) % n).copied().unwrap_or(0),
                ]);
                rest.remove(k);
            }
            None => {
                return Err(
                    "an outline that is not a simple polygon (it crosses itself or runs back \
                     on itself) cannot be cut into triangles"
                        .into(),
                );
            }
        }
    }
    if let [a, b, c] = rest.get(0..3).unwrap_or(&[0, 0, 0]) {
        triangles.push([*a, *b, *c]);
    }
    let mut mesh = MeshData::default();
    let up = [0.0, 1.0, 0.0];
    let index: Vec<u32> = points
        .iter()
        .map(|&[x, z]| mesh.vertex([x, level, z], up))
        .collect();
    for [a, b, c] in triangles {
        let (Some(&i), Some(&j), Some(&k)) = (index.get(a), index.get(b), index.get(c)) else {
            continue;
        };
        let tri = [
            points.get(a).copied().unwrap_or_default(),
            points.get(b).copied().unwrap_or_default(),
            points.get(c).copied().unwrap_or_default(),
        ];
        // Reversed: counter-clockwise in (x, z) is clockwise seen from above. A lobe of a
        // self-intersecting outline (a bow tie) is wound the other way, and faces up as well.
        if cross(tri[0], tri[1], tri[2]) > 0.0 {
            mesh.triangle(i, k, j);
        } else {
            mesh.triangle(i, j, k);
        }
    }
    Ok(mesh)
}

/// A flat surface over `outline` at `level` as a fan from its first point: what an outline
/// that cannot be cut into triangles ([`water_polygon`]'s error) is drawn as.
pub fn water_fan(outline: &[[f64; 2]], level: f64) -> MeshData {
    let mut mesh = MeshData::default();
    let up = [0.0, 1.0, 0.0];
    let points: Vec<[f64; 2]> = outline
        .iter()
        .copied()
        .filter(|p| p.iter().all(|v| v.is_finite()))
        .collect();
    let index: Vec<u32> = points
        .iter()
        .map(|&[x, z]| mesh.vertex([x, level, z], up))
        .collect();
    for k in 1..points.len().saturating_sub(1) {
        let (Some(&p0), Some(&pk), Some(&pn)) = (points.first(), points.get(k), points.get(k + 1))
        else {
            continue;
        };
        let (Some(a), Some(b), Some(c)) = (
            index.first().copied(),
            index.get(k).copied(),
            index.get(k + 1).copied(),
        ) else {
            continue;
        };
        if cross(p0, pk, pn) > 0.0 {
            mesh.triangle(a, c, b);
        } else {
            mesh.triangle(a, b, c);
        }
    }
    mesh
}

/// The finest step of the arcs of a river's surface: a half-disc is 16 triangles.
const WATER_ARC_STEP_RAD: f64 = core::f64::consts::PI / 16.0;

/// The surface of a river ([`RiverCourse`]): the strip of water the simulation reads, drawn as
/// it is read ([`RiverCourse::place`]), facing up. Each piece of the course is a quad between
/// its cross-sections, sloping from the one end's level to the other's; a half-disc closes the
/// source and the mouth, at their levels; and where the course bends, the slice of the disc
/// beyond both cross-sections fills the outside of the bend, at the level of the corner. So
/// where the picture shows water is where [`RiverCourse::covers`] says water, at the height of
/// [`RiverCourse::place`].
///
/// VisionCraft blends a water surface over the scene (`water.rs`), so a point that two of its
/// triangles cover reads darker. Inside a bend the quads of the two pieces overlap: the kite of
/// the two inside edges, which reaches half the width times the tangent of half the turn along
/// the inside bank. So the piece that leaves the bend gives that kite up to the piece before,
/// which keeps its whole quad: the piece is cut from the vertex to the inside corner of the
/// piece before and on to the point where the two inside edges meet, which leaves it a pentagon
/// from the vertex and a sliver along its inside bank. The cut is made when the piece is longer
/// than half the width times the tangent of the turn (the pentagon is convex then) and than the
/// kite, and the piece before keeps its whole inside bank there, the kite at its own height.
/// The course counts the piece after the bend for the half of the kite that lies next to the
/// corner, the nearer one there: that half stands at the level of the piece before, which
/// differs by the fall over half the width times the sine of the turn at the corner (2.4 cm on
/// a brook falling 1.5 cm per metre in a bend of 31 degrees), and the two surfaces stand apart
/// along the inside bank by as much. A straight course, a hairpin, a sharper or a shorter bend
/// keeps the two whole quads, and with them the overlap.
///
/// VisionCraft draws an item as flat water with one reflection plane, at the top of what is
/// visible of it: a river's planar reflection covers what lies within 5 cm of that top, and the
/// rest reflects the screen or the sky (`water.rs`). A course that cannot be read gives no
/// triangles.
///
/// A river that widens and narrows ([`RiverCourse::widths_m`]) is drawn as it is read too: each
/// piece is the trapezoid between its two cross-sections, each of the width at its point, and
/// the discs at the ends and outside the bends have the width at their point. A bend is cut
/// only where the river has one width from the point before it to the point after it; where
/// it widens or narrows through a bend the two pieces keep their overlap inside it.
pub fn water_strip(course: &RiverCourse) -> MeshData {
    let mut mesh = MeshData::default();
    let widest = course.max_half_width();
    let points = &course.points;
    // Half the width at point `i` of the course: the river's own where it has one width.
    let half_at = |i: usize| course.half_width_at_point(i);
    if points.len() < 2
        || widest <= 0.0
        || !widest.is_finite()
        || points.iter().flatten().any(|c| !c.is_finite())
    {
        return mesh;
    }
    let up = [0.0, 1.0, 0.0];
    // A triangle facing up, whatever the order its corners are given in.
    let tri = |mesh: &mut MeshData, corner: [[f64; 3]; 3], normal: [f64; 3]| {
        let index: Vec<u32> = corner.iter().map(|&p| mesh.vertex(p, normal)).collect();
        let (Some(i), Some(j), Some(k)) = (index.first(), index.get(1), index.get(2)) else {
            return;
        };
        // As `water_polygon`: counter-clockwise in (x, z) as the algebra counts it faces down.
        if cross(xz(corner[0]), xz(corner[1]), xz(corner[2])) > 0.0 {
            mesh.triangle(*i, *k, *j);
        } else {
            mesh.triangle(*i, *j, *k);
        }
    };
    // A fan from `centre` over the arc of `radius` from angle `from` through `sweep` radians
    // (in the (x, z) plane as the algebra counts it), at the centre's height.
    let fan = |mesh: &mut MeshData, centre: [f64; 3], from: f64, sweep: f64, radius: f64| {
        let segments = ((sweep.abs() / WATER_ARC_STEP_RAD).ceil() as usize).max(1);
        let mut arc: Vec<[f64; 3]> = Vec::with_capacity(segments.saturating_add(1));
        for k in 0..=segments {
            let (sin, cos) = (from + sweep * (k as f64) / (segments as f64)).psin_cos();
            arc.push([
                centre[0] + radius * cos,
                centre[1],
                centre[2] + radius * sin,
            ]);
        }
        for pair in arc.windows(2) {
            let (Some(a), Some(b)) = (pair.first(), pair.get(1)) else {
                continue;
            };
            tri(mesh, [centre, *a, *b], up);
        }
    };
    // Each piece: its unit direction on the ground plane, and its length; `None` for a piece
    // of no length (a course read from whatever it was given).
    let pieces: Vec<Option<([f64; 2], f64)>> = points
        .iter()
        .zip(points.iter().skip(1))
        .map(|(a, b)| {
            let (dx, dy, dz) = (b[0] - a[0], b[1] - a[1], b[2] - a[2]);
            let len2 = dx * dx + dz * dz;
            (len2 > 0.0 && len2.is_finite() && dy.is_finite()).then(|| {
                let len = len2.sqrt();
                ([dx / len, dz / len], len)
            })
        })
        .collect();
    // A bend's cut out of the piece that leaves it.
    struct Cut {
        // How far the two inside edges meet before the vertex, metres.
        miter: f64,
        // The side of the piece that is the inside of the bend: +1 the one its `across`
        // direction points at, -1 the other.
        side: f64,
        // The unit direction of the piece before.
        before: [f64; 2],
    }
    // The cut in piece `k`, which leaves the vertex `points[k]`. `before` is the cut at the
    // vertex where the piece before began, as (miter, side): two cuts on the same side of one
    // piece must not meet inside it.
    let notch = |k: usize, before: Option<(f64, f64)>| -> Option<Cut> {
        if k == 0 {
            return None;
        }
        let (Some((d0, len0)), Some((d1, len1))) = (
            pieces.get(k - 1).copied().flatten(),
            pieces.get(k).copied().flatten(),
        ) else {
            return None;
        };
        let dot = d0[0] * d1[0] + d0[1] * d1[1];
        let turn = d0[0] * d1[1] - d0[1] * d1[0];
        // A straight course (turn 0, forwards) and a hairpin (turn 0, back on itself) are not
        // cut.
        if turn == 0.0 {
            return None;
        }
        // The cut is that of two strips of one width: a river that widens or narrows from the
        // point before the bend to the point after it keeps its two whole pieces.
        let half = half_at(k);
        if half_at(k - 1) != half || half_at(k.saturating_add(1)) != half {
            return None;
        }
        let sine = turn.abs();
        let side = if turn > 0.0 { 1.0 } else { -1.0 };
        // The inside corner of the piece before lies `half sine` along this piece: the piece
        // must be longer than that, and longer than half the width times the tangent of the turn
        // for the pentagon left to be convex; and the miter must fall on the inside bank of both
        // pieces.
        let miter = half * (1.0 - dot) / sine;
        let inside = half * sine < len1
            && len1 * dot > half * sine
            && miter > 0.0
            && miter < len1
            && miter < len0;
        let apart = before.is_none_or(|(miter_before, side_before)| {
            side_before != side || miter_before + miter < len0
        });
        (inside && apart).then_some(Cut {
            miter,
            side,
            before: d0,
        })
    };
    // The quads between the cross-sections, sloping along each piece; `before` is the cut at
    // the vertex where the piece began.
    let mut before: Option<(f64, f64)> = None;
    for (k, ((a, b), piece)) in points
        .iter()
        .zip(points.iter().skip(1))
        .zip(&pieces)
        .enumerate()
    {
        let Some((d, len)) = piece else {
            before = None;
            continue;
        };
        let across = [-d[1], d[0]];
        // The unit normal of the sloping quad: the cross-section's direction, tilted along
        // the piece by its fall.
        let slope = (b[1] - a[1]) / len;
        let normal = [-slope * d[0], 1.0, -slope * d[1]];
        let length = (normal[0] * normal[0] + 1.0 + normal[2] * normal[2]).sqrt();
        let normal = [normal[0] / length, 1.0 / length, normal[2] / length];
        let (ax, az) = (a[0], a[2]);
        let (bx, bz) = (b[0], b[2]);
        // Half the width at either end of the piece: a trapezoid where the river widens.
        let (half, half_far) = (half_at(k), half_at(k.saturating_add(1)));
        let near_l = [ax + half * across[0], a[1], az + half * across[1]];
        let near_r = [ax - half * across[0], a[1], az - half * across[1]];
        let far_l = [bx + half_far * across[0], b[1], bz + half_far * across[1]];
        let far_r = [bx - half_far * across[0], b[1], bz - half_far * across[1]];
        let cut = notch(k, before);
        before = cut.as_ref().map(|cut| (cut.miter, cut.side));
        let Some(cut) = cut else {
            tri(&mut mesh, [near_l, near_r, far_r], normal);
            tri(&mut mesh, [near_l, far_r, far_l], normal);
            continue;
        };
        // The pentagon from the vertex and the sliver along the inside bank, both on the piece's
        // own plane: the inside corner of the piece before lies `half sine` along the piece and
        // the miter `miter` metres along it, each at the piece's height there. The piece before
        // keeps the kite at its own height, so along the inside bank from that corner to the
        // miter the two stand apart by the fall of the course over that stretch.
        let (far_in, near_out, far_out) = if cut.side > 0.0 {
            (far_l, near_r, far_r)
        } else {
            (far_r, near_l, far_l)
        };
        let across0 = [-cut.before[1], cut.before[0]];
        let turn = cut.before[0] * d[1] - cut.before[1] * d[0];
        let inner = [
            a[0] + cut.side * half * across0[0],
            a[1] + (b[1] - a[1]) / len * (half * turn.abs()),
            a[2] + cut.side * half * across0[1],
        ];
        let miter = [
            inner[0] - cut.miter * cut.before[0],
            a[1] + (b[1] - a[1]) / len * cut.miter,
            inner[2] - cut.miter * cut.before[1],
        ];
        tri(&mut mesh, [*a, near_out, far_out], normal);
        tri(&mut mesh, [*a, far_out, far_in], normal);
        tri(&mut mesh, [*a, far_in, inner], normal);
        tri(&mut mesh, [inner, far_in, miter], normal);
    }
    // The angle of a direction on the ground plane, in the (x, z) plane as the algebra counts
    // it; and the direction a quarter turn from `d`.
    let angle_of = |d: [f64; 2]| d[1].patan2(d[0]);
    let quarter = |d: [f64; 2]| [-d[1], d[0]];
    // The disc at each end: behind the source, before the mouth, across the first and the last
    // piece that has a length.
    let (Some(source), Some(mouth)) = (points.first(), points.last()) else {
        return mesh;
    };
    if let Some((d, _)) = pieces.iter().flatten().next() {
        fan(
            &mut mesh,
            *source,
            angle_of(quarter(*d)),
            core::f64::consts::PI,
            half_at(0),
        );
    }
    if let Some((d, _)) = pieces.iter().flatten().next_back() {
        fan(
            &mut mesh,
            *mouth,
            angle_of(quarter(*d)),
            -core::f64::consts::PI,
            half_at(points.len().saturating_sub(1)),
        );
    }
    // Where the course bends, the slice beyond both cross-sections on the outside of the bend.
    for (before, ((v, _), (into, out))) in points
        .iter()
        .skip(1)
        .zip(points.iter().skip(2))
        .zip(pieces.iter().zip(pieces.iter().skip(1)))
        .enumerate()
    {
        let (Some((d0, _)), Some((d1, _))) = (into, out) else {
            continue;
        };
        let turn = d0[0] * d1[1] - d0[1] * d1[0];
        if turn == 0.0 && d0[0] * d1[0] + d0[1] * d1[1] > 0.0 {
            continue;
        }
        let (n0, n1) = ([-d0[1], d0[0]], [-d1[1], d1[0]]);
        // The rays the slice lies between: the cross-sections' directions on the side the
        // course turns away from.
        let (from_ray, to_ray) = if turn > 0.0 {
            ([-n0[0], -n0[1]], [-n1[0], -n1[1]])
        } else {
            (n0, n1)
        };
        let from = angle_of(from_ray);
        let mut sweep = angle_of(to_ray) - from;
        let full = 2.0 * core::f64::consts::PI;
        if sweep > core::f64::consts::PI {
            sweep -= full;
        } else if sweep <= -core::f64::consts::PI {
            sweep += full;
        }
        // The short way round lies in the slice when its middle is beyond the cross-section
        // of the piece that comes in; a hairpin's other half is the one.
        let (sin, cos) = (from + sweep * 0.5).psin_cos();
        if cos * d0[0] + sin * d0[1] < 0.0 {
            sweep -= if sweep > 0.0 { full } else { -full };
        }
        fan(
            &mut mesh,
            *v,
            from,
            sweep,
            half_at(before.saturating_add(1)),
        );
    }
    mesh
}

/// `[x, z]` of a position.
fn xz(p: [f64; 3]) -> [f64; 2] {
    [p[0], p[2]]
}

fn dist2(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)
}

/// The three points of corner `k` of the polygon `rest` (the point before, itself, the one
/// after).
fn corner(rest: &[usize], points: &[[f64; 2]], k: usize) -> [[f64; 2]; 3] {
    let n = rest.len();
    let at = |i: usize| {
        points
            .get(rest.get(i % n).copied().unwrap_or(0))
            .copied()
            .unwrap_or_default()
    };
    [at(k + n - 1), at(k), at(k + 1)]
}

/// Twice the signed area of the triangle (a, b, c) in the (x, z) plane as the algebra counts
/// it: positive when c lies to the left of a -> b (a convex corner of a counter-clockwise
/// polygon).
fn cross(a: [f64; 2], b: [f64; 2], c: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Whether `p` lies inside or on the edge of a counter-clockwise triangle (a, b, c).
fn inside(p: [f64; 2], [a, b, c]: [[f64; 2]; 3]) -> bool {
    cross(a, b, p) >= -1e-12 && cross(b, c, p) >= -1e-12 && cross(c, a, p) >= -1e-12
}

/// A box 1 m on each side standing on the origin: x and z from -0.5 to 0.5, y from 0 to 1.
/// Flat normals: four vertices per face.
pub fn unit_box() -> MeshData {
    let mut mesh = MeshData::default();
    // Each face: its normal and two in-face axes u, v with u x v = normal.
    let faces: [([f64; 3], [f64; 3], [f64; 3]); 6] = [
        ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
        ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
        ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
        ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ([0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]),
    ];
    for (n, u, v) in faces {
        let corner = |su: f64, sv: f64| {
            [0, 1, 2].map(|k| {
                let at = |a: [f64; 3]| a.get(k).copied().unwrap_or(0.0);
                0.5 * at(n) + 0.5 * su * at(u) + 0.5 * sv * at(v) + if k == 1 { 0.5 } else { 0.0 }
            })
        };
        let a = mesh.vertex(corner(-1.0, -1.0), n);
        let b = mesh.vertex(corner(1.0, -1.0), n);
        let c = mesh.vertex(corner(1.0, 1.0), n);
        let d = mesh.vertex(corner(-1.0, 1.0), n);
        mesh.triangle(a, b, c);
        mesh.triangle(a, c, d);
    }
    mesh
}

/// The quad a decal is drawn with ([`crate::decals`]): a metre wide and high, centred on the
/// origin in the plane z = 0, facing +Z, with texture coordinates: the image's top-left at
/// the top-left corner, v running downwards, the image once over the quad
/// ([`decal_quad_repeating`] with 1 and 1).
pub fn decal_quad() -> MeshData {
    decal_quad_repeating(1.0, 1.0)
}

/// [`decal_quad`] with its texture coordinates spanning the image `u` times along the quad's
/// width and `v` times along its height (a decal's `repeat_m`: the image repeats every so many
/// metres along a stain at a wall's foot). The texture is sampled to repeat outside 0..1; a
/// last repeat that does not fit shows the part of the image that falls on the quad.
pub fn decal_quad_repeating(u: f32, v: f32) -> MeshData {
    let mut mesh = MeshData::default();
    let n = [0.0, 0.0, 1.0];
    // Bottom-left, bottom-right, top-right, top-left.
    let a = mesh.vertex([-0.5, -0.5, 0.0], n);
    let b = mesh.vertex([0.5, -0.5, 0.0], n);
    let c = mesh.vertex([0.5, 0.5, 0.0], n);
    let d = mesh.vertex([-0.5, 0.5, 0.0], n);
    mesh.triangle(a, b, c);
    mesh.triangle(a, c, d);
    mesh.uvs = Some(vec![[0.0, v], [u, v], [u, 0.0], [0.0, 0.0]]);
    mesh
}

/// A quad 1 m by 1 m centred on the origin, in the x-y plane, showing its front to -Z (an
/// entity's front): seen by whoever the entity faces. Its texture coordinates span the quad
/// once, `u` to the viewer's right and `v` down from its top, so that the room behind a pane
/// (a `glow` with an `interior`, `crate::interior`) is laid out as the pane is: one cell as
/// wide and high as the pane, its ceiling up and its floor down.
pub fn glow_quad() -> MeshData {
    let mut mesh = MeshData::default();
    let n = [0.0, 0.0, -1.0];
    // Counter-clockwise seen from the front (from -Z, where the entity's +x is the viewer's
    // left): bottom-left, bottom-right, top-right, top-left; and so their texture coordinates.
    let a = mesh.vertex([0.5, -0.5, 0.0], n);
    let b = mesh.vertex([-0.5, -0.5, 0.0], n);
    let c = mesh.vertex([-0.5, 0.5, 0.0], n);
    let d = mesh.vertex([0.5, 0.5, 0.0], n);
    mesh.triangle(a, b, c);
    mesh.triangle(a, c, d);
    mesh.uvs = Some(vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]]);
    mesh
}

/// A sphere 1 m across standing on the origin (centre at y = 0.5): smooth normals, a single
/// vertex at each pole.
pub fn unit_sphere() -> MeshData {
    let mut mesh = MeshData::default();
    let r = 0.5;
    let bottom = mesh.vertex([0.0, 0.0, 0.0], [0.0, -1.0, 0.0]);
    let mut rings = Vec::new();
    for ring in 1..SPHERE_RINGS {
        // Polar angle from the bottom pole.
        let theta = std::f64::consts::PI * ring as f64 / SPHERE_RINGS as f64;
        let (y, horizontal) = (-theta.cos(), theta.sin());
        let first = u32::try_from(mesh.positions.len()).unwrap_or(u32::MAX);
        for s in 0..ROUND_SEGMENTS {
            let phi = std::f64::consts::TAU * s as f64 / ROUND_SEGMENTS as f64;
            let (nx, nz) = (horizontal * phi.cos(), horizontal * phi.sin());
            mesh.vertex([r * nx, r + r * y, r * nz], [nx, y, nz]);
        }
        rings.push(first);
    }
    let top = mesh.vertex([0.0, 1.0, 0.0], [0.0, 1.0, 0.0]);
    let segments = u32::try_from(ROUND_SEGMENTS).unwrap_or(u32::MAX);
    let next = |s: u32| (s + 1) % segments;
    if let (Some(&first), Some(&last)) = (rings.first(), rings.last()) {
        for s in 0..segments {
            mesh.triangle(bottom, first + s, first + next(s));
            mesh.triangle(top, last + next(s), last + s);
        }
    }
    for pair in rings.windows(2) {
        if let [lower, upper] = *pair {
            for s in 0..segments {
                let (a, b) = (lower + s, lower + next(s));
                let (c, d) = (upper + next(s), upper + s);
                mesh.triangle(a, d, c);
                mesh.triangle(a, c, b);
            }
        }
    }
    mesh
}

/// An upright cylinder 1 m across and 1 m tall standing on the origin: a smooth side and flat
/// caps.
pub fn unit_cylinder() -> MeshData {
    round_cylinder(ROUND_SEGMENTS)
}

/// Sides of the tube a cable's segments are drawn with ([`unit_tube`]): a cable is a few
/// pixels wide, so eight are enough where a shape's cylinder has 32.
pub const TUBE_SIDES: usize = 8;

/// An upright tube 1 m across and 1 m tall standing on the origin: the same shape as
/// [`unit_cylinder`] with [`TUBE_SIDES`] sides, a smooth side and flat caps. One instance per
/// segment of a cable, scaled to the segment's length and the cable's thickness.
pub fn unit_tube() -> MeshData {
    round_cylinder(TUBE_SIDES)
}

/// An upright cylinder 1 m across and 1 m tall standing on the origin with `sides` sides: a
/// smooth side (the normals point outwards) and flat caps.
fn round_cylinder(sides: usize) -> MeshData {
    let mut mesh = MeshData::default();
    let r = 0.5;
    let segments = u32::try_from(sides).unwrap_or(u32::MAX);
    let next = |s: u32| (s + 1) % segments;
    let around = |s: usize| {
        let phi = std::f64::consts::TAU * s as f64 / sides as f64;
        (phi.cos(), phi.sin())
    };
    // Side: a bottom and a top ring with outward normals.
    let side_bottom = u32::try_from(mesh.positions.len()).unwrap_or(u32::MAX);
    for s in 0..sides {
        let (c, sn) = around(s);
        mesh.vertex([r * c, 0.0, r * sn], [c, 0.0, sn]);
    }
    let side_top = u32::try_from(mesh.positions.len()).unwrap_or(u32::MAX);
    for s in 0..sides {
        let (c, sn) = around(s);
        mesh.vertex([r * c, 1.0, r * sn], [c, 0.0, sn]);
    }
    for s in 0..segments {
        let (a, b) = (side_bottom + s, side_bottom + next(s));
        let (c, d) = (side_top + next(s), side_top + s);
        mesh.triangle(a, d, c);
        mesh.triangle(a, c, b);
    }
    // Caps: a centre and a ring each, with flat normals.
    for (y, ny) in [(0.0, -1.0), (1.0, 1.0)] {
        let centre = mesh.vertex([0.0, y, 0.0], [0.0, ny, 0.0]);
        let ring = u32::try_from(mesh.positions.len()).unwrap_or(u32::MAX);
        for s in 0..sides {
            let (c, sn) = around(s);
            mesh.vertex([r * c, y, r * sn], [0.0, ny, 0.0]);
        }
        for s in 0..segments {
            if ny > 0.0 {
                mesh.triangle(centre, ring + next(s), ring + s);
            } else {
                mesh.triangle(centre, ring + s, ring + next(s));
            }
        }
    }
    mesh
}

/// A wheel for the picture: the tyre, and apart what shows its rolling ([`wheel`]).
#[derive(Clone, Debug, PartialEq)]
pub struct WheelMeshes {
    /// The dark ring: its tread, its sides and the well that closes it in the middle.
    pub tyre: MeshData,
    /// Five spokes over the well and the hub cap, a hair wider than the tyre.
    pub spokes: MeshData,
}

/// The radius of the rim well, as a share of the wheel's.
const RIM_SHARE: f64 = 0.6;
/// How far the spokes and the hub cap stand proud of the tyre's side, as a share of the
/// wheel's radius.
const WHEEL_PROUD: f64 = 0.04;
/// How many spokes a wheel is drawn with.
pub const WHEEL_SPOKES: usize = 5;

/// A wheel of unit radius, its axle along x and its origin at the centre, for the wheel of a
/// vehicle whose model has no node of its own ([`crate::wheels`]): a tyre
/// [`crate::wheels::WIDTH_SHARE`] wide, a dark ring round a well, and apart what shows its
/// rolling: [`WHEEL_SPOKES`] spokes and the hub cap, a hair wider than the tyre so they are
/// not hidden in it. One instance per wheel, scaled by its radius on every axis. Triangles
/// are counter-clockwise seen from outside.
pub fn wheel() -> WheelMeshes {
    let width = crate::wheels::WIDTH_SHARE;
    let half = width / 2.0;
    // The tyre's cross-section, (x, r): up its left side, along its tread, down its right
    // side and back along the well's wall.
    let mut tyre = revolve(
        &[
            (-half, RIM_SHARE),
            (-half, 1.0),
            (half, 1.0),
            (half, RIM_SHARE),
        ],
        ROUND_SEGMENTS,
    );
    // The well: a thin disc in the middle of the ring that closes it.
    let well = revolve(
        &[
            (-0.02, 0.0),
            (-0.02, RIM_SHARE),
            (0.02, RIM_SHARE),
            (0.02, 0.0),
        ],
        ROUND_SEGMENTS,
    );
    tyre.append_transformed(&well, [1.0; 3], [0.0; 3]);
    // The spokes, from the hub to the rim, through the middle of the tyre and a hair proud
    // of its sides.
    let mut spokes = MeshData::default();
    for k in 0..WHEEL_SPOKES {
        let psi = std::f64::consts::TAU * k as f64 / WHEEL_SPOKES as f64;
        let mut spoke = MeshData::default();
        // The unit box stands on the origin and is centred on its other two axes: scaled to
        // the spoke, it starts at the axle and runs to the rim.
        spoke.append_transformed(
            &unit_box(),
            [width + 2.0 * WHEEL_PROUD, RIM_SHARE + 0.04, 0.16],
            [0.0; 3],
        );
        spokes.append_turned(&spoke, DMat4::from_rotation_x(psi));
    }
    // The hub cap.
    let proud = half + WHEEL_PROUD;
    let cap = revolve(
        &[(-proud, 0.0), (-proud, 0.18), (proud, 0.18), (proud, 0.0)],
        ROUND_SEGMENTS,
    );
    spokes.append_transformed(&cap, [1.0; 3], [0.0; 3]);
    WheelMeshes { tyre, spokes }
}

/// The surface of revolution about x of a cross-section given as `(x, r)` pairs, `sides`
/// segments round: walked with the outside on the right of the way (along the tread towards
/// +x, its normal points away from the axle). A profile point on the axle (`r` 0) closes the
/// surface there.
fn revolve(profile: &[(f64, f64)], sides: usize) -> MeshData {
    let mut mesh = MeshData::default();
    let around = |s: usize| {
        let phi = std::f64::consts::TAU * s as f64 / sides as f64;
        (phi.cos(), phi.sin())
    };
    for window in profile.windows(2) {
        let [(x0, r0), (x1, r1)] = *window else {
            continue;
        };
        let (dx, dr) = (x1 - x0, r1 - r0);
        let length = (dx * dx + dr * dr).sqrt();
        if length == 0.0 {
            continue;
        }
        let (nx, nr) = (-dr / length, dx / length);
        // The piece's two rings, from angle 0 round to it again: where each point is, and
        // its index in the mesh.
        let mut points: Vec<[[f64; 3]; 2]> = Vec::with_capacity(sides + 1);
        let mut indices: Vec<[u32; 2]> = Vec::with_capacity(sides + 1);
        for s in 0..=sides {
            let (c, sn) = around(s % sides);
            let at = [[x0, r0 * c, r0 * sn], [x1, r1 * c, r1 * sn]];
            let index = [
                mesh.vertex(at[0], [nx, nr * c, nr * sn]),
                mesh.vertex(at[1], [nx, nr * c, nr * sn]),
            ];
            points.push(at);
            indices.push(index);
        }
        for s in 0..sides {
            let (Some(at), Some(next), Some(id), Some(id_next)) = (
                points.get(s),
                points.get(s + 1),
                indices.get(s),
                indices.get(s + 1),
            ) else {
                continue;
            };
            let [a0, a1] = at;
            let [b0, b1] = next;
            let [i0, i1] = id;
            let [j0, j1] = id_next;
            // Round the piece: along ring 0, across, back along ring 1, across.
            let quad = [(*i0, *a0), (*j0, *b0), (*j1, *b1), (*i1, *a1)];
            let (c, sn) = around(s);
            push_ring_piece(&mut mesh, &quad, [nx, nr * c, nr * sn]);
        }
    }
    mesh
}

/// The four corners of a piece of a ring surface, in order round it ([`revolve`]), drawn
/// with the triangles among them that are not degenerate, counter-clockwise seen from the
/// side the surface's `normal` at the piece points to.
fn push_ring_piece(mesh: &mut MeshData, quad: &[(u32, [f64; 3]); 4], normal: [f64; 3]) {
    let mut flat = |(i, p): (u32, [f64; 3]), (j, q): (u32, [f64; 3]), (k, r): (u32, [f64; 3])| {
        if i == j || j == k || k == i {
            return;
        }
        let (u, v) = (
            [q[0] - p[0], q[1] - p[1], q[2] - p[2]],
            [r[0] - p[0], r[1] - p[1], r[2] - p[2]],
        );
        let cross = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let facing = cross[0] * normal[0] + cross[1] * normal[1] + cross[2] * normal[2];
        if facing < 0.0 {
            mesh.triangle(i, k, j);
        } else if facing > 0.0 {
            mesh.triangle(i, j, k);
        }
    };
    flat(quad[0], quad[1], quad[2]);
    flat(quad[0], quad[2], quad[3]);
}

/// A character's meshes in its own frame: base at the origin, facing -Z (yaw 0).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CharacterMeshes {
    /// A cylinder of the character's radius topped by a head sphere, `height_m` tall.
    pub body: MeshData,
    /// A small box on the front (-Z side) at eye height, so the facing is visible.
    pub visor: MeshData,
}

/// The body and visor of a character of the component's height, radius and eye height.
///
/// The head is a sphere of radius `min(radius_m, 0.12 * height_m)` whose top is at
/// `height_m`; the body is a cylinder of `radius_m` from the ground to the head's centre.
/// The visor sits on the front of the head (or of the body, below the head) at
/// `eye_height_m`.
pub fn character(c: &Character) -> CharacterMeshes {
    let height = c.height_m;
    let head_r = c.radius_m.min(HEAD_SHARE * height);
    let head_centre = height - head_r;
    let mut body = MeshData::default();
    body.append_transformed(
        &unit_cylinder(),
        [2.0 * c.radius_m, head_centre, 2.0 * c.radius_m],
        [0.0; 3],
    );
    body.append_transformed(
        &unit_sphere(),
        [2.0 * head_r; 3],
        [0.0, head_centre - head_r, 0.0],
    );
    let dy = c.eye_height_m - head_centre;
    let front = if dy.abs() < head_r {
        (head_r * head_r - dy * dy).sqrt()
    } else {
        c.radius_m
    };
    let size = VISOR_SIZE.map(|s| s * head_r);
    let [_, visor_h, _] = size;
    let mut visor = MeshData::default();
    // Centred on the surface in front: half of it stands out.
    visor.append_transformed(
        &unit_box(),
        size,
        [0.0, c.eye_height_m - visor_h / 2.0, -front],
    );
    CharacterMeshes { body, visor }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A river from (0, 0) to (40, 0) to (70, 30), 6 m wide, its surface falling from 10 m to
    /// 9.8 m to 9.5 m.
    fn bent() -> RiverCourse {
        RiverCourse::new(
            vec![[0.0, 10.0, 0.0], [40.0, 9.8, 0.0], [70.0, 9.5, 30.0]],
            6.0,
            1.0,
        )
    }

    /// A flat field of 2 m cells over `size_m` metres, centred on the origin.
    fn flat(size_m: f64) -> HeightField {
        gamecraft_world::Terrain {
            size_m,
            cell_m: 2.0,
            source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
            ..gamecraft_world::Terrain::default()
        }
        .build()
        .unwrap()
    }

    #[test]
    fn a_chunks_bytes_are_counted_from_its_samples_before_it_is_made() {
        // 300 m of 2 m cells: 150 cells a side, in chunks of 64 cells: two whole chunks and
        // a 22-cell one along each axis, nine in all.
        let heights = flat(300.0);
        let chunks = terrain_chunks(&heights);
        assert_eq!(chunks.len(), 9);
        for chunk in &chunks {
            let vertices = chunk.mesh.positions.len() as u64;
            let (nx, nz) = (
                chunk_nx(&heights, chunk.first_col),
                chunk_nz(&heights, chunk.first_row),
            );
            assert_eq!(vertices, ((nx + 1) * (nz + 1)) as u64);
            // VisionCraft packs a vertex in GPU_VERTEX_BYTES; a chunk's vertex carries the
            // layers' weights too, eight bytes.
            let want = vertices * (GPU_VERTEX_BYTES + 8) + chunk.mesh.indices.len() as u64 * 4;
            assert_eq!(terrain_chunk_bytes(chunk), want);
            assert_eq!(chunk_bytes(nx, nz), want, "counted from the cells alone");
        }
        assert_eq!(mesh_bytes(&MeshData::default()), 0);
        let mesh = MeshData {
            positions: vec![[0.0; 3]; 4],
            normals: vec![[0.0; 3]; 4],
            indices: vec![0, 1, 2, 0, 2, 3],
            uvs: None,
        };
        assert_eq!(mesh_bytes(&mesh), 4 * GPU_VERTEX_BYTES + 6 * 4);
    }

    #[test]
    fn the_chunks_a_rectangle_on_the_ground_touches() {
        let heights = flat(300.0);
        // The whole field.
        assert_eq!(
            terrain_chunks_in(&heights, [-150.0, -150.0], [150.0, 150.0]).len(),
            9
        );
        // A cell of 128 m at the origin: the chunks of samples 0..64 and 64..128 along each
        // axis: four, as the cell's edge at x = 0 is sample 75, in the second chunk. A cell
        // whose far edge is a chunk's first sample reaches that chunk's neighbour only.
        assert_eq!(
            terrain_chunks_in(&heights, [-64.0, -64.0], [64.0, 64.0]),
            vec![[0, 0], [0, 64], [64, 0], [64, 64]]
        );
        assert_eq!(
            terrain_chunks_in(&heights, [-22.0, -22.0], [106.0, 106.0]),
            vec![[64, 64]]
        );
        // A rectangle off the field touches nothing.
        assert!(terrain_chunks_in(&heights, [400.0, 400.0], [500.0, 500.0]).is_empty());
        // One chunk along x and one along z, whichever corner comes first: the far edge, x =
        // 106, is the second chunk's first sample (the field starts at -150), and a chunk is
        // not reached by its first sample alone.
        assert_eq!(
            terrain_chunks_in(&heights, [100.0, 100.0], [106.0, 102.0]),
            vec![[64, 64]]
        );
        assert_eq!(
            terrain_chunks_in(&heights, [106.0, 102.0], [100.0, 100.0]),
            vec![[64, 64]]
        );
        // A hair past that sample reaches it.
        assert_eq!(
            terrain_chunks_in(&heights, [100.0, 100.0], [106.001, 102.0]),
            vec![[64, 64], [128, 64]]
        );
        // One chunk, made alone, is the one the walk makes.
        let alone = terrain_chunk_at(&heights, 64, 128).unwrap();
        let walked = terrain_chunks(&heights)
            .into_iter()
            .find(|c| c.first_col == 64 && c.first_row == 128)
            .unwrap();
        assert_eq!(alone, walked);
        assert!(terrain_chunk_at(&heights, 150, 0).is_none());
        assert!(terrain_chunk_at(&heights, 0, 150).is_none());
        assert!(flat(8.0).sample(0, 0).is_some() && terrain_chunk_at(&flat(8.0), 0, 0).is_some());
    }

    /// The height of the surface of `mesh` over (`x`, `z`): of the first of its triangles that
    /// holds the point, by barycentric interpolation; `None` where it holds none.
    fn surface_over(mesh: &MeshData, x: f64, z: f64) -> Option<f64> {
        for tri in mesh.triangles() {
            let mut p = [[0.0; 2]; 3];
            let mut y = [0.0; 3];
            for k in 0..3 {
                let v = mesh.positions.get(tri[k] as usize).copied()?;
                p[k] = [f64::from(v[0]), f64::from(v[2])];
                y[k] = f64::from(v[1]);
            }
            let (a, b, c) = (p[0], p[1], p[2]);
            let det = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
            if det == 0.0 {
                continue;
            }
            let l0 = ((b[1] - c[1]) * (x - c[0]) + (c[0] - b[0]) * (z - c[1])) / det;
            let l1 = ((c[1] - a[1]) * (x - c[0]) + (a[0] - c[0]) * (z - c[1])) / det;
            let l2 = 1.0 - l0 - l1;
            if l0 >= -1e-9 && l1 >= -1e-9 && l2 >= -1e-9 {
                return Some(l0 * y[0] + l1 * y[1] + l2 * y[2]);
            }
        }
        None
    }

    #[test]
    fn a_river_s_strip_is_where_the_simulation_says_the_water_is_at_its_height() {
        let course = bent();
        let mesh = water_strip(&course);
        assert!(mesh.triangle_count() > 0);
        // Every triangle faces up, and every normal points up.
        for tri in mesh.triangles() {
            let p: Vec<[f64; 3]> = tri
                .iter()
                .map(|&i| {
                    mesh.positions
                        .get(i as usize)
                        .copied()
                        .unwrap_or_default()
                        .map(f64::from)
                })
                .collect();
            assert!(cross(xz(p[0]), xz(p[1]), xz(p[2])) <= 0.0, "{p:?}");
        }
        assert!(mesh.normals.iter().all(|n| n[1] > 0.99));
        // Over a grid of the ground plane, off the banks: the mesh holds water where the course
        // covers the point, at the level the course gives there. The discs are 16-gons, whose
        // chords lie up to 1.5 cm inside the bank, so within 2 cm of the bank either may say
        // water without the other. Inside a bend the piece that leaves it has given the kite to
        // the piece before (`water_strip`), at the level of the piece before, where the course
        // counts the piece after for the half of it next to the corner: the two levels differ
        // by centimetres there, and each is the level of a piece whose strip covers the point.
        let pieces = [
            RiverCourse::new(vec![course.points[0], course.points[1]], 6.0, 1.0),
            RiverCourse::new(vec![course.points[1], course.points[2]], 6.0, 1.0),
        ];
        let mut wet = 0;
        let mut x = -4.0;
        while x < 74.0 {
            let mut z = -4.0;
            while z < 34.0 {
                let covered = course.covers(x, z);
                let place = course.nearest(x, z).unwrap();
                let drawn = surface_over(&mesh, x, z);
                match (covered, drawn) {
                    (true, Some(height)) => {
                        wet += 1;
                        let on_a_piece = pieces.iter().any(|piece| {
                            piece
                                .place(x, z)
                                .is_some_and(|on| (height - on.level).abs() < 1e-5)
                        });
                        assert!(
                            on_a_piece,
                            "({x}, {z}): drawn {height}, the course {}",
                            place.level
                        );
                    }
                    (false, None) => {}
                    _ => assert!(
                        (place.across_m - 3.0).abs() < 2e-2,
                        "({x}, {z}): covered {covered}, drawn {drawn:?}, {} m from the course",
                        place.across_m
                    ),
                }
                z += 0.29;
            }
            x += 0.37;
        }
        assert!(wet > 3000, "{wet} points of water");
        // The ends' discs and the outside of the bend are the course's too.
        let place = course.place(-2.0, 0.0).unwrap();
        assert!((surface_over(&mesh, -2.0, 0.0).unwrap() - place.level).abs() < 1e-5);
        let place = course.place(41.0, -2.5).unwrap();
        assert!((surface_over(&mesh, 41.0, -2.5).unwrap() - place.level).abs() < 1e-5);
        assert!(surface_over(&mesh, 41.0, -3.5).is_none());
        assert!(surface_over(&mesh, -3.5, 0.0).is_none());
    }

    /// How many of the triangles of `mesh` hold (`x`, `z`) strictly inside them in the ground
    /// plane: more than one, and the point is drawn twice.
    fn layers_over(mesh: &MeshData, x: f64, z: f64) -> usize {
        mesh.triangles()
            .filter(|tri| {
                let mut p = [[0.0; 2]; 3];
                for (k, &i) in tri.iter().enumerate() {
                    let Some(v) = mesh.positions.get(i as usize) else {
                        return false;
                    };
                    p[k] = [f64::from(v[0]), f64::from(v[2])];
                }
                let (a, b, c) = (p[0], p[1], p[2]);
                let det = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
                let l0 = ((b[1] - c[1]) * (x - c[0]) + (c[0] - b[0]) * (z - c[1])) / det;
                let l1 = ((c[1] - a[1]) * (x - c[0]) + (a[0] - c[0]) * (z - c[1])) / det;
                let l2 = 1.0 - l0 - l1;
                det != 0.0 && l0 > 1e-9 && l1 > 1e-9 && l2 > 1e-9
            })
            .count()
    }

    #[test]
    fn the_inside_of_a_bend_is_drawn_once() {
        // VisionCraft blends a water surface over the scene, so a point that two triangles of
        // the strip cover reads darker: before the cut a dark kite lay on the inner bank of every
        // bend of these courses. Over a grid, no point well inside the course is strictly inside
        // two triangles, and every one still has a surface.
        let brook = RiverCourse::new(
            vec![[-10.0, 0.5, 4.0], [0.0, 0.3, 0.0], [6.0, 0.1, -8.0]],
            6.0,
            1.0,
        );
        let s_curve = RiverCourse::new(
            vec![
                [0.0, 1.0, 0.0],
                [20.0, 0.9, 0.0],
                [40.0, 0.8, 8.0],
                [60.0, 0.7, 0.0],
                [80.0, 0.6, 8.0],
            ],
            3.0,
            1.0,
        );
        let bent = bent();
        for course in [&bent, &brook, &s_curve] {
            let mesh = water_strip(course);
            let ([x0, z0], [x1, z1]) = course.bounds().expect("a course has bounds");
            let (mut twice, mut wet) = (Vec::new(), 0);
            let mut x = x0 - 1.0;
            while x < x1 + 1.0 {
                let mut z = z0 - 1.0;
                while z < z1 + 1.0 {
                    if course
                        .place(x, z)
                        .is_some_and(|on| on.across_m < course.half_width() - 0.05)
                    {
                        wet += 1;
                        if layers_over(&mesh, x, z) > 1 {
                            twice.push((x, z));
                        }
                        assert!(
                            surface_over(&mesh, x, z).is_some(),
                            "({x}, {z}) has no surface"
                        );
                    }
                    z += 0.29;
                }
                x += 0.37;
            }
            assert!(wet > 1000, "{wet} points of water");
            let first: Vec<_> = twice.iter().take(5).copied().collect();
            assert!(
                twice.is_empty(),
                "{} points of the water lie inside two triangles, the first {first:?}",
                twice.len()
            );
        }
    }

    #[test]
    fn a_river_that_narrows_is_drawn_where_it_is_wet_and_nowhere_else() {
        // 8 m wide at its source, 3 m at the bend and 8 m again at its mouth: over a grid, a
        // point well inside the bank the course says has a surface, at the course's level, and
        // a point well outside it has none.
        let narrowing = RiverCourse::new(
            vec![[0.0, 10.0, 0.0], [40.0, 9.8, 0.0], [70.0, 9.5, 30.0]],
            8.0,
            1.0,
        )
        .with_widths(vec![8.0, 3.0, 8.0]);
        // One that only narrows, straight: the trapezoid alone.
        let funnel = RiverCourse::new(vec![[0.0, 1.0, 0.0], [20.0, 0.5, 0.0]], 6.0, 1.0)
            .with_widths(vec![6.0, 2.0]);
        assert_eq!(water_strip(&funnel).triangle_count(), 2 + 16 + 16);
        for course in [&narrowing, &funnel] {
            let mesh = water_strip(course);
            let ([x0, z0], [x1, z1]) = course.bounds().expect("a course has bounds");
            let (mut wet, mut dry) = (0, 0);
            let mut x = x0 - 1.0;
            while x < x1 + 1.0 {
                let mut z = z0 - 1.0;
                while z < z1 + 1.0 {
                    let on = course.nearest(x, z).expect("a course has a nearest piece");
                    let drawn = surface_over(&mesh, x, z);
                    if on.across_m < on.half_width_m - 0.05 {
                        wet += 1;
                        let y = drawn.unwrap_or_else(|| panic!("({x}, {z}) has no surface"));
                        // Inside a bend the two pieces overlap, each at its own level:
                        // centimetres on this fall.
                        assert!((y - on.level).abs() < 0.05, "({x}, {z}): {y} {}", on.level);
                    } else if on.across_m > on.half_width_m + 0.05 && !course.covers(x, z) {
                        dry += 1;
                        assert!(drawn.is_none(), "({x}, {z}) is drawn and is dry");
                    }
                    z += 0.29;
                }
                x += 0.37;
            }
            assert!(wet > 500 && dry > 500, "{wet} wet, {dry} dry");
        }
        // At the narrow point the strip is 3 m wide, where a river of one width is 8 m wide.
        let mesh = water_strip(&funnel);
        assert!(surface_over(&mesh, 20.0, 0.9).is_some());
        assert!(surface_over(&mesh, 20.0, 1.1).is_none());
        assert!(surface_over(&mesh, 0.0, 2.9).is_some());
        // A bend the river keeps its width through is still cut, and one it narrows through
        // is not: the same course with one width draws the same triangles as before.
        let same = RiverCourse::new(narrowing.points.clone(), 8.0, 1.0);
        let even = same.clone().with_widths(vec![8.0, 8.0, 8.0]);
        assert_eq!(water_strip(&same).positions, water_strip(&even).positions);
        assert!(water_strip(&narrowing).triangle_count() < water_strip(&same).triangle_count());
        // Widths that cannot be read give no triangles.
        let broken = same.with_widths(vec![8.0, 0.0, 8.0]);
        assert_eq!(water_strip(&broken).triangle_count(), 0);
    }

    #[test]
    fn a_river_s_strip_is_two_quads_short_and_closes_hairpins_with_a_half_disc() {
        // A straight course: a quad, and a half-disc at either end.
        let straight = RiverCourse::new(vec![[0.0, 1.0, 0.0], [10.0, 0.5, 0.0]], 4.0, 0.0);
        assert_eq!(water_strip(&straight).triangle_count(), 2 + 16 + 16);
        // A course that comes back on itself ends where it began: the half-disc beyond the
        // turn is water, the one over the course's own quads is not drawn twice.
        let hairpin = RiverCourse::new(
            vec![[0.0, 10.0, 0.0], [10.0, 9.0, 0.0], [0.0, 8.0, 0.0]],
            6.0,
            1.0,
        );
        let mesh = water_strip(&hairpin);
        assert_eq!(mesh.triangle_count(), 4 + 16 + 16 + 16);
        let place = hairpin.place(10.0, 2.5).unwrap();
        assert!((surface_over(&mesh, 10.0, 2.5).unwrap() - place.level).abs() < 1e-5);
        assert!(surface_over(&mesh, 10.0, 3.5).is_none());
        // A course that cannot be read gives no triangles.
        for course in [
            RiverCourse::new(Vec::new(), 6.0, 1.0),
            RiverCourse::new(vec![[0.0, 1.0, 0.0]], 6.0, 1.0),
            RiverCourse::new(vec![[0.0, 1.0, 0.0], [10.0, 1.0, 0.0]], 0.0, 1.0),
            RiverCourse::new(vec![[0.0, 1.0, 0.0], [10.0, f64::NAN, 0.0]], 6.0, 1.0),
            RiverCourse::new(vec![[f64::INFINITY, 1.0, 0.0], [10.0, 1.0, 0.0]], 6.0, 1.0),
        ] {
            assert_eq!(water_strip(&course).triangle_count(), 0, "{course:?}");
        }
        // A course with a piece of no length is drawn without it.
        let stub = RiverCourse::new(
            vec![[0.0, 1.0, 0.0], [0.0, 1.0, 0.0], [10.0, 0.5, 0.0]],
            4.0,
            0.0,
        );
        let mesh = water_strip(&stub);
        assert_eq!(mesh.triangle_count(), 2 + 16 + 16);
        assert!((surface_over(&mesh, 5.0, 0.0).unwrap() - 0.75).abs() < 1e-5);
    }

    #[test]
    fn the_glow_quad_is_textured_once_upright_seen_from_the_front() {
        let quad = glow_quad();
        assert_eq!(quad.triangle_count(), 2);
        let uvs = quad
            .uvs
            .as_ref()
            .expect("a glow quad has texture coordinates");
        assert_eq!(uvs.len(), quad.positions.len());
        for (p, uv) in quad.positions.iter().zip(uvs) {
            let (x, y) = (f64::from(p[0]), f64::from(p[1]));
            // Seen from the front the entity's +x is the viewer's left: u runs from +x to -x.
            assert!((f64::from(uv[0]) - (0.5 - x)).abs() < 1e-6, "{p:?} {uv:?}");
            // And v runs down the quad: 0 at its top (+y).
            assert!((f64::from(uv[1]) - (0.5 - y)).abs() < 1e-6, "{p:?} {uv:?}");
            assert!(
                (0.0..=1.0).contains(&f64::from(uv[0])) && (0.0..=1.0).contains(&f64::from(uv[1]))
            );
        }
        // The quad's face is unchanged: the same two triangles as before, towards -Z.
        assert_eq!(quad.indices, vec![0, 1, 2, 0, 2, 3]);
        assert!(quad.normals.iter().all(|n| *n == [0.0, 0.0, -1.0]));
        // The decal quad, which faces the other way, has the same layout.
        assert_eq!(decal_quad().uvs, quad.uvs);
    }

    #[test]
    fn the_wheel_is_a_unit_ring_round_the_origin_with_its_axle_along_x() {
        let wheel = wheel();
        let (low, high) = wheel.tyre.bounds().expect("the tyre has points");
        let half = crate::wheels::WIDTH_SHARE / 2.0;
        for (axis, want) in [(0, half), (1, 1.0), (2, 1.0)] {
            assert!((f64::from(low[axis]) + want).abs() < 1e-5, "{low:?}");
            assert!((f64::from(high[axis]) - want).abs() < 1e-5, "{high:?}");
        }
        // What shows the rolling stands a hair proud of the tyre's sides, and not beyond its
        // tread.
        let (low, high) = wheel.spokes.bounds().expect("the spokes have points");
        assert!(
            f64::from(low[0]) < -half && f64::from(high[0]) > half,
            "{low:?} {high:?}"
        );
        assert!(
            f64::from(high[1]) <= 1.0 && f64::from(low[1]) >= -1.0,
            "{low:?} {high:?}"
        );
        // The spokes run from the axle to the rim all round it, on both sides of the tyre:
        // across it they are centred, and they reach over half a radius every way (five of
        // them do not end at the same angle, so the bounds are not symmetric).
        assert!(
            (f64::from(low[0]) + f64::from(high[0])).abs() < 1e-4,
            "{low:?} {high:?}"
        );
        for (a, b) in [(low[1], high[1]), (low[2], high[2])] {
            assert!(
                f64::from(a) < -0.5 && f64::from(b) > 0.5,
                "{low:?} {high:?}"
            );
        }
        // The tyre: its tread, its two sides and its well. The spokes: five boxes and the cap.
        assert_eq!(
            wheel.tyre.triangle_count(),
            3 * ROUND_SEGMENTS * 2 + 4 * ROUND_SEGMENTS
        );
        assert_eq!(
            wheel.spokes.triangle_count(),
            WHEEL_SPOKES * 12 + 4 * ROUND_SEGMENTS
        );
    }

    #[test]
    fn the_wheel_s_normals_are_unit_and_its_triangles_face_outwards() {
        for (name, mesh) in [("tyre", wheel().tyre), ("spokes", wheel().spokes)] {
            let mut out = 0;
            let mut in_ = 0;
            for (p, n) in mesh.positions.iter().zip(&mesh.normals) {
                let length = (n[0].powi(2) + n[1].powi(2) + n[2].powi(2)).sqrt();
                assert!(
                    (length - 1.0).abs() < 1e-4,
                    "{name}: a normal of length {length}"
                );
                let _ = p;
            }
            for [i, j, k] in mesh.triangles() {
                let (a, b, c) = (
                    mesh.positions[i as usize],
                    mesh.positions[j as usize],
                    mesh.positions[k as usize],
                );
                let (u, v) = (
                    [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
                    [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
                );
                let cross = [
                    u[1] * v[2] - u[2] * v[1],
                    u[2] * v[0] - u[0] * v[2],
                    u[0] * v[1] - u[1] * v[0],
                ];
                let n = mesh.normals[i as usize];
                let facing = cross[0] * n[0] + cross[1] * n[1] + cross[2] * n[2];
                if facing >= 0.0 {
                    out += 1;
                } else {
                    in_ += 1;
                }
            }
            assert_eq!(
                in_, 0,
                "{name}: {in_} triangles face inwards, {out} outwards"
            );
        }
    }
}
