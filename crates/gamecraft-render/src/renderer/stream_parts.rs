//! The scene in parts while cells are streamed (`docs/design/streaming.md`),
//! since 2026-12-11. A whole build makes the scene again ([`WorldRenderer::rebuild_parts`]); a
//! change of the resident cells does not ([`WorldRenderer::restream_cells`]): a cell that
//! enters adds its own part to the scene, the items of the entities that stand in it and the
//! terrain chunks it touches, and a cell that leaves drops its part. What is whole over the
//! view is built again at each change, and says so in the cost of the change
//! ([`WorldRenderer::stream_cost`]).
//!
//! - **A cell's part** ([`CellPart`]) holds what stands still in the cell: shapes, the heaps
//!   of loads, prisms, models, ponds, plants, decals and glows. It is built over the cell's
//!   entities alone, listed by [`CellIndex`], never by a walk of the world.
//! - **What is whole over the view** is the scene's own build ([`WorldRenderer::built`]): the
//!   entities that walk and what hangs on them (characters, the wheels of vehicles), a
//!   vehicle that has wheels and whatever has a cable, the cables, the sprites and the tile
//!   maps, and the far levels. They move between cells without a rebuild, or show what does,
//!   so they are not a cell's. Every look of their entities is drawn there ([`standing_looks`]): the same list
//!   a cell's part draws, so none is lost between the two (2026-12-21: a shape-drawn vehicle
//!   lost its body, and a walking character her lamp, until then).
//! - **Terrain chunks** ([`ChunkPart`]) are kept while a resident cell touches them; a chunk
//!   two cells share is uploaded once.
//! - **The roads** ([`RoadScene`]) are planned over the whole view at each change and
//!   uploaded chunk by chunk.
//!
//! A live frame admits cells by what they would upload ([`WorldRenderer::streaming_cell_cost`]),
//! counted before anything is uploaded: the chunks the cell brings, the near meshes of its
//! plants (generated and staged), the walls of its prisms, the quads of its decals and glows.
//! A cell whose cost is not known before its files are read (a model, an image or a pond that
//! is not resident yet) is [`CellCost::Unmeasured`], and comes in only as a frame's first.

use super::*;
use crate::roads::{MarkingLook, RoadLook, RutLook};
use crate::stream_scene::{CellIndex, ChunkPart, PlantRecipe, cell_rect};
use gamecraft_project::cells::Cell as StreamCell;
use gamecraft_project::streaming::CellCost;

/// A resident cell's own part of the scene: the items of the entities that stand in the cell
/// (and are not only a picture or a cable), with their problems.
pub(super) struct CellPart {
    pub(super) built: Built,
    problems: Vec<String>,
}

/// The scene in parts, while cells are streamed.
pub(super) struct StreamParts {
    /// The side of the streamer's cells the parts were made for: another side is built whole.
    pub(super) cell_m: f64,
    /// A resident cell's part, by cell.
    pub(super) cells: BTreeMap<StreamCell, CellPart>,
    /// The terrain chunks drawn, by the sample they start at ([`mesh::TERRAIN_CHUNK_CELLS`]):
    /// kept while a resident cell touches them.
    pub(super) chunks: BTreeMap<[usize; 2], ChunkPart>,
    /// The apron that eases the terrain's border down to the ground plane, when the whole
    /// field is resident.
    pub(super) apron: Option<ChunkPart>,
    /// The roads of the view.
    pub(super) roads: RoadScene,
    /// The entities of the mounted world by cell.
    index: CellIndex,
    /// The grid of the height field the chunks were cut from, for a frame's count: another
    /// grid is built whole.
    shape: Option<FieldShape>,
}

impl StreamParts {
    fn new(cell_m: f64) -> StreamParts {
        StreamParts {
            cell_m,
            cells: BTreeMap::new(),
            chunks: BTreeMap::new(),
            apron: None,
            roads: RoadScene::default(),
            index: CellIndex::default(),
            shape: None,
        }
    }
}

/// What names a chunk of the roads: the kind of surface, its look, and the terrain chunk it
/// lies in.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum RoadKey {
    Road {
        look: RoadLook,
        ruts: Option<RutLook>,
        chunk: [usize; 2],
    },
    Wall {
        look: RoadLook,
        chunk: [usize; 2],
    },
    Marking {
        look: MarkingLook,
        chunk: [usize; 2],
    },
}

/// What a chunk of the roads draws with: the material of a look, by kind.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum RoadLookKey {
    Road {
        look: RoadLook,
        ruts: Option<RutLook>,
    },
    Wall {
        look: RoadLook,
    },
    Marking {
        look: MarkingLook,
    },
}

/// A chunk of the roads as it is drawn: its item, its mesh and the mesh as it was built, to
/// know whether the plan changed it.
pub(super) struct RoadDrawn {
    /// The mesh, replaced where it stands when the ground under it moved.
    pub(super) mesh: vc::MeshId,
    item: vc::ItemId,
    /// The mesh as it was built, to know whether a plan changed it.
    pub(super) data: MeshData,
}

/// The roads of the streamed view: planned over the whole view at each change
/// ([`Scene::roads_diffed`]) and uploaded chunk by chunk, so that a cell that enters uploads
/// only the chunks its roads pass through. The materials of the looks are kept while a chunk
/// shows them. The items, meshes and materials are a build's ([`Built`]), freed with the parts.
#[derive(Default)]
pub(super) struct RoadScene {
    /// The chunks drawn, by key ([`RoadKey::chunk`]).
    pub(super) drawn: BTreeMap<RoadKey, RoadDrawn>,
    materials: BTreeMap<RoadLookKey, vc::MaterialId>,
    /// What the roads hold on the GPU: freed with the parts.
    pub(super) built: Built,
}

/// Whether `e` is whole over the view rather than a cell's: it moves between cells without a
/// rebuild, or hangs on what does, so its items cannot be dropped with a cell's part. The
/// bodies the simulation moves are ([`rolls`], with `moved` as [`moved_by_the_simulation`]
/// says of the view). Whatever else it shows goes with it: [`cell_items`] leaves it out whole,
/// and [`WorldRenderer::rebuild_whole`] draws its every look ([`standing_looks`]).
pub(super) fn whole_over_the_view(e: &Entity, moved: &BTreeSet<EntityId>) -> bool {
    walks(e)
        || pictures_only(e)
        || e.cable().is_some()
        || e.vehicle()
            .is_some_and(|v| !v.wheels.is_empty() || v.seats.iter().any(|s| s.mount.is_some()))
        || rolls(e, moved)
}

/// The streamer's cell of side `cell_m` that `e` stands in.
pub(super) fn cell_of(e: &Entity, cell_m: f64) -> StreamCell {
    StreamCell::of(e.position[0], e.position[2], cell_m)
}

