//! Road surfaces as meshes for the renderer, GPU-free: every `road` of a world draped on its
//! terrain ([`gamecraft_world::Road::drape`]) and merged into one mesh per terrain chunk of
//! [`mesh::TERRAIN_CHUNK_CELLS`] cells, look ([`RoadLook`]: a flat colour, or a material) and,
//! for a road with `ruts`, band (the sunk wheel tracks, darkened: [`RutLook`]), so a city of
//! thousands of roads is a few dozen draws that the renderer culls chunk by chunk. A road with
//! a `material` or `wear` gets texture coordinates in tiles of its image
//! ([`gamecraft_world::Road::drape_textured`]); the images themselves are uploaded by
//! [`crate::road_surface`]. A road without a `material`, `wear` and `ruts` is the mesh it
//! always was.
//!
//! The markings of the roads are meshes of their own ([`marking_meshes`]): the paint of every
//! road's `markings` ([`gamecraft_world::Road::drape_markings`]) merged per terrain chunk and
//! look ([`MarkingLook`]: a colour, or an image tinted by one), a lift above the road's own
//! surface, in its ruts too, as `docs/decisions.md` says (2026-12-06).
//!
//! Where three or more roads that flatten the ground meet, the junction patch
//! ([`gamecraft_world::RoadJunction`]) is draped like a road and merged into the chunks of the
//! look of the road that draws on top among them, a tier's step above the roads. The retaining
//! walls of roads with a `wall` ([`wall_meshes`]) are meshes per terrain chunk and look too:
//! the wall's colour, or its material on its faces.

use crate::mesh::{self, MeshData};
use gamecraft_world::{
    Entity, HeightField, MarkingKind, MarkingPaint, Road, World, road_neighbours,
};
use std::collections::{BTreeMap, BTreeSet};

/// What the surfaces of one chunk look like: a flat colour, or images with a tint and wear.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum RoadLook {
    /// The road's `color` and nothing else: no images, no texture coordinates.
    Flat([u32; 3]),
    /// A road material: every road that names the same images, tile, tint and wear shares it.
    Textured(RoadSurface),
}

/// A road material as the renderer tells surfaces apart: the images a road's `material`
/// names, with its tile and tint and its `wear`, all by value (floating-point numbers as
/// their bits, so roads that look the same share one material whatever their ids).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RoadSurface {
    /// The base colour image's path inside `assets/`, if any.
    pub base: Option<String>,
    /// The normal map's path inside `assets/`, if any.
    pub normal: Option<String>,
    /// The road's `color`, each channel's bits: the surface colour without a base image.
    pub color: [u32; 3],
    /// The tint, each channel's bits.
    pub tint: [u32; 3],
    /// The tile along the road, metres, as bits.
    pub along_m: u64,
    /// The tile across the road, metres, as bits: `repeat_m`'s, else the road's `width_m` (the
    /// place across is 0 to 1 there, however wide the road is).
    pub across_m: u64,
    /// The wear: the strength's and the scale's bits.
    pub wear: Option<(u64, u64)>,
}

impl RoadLook {
    /// The look of a retaining wall: flat without a `material`, else its material.
    pub fn of_wall(wall: &gamecraft_world::RoadWall) -> RoadLook {
        if wall.material.is_none() {
            return RoadLook::Flat(wall.color.map(f32::to_bits));
        }
        RoadLook::Textured(RoadSurface::of_wall(wall))
    }

    /// The look of a road: flat without a `material` and `wear`, else its material.
    pub fn of(road: &Road) -> RoadLook {
        if road.material.is_none() && road.wear.is_none() {
            return RoadLook::Flat(road.color.map(f32::to_bits));
        }
        RoadLook::Textured(RoadSurface::of(road))
    }
}

/// The road surfaces `entities`' roads show, each once: a road's own look and its wall's,
/// where either is textured ([`RoadLook::Textured`]). What a build uploads for them, and
/// what a host's thread bakes ahead of it ([`crate::images_ahead::makes_of`]).
pub fn surfaces_of<'e>(entities: impl Iterator<Item = &'e Entity>) -> BTreeSet<RoadSurface> {
    let mut wanted: BTreeSet<RoadSurface> = BTreeSet::new();
    for e in entities {
        let Some(road) = e.road() else {
            continue;
        };
        if let RoadLook::Textured(surface) = RoadLook::of(road) {
            wanted.insert(surface);
        }
        if let Some(wall) = road.flatten.as_ref().and_then(|f| f.wall.as_ref())
            && let RoadLook::Textured(surface) = RoadLook::of_wall(wall)
        {
            wanted.insert(surface);
        }
    }
    wanted
}

impl RoadSurface {
    /// The surface of a retaining wall with a `material` ([`gamecraft_world::RoadWall`]): its
    /// images in tiles of its `repeat_m`, or of [`gamecraft_world::limits::ROAD_TILE_ALONG_M`]
    /// both ways, tinted, with the wall's colour.
    pub fn of_wall(wall: &gamecraft_world::RoadWall) -> RoadSurface {
        let material = wall.material.as_ref();
        let tint = material.map_or([1.0; 3], |m| m.tint);
        let [along, across] =
            material.map_or([gamecraft_world::limits::ROAD_TILE_ALONG_M; 2], |m| {
                m.repeat_m
                    .unwrap_or([gamecraft_world::limits::ROAD_TILE_ALONG_M; 2])
            });
        RoadSurface {
            base: material.and_then(|m| m.base.clone()),
            normal: material.and_then(|m| m.normal.clone()),
            color: wall.color.map(f32::to_bits),
            tint: tint.map(f32::to_bits),
            along_m: along.to_bits(),
            across_m: across.to_bits(),
            wear: None,
        }
    }

