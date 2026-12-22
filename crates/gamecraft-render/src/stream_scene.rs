//! The scene of a host that streams cells, in parts (`docs/design/streaming.md`),
//! since 2026-12-11. A whole build makes the scene again; a change of the resident cells does not:
//! a cell that enters adds its own part to the scene (the items of the entities that stand in
//! it, the terrain chunks it touches) and a cell that leaves drops its part. What is whole
//! over the view is built again at each change, and says so in the cost of the change.
//!
//! Here is what the parts share and what a frame needs to know before it admits a cell:
//! the entities of the world by cell ([`CellIndex`]), the near meshes of plant recipes kept
//! from one part to the next ([`PlantMeshes`]) and a terrain chunk's part ([`ChunkPart`]).
//! The parts themselves are the renderer's ([`crate::WorldRenderer::stream_parts`]).

use crate::mesh;
use crate::plants::{self, GeneratedPlant, PartKind};
use gamecraft_project::cells::Cell;
use gamecraft_world::{EntityId, World};
use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::Arc;
use visioncraft_render as vc;

/// How many staged plants hold their generated meshes at the most: a cell whose bytes a
/// frame counts before it comes in has its plants generated, and they stay until the cell
/// comes in or is let go.
const STAGED_PLANTS: usize = 2_048;

/// The rectangle of `cell` on the ground, `[x0, z0, x1, z1]` in metres.
pub(crate) fn cell_rect(cell: Cell, cell_m: f64) -> [[f64; 2]; 2] {
    [
        [f64::from(cell.x) * cell_m, f64::from(cell.z) * cell_m],
        [
            f64::from(cell.x.saturating_add(1)) * cell_m,
            f64::from(cell.z.saturating_add(1)) * cell_m,
        ],
    ]
}

/// The entities of a world by the streamer's cell: what a frame counts over before it admits
/// a cell ([`crate::WorldRenderer::streaming_cell_cost`]), and what a cell's part is built over, so
/// that neither walks the world. Kept up to date at each sync with the sync's change list;
/// made again over the whole world when there is none.
#[derive(Debug, Default)]
pub(crate) struct CellIndex {
    cell_m: f64,
    by_cell: BTreeMap<Cell, Vec<EntityId>>,
    at: HashMap<EntityId, Cell, BuildHasherDefault<IdHasher>>,
}

/// A hasher for maps by entity id: the id mixed, so that ids handed out in a row do not
/// land in one bucket.
#[derive(Default)]
struct IdHasher(u64);

impl Hasher for IdHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 << 5)
                .wrapping_add(self.0)
                .wrapping_add(u64::from(b));
        }
        self.0 ^= 0x9e37_79b9_7f4a_7c15;
    }
}

impl CellIndex {
    /// The index of `world`'s entities, every one of them, by cells of `cell_m` metres.
    pub(crate) fn of(world: &World, cell_m: f64) -> CellIndex {
        let mut index = CellIndex {
            cell_m,
            by_cell: BTreeMap::new(),
            at: HashMap::default(),
        };
        for e in world.entities() {
            let cell = Cell::of(e.position[0], e.position[2], cell_m);
            index.by_cell.entry(cell).or_default().push(e.id);
            index.at.insert(e.id, cell);
        }
        index
    }

    /// Brings the index up to date with the entities of `changed`: one that moved to another
    /// cell is listed under the new one, one that is gone under none, a new one under its
    /// cell. Entity ids are in order in every cell's list.
    pub(crate) fn update(&mut self, world: &World, changed: &[EntityId]) {
        for &id in changed {
            if let Some(old) = self.at.remove(&id)
                && let Some(list) = self.by_cell.get_mut(&old)
            {
                if let Ok(at) = list.binary_search(&id) {
                    list.remove(at);
                }
                if list.is_empty() {
                    self.by_cell.remove(&old);
                }
            }
            let Some(e) = world.entity(id) else {
                continue;
            };
            let cell = Cell::of(e.position[0], e.position[2], self.cell_m);
            let list = self.by_cell.entry(cell).or_default();
            if let Err(at) = list.binary_search(&id) {
                list.insert(at, id);
            }
            self.at.insert(id, cell);
        }
    }