/// The square of the terrain chunk that starts at sample (`first_col`, `first_row`) of `h`,
/// `[x0, z0, x1, z1]` in metres.
fn chunk_box(h: &HeightField, first_col: usize, first_row: usize) -> [f64; 4] {
    let (cells_x, cells_z) = (h.cols().saturating_sub(1), h.rows().saturating_sub(1));
    let nx = mesh::TERRAIN_CHUNK_CELLS.min(cells_x.saturating_sub(first_col));
    let nz = mesh::TERRAIN_CHUNK_CELLS.min(cells_z.saturating_sub(first_row));
    let [x0, z0] = h.min();
    let cell = h.cell_m();
    [
        x0 + first_col as f64 * cell,
        z0 + first_row as f64 * cell,
        x0 + (first_col + nx) as f64 * cell,
        z0 + (first_row + nz) as f64 * cell,
    ]
}

/// What a build in parts needed of the world and of the renderer, made once per change.
struct Prepared<'a> {
    /// The number of the build: what says which colours are still shown at its end.
    build: u64,
    /// The plan of the far levels over the resident cells' view.
    plan: HlodPlan,
    /// The ground as it is drawn.
    field: Option<Cow<'a, HeightField>>,
    /// The bytes the change uploaded for the models and images the entering cells show.
    assets: u64,
    /// What the preparations took.
    timings: BuildTimings,
}

/// What an entity adds to the bytes of its cell as the cell comes in.
enum EntityCost {
    /// Counted.
    Bytes(u64),
    /// Not known before a file of it is read.
    Unknown,
}

impl Scene<'_> {
    /// The roads of the view as [`Scene::roads`] makes them, chunk by chunk over what `kept`
    /// holds: a chunk whose mesh is as it was keeps its item and its mesh, one whose mesh
    /// changed uploads another in its place, and one the plan no longer has is removed. The
    /// materials of the looks stay while a chunk shows them.
    fn roads_diffed(
        &mut self,
        world: &World,
        field: Option<&HeightField>,
        natural: Option<&HeightField>,
        surfaces: &BTreeMap<crate::roads::RoadSurface, Result<ResidentSurface, FailedSurface>>,
        images: &BTreeMap<String, Result<ResidentImage, FailedImage>>,
        kept: &mut RoadScene,
    ) {
        let built = crate::roads::road_meshes_over(world, field, natural);
        self.problems.extend(built.problems);
        let mut shown: BTreeSet<RoadKey> = BTreeSet::new();
        let mut used: BTreeSet<RoadLookKey> = BTreeSet::new();
        let mut said: BTreeSet<String> = BTreeSet::new();
        // What this change makes or keeps for the roads goes to the roads' build below.
        let (items, meshes, materials) = (
            self.built.items.len(),
            self.built.meshes.len(),
            self.built.materials.len(),
        );
        let mut markings = 0_usize;
        for chunk in built.walls {
            let what = format!("the retaining walls of chunk {:?}", chunk.chunk);
            let key = RoadKey::Wall {
                look: chunk.look.clone(),
                chunk: chunk.chunk,
            };
            let look = RoadLookKey::Wall {
                look: chunk.look.clone(),
            };
            self.kept_chunk(
                kept,
                key,
                &chunk.mesh,
                &what,
                look,
                |scene| scene.road_material(&chunk.look, None, surfaces),
                &mut shown,
                &mut used,
            );
        }
        for chunk in built.chunks {
            let what = format!("the roads of chunk {:?}", chunk.chunk);
            let key = RoadKey::Road {
                look: chunk.look.clone(),
                ruts: chunk.ruts,
                chunk: chunk.chunk,
            };
            let look = RoadLookKey::Road {
                look: chunk.look.clone(),
                ruts: chunk.ruts,
            };
            self.kept_chunk(
                kept,
                key,
                &chunk.mesh,
                &what,
                look,
                |scene| scene.road_material(&chunk.look, chunk.ruts, surfaces),
                &mut shown,
                &mut used,
            );
        }
        for chunk in built.markings {
            let key = RoadKey::Marking {
                look: chunk.look.clone(),
                chunk: chunk.chunk,
            };
            let look = RoadLookKey::Marking {
                look: chunk.look.clone(),
            };
            self.kept_chunk(
                kept,
                key.clone(),
                &chunk.mesh,
                &format!("the road markings of chunk {:?}", chunk.chunk),
                look,
                |scene| scene.marking_material(&chunk.look, images, &mut said),
                &mut shown,
                &mut used,
            );
            if kept.drawn.contains_key(&key) {
                markings += 1;
            }
        }
        // The materials of the looks: the roads' while a chunk shows them, gone otherwise.
        kept.materials.retain(|look, id| {
            if used.contains(look) {
                self.built.materials.push(*id);
                true
            } else {
                self.r.remove_material(*id);
                false
            }
        });
        // The chunks the plan no longer has.
        let gone: Vec<RoadKey> = kept
            .drawn
            .keys()
            .filter(|key| !shown.contains(*key))
            .cloned()
            .collect();
        for key in gone {
            if let Some(drawn) = kept.drawn.remove(&key) {
                self.r.remove_item(drawn.item);
                self.r.remove_mesh(drawn.mesh);
            }
        }
        // What the roads hold on the GPU is the parts', freed with them and never with what
        // the change built over the view: the items, meshes and materials made or kept here
        // move to the roads' build. What that build held is let go without being freed: a
        // chunk that stays is in the new list, and one that went was removed above.
        let roads = &mut kept.built;
        roads.items.clear();
        roads.meshes.clear();
        roads.materials.clear();
        roads.marking_items = markings;
        roads.items.extend(self.built.items.drain(items..));
        roads.meshes.extend(self.built.meshes.drain(meshes..));
        roads
            .materials
            .extend(self.built.materials.drain(materials..));
    }

    /// One chunk of the roads for [`Scene::roads_diffed`]: the item it had when its mesh is as
    /// it was, a new one otherwise; the material of its look is made by `material` when no
    /// chunk showed it yet.
    #[allow(clippy::too_many_arguments)]
    fn kept_chunk(
        &mut self,
        kept: &mut RoadScene,
        key: RoadKey,
        mesh: &MeshData,
        what: &str,
        look: RoadLookKey,
        material: impl FnOnce(&mut Self) -> vc::MaterialId,
        shown: &mut BTreeSet<RoadKey>,
        used: &mut BTreeSet<RoadLookKey>,
    ) {
        shown.insert(key.clone());
        used.insert(look.clone());
        if !kept.materials.contains_key(&look) {
            let made = material(self);
            kept.materials.insert(look.clone(), made);
        }
        let Some(&material) = kept.materials.get(&look) else {
            return;
        };
        if let Some(drawn) = kept.drawn.get(&key)
            && drawn.data == *mesh
        {
            self.built.items.push(drawn.item);
            self.built.meshes.push(drawn.mesh);
            return;
        }
        if let Some(old) = kept.drawn.get(&key) {
            self.r.remove_item(old.item);
            self.r.remove_mesh(old.mesh);
        }
        let Some(mesh_id) = self.add_mesh(mesh, what) else {
            return;
        };
        let item = self.add_item(&[(mesh_id, material)], &[Mat4::IDENTITY]);
        kept.drawn.insert(
            key,
            RoadDrawn {
                mesh: mesh_id,
                item,
                data: mesh.clone(),
            },
        );
    }
}