    /// The surface of a road with a `material` or `wear`.
    pub fn of(road: &Road) -> RoadSurface {
        let material = road.material.as_ref();
        let tint = material.map_or([1.0; 3], |m| m.tint);
        let [along, across] = material.map_or(
            [gamecraft_world::limits::ROAD_TILE_ALONG_M, road.width_m],
            |m| m.tile_m(road.width_m),
        );
        RoadSurface {
            base: material.and_then(|m| m.base.clone()),
            normal: material.and_then(|m| m.normal.clone()),
            color: road.color.map(f32::to_bits),
            tint: tint.map(f32::to_bits),
            along_m: along.to_bits(),
            across_m: across.to_bits(),
            wear: road
                .wear
                .as_ref()
                .map(|w| (w.strength.to_bits(), w.scale_m.to_bits())),
        }
    }

    /// The paths inside `assets/` of the images it reads: the base image, then the normal map.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.base.iter().chain(&self.normal).map(String::as_str)
    }

    /// The tile, metres: `[along, across]`.
    pub fn tile_m(&self) -> [f64; 2] {
        [f64::from_bits(self.along_m), f64::from_bits(self.across_m)]
    }

    /// The wear it was baked for, if any.
    pub fn wear(&self) -> Option<gamecraft_world::RoadWear> {
        self.wear
            .map(|(strength, scale_m)| gamecraft_world::RoadWear {
                strength: f64::from_bits(strength),
                scale_m: f64::from_bits(scale_m),
            })
    }

    /// The linear RGB the base colour map is multiplied by: the tint, times the road's color
    /// without a base image.
    pub fn factor(&self) -> [f32; 4] {
        let tint = self.tint.map(f32::from_bits);
        let factor = if self.base.is_some() {
            tint
        } else {
            let color = self.color.map(f32::from_bits);
            [tint[0] * color[0], tint[1] * color[1], tint[2] * color[2]]
        };
        [factor[0], factor[1], factor[2], 1.0]
    }

    /// For a sentence: the image it is known by.
    pub fn name(&self) -> &str {
        self.base
            .as_deref()
            .or(self.normal.as_deref())
            .unwrap_or("")
    }
}

/// The ruts of a road as their bands are drawn and told apart: the linear factor its look is
/// darkened by, as the bits of an `f32` ([`gamecraft_world::RoadRuts::shade`]). `None` for
/// the rest of the road.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct RutLook(u32);

impl RutLook {
    /// The ruts of a road, by how they darken it; `None` without ruts.
    pub fn of(road: &Road) -> Option<RutLook> {
        road.ruts
            .as_ref()
            .map(|r| RutLook((r.shade() as f32).to_bits()))
    }

    /// The linear factor the ruts darken the surface with.
    pub fn shade(&self) -> f32 {
        f32::from_bits(self.0)
    }
}

/// Where a polygon of a road's surface goes: its terrain chunk (row, column), its look and
/// the ruts it lies in.
type Place = ((usize, usize), RoadLook, Option<RutLook>);

/// What the paint of one marking kind looks like: its colour, and the image it shows, if any
/// (tinted by the colour). Every marking that names the same colour and image shares it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct MarkingLook {
    /// The kind's `color`, each channel's bits (linear RGB).
    pub color: [u32; 3],
    /// The kind's image, its path inside `assets/`, if any.
    pub image: Option<String>,
}

impl MarkingLook {
    /// The look of a kind.
    pub fn of(kind: &MarkingKind) -> MarkingLook {
        MarkingLook {
            color: kind.color.map(f32::to_bits),
            image: kind.image.clone(),
        }
    }

    /// The path inside `assets/` of its image, if any.
    pub fn file(&self) -> Option<&str> {
        self.image.as_deref()
    }

    /// The linear RGB the image is multiplied by, alpha 1.
    pub fn factor(&self) -> [f32; 4] {
        let [r, g, b] = self.color.map(f32::from_bits);
        [r, g, b, 1.0]
    }

    /// For a sentence: the image it is known by, or "its colour".
    pub fn name(&self) -> &str {
        self.image.as_deref().unwrap_or("its colour")
    }
}

/// The paint of one look in one terrain chunk.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkingChunk {
    /// The chunk: its column and row, in chunks of [`mesh::TERRAIN_CHUNK_CELLS`] cells.
    pub chunk: [usize; 2],
    /// What it looks like.
    pub look: MarkingLook,
    /// The polygons as fans, world positions, with texture coordinates for an image.
    pub mesh: MeshData,
}

/// The surfaces of one look in one terrain chunk.
#[derive(Clone, Debug, PartialEq)]
pub struct RoadChunk {
    /// The chunk: its column and row, in chunks of [`mesh::TERRAIN_CHUNK_CELLS`] cells.
    pub chunk: [usize; 2],
    /// What it looks like: a colour, or a material.
    pub look: RoadLook,
    /// The ruts the polygons lie in, when they do: the look darkened. `None` for the rest of
    /// the road and for a road without ruts.
    pub ruts: Option<RutLook>,
    /// The polygons as fans, world positions; texture coordinates for a material.
    pub mesh: MeshData,
}

/// The walls of one look in one terrain chunk.
#[derive(Clone, Debug, PartialEq)]
pub struct WallChunk {
    /// The chunk: its column and row, in chunks of [`mesh::TERRAIN_CHUNK_CELLS`] cells.
    pub chunk: [usize; 2],
    /// What the walls look like: a colour, or a material.
    pub look: RoadLook,
    /// The faces as triangles, world positions; texture coordinates for a material.
    pub mesh: MeshData,
}

