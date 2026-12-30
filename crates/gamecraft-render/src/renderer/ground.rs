//! The ground of the scene redrawn per chunk (`docs/design/soil.md`, *In a running world*),
//! since 2026-12-20. A change of the moved ground alone (`World::soil`, the world's `soils`)
//! does not build the scene again: the terrain chunks over the samples that changed, with the
//! one ring of samples round them whose positions, normals and weights read them, have their
//! data replaced where they stand ([`vc::Renderer::replace_terrain_chunk`]); so have the
//! chunks of the roads over them ([`vc::Renderer::replace_mesh`]); the apron when the change
//! reaches the terrain's border; and what follows from the field as a whole is set again (the
//! endless ground's height, the scene's box, the ruts). The items stay as they were, so the
//! picture is a whole build's to the pixel.
//!
//! A prism with its walls down to the ground reads the ground under its corners, so the items
//! that hold the prisms on the ground near the change have their meshes made again from the
//! entities they merged ([`Built::prisms`]), and replaced where they stand; the prisms that
//! kept their ground keep their meshes.
//!
//! - [`DirtyGround`] says which chunks a change touched: those over the samples that differ
//!   between the two layers, or over every moved sample when the `soils` table changed (what a
//!   moved sample wears follows from it), and the ring; and which prisms on the ground it came
//!   near ([`prisms_on_ground`]).
//! - [`GroundDrawn`] is what the last whole build drew for the ground, by chunk: the meshes.
//! - [`WorldRenderer::rebuild_ground`] replaces the chunks of the whole world's scene;
//!   [`WorldRenderer::restream_ground`] those the resident cells keep, in parts.
//!
//! Anything else that stands on the changed ground makes the change build the scene whole, as
//! any change did before; so does a mesh that cannot be replaced where it stands. Both are
//! counted as whole builds.

use super::stream_parts::RoadKey;
use super::*;
use crate::roads::{MarkingChunk, RoadChunk, WallChunk};
use gamecraft_world::{ShapeKind, SoilLayer};

/// How many cells a terrain chunk counts along a side ([`mesh::TERRAIN_CHUNK_CELLS`]).
const CHUNK: usize = mesh::TERRAIN_CHUNK_CELLS;

/// The chunks of the renderer's grid that a change of the moved ground touched.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct DirtyGround {
    /// The chunks over the changed samples and the ring round them, each by the sample it
    /// starts at.
    pub(super) chunks: BTreeSet<[usize; 2]>,
    /// The box `[x0, z0, x1, z1]` of the changed samples on the ground plane, one cell larger
    /// on every side.
    pub(super) area: [f64; 4],
    /// Whether a touched chunk is on the terrain's border: the apron follows those samples.
    pub(super) border: bool,
    /// The prisms with their walls on the ground whose footprint meets the change
    /// ([`prisms_on_ground`]), in id order: the items that hold them have their meshes made
    /// again over the new ground.
    pub(super) prisms: Vec<EntityId>,
}