/// Everything an entity shows in its own place, over `world`, as items with their instances:
/// what stands. A cell's part holds it for the entities of its cell ([`cell_items`]) and what
/// is whole over the view holds it for its own ([`WorldRenderer::rebuild_whole`]): one list for
/// both, so that an entity whole over the view loses no look to the split (until 2026-12-21
/// it drew no shape, prism, pond, plant, decal or glow: a vehicle drawn by a shape had
/// wheels and no body in a streamed picture). The models are drawn by `models` where they come in
/// the order, between the prisms and the ponds, as a whole build draws them: a cell's part
/// shows them as the document has them, and what is whole follows the character each is
/// drawn for.
#[allow(clippy::too_many_arguments)]
fn standing_looks(
    scene: &mut Scene<'_>,
    world: &World,
    plan: &HlodPlan,
    units: Option<UnitMeshes>,
    field: Option<&HeightField>,
    pond_material: vc::MaterialId,
    decal_images: &BTreeMap<String, Result<ResidentImage, FailedImage>>,
    rooms: &mut RoomAtlases,
    models: impl FnOnce(&mut Scene<'_>),
) {
    if let Some(units) = units {
        scene.shapes(world, units, plan);
    }
    scene.loads(world);
    scene.prisms(world, field, plan);
    models(scene);
    scene.ponds(world, pond_material);
    let clock = Instant::now();
    scene.plants(world, plan);
    scene.built.plants_ms += elapsed_ms(clock);
    scene.decals(world, decal_images);
    scene.glows(world, rooms);
}

/// The items of a cell's part: what stands still in the cell, [`standing_looks`] and the
/// models as the document has them.
#[allow(clippy::too_many_arguments)]
fn cell_items(
    scene: &mut Scene<'_>,
    world: &World,
    plan: &HlodPlan,
    models: &BTreeMap<String, Result<ResidentModel, FailedModel>>,
    decal_images: &BTreeMap<String, Result<ResidentImage, FailedImage>>,
    units: Option<UnitMeshes>,
    pond_material: vc::MaterialId,
    field: Option<&HeightField>,
    rooms: &mut RoomAtlases,
) {
    standing_looks(
        scene,
        world,
        plan,
        units,
        field,
        pond_material,
        decal_images,
        rooms,
        |scene| scene.models(world, models, None, None, plan),
    );
}

/// What `e` uploads as its cell comes in. A model, an image or a room's atlas whose file is
/// not read yet is not known; the plants' near meshes are generated and kept for the take.
fn entity_cost(
    e: &Entity,
    moved: &BTreeSet<EntityId>,
    models: &BTreeMap<String, Result<ResidentModel, FailedModel>>,
    decal_images: &BTreeMap<String, Result<ResidentImage, FailedImage>>,
    rooms: &RoomAtlases,
    plant_meshes: &mut PlantMeshes,
) -> EntityCost {
    // Only what a cell's part draws: what is whole over the view is not this cell's bytes.
    if !draws(e) || whole_over_the_view(e, moved) {
        return EntityCost::Bytes(0);
    }
    if let Some(model) = e.visible_model() {
        let mut wanted: Vec<&str> = vec![model.asset.as_str()];
        let attachments = shown(model);
        wanted.extend(attachments.iter().map(|part| part.asset.as_str()));
        if wanted.iter().any(|asset| !models.contains_key(*asset)) {
            return EntityCost::Unknown;
        }
    }
    if let Some(decal) = e.decal()
        && !decal_images.contains_key(&decal.image)
    {
        return EntityCost::Unknown;
    }
    if let Some(glow) = e.visible_glow()
        && glow.interior.is_some()
        && !rooms.has(glow.interior.as_ref().map_or(0, |room| room.seed))
    {
        return EntityCost::Unknown;
    }
    let mut bytes = 0_u64;
    if let Some(plant) = e.standing_plant() {
        match plant_meshes.staged_bytes(&PlantRecipe::of(plant)) {
            Some(part) => bytes = bytes.saturating_add(part),
            None => return EntityCost::Bytes(0),
        }
    }
    if let Some(shape) = e.visible_shape()
        && shape.kind == ShapeKind::Prism
        && let Some((mesh, _)) = prism_surface(e, shape, None)
    {
        bytes = bytes.saturating_add(mesh::mesh_bytes(&mesh));
    }
    // The quad of a decal's or a glow's item: four vertices.
    if e.decal().is_some() || e.visible_glow().is_some() {
        bytes = bytes.saturating_add(mesh::packed_bytes(4, 6));
    }
    // A pond's mesh is made over the water plan of the view: not known before.
    if e.water().is_some() {
        return EntityCost::Unknown;
    }
    // The heap a load draws as over its carrier's box ([`Scene::loads`]): its mesh is made
    // when the cell comes in, of a size that does not depend on the load, and one instance.
    if mound::carried(e).is_some() {
        bytes = bytes.saturating_add(mesh::packed_bytes(
            mound::MESH_VERTICES,
            3 * mound::MESH_TRIANGLES,
        ));
    }
    // An instance of an item per thing the entity shows in its cell: its shape, its model,
    // its plant, a decal's quad, a glow's quad, its load.
    let instances = usize::from(e.visible_shape().is_some())
        + usize::from(e.visible_model().is_some())
        + usize::from(e.standing_plant().is_some())
        + usize::from(e.decal().is_some())
        + usize::from(e.visible_glow().is_some())
        + usize::from(mound::carried(e).is_some());
    bytes = bytes.saturating_add(instances as u64 * INSTANCE_BYTES);
    EntityCost::Bytes(bytes)
}

/// After the far levels were made: a block that waits for its merged meshes is placed, and
/// counted, by its cells': the same geometry merged once more. Its item, without a part, is
/// there from the sync on, wherever a cell of the block has one; a block that waited through
/// the build before keeps the one it has.
fn settle_blocks(
    r: &mut vc::Renderer,
    counts: &ListCounts,
    cells: &mut BTreeMap<Cell, HlodBuilt>,
    blocks: &mut BTreeMap<Cell, HlodBuilt>,
) {
    for block in blocks.values_mut().filter(|block| block.pending.is_some()) {
        block.triangles = 0;
        block.plant_count = 0;
        block.plant_triangles = 0;
        block.bounds = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
    }
    for cell in cells.values() {
        if let Some(block) = blocks.get_mut(&cell.key.0.block())
            && block.pending.is_some()
        {
            block.bounds = (
                block.bounds.0.min(cell.bounds.0),
                block.bounds.1.max(cell.bounds.1),
            );
            block.triangles += cell.triangles;
            block.plant_count += cell.plant_count;
            block.plant_triangles += cell.plant_triangles;
        }
    }
    for block in blocks
        .values_mut()
        .filter(|block| block.pending.is_some() && block.triangles > 0 && block.item.is_none())
    {
        block.item = Some(door::add_lod_item(r, counts, &[], &[]));
    }
}

impl WorldRenderer {
    /// Whether the scene is in parts: cells are streamed and a view has placed them.
    pub(super) fn in_parts(&self) -> bool {
        self.streaming.as_ref().is_some_and(Streamer::is_placed)
    }

    /// Whether a model is resident without a node that is a part now ([`separable_of`]), and
    /// was read and uploaded again: the parts are then built whole, as a single build does.
    pub(super) fn stale_models(&mut self, source: &World) -> bool {
        let separable = separable_of(source, &self.held_separable);
        let stale: Vec<String> = self
            .models
            .iter()
            .filter(|(asset, m)| {
                let Ok(m) = m else { return false };
                separable
                    .get(*asset)
                    .is_some_and(|nodes| nodes.iter().any(|n| !m.separable.contains(n)))
            })
            .map(|(asset, _)| asset.clone())
            .collect();
        let any = !stale.is_empty();
        for asset in stale {
            if let Some(Ok(m)) = self.models.remove(&asset) {
                m.free(&mut self.renderer, &mut self.model_textures);
            }
        }
        any
    }

    /// Whether an entity among `changed` changed what it draws where it stands: then the whole
    /// scene is built again. One that only walks, is only a picture, is only a cable or is
    /// only the shape of a body the simulation moves ([`rolls`]), before (`was`) and now,
    /// moves its instances without a build; one that draws nothing does not matter. One that
    /// stood and draws in another way now, that came to walk or stopped walking, is built
    /// again: what was a cell's may be whole over the view now, or the other way round.
    pub(super) fn standing_changed(
        source: &World,
        was: Option<&World>,
        changed: &[EntityId],
    ) -> bool {
        let moved = moved_by_the_simulation(source);
        Self::standing_changed_of(source, was, &moved, changed)
    }

    /// [`Self::standing_changed`] with the moved entities looked up once
    /// ([`moved_by_the_simulation`]).
    pub(super) fn standing_changed_of(
        source: &World,
        was: Option<&World>,
        moved: &BTreeSet<EntityId>,
        changed: &[EntityId],
    ) -> bool {
        changed.iter().any(|&id| {
            let before = was.and_then(|w| w.entity(id));
            match (before, source.entity(id)) {
                (Some(w), Some(e)) => {
                    (draws(w) || draws(e))
                        && !(moves_without_rebuild(w, moved) && moves_without_rebuild(e, moved))
                }
                (None, Some(e)) => draws(e) && !moves_without_rebuild(e, moved),
                (Some(w), None) => draws(w) && !moves_without_rebuild(w, moved),
                (None, None) => false,
            }
        })
    }

    /// Lets go of every part of the scene, and of the parts themselves: before a whole build
    /// of them, and when the world is drawn from one build again.
    pub(super) fn free_parts(&mut self) {
        let Some(mut parts) = self.stream_parts.take() else {
            return;
        };
        for part in parts.cells.values_mut() {
            free(&mut self.renderer, &mut part.built, &mut self.plant_meshes);
        }
        for chunk in parts.chunks.values() {
            self.renderer.remove_item(chunk.item);
            self.renderer.remove_mesh(chunk.mesh);
        }
        if let Some(apron) = parts.apron.take() {
            self.renderer.remove_item(apron.item);
            self.renderer.remove_mesh(apron.mesh);
        }
        free(
            &mut self.renderer,
            &mut parts.roads.built,
            &mut self.plant_meshes,
        );
        // The chunks went with the parts. What the view keeps of the entities is the view's
        // ([`WorldRenderer::restream`]), which the parts do not change: a whole build of them
        // builds that same view, so its count stays said.
        self.stream_counts.free_chunks();
    }

    /// Builds the scene in parts for the resident cells, whole: every cell's part, the chunks
    /// they touch, and what is whole over the view ([`Self::restream_cells`] changes parts of
    /// it). `source` is the mounted world and `view` its resident cells' view.
    pub(super) fn rebuild_parts(
        &mut self,
        source: &World,
        view: &World,
        heights: Option<&HeightField>,
    ) {
        self.free_parts();
        let Some(streamer) = self.streaming.as_ref() else {
            return;
        };
        let cell_m = streamer.settings().cell_m;
        let cells: Vec<StreamCell> = streamer.resident().iter().copied().collect();
        let mut parts = StreamParts::new(cell_m);
        parts.index = CellIndex::of(source, cell_m);
        self.stream_parts = Some(parts);
        // The cells came in by a live frame's budgets when the frame moved the streamer
        // ([`WorldRenderer::stream_at`]); a picture's and a view point's come in at once.
        let budgeted = self.stream_budgeted;
        self.build_timings = self.build_parts(source, view, heights, &cells, 0, budgeted);
    }

    /// A change of the resident cells with the world as it was: the cells that left drop their
    /// parts, the chunks nothing touches go, and the cells that came in add theirs; what is
    /// whole over the view is built again. `changed` is the mounted world's change list, for
    /// the index by cell. `budgeted`: the cells came in by a live frame's budgets; a picture's
    /// and a whole build's come in at once.
    pub(super) fn restream_cells(
        &mut self,
        source: &World,
        view: &World,
        heights: Option<&HeightField>,
        changed: &[EntityId],
        budgeted: bool,
    ) {
        let Some(streamer) = self.streaming.as_ref() else {
            return;
        };
        let cell_m = streamer.settings().cell_m;
        let mut parts = match self.stream_parts.take() {
            // Parts of other cells than the streamer's now: built whole.
            Some(parts) if parts.cell_m == cell_m => parts,
            other => {
                self.stream_parts = other;
                return self.rebuild_parts(source, view, heights);
            }
        };
        parts.index.update(source, changed);
        let entering: Vec<StreamCell> = streamer
            .resident()
            .iter()
            .filter(|cell| !parts.cells.contains_key(*cell))
            .copied()
            .collect();
        let leaving: Vec<StreamCell> = parts
            .cells
            .keys()
            .filter(|cell| !streamer.resident().contains(*cell))
            .copied()
            .collect();
        for cell in &leaving {
            if let Some(mut part) = parts.cells.remove(cell) {
                free(&mut self.renderer, &mut part.built, &mut self.plant_meshes);
            }
        }
        self.stream_parts = Some(parts);
        self.build_parts(source, view, heights, &entering, leaving.len(), budgeted);
    }

    /// Builds the parts of `entering` and what is whole over the view, and ends the change:
    /// the cells that stand ask for what they show again, what nothing shows goes, and the
    /// cost of the change is kept for the report. Says where its time went.
    fn build_parts(
        &mut self,
        source: &World,
        view: &World,
        heights: Option<&HeightField>,
        entering: &[StreamCell],
        dropped: usize,
        budgeted: bool,
    ) -> BuildTimings {
        let _timer = picture_log::scope("stream-parts", None);
        let mut lap = Lap::start();
        let Some(streamer) = self.streaming.as_ref() else {
            return BuildTimings::default();
        };
        let cell_m = streamer.settings().cell_m;
        let resident: BTreeSet<StreamCell> = streamer.resident().clone();
        let entering: Vec<StreamCell> = entering.to_vec();
        // The entities that walk, the bodies the simulation moves, and what hangs on them,
        // over the view.
        let moved = moved_by_the_simulation(view);
        let common = view.view_keeping(&mut |e| whole_over_the_view(e, &moved));
        // What the uploads look at: those, and the cells that came in.
        let uploads = view.view_keeping(&mut |e| {
            whole_over_the_view(e, &moved) || entering.contains(&cell_of(e, cell_m))
        });
        self.plant_meshes.begin();
        let mut problems = self.setup_problems.clone();
        let listed_ms = lap.take();
        let prepared = self.prepare_parts(source, view, &uploads, heights, &mut problems);
        let mut timings = prepared.timings;
        timings.prepare_ms += listed_ms;
        lap.take();
        // The endless ground under the cells' terrain, as a whole build sets it.
        match prepared.field.as_deref() {
            Some(h) => {
                let plane = border_mean(h);
                self.renderer.set_ground(Some(vc::Ground {
                    height: plane as f32,
                    color: ground_color(&self.layers),
                    ..Default::default()
                }));
                self.ground = Some(plane);
            }
            None => {
                self.renderer.set_ground(None);
                self.ground = None;
            }
        }
        // The chunks the entering cells touch, and what each of them brought.
        let (chunks_bytes, brought) =
            self.stream_chunks(&prepared, &resident, &entering, &mut problems);
        timings.ground_ms = lap.take();
        let mut plants_ms = 0.0;
        let mut cells_bytes = chunks_bytes.saturating_add(prepared.assets);
        // The parts of the entering cells, in cell order.
        let added = entering.len();
        let mut made: Vec<(StreamCell, CellPart)> = Vec::new();
        for cell in entering {
            let cell_view = view.view_keeping(&mut |e| {
                !whole_over_the_view(e, &moved) && cell_of(e, cell_m) == cell
            });
            let mut built = Built::default();
            let mut part_problems = Vec::new();
            {
                let Self {
                    renderer,
                    colour_materials,
                    glow_materials,
                    plant_species,
                    plant_meshes,
                    coarsest,
                    assets_revision,
                    cascades,
                    far_cache,
                    models,
                    decal_images,
                    units,
                    pond_material,
                    room_atlases,
                    uploads,
                    instance_lists,
                    ..
                } = self;
                let mut scene = Scene {
                    r: renderer,
                    built: &mut built,
                    bodies: &BTreeMap::new(),
                    problems: &mut part_problems,
                    colors: colour_materials,
                    glows: glow_materials,
                    plants: plant_species,
                    coarsest,
                    build: prepared.build,
                    revision: *assets_revision,
                    cascades: *cascades,
                    cache: far_cache,
                    plant_meshes,
                    uploads,
                    counts: instance_lists,
                };
                cell_items(
                    &mut scene,
                    &cell_view,
                    &prepared.plan,
                    models,
                    decal_images,
                    *units,
                    *pond_material,
                    prepared.field.as_deref(),
                    room_atlases,
                );
            }
            cells_bytes = cells_bytes.saturating_add(built.uploaded);
            plants_ms += built.plants_ms;
            // What the cell holds on the GPU: its part, and the chunks it brought. Told to a
            // memory budget, which takes a cell never told of to hold the largest told of.
            let holds = built
                .uploaded
                .saturating_add(brought.get(&cell).copied().unwrap_or(0));
            if let Some(streamer) = self.streaming.as_mut() {
                streamer.held(cell, holds);
            }
            made.push((
                cell,
                CellPart {
                    built,
                    problems: part_problems,
                },
            ));
        }
        if let Some(parts) = self.stream_parts.as_mut() {
            parts.cells.extend(made);
        }
        // What is whole over the view, the far levels among it.
        timings.entities_ms = lap.take() - plants_ms;
        let (scene_bytes, far_ms) = self.rebuild_whole(&prepared, &common, view, &mut problems);
        plants_ms += self.built.plants_ms;
        timings.far_ms = far_ms;
        timings.entities_ms += lap.take() - far_ms - self.built.plants_ms;
        timings.plants_ms += plants_ms;
        self.timings.plants_ms = timings.plants_ms;
        self.place_tracks(view, heights, &mut problems);
        self.end_of_change(heights, prepared.build, &mut problems);
        self.stream_cost = Some(StreamCost {
            cells_added: added,
            cells_dropped: dropped,
            cells_bytes,
            scene_bytes,
            budgeted,
        });
        timings.other_ms = lap.take();
        timings
    }

    /// The world-level preparations of a build in parts, over `view` and for the entities of
    /// `uploads`: the models, the decals' images, the sheets' images and the road surfaces it
    /// shows, the plan of its far levels, the ground and the terrain's layers. As a whole
    /// build's ([`WorldRenderer::rebuild`]), with what the uploads cost.
    fn prepare_parts<'a>(
        &mut self,
        source: &World,
        view: &World,
        uploads: &World,
        heights: Option<&'a HeightField>,
        problems: &mut Vec<String>,
    ) -> Prepared<'a> {
        let decals_before: BTreeSet<String> = self.decal_images.keys().cloned().collect();
        let sheets_before: BTreeSet<String> = self.sheet_images.keys().cloned().collect();
        let surfaces_before: BTreeSet<crate::roads::RoadSurface> =
            self.surfaces.keys().cloned().collect();
        let mut assets = 0_u64;
        let mut lap = Lap::start();
        let mut timings = BuildTimings::default();
        let mut hidden_problems = std::mem::take(&mut self.problems_ahead);
        hidden_problems.extend(upload_missing(
            &mut self.renderer,
            uploads,
            &self.held_separable,
            &mut self.models,
            &self.asset_files,
            &mut self.model_uploads,
            &mut self.model_textures,
            &mut self.reserved_meshes,
            &mut assets,
            &mut self.models_ahead,
            &mut self.images_ahead,
            &mut self.variants_ahead,
        ));
        timings.models_ms = lap.take();
        let build = self.rebuilds.saturating_add(1);
        let mut notes = Vec::new();
        self.coarsest.begin_build();
        // The farthest levels the plan will ask for, made in one go ([`plant_files`]): the
        // middle ones are made as their cells come in.
        self.plant_files.prepare(
            view,
            false,
            &mut self.coarsest,
            &mut self.plant_meshes,
            self.far_cache.folder(),
        );
        timings.plants_ms = lap.take();
        let plan = HlodPlan::of(
            view,
            &self.models,
            self.assets_revision,
            &mut self.coarsest,
            &mut notes,
        );
        self.hlod_notes = notes;
        upload_decals(
            &mut self.renderer,
            uploads,
            &mut self.decal_images,
            &self.asset_files,
            &mut self.images_ahead,
        );
        upload_sheet_images(
            &mut self.renderer,
            uploads,
            &mut self.sheet_images,
            &self.asset_files,
            &mut self.images_ahead,
        );
        timings.plan_ms = lap.take();
        let field: Option<Cow<'a, HeightField>> = match (heights, &source.terrain) {
            (Some(h), _) => Some(Cow::Borrowed(h)),
            (None, Some(_)) => match source.build_ground().map(|g| g.map(|g| (*g.field).clone())) {
                Ok(Some(h)) => Some(Cow::Owned(h)),
                Ok(None) => None,
                Err(e) => {
                    problems.push(format!("The terrain is not drawn: {e}"));
                    None
                }
            },
            (None, None) => None,
        };
        let layers = source
            .terrain
            .as_ref()
            .map(|t| t.layers.clone())
            .unwrap_or_default();
        if layers != self.layers || self.layers_stale {
            match set_terrain_layers(
                &mut self.renderer,
                &layers,
                &mut self.layer_details,
                &self.asset_files,
                &mut self.images_ahead,
            ) {
                Ok(()) => {
                    self.layers = layers.clone();
                    self.layers_stale = false;
                }
                Err(e) => problems.push(format!(
                    "The terrain's painted layers could not be set up: {e}."
                )),
            }
        }
        // A layer whose images could not be read is drawn in its flat colour: said by every
        // build, as a road's missing image is, until its file is handed over.
        for l in &layers {
            let Some(material) = &l.material else {
                continue;
            };
            if let Some(Err(failed)) = self.layer_details.get(&terrain_surface::images(material)) {
                problems.push(format!(
                    "The terrain layer `{}` is drawn in its flat colour: {}.",
                    l.name, failed.why
                ));
            }
        }
        upload_surfaces(
            &mut self.renderer,
            uploads,
            &mut self.surfaces,
            &self.asset_files,
            &mut self.images_ahead,
        );
        // What the images uploaded that were not resident before: a decal's, a sheet's and a
        // road surface's.
        let new_images =
            |r: &mut vc::Renderer,
             before: &BTreeSet<String>,
             now: &BTreeMap<String, Result<ResidentImage, FailedImage>>| {
                now.iter()
                    .filter(|(file, _)| !before.contains(*file))
                    .filter_map(|(_, image)| image.as_ref().ok())
                    .map(|image| r.texture_bytes(image.texture))
                    .fold(0_u64, u64::saturating_add)
            };
        assets = assets
            .saturating_add(new_images(
                &mut self.renderer,
                &decals_before,
                &self.decal_images,
            ))
            .saturating_add(new_images(
                &mut self.renderer,
                &sheets_before,
                &self.sheet_images,
            ));
        for (surface, made) in &self.surfaces {
            if surfaces_before.contains(surface) {
                continue;
            }
            if let Ok(made) = made {
                for texture in [&made.base, &made.normal, &made.orm].into_iter().flatten() {
                    assets = assets.saturating_add(self.renderer.texture_bytes(*texture));
                }
            }
        }
        problems.extend(hidden_problems);
        problems.append(&mut self.hlod_notes.clone());
        self.scene = scene_box(view, heights, &self.models);
        self.own_field = match (&field, heights) {
            (Some(Cow::Owned(built)), None) => Some(std::sync::Arc::new(built.clone())),
            _ => None,
        };
        timings.prepare_ms = lap.take();
        Prepared {
            build,
            plan,
            field,
            assets,
            timings,
        }
    }

    /// The terrain chunks of the resident cells: those no resident cell touches go; those an
    /// entering cell touches and none drew are made and uploaded, and the apron when the whole
    /// field is resident. Says how many bytes they uploaded, and what each entering cell
    /// brought: the chunks it was the first to touch, counted before they are made as a live
    /// frame counts them, for what the cell is told to hold ([`WorldRenderer::held`]).
    fn stream_chunks(
        &mut self,
        prepared: &Prepared<'_>,
        resident: &BTreeSet<StreamCell>,
        entering: &[StreamCell],
        problems: &mut Vec<String>,
    ) -> (u64, BTreeMap<StreamCell, u64>) {
        let Some(parts) = self.stream_parts.as_mut() else {
            return (0, BTreeMap::new());
        };
        let cell_m = parts.cell_m;
        let Some(field) = prepared.field.as_deref() else {
            return (0, BTreeMap::new());
        };
        parts.shape = Some(FieldShape::of(field));
        let touches = |min: [f64; 2], max: [f64; 2]| {
            // A cell is half-open ([`mesh::chunk_starts`]): its far edge, on a chunk's first
            // sample, does not keep that chunk.
            resident.iter().any(|cell| {
                let [[x0, z0], [x1, z1]] = cell_rect(*cell, cell_m);
                x0 < max[0] && min[0] < x1 && z0 < max[1] && min[1] < z1
            })
        };
        // The chunks nothing touches go.
        let gone: Vec<[usize; 2]> = parts
            .chunks
            .keys()
            .copied()
            .filter(|&[col, row]| {
                let [x0, z0, x1, z1] = chunk_box(field, col, row);
                !touches([x0, z0], [x1, z1])
            })
            .collect();
        for key in gone {
            if let Some(chunk) = parts.chunks.remove(&key) {
                self.renderer.remove_item(chunk.item);
                self.renderer.remove_mesh(chunk.mesh);
            }
        }
        // The chunks the entering cells touch and none drew, each the first cell to touch
        // it brought: its mesh and the instance of its item.
        let mut wanted: BTreeSet<[usize; 2]> = BTreeSet::new();
        let mut brought: BTreeMap<StreamCell, u64> = BTreeMap::new();
        for cell in entering {
            let [[x0, z0], [x1, z1]] = cell_rect(*cell, cell_m);
            for key in mesh::terrain_chunks_in(field, [x0, z0], [x1, z1]) {
                if !parts.chunks.contains_key(&key) && wanted.insert(key) {
                    let bytes = mesh::chunk_bytes_of(field.cols(), field.rows(), key[0], key[1])
                        .saturating_add(INSTANCE_BYTES);
                    let of_cell = brought.entry(*cell).or_insert(0);
                    *of_cell = of_cell.saturating_add(bytes);
                }
            }
        }
        let total = mesh::terrain_chunk_count(field);
        let whole = parts.chunks.len() + wanted.len() >= total;
        let had_apron = parts.apron.is_some();
        let mut built = Built::default();
        let mut made = Vec::new();
        let mut apron = None;
        {
            let mut scene = Scene {
                r: &mut self.renderer,
                built: &mut built,
                bodies: &BTreeMap::new(),
                problems,
                colors: &mut self.colour_materials,
                glows: &mut self.glow_materials,
                plants: &mut self.plant_species,
                coarsest: &mut self.coarsest,
                build: prepared.build,
                revision: self.assets_revision,
                cascades: self.cascades,
                cache: &mut self.far_cache,
                plant_meshes: &mut self.plant_meshes,
                uploads: &mut self.uploads,
                counts: &self.instance_lists,
            };
            for key in wanted {
                if let Some(chunk) = mesh::terrain_chunk_at(field, key[0], key[1])
                    && let Some(part) = scene.terrain_chunk(&chunk, self.terrain_material)
                {
                    made.push((key, part));
                }
            }
            if whole && !had_apron {
                let plane = border_mean(field);
                let edge = mesh::terrain_apron(field, plane);
                if !edge.mesh.positions.is_empty() {
                    apron = scene.terrain_chunk(&edge, self.terrain_material);
                }
            }
        }
        for (key, part) in made {
            parts.chunks.insert(key, part);
        }
        if apron.is_some() {
            parts.apron = apron;
        }
        self.stream_counts.chunks = parts.chunks.len();
        self.stream_counts.chunks_left_out = total.saturating_sub(parts.chunks.len());
        (built.uploaded, brought)
    }

    /// Builds again what is whole over the view: the entities that walk and what hangs on
    /// them, a vehicle that has wheels and whatever has a cable, with every look of theirs
    /// ([`standing_looks`]), the cables, the pictures, the roads and the far levels. Says how
    /// many bytes they uploaded, and how many milliseconds the far levels took.
    fn rebuild_whole(
        &mut self,
        prepared: &Prepared<'_>,
        common: &World,
        view: &World,
        problems: &mut Vec<String>,
    ) -> (u64, f64) {
        // The far levels' maps are kept (their cells are freed and made by the plan); the
        // tile maps of the build before are kept where all but the tiles is the same.
        let mut cells = std::mem::take(&mut self.built.hlod);
        self.take_levels_ahead(&mut cells);
        let mut blocks = std::mem::take(&mut self.built.horizon);
        let old_maps = std::mem::take(&mut self.built.tile_maps);
        self.clear_ruts();
        self.clear_tracks();
        free(&mut self.renderer, &mut self.built, &mut self.plant_meshes);
        self.posed.clear();
        self.part_poses.clear();
        self.loose_items.clear();
        self.built.plants_ms = 0.0;
        let mut built = 0_usize;
        let mut far_bytes = 0_u64;
        let mut lap = Lap::start();
        let natural = self.natural.clone();
        let (units, pond_material) = (self.units, self.pond_material);
        {
            let mut scene = Scene {
                r: &mut self.renderer,
                built: &mut self.built,
                bodies: &BTreeMap::new(),
                problems,
                colors: &mut self.colour_materials,
                glows: &mut self.glow_materials,
                plants: &mut self.plant_species,
                coarsest: &mut self.coarsest,
                build: prepared.build,
                revision: self.assets_revision,
                cascades: self.cascades,
                cache: &mut self.far_cache,
                plant_meshes: &mut self.plant_meshes,
                uploads: &mut self.uploads,
                counts: &self.instance_lists,
            };
            // A cable hangs between the entities its ends belong to, which stand in cells:
            // it is planned over the view, with them.
            if let Some(units) = self.units {
                scene.cables(view, units.tube);
            }
            if let Some(wheel) = self.wheel_meshes {
                scene.wheels(common, wheel);
            }
            // Every look of the entities that are whole over the view, as a cell's part draws
            // its entities': a vehicle's body, a decal, a lamp. An entity is one or the other
            // ([`whole_over_the_view`]), so nothing of it is drawn twice. The shapes of the
            // bodies the simulation moves are among them, each an instance that follows its
            // body ([`WorldRenderer::move_shapes`]).
            standing_looks(
                &mut scene,
                common,
                &prepared.plan,
                units,
                prepared.field.as_deref(),
                pond_material,
                &self.decal_images,
                &mut self.room_atlases,
                |scene| scene.models(common, &self.models, units, self.followed, &prepared.plan),
            );
            scene.characters(common);
            scene.sheets(view, &self.sheet_images, old_maps);
            if let Some(parts) = self.stream_parts.as_mut() {
                scene.roads_diffed(
                    view,
                    prepared.field.as_deref(),
                    natural.as_deref(),
                    &self.surfaces,
                    &self.decal_images,
                    &mut parts.roads,
                );
            }
            lap.take();
            scene.far_levels(
                &prepared.plan.cells,
                &mut cells,
                view,
                &self.models,
                &prepared.plan.models,
                &mut built,
                &mut far_bytes,
                false,
            );
            scene.far_levels(
                &prepared.plan.blocks,
                &mut blocks,
                view,
                &self.models,
                &prepared.plan.models,
                &mut built,
                &mut far_bytes,
                true,
            );
        }
        self.hlod_builds += built as u64;
        settle_blocks(
            &mut self.renderer,
            &self.instance_lists,
            &mut cells,
            &mut blocks,
        );
        let far_ms = lap.take();
        self.built.hlod = cells;
        self.built.horizon = blocks;
        self.find_carriers(common);
        // The meshes the roads uploaded are counted by the scene's own build, as any mesh's.
        (self.built.uploaded.saturating_add(far_bytes), far_ms)
    }

    /// The end of a change in parts: the cells that stand ask for what they show again, a
    /// colour, a glowing variant or a species nothing shows goes, the plant meshes nothing
    /// shows are removed, the ruts are laid on the ground of this change (the tracks were, by
    /// the caller, which knows the view), and the problems of every part are the scene's.
    pub(super) fn end_of_change(
        &mut self,
        heights: Option<&HeightField>,
        build: u64,
        problems: &mut Vec<String>,
    ) {
        if let Some(parts) = self.stream_parts.as_mut() {
            for part in parts.cells.values() {
                part.built.ask_again(
                    &mut self.renderer,
                    &mut self.colour_materials,
                    &mut self.plant_species,
                    problems,
                    build,
                );
            }
        }
        // A colour nothing shows any more, near or far: its material goes with this build.
        let stale: Vec<([u32; 3], vc::MaterialId)> = self
            .colour_materials
            .iter()
            .filter(|(_, material)| material.build != build)
            .map(|(color, material)| (*color, material.id))
            .collect();
        for (color, id) in stale {
            self.colour_materials.remove(&color);
            self.renderer.remove_material(id);
        }
        // A glowing variant no far level shows any more goes with this build too.
        let stale: Vec<GlowKey> = self
            .glow_materials
            .iter()
            .filter(|(_, material)| material.build != build)
            .map(|(key, _)| key.clone())
            .collect();
        for key in stale {
            if let Some(material) = self.glow_materials.remove(&key) {
                self.renderer.remove_material(material.id);
            }
        }
        // The ruts on the ground of this change.
        let own = self.own_field.clone();
        self.place_ruts(heights.or(own.as_deref()), problems);
        // A species nothing shows any more goes with this build too: its materials and its
        // textures.
        let stale: Vec<String> = self
            .plant_species
            .iter()
            .filter(|(_, species)| species.build != build)
            .map(|(name, _)| name.clone())
            .collect();
        for name in stale {
            if let Some(species) = self.plant_species.remove(&name) {
                for (_, id) in species.materials {
                    self.renderer.remove_material(id);
                }
                if let Some(t) = species.textures {
                    for id in [
                        Some(t.atlas),
                        t.atlas_normal,
                        Some(t.bark),
                        Some(t.bark_normal),
                    ]
                    .into_iter()
                    .flatten()
                    {
                        self.renderer.remove_texture(id);
                    }
                }
            }
        }
        self.coarsest.end_of_build();
        self.plant_meshes.settle(&mut self.renderer);
        if let Some(parts) = self.stream_parts.as_ref() {
            for part in parts.cells.values() {
                problems.extend(part.problems.iter().cloned());
            }
        }
        self.problems = problems.clone();
    }

    /// What `cell` would upload as it comes in, for a live frame's budget in bytes
    /// ([`Streamer::update_budgeted`]), counted before anything is: the terrain chunks it
    /// brings and none drew, the near meshes of its plants (generated and kept for the take),
    /// the walls of its prisms and the quads of its decals and glows. A model, an image, a
    /// room's atlas or a pond whose file is not read yet makes the cell
    /// [`CellCost::Unmeasured`]: it comes in only as a frame's first cell. `None` while the
    /// scene is not in parts (no view placed the cells yet, or streaming is off).
    pub fn streaming_cell_cost(
        &mut self,
        cell: gamecraft_project::cells::Cell,
    ) -> Option<CellCost> {
        self.stream_parts.as_ref()?;
        let Self {
            last_world,
            stream_parts,
            plant_meshes,
            models,
            decal_images,
            room_atlases,
            ..
        } = self;
        Some(cell_cost_of(
            last_world.as_ref(),
            stream_parts.as_ref(),
            plant_meshes,
            models,
            decal_images,
            room_atlases,
            cell,
        ))
    }
}

