//! The plant generator side: species lookup, nearest ids and generation. The only module that
//! touches `visioncraft-flora`.
//!
//! How a generated plant becomes renderer meshes and materials follows VisionCraft's
//! application (`apps/visioncraft/src/plants.rs` and `scene.rs`, `plant_material_desc`):
//! bark opaque with its normal map; foliage, flowers and twigs alpha-cut at 0.5 and
//! double-sided, foliage tinted by the mesh's foliage tint.
//!
//! The plants' own items draw the middle level ([`generate`]); the far levels of cells merge
//! the farthest one ([`generate_coarsest`], kept in [`Coarsest`]): few large cards and a
//! simplified trunk, the cheapest mesh VisionCraft's generator gives. An impostor (a baked
//! atlas of views) is VisionCraft's own stand-in for a plant item beyond its levels; a merged
//! mesh of a cell cannot use one, as it is one static mesh (`docs/decisions.md`, 2026-12-07).
//!
//! A build asks for every recipe of the world at once, before it plans its far levels
//! ([`generate_many`], through `renderer::plant_files`): the recipes are generated side by
//! side on the machine's threads, and a recipe wanted at both levels grows its skeleton once
//! ([`generate_wanted`]). What comes of it is what [`generate`] and [`generate_coarsest`]
//! give one by one, bit for bit.

use std::collections::BTreeMap;
use std::sync::Arc;
use visioncraft_flora as flora;

/// What the far levels' pictures and cache keys take as the version of the plant generator:
/// the farthest level of a plant is merged into a cell's meshes and cooked to the project's
/// cache, and both are keyed by (species, seed, growth) and this number. The number is ours,
/// not the library's: raise it whenever the VisionCraft pin moves to a commit whose
/// `visioncraft-flora` generates other meshes for the same plant (`docs/development.md`), so
/// every far level with plants merges again and no cooked file of the old recipe is loaded.
pub const GENERATOR_VERSION: u64 = 1;

/// What a plant part is drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum PartKind {
    /// Opaque bark with its normal map.
    Bark,
    /// Alpha-cut, double-sided leaves, tinted.
    Foliage,
    /// Alpha-cut, double-sided flowers.
    Flower,
    /// Alpha-cut, double-sided bare twigs.
    Twigs,
}

impl PartKind {
    /// The kinds in the order a cooked far level names them (0 to 3).
    pub(crate) const ALL: [PartKind; 4] = [
        PartKind::Bark,
        PartKind::Foliage,
        PartKind::Flower,
        PartKind::Twigs,
    ];

    /// The kind a cooked far level names by its number; `None` for any other.
    pub(crate) fn of(number: u8) -> Option<PartKind> {
        Self::ALL.get(number as usize).copied()
    }

    /// Its number in a cooked far level.
    pub(crate) fn number(self) -> u8 {
        self as u8
    }
}

/// One part of a generated plant, ready to upload.
#[derive(Debug)]
pub(crate) struct PlantPart {
    pub kind: PartKind,
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub wind: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

/// A generated plant: its parts and the foliage tint.
pub(crate) struct GeneratedPlant {
    pub parts: Vec<PlantPart>,
    pub foliage_tint: [f32; 3],
}

/// A plant at its farthest level, for the far levels of cells: what a merge pushes, with how
/// many vertices it holds. The cache's key says what it was generated from.
#[derive(Debug)]
pub(crate) struct CoarsestPlant {
    /// The parts, each with the material it is drawn with.
    pub parts: Vec<PlantPart>,
    /// The foliage tint of its leaves ([`GeneratedPlant::foliage_tint`]).
    pub foliage_tint: [f32; 3],
    /// The vertices of all its parts: what the plan counts against a cell's cap.
    pub vertices: usize,
}

/// An RGBA8 image, rows top to bottom.
pub(crate) struct PlantImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// A species' textures.
pub(crate) struct SpeciesTextures {
    /// Leaf, flower and twig atlas (sRGB, clamped).
    pub atlas: PlantImage,
    /// The atlas' normal map, when made.
    pub atlas_normal: Option<PlantImage>,
    /// Tileable bark (sRGB, repeated).
    pub bark: PlantImage,
    /// Tileable bark normal map (linear, repeated).
    pub bark_normal: PlantImage,
}

/// Whether the plant library knows `species`.
pub(crate) fn known(species: &str) -> bool {
    flora::Species::by_id(species).is_some()
}

/// The library's mature height of `species`, metres.
pub(crate) fn mature_height_m(species: &str) -> Option<f64> {
    flora::Species::by_id(species).map(|s| f64::from(s.mature_height_m))
}

/// The known species id closest to `species` (fewest single-character edits; the library's
/// order breaks ties).
pub(crate) fn nearest_species(species: &str) -> Option<&'static str> {
    let wanted = species.trim().to_lowercase();
    flora::species()
        .iter()
        .enumerate()
        .min_by_key(|(order, s)| (edit_distance(&wanted, s.id), *order))
        .map(|(_, s)| s.id)
}