impl DirtyGround {
    /// The chunks the change from `before` to `world` touched: `None` unless the terrain's
    /// recipe is the same and the soil layer or the soils table differ. A sample on the
    /// border of two chunks is drawn by both, and the normal of a chunk's last sample reads
    /// the first of the next: the chunks of every vertex within one sample of a changed one.
    pub(super) fn of(before: &World, world: &World, field: &HeightField) -> Option<DirtyGround> {
        if before.terrain != world.terrain {
            return None;
        }
        let empty = SoilLayer::default();
        let now = world.soil.as_ref().unwrap_or(&empty);
        let was = before.soil.as_ref().unwrap_or(&empty);
        let samples: Vec<[u32; 2]> = if before.soils != world.soils {
            now.iter().chain(was.iter()).map(|s| s.at).collect()
        } else if before.soil != world.soil {
            now.changed_samples(was).collect()
        } else {
            return None;
        };
        if samples.is_empty() {
            return None;
        }
        let cell = field.cell_m();
        let [mx, mz] = field.min();
        let (last_col, last_row) = (field.cols().checked_sub(1)?, field.rows().checked_sub(1)?);
        let (last_chunk_col, last_chunk_row) = (last_chunk(last_col), last_chunk(last_row));
        let mut dirty = DirtyGround {
            chunks: BTreeSet::new(),
            area: [0.0; 4],
            border: false,
            prisms: Vec::new(),
        };
        let mut area: Option<[f64; 4]> = None;
        let (mut cols, mut rows) = (Vec::new(), Vec::new());
        for [c, r] in samples {
            let (c, r) = (c as usize, r as usize);
            if c > last_col || r > last_row {
                continue;
            }
            let (x, z) = (mx + c as f64 * cell, mz + r as f64 * cell);
            area = Some(match area {
                None => [x, z, x, z],
                Some([x0, z0, x1, z1]) => [x0.min(x), z0.min(z), x1.max(x), z1.max(z)],
            });
            for vc in [c.saturating_sub(1), c, (c + 1).min(last_col)] {
                for vr in [r.saturating_sub(1), r, (r + 1).min(last_row)] {
                    chunks_of(vc, &mut cols);
                    chunks_of(vr, &mut rows);
                    for &cc in &cols {
                        for &rr in &rows {
                            if dirty.chunks.insert([cc, rr])
                                && (cc == 0
                                    || rr == 0
                                    || cc == last_chunk_col
                                    || rr == last_chunk_row)
                            {
                                dirty.border = true;
                            }
                        }
                    }
                }
            }
        }
        let [x0, z0, x1, z1] = area?;
        dirty.area = [x0 - cell, z0 - cell, x1 + cell, z1 + cell];
        dirty.prisms = prisms_on_ground(world, dirty.area);
        Some(dirty)
    }

    /// Whether the chunk `[col, row]` is among the touched ones.
    pub(super) fn has(&self, chunk: [usize; 2]) -> bool {
        self.chunks.contains(&chunk)
    }
}

/// The sample the last chunk along an axis starts at, whose cells run to the last sample `last`.
fn last_chunk(last: usize) -> usize {
    (last / CHUNK) * CHUNK
}

/// The chunks that draw the sample `v` of an axis, by the sample each starts at: the one whose
/// cells hold it, and the one before when it is the sample they share.
fn chunks_of(v: usize, out: &mut Vec<usize>) {
    out.clear();
    out.push((v / CHUNK) * CHUNK);
    if v.is_multiple_of(CHUNK) && v > 0 {
        out.push(v - CHUNK);
    }
}

/// The prisms of `world` that stand on the ground in or near `area`, in id order: their walls
/// go down to the ground under their corners, which the change may have moved, so their meshes
/// are not what they were. The box is the box of the changed samples a cell larger on every
/// side ([`DirtyGround::area`]): a corner reads the ground of the four samples round it, so a
/// corner outside it reads no changed sample and its wall is as it was. A prism on a flat base
/// reads no ground.
pub(super) fn prisms_on_ground(world: &World, area: [f64; 4]) -> Vec<EntityId> {
    world
        .entities()
        .filter(|e| prism_meets(e, area))
        .map(|e| e.id)
        .collect()
}

/// Whether the prism `e` draws stands on the ground and the box round its footprint meets
/// `area`: its rings reach `reach` from its origin in its own frame, over any turn, so the box
/// of that half-width round its position holds the footprint whole.
fn prism_meets(e: &Entity, area: [f64; 4]) -> bool {
    let Some(shape) = e.visible_shape() else {
        return false;
    };
    if shape.kind != ShapeKind::Prism || shape.base.is_flat() {
        return false;
    }
    let [x0, z0, x1, z1] = area;
    // The rings in the entity's frame: how far they reach from its origin, over any turn.
    let mut reach = 0.0_f64;
    for ring in shape.prism_rings(e.scale) {
        for &[x, z] in &ring {
            reach = reach.max(x.abs()).max(z.abs());
        }
    }
    let [px, _, pz] = e.position;
    px + reach >= x0 && px - reach <= x1 && pz + reach >= z0 && pz - reach <= z1
}