/// Every road of a world as meshes, with what it took.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RoadMeshes {
    /// In (chunk row, chunk column, look) order: the roads and the junction patches.
    pub chunks: Vec<RoadChunk>,
    /// Roads drawn.
    pub roads: u64,
    /// Junction patches drawn.
    pub junctions: u64,
    /// Triangles of all chunks.
    pub triangles: u64,
    /// Terrain triangles the roads and patches were clipped against (the work, AGENTS.md
    /// rule 18).
    pub clips: u64,
    /// Roads and patches that are not drawn, as sentences.
    pub problems: Vec<String>,
    /// The markings of every road, in (chunk row, chunk column, look) order.
    pub markings: Vec<MarkingChunk>,
    /// Triangles of all marking chunks.
    pub paint_triangles: u64,
    /// The retaining walls of the roads with a `wall`, in (chunk row, chunk column, look)
    /// order, when `natural` was given ([`road_meshes_over`]).
    pub walls: Vec<WallChunk>,
    /// Triangles of all wall chunks.
    pub wall_triangles: u64,
}

/// The meshes of every road of `world` over `field` (`None`: the world has no terrain, and
/// roads are not drawn, with a problem line), their junction patches and their markings
/// ([`marking_meshes`]); without the retaining walls, which need the terrain's own field too
/// ([`road_meshes_over`]). Deterministic: the same world and field give the same meshes, to
/// the bit. A road without a `material` and `wear` is the mesh it always was (no texture
/// coordinates); one with either has them, in tiles of its image. A world without markings has
/// no marking chunk.
pub fn road_meshes(world: &World, field: Option<&HeightField>) -> RoadMeshes {
    road_meshes_over(world, field, None)
}

/// [`road_meshes`] with the retaining walls: `natural` is the terrain's own field the ground
/// `field` was levelled from ([`gamecraft_world::Ground::natural`]); `None` draws no wall.
pub fn road_meshes_over(
    world: &World,
    field: Option<&HeightField>,
    natural: Option<&HeightField>,
) -> RoadMeshes {
    let mut out = road_surfaces(world, field);
    if let (Some(field), Some(natural)) = (field, natural)
        && let Ok(walls) = world.retaining_walls(&gamecraft_world::Ground::shared(
            std::sync::Arc::new(field.clone()),
            Some(std::sync::Arc::new(natural.clone())),
            None,
        ))
    {
        wall_meshes(world, &walls, field, &mut out);
    }
    marking_meshes(world, field, &mut out);
    out
}

/// Where the polygons of the roads and the patches go: one mesh per (chunk, look, ruts).
struct Sink {
    meshes: Vec<MeshData>,
    places: BTreeMap<Place, usize>,
    last: Option<(Place, usize)>,
}

impl Sink {
    /// Takes a polygon as a fan into the mesh of its chunk and look. The mesh written last
    /// is nearly always the next one's too, so it is asked for its key before the map is; the
    /// same polygons go to the same meshes in the same order as when every one looked its
    /// mesh up.
    fn emit(
        &mut self,
        look: &RoadLook,
        ruts: Option<RutLook>,
        p: &gamecraft_world::DrapedPolygon<'_>,
    ) {
        let ruts = ruts.filter(|_| p.rut.is_some());
        let chunk = (
            p.row / mesh::TERRAIN_CHUNK_CELLS,
            p.col / mesh::TERRAIN_CHUNK_CELLS,
        );
        let kept = self
            .last
            .as_ref()
            .filter(|((at, of, in_ruts), _)| *at == chunk && *of == *look && *in_ruts == ruts)
            .map(|(_, place)| *place);
        let place = match kept {
            Some(place) => place,
            None => {
                let place = *self
                    .places
                    .entry((chunk, look.clone(), ruts))
                    .or_insert_with(|| {
                        self.meshes.push(MeshData::default());
                        self.meshes.len() - 1
                    });
                self.last = Some(((chunk, look.clone(), ruts), place));
                place
            }
        };
        let Some(m) = self.meshes.get_mut(place) else {
            return;
        };
        let Ok(base) = u32::try_from(m.positions.len()) else {
            return;
        };
        let Ok(n) = u32::try_from(p.positions.len()) else {
            return;
        };
        if base.checked_add(n).is_none() {
            return;
        }
        m.positions
            .extend(p.positions.iter().map(|v| v.map(|c| c as f32)));
        m.normals
            .extend(p.normals.iter().map(|v| v.map(|c| c as f32)));
        if let RoadLook::Textured(_) = look {
            let uvs = m.uvs.get_or_insert_with(Vec::new);
            uvs.extend(p.uvs.iter().take(n as usize).map(|v| v.map(|c| c as f32)));
        }
        for i in 1..n.saturating_sub(1) {
            m.indices.extend([base, base + i, base + i + 1]);
        }
    }

    /// The chunks, in (row, column, look, ruts) order; a mesh without triangles (pieces of
    /// less than three points) is no chunk.
    fn finish(self) -> Vec<RoadChunk> {
        let Sink { meshes, places, .. } = self;
        let mut out = Vec::with_capacity(places.len());
        for (((row, col), look, ruts), place) in places {
            if let Some(mesh) = meshes.get(place).cloned()
                && !mesh.indices.is_empty()
            {
                out.push(RoadChunk {
                    chunk: [col, row],
                    look,
                    ruts,
                    mesh,
                });
            }
        }
        out
    }
}

