//! The cooked far levels of a project: the merged meshes of a cell, and of a block of the
//! horizon level, kept as files by a host and loaded instead of merged again.
//!
//! The far levels are derived data (`hlod.rs`): the same cell of the same world, with the same
//! model files, merges to the same meshes, at every open. A town of 300 000 shapes spends its
//! first scene in merging them. A host that has a folder keeps each level's meshes as one file
//! ([`FarLevelFiles`]): the renderer looks for the file before it merges a level, loads it
//! when the level's key is the file's, and otherwise merges the level and hands the file to
//! the host to keep. A block of the horizon level is still made the first frame it takes over
//! ([`super::WorldRenderer::place_far_cells`]): a cached one is simply ready sooner.
//!
//! The key of a level is a hash of what it is merged from ([`key_of`]): every source as it is
//! placed for the merge (a shape's matrix, kind and colour; a model's matrix, asset, the
//! nodes its mounts hide and its `emissive` override where it glows; a plant's matrix, species,
//! seed, growth and the version of the plant generator, `plants::GENERATOR_VERSION`) and a
//! hash of every asset file handed over so far. A moved box, another colour, another model
//! file (a reimport), another set of hidden nodes, another override, another seed or another
//! generator is another key: the file is ignored and the level merged again. The take-over
//! distance plays no part: it says when the meshes draw, not what they are.
//!
//! The file (`docs/decisions.md`, *The far levels of a project are cooked to its cache*) is
//! little-endian: the 8 bytes `GCFARLVL`, the format version (u32), the kind (u8: 0 a cell, 1
//! a block), the level's x and z (i64), the key (u64) and the number of parts (u32), then each
//! part: what draws it (u8: 0 a colour, then its bits as three u32; 1 a model's material, then
//! the asset's byte length (u32) and name, and the material's place among the model's (u32);
//! 2 that material as an `emissive` override glows it, as 1 then the override's bits, its
//! colour as three u32 and its strength as a u64; 3 a plant's part, then the species' byte
//! length (u32) and name, the kind of part (u8: 0 bark, 1 foliage, 2 flowers, 3 twigs) and the
//! bits of its foliage tint as three u32), its vertices and indices (u32), and its positions,
//! normals, texture coordinates and indices, as f32 and u32. The format stays 1: a file
//! without a part of kind 2 or 3 reads as before, and an engine that knows no such kind takes
//! the file for damaged and merges the level again.
//!
//! A file is used only when its head names the level asked for with the key computed now, its
//! lengths fit its bytes, its numbers are finite and every index points at a vertex. A file
//! that is missing or keeps another content is no event; a damaged one is merged again and
//! said of among the renderer's problems. Nothing is checked beyond that (no checksum over the
//! meshes): the host writes a file whole, and deleting the folder rebuilds all. Nothing of this
//! reaches a simulation. The browser has no folder: nothing is kept there and every level is
//! merged, as before.

use super::{
    CellMeshes, FailedModel, FarMount, IdMap, ModelPart, Placed, PlantPart, ResidentModel,
    asset_material, cell_meshes, merge, placed,
};
use crate::hlod::{Cell, MAX_CELL_VERTICES, Merged};
use crate::plants::{self, Coarsest};
use gamecraft_math::StateHasher;
use gamecraft_world::{EntityId, World};
use std::collections::BTreeMap;

/// The first bytes of a file of a cooked far level.
const MAGIC: [u8; 8] = *b"GCFARLVL";
/// The version of the format; a file of another version is not read (merged again).
const FORMAT: u32 = 1;
/// The file's head before its parts: the magic, the format, the kind, x, z, the key and the
/// number of parts.
const HEAD_BYTES: usize = 8 + 4 + 1 + 16 + 8 + 4;
/// Most bytes of an asset's name in a part.
const MAX_NAME_BYTES: usize = 1024;
/// The fewest bytes a part holds: its kind, the colour (or a name's length and the place), and
/// the two counts. A number of parts that could not fit is refused before any is read.
const PART_LEAST_BYTES: usize = 1 + 4 + 4 + 4 + 4;
/// Most damaged files said of one by one; the rest are counted.
const MAX_NOTES: usize = 8;
/// Why a file's bytes end before its lengths do.
const CUT_SHORT: &str = "it is shorter than its lengths say (cut short, or a count too large \
    for its bytes)";

/// Where a host keeps the cooked far levels of the open project: a file per level, by the
/// name [`file_name`] gives it, in the project's cache folder
/// (`gamecraft-automation::far_cache::cache_dir`; the browser has none). The renderer asks
/// for a level's file just before it would merge the level, and hands over the bytes of one it
/// merged: a file is read only when a frame needs its level. A failure to read or to keep is
/// the host's to say (a warning), never the renderer's: the level is merged.
pub trait FarLevelFiles {
    /// The bytes of the file `name`, or `None` when there is none or it cannot be read: the
    /// level is merged then.
    fn load(&mut self, name: &str) -> Option<Vec<u8>>;

    /// Keeps `bytes` as the file `name`, whole (a temporary file beside it and a rename), in
    /// a folder that holds a `.gitignore` of `*`. Asked for once per level the renderer
    /// merged, only while [`FarLevelFiles::writable`] says so.
    fn store(&mut self, name: &str, bytes: &[u8]);

    /// Whether the folder may be written: then a merged level is made into a file and handed
    /// to [`FarLevelFiles::store`]; a host whose folder is read-only says no, and the
    /// renderer makes no bytes.
    fn writable(&self) -> bool;
}

/// What the renderer did with the cooked far levels since the host named its folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FarCacheStats {
    /// Levels loaded from their file.
    pub loaded: usize,
    /// Levels merged: no file yet, or one of another content or damaged.
    pub merged: usize,
    /// Levels handed to the host to keep.
    pub written: usize,
    /// Files that were there but damaged (not what their head and lengths say); each was
    /// merged again.
    pub damaged: usize,
}

impl FarCacheStats {
    /// The counts as one sentence, for a measurement or a window: `far levels: 68 loaded,
    /// 0 merged, 0 kept, 0 damaged`.
    pub fn line(&self) -> String {
        format!(
            "far levels: {} loaded, {} merged, {} kept, {} damaged",
            self.loaded, self.merged, self.written, self.damaged
        )
    }
}

/// The file name of a far level in a cache folder: `cell_<x>_<z>.bin`, or for a block of the
/// horizon level `block_<x>_<z>.bin` (its coordinates on the grid of blocks). A host joins it
/// onto its folder; nothing in it leads out of one (`docs/decisions.md` has the layout).
pub(crate) fn file_name(cell: Cell, block: bool) -> String {
    if block {
        format!("block_{}_{}.bin", cell.x, cell.z)
    } else {
        format!("cell_{}_{}.bin", cell.x, cell.z)
    }
}

/// One mesh of a cooked far level: the triangles of a colour, of a model's material (the
/// asset, the material's place among that model's materials, one per prim of its file, and
/// the `emissive` override it glows with, when the entities it merged glowed), or of a plant's
/// part (what names its material: the species, the kind and the foliage tint).
#[derive(Clone, Debug, PartialEq)]
enum Part {
    Colour([u32; 3], Merged),
    Model {
        asset: String,
        slot: usize,
        glow: Option<([u32; 3], u64)>,
        mesh: Merged,
    },
    Plant {
        what: PlantPart,
        mesh: Merged,
    },
}