/// The mesh of the prisms of `entities` as the item that holds them drew it: merged in world
/// coordinates in that order over `ground` ([`merge_prism`]), as a whole build merges them
/// ([`Scene::prisms`]). `None` when an entity is gone, draws no prism now or its walls could
/// not be made: the scene is built whole then.
pub(super) fn prism_group_mesh(
    world: &World,
    entities: &[EntityId],
    ground: &HeightField,
) -> Option<MeshData> {
    let mut merged = hlod::Merged::default();
    for &id in entities {
        let e = world.entity(id)?;
        merge_prism(&mut merged, e, Some(ground))?;
    }
    Some(MeshData {
        positions: merged.positions,
        normals: merged.normals,
        indices: merged.indices,
        uvs: None,
    })
}

/// What the last whole build drew for the ground, by chunk: the meshes, whose items stand. A
/// chunk's data is replaced where it stands ([`WorldRenderer::rebuild_ground`]).
#[derive(Default)]
pub(super) struct GroundDrawn {
    /// The terrain chunks by the sample they start at.
    pub(super) chunks: BTreeMap<[usize; 2], vc::MeshId>,
    /// The apron that eases the terrain's border down to the endless ground.
    pub(super) apron: Option<vc::MeshId>,
    /// The chunks of the roads, their walls and their markings.
    pub(super) roads: BTreeMap<RoadKey, vc::MeshId>,
}

impl RoadKey {
    /// The terrain chunk the key's mesh lies in, by the sample it starts at: the roads name a
    /// chunk by its count along x and z, the terrain chunks by their first sample.
    pub(super) fn chunk_start(&self) -> [usize; 2] {
        let [cx, cz] = match self {
            RoadKey::Road { chunk, .. }
            | RoadKey::Wall { chunk, .. }
            | RoadKey::Marking { chunk, .. } => *chunk,
        };
        [cx.saturating_mul(CHUNK), cz.saturating_mul(CHUNK)]
    }

    pub(super) fn of_road(chunk: &RoadChunk) -> RoadKey {
        RoadKey::Road {
            look: chunk.look.clone(),
            ruts: chunk.ruts,
            chunk: chunk.chunk,
        }
    }

    pub(super) fn of_wall(chunk: &WallChunk) -> RoadKey {
        RoadKey::Wall {
            look: chunk.look.clone(),
            chunk: chunk.chunk,
        }
    }

    pub(super) fn of_marking(chunk: &MarkingChunk) -> RoadKey {
        RoadKey::Marking {
            look: chunk.look.clone(),
            chunk: chunk.chunk,
        }
    }
}

/// The mesh of a [`MeshData`] as the renderer takes it ([`upload_mesh`]).
pub(super) fn vc_mesh(m: &MeshData) -> vc::Mesh<'_> {
    vc::Mesh {
        positions: &m.positions,
        normals: &m.normals,
        indices: &m.indices,
        face_ids: None,
        uvs: m.uvs.as_deref(),
        wind: None,
        skin: None,
        tangents: None,
    }
}

/// The terrain chunk as the renderer takes it ([`Scene::terrain_chunk`]).
fn vc_chunk(chunk: &mesh::TerrainChunkMesh) -> vc::TerrainChunk<'_> {
    vc::TerrainChunk {
        positions: &chunk.mesh.positions,
        normals: &chunk.mesh.normals,
        indices: &chunk.mesh.indices,
        weights: &chunk.weights,
    }
}