    /// The entities standing in `cell`, in id order.
    pub(crate) fn of_cell(&self, cell: Cell) -> &[EntityId] {
        self.by_cell.get(&cell).map_or(&[], Vec::as_slice)
    }

    /// How many entities the index lists.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.at.len()
    }

    /// Whether the index lists nothing.
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.at.is_empty()
    }
}

/// A plant recipe, as the near meshes are kept by: the species, the seed and the growth
/// ([`plants::generate`]).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct PlantRecipe {
    pub species: String,
    pub seed: u64,
    /// The bits of the growth.
    pub growth: u64,
}

impl PlantRecipe {
    pub(crate) fn of(plant: &gamecraft_world::Plant) -> PlantRecipe {
        PlantRecipe {
            species: plant.species.clone(),
            seed: plant.seed,
            growth: plant.growth.to_bits(),
        }
    }
}

/// A recipe's meshes on the GPU, drawn by every part that shows the recipe.
struct GpuPlant {
    /// Each mesh with the material it is drawn with (the species': asked for again by every
    /// build that takes the recipe).
    parts: Vec<(vc::MeshId, vc::MaterialId)>,
}

/// A recipe as the cache keeps it.
struct KeptPlant {
    /// The generated plant: kept while a frame counts it or a build shows it.
    plant: Option<Arc<GeneratedPlant>>,
    /// Its meshes on the GPU while a part of the scene shows them.
    gpu: Option<GpuPlant>,
    /// How many parts of the scene show it.
    users: usize,
    /// The tick it was last asked for (by a frame's count or a build's take).
    asked: u64,
}

/// The bytes of the generated plant's meshes: its vertices, packed by the renderer, and its
/// indices.
fn plant_bytes(plant: &GeneratedPlant) -> u64 {
    plant
        .parts
        .iter()
        .map(|part| mesh::packed_bytes(part.positions.len(), part.indices.len()))
        .fold(0_u64, u64::saturating_add)
}

/// The near meshes of plant recipes, kept from one part of the scene to the next while cells
/// are streamed, and from one whole build to the next: a cell that enters takes its recipes'
/// meshes (uploaded when no part showed them yet, kept otherwise), a cell that leaves lets
/// them go, and at the end of a change the meshes nothing shows are removed
/// ([`PlantMeshes::settle`]).
/// A frame's count
/// ([`PlantMeshes::staged_bytes`]) generates a recipe it does not hold yet, so that what it
/// would upload is known before the cell comes in.
#[derive(Default)]
pub(crate) struct PlantMeshes {
    plants: BTreeMap<PlantRecipe, KeptPlant>,
    /// The tick when the current change began, and when the one before it did: what was not
    /// asked for since the one before goes at the end of a change.
    since: u64,
    earlier: u64,
    tick: u64,
    /// How many plant meshes were uploaded since the renderer was made: a count for tests.
    uploads: u64,
    /// How many plants were generated since the renderer was made: a count for tests (a
    /// build after a change generates none again: [`WorldRenderer::plants_generated`]).
    generated: u64,
}

impl PlantMeshes {
    /// The bytes the recipe's meshes upload as; `None` for a species the library does not
    /// know, or one that makes no geometry. The plant is generated when the cache does not
    /// hold it, and kept for the take.
    pub(crate) fn staged_bytes(&mut self, recipe: &PlantRecipe) -> Option<u64> {
        self.get(recipe).as_deref().map(plant_bytes)
    }