/// The key of the far level merged from `sources` with the assets as handed over (`assets`,
/// [`FarCache::assets_hash`]): a hash of every source as it is placed, so that the same
/// sources with the same files are the same meshes.
fn key_of(sources: &[Placed], assets: u64) -> u64 {
    let mut h = StateHasher::new();
    h.write_bytes(b"gamecraft-far-level");
    h.write_u64(assets);
    h.write_u64(sources.len() as u64);
    for source in sources {
        let (at, kind, rest) = match source {
            Placed::Shape { at, kind, color } => {
                for c in color {
                    h.write_u32(*c);
                }
                (at, *kind as u8, 0)
            }
            Placed::Model {
                at,
                asset,
                hidden,
                emissive,
            } => {
                h.write_str(asset);
                h.write_u64(hidden.len() as u64);
                for name in hidden {
                    h.write_str(name);
                }
                // The override, written only where the model glows: a level without one keeps
                // its key and its file.
                if let Some((color, strength)) = emissive {
                    for c in color {
                        h.write_u32(*c);
                    }
                    h.write_u64(*strength);
                }
                (at, 0, 1)
            }
            // A plant is its recipe and the generator's version: another seed, another
            // growth, another species or another generator is another level.
            Placed::Plant {
                at,
                species,
                seed,
                growth,
            } => {
                h.write_str(species);
                h.write_u64(*seed);
                h.write_u64(*growth);
                h.write_u64(plants::GENERATOR_VERSION);
                (at, 4, 3)
            }
            // A prism is its own mesh: the key writes it, so another outline is another level.
            Placed::Prism {
                at,
                mesh,
                size,
                color,
            } => {
                for c in color {
                    h.write_u32(*c);
                }
                for v in size {
                    h.write_f32(*v);
                }
                h.write_u64(mesh.positions.len() as u64);
                for p in &mesh.positions {
                    for v in p {
                        h.write_f32(*v);
                    }
                }
                for i in &mesh.indices {
                    h.write_u32(*i);
                }
                (at, gamecraft_world::ShapeKind::Prism as u8, 2)
            }
        };
        for f in at.to_cols_array() {
            h.write_f32(f);
        }
        h.write_u8(kind);
        h.write_u8(rest);
    }
    h.finish()
}

/// The hash of an asset file's bytes, as the assets are told apart by.
fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut h = StateHasher::new();
    h.write_bytes(b"gamecraft-asset");
    h.write_u64(bytes.len() as u64);
    h.write_bytes(bytes);
    h.finish()
}

/// The parts of a level's merged meshes, as its file keeps them.
fn parts_of(meshes: &CellMeshes) -> Option<Vec<Part>> {
    let mut parts: Vec<Part> = meshes
        .colours
        .iter()
        .filter(|(_, merged)| !merged.indices.is_empty())
        .map(|(color, merged)| Part::Colour(*color, merged.clone()))
        .collect();
    for (part, mesh) in &meshes.models {
        if mesh.indices.is_empty() {
            continue;
        }
        parts.push(Part::Model {
            asset: part.asset.clone(),
            slot: part.slot,
            glow: part.glow,
            mesh: mesh.clone(),
        });
    }
    for (what, mesh) in &meshes.plants {
        if mesh.indices.is_empty() {
            continue;
        }
        parts.push(Part::Plant {
            what: what.clone(),
            mesh: mesh.clone(),
        });
    }
    Some(parts)
}

/// The merged meshes of the parts of a file, with the materials of the resident models, and
/// the plants counted as [`CellMeshes::count_plants`] does over `sources`; `None` when a
/// model's asset is not there any more (the file is of another run's models).
fn meshes_of(
    parts: Vec<Part>,
    resident: &BTreeMap<String, Result<ResidentModel, FailedModel>>,
    sources: &[Placed],
) -> Option<CellMeshes> {
    let mut out = CellMeshes::empty();
    for part in parts {
        match part {
            Part::Colour(color, merged) => {
                out.colours.insert(color, merged);
            }
            Part::Plant { what, mesh } => out.plants.push((what, mesh)),
            Part::Model {
                asset,
                slot,
                glow,
                mesh,
            } => {
                // The asset must still be there, with a material at that place.
                asset_material(resident, &asset, slot)?;
                out.models.push((ModelPart { asset, slot, glow }, mesh));
            }
        }
    }
    out.count_plants(sources);
    Some(out)
}

/// Writes a file: little-endian numbers, then the vertex arrays as they are.
pub(super) struct Writer {
    pub(super) bytes: Vec<u8>,
}

impl Writer {
    pub(super) fn u8(&mut self, v: u8) {
        self.bytes.push(v);
    }

    pub(super) fn u32(&mut self, v: u32) {
        self.bytes.extend_from_slice(&v.to_le_bytes());
    }

    pub(super) fn i64(&mut self, v: i64) {
        self.bytes.extend_from_slice(&v.to_le_bytes());
    }

    pub(super) fn u64(&mut self, v: u64) {
        self.bytes.extend_from_slice(&v.to_le_bytes());
    }

    pub(super) fn f32x3(&mut self, v: &[[f32; 3]]) {
        for p in v {
            for f in p {
                self.bytes.extend_from_slice(&f.to_le_bytes());
            }
        }
    }

    pub(super) fn f32x2(&mut self, v: &[[f32; 2]]) {
        for p in v {
            for f in p {
                self.bytes.extend_from_slice(&f.to_le_bytes());
            }
        }
    }

    pub(super) fn u32s(&mut self, v: &[u32]) {
        for i in v {
            self.u32(*i);
        }
    }
}

/// The file of a far level: its head, then its parts (the colours' first, in colour order,
/// then the models', in the order the entities show them).
fn encode(cell: Cell, block: bool, key: u64, parts: &[Part]) -> Vec<u8> {
    let mesh_bytes = |m: &Merged| m.positions.len() * 32 + m.indices.len() * 4 + 8;
    let size = HEAD_BYTES
        + 4
        + parts.iter().fold(0, |n, p| {
            n + 13
                + mesh_bytes(match p {
                    Part::Colour(_, m) => m,
                    Part::Model { mesh: m, .. } => m,
                    Part::Plant { mesh: m, .. } => m,
                })
                + match p {
                    Part::Model {
                        asset,
                        glow: Some(_),
                        ..
                    } => asset.len() + 20,
                    Part::Model { asset, .. } => asset.len(),
                    Part::Plant { what, .. } => what.species.len() + 17,
                    Part::Colour(..) => 0,
                }
        });
    let mut w = Writer {
        bytes: Vec::with_capacity(size),
    };
    w.bytes.extend_from_slice(&MAGIC);
    w.u32(FORMAT);
    w.u8(u8::from(block));
    w.i64(cell.x);
    w.i64(cell.z);
    w.u64(key);
    w.u32(parts.len() as u32);
    for part in parts {
        let mesh = match part {
            Part::Colour(color, mesh) => {
                w.u8(0);
                for c in color {
                    w.u32(*c);
                }
                mesh
            }
            Part::Model {
                asset,
                slot,
                glow,
                mesh,
            } => {
                w.u8(if glow.is_some() { 2 } else { 1 });
                w.u32(asset.len() as u32);
                w.bytes.extend_from_slice(asset.as_bytes());
                w.u32(*slot as u32);
                if let Some((color, strength)) = glow {
                    for c in color {
                        w.u32(*c);
                    }
                    w.u64(*strength);
                }
                mesh
            }
            Part::Plant { what, mesh } => {
                w.u8(3);
                w.u32(what.species.len() as u32);
                w.bytes.extend_from_slice(what.species.as_bytes());
                w.u8(what.kind.number());
                for c in what.tint {
                    w.u32(c);
                }
                mesh
            }
        };
        w.u32(mesh.positions.len() as u32);
        w.u32(mesh.indices.len() as u32);
        w.f32x3(&mesh.positions);
        w.f32x3(&mesh.normals);
        w.f32x2(&mesh.uvs);
        w.u32s(&mesh.indices);
    }
    w.bytes
}