/// The Levenshtein distance between two strings, in characters.
pub(crate) fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut cur = Vec::with_capacity(b.len() + 1);
        cur.push(i + 1);
        for (j, cb) in b.iter().enumerate() {
            let substitute = prev
                .get(j)
                .copied()
                .unwrap_or(usize::MAX)
                .saturating_add(usize::from(ca != *cb));
            let delete = prev
                .get(j + 1)
                .copied()
                .unwrap_or(usize::MAX)
                .saturating_add(1);
            let insert = cur.last().copied().unwrap_or(usize::MAX).saturating_add(1);
            cur.push(substitute.min(delete).min(insert));
        }
        prev = cur;
    }
    prev.last().copied().unwrap_or(0)
}

/// Generates `species` with `seed` at `growth` (0 to 1] at the middle level of detail, at its
/// peak display (full foliage, in flower when it flowers). `None` for an unknown species.
pub(crate) fn generate(species: &str, seed: u64, growth: f64) -> Option<GeneratedPlant> {
    generate_at(species, seed, growth, flora::Lod::Lod1)
}

/// [`generate`] at the farthest level of detail, for the far levels of cells.
fn generate_coarsest(species: &str, seed: u64, growth: f64) -> Option<GeneratedPlant> {
    generate_at(species, seed, growth, flora::Lod::Lod2)
}

fn generate_at(species: &str, seed: u64, growth: f64, lod: flora::Lod) -> Option<GeneratedPlant> {
    let s = flora::Species::by_id(species)?;
    Some(plant_of(&flora::generate(&params_at(s, growth), seed, lod)))
}

/// The species' parameters at `growth` (0 to 1].
fn params_at(species: &flora::Species, growth: f64) -> flora::PlantParams {
    let mut params = species.params.clone();
    params.age = growth.clamp(f64::MIN_POSITIVE, 1.0) as f32;
    params
}

/// The library's mesh as the renderer's parts, one per material.
fn plant_of(mesh: &flora::PlantMesh) -> GeneratedPlant {
    let parts = mesh
        .split_parts()
        .into_iter()
        .map(|(material, part)| PlantPart {
            kind: match material {
                flora::Material::Bark => PartKind::Bark,
                flora::Material::Foliage => PartKind::Foliage,
                flora::Material::Flower => PartKind::Flower,
                flora::Material::Twigs => PartKind::Twigs,
            },
            positions: part.positions,
            normals: part.normals,
            uvs: part.uvs,
            wind: part.wind,
            indices: part.indices,
        })
        .collect();
    GeneratedPlant {
        parts,
        foliage_tint: mesh.foliage_tint,
    }
}

/// A level of a plant the renderer draws: the middle one by the plants' own items, the
/// farthest merged into the far levels of cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Level {
    /// [`generate`].
    Middle,
    /// [`generate_coarsest`].
    Farthest,
}

impl Level {
    /// Both, in the order a file names them (1 and 2).
    pub(crate) const ALL: [Level; 2] = [Level::Middle, Level::Farthest];

    /// Its number in a kept plant's file: the generator's own (1 the middle, 2 the farthest).
    pub(crate) fn number(self) -> u8 {
        match self {
            Level::Middle => 1,
            Level::Farthest => 2,
        }
    }
}