    /// The plant of `recipe`, generated when the cache does not hold it; `None` for a species
    /// the library does not know, or one that makes no geometry.
    fn get(&mut self, recipe: &PlantRecipe) -> Option<Arc<GeneratedPlant>> {
        // The counter of generated plants is kept beside the map, so the two are borrowed
        // apart.
        let Self {
            plants,
            generated,
            tick,
            ..
        } = self;
        *tick = tick.saturating_add(1);
        let asked = *tick;
        match plants.get_mut(recipe) {
            Some(kept) => {
                kept.asked = asked;
                if kept.plant.is_none() {
                    kept.plant = Self::generate(recipe, generated).map(Arc::new);
                }
                kept.plant.clone()
            }
            None => {
                let plant = Self::generate(recipe, generated).map(Arc::new);
                let back = plant.clone();
                self.plants.insert(
                    recipe.clone(),
                    KeptPlant {
                        plant,
                        gpu: None,
                        users: 0,
                        asked,
                    },
                );
                back
            }
        }
    }

    /// Whether a build that shows the recipe would generate it: the cache holds no plant
    /// of it.
    pub(crate) fn lacks(&self, recipe: &PlantRecipe) -> bool {
        !self
            .plants
            .get(recipe)
            .is_some_and(|kept| kept.plant.is_some())
    }

    /// Takes the middle level of a recipe made ahead of the build
    /// ([`plants::generate_many`], or read from a kept file): `None` for a recipe with
    /// nothing to draw. `generated` says whether the generator made it now. A recipe whose
    /// plant the cache holds keeps it.
    pub(crate) fn put(
        &mut self,
        recipe: &PlantRecipe,
        plant: Option<GeneratedPlant>,
        generated: bool,
    ) {
        if !self.lacks(recipe) {
            return;
        }
        self.tick = self.tick.saturating_add(1);
        let plant = plant.filter(|plant| !plant.parts.is_empty()).map(Arc::new);
        if generated && plant.is_some() {
            self.generated = self.generated.saturating_add(1);
        }
        match self.plants.get_mut(recipe) {
            Some(kept) => {
                kept.asked = self.tick;
                kept.plant = plant;
            }
            None => {
                self.plants.insert(
                    recipe.clone(),
                    KeptPlant {
                        plant,
                        gpu: None,
                        users: 0,
                        asked: self.tick,
                    },
                );
            }
        }
    }

    /// The near meshes of one recipe, or `None` when there is nothing to draw.
    fn generate(recipe: &PlantRecipe, generated: &mut u64) -> Option<GeneratedPlant> {
        let plant = plants::generate(&recipe.species, recipe.seed, f64::from_bits(recipe.growth))
            .filter(|plant| !plant.parts.is_empty());
        if plant.is_some() {
            *generated = generated.saturating_add(1);
        }
        plant
    }

    /// How many plants were generated since the renderer was made: a count for tests.
    pub(crate) fn generated(&self) -> u64 {
        self.generated
    }

    /// A build or a change begins ([`Self::settle`]): at its end the meshes nothing shows
    /// are removed, and a recipe asked for in neither this change nor the one before goes.
    pub(crate) fn begin(&mut self) {
        self.earlier = self.since;
        self.since = self.tick;
    }