/// Reads a file: each number is `None` when the bytes end before it.
pub(super) struct Reader<'a> {
    pub(super) bytes: &'a [u8],
}

impl Reader<'_> {
    pub(super) fn take(&mut self, n: usize) -> Option<&[u8]> {
        let (head, rest) = self.bytes.split_at_checked(n)?;
        self.bytes = rest;
        Some(head)
    }

    pub(super) fn u8(&mut self) -> Option<u8> {
        Some(*self.take(1)?.first()?)
    }

    pub(super) fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    pub(super) fn i64(&mut self) -> Option<i64> {
        Some(i64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    pub(super) fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    /// `n` triplets of f32: taken from the bytes before anything is made.
    pub(super) fn f32x3(&mut self, n: usize) -> Option<Vec<[f32; 3]>> {
        f32x3(self.take(n.checked_mul(12)?)?)
    }

    pub(super) fn f32x2(&mut self, n: usize) -> Option<Vec<[f32; 2]>> {
        f32x2(self.take(n.checked_mul(8)?)?)
    }

    pub(super) fn u32s(&mut self, n: usize) -> Option<Vec<u32>> {
        let bytes = self.take(n.checked_mul(4)?)?;
        Some(
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| u32::from_le_bytes(*b))
                .collect(),
        )
    }
}

/// The f32 of little-endian bytes, three a number (x, y, z).
fn f32x3(bytes: &[u8]) -> Option<Vec<[f32; 3]>> {
    bytes
        .as_chunks::<12>()
        .0
        .iter()
        .map(|c| {
            let mut f = c.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b));
            Some([f.next()?, f.next()?, f.next()?])
        })
        .collect()
}

/// The f32 of little-endian bytes, two a number (u, v).
fn f32x2(bytes: &[u8]) -> Option<Vec<[f32; 2]>> {
    bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|c| {
            let mut f = c.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b));
            Some([f.next()?, f.next()?])
        })
        .collect()
}

/// Why a file was not used.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Unused {
    /// The file keeps another content than the level's now (an edit since it was kept): no
    /// event, the level is merged and the file replaced.
    Stale,
    /// The file is not what it says it is.
    Damaged(String),
}

/// The parts of the file of the far level `cell` (a block, or a cell) with this `key`: `Err`
/// when the file is of another content ([`Unused::Stale`]) or damaged, never a panic whatever
/// its bytes.
fn decode(bytes: &[u8], cell: Cell, block: bool, key: u64) -> Result<Vec<Part>, Unused> {
    let damaged = |why: &str| Unused::Damaged(why.to_string());
    let mut r = Reader { bytes };
    if r.take(8) != Some(&MAGIC[..]) {
        return Err(damaged("it is not a cooked far level"));
    }
    let format = r.u32().ok_or_else(|| damaged(CUT_SHORT))?;
    if format != FORMAT {
        return Err(damaged(&format!(
            "it is of format {format}, and this engine reads {FORMAT}"
        )));
    }
    let kind = r.u8().ok_or_else(|| damaged(CUT_SHORT))?;
    if kind != u8::from(block) {
        return Err(damaged("it names another kind of level"));
    }
    let x = r.i64().ok_or_else(|| damaged(CUT_SHORT))?;
    let z = r.i64().ok_or_else(|| damaged(CUT_SHORT))?;
    if (x, z) != (cell.x, cell.z) {
        return Err(damaged("it names another cell than its file name"));
    }
    let file_key = r.u64().ok_or_else(|| damaged(CUT_SHORT))?;
    if file_key != key {
        return Err(Unused::Stale);
    }
    let parts = r.u32().ok_or_else(|| damaged(CUT_SHORT))? as usize;
    if parts == 0 {
        return Err(damaged("it holds no part"));
    }
    if parts > r.bytes.len() / PART_LEAST_BYTES {
        return Err(damaged(CUT_SHORT));
    }
    let mut out = Vec::with_capacity(parts);
    for _ in 0..parts {
        let part = match r.u8().ok_or_else(|| damaged(CUT_SHORT))? {
            0 => {
                let color = [
                    r.u32().ok_or_else(|| damaged(CUT_SHORT))?,
                    r.u32().ok_or_else(|| damaged(CUT_SHORT))?,
                    r.u32().ok_or_else(|| damaged(CUT_SHORT))?,
                ];
                Part::Colour(color, merged(&mut r)?)
            }
            kind @ (1 | 2) => {
                let len = r.u32().ok_or_else(|| damaged(CUT_SHORT))? as usize;
                if len > MAX_NAME_BYTES {
                    return Err(damaged(CUT_SHORT));
                }
                let name = r.take(len).ok_or_else(|| damaged(CUT_SHORT))?;
                let asset = std::str::from_utf8(name)
                    .map_err(|_| damaged("it names an asset that is not UTF-8 text"))?
                    .to_string();
                let slot = r.u32().ok_or_else(|| damaged(CUT_SHORT))? as usize;
                // Kind 2: the material as an `emissive` override glows it, then the override's
                // bits.
                let glow = if kind == 2 {
                    Some((
                        [
                            r.u32().ok_or_else(|| damaged(CUT_SHORT))?,
                            r.u32().ok_or_else(|| damaged(CUT_SHORT))?,
                            r.u32().ok_or_else(|| damaged(CUT_SHORT))?,
                        ],
                        r.u64().ok_or_else(|| damaged(CUT_SHORT))?,
                    ))
                } else {
                    None
                };
                Part::Model {
                    asset,
                    slot,
                    glow,
                    mesh: merged(&mut r)?,
                }
            }
            3 => {
                let len = r.u32().ok_or_else(|| damaged(CUT_SHORT))? as usize;
                if len > MAX_NAME_BYTES {
                    return Err(damaged(CUT_SHORT));
                }
                let name = r.take(len).ok_or_else(|| damaged(CUT_SHORT))?;
                let species = std::str::from_utf8(name)
                    .map_err(|_| damaged("it names a species that is not UTF-8 text"))?
                    .to_string();
                let number = r.u8().ok_or_else(|| damaged(CUT_SHORT))?;
                let Some(kind) = crate::plants::PartKind::of(number) else {
                    return Err(damaged(
                        "it names a plant part that is neither bark, foliage, \
                                        flowers nor twigs",
                    ));
                };
                let tint = [
                    r.u32().ok_or_else(|| damaged(CUT_SHORT))?,
                    r.u32().ok_or_else(|| damaged(CUT_SHORT))?,
                    r.u32().ok_or_else(|| damaged(CUT_SHORT))?,
                ];
                Part::Plant {
                    what: PlantPart {
                        species,
                        kind,
                        tint,
                    },
                    mesh: merged(&mut r)?,
                }
            }
            _ => {
                return Err(damaged(
                    "it names a part that is neither a colour's, a model's nor a plant's",
                ));
            }
        };
        out.push(part);
    }
    if !r.bytes.is_empty() {
        return Err(damaged("it holds more bytes than its lengths say"));
    }
    Ok(out)
}