/// The surfaces of every road of `world` over `field`, and of their junction patches:
/// [`road_meshes`] without the markings and the walls.
fn road_surfaces(world: &World, field: Option<&HeightField>) -> RoadMeshes {
    let mut out = RoadMeshes::default();
    let roads: Vec<_> = world
        .entities()
        .filter_map(|e| Some((e, e.road()?)))
        .collect();
    if roads.is_empty() {
        return out;
    }
    let Some(field) = field else {
        out.problems.push(format!(
            "{} roads are not drawn: a road lies on the terrain and the world has none; add one \
             with terrain.set",
            roads.len()
        ));
        return out;
    };
    let mut sink = Sink {
        meshes: Vec::new(),
        places: BTreeMap::new(),
        last: None,
    };
    for (e, road) in &roads {
        let look = RoadLook::of(road);
        // The ruts' look for a polygon in one of the tracks, none for the rest of the road.
        let ruts = RutLook::of(road);
        let mut emit = |p: &gamecraft_world::DrapedPolygon<'_>| sink.emit(&look, ruts, p);
        let result = match road.uv_scale() {
            None => road.drape(e, field, &mut emit),
            Some(uv) => road.drape_textured(e, field, uv, &mut emit),
        };
        match result {
            Ok(stats) => {
                out.roads += 1;
                out.triangles += stats.triangles;
                out.clips += stats.clips;
            }
            Err(err) => out.problems.push(format!(
                "The road of entity {} ({:?}) is not drawn: {err}.",
                e.id, e.name
            )),
        }
    }
    // The junction patches, each with the look of the road that draws on top among its roads.
    for junction in world.road_junctions() {
        let Some((_, top)) = roads.iter().find(|(e, _)| e.id == junction.top) else {
            continue;
        };
        let look = RoadLook::of(top);
        let result = junction.drape(field, &mut |p| sink.emit(&look, None, p));
        match result {
            Ok(stats) => {
                out.junctions += 1;
                out.triangles += stats.triangles;
                out.clips += stats.clips;
            }
            Err(err) => out.problems.push(format!(
                "The junction patch at {:?} of the roads {:?} is not drawn: {err}.",
                junction.centre,
                junction.roads.iter().map(|id| id.0).collect::<Vec<_>>()
            )),
        }
    }
    out.chunks = sink.finish();
    out
}

/// The retaining walls of the roads with a `wall` as meshes per terrain chunk and look
/// ([`WallChunk`]): each wall's faces ([`gamecraft_world::RetainingWall::surface_with_uvs`])
/// with the tile of its look's image, merged into one mesh per chunk and look, in (row,
/// column, look) order. A wall that cannot be built is a problem line.
fn wall_meshes(
    world: &World,
    walls: &[gamecraft_world::RetainingWall],
    field: &HeightField,
    out: &mut RoadMeshes,
) {
    let cell = field.cell_m();
    let [x0, z0] = field.min();
    let mut sink = Sink {
        meshes: Vec::new(),
        places: BTreeMap::new(),
        last: None,
    };
    for wall in walls {
        let Some(wall_look) = world
            .entity(wall.road)
            .and_then(|e| e.road())
            .and_then(|r| r.flatten.as_ref())
            .and_then(|f| f.wall.as_ref())
        else {
            continue;
        };
        let look = RoadLook::of_wall(wall_look);
        let tile = match &look {
            RoadLook::Flat(_) => [1.0; 2],
            RoadLook::Textured(surface) => surface.tile_m(),
        };
        match wall.surface_with_uvs(tile) {
            Ok((mesh, uvs)) => {
                let [cx, cz] = wall.plan[0];
                let chunk = (
                    (((cz - z0) / cell).max(0.0) as usize) / mesh::TERRAIN_CHUNK_CELLS,
                    (((cx - x0) / cell).max(0.0) as usize) / mesh::TERRAIN_CHUNK_CELLS,
                );
                let place = *sink
                    .places
                    .entry((chunk, look.clone(), None))
                    .or_insert_with(|| {
                        sink.meshes.push(MeshData::default());
                        sink.meshes.len() - 1
                    });
                sink.last = Some(((chunk, look.clone(), None), place));
                let Some(m) = sink.meshes.get_mut(place) else {
                    continue;
                };
                let Ok(base) = u32::try_from(m.positions.len()) else {
                    continue;
                };
                let Ok(n) = u32::try_from(mesh.positions.len()) else {
                    continue;
                };
                if base.checked_add(n).is_none() {
                    continue;
                }
                m.positions
                    .extend(mesh.positions.iter().map(|v| v.map(|c| c as f32)));
                m.normals
                    .extend(mesh.normals.iter().map(|v| v.map(|c| c as f32)));
                if let RoadLook::Textured(_) = look {
                    let uv = m.uvs.get_or_insert_with(Vec::new);
                    uv.extend(uvs.iter().take(n as usize).map(|v| v.map(|c| c as f32)));
                }
                for [a, b, c] in mesh.indices.as_chunks::<3>().0 {
                    m.indices.extend([base + *a, base + *b, base + *c]);
                }
                out.wall_triangles += u64::try_from(mesh.indices.len() / 3).unwrap_or(u64::MAX);
            }
            Err(err) => out.problems.push(format!(
                "A retaining wall of entity {} is not drawn: {err}.",
                wall.road.0
            )),
        }
    }
    out.walls = sink
        .finish()
        .into_iter()
        .map(|c| WallChunk {
            chunk: c.chunk,
            look: c.look,
            mesh: c.mesh,
        })
        .collect();
}

/// The paths inside `assets/` of the images the markings of `world`'s roads show, each once.
pub fn marking_images(world: &World) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for e in world.entities() {
        let Some(road) = e.road() else { continue };
        for marking in &road.markings {
            if let Some(image) = world
                .marking_kind(&marking.kind)
                .and_then(|kind| kind.image.as_deref())
            {
                out.insert(image.to_string());
            }
        }
    }
    out
}