/// [`WorldRenderer::streaming_cell_cost`] over the fields of the renderer it needs, for a
/// frame that holds the streamer ([`WorldRenderer::stream_at`]).
#[allow(clippy::too_many_arguments)]
pub(super) fn cell_cost_of(
    last_world: Option<&World>,
    stream_parts: Option<&StreamParts>,
    plant_meshes: &mut PlantMeshes,
    models: &BTreeMap<String, Result<ResidentModel, FailedModel>>,
    decal_images: &BTreeMap<String, Result<ResidentImage, FailedImage>>,
    rooms: &RoomAtlases,
    cell: StreamCell,
) -> CellCost {
    let (Some(source), Some(parts)) = (last_world, stream_parts) else {
        return CellCost::Unmeasured;
    };
    let mut bytes = 0_u64;
    // The chunks the cell brings.
    if let Some(shape) = parts.shape {
        let [[x0, z0], [x1, z1]] = cell_rect(cell, parts.cell_m);
        for key in mesh::chunk_starts(
            shape.cols,
            shape.rows,
            shape.cell_m,
            shape.min,
            [x0, z0],
            [x1, z1],
        ) {
            if !parts.chunks.contains_key(&key) {
                // The chunk's mesh, and the instance of its item.
                bytes = bytes
                    .saturating_add(mesh::chunk_bytes_of(shape.cols, shape.rows, key[0], key[1]))
                    .saturating_add(INSTANCE_BYTES);
            }
        }
    }
    let moved = moved_by_the_simulation(source);
    for &id in parts.index.of_cell(cell) {
        let Some(e) = source.entity(id) else {
            continue;
        };
        match entity_cost(e, &moved, models, decal_images, rooms, plant_meshes) {
            EntityCost::Bytes(part) => bytes = bytes.saturating_add(part),
            EntityCost::Unknown => return CellCost::Unmeasured,
        }
    }
    CellCost::Bytes(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_project::streaming::{DEFAULT_BUDGET_BYTES, StreamingSettings};
    use gamecraft_world::{Cable, Character, Component, EntityDraft, Glow, Shape, ShapeKind};

    fn box_of(color: [f32; 3]) -> Component {
        Component::Shape(Shape {
            visible: true,
            kind: ShapeKind::Box,
            size: [1.0; 3],
            color,
            solid: true,
            ..Shape::default()
        })
    }

    /// A yard without a GPU: a cube and a far post that stand in their cells, and what is
    /// whole over the view: a car with wheels and a box for its body, a walking character with
    /// a lamp, and a post that has a cable to the far post.
    fn yard() -> World {
        let mut world = World::new("split", 9);
        let mut add = |name: &str, at: [f64; 3], components: Vec<Component>| {
            world
                .add_entity(EntityDraft {
                    name: name.into(),
                    position: at,
                    components,
                    ..EntityDraft::default()
                })
                .unwrap()
        };
        add("Cube", [40.0, 0.0, 40.0], vec![box_of([0.9, 0.1, 0.1])]);
        add(
            "Car",
            [48.0, 0.65, 48.0],
            vec![
                box_of([0.05, 0.1, 0.6]),
                serde_json::from_value(serde_json::json!({"type": "body"})).unwrap(),
                serde_json::from_value(serde_json::json!({
                    "type": "vehicle",
                    "wheels": [{"position": [1.0, 0.0, -1.0]}, {"position": [-1.0, 0.0, 1.0]}]
                }))
                .unwrap(),
            ],
        );
        add(
            "Walker",
            [50.0, 0.0, 52.0],
            vec![
                Component::Character(Character::default()),
                Component::Glow(Glow::default()),
            ],
        );
        let far = add("Far post", [66.0, 0.0, 48.0], vec![box_of([0.9, 0.9, 0.1])]);
        add(
            "Post",
            [60.0, 0.0, 48.0],
            vec![
                box_of([0.9, 0.9, 0.1]),
                Component::Cable(Cable {
                    from_entity: None,
                    from: [0.0, 1.0, 0.0],
                    to_entity: Some(far),
                    to: [0.0, 1.0, 0.0],
                    sag_m: 0.2,
                    radius_m: 0.02,
                    color: [0.05, 0.05, 0.05],
                }),
            ],
        );
        world
    }

    /// Every entity of the view is whole over it or its cell's: never both, so nothing is drawn
    /// twice, and never neither, so nothing is left out between the parts. What is whole is the
    /// car (a vehicle with wheels, its body with it), the walker (her lamp with her) and the
    /// post with its cable (its box with it); the cube and the far post are their cells'.
    #[test]
    fn an_entity_is_whole_over_the_view_or_its_cells_never_both_and_never_neither() {
        let world = yard();
        let cell_m = 16.0;
        let settings = StreamingSettings {
            radius_m: 24.0,
            band_m: 0.0,
            cells_per_frame: 4,
            budget_bytes: DEFAULT_BUDGET_BYTES,
            cell_m,
            memory_bytes: None,
            frustum_far_m: None,
        };
        let mut streamer = Streamer::new(settings).unwrap();
        streamer.update([54.0, 1.6, 41.0], None);
        let view = crate::streaming_view::StreamView::make(&world, &streamer, [None, None]);
        let v = view.view();
        assert_eq!(
            v.entity_count(),
            5,
            "every entity stands in a resident cell"
        );

        let moved = moved_by_the_simulation(v);
        let mut whole: Vec<EntityId> = Vec::new();
        let mut cells: BTreeMap<StreamCell, Vec<EntityId>> = BTreeMap::new();
        for e in v.entities() {
            if whole_over_the_view(e, &moved) {
                whole.push(e.id);
            } else {
                cells.entry(cell_of(e, cell_m)).or_default().push(e.id);
            }
        }
        // The filter a cell's part is built with ([`WorldRenderer::build_parts`]).
        let of_a_cell: Vec<EntityId> = v
            .entities()
            .filter(|e| !whole_over_the_view(e, &moved))
            .map(|e| e.id)
            .collect();
        assert!(
            whole.iter().all(|id| !of_a_cell.contains(id)),
            "nothing is whole over the view and of a cell both"
        );
        assert_eq!(
            whole.len() + of_a_cell.len(),
            v.entity_count(),
            "nothing is left out between them"
        );
        let name = |id: EntityId| v.entity(id).map_or(String::new(), |e| e.name.clone());
        let mut whole_names: Vec<String> = whole.iter().map(|&id| name(id)).collect();
        whole_names.sort();
        assert_eq!(whole_names, ["Car", "Post", "Walker"]);
        assert_eq!(
            cells
                .values()
                .map(|ids| ids.iter().map(|&id| name(id)).collect::<Vec<_>>())
                .collect::<Vec<_>>(),
            [["Cube"], ["Far post"]],
            "the cube in its cell, the far post in its"
        );
        for cell in cells.keys() {
            assert!(streamer.resident().contains(cell), "{cell:?} is resident");
        }
    }
}