impl WorldRenderer {
    /// The chunks a change from `before` to `source` touched, when the moved ground is all
    /// that changed the scene ([`DirtyGround::of`]): the terrain's recipe, the field's shape,
    /// the sheets and the assets as the key has them, no entity that stands changed what it
    /// draws (`standing`: the change list of the mounted world; `None` when there is none).
    /// `None` otherwise: the scene is built whole. The prisms on the ground near the change
    /// are the set's ([`DirtyGround::prisms`]): their items' meshes are made again.
    pub(super) fn ground_change(
        &self,
        source: &World,
        before: Option<&World>,
        heights: Option<&HeightField>,
        stale: bool,
        standing: Option<&[EntityId]>,
    ) -> Option<DirtyGround> {
        if stale {
            return None;
        }
        let (Some(key), Some(before), Some(standing)) = (self.synced.as_ref(), before, standing)
        else {
            return None;
        };
        if !key.same_scene_inputs(source, heights, self.assets_revision)
            || Self::standing_changed(source, Some(before), standing)
        {
            return None;
        }
        let field = heights.or(self.own_field.as_deref())?;
        DirtyGround::of(before, source, field)
    }

    /// [`Self::rebuild_ground`] for the whole world's scene. Whether the chunks were replaced
    /// where they stand; false when the scene was built whole instead.
    pub(super) fn rebuild_ground(
        &mut self,
        world: &World,
        heights: Option<&HeightField>,
        dirty: &DirtyGround,
    ) -> bool {
        let _timer = picture_log::scope("ground", None);
        match self.replace_ground(world, heights, dirty) {
            Ok(()) => true,
            Err(()) => {
                self.rebuild(world, heights);
                false
            }
        }
    }

    /// Makes the heaps again of the entities among `changed` whose load is not what it was in
    /// `before`: a bucket fills in the tick its ground goes, and a change of the ground alone
    /// builds nothing else. Only a body the simulation moves comes here (a load that changes
    /// on what stands builds the scene), so its heap is of the build that is whole over the
    /// view.
    pub(super) fn reheap(&mut self, world: &World, before: &World, changed: &[EntityId]) {
        let load_of = |world: &World, id: EntityId| world.entity(id).and_then(drawn_load);
        let again: BTreeSet<EntityId> = changed
            .iter()
            .copied()
            .filter(|&id| load_of(before, id) != load_of(world, id))
            .collect();
        if again.is_empty() {
            return;
        }
        let (gone, kept): (Vec<Heap>, Vec<Heap>) = std::mem::take(&mut self.built.loads)
            .into_iter()
            .partition(|heap| again.contains(&heap.carrier));
        self.built.loads = kept;
        for heap in gone {
            self.renderer.remove_item(heap.item);
            self.renderer.remove_mesh(heap.mesh);
            self.renderer.remove_material(heap.material);
            self.built.items.retain(|id| *id != heap.item);
            self.built.meshes.retain(|id| *id != heap.mesh);
            self.built.materials.retain(|id| *id != heap.material);
        }
        let carriers = world.view_keeping(&mut |e| again.contains(&e.id));
        let mut problems = Vec::new();
        let mut scene = Scene {
            r: &mut self.renderer,
            built: &mut self.built,
            bodies: &BTreeMap::new(),
            problems: &mut problems,
            colors: &mut self.colour_materials,
            glows: &mut self.glow_materials,
            plants: &mut self.plant_species,
            coarsest: &mut self.coarsest,
            // The number of the last build: what it made still shows.
            build: self.rebuilds,
            revision: self.assets_revision,
            cascades: self.cascades,
            cache: &mut self.far_cache,
            plant_meshes: &mut self.plant_meshes,
            uploads: &mut self.uploads,
            counts: &self.instance_lists,
        };
        scene.loads(&carriers);
        for problem in problems {
            if !self.problems.contains(&problem) {
                self.problems.push(problem);
            }
        }
    }