    /// Takes the recipe's meshes in use by one more part of the scene: its parts with the
    /// species' materials, which `material` asks for by this build (so they stay); how many
    /// bytes their upload took now (0 when a part showed them already); and a sentence for a
    /// part that could not be uploaded. `None` for a recipe with nothing to draw, or when
    /// every part failed: said by the build, as before.
    #[allow(clippy::type_complexity)]
    pub(crate) fn take(
        &mut self,
        r: &mut vc::Renderer,
        recipe: &PlantRecipe,
        material: &mut dyn FnMut(
            &mut vc::Renderer,
            &str,
            PartKind,
            [u32; 3],
        ) -> Option<vc::MaterialId>,
    ) -> Option<(Vec<(vc::MeshId, vc::MaterialId)>, u64, Vec<String>)> {
        let plant = self.get(recipe)?;
        // The species' materials of the parts, asked for by the build whatever comes: a part
        // that shows them already draws with them still.
        let materials: Vec<Option<vc::MaterialId>> = plant
            .parts
            .iter()
            .map(|part| {
                let tint = match part.kind {
                    PartKind::Foliage => plant.foliage_tint,
                    _ => [1.0; 3],
                };
                material(r, &recipe.species, part.kind, tint.map(f32::to_bits))
            })
            .collect();
        let kept = self.plants.get_mut(recipe)?;
        if let Some(gpu) = &kept.gpu {
            kept.users = kept.users.saturating_add(1);
            return Some((gpu.parts.clone(), 0, Vec::new()));
        }
        let mut parts = Vec::new();
        let mut bytes = 0_u64;
        let mut notes = Vec::new();
        for (part, &material) in plant.parts.iter().zip(&materials) {
            let Some(material) = material else {
                continue;
            };
            let data = vc::Mesh {
                positions: &part.positions,
                normals: &part.normals,
                indices: &part.indices,
                face_ids: None,
                uvs: Some(&part.uvs),
                wind: Some(&part.wind),
                skin: None,
                tangents: None,
            };
            match r.add_mesh(&data) {
                Ok(mesh) => {
                    bytes = bytes.saturating_add(mesh::packed_bytes(
                        part.positions.len(),
                        part.indices.len(),
                    ));
                    parts.push((mesh, material));
                }
                Err(e) => notes.push(format!(
                    "A part of plant species \"{}\" could not be uploaded: {e}.",
                    recipe.species
                )),
            }
        }
        self.uploads = self
            .uploads
            .saturating_add(u64::try_from(parts.len()).unwrap_or(u64::MAX));
        kept.gpu = Some(GpuPlant {
            parts: parts.clone(),
        });
        kept.users = kept.users.saturating_add(1);
        (!parts.is_empty()).then_some((parts, bytes, notes))
    }

    /// A part of the scene that showed the recipe let go of it.
    pub(crate) fn release(&mut self, recipe: &PlantRecipe) {
        if let Some(kept) = self.plants.get_mut(recipe) {
            kept.users = kept.users.saturating_sub(1);
        }
    }

    /// The change ends, or the whole build: the meshes nothing shows are removed, what was not
    /// asked for over the two last changes goes, and over [`STAGED_PLANTS`] the generated
    /// plants nothing shows let go of theirs, the least recently asked for first.
    pub(crate) fn settle(&mut self, r: &mut vc::Renderer) {
        self.plants.retain(|_, kept| {
            if kept.users == 0
                && let Some(gpu) = kept.gpu.take()
            {
                for (mesh, _) in gpu.parts {
                    r.remove_mesh(mesh);
                }
            }
            kept.asked > self.earlier || kept.users > 0
        });
        loop {
            let held = self.plants.values().filter(|k| k.plant.is_some()).count();
            if held <= STAGED_PLANTS {
                break;
            }
            let oldest = self
                .plants
                .iter()
                .filter(|(_, k)| k.plant.is_some() && k.users == 0)
                .map(|(key, k)| (k.asked, key.clone()))
                .min();
            let Some((_, key)) = oldest else {
                break;
            };
            if let Some(kept) = self.plants.get_mut(&key) {
                kept.plant = None;
            }
        }
    }

    /// How many plant meshes were uploaded since the renderer was made: a count for tests.
    pub(crate) fn uploads(&self) -> u64 {
        self.uploads
    }
}