/// The meshes of the markings of every road of `world` over `field`, added to `out`: per
/// terrain chunk and look, with the triangles and the problems counted. A road without
/// markings adds nothing; a marking whose kind the world does not know paints nothing.
pub fn marking_meshes(world: &World, field: Option<&HeightField>, out: &mut RoadMeshes) {
    let roads: Vec<(&gamecraft_world::Entity, &Road)> = world
        .entities()
        .filter_map(|e| Some((e, e.road()?)))
        .filter(|(_, r)| !r.markings.is_empty())
        .collect();
    if roads.is_empty() {
        return;
    }
    let Some(field) = field else {
        out.problems.push(format!(
            "The markings of {} roads are not drawn: a road lies on the terrain and the world \
             has none; add one with terrain.set",
            roads.len()
        ));
        return;
    };
    // Every road by id: the one on top at a junction may carry no marking of its own.
    let by_id: BTreeMap<gamecraft_world::EntityId, (&gamecraft_world::Entity, &Road)> = world
        .entities()
        .filter_map(|e| Some((e.id, (e, e.road()?))))
        .collect();
    // For every road, the roads of a higher tier that touch it: its markings stop there.
    let mut on_top: BTreeMap<gamecraft_world::EntityId, Vec<(&gamecraft_world::Entity, &Road)>> =
        BTreeMap::new();
    for (a, b) in road_neighbours(world, 0.0) {
        let (Some((ea, ra)), Some((eb, rb))) = (by_id.get(&a), by_id.get(&b)) else {
            continue;
        };
        match ra.tier.cmp(&rb.tier) {
            std::cmp::Ordering::Less => on_top.entry(a).or_default().push((*eb, *rb)),
            std::cmp::Ordering::Greater => on_top.entry(b).or_default().push((*ea, *ra)),
            std::cmp::Ordering::Equal => {}
        }
    }
    let mut meshes: BTreeMap<(usize, usize, MarkingLook), MeshData> = BTreeMap::new();
    for (e, road) in roads {
        let paints: Vec<MarkingPaint> = road
            .markings
            .iter()
            .filter_map(|m| MarkingPaint::resolve(m, |id| world.marking_kind(id).cloned()))
            .collect();
        if paints.is_empty() {
            continue;
        }
        let above = on_top.get(&e.id).map(Vec::as_slice).unwrap_or(&[]);
        let mut emit = &mut |index: usize, p: &gamecraft_world::DrapedPolygon<'_>| {
            let Some(paint) = paints.get(index) else {
                return;
            };
            let look = MarkingLook::of(&paint.kind);
            let m = meshes
                .entry((
                    p.row / mesh::TERRAIN_CHUNK_CELLS,
                    p.col / mesh::TERRAIN_CHUNK_CELLS,
                    look,
                ))
                .or_insert_with(|| MeshData {
                    uvs: Some(Vec::new()),
                    ..MeshData::default()
                });
            let Ok(base) = u32::try_from(m.positions.len()) else {
                return;
            };
            let Ok(n) = u32::try_from(p.positions.len()) else {
                return;
            };
            if base.checked_add(n).is_none() {
                return;
            }
            m.positions
                .extend(p.positions.iter().map(|v| v.map(|c| c as f32)));
            m.normals
                .extend(p.normals.iter().map(|v| v.map(|c| c as f32)));
            let Some(uvs) = m.uvs.as_mut() else {
                return;
            };
            uvs.extend(p.uvs.iter().take(n as usize).map(|v| v.map(|c| c as f32)));
            for i in 1..n.saturating_sub(1) {
                m.indices.extend([base, base + i, base + i + 1]);
            }
        };
        match road.drape_markings(e, field, &paints, above, &mut emit) {
            Ok(stats) => out.paint_triangles += stats.triangles,
            Err(err) => out.problems.push(format!(
                "The markings of the road of entity {} ({:?}) are not drawn: {err}.",
                e.id, e.name
            )),
        }
    }
    for ((row, col, look), mesh) in meshes {
        if mesh.indices.is_empty() {
            continue;
        }
        out.markings.push(MarkingChunk {
            chunk: [col, row],
            look,
            mesh,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{Component, EntityDraft, Road, Terrain, TerrainSource};

    /// A slope of 1 in 12 rising to the north with a cross slope, 256 m at 2 m cells.
    fn sloped() -> (World, HeightField) {
        let cols = 17u32;
        let heights: Vec<f64> = (0..cols * cols)
            .map(|i| {
                let (c, r) = (f64::from(i % cols), f64::from(i / cols));
                (16.0 - r) * 16.0 / 12.0 + c * 0.3 + if i % 4 == 0 { 0.8 } else { 0.0 }
            })
            .collect();
        let terrain = Terrain::new(
            256.0,
            2.0,
            TerrainSource::Grid {
                cols,
                rows: cols,
                heights: heights.into(),
            },
        );
        let field = terrain.build().unwrap();
        let mut world = World::new("roads", 1);
        world.terrain = Some(terrain);
        (world, field)
    }

    fn add(world: &mut World, road: Road) {
        world
            .add_entity(EntityDraft {
                components: vec![Component::Road(road)],
                ..EntityDraft::default()
            })
            .unwrap();
    }

    #[test]
    fn roads_are_merged_per_chunk_and_colour_and_counted() {
        let (mut world, field) = sloped();
        add(&mut world, Road::new(vec![[0.0, 120.0], [0.0, -120.0]]));
        add(
            &mut world,
            Road {
                tier: 1,
                ..Road::new(vec![[-120.0, 3.0], [120.0, -3.0]])
            },
        );
        add(
            &mut world,
            Road {
                color: [0.2, 0.15, 0.1],
                tier: 2,
                ..Road::new(vec![[-100.0, -100.0], [100.0, 100.0]])
            },
        );
        let built = road_meshes(&world, Some(&field));
        assert!(built.problems.is_empty(), "{:?}", built.problems);
        assert_eq!(built.roads, 3);
        // 64-cell chunks of 2 m: a 2 by 2 grid of chunks, the roads crossing at its centre, so
        // each chunk holds asphalt and a corner of the brown diagonal.
        let chunks: Vec<([usize; 2], bool)> = built
            .chunks
            .iter()
            .map(|c| {
                let color = match c.look {
                    RoadLook::Flat(color) => color.map(f32::from_bits),
                    RoadLook::Textured(_) => panic!("a flat road is not textured"),
                };
                (c.chunk, color == [0.2, 0.15, 0.1])
            })
            .collect();
        assert_eq!(
            chunks,
            [
                ([0, 0], false),
                ([0, 0], true),
                ([1, 0], false),
                ([1, 0], true),
                ([0, 1], false),
                ([0, 1], true),
                ([1, 1], false),
                ([1, 1], true),
            ]
        );
        let triangles: usize = built.chunks.iter().map(|c| c.mesh.triangle_count()).sum();
        assert_eq!(triangles as u64, built.triangles);
        // Each road on its own gives the same triangles.
        let alone: u64 = world
            .entities()
            .map(|e| e.road().unwrap().mesh(e, &field).unwrap().stats.triangles)
            .sum();
        assert_eq!(alone, built.triangles);
        assert!(built.clips >= built.triangles / 4, "{built:?}");
        // Every vertex lies the road's offset above the ground (f32 at the GPU boundary).
        for c in &built.chunks {
            // A flat road carries no texture coordinates: the mesh it always was.
            assert!(c.mesh.uvs.is_none());
            for p in &c.mesh.positions {
                let ground = field.height_at(f64::from(p[0]), f64::from(p[2])).unwrap();
                let above = f64::from(p[1]) - ground;
                assert!(above > 0.029 && above < 0.051, "{p:?}: {above}");
            }
        }
        // The same world, the same bytes.
        assert_eq!(road_meshes(&world, Some(&field)), built);
    }

    #[test]
    fn without_terrain_or_too_big_a_road_says_why() {
        let (mut world, field) = sloped();
        add(&mut world, Road::new(vec![[0.0, 10.0], [0.0, -10.0]]));
        let mut bare = world.clone();
        bare.terrain = None;
        let none = road_meshes(&bare, None);
        assert!(none.chunks.is_empty());
        assert!(
            none.problems[0].contains("terrain.set"),
            "{:?}",
            none.problems
        );
        // 200 m wide, corner to corner 64 times: far more clipping than one road may take.
        let zigzag = (0..64)
            .map(|i| {
                if i % 2 == 0 {
                    [-120.0, -120.0]
                } else {
                    [120.0, 120.0]
                }
            })
            .collect();
        add(
            &mut world,
            Road {
                width_m: 200.0,
                ..Road::new(zigzag)
            },
        );
        let built = road_meshes(&world, Some(&field));
        assert_eq!(built.roads, 1, "the small road is still drawn");
        assert!(
            built.problems[0].contains("entity 2"),
            "{:?}",
            built.problems
        );
    }

    /// An asphalt material: images, a tile of 2 by 4 m and a tint.
    fn asphalt() -> Road {
        let mut r = Road::new(vec![[-100.0, 0.0], [100.0, 4.0]]);
        r.material = Some(gamecraft_world::RoadMaterial {
            base: Some("roads/asphalt.png".into()),
            normal: Some("roads/asphalt_n.png".into()),
            repeat_m: Some([2.0, 4.0]),
            tint: [0.9, 0.9, 0.8],
        });
        r
    }

    /// A dirt lane with wear only: its own colour, shaded.
    fn lane() -> Road {
        let mut r = Road::new(vec![[-60.0, 60.0], [60.0, -60.0]]);
        r.color = [0.25, 0.2, 0.12];
        r.wear = Some(gamecraft_world::RoadWear {
            strength: 0.5,
            scale_m: 3.0,
        });
        r
    }

    #[test]
    fn a_road_with_a_material_or_wear_is_textured_in_tiles_of_its_image() {
        let (mut world, field) = sloped();
        let (asphalt, lane) = (asphalt(), lane());
        add(&mut world, asphalt.clone());
        // The same images and numbers on a road of another width: the same look.
        let mut twin = Road::new(vec![[0.0, -100.0], [0.0, 100.0]]);
        twin.width_m = 9.0;
        twin.material = asphalt.material.clone();
        add(&mut world, twin);
        add(&mut world, lane.clone());
        add(&mut world, Road::new(vec![[0.0, 50.0], [0.0, 90.0]]));
        let built = road_meshes(&world, Some(&field));
        assert!(built.problems.is_empty(), "{:?}", built.problems);
        assert_eq!(built.roads, 4);
        let flat = RoadLook::Flat([0.05f32, 0.05, 0.055].map(f32::to_bits));
        let asphalt_look = RoadLook::Textured(RoadSurface::of(&asphalt));
        let lane_look = RoadLook::Textured(RoadSurface::of(&lane));
        assert_ne!(asphalt_look, lane_look);
        for c in &built.chunks {
            let known = [&flat, &asphalt_look, &lane_look];
            assert!(known.contains(&&c.look), "{:?} in {:?}", c.look, c.chunk);
            if let RoadLook::Textured(_) = c.look {
                let n = c.mesh.positions.len();
                let uvs = c.mesh.uvs.as_ref().expect("a textured chunk has uvs");
                assert_eq!(uvs.len(), n);
                // In tiles: 4 m across on the 6 m road (0 to 1.5) and on its 9 m twin (0 to 2.25).
                let bad = uvs.iter().find(|uv| {
                    !uv.iter().all(|c| c.is_finite()) || !(-1e-4..=2.25 + 1e-4).contains(&uv[1])
                });
                assert!(bad.is_none(), "{bad:?}");
            } else {
                assert!(c.mesh.uvs.is_none(), "a flat road is not textured");
            }
        }
        for look in [&flat, &asphalt_look, &lane_look] {
            assert!(
                built.chunks.iter().any(|c| &c.look == look),
                "{look:?} has no chunk"
            );
        }
        let keys: std::collections::BTreeSet<([usize; 2], String)> = built
            .chunks
            .iter()
            .map(|c| (c.chunk, format!("{:?}", c.look)))
            .collect();
        assert_eq!(keys.len(), built.chunks.len(), "a look once per chunk");
        // In tiles. The asphalt (6 m wide by default) repeats every 2 m along and every 4 m
        // across: v runs 0 to 0.75 on its south side (and on to 1.5 at the north edge).
        let chunk = &built
            .chunks
            .iter()
            .find(|c| {
                c.look == asphalt_look
                    && c.mesh.positions.iter().any(|p| p[2] < 0.0 && p[0] < -40.0)
            })
            .unwrap();
        let length = (200.0f64 * 200.0 + 16.0).sqrt();
        let uvs = chunk.mesh.uvs.as_ref().unwrap();
        for (i, (p, uv)) in chunk.mesh.positions.iter().zip(uvs).enumerate() {
            if p[2] >= 0.0 || p[0] >= -40.0 {
                continue;
            }
            // On the south side the road runs from z = (x + 100) / 50 - 3 to that minus 0.
            let (x, z) = (f64::from(p[0]) + 100.0, f64::from(p[2]));
            // Before the first point (the round start) u goes on, negative: the road is cut
            // round, not stopped (docs/decisions.md, 2026-12-26).
            let along = x * (200.0 / length) + z * (4.0 / length);
            assert!(
                (f64::from(uv[0]) - along / 2.0).abs() < 0.01,
                "{p:?} {uv:?}"
            );
            // The left of the road is +z: the lateral offset is the projection on perp(u).
            let across = (z * 200.0 - x * 4.0) / length;
            let want = (0.5 + across / 6.0) * 6.0 / 4.0;
            assert!(
                (f64::from(uv[1]) - want).abs() < 0.01,
                "{p:?} {uv:?}: across {across}, v {want} (vertex {i})"
            );
        }
        // The lane, 6 m wide with the tile left out: once across, 4 m along.
        let chunk = &built.chunks.iter().find(|c| c.look == lane_look).unwrap();
        for (p, uv) in chunk
            .mesh
            .positions
            .iter()
            .zip(chunk.mesh.uvs.as_ref().unwrap())
        {
            assert!((-1e-5..=1.0 + 1e-5).contains(&uv[1]), "{p:?} {uv:?}");
            // The distance walked along the centre line, from (-60, 60) to (60, -60).
            let (x, z) = (f64::from(p[0]) + 60.0, 60.0 - f64::from(p[2]));
            let along = (x + z) / 2f64.sqrt();
            assert!(
                (f64::from(uv[0]) - along / 4.0).abs() < 0.01,
                "{p:?} {uv:?}"
            );
        }
        // The look's fields: the tile, the wear, the factor the image is multiplied by.
        let RoadLook::Textured(surface) = &asphalt_look else {
            panic!()
        };
        assert_eq!(surface.tile_m(), [2.0, 4.0]);
        assert_eq!(surface.wear(), None);
        assert_eq!(surface.factor(), [0.9, 0.9, 0.8, 1.0]);
        assert_eq!(
            surface.files().collect::<Vec<_>>(),
            ["roads/asphalt.png", "roads/asphalt_n.png"]
        );
        let RoadLook::Textured(surface) = &lane_look else {
            panic!()
        };
        assert_eq!(surface.tile_m(), [4.0, 6.0]);
        assert_eq!(
            surface.wear(),
            Some(gamecraft_world::RoadWear {
                strength: 0.5,
                scale_m: 3.0
            })
        );
        assert_eq!(surface.base, None);
        assert!((surface.factor()[0] - 0.25).abs() < 1e-6);
        assert_eq!(surface.name(), "");
        // The same world, the same bits.
        assert_eq!(road_meshes(&world, Some(&field)), built);
    }

    /// A yellow paint of a pack, dashed, 0.15 m wide.
    fn yellow() -> gamecraft_world::MarkingKind {
        let mut k = gamecraft_world::MarkingKind::new("yellow");
        k.color = [0.9, 0.75, 0.1];
        k.width_m = 0.15;
        k.pattern = Some(gamecraft_world::MarkingPattern {
            dash_m: 2.0,
            gap_m: 4.0,
        });
        k
    }

    #[test]
    fn markings_are_merged_per_chunk_and_look_and_counted() {
        let (mut world, field) = sloped();
        let mut main = Road::new(vec![[0.0, 120.0], [0.0, -120.0]]);
        main.markings = vec![
            gamecraft_world::RoadMarking::new("centre-dashed"),
            gamecraft_world::RoadMarking::new("edge-left"),
            gamecraft_world::RoadMarking::new("edge-right"),
            // A kind the world does not know: paints nothing, and is no problem.
            gamecraft_world::RoadMarking::new("nowhere"),
        ];
        add(&mut world, main);
        let mut side = Road {
            tier: 1,
            ..Road::new(vec![[-120.0, 3.0], [120.0, -3.0]])
        };
        side.markings = vec![gamecraft_world::RoadMarking::new("yellow")];
        add(&mut world, side);
        // A road without markings.
        add(&mut world, Road::new(vec![[20.0, 100.0], [20.0, 60.0]]));
        world.set_marking_catalog(vec![yellow()]);
        let built = road_meshes(&world, Some(&field));
        assert!(built.problems.is_empty(), "{:?}", built.problems);
        assert_eq!(built.roads, 3);
        let white = MarkingLook::of(&gamecraft_world::default_marking_kinds()[0]);
        let gold = MarkingLook::of(&yellow());
        assert_eq!(
            white,
            MarkingLook {
                color: [0.8f32, 0.8, 0.78].map(f32::to_bits),
                image: None,
            }
        );
        assert_eq!(gold.factor(), [0.9, 0.75, 0.1, 1.0]);
        assert_eq!(gold.file(), None);
        assert_eq!(gold.name(), "its colour");
        let looks: std::collections::BTreeSet<_> = built.markings.iter().map(|c| &c.look).collect();
        assert_eq!(looks, std::collections::BTreeSet::from([&white, &gold]));
        let triangles: u64 = built
            .markings
            .iter()
            .map(|c| c.mesh.triangle_count() as u64)
            .sum();
        assert_eq!(triangles, built.paint_triangles);
        assert!(built.paint_triangles > 200, "{}", built.paint_triangles);
        // Every vertex lies the marking's lift above its road's surface, itself the road's
        // lift (and a tier's step) above the ground (f32 at the GPU boundary), with texture
        // coordinates for an image.
        for c in &built.markings {
            let uvs = c.mesh.uvs.as_ref().expect("a marking chunk has uvs");
            assert_eq!(uvs.len(), c.mesh.positions.len());
            assert_eq!(c.mesh.normals.len(), c.mesh.positions.len());
            for p in &c.mesh.positions {
                let ground = field.height_at(f64::from(p[0]), f64::from(p[2])).unwrap();
                let above = f64::from(p[1]) - ground;
                assert!(
                    (above > 0.032 && above < 0.036) || (above > 0.042 && above < 0.046),
                    "{p:?}: {above} above the ground"
                );
            }
        }
        // A look once per chunk.
        let keys: std::collections::BTreeSet<([usize; 2], String)> = built
            .markings
            .iter()
            .map(|c| (c.chunk, format!("{:?}", c.look)))
            .collect();
        assert_eq!(keys.len(), built.markings.len(), "a look once per chunk");
        // The main road alone paints more: under the side road, which lies on top, its
        // lines stop short.
        let mut alone = world.clone();
        for e in world.entities() {
            if e.road().is_some_and(|r| r.tier == 1) {
                alone.remove_entity(e.id).unwrap();
            }
        }
        let less = road_meshes(&alone, Some(&field));
        assert!(
            less.paint_triangles < built.paint_triangles,
            "{} under, {} without the road on top",
            less.paint_triangles,
            built.paint_triangles
        );
        // The same world, the same bits.
        assert_eq!(road_meshes(&world, Some(&field)), built);
        // Without terrain the markings are not drawn, and it says why.
        let mut bare = world.clone();
        bare.terrain = None;
        let none = road_meshes(&bare, None);
        assert!(none.markings.is_empty() && none.paint_triangles == 0);
        assert!(
            none.problems
                .iter()
                .any(|p| p.contains("markings of 2 roads") && p.contains("terrain.set")),
            "{:?}",
            none.problems
        );
        // A world without markings has no marking chunk and the surfaces it always had.
        let (mut plain, field) = sloped();
        add(&mut plain, Road::new(vec![[0.0, 120.0], [0.0, -120.0]]));
        let built = road_meshes(&plain, Some(&field));
        assert!(built.markings.is_empty() && built.paint_triangles == 0);
        assert_eq!(built.chunks.len(), 4);
    }

    #[test]
    fn an_image_marking_is_a_look_of_its_image_and_its_images_are_listed() {
        let (mut world, field) = sloped();
        let mut arrow = gamecraft_world::MarkingKind::new("arrow");
        arrow.image = Some("markings/arrow.png".into());
        arrow.width_m = 1.2;
        arrow.length_m = Some(3.0);
        let mut road = Road::new(vec![[-100.0, 0.0], [100.0, 0.0]]);
        road.markings = vec![gamecraft_world::RoadMarking::new("arrow")];
        add(&mut world, road);
        // A kind the world does not know shows no image.
        assert!(marking_images(&world).is_empty());
        world.set_marking_catalog(vec![arrow.clone()]);
        assert_eq!(
            marking_images(&world),
            std::collections::BTreeSet::from(["markings/arrow.png".to_string()])
        );
        world.set_marking_catalog(vec![arrow.clone()]);
        let built = road_meshes(&world, Some(&field));
        assert!(built.problems.is_empty(), "{:?}", built.problems);
        let look = MarkingLook::of(&arrow);
        assert_eq!(look.file(), Some("markings/arrow.png"));
        assert_eq!(look.name(), "markings/arrow.png");
        let chunks: Vec<_> = built.markings.iter().filter(|c| c.look == look).collect();
        assert_eq!(chunks.len(), 4, "one per chunk the road crosses");
        // Across the image 0 to 1, along it every 3 m.
        for c in chunks {
            for uv in c.mesh.uvs.as_ref().unwrap() {
                assert!((-1e-4..=1.0 + 1e-4).contains(&uv[0]), "{uv:?}");
                assert!(uv[1].is_finite() && uv[1] >= -1e-4, "{uv:?}");
            }
        }
        // A road that names no image adds none.
        let (mut plain, _) = sloped();
        add(&mut plain, Road::new(vec![[0.0, 10.0], [0.0, -10.0]]));
        assert!(marking_images(&plain).is_empty());
    }
}