    /// Replaces the ground of the scene over `dirty` ([`DirtyGround`]): the terrain chunks,
    /// the apron when the change reached the border, the chunks of the roads over them, and
    /// what follows from the field as a whole. `Err` when a mesh could not be replaced where
    /// it stands or the plan of the roads has a chunk the scene has not, or lacks one it has:
    /// the scene is built whole then.
    fn replace_ground(
        &mut self,
        world: &World,
        heights: Option<&HeightField>,
        dirty: &DirtyGround,
    ) -> Result<(), ()> {
        // The ground as a whole build draws it: the host's field, else built here.
        let field: Option<Cow<'_, HeightField>> = match (heights, &world.terrain) {
            (Some(h), _) => Some(Cow::Borrowed(h)),
            (None, Some(_)) => match world.build_ground().map(|g| g.map(|g| (*g.field).clone())) {
                Ok(Some(h)) => Some(Cow::Owned(h)),
                Ok(None) => None,
                Err(_) => None,
            },
            (None, None) => None,
        };
        let Some(h) = field.as_deref() else {
            return Err(());
        };
        let plane = border_mean(h);
        let natural = self.natural.clone();
        let build = self.rebuilds;
        let mut problems = Vec::new();
        {
            let Self {
                renderer,
                built,
                colour_materials,
                glow_materials,
                plant_species,
                coarsest,
                assets_revision,
                cascades,
                far_cache,
                plant_meshes,
                uploads,
                instance_lists,
                ground_drawn,
                terrain_material,
                ..
            } = self;
            let mut scene = Scene {
                r: renderer,
                built,
                bodies: &BTreeMap::new(),
                problems: &mut problems,
                colors: colour_materials,
                glows: glow_materials,
                plants: plant_species,
                coarsest,
                build,
                revision: *assets_revision,
                cascades: *cascades,
                cache: far_cache,
                plant_meshes,
                uploads,
                counts: instance_lists,
            };
            // The terrain chunks, each replaced where it stands; one the scene has not is
            // added, as a whole build adds it.
            for &key in &dirty.chunks {
                let Some(chunk) = mesh::terrain_chunk_at(h, key[0], key[1]) else {
                    continue;
                };
                match ground_drawn.chunks.get(&key).copied() {
                    Some(mesh) => {
                        if scene
                            .r
                            .replace_terrain_chunk(mesh, &vc_chunk(&chunk))
                            .is_err()
                        {
                            return Err(());
                        }
                        let bytes =
                            mesh::terrain_chunk_bytes(&chunk).saturating_add(INSTANCE_BYTES);
                        scene.uploads.chunks = scene.uploads.chunks.saturating_add(1);
                        scene.uploads.triangles = scene
                            .uploads
                            .triangles
                            .saturating_add(chunk.mesh.triangle_count() as u64);
                        scene.built.uploaded = scene.built.uploaded.saturating_add(bytes);
                    }
                    None => {
                        let added = scene.terrain_chunk(&chunk, *terrain_material);
                        if let Some(part) = added {
                            ground_drawn.chunks.insert(key, part.mesh);
                        }
                    }
                }
            }
            // The apron: replaced when the change reached the border and there is one; a
            // change that makes it come or go builds the scene whole.
            if dirty.border {
                let edge = mesh::terrain_apron(h, plane);
                let any = !edge.mesh.positions.is_empty();
                match (ground_drawn.apron, any) {
                    (Some(mesh), true) => {
                        if scene
                            .r
                            .replace_terrain_chunk(mesh, &vc_chunk(&edge))
                            .is_err()
                        {
                            return Err(());
                        }
                        let bytes = mesh::terrain_chunk_bytes(&edge).saturating_add(INSTANCE_BYTES);
                        scene.uploads.chunks = scene.uploads.chunks.saturating_add(1);
                        scene.uploads.triangles = scene
                            .uploads
                            .triangles
                            .saturating_add(edge.mesh.triangle_count() as u64);
                        scene.built.uploaded = scene.built.uploaded.saturating_add(bytes);
                    }
                    (None, false) => {}
                    _ => return Err(()),
                }
            }
            // The roads over the touched chunks.
            let built = crate::roads::road_meshes_over(world, Some(h), natural.as_deref());
            let mut plan: BTreeMap<RoadKey, &MeshData> = BTreeMap::new();
            for chunk in &built.walls {
                plan.insert(RoadKey::of_wall(chunk), &chunk.mesh);
            }
            for chunk in &built.chunks {
                plan.insert(RoadKey::of_road(chunk), &chunk.mesh);
            }
            for chunk in &built.markings {
                plan.insert(RoadKey::of_marking(chunk), &chunk.mesh);
            }
            for key in ground_drawn.roads.keys() {
                if dirty.has(key.chunk_start()) && !plan.contains_key(key) {
                    return Err(());
                }
            }
            for (key, data) in &plan {
                if !dirty.has(key.chunk_start()) {
                    continue;
                }
                let Some(&mesh) = ground_drawn.roads.get(key) else {
                    return Err(());
                };
                if scene.r.replace_mesh(mesh, &vc_mesh(data)).is_err() {
                    return Err(());
                }
                scene.built.uploaded = scene.built.uploaded.saturating_add(mesh::mesh_bytes(data));
                scene.uploads.triangles = scene
                    .uploads
                    .triangles
                    .saturating_add(data.triangle_count() as u64);
            }
            // The prisms whose walls stand on the ground over the change: the mesh of every
            // item that holds one is made again from the entities it merged, over the new
            // ground, and replaced where it stands. An item whose prisms all kept their
            // ground keeps its mesh.
            let again: Vec<(vc::MeshId, Vec<EntityId>)> = scene
                .built
                .prisms
                .iter()
                .filter(|group| group.entities.iter().any(|id| dirty.prisms.contains(id)))
                .map(|group| (group.mesh, group.entities.clone()))
                .collect();
            for (mesh, entities) in again {
                let Some(data) = prism_group_mesh(world, &entities, h) else {
                    return Err(());
                };
                if scene.r.replace_mesh(mesh, &vc_mesh(&data)).is_err() {
                    return Err(());
                }
                scene.built.uploaded = scene.built.uploaded.saturating_add(mesh::mesh_bytes(&data));
                scene.uploads.triangles = scene
                    .uploads
                    .triangles
                    .saturating_add(data.triangle_count() as u64);
            }
        }
        // What follows from the field as a whole, as a whole build sets it.
        self.renderer.set_ground(Some(vc::Ground {
            height: plane as f32,
            color: ground_color(&self.layers),
            ..Default::default()
        }));
        self.ground = Some(plane);
        self.scene = scene_box(world, heights, &self.models);
        self.own_field = match &field {
            Some(Cow::Owned(built)) if heights.is_none() => Some(Arc::new(built.clone())),
            _ => None,
        };
        // The ruts and the tracks on the ground of this change.
        self.clear_ruts();
        let own = self.own_field.clone();
        let field = heights.or(own.as_deref());
        self.place_ruts(field, &mut problems);
        self.place_tracks(world, field, &mut problems);
        for problem in problems {
            if !self.problems.contains(&problem) {
                self.problems.push(problem);
            }
        }
        Ok(())
    }
}