/// What a build wants generated of one recipe (species, seed and the bits of the growth).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Wanted {
    pub species: String,
    pub seed: u64,
    /// The bits of the growth.
    pub growth: u64,
    /// The level of the plants' own items.
    pub middle: bool,
    /// The level the far levels merge.
    pub farthest: bool,
}

/// The levels generated of one recipe: `None` for a level not asked for, and for one with
/// nothing to draw (a species the library does not know, a plant without geometry).
#[derive(Default)]
pub(crate) struct Levels {
    pub middle: Option<GeneratedPlant>,
    pub farthest: Option<GeneratedPlant>,
}

/// The levels `wanted` asks for, each exactly as [`generate`] and [`generate_coarsest`] give
/// it. A recipe wanted at both levels grows its skeleton once where the library shares one
/// between its levels (trees and shrubs: `flora::generate_levels`, whose levels are the
/// single ones bit for bit; the library's own tests hold it to that).
pub(crate) fn generate_wanted(wanted: &Wanted) -> Levels {
    let growth = f64::from_bits(wanted.growth);
    let some = |plant: Option<GeneratedPlant>| plant.filter(|p| !p.parts.is_empty());
    if wanted.middle && wanted.farthest {
        let Some(s) = flora::Species::by_id(&wanted.species) else {
            return Levels::default();
        };
        if SHARE_THE_SKELETON && matches!(s.params.form, flora::Form::Branching(_)) {
            let params = params_at(s, growth);
            let mut levels = flora::generate_levels(&params, wanted.seed, None, false);
            // Nearest first: the farthest is the last, the middle the one before it.
            let farthest = levels.pop();
            let middle = levels.pop();
            if let (Some(middle), Some(farthest)) = (middle, farthest) {
                return Levels {
                    middle: some(Some(plant_of(&middle))),
                    farthest: some(Some(plant_of(&farthest))),
                };
            }
        }
    }
    Levels {
        middle: some(
            wanted
                .middle
                .then(|| generate(&wanted.species, wanted.seed, growth))
                .flatten(),
        ),
        farthest: some(
            wanted
                .farthest
                .then(|| generate_coarsest(&wanted.species, wanted.seed, growth))
                .flatten(),
        ),
    }
}

/// Whether a recipe wanted at both levels is generated off one skeleton
/// ([`generate_wanted`]): measured (`measure_the_generator`), growing the skeleton is most of
/// a tree's generation, so the three levels off one cost less than two grown apart.
const SHARE_THE_SKELETON: bool = true;

/// Most threads that generate plants at once ([`generate_many`], [`Generators`]).
#[cfg(not(target_arch = "wasm32"))]
const GENERATOR_THREADS: usize = 32;

/// How many threads generate plants side by side: the machine's, at most
/// [`GENERATOR_THREADS`].
#[cfg(not(target_arch = "wasm32"))]
fn generator_threads() -> usize {
    std::thread::available_parallelism()
        .map_or(1, std::num::NonZero::get)
        .min(GENERATOR_THREADS)
}

/// What a [`Generators`] thread is asked to make.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) enum Asked {
    /// The levels of a recipe.
    Levels(Wanted),
    /// The textures of a species.
    Textures(String),
}

/// What it made of that.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) enum Grown {
    Levels(Wanted, Levels),
    Textures(String, Option<SpeciesTextures>),
}

/// One thing a [`Generators`] thread made, and which thread.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct Made {
    pub grown: Grown,
    /// Which of the threads made it, counted from 0.
    pub thread: usize,
}

/// What [`Generators::next`] found.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) enum Next {
    /// A recipe is made.
    Made(Made),
    /// None yet: they are at work.
    Wait,
    /// Every recipe that will come has come.
    Over,
}