/// A terrain chunk of a streamed scene: its mesh and its one item, which the terrain's
/// material draws at the origin. Kept while a resident cell touches the chunk.
#[derive(Debug)]
pub(crate) struct ChunkPart {
    pub mesh: vc::MeshId,
    pub item: vc::ItemId,
    /// What the chunk holds on the GPU: its mesh with the layers' weights, and the instance of
    /// its item. Counted, for a memory budget's report of what the resident cells hold.
    pub bytes: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_index_lists_each_entity_under_its_cell_and_follows_it() {
        fn at(world: &mut World, x: f64, z: f64) -> EntityId {
            world
                .add_entity(gamecraft_world::EntityDraft {
                    position: [x, 0.0, z],
                    ..gamecraft_world::EntityDraft::default()
                })
                .unwrap()
        }
        let mut world = World::new("cells", 7);
        let a = at(&mut world, 10.0, 10.0);
        let b = at(&mut world, 130.0, 10.0);
        let c = at(&mut world, 10.0, 130.0);
        let mut index = CellIndex::of(&world, 128.0);
        assert_eq!(index.len(), 3);
        assert_eq!(index.of_cell(Cell { x: 0, z: 0 }), &[a]);
        assert_eq!(index.of_cell(Cell { x: 1, z: 0 }), &[b]);
        assert_eq!(index.of_cell(Cell { x: 0, z: 1 }), &[c]);
        assert!(index.of_cell(Cell { x: 5, z: 5 }).is_empty());
        // A negative place is in the cell before the origin.
        let d = at(&mut world, -1.0, -200.0);
        index.update(&world, &[d]);
        assert_eq!(index.of_cell(Cell { x: -1, z: -2 }), &[d]);
        // `b` walks to the cell of `c`: listed there, in id order, and no longer where it
        // stood. `a` is removed: listed nowhere.
        world.entity_mut(b).unwrap().position = [20.0, 0.0, 140.0];
        world.remove_entity(a);
        index.update(&world, &[b, a]);
        assert_eq!(index.len(), 3);
        assert!(index.of_cell(Cell { x: 0, z: 0 }).is_empty());
        assert!(index.of_cell(Cell { x: 1, z: 0 }).is_empty());
        assert_eq!(index.of_cell(Cell { x: 0, z: 1 }), &[b, c]);
        // A new entity is listed by its place.
        let e = at(&mut world, 300.0, 300.0);
        index.update(&world, &[e]);
        assert_eq!(index.of_cell(Cell { x: 2, z: 2 }), &[e]);
        assert_eq!(index.len(), 4);
        assert!(!index.is_empty());
        assert!(CellIndex::default().is_empty());
    }

    #[test]
    fn a_recipe_is_staged_once_and_its_bytes_are_its_meshes() {
        let recipe = PlantRecipe {
            species: "oak".to_string(),
            seed: 3,
            growth: 1.0_f64.to_bits(),
        };
        let mut meshes = PlantMeshes::default();
        meshes.begin();
        let Some(bytes) = meshes.staged_bytes(&recipe) else {
            // The library may not know a species of this name: nothing to count then.
            assert!(plants::generate("oak", 3, 1.0).is_none());
            return;
        };
        let plant = plants::generate("oak", 3, 1.0).unwrap();
        assert_eq!(bytes, plant_bytes(&plant));
        assert!(bytes > 0);
        assert_eq!(meshes.staged_bytes(&recipe), Some(bytes));
        assert_eq!(meshes.uploads(), 0, "nothing was uploaded by a count");
        let unknown = PlantRecipe {
            species: "no_such_species".to_string(),
            seed: 3,
            growth: 1.0_f64.to_bits(),
        };
        assert_eq!(meshes.staged_bytes(&unknown), None);
    }

    #[test]
    fn a_cells_rectangle_is_its_square_on_the_ground() {
        assert_eq!(
            cell_rect(Cell { x: 2, z: -1 }, 128.0),
            [[256.0, -128.0], [384.0, 0.0]]
        );
        assert_eq!(
            cell_rect(Cell { x: i32::MAX, z: 0 }, 128.0),
            [
                [f64::from(i32::MAX) * 128.0, 0.0],
                [f64::from(i32::MAX) * 128.0, 128.0]
            ]
        );
    }
}