impl WorldRenderer {
    /// [`Self::rebuild_ground`] for the scene in parts (`renderer/stream_parts.rs`): the
    /// terrain chunks the resident cells keep over `dirty` have their data replaced where they
    /// stand, so have the chunks of the roads the view keeps over them, and the apron when it
    /// is drawn and the change reached the border; what is whole over the view stands, as do
    /// the cells' parts, but for the meshes of the prisms on the ground over the change, the
    /// whole's as the cells' ([`Self::ground_change`]). Whether that was done; false when the
    /// parts were built whole instead.
    pub(super) fn restream_ground(
        &mut self,
        source: &World,
        view: &World,
        heights: Option<&HeightField>,
        dirty: &DirtyGround,
    ) -> bool {
        let _timer = picture_log::scope("ground", None);
        if !self.replace_parts_of_ground(source, view, heights, dirty) {
            self.rebuild_parts(source, view, heights);
            return false;
        }
        true
    }

    /// [`Self::restream_ground`] without its fallback; false when the parts are to be built
    /// whole.
    fn replace_parts_of_ground(
        &mut self,
        source: &World,
        view: &World,
        heights: Option<&HeightField>,
        dirty: &DirtyGround,
    ) -> bool {
        let field: Option<Cow<'_, HeightField>> = match (heights, &source.terrain) {
            (Some(h), _) => Some(Cow::Borrowed(h)),
            (None, Some(_)) => match source.build_ground().map(|g| g.map(|g| (*g.field).clone())) {
                Ok(Some(h)) => Some(Cow::Owned(h)),
                Ok(None) => None,
                Err(_) => None,
            },
            (None, None) => None,
        };
        let Some(h) = field.as_deref() else {
            return false;
        };
        let plane = border_mean(h);
        let natural = self.natural.clone();
        // The prisms of what is whole over the view whose walls stand on the ground over the
        // change: made again below, as the cells' are.
        let whole_again: Vec<(vc::MeshId, Vec<EntityId>)> = self
            .built
            .prisms
            .iter()
            .filter(|group| group.entities.iter().any(|id| dirty.prisms.contains(id)))
            .map(|group| (group.mesh, group.entities.clone()))
            .collect();
        // The number of the last change: what it made still shows, so nothing of it is stale.
        let build = self.rebuilds;
        let budgeted = self.stream_budgeted;
        let mut problems = Vec::new();
        let (mut chunks_bytes, mut scene_bytes) = (0_u64, 0_u64);
        {
            let mut scratch = Built::default();
            let Self {
                renderer,
                colour_materials,
                glow_materials,
                plant_species,
                coarsest,
                assets_revision,
                cascades,
                far_cache,
                plant_meshes,
                uploads,
                instance_lists,
                stream_parts,
                ..
            } = self;
            let mut scene = Scene {
                r: renderer,
                built: &mut scratch,
                bodies: &BTreeMap::new(),
                problems: &mut problems,
                colors: colour_materials,
                glows: glow_materials,
                plants: plant_species,
                coarsest,
                build,
                revision: *assets_revision,
                cascades: *cascades,
                cache: far_cache,
                plant_meshes,
                uploads,
                counts: instance_lists,
            };
            let Some(parts) = stream_parts.as_mut() else {
                return false;
            };
            // The terrain chunks the resident cells keep.
            let kept: Vec<([usize; 2], vc::MeshId)> = parts
                .chunks
                .iter()
                .filter(|(key, _)| dirty.has(**key))
                .map(|(key, part)| (*key, part.mesh))
                .collect();
            for (key, mesh) in kept {
                let Some(chunk) = mesh::terrain_chunk_at(h, key[0], key[1]) else {
                    return false;
                };
                if scene
                    .r
                    .replace_terrain_chunk(mesh, &vc_chunk(&chunk))
                    .is_err()
                {
                    return false;
                }
                chunks_bytes = count_chunk(&mut scene, &chunk, chunks_bytes);
            }
            // The apron, when the whole field is resident.
            if dirty.border
                && let Some(apron) = parts.apron.as_ref()
            {
                let edge = mesh::terrain_apron(h, plane);
                if scene
                    .r
                    .replace_terrain_chunk(apron.mesh, &vc_chunk(&edge))
                    .is_err()
                {
                    return false;
                }
                chunks_bytes = count_chunk(&mut scene, &edge, chunks_bytes);
            }
            // The chunks of the roads over the touched chunks: planned over the view, as
            // [`Scene::roads_diffed`] plans them.
            let built = crate::roads::road_meshes_over(view, Some(h), natural.as_deref());
            let mut plan: BTreeMap<RoadKey, &MeshData> = BTreeMap::new();
            for chunk in &built.walls {
                plan.insert(RoadKey::of_wall(chunk), &chunk.mesh);
            }
            for chunk in &built.chunks {
                plan.insert(RoadKey::of_road(chunk), &chunk.mesh);
            }
            for chunk in &built.markings {
                plan.insert(RoadKey::of_marking(chunk), &chunk.mesh);
            }
            for key in parts.roads.drawn.keys() {
                if dirty.has(key.chunk_start()) && !plan.contains_key(key) {
                    return false;
                }
            }
            for (key, data) in &plan {
                if !dirty.has(key.chunk_start()) {
                    continue;
                }
                let Some(drawn) = parts.roads.drawn.get_mut(key) else {
                    return false;
                };
                if drawn.data == **data {
                    continue;
                }
                if scene.r.replace_mesh(drawn.mesh, &vc_mesh(data)).is_err() {
                    return false;
                }
                drawn.data = (*data).clone();
                scene_bytes = scene_bytes.saturating_add(mesh::mesh_bytes(data));
                scene.uploads.triangles = scene
                    .uploads
                    .triangles
                    .saturating_add(data.triangle_count() as u64);
            }
            // The prisms of the resident cells whose walls stand on the ground over the
            // change: the mesh of each cell's item that holds one is made again from the
            // entities it merged, over the new ground, and replaced where it stands, as the
            // whole world's is ([`WorldRenderer::replace_ground`]); and so is the mesh of an
            // item of what is whole over the view that holds one (a cable's post, a vehicle).
            let again: Vec<(vc::MeshId, Vec<EntityId>)> = parts
                .cells
                .values()
                .flat_map(|part| part.built.prisms.iter())
                .filter(|group| group.entities.iter().any(|id| dirty.prisms.contains(id)))
                .map(|group| (group.mesh, group.entities.clone()))
                .chain(whole_again)
                .collect();
            for (mesh, entities) in again {
                let Some(data) = prism_group_mesh(view, &entities, h) else {
                    return false;
                };
                if scene.r.replace_mesh(mesh, &vc_mesh(&data)).is_err() {
                    return false;
                }
                scene_bytes = scene_bytes.saturating_add(mesh::mesh_bytes(&data));
                scene.uploads.triangles = scene
                    .uploads
                    .triangles
                    .saturating_add(data.triangle_count() as u64);
            }
        }
        // What follows from the field as a whole, as a change of the cells sets it
        // ([`WorldRenderer::build_parts`]).
        self.renderer.set_ground(Some(vc::Ground {
            height: plane as f32,
            color: ground_color(&self.layers),
            ..Default::default()
        }));
        self.ground = Some(plane);
        self.scene = scene_box(view, heights, &self.models);
        self.own_field = match &field {
            Some(Cow::Owned(built)) if heights.is_none() => Some(Arc::new(built.clone())),
            _ => None,
        };
        self.stream_cost = Some(StreamCost {
            cells_added: 0,
            cells_dropped: 0,
            cells_bytes: chunks_bytes,
            scene_bytes,
            budgeted,
        });
        // The track on the ground of this change, as the whole world's is.
        self.place_tracks(view, Some(h), &mut problems);
        self.end_of_change(heights, build, &mut problems);
        true
    }
}

/// Counts a terrain chunk replaced where it stands: its upload, its triangles and its bytes,
/// as [`Scene::terrain_chunk`] counts an added one.
fn count_chunk(scene: &mut Scene<'_>, chunk: &mesh::TerrainChunkMesh, bytes: u64) -> u64 {
    scene.uploads.chunks = scene.uploads.chunks.saturating_add(1);
    scene.uploads.triangles = scene
        .uploads
        .triangles
        .saturating_add(chunk.mesh.triangle_count() as u64);
    mesh::terrain_chunk_bytes(chunk)
        .saturating_add(INSTANCE_BYTES)
        .saturating_add(bytes)
}