/// Threads that generate recipes while their caller goes on with its frames: recipes are
/// handed over ([`Generators::ask`]) and what is made is taken as it comes
/// ([`Generators::next`]). A plant follows from its recipe alone, so what is made does not
/// depend on the threads; the order in which it comes does. Dropping it ends the threads: each
/// is joined after at most the one recipe it is at.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
pub(crate) struct Generators {
    /// Where recipes are handed over; `None` once every one was ([`Generators::asked_all`]).
    asks: Option<std::sync::mpsc::Sender<Asked>>,
    made: std::sync::mpsc::Receiver<Made>,
    /// Set when it is dropped: the threads leave what is not begun.
    stop: Arc<std::sync::atomic::AtomicBool>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Generators {
    /// Threads for `recipes` recipes, a thread a core and no more than there are recipes; `None` where the machine
    /// has one core or no thread could be started: the caller generates itself.
    pub(crate) fn start(recipes: usize) -> Option<Generators> {
        use std::sync::atomic::Ordering;
        use std::sync::{Mutex, PoisonError, mpsc};
        let count = generator_threads().min(recipes);
        if count <= 1 {
            return None;
        }
        let (asks, asked) = mpsc::channel::<Asked>();
        let asked = Arc::new(Mutex::new(asked));
        let (send, made) = mpsc::channel();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let threads: Vec<_> = (0..count)
            .filter_map(|thread| {
                let (asked, send, stop) = (asked.clone(), send.clone(), stop.clone());
                std::thread::Builder::new()
                    .name("gamecraft-plants".to_string())
                    .spawn(move || {
                        loop {
                            // The lock is held for the taking only, not while it generates.
                            let next = asked.lock().unwrap_or_else(PoisonError::into_inner).recv();
                            let Ok(asked) = next else {
                                break;
                            };
                            if stop.load(Ordering::Relaxed) {
                                break;
                            }
                            let grown = match asked {
                                Asked::Levels(wanted) => {
                                    let levels = generate_wanted(&wanted);
                                    Grown::Levels(wanted, levels)
                                }
                                Asked::Textures(species) => {
                                    let drawn = textures(&species);
                                    Grown::Textures(species, drawn)
                                }
                            };
                            let done = Made { grown, thread };
                            if send.send(done).is_err() {
                                break;
                            }
                        }
                    })
                    .ok()
            })
            .collect();
        (!threads.is_empty()).then_some(Generators {
            asks: Some(asks),
            made,
            stop,
            threads,
        })
    }

    /// Hands a recipe to the threads. One they cannot take (each of them ended) is left to
    /// whoever needs it.
    pub(crate) fn ask(&self, asked: Asked) {
        if let Some(asks) = &self.asks {
            let _ = asks.send(asked);
        }
    }

    /// Every recipe was handed over: the threads end after the last, so [`Self::next`] can
    /// say when all are made, also where one of them ended early.
    pub(crate) fn asked_all(&mut self) {
        self.asks = None;
    }

    /// The next recipe made, waited for at most `patience`.
    pub(crate) fn next(&self, patience: std::time::Duration) -> Next {
        use std::sync::mpsc::RecvTimeoutError;
        match self.made.recv_timeout(patience) {
            Ok(made) => Next::Made(made),
            Err(RecvTimeoutError::Timeout) => Next::Wait,
            Err(RecvTimeoutError::Disconnected) => Next::Over,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl Drop for Generators {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        self.asks = None;
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

/// [`generate_wanted`] of every recipe, in the order asked: `None` for one that was not
/// generated (a thread that could not finish), which its user then generates itself. On a
/// machine with threads the recipes are generated side by side: a plant follows from its
/// recipe alone, so the answers are the same whatever the number of threads, and each is put
/// at its own place.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn generate_many(wanted: &[Wanted]) -> Vec<Option<Levels>> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let threads = generator_threads().min(wanted.len());
    if threads <= 1 {
        return wanted.iter().map(|w| Some(generate_wanted(w))).collect();
    }
    let next = AtomicUsize::new(0);
    // Each thread takes the next recipe nobody took, until none is left.
    let work = || {
        let mut done = Vec::new();
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some(w) = wanted.get(i) else {
                break;
            };
            done.push((i, generate_wanted(w)));
        }
        done
    };
    let mut out: Vec<Option<Levels>> = wanted.iter().map(|_| None).collect();
    std::thread::scope(|scope| {
        // A thread that cannot be started is no error: the others, and this one, do its work.
        let others: Vec<_> = (1..threads)
            .filter_map(|_| {
                std::thread::Builder::new()
                    .name("gamecraft-plants".to_string())
                    .spawn_scoped(scope, work)
                    .ok()
            })
            .collect();
        let mine = work();
        // Every thread is joined here; one that did not finish leaves its recipes `None`.
        let theirs = others.into_iter().filter_map(|t| t.join().ok()).flatten();
        for (i, levels) in mine.into_iter().chain(theirs) {
            if let Some(slot) = out.get_mut(i) {
                *slot = Some(levels);
            }
        }
    });
    out
}

/// [`generate_wanted`] of every recipe, in the order asked: the browser has one thread.
#[cfg(target_arch = "wasm32")]
pub(crate) fn generate_many(wanted: &[Wanted]) -> Vec<Option<Levels>> {
    wanted.iter().map(|w| Some(generate_wanted(w))).collect()
}

impl CoarsestPlant {
    /// What a generation holds, counted.
    fn new(plant: GeneratedPlant) -> Self {
        CoarsestPlant {
            vertices: plant.parts.iter().map(|p| p.positions.len()).sum(),
            parts: plant.parts,
            foliage_tint: plant.foliage_tint,
        }
    }
}

/// Most farthest levels kept as meshes: about 120 MB of large trees. Past it the meshes
/// asked for least recently are let go (their vertex counts stay, so the plan of a cell asks
/// the generator for nothing) and merged again when a merge needs them.
pub(crate) const COARSEST_MESHES: usize = 512;

/// The farthest levels of the plants of a world, by (species, seed, growth): generated
/// once, as a plan counts a cell's vertices against its cap, and again only when a merge
/// needs a mesh that was let go. Nothing here is drawn: the near items generate their own
/// level ([`generate`]), and a merged mesh is the renderer's.
#[derive(Default)]
pub(crate) struct Coarsest {
    plants: BTreeMap<(String, u64, u64), Kept>,
    /// The tick when the build began: what was not asked for since then goes at its end.
    since: u64,
    /// Whose turn it was last.
    tick: u64,
    /// How many farthest levels were generated since the cache was made: a count for tests
    /// and measurements (one read from a kept file is not generated).
    generated: u64,
}

/// One plant as the cache keeps it.
struct Kept {
    /// Its meshes, `None` when let go for room ([`COARSEST_MESHES`]).
    mesh: Option<Arc<CoarsestPlant>>,
    /// The vertices of its meshes; 0 for a plant with nothing to merge (a species the
    /// library does not know, a plant without geometry).
    vertices: usize,
    /// The tick it was last asked for.
    asked: u64,
}

impl Coarsest {
    /// A build begins: what it does not ask for goes at its end ([`Self::end_of_build`]).
    pub(crate) fn begin_build(&mut self) {
        self.since = self.tick;
    }

    /// How many vertices the farthest level of the plant holds, for a plan; 0 for a plant
    /// with nothing to merge. The level is generated the first time it is asked for.
    pub(crate) fn vertices(&mut self, species: &str, seed: u64, growth: f64) -> usize {
        self.get(species, seed, growth, false).1
    }

    /// The farthest level of the plant, for a merge: generated when the cache does not hold
    /// it; `None` for a plant with nothing to merge.
    pub(crate) fn mesh(
        &mut self,
        species: &str,
        seed: u64,
        growth: f64,
    ) -> Option<Arc<CoarsestPlant>> {
        self.get(species, seed, growth, true).0
    }

    /// Whether the cache knows the recipe (its count, with or without its meshes): a build
    /// that asks for it generates nothing.
    pub(crate) fn holds(&self, species: &str, seed: u64, growth: u64) -> bool {
        self.plants
            .contains_key(&(species.to_string(), seed, growth))
    }

    /// Takes the farthest level of a recipe made ahead of the plan ([`generate_many`], or
    /// read from a kept file): `None` for a plant with nothing to merge. `generated` says
    /// whether the generator made it now. A recipe the cache knows keeps what it has.
    pub(crate) fn put(
        &mut self,
        species: &str,
        seed: u64,
        growth: u64,
        plant: Option<GeneratedPlant>,
        generated: bool,
    ) {
        let key = (species.to_string(), seed, growth);
        if self.plants.contains_key(&key) {
            return;
        }
        self.tick = self.tick.saturating_add(1);
        let plant = plant
            .filter(|plant| !plant.parts.is_empty())
            .map(|plant| Arc::new(CoarsestPlant::new(plant)));
        if generated && plant.is_some() {
            self.generated = self.generated.saturating_add(1);
        }
        self.plants.insert(
            key,
            Kept {
                vertices: plant.as_ref().map_or(0, |p| p.vertices),
                mesh: plant,
                asked: self.tick,
            },
        );
    }

    /// How many farthest levels were generated since the cache was made.
    pub(crate) fn generated(&self) -> u64 {
        self.generated
    }

    /// The plant's mesh (when `mesh`, generated again if it was let go) and its vertices.
    fn get(
        &mut self,
        species: &str,
        seed: u64,
        growth: f64,
        mesh: bool,
    ) -> (Option<Arc<CoarsestPlant>>, usize) {
        self.tick = self.tick.saturating_add(1);
        let asked = self.tick;
        let key = (species.to_string(), seed, growth.to_bits());
        match self.plants.get_mut(&key) {
            Some(kept) => {
                kept.asked = asked;
                if kept.vertices == 0 {
                    return (None, 0);
                }
                if mesh && kept.mesh.is_none() {
                    match Self::generate(&key) {
                        Some(plant) => {
                            self.generated = self.generated.saturating_add(1);
                            kept.mesh = Some(Arc::new(plant));
                        }
                        None => {
                            // The library changed under a count it gave: nothing to merge.
                            kept.vertices = 0;
                            return (None, 0);
                        }
                    }
                }
                (kept.mesh.clone(), kept.vertices)
            }
            None => {
                let plant = Self::generate(&key).map(Arc::new);
                if plant.is_some() {
                    self.generated = self.generated.saturating_add(1);
                }
                let vertices = plant.as_ref().map_or(0, |p| p.vertices);
                let back = plant.clone();
                self.plants.insert(
                    key,
                    Kept {
                        mesh: plant,
                        vertices,
                        asked,
                    },
                );
                (back, vertices)
            }
        }
    }

    /// The farthest level of one plant, or `None` when there is nothing to merge.
    fn generate(key: &(String, u64, u64)) -> Option<CoarsestPlant> {
        generate_coarsest(&key.0, key.1, f64::from_bits(key.2))
            .filter(|plant| !plant.parts.is_empty())
            .map(CoarsestPlant::new)
    }

    /// A build ends: the plants it did not ask for go, and over [`COARSEST_MESHES`] the
    /// meshes asked for least recently let go of their mesh.
    pub(crate) fn end_of_build(&mut self) {
        self.plants.retain(|_, kept| kept.asked > self.since);
        loop {
            let held = self.plants.values().filter(|k| k.mesh.is_some()).count();
            if held <= COARSEST_MESHES {
                break;
            }
            let oldest = self
                .plants
                .iter()
                .filter(|(_, k)| k.mesh.is_some())
                .map(|(key, k)| (k.asked, key.clone()))
                .min();
            let Some((_, key)) = oldest else {
                break;
            };
            if let Some(kept) = self.plants.get_mut(&key) {
                kept.mesh = None;
            }
        }
    }
}

/// The textures of `species`. `None` for an unknown species.
pub(crate) fn textures(species: &str) -> Option<SpeciesTextures> {
    let s = flora::Species::by_id(species)?;
    let t = flora::textures(&s.params);
    let image = |i: flora::Image| PlantImage {
        width: i.width,
        height: i.height,
        rgba: i.rgba,
    };
    Some(SpeciesTextures {
        atlas: image(t.atlas),
        atlas_normal: t.atlas_normal.map(image),
        bark: image(t.bark),
        bark_normal: image(t.bark_normal),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_farthest_level_is_cheaper_than_the_middle_one_and_named_by_number() {
        for kind in PartKind::ALL {
            assert_eq!(PartKind::of(kind.number()), Some(kind));
        }
        assert_eq!(PartKind::of(4), None);
        assert_eq!(PartKind::of(255), None);
        let middle = generate("quercus-robur", 3, 1.0).unwrap();
        let far = generate_coarsest("quercus-robur", 3, 1.0).unwrap();
        let triangles = |p: &GeneratedPlant| {
            p.parts
                .iter()
                .map(|part| part.indices.len() / 3)
                .sum::<usize>()
        };
        let vertices = |p: &GeneratedPlant| {
            p.parts
                .iter()
                .map(|part| part.positions.len())
                .sum::<usize>()
        };
        assert!(
            triangles(&far) * 2 <= triangles(&middle),
            "far {} vs middle {}",
            triangles(&far),
            triangles(&middle)
        );
        assert!(vertices(&far) < vertices(&middle));
        // The same materials, and every part's arrays agree in length.
        let kinds = |p: &GeneratedPlant| {
            let mut k: Vec<PartKind> = p.parts.iter().map(|part| part.kind).collect();
            k.sort();
            k
        };
        assert_eq!(kinds(&far), kinds(&middle));
        for part in &far.parts {
            assert_eq!(part.positions.len(), part.normals.len());
            assert_eq!(part.positions.len(), part.uvs.len());
            assert_eq!(part.positions.len(), part.wind.len());
            assert!(part.indices.len().is_multiple_of(3));
            assert!(
                part.indices
                    .iter()
                    .all(|&i| (i as usize) < part.positions.len())
            );
        }
        assert!(generate_coarsest("quercus-robr", 3, 1.0).is_none());
    }

    /// A measurement, not a gate: what the generator takes for a level on its own and for
    /// every level off one skeleton, over the species and seeds of a wood. Run it in release:
    /// `cargo test --release -p gamecraft-render --lib measure_the_generator -- --ignored
    /// --nocapture`.
    #[test]
    #[ignore = "a measurement: run it in release with --ignored --nocapture"]
    fn measure_the_generator() {
        use std::time::Instant;
        const SEEDS: u64 = 24;
        for id in ["quercus-robur", "fagus-sylvatica", "betula-pendula"] {
            let params = &flora::Species::by_id(id).unwrap().params;
            let ms = |clock: Instant| clock.elapsed().as_secs_f64() * 1e3 / SEEDS as f64;
            let clock = Instant::now();
            let near: Vec<_> = (1..=SEEDS)
                .map(|seed| flora::generate(params, seed, flora::Lod::Lod0))
                .collect();
            let near_ms = ms(clock);
            let clock = Instant::now();
            let middle: Vec<_> = (1..=SEEDS)
                .map(|seed| flora::generate(params, seed, flora::Lod::Lod1))
                .collect();
            let middle_ms = ms(clock);
            let clock = Instant::now();
            let far: Vec<_> = (1..=SEEDS)
                .map(|seed| flora::generate(params, seed, flora::Lod::Lod2))
                .collect();
            let far_ms = ms(clock);
            let clock = Instant::now();
            let levels: Vec<_> = (1..=SEEDS)
                .map(|seed| flora::generate_levels(params, seed, None, false))
                .collect();
            let levels_ms = ms(clock);
            let clock = Instant::now();
            let split: usize = middle.iter().map(|m| m.split_parts().len()).sum();
            let split_ms = ms(clock);
            for (i, all) in levels.iter().enumerate() {
                assert_eq!(all.len(), 3);
                assert_eq!(all[0], near[i]);
                assert_eq!(all[1], middle[i]);
                assert_eq!(all[2], far[i]);
            }
            let vertices = |m: &[flora::PlantMesh]| {
                m.iter().map(|m| m.positions.len()).sum::<usize>() / m.len()
            };
            println!(
                "{id}: near {near_ms:.1} ms, middle {middle_ms:.1} ms, far {far_ms:.1} ms, \
                 every level off one skeleton {levels_ms:.1} ms, splitting the middle \
                 {split_ms:.2} ms ({split} parts); vertices a plant: middle {}, far {}",
                vertices(&middle),
                vertices(&far),
            );
        }
        println!(
            "threads: {}",
            std::thread::available_parallelism().map_or(1, |n| n.get())
        );
    }

    /// A small plant, quick to generate: the farthest level of a strawberry patch.
    const PATCH: &str = "fragaria-patch";

    #[test]
    fn the_cache_counts_once_and_keeps_the_last_meshes() {
        let mut cache = Coarsest::default();
        cache.begin_build();
        let vertices = cache.vertices(PATCH, 1, 1.0);
        assert!(vertices > 0, "the patch has geometry");
        assert_eq!(cache.plants.len(), 1);
        assert_eq!(
            cache.vertices(PATCH, 1, 1.0),
            vertices,
            "the count as it was"
        );
        assert_eq!(cache.plants.len(), 1, "nothing generated again");
        // A plant with nothing to merge: 0, and nothing kept for it twice.
        assert_eq!(cache.vertices("quercus-robr", 1, 1.0), 0);
        assert!(cache.mesh("quercus-robr", 1, 1.0).is_none());
        // A mesh: let go of past the cap, its count stays, and it comes back on request.
        for seed in 0..=(COARSEST_MESHES as u64) {
            let mesh = cache.mesh(PATCH, seed, 1.0).unwrap();
            assert_eq!(mesh.vertices, vertices);
            let key = (PATCH.to_string(), seed, 1.0f64.to_bits());
            assert!(
                cache
                    .plants
                    .get(&key)
                    .is_some_and(|kept| kept.mesh.is_some()),
                "the mesh is kept under its own key"
            );
        }
        assert_eq!(
            cache.plants.values().filter(|k| k.mesh.is_some()).count(),
            COARSEST_MESHES + 1,
            "all held during the build"
        );
        cache.end_of_build();
        let held = cache.plants.values().filter(|k| k.mesh.is_some()).count();
        assert_eq!(held, COARSEST_MESHES, "the least recently asked let go");
        assert_eq!(cache.plants.len(), COARSEST_MESHES + 2, "the counts stay");
        assert_eq!(
            cache.vertices(PATCH, 0, 1.0),
            vertices,
            "the first one's count"
        );
        assert!(
            cache.mesh(PATCH, 0, 1.0).is_some(),
            "asked for again: generated"
        );
        // A build that asks for nothing lets all of them go.
        cache.begin_build();
        cache.end_of_build();
        assert!(cache.plants.is_empty());
        assert_eq!(cache.vertices(PATCH, 0, 1.0), vertices, "generated again");
    }

    /// What every species costs per level, to choose what the far levels merge with
    /// (`docs/decisions.md`, 2026-12-07). A measurement, not a gate:
    ///
    /// `cargo test -p gamecraft-render --lib plants::tests -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement of every species: run with --ignored --nocapture"]
    fn every_species_triangles_per_level() {
        let mut total = [0_usize; 3];
        let mut started = std::time::Instant::now();
        let mut generated = 0_usize;
        for s in flora::species() {
            let mut line = format!("FLORA {:<24} {:>5.1} m", s.id, s.mature_height_m);
            for (lod, total_of) in flora::Lod::ALL.iter().zip(total.iter_mut()) {
                let mesh = flora::generate(&s.params, 7, *lod);
                generated += 1;
                *total_of += mesh.triangle_count();
                line.push_str(&format!(
                    "  {:>6} tris {:>7} v",
                    mesh.triangle_count(),
                    mesh.positions.len()
                ));
            }
            println!("{line}");
        }
        println!(
            "FLORA TOTAL {total:?} triangles over {generated} meshes in {:.1} ms",
            started.elapsed().as_millis()
        );
        started = std::time::Instant::now();
        let quercus = flora::Species::by_id("quercus-robur").unwrap();
        for _ in 0..20 {
            let _ = flora::generate(&quercus.params, 7, flora::Lod::Lod2);
        }
        println!(
            "FLORA quercus-robur Lod2: {:.2} ms a plant",
            started.elapsed().as_secs_f64() * 1000.0 / 20.0
        );
    }
}