/// One part's mesh: its counts, then its arrays, each checked against the bytes there are.
fn merged(r: &mut Reader<'_>) -> Result<Merged, Unused> {
    let damaged = |why: &str| Unused::Damaged(why.to_string());
    let vertices = r.u32().ok_or_else(|| damaged(CUT_SHORT))? as usize;
    let index_count = r.u32().ok_or_else(|| damaged(CUT_SHORT))? as usize;
    if vertices == 0 {
        return Err(damaged("a part of it holds no vertex"));
    }
    if vertices > MAX_CELL_VERTICES {
        return Err(damaged(
            "a part of it holds more vertices than a mesh takes",
        ));
    }
    if !index_count.is_multiple_of(3) {
        return Err(damaged(
            "a part of it holds a triangle's worth of indices and more",
        ));
    }
    let positions = r.f32x3(vertices).ok_or_else(|| damaged(CUT_SHORT))?;
    let normals = r.f32x3(vertices).ok_or_else(|| damaged(CUT_SHORT))?;
    let uvs = r.f32x2(vertices).ok_or_else(|| damaged(CUT_SHORT))?;
    let index_list = r.u32s(index_count).ok_or_else(|| damaged(CUT_SHORT))?;
    let finite = |ok: bool| {
        if ok {
            Ok(())
        } else {
            Err(damaged("it holds a number that is not finite"))
        }
    };
    finite(positions.iter().flatten().all(|f| f.is_finite()))?;
    finite(normals.iter().flatten().all(|f| f.is_finite()))?;
    finite(uvs.iter().flatten().all(|f| f.is_finite()))?;
    if index_list.iter().any(|&i| i as usize >= vertices) {
        return Err(damaged("an index of it points past the vertices"));
    }
    Ok(Merged {
        positions,
        normals,
        uvs,
        indices: index_list,
    })
}

/// The renderer's side of the cache: the host's folder, the hashes of the asset files handed
/// over, and what became of the levels.
pub(crate) struct FarCache {
    /// The host's folder; `None` without one (the browser, a world that is no project): every
    /// level is merged, as before the cache.
    files: Option<Box<dyn FarLevelFiles>>,
    /// The hash of every asset file handed over, by its path.
    assets: BTreeMap<String, u64>,
    /// The hash of all of them together, until one changes.
    assets_hash: Option<u64>,
    /// What was done since the host named its folder ([`FarCacheStats`]).
    pub(super) stats: FarCacheStats,
    /// The damaged files of levels of this run, by file name, to say of among the problems
    /// until one loads as it should; the first [`MAX_NOTES`] one by one, the others counted.
    notes: BTreeMap<String, String>,
    more_notes: usize,
}

impl FarCache {
    pub(super) fn new() -> FarCache {
        FarCache {
            files: None,
            assets: BTreeMap::new(),
            assets_hash: None,
            stats: FarCacheStats::default(),
            notes: BTreeMap::new(),
            more_notes: 0,
        }
    }

    /// The host names its folder (`None`: none). The asset files handed over so far are the
    /// assets; the counts start again.
    pub(super) fn attach(
        &mut self,
        files: Option<Box<dyn FarLevelFiles>>,
        asset_files: &BTreeMap<String, Vec<u8>>,
    ) {
        self.assets.clear();
        self.assets_hash = None;
        self.stats = FarCacheStats::default();
        self.notes.clear();
        self.more_notes = 0;
        if files.is_some() {
            for (path, bytes) in asset_files {
                self.assets.insert(path.clone(), hash_bytes(bytes));
            }
        }
        self.files = files;
    }

    /// An asset file was handed over ([`super::WorldRenderer::provide_asset`]): its hash is
    /// the assets'. Nothing is hashed without a folder.
    pub(super) fn file(&mut self, path: &str, bytes: &[u8]) {
        if self.files.is_none() {
            return;
        }
        let hash = hash_bytes(bytes);
        if self.assets.insert(path.to_string(), hash) != Some(hash) {
            self.assets_hash = None;
        }
    }

    /// The host's folder, for what else is kept in it (the plants: `plant_files`); `None`
    /// without one.
    pub(super) fn folder(&mut self) -> Option<&mut (dyn FarLevelFiles + 'static)> {
        self.files.as_deref_mut()
    }

    /// The hash of the assets together, by path and bytes.
    fn assets_hash(&mut self) -> u64 {
        if let Some(hash) = self.assets_hash {
            return hash;
        }
        let mut h = StateHasher::new();
        h.write_bytes(b"gamecraft-assets");
        h.write_u64(self.assets.len() as u64);
        for (path, hash) in &self.assets {
            h.write_str(path);
            h.write_u64(*hash);
        }
        let hash = h.finish();
        self.assets_hash = Some(hash);
        hash
    }

    /// A cell's merged meshes for a build: from its file when the host keeps the far levels
    /// and the file matches the cell now, merged otherwise. Without a folder it is
    /// [`cell_meshes`], as before. The plants' farthest levels come from `coarsest`.
    pub(super) fn cell(
        &mut self,
        cell: Cell,
        members: &[EntityId],
        world: &World,
        resident: &BTreeMap<String, Result<ResidentModel, FailedModel>>,
        mounts: &IdMap<Vec<FarMount>>,
        coarsest: &mut Coarsest,
    ) -> CellMeshes {
        if self.files.is_none() {
            return cell_meshes(members, world, resident, mounts, coarsest);
        }
        let (sources, _) = placed(members, world, resident, mounts, coarsest);
        self.meshes(cell, false, &sources, resident, coarsest)
    }

    /// The merged meshes of the far level `cell` (a block, or a cell) from its sources
    /// ([`placed`]): from its file when that matches the level now, merged otherwise (and
    /// kept then, where the host may write). A file that is missing or of another content is
    /// no event; a damaged one is counted and said of among the problems
    /// ([`FarCache::notes`]).
    pub(super) fn meshes(
        &mut self,
        cell: Cell,
        block: bool,
        sources: &[Placed],
        resident: &BTreeMap<String, Result<ResidentModel, FailedModel>>,
        coarsest: &mut Coarsest,
    ) -> CellMeshes {
        if self.files.is_none() {
            return merge(sources, resident, coarsest);
        }
        let key = key_of(sources, self.assets_hash());
        let name = file_name(cell, block);
        let mut from_file = None;
        if let Some(files) = self.files.as_mut()
            && let Some(bytes) = files.load(&name)
        {
            match decode(&bytes, cell, block, key) {
                Ok(parts) => from_file = Some(parts),
                Err(Unused::Stale) => {}
                Err(Unused::Damaged(why)) => {
                    self.stats.damaged += 1;
                    let kept = if files.writable() {
                        " and is kept again"
                    } else {
                        "; delete it to stop this warning"
                    };
                    self.note(
                        name.clone(),
                        format!(
                            "The cooked far level of {} ({}, {}) is damaged ({why}) and was \
                             merged again{kept}",
                            if block { "block" } else { "cell" },
                            cell.x,
                            cell.z
                        ),
                    );
                }
            }
        }
        if let Some(parts) = from_file
            && let Some(meshes) = meshes_of(parts, resident, sources)
        {
            self.stats.loaded += 1;
            self.notes.remove(&name);
            return meshes;
        }
        let meshes = merge(sources, resident, coarsest);
        self.stats.merged += 1;
        if !meshes.over
            && self.files.as_ref().is_some_and(|files| files.writable())
            && let Some(parts) = parts_of(&meshes)
            && let Some(files) = self.files.as_mut()
        {
            files.store(&name, &encode(cell, block, key, &parts));
            self.stats.written += 1;
        }
        meshes
    }

    /// Says of a damaged file, once per file.
    fn note(&mut self, name: String, line: String) {
        if self.notes.contains_key(&name) {
            return;
        }
        if self.notes.len() < MAX_NOTES {
            self.notes.insert(name, line);
        } else {
            self.more_notes += 1;
        }
    }

    /// What was said of the damaged files, for the renderer's problems.
    pub(super) fn notes(&self) -> Vec<String> {
        let mut notes: Vec<String> = self.notes.values().cloned().collect();
        if self.more_notes > 0 {
            notes.push(format!(
                "{} more cooked far levels are damaged and were merged again; delete the \
                 project's far-level cache folder to rebuild them",
                self.more_notes
            ));
        }
        notes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{Component, EntityDraft, Shape, ShapeKind};
    use glam::Mat4;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// Two cells of boxes in two colours, all in one block.
    fn world() -> World {
        let mut w = World::new("cooked", 1);
        let colours = [[0.8_f32, 0.2, 0.2], [0.2, 0.2, 0.8]];
        for i in 0..10 {
            w.add_entity(EntityDraft {
                position: [i as f64 * 20.0, 0.0, (i % 3) as f64 * 7.0],
                components: vec![Component::Shape(Shape {
                    visible: true,
                    kind: if i % 2 == 0 {
                        ShapeKind::Box
                    } else {
                        ShapeKind::Sphere
                    },
                    size: if i % 2 == 0 {
                        [4.0, 3.0, 4.0]
                    } else {
                        [3.0, 3.0, 3.0]
                    },
                    color: colours[i % 2],
                    solid: false,
                    ..Shape::default()
                })],
                ..EntityDraft::default()
            })
            .unwrap();
        }
        w
    }

    fn placed_of(w: &World) -> Vec<Placed> {
        let members: Vec<EntityId> = w.entities().map(|e| e.id).collect();
        placed(
            &members,
            w,
            &BTreeMap::new(),
            &IdMap::default(),
            &mut Coarsest::default(),
        )
        .0
    }

    fn parts(placed: &[Placed]) -> Vec<Part> {
        let resident = BTreeMap::new();
        let meshes = merge(placed, &resident, &mut Coarsest::default());
        assert!(!meshes.over);
        parts_of(&meshes).unwrap()
    }

    /// A mesh as a model's part holds one.
    fn model_mesh() -> Merged {
        merge(
            &[Placed::Shape {
                at: Mat4::IDENTITY,
                kind: ShapeKind::Box,
                color: [1, 2, 3],
            }],
            &BTreeMap::new(),
            &mut Coarsest::default(),
        )
        .colours
        .remove(&[1, 2, 3])
        .unwrap()
    }

    /// A model's part: the file names its material by the asset and the place.
    fn model_part() -> Part {
        Part::Model {
            asset: "models/crate.glb".into(),
            slot: 3,
            glow: None,
            mesh: model_mesh(),
        }
    }

    /// The same part as an `emissive` override glows it: kind 2, with the override's bits.
    fn glowing_part() -> Part {
        Part::Model {
            asset: "models/crate.glb".into(),
            slot: 3,
            glow: Some((
                [1.0f32.to_bits(), 0.5f32.to_bits(), 0.25f32.to_bits()],
                4.0f64.to_bits(),
            )),
            mesh: model_mesh(),
        }
    }

    #[test]
    fn a_cooked_level_reads_back_as_it_was_written() {
        let cell = Cell::of(300.0, -5.0);
        for (block, parts) in [
            (false, parts(&placed_of(&world()))),
            (true, {
                let mut parts = parts(&placed_of(&world()));
                parts.push(model_part());
                parts.push(glowing_part());
                parts
            }),
        ] {
            let bytes = encode(cell, block, 0xabcd_1234, &parts);
            assert_eq!(&bytes[..8], b"GCFARLVL", "the magic");
            let back = decode(&bytes, cell, block, 0xabcd_1234).unwrap();
            assert_eq!(back.len(), parts.len());
            for (was, is) in parts.iter().zip(&back) {
                match (was, is) {
                    (Part::Colour(a, m), Part::Colour(b, n)) => {
                        assert_eq!(a, b);
                        assert_eq!(
                            (&m.positions, &m.normals, &m.uvs, &m.indices),
                            (&n.positions, &n.normals, &n.uvs, &n.indices)
                        );
                    }
                    (
                        Part::Model {
                            asset: a,
                            slot: s,
                            glow: g,
                            mesh: m,
                        },
                        Part::Model {
                            asset: b,
                            slot: t,
                            glow: h,
                            mesh: n,
                        },
                    ) => {
                        assert_eq!((a, *s, g), (b, *t, h));
                        assert_eq!((&m.positions, &m.indices), (&n.positions, &n.indices));
                    }
                    _ => panic!("another kind of part"),
                }
            }
            // The same file is not another level's, whoever asks.
            assert_eq!(
                decode(&bytes, cell, !block, 0xabcd_1234).unwrap_err(),
                Unused::Damaged("it names another kind of level".into())
            );
            assert_eq!(
                decode(&bytes, Cell { x: 1, z: 1 }, block, 0xabcd_1234).unwrap_err(),
                Unused::Damaged("it names another cell than its file name".into())
            );
            assert_eq!(
                decode(&bytes, cell, block, 7).unwrap_err(),
                Unused::Stale,
                "another content: no event"
            );
        }
        assert_eq!(file_name(cell, false), "cell_2_-1.bin");
        assert_eq!(file_name(cell.block(), true), "block_0_-1.bin");
        assert_eq!(file_name(Cell { x: -3, z: 9 }, false), "cell_-3_9.bin");
    }

    #[test]
    fn a_damaged_file_is_refused_and_says_why() {
        let cell = Cell::of(0.0, 0.0);
        let parts = parts(&placed_of(&world()));
        let good = encode(cell, false, 42, &parts);
        // Cut short anywhere from its first byte to one short of its end: refused, never a
        // panic, and never loaded as if it were whole.
        for cut in 0..good.len() {
            assert!(
                decode(&good[..cut], cell, false, 42).is_err(),
                "cut at {cut} of {}",
                good.len()
            );
        }
        let why = |bytes: &[u8]| decode(bytes, cell, false, 42).unwrap_err();
        // Not a cooked far level, or of another format.
        let mut bytes = good.clone();
        bytes[3] = b'X';
        assert_eq!(
            why(&bytes),
            Unused::Damaged("it is not a cooked far level".into())
        );
        let mut bytes = good.clone();
        bytes[8..12].copy_from_slice(&2u32.to_le_bytes());
        assert_eq!(
            why(&bytes),
            Unused::Damaged("it is of format 2, and this engine reads 1".into())
        );
        // A byte too many.
        let mut bytes = good.clone();
        bytes.push(0);
        assert_eq!(
            why(&bytes),
            Unused::Damaged("it holds more bytes than its lengths say".into())
        );
        // A count of parts that cannot fit, and no part at all.
        let mut bytes = good.clone();
        bytes[HEAD_BYTES - 4..HEAD_BYTES].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(why(&bytes), Unused::Damaged(w) if w.contains(CUT_SHORT)));
        let mut bytes = good.clone();
        bytes[HEAD_BYTES - 4..HEAD_BYTES].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(why(&bytes), Unused::Damaged("it holds no part".into()));
        // The first part's vertices (after the head, its kind and its colour).
        let vertices_at = HEAD_BYTES + 1 + 12;
        let mut bytes = good.clone();
        bytes[vertices_at..vertices_at + 4].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(
            why(&bytes),
            Unused::Damaged("a part of it holds no vertex".into())
        );
        let mut bytes = good.clone();
        bytes[vertices_at..vertices_at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(
            why(&bytes),
            Unused::Damaged("a part of it holds more vertices than a mesh takes".into())
        );
        let mut bytes = good.clone();
        bytes[vertices_at + 4..vertices_at + 8].copy_from_slice(&7u32.to_le_bytes());
        assert_eq!(
            why(&bytes),
            Unused::Damaged("a part of it holds a triangle's worth of indices and more".into())
        );
        // An index past the vertices: the last index of the file.
        let mut bytes = good.clone();
        let last = bytes.len() - 4;
        bytes[last..last + 4].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(
            why(&bytes),
            Unused::Damaged("an index of it points past the vertices".into())
        );
        // A number that is not finite: the first position (after the two counts).
        let mut bytes = good.clone();
        let at = vertices_at + 8;
        bytes[at..at + 4].copy_from_slice(&f32::NAN.to_bits().to_le_bytes());
        assert_eq!(
            why(&bytes),
            Unused::Damaged("it holds a number that is not finite".into())
        );
        // A part of no known kind, and a name that is no text. A glowing part is known: its
        // kind byte is 2, and its override's bits follow the material's place.
        let glowing = encode(cell, false, 42, &[glowing_part()]);
        assert_eq!(glowing[HEAD_BYTES], 2, "kind 2");
        assert_eq!(
            glowing.len(),
            encode(cell, false, 42, &[model_part()]).len() + 20
        );
        assert_eq!(
            decode(&glowing, cell, false, 42).unwrap(),
            vec![glowing_part()],
            "it reads back with its override"
        );
        let mut bytes = encode(cell, false, 42, &[model_part()]);
        bytes[HEAD_BYTES] = 7;
        assert_eq!(
            why(&bytes),
            Unused::Damaged(
                "it names a part that is neither a colour's, a model's nor a plant's".into()
            )
        );
        let mut bytes = encode(cell, false, 42, &[model_part()]);
        bytes[HEAD_BYTES + 1] = 0xff;
        bytes[HEAD_BYTES + 2] = 0xff;
        bytes[HEAD_BYTES + 3] = 0xff;
        bytes[HEAD_BYTES + 4] = 0xff;
        assert!(matches!(why(&bytes), Unused::Damaged(w) if w.contains(CUT_SHORT)));
        let mut bytes = encode(
            cell,
            false,
            42,
            &[Part::Model {
                asset: "x".into(),
                slot: 0,
                glow: None,
                mesh: model_mesh(),
            }],
        );
        bytes[HEAD_BYTES + 5] = 0xff;
        assert_eq!(
            why(&bytes),
            Unused::Damaged("it names an asset that is not UTF-8 text".into())
        );
    }

    /// A plant's part: an oak's leaves, as a merge names them.
    fn plant_part() -> Part {
        Part::Plant {
            what: PlantPart {
                species: "quercus-robur".into(),
                kind: crate::plants::PartKind::Foliage,
                tint: [1.0f32.to_bits(); 3],
            },
            mesh: model_mesh(),
        }
    }

    #[test]
    fn a_plant_part_reads_back_and_names_its_species_kind_and_tint() {
        let cell = Cell::of(0.0, 0.0);
        let part = plant_part();
        let bytes = encode(cell, false, 42, std::slice::from_ref(&part));
        assert_eq!(bytes[HEAD_BYTES], 3, "kind 3");
        assert_eq!(
            decode(&bytes, cell, false, 42).unwrap(),
            vec![part],
            "it reads back with its species, kind and tint"
        );
        // The part of a plant in another tint, or another kind, is another part.
        let other = |kind: crate::plants::PartKind, tint: [f32; 3]| PlantPart {
            species: "quercus-robur".into(),
            kind,
            tint: tint.map(f32::to_bits),
        };
        assert_ne!(
            other(crate::plants::PartKind::Foliage, [1.0; 3]),
            other(crate::plants::PartKind::Foliage, [0.9, 1.0, 1.0])
        );
        assert_ne!(
            other(crate::plants::PartKind::Foliage, [1.0; 3]),
            other(crate::plants::PartKind::Bark, [1.0; 3])
        );
        // A kind number the engine does not know, and a name that is no text.
        let mut bytes = encode(cell, false, 42, &[plant_part()]);
        bytes[HEAD_BYTES + 1 + 4 + "quercus-robur".len()] = 4;
        assert!(matches!(
            decode(&bytes, cell, false, 42).unwrap_err(),
            Unused::Damaged(w) if w.contains("neither bark, foliage, flowers nor twigs")
        ));
        let mut bytes = encode(cell, false, 42, &[plant_part()]);
        bytes[HEAD_BYTES + 1] = 0xff;
        assert_eq!(
            decode(&bytes, cell, false, 42).unwrap_err(),
            Unused::Damaged("it names a species that is not UTF-8 text".into())
        );
        // Cut short anywhere: refused, never a panic.
        let whole = encode(cell, true, 42, &[plant_part()]);
        for cut in 0..whole.len() {
            assert!(
                decode(&whole[..cut], cell, true, 42).is_err(),
                "cut at {cut}"
            );
        }
    }

    #[test]
    fn the_key_follows_a_plant_recipe_and_a_merge_puts_its_farthest_level_in_its_parts() {
        let at = Mat4::IDENTITY;
        let plant = |species: &str, seed: u64, growth: f64| {
            key_of(
                &[Placed::Plant {
                    at,
                    species: species.into(),
                    seed,
                    growth: growth.to_bits(),
                }],
                1,
            )
        };
        assert_eq!(
            plant("quercus-robur", 3, 1.0),
            plant("quercus-robur", 3, 1.0)
        );
        assert_ne!(
            plant("quercus-robur", 3, 1.0),
            plant("quercus-robur", 4, 1.0),
            "seed"
        );
        assert_ne!(
            plant("quercus-robur", 3, 1.0),
            plant("quercus-robur", 3, 0.5),
            "growth"
        );
        assert_ne!(
            plant("quercus-robur", 3, 1.0),
            plant("betula-pendula", 3, 1.0),
            "species"
        );
        assert_ne!(
            plant("quercus-robur", 3, 1.0),
            key_of(
                &[Placed::Model {
                    at,
                    asset: "quercus-robur".into(),
                    hidden: Vec::new(),
                    emissive: None,
                }],
                1
            ),
            "a plant is no model"
        );
        // A merge: the oak at its farthest level, its bark and its leaves in two parts (no
        // wind in a merged mesh), counted as one plant; an unknown species merges nothing.
        let sources = vec![
            Placed::Plant {
                at,
                species: "quercus-robur".into(),
                seed: 3,
                growth: 1.0f64.to_bits(),
            },
            Placed::Plant {
                at,
                species: "quercus-robr".into(),
                seed: 3,
                growth: 1.0f64.to_bits(),
            },
        ];
        let meshes = merge(&sources, &BTreeMap::new(), &mut Coarsest::default());
        assert!(!meshes.over);
        assert_eq!(meshes.plant_count, 1, "the known species alone");
        assert_eq!(
            meshes.plants.len(),
            2,
            "bark and foliage: {:?}",
            meshes
                .plants
                .iter()
                .map(|(p, _)| p.kind)
                .collect::<Vec<_>>()
        );
        assert!(
            meshes
                .plants
                .iter()
                .all(|(p, _)| p.species == "quercus-robur")
        );
        let triangles: u64 = meshes.plants.iter().map(|(_, m)| m.triangles()).sum();
        assert_eq!(meshes.plant_triangles, triangles);
        assert!(
            triangles > 1000,
            "the farthest level of an oak: {triangles}"
        );
    }

    #[test]
    fn the_key_follows_every_source_and_the_assets() {
        let w = world();
        let key = key_of(&placed_of(&w), 1);
        assert_eq!(key, key_of(&placed_of(&w), 1), "the same sources");
        assert_ne!(key, key_of(&placed_of(&w), 2), "other assets");
        assert_ne!(key, key_of(&[], 1), "no sources");
        // A moved entity, another colour, another kind: another key.
        let mut moved = w.clone();
        let first = moved.entities().next().unwrap().id;
        moved.entity_mut(first).unwrap().position[0] += 0.5;
        assert_ne!(key, key_of(&placed_of(&moved), 1), "moved");
        let mut recoloured = w.clone();
        recoloured
            .entity_mut(first)
            .unwrap()
            .set_component(Component::Shape(Shape {
                visible: true,
                kind: ShapeKind::Box,
                size: [4.0, 3.0, 4.0],
                color: [0.3, 0.3, 0.3],
                solid: false,
                ..Shape::default()
            }));
        assert_ne!(key, key_of(&placed_of(&recoloured), 1), "colour");
        let mut turned = w.clone();
        turned.entity_mut(first).unwrap().rotation_y_deg = 30.0;
        assert_ne!(key, key_of(&placed_of(&turned), 1), "turned");
        // The same sources in another order are another level (they merge in that order).
        let mut reversed = placed_of(&w);
        reversed.reverse();
        assert_ne!(key, key_of(&reversed, 1), "order");
        // A model's asset and hidden nodes are part of its key.
        let at = Mat4::IDENTITY;
        let model = |asset: &str, hidden: &[&str]| {
            key_of(
                &[Placed::Model {
                    at,
                    asset: asset.into(),
                    hidden: hidden.iter().map(|h| h.to_string()).collect(),
                    emissive: None,
                }],
                1,
            )
        };
        // An `emissive` override is part of the key; none written, the key is as it was.
        let glowing = |glow: Option<([u32; 3], u64)>| {
            key_of(
                &[Placed::Model {
                    at,
                    asset: "models/a.glb".into(),
                    hidden: Vec::new(),
                    emissive: glow,
                }],
                1,
            )
        };
        assert_eq!(glowing(None), model("models/a.glb", &[]));
        assert_ne!(glowing(Some(([1, 0, 0], 4.0f64.to_bits()))), glowing(None));
        assert_ne!(
            glowing(Some(([1, 0, 0], 4.0f64.to_bits()))),
            glowing(Some(([1, 0, 0], 5.0f64.to_bits()))),
            "another strength"
        );
        assert_ne!(model("models/a.glb", &[]), model("models/b.glb", &[]));
        assert_ne!(
            model("models/a.glb", &[]),
            model("models/a.glb", &["muzzle"])
        );
        assert_ne!(
            model("models/a.glb", &["a", "b"]),
            model("models/a.glb", &["b", "a"])
        );
    }

    #[test]
    fn the_assets_hash_follows_the_files_not_their_order() {
        let files = |a: &[u8], b: &[u8]| {
            let mut cache = FarCache::new();
            cache.attach(
                Some(Box::<Folderless>::default()),
                &BTreeMap::from([
                    ("models/a.glb".to_string(), a.to_vec()),
                    ("textures/t.png".to_string(), b.to_vec()),
                ]),
            );
            cache.assets_hash()
        };
        assert_eq!(files(b"one", b"two"), files(b"one", b"two"));
        assert_ne!(files(b"one", b"two"), files(b"one", b"three"));
        // Handed over later, the other way round: the same assets.
        let mut later = FarCache::new();
        later.attach(Some(Box::<Folderless>::default()), &BTreeMap::new());
        later.file("textures/t.png", b"two");
        later.file("models/a.glb", b"one");
        assert_eq!(later.assets_hash(), files(b"one", b"two"));
        // A file handed over again with other bytes is other assets; the same bytes, the same.
        let before = later.assets_hash();
        later.file("models/a.glb", b"one");
        assert_eq!(later.assets_hash(), before);
        later.file("models/a.glb", b"changed");
        assert_ne!(later.assets_hash(), before);
        // Without a folder nothing is hashed.
        let mut plain = FarCache::new();
        plain.file("models/a.glb", b"one");
        assert!(plain.assets.is_empty());
    }

    /// A folder in memory, shared by the caches that use it: what a host keeps, by file name.
    #[derive(Clone, Default)]
    struct Memory(Rc<RefCell<BTreeMap<String, Vec<u8>>>>, bool);

    impl FarLevelFiles for Memory {
        fn load(&mut self, name: &str) -> Option<Vec<u8>> {
            self.0.borrow().get(name).cloned()
        }

        fn store(&mut self, name: &str, bytes: &[u8]) {
            self.0.borrow_mut().insert(name.to_string(), bytes.to_vec());
        }

        fn writable(&self) -> bool {
            self.1
        }
    }

    impl Memory {
        /// A folder a host may write.
        fn writable() -> Memory {
            Memory(Rc::new(RefCell::new(BTreeMap::new())), true)
        }
    }

    fn cache_with(files: Box<dyn FarLevelFiles>) -> FarCache {
        let mut cache = FarCache::new();
        cache.attach(Some(files), &BTreeMap::new());
        cache
    }

    /// The meshes of the level side by side: positions, normals, coordinates and indices.
    type Meshes = (
        BTreeMap<[u32; 3], (Vec<[f32; 3]>, Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<u32>)>,
        Vec<Merged>,
    );

    fn same(a: &CellMeshes, b: &CellMeshes) -> bool {
        let flat = |m: &CellMeshes| -> Meshes {
            (
                m.colours
                    .iter()
                    .map(|(c, m)| {
                        (
                            *c,
                            (
                                m.positions.clone(),
                                m.normals.clone(),
                                m.uvs.clone(),
                                m.indices.clone(),
                            ),
                        )
                    })
                    .collect(),
                m.models.iter().map(|(_, m)| m.clone()).collect(),
            )
        };
        flat(a) == flat(b)
    }

    const CELL: Cell = Cell { x: 0, z: 0 };

    #[test]
    fn a_level_is_merged_once_and_loaded_while_its_file_matches() {
        let w = world();
        let placed = placed_of(&w);
        let sources = placed.as_slice();
        let resident = BTreeMap::new();
        let merged = merge(sources, &resident, &mut Coarsest::default());
        // No folder: merged, and nothing is counted.
        let mut plain = FarCache::new();
        let _ = plain.meshes(CELL, true, sources, &resident, &mut Coarsest::default());
        assert_eq!(plain.stats, FarCacheStats::default());

        // Cold: merged and kept. Warm: loaded, nothing merged or kept, the same meshes.
        let folder = Memory::writable();
        let mut cold = cache_with(Box::new(folder.clone()));
        let first = cold.meshes(CELL, false, sources, &resident, &mut Coarsest::default());
        assert!(same(&first, &merged));
        assert_eq!(
            cold.stats,
            FarCacheStats {
                loaded: 0,
                merged: 1,
                written: 1,
                damaged: 0,
            }
        );
        assert_eq!(folder.0.borrow().len(), 1);
        assert!(folder.0.borrow().contains_key("cell_0_0.bin"));
        let mut warm = cache_with(Box::new(folder.clone()));
        let second = warm.meshes(CELL, false, sources, &resident, &mut Coarsest::default());
        assert!(same(&second, &first), "loaded as it was merged");
        assert_eq!(
            warm.stats,
            FarCacheStats {
                loaded: 1,
                merged: 0,
                written: 0,
                damaged: 0,
            }
        );

        // Another content (a moved box): the file is stale, no event; merged and kept again.
        let mut moved = w.clone();
        let first_id = moved.entities().next().unwrap().id;
        moved.entity_mut(first_id).unwrap().position[1] = 5.0;
        let other = placed_of(&moved);
        let mut edited = cache_with(Box::new(folder.clone()));
        let _ = edited.meshes(CELL, false, &other, &resident, &mut Coarsest::default());
        assert_eq!(
            (
                edited.stats.loaded,
                edited.stats.merged,
                edited.stats.damaged
            ),
            (0, 1, 0),
            "stale is no event"
        );
        assert!(edited.notes().is_empty(), "{:?}", edited.notes());
        // Back to the first content: the file that replaced it is stale too.
        let mut back = cache_with(Box::new(folder.clone()));
        let _ = back.meshes(CELL, false, sources, &resident, &mut Coarsest::default());
        assert_eq!((back.stats.loaded, back.stats.merged), (0, 1));

        // A damaged file: said of, merged again and kept again, the same meshes.
        folder
            .0
            .borrow_mut()
            .insert("cell_0_0.bin".into(), b"GCFARLVL and nothing else".to_vec());
        let mut repair = cache_with(Box::new(folder.clone()));
        let repaired = repair.meshes(CELL, false, sources, &resident, &mut Coarsest::default());
        assert!(same(&repaired, &first));
        assert_eq!(
            repair.stats,
            FarCacheStats {
                loaded: 0,
                merged: 1,
                written: 1,
                damaged: 1,
            }
        );
        let notes = repair.notes();
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(
            notes[0].contains("cell (0, 0)") && notes[0].contains("merged again"),
            "{}",
            notes[0]
        );
        // The file that was kept again loads, and the warning goes.
        let mut after = cache_with(Box::new(folder.clone()));
        let _ = after.meshes(CELL, false, sources, &resident, &mut Coarsest::default());
        assert_eq!((after.stats.loaded, after.stats.merged), (1, 0));
        assert!(after.notes().is_empty());

        // A file cut short, and one whose lengths do not fit its bytes: damaged both.
        let whole = folder.0.borrow().get("cell_0_0.bin").cloned().unwrap();
        assert!(whole.len() > 200, "{} bytes", whole.len());
        folder
            .0
            .borrow_mut()
            .insert("cell_0_0.bin".into(), whole[..whole.len() / 2].to_vec());
        let mut cut = cache_with(Box::new(folder.clone()));
        let _ = cut.meshes(CELL, false, sources, &resident, &mut Coarsest::default());
        assert_eq!(
            (cut.stats.merged, cut.stats.written, cut.stats.damaged),
            (1, 1, 1)
        );
        let whole = folder.0.borrow().get("cell_0_0.bin").cloned().unwrap();
        let mut miscounted = whole.clone();
        // The first part's vertices: after the head, its kind and its colour.
        miscounted[HEAD_BYTES + 1 + 12..HEAD_BYTES + 1 + 12 + 4]
            .copy_from_slice(&0xffff_fff0_u32.to_le_bytes());
        folder
            .0
            .borrow_mut()
            .insert("cell_0_0.bin".into(), miscounted);
        let mut miscounted = cache_with(Box::new(folder.clone()));
        let _ = miscounted.meshes(CELL, false, sources, &resident, &mut Coarsest::default());
        assert_eq!(
            (
                miscounted.stats.merged,
                miscounted.stats.written,
                miscounted.stats.damaged
            ),
            (1, 1, 1),
            "a count that does not fit the file"
        );
        assert_eq!(miscounted.notes().len(), 1, "{:?}", miscounted.notes());
        let _ = whole;

        // A block is another file, merged from its sources the same way.
        let mut blocks = cache_with(Box::new(folder.clone()));
        let _ = blocks.meshes(CELL, true, sources, &resident, &mut Coarsest::default());
        assert_eq!(
            (
                blocks.stats.loaded,
                blocks.stats.merged,
                blocks.stats.written
            ),
            (0, 1, 1)
        );
        assert!(folder.0.borrow().contains_key("block_0_0.bin"));

        // A folder that may not be written is only read: merged, nothing kept.
        let mut read_only = cache_with(Box::new(Memory::default()));
        read_only.files = Some(Box::new(Memory(Rc::clone(&folder.0), false)));
        let _ = read_only.meshes(CELL, false, sources, &resident, &mut Coarsest::default());
        assert_eq!(
            (
                read_only.stats.loaded,
                read_only.stats.merged,
                read_only.stats.written
            ),
            (1, 0, 0)
        );
        folder.0.borrow_mut().clear();
        let _ = read_only.meshes(CELL, false, sources, &resident, &mut Coarsest::default());
        assert_eq!(
            (
                read_only.stats.loaded,
                read_only.stats.merged,
                read_only.stats.written
            ),
            (1, 1, 0),
            "no file: merged, and a host that may not write is not asked"
        );
        assert!(folder.0.borrow().is_empty());
    }

    /// A folder that is never asked: the hash does not need one.
    #[derive(Default)]
    struct Folderless;

    impl FarLevelFiles for Folderless {
        fn load(&mut self, _name: &str) -> Option<Vec<u8>> {
            None
        }

        fn store(&mut self, _name: &str, _bytes: &[u8]) {}

        fn writable(&self) -> bool {
            false
        }
    }
}
