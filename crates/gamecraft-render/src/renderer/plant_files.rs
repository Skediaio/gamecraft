//! The plants of a world made ahead of a build, and kept as files by a host.
//!
//! A plant is derived data: its recipe (species, seed, growth) and the generator's version
//! give the same meshes at every open. A wood whose trees each have a seed of their own has
//! as many recipes as trees, and a build asked for them one by one, twice: the farthest level
//! as the plan of the far levels counted a cell's vertices, the middle level as the plants'
//! own items were made. [`PlantFiles::prepare`] runs before the plan and makes what the build
//! will ask for in one go:
//!
//! 1. the levels no cache holds are looked for among the host's files, where it keeps any
//!    (the folder of the cooked far levels, [`FarLevelFiles`]): a file per recipe and level;
//! 2. what is left is generated, the recipes side by side on the machine's threads
//!    ([`plants::generate_many`]) and a recipe wanted at both levels off one skeleton;
//! 3. what was generated is handed to the host to keep, where it may write.
//!
//! The answers are put in the caches the build reads ([`Coarsest`], [`PlantMeshes`]), in the
//! order of the recipes, so the build finds every plant and generates none. Nothing a picture
//! shows changes: a level read back is the level generated, bit for bit.
//!
//! The file (`docs/decisions.md`, *The plants of a project are kept in its cache*) is
//! little-endian: the 8 bytes `GCPLANT` and a zero, the format version (u32), the generator's
//! version (u64, [`plants::GENERATOR_VERSION`]), the level (u8: 1 the middle, 2 the
//! farthest), the seed (u64), the bits of the growth (u64), the species' byte length (u32) and
//! name, the bits of the foliage tint (three u32) and the number of parts (u32), then each
//! part: its kind (u8: 0 bark, 1 foliage, 2 flowers, 3 twigs), its vertices and indices (u32),
//! and its positions, normals, texture coordinates, wind weights and indices, as f32 and u32.
//!
//! A file is used only when its head names the recipe, the level and the generator asked for
//! now, its lengths fit its bytes exactly, its numbers are finite, its parts are of distinct
//! kinds in their order and every index points at a vertex. A file that is missing or names
//! another plant or generator is no event: the plant is generated (and kept again). A damaged
//! one is generated again and said of among the renderer's problems. A page has no folder: its
//! host keeps the same files in the browser ([`super::WorldRenderer::set_plant_files`]).

use super::far_cache::{FarCache, FarLevelFiles, Reader, Writer};
use crate::plants::{
    self, Coarsest, GENERATOR_VERSION, GeneratedPlant, Level, Levels, PartKind, PlantImage,
    PlantPart, SpeciesTextures, Wanted,
};
use crate::stream_scene::{PlantMeshes, PlantRecipe};
use gamecraft_math::StateHasher;
use gamecraft_world::{Entity, World};
use std::collections::BTreeMap;

/// The first bytes of a file of a kept plant.
const MAGIC: [u8; 8] = *b"GCPLANT\0";
/// The version of the format; a file of another version is not read (generated again).
const FORMAT: u32 = 1;
/// The first bytes of a file of a species' kept textures.
const TEXTURES_MAGIC: [u8; 8] = *b"GCPLTEX\0";
/// Most pixels along a side of a kept texture.
const MAX_TEXTURE_SIDE: u32 = 8192;
/// Most bytes of a species' name in a file.
const MAX_NAME_BYTES: usize = 1024;
/// Most damaged files said of one by one; the rest are counted.
const MAX_NOTES: usize = 8;
/// Why a file's bytes end before its lengths do.
const CUT_SHORT: &str = "it is shorter than its lengths say (cut short, or a count too large \
    for its bytes)";

/// What the renderer did with the plants it made ahead of its builds since the host named its
/// folder ([`super::WorldRenderer::plant_cache_stats`]). Counted per level of a recipe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlantCacheStats {
    /// Levels read from their file.
    pub loaded: usize,
    /// Levels generated: no file yet, or one of another plant or generator, or a damaged one.
    pub generated: usize,
    /// Levels handed to the host to keep.
    pub written: usize,
    /// Files that were there but damaged; each was generated again.
    pub damaged: usize,
}

/// How the textures of the plants' species came, ahead of a build
/// ([`super::WorldRenderer::plant_texture_stats`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlantTextureStats {
    /// Species whose textures were read from the host's file.
    pub loaded: usize,
    /// Species whose textures were drawn.
    pub drawn: usize,
}

impl PlantCacheStats {
    /// The counts as one sentence, for a measurement or a window: `plant levels: 1120
    /// loaded, 0 generated, 0 kept, 0 damaged`.
    pub fn line(&self) -> String {
        format!(
            "plant levels: {} loaded, {} generated, {} kept, {} damaged",
            self.loaded, self.generated, self.written, self.damaged
        )
    }
}

/// Where the host keeps the plants: a place of their own (`host`), or the folder of the far
/// levels.
pub(super) fn folder<'a>(
    host: &'a mut Option<Box<dyn FarLevelFiles>>,
    far_levels: &'a mut FarCache,
) -> Option<&'a mut (dyn FarLevelFiles + 'static)> {
    match host {
        Some(host) => Some(host.as_mut()),
        None => far_levels.folder(),
    }
}

/// The file name of a level of a recipe in a cache folder: `plant_<hash>_<level>.plant`, the
/// hash of the species, the seed and the growth in sixteen hexadecimal digits. Nothing of the
/// species' name is in it, so nothing in it leads out of a folder; two recipes of one hash
/// share a name, and the file's head says whose it is.
pub(crate) fn file_name(recipe: &PlantRecipe, level: Level) -> String {
    let mut h = StateHasher::new();
    h.write_bytes(b"gamecraft-plant");
    h.write_str(&recipe.species);
    h.write_u64(recipe.seed);
    h.write_u64(recipe.growth);
    format!("plant_{:016x}_{}.plant", h.finish(), level.number())
}

/// The file of a level of a recipe; `None` for one a file cannot name (a species' name or a
/// count past the format's).
fn encode(recipe: &PlantRecipe, level: Level, plant: &GeneratedPlant) -> Option<Vec<u8>> {
    let name = recipe.species.as_bytes();
    if name.len() > MAX_NAME_BYTES {
        return None;
    }
    let size = plant.parts.iter().fold(64 + name.len(), |n, part| {
        n + 9 + part.positions.len() * 40 + part.indices.len() * 4
    });
    let mut w = Writer {
        bytes: Vec::with_capacity(size),
    };
    w.bytes.extend_from_slice(&MAGIC);
    w.u32(FORMAT);
    w.u64(GENERATOR_VERSION);
    w.u8(level.number());
    w.u64(recipe.seed);
    w.u64(recipe.growth);
    w.u32(u32::try_from(name.len()).ok()?);
    w.bytes.extend_from_slice(name);
    for c in plant.foliage_tint {
        w.u32(c.to_bits());
    }
    w.u32(u32::try_from(plant.parts.len()).ok()?);
    for part in &plant.parts {
        w.u8(part.kind.number());
        w.u32(u32::try_from(part.positions.len()).ok()?);
        w.u32(u32::try_from(part.indices.len()).ok()?);
        w.f32x3(&part.positions);
        w.f32x3(&part.normals);
        w.f32x2(&part.uvs);
        w.f32x2(&part.wind);
        w.u32s(&part.indices);
    }
    Some(w.bytes)
}

/// The file name of a species' textures in a cache folder: `plant_<hash>_textures.plant`, the
/// hash of the species as in [`file_name`].
pub(crate) fn textures_file_name(species: &str) -> String {
    let mut h = StateHasher::new();
    h.write_bytes(b"gamecraft-plant-textures");
    h.write_str(species);
    format!("plant_{:016x}_textures.plant", h.finish())
}

/// The file of a species' textures: [`TEXTURES_MAGIC`], the format (u32), the generator's
/// version (u64), the species' byte length (u32) and name, then whether the atlas has a normal
/// map (u8) and the images (the atlas, its normal map when it has one, the bark and the bark's
/// normal map), each its width and height (u32) and its pixels, four bytes each. `None` for
/// what a file cannot name.
fn encode_textures(species: &str, t: &SpeciesTextures) -> Option<Vec<u8>> {
    let name = species.as_bytes();
    if name.len() > MAX_NAME_BYTES {
        return None;
    }
    let mut w = Writer { bytes: Vec::new() };
    w.bytes.extend_from_slice(&TEXTURES_MAGIC);
    w.u32(FORMAT);
    w.u64(GENERATOR_VERSION);
    w.u32(u32::try_from(name.len()).ok()?);
    w.bytes.extend_from_slice(name);
    w.u8(u8::from(t.atlas_normal.is_some()));
    let images = [
        Some(&t.atlas),
        t.atlas_normal.as_ref(),
        Some(&t.bark),
        Some(&t.bark_normal),
    ];
    for image in images.into_iter().flatten() {
        w.u32(image.width);
        w.u32(image.height);
        w.bytes.extend_from_slice(&image.rgba);
    }
    Some(w.bytes)
}

/// The textures a file keeps, when they are the species', whole and sound.
fn decode_textures(bytes: &[u8], species: &str) -> Result<SpeciesTextures, Unused> {
    let cut = || Unused::Damaged(CUT_SHORT);
    let mut r = Reader { bytes };
    if r.take(TEXTURES_MAGIC.len()).ok_or_else(cut)? != TEXTURES_MAGIC {
        return Err(Unused::Damaged("it does not begin as kept textures do"));
    }
    if r.u32().ok_or_else(cut)? != FORMAT || r.u64().ok_or_else(cut)? != GENERATOR_VERSION {
        return Err(Unused::Stale);
    }
    let name_bytes = r.u32().ok_or_else(cut)? as usize;
    if name_bytes > MAX_NAME_BYTES {
        return Err(Unused::Damaged("its species' name is longer than any is"));
    }
    if r.take(name_bytes).ok_or_else(cut)? != species.as_bytes() {
        return Err(Unused::Stale);
    }
    let has_normal = r.u8().ok_or_else(cut)? != 0;
    let mut image = || {
        let (width, height) = (r.u32().ok_or_else(cut)?, r.u32().ok_or_else(cut)?);
        if !(1..=MAX_TEXTURE_SIDE).contains(&width) || !(1..=MAX_TEXTURE_SIDE).contains(&height) {
            return Err(Unused::Damaged("a texture has no size a texture has"));
        }
        let size = u64::from(width) * u64::from(height) * 4;
        let size = usize::try_from(size).map_err(|_| cut())?;
        // Taken from the bytes there are before anything is made.
        let rgba = r.take(size).ok_or_else(cut)?.to_vec();
        Ok(PlantImage {
            width,
            height,
            rgba,
        })
    };
    let textures = SpeciesTextures {
        atlas: image()?,
        atlas_normal: if has_normal { Some(image()?) } else { None },
        bark: image()?,
        bark_normal: image()?,
    };
    if !r.bytes.is_empty() {
        return Err(Unused::Damaged("it is longer than its lengths say"));
    }
    Ok(textures)
}

/// Why a file is not used.
#[derive(Debug, PartialEq, Eq)]
enum Unused {
    /// It names another plant, level, generator or format: no event.
    Stale,
    /// It is not what its head and lengths say.
    Damaged(&'static str),
}

/// The plant a file keeps, when it is the level of the recipe asked for, whole and sound.
fn decode(bytes: &[u8], recipe: &PlantRecipe, level: Level) -> Result<GeneratedPlant, Unused> {
    let cut = || Unused::Damaged(CUT_SHORT);
    let mut r = Reader { bytes };
    if r.take(MAGIC.len()).ok_or_else(cut)? != MAGIC {
        return Err(Unused::Damaged("it does not begin as a kept plant does"));
    }
    if r.u32().ok_or_else(cut)? != FORMAT || r.u64().ok_or_else(cut)? != GENERATOR_VERSION {
        return Err(Unused::Stale);
    }
    let its_level = r.u8().ok_or_else(cut)?;
    let seed = r.u64().ok_or_else(cut)?;
    let growth = r.u64().ok_or_else(cut)?;
    let name_bytes = r.u32().ok_or_else(cut)? as usize;
    if name_bytes > MAX_NAME_BYTES {
        return Err(Unused::Damaged("its species' name is longer than any is"));
    }
    let name = r.take(name_bytes).ok_or_else(cut)?;
    if its_level != level.number()
        || seed != recipe.seed
        || growth != recipe.growth
        || name != recipe.species.as_bytes()
    {
        return Err(Unused::Stale);
    }
    let mut foliage_tint = [0.0_f32; 3];
    for c in &mut foliage_tint {
        *c = f32::from_bits(r.u32().ok_or_else(cut)?);
    }
    if foliage_tint.iter().any(|c| !c.is_finite()) {
        return Err(Unused::Damaged("its foliage tint is not a colour"));
    }
    let count = r.u32().ok_or_else(cut)? as usize;
    if count == 0 || count > PartKind::ALL.len() {
        return Err(Unused::Damaged("it has no part, or more than a plant has"));
    }
    let mut parts: Vec<PlantPart> = Vec::with_capacity(count);
    for _ in 0..count {
        let kind = PartKind::of(r.u8().ok_or_else(cut)?)
            .ok_or(Unused::Damaged("a part is of no kind a plant has"))?;
        if parts.last().is_some_and(|before| before.kind >= kind) {
            return Err(Unused::Damaged("its parts are not in their order"));
        }
        let vertices = r.u32().ok_or_else(cut)? as usize;
        let indices = r.u32().ok_or_else(cut)? as usize;
        if !indices.is_multiple_of(3) {
            return Err(Unused::Damaged("a part's indices are not whole triangles"));
        }
        let positions = r.f32x3(vertices).ok_or_else(cut)?;
        let normals = r.f32x3(vertices).ok_or_else(cut)?;
        let uvs = r.f32x2(vertices).ok_or_else(cut)?;
        let wind = r.f32x2(vertices).ok_or_else(cut)?;
        let indices = r.u32s(indices).ok_or_else(cut)?;
        let finite3 = |v: &[[f32; 3]]| v.iter().flatten().all(|f| f.is_finite());
        let finite2 = |v: &[[f32; 2]]| v.iter().flatten().all(|f| f.is_finite());
        if !(finite3(&positions) && finite3(&normals) && finite2(&uvs) && finite2(&wind)) {
            return Err(Unused::Damaged("a part holds a number that is not finite"));
        }
        if indices.iter().any(|&i| i as usize >= vertices) {
            return Err(Unused::Damaged("an index points past its part's vertices"));
        }
        parts.push(PlantPart {
            kind,
            positions,
            normals,
            uvs,
            wind,
            indices,
        });
    }
    if !r.bytes.is_empty() {
        return Err(Unused::Damaged("it is longer than its lengths say"));
    }
    Ok(GeneratedPlant {
        parts,
        foliage_tint,
    })
}

/// What a build wants of one recipe, and whether any of its plants stands.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Want {
    standing: bool,
    pub(super) middle: bool,
    pub(super) farthest: bool,
}

impl Want {
    /// Whether a level of the recipe is still to be made.
    fn any(self) -> bool {
        self.middle || self.farthest
    }

    /// What is still to be made of `recipe`, as the generator is asked for it; `None` when
    /// nothing is.
    pub(super) fn of(self, recipe: &PlantRecipe) -> Option<Wanted> {
        self.any().then(|| Wanted {
            species: recipe.species.clone(),
            seed: recipe.seed,
            growth: recipe.growth,
            middle: self.middle,
            farthest: self.farthest,
        })
    }
}

/// The recipe the generator was asked for.
pub(super) fn recipe_of(asked: &Wanted) -> PlantRecipe {
    PlantRecipe {
        species: asked.species.clone(),
        seed: asked.seed,
        growth: asked.growth,
    }
}

/// The levels a build of `world` will ask for and no cache holds, by recipe: the farthest one
/// of every plant the library knows, and with `middle` (a build of the whole world, which
/// draws every plant that stands) the middle one of those that stand. Of the entities `built`
/// says the build is for.
pub(super) fn wanted(
    world: &World,
    built: impl Fn(&Entity) -> bool,
    middle: bool,
    coarsest: &Coarsest,
    meshes: &PlantMeshes,
) -> BTreeMap<PlantRecipe, Want> {
    let mut wanted: BTreeMap<PlantRecipe, Want> = BTreeMap::new();
    for e in world.entities() {
        let Some(p) = e.plant().filter(|_| built(e)) else {
            continue;
        };
        let want = wanted.entry(PlantRecipe::of(p)).or_default();
        want.standing |= e.standing_plant().is_some();
    }
    wanted.retain(|recipe, want| {
        if !plants::known(&recipe.species) {
            return false;
        }
        want.farthest = !coarsest.holds(&recipe.species, recipe.seed, recipe.growth);
        want.middle = middle && want.standing && meshes.lacks(recipe);
        want.any()
    });
    wanted
}

/// The renderer's side of the kept plants: what became of them, and the damaged files to say
/// of.
#[derive(Default)]
pub(crate) struct PlantFiles {
    /// What was done since the host named its folder ([`PlantCacheStats`]).
    pub(super) stats: PlantCacheStats,
    /// Species whose textures were read from their file, and drawn, ahead of a build.
    pub(super) textures: PlantTextureStats,
    /// How many threads made plants of the last preparation ([`super::prepare`]).
    pub(super) preparation_threads: usize,
    /// The damaged files of this run, by file name, to say of among the problems until one
    /// loads as it should; the first [`MAX_NOTES`] one by one, the others counted.
    notes: BTreeMap<String, String>,
    more_notes: usize,
}

impl PlantFiles {
    /// The host names its folder: the counts start again.
    pub(super) fn reset(&mut self) {
        *self = PlantFiles::default();
    }

    /// What was said of the damaged files, for the renderer's problems.
    pub(super) fn notes(&self) -> Vec<String> {
        let mut notes: Vec<String> = self.notes.values().cloned().collect();
        if self.more_notes > 0 {
            notes.push(format!(
                "{} more kept plants are damaged and were generated again; delete the \
                 project's far-level cache folder to rebuild them",
                self.more_notes
            ));
        }
        notes
    }

    /// Makes the plants a build of `world` will ask for and no cache holds, before the plan
    /// of the far levels: the farthest level of every plant the library knows, and with
    /// `middle` (a build of the whole world, which draws every plant that stands) the middle
    /// one too. Each level is read from `folder` where the host keeps it, generated otherwise
    /// (side by side, in the order of the recipes) and then handed to the host to keep.
    pub(super) fn prepare(
        &mut self,
        world: &World,
        middle: bool,
        coarsest: &mut Coarsest,
        meshes: &mut PlantMeshes,
        mut folder: Option<&mut (dyn FarLevelFiles + 'static)>,
    ) {
        let mut wanted = wanted(world, |_| true, middle, coarsest, meshes);
        // From the host's files.
        if let Some(files) = folder.as_deref_mut() {
            for (recipe, want) in &mut wanted {
                self.load(recipe, want, coarsest, meshes, files);
            }
        }
        // The rest from the generator, side by side.
        let list: Vec<Wanted> = wanted
            .iter()
            .filter_map(|(recipe, want)| want.of(recipe))
            .collect();
        let made = plants::generate_many(&list);
        for (asked, levels) in list.iter().zip(made) {
            // One that was not made is generated by the build, as before.
            if let Some(levels) = levels {
                self.keep(asked, levels, coarsest, meshes, folder.as_deref_mut());
            }
        }
    }

    /// Reads the levels `want` asks of `recipe` from the host's files, into the caches: what
    /// was read is no longer wanted.
    pub(super) fn load(
        &mut self,
        recipe: &PlantRecipe,
        want: &mut Want,
        coarsest: &mut Coarsest,
        meshes: &mut PlantMeshes,
        files: &mut dyn FarLevelFiles,
    ) {
        for level in Level::ALL {
            let asked = match level {
                Level::Middle => &mut want.middle,
                Level::Farthest => &mut want.farthest,
            };
            if !*asked {
                continue;
            }
            let name = file_name(recipe, level);
            let Some(bytes) = files.load(&name) else {
                continue;
            };
            match decode(&bytes, recipe, level) {
                Ok(plant) => {
                    *asked = false;
                    self.stats.loaded += 1;
                    self.notes.remove(&name);
                    put(coarsest, meshes, recipe, level, Some(plant), false);
                }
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
                            "The kept plant \"{}\" with seed {} (`{name}`) is damaged \
                             ({why}) and was generated again{kept}",
                            recipe.species, recipe.seed
                        ),
                    );
                }
            }
        }
    }

    /// The textures of `species` from the host's file, when it keeps them whole.
    pub(super) fn load_textures(
        &mut self,
        species: &str,
        files: &mut dyn FarLevelFiles,
    ) -> Option<SpeciesTextures> {
        let name = textures_file_name(species);
        match decode_textures(&files.load(&name)?, species) {
            Ok(textures) => {
                self.textures.loaded += 1;
                self.notes.remove(&name);
                Some(textures)
            }
            Err(Unused::Stale) => None,
            Err(Unused::Damaged(why)) => {
                self.stats.damaged += 1;
                let kept = if files.writable() {
                    " and are kept again"
                } else {
                    "; delete it to stop this warning"
                };
                self.note(
                    name.clone(),
                    format!(
                        "The kept textures of plant species \"{species}\" (`{name}`) are \
                         damaged ({why}) and were drawn again{kept}"
                    ),
                );
                None
            }
        }
    }

    /// Hands the textures drawn of `species` to the host to keep, where it may write.
    pub(super) fn keep_textures(
        &mut self,
        species: &str,
        textures: &SpeciesTextures,
        folder: Option<&mut (dyn FarLevelFiles + 'static)>,
    ) {
        self.textures.drawn += 1;
        if let Some(files) = folder
            && files.writable()
            && let Some(bytes) = encode_textures(species, textures)
        {
            files.store(&textures_file_name(species), &bytes);
        }
    }

    /// Takes the levels generated of a recipe into the caches, and hands them to the host to
    /// keep where it may write.
    pub(super) fn keep(
        &mut self,
        asked: &Wanted,
        levels: Levels,
        coarsest: &mut Coarsest,
        meshes: &mut PlantMeshes,
        mut folder: Option<&mut (dyn FarLevelFiles + 'static)>,
    ) {
        let recipe = recipe_of(asked);
        for (level, want, plant) in [
            (Level::Middle, asked.middle, levels.middle),
            (Level::Farthest, asked.farthest, levels.farthest),
        ] {
            if !want {
                continue;
            }
            if let Some(plant) = &plant {
                self.stats.generated += 1;
                if let Some(files) = folder.as_deref_mut()
                    && files.writable()
                    && let Some(bytes) = encode(&recipe, level, plant)
                {
                    files.store(&file_name(&recipe, level), &bytes);
                    self.stats.written += 1;
                }
            }
            put(coarsest, meshes, &recipe, level, plant, true);
        }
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
}

/// Puts a level made ahead in the cache the build reads it from.
fn put(
    coarsest: &mut Coarsest,
    meshes: &mut PlantMeshes,
    recipe: &PlantRecipe,
    level: Level,
    plant: Option<GeneratedPlant>,
    generated: bool,
) {
    match level {
        Level::Middle => meshes.put(recipe, plant, generated),
        Level::Farthest => coarsest.put(
            &recipe.species,
            recipe.seed,
            recipe.growth,
            plant,
            generated,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{Component, EntityDraft, Plant};
    use std::cell::RefCell;
    use std::rc::Rc;

    /// A small plant, quick to generate.
    const PATCH: &str = "fragaria-patch";

    fn recipe(seed: u64) -> PlantRecipe {
        PlantRecipe {
            species: PATCH.to_string(),
            seed,
            growth: 1.0_f64.to_bits(),
        }
    }

    #[test]
    fn kept_textures_read_back_and_a_damaged_file_is_none() {
        let image = |n: u8, side: u32| PlantImage {
            width: side,
            height: side,
            rgba: vec![n; (side * side * 4) as usize],
        };
        for with_normal in [false, true] {
            let made = SpeciesTextures {
                atlas: image(1, 4),
                atlas_normal: with_normal.then(|| image(2, 4)),
                bark: image(3, 2),
                bark_normal: image(4, 2),
            };
            let bytes = encode_textures(PATCH, &made).unwrap();
            let read = decode_textures(&bytes, PATCH).unwrap();
            assert_eq!(read.atlas.rgba, made.atlas.rgba);
            assert_eq!(read.atlas_normal.is_some(), with_normal);
            assert_eq!((read.bark.width, read.bark.height), (2, 2));
            assert_eq!(read.bark_normal.rgba, made.bark_normal.rgba);
            // Another species' file, and one of another generator, are not this one's.
            assert_eq!(
                decode_textures(&bytes, "betula-pendula").err(),
                Some(Unused::Stale)
            );
            let mut stale = bytes.clone();
            stale[12] ^= 0xFF;
            assert_eq!(decode_textures(&stale, PATCH).err(), Some(Unused::Stale));
            // Cut anywhere, longer than it says, any bit of it flipped: never a panic.
            for cut in 0..bytes.len() {
                assert!(
                    decode_textures(&bytes[..cut], PATCH).is_err(),
                    "cut at {cut}"
                );
            }
            assert!(decode_textures(&[bytes.as_slice(), &[0]].concat(), PATCH).is_err());
            for bit in 0..bytes.len() * 8 {
                let mut b = bytes.clone();
                b[bit / 8] ^= 1 << (bit % 8);
                let _ = decode_textures(&b, PATCH);
            }
        }
        // The page keeps files whose name says they are a plant's, of 64 bytes at most.
        let name = textures_file_name(PATCH);
        assert!(name.starts_with("plant_") && name.ends_with("_textures.plant"));
        assert!(name.len() <= 64);
    }

    fn same(a: &GeneratedPlant, b: &GeneratedPlant) -> bool {
        let bits3 = |v: &[[f32; 3]]| v.iter().flatten().map(|f| f.to_bits()).collect::<Vec<_>>();
        let bits2 = |v: &[[f32; 2]]| v.iter().flatten().map(|f| f.to_bits()).collect::<Vec<_>>();
        a.foliage_tint.map(f32::to_bits) == b.foliage_tint.map(f32::to_bits)
            && a.parts.len() == b.parts.len()
            && a.parts.iter().zip(&b.parts).all(|(p, q)| {
                p.kind == q.kind
                    && bits3(&p.positions) == bits3(&q.positions)
                    && bits3(&p.normals) == bits3(&q.normals)
                    && bits2(&p.uvs) == bits2(&q.uvs)
                    && bits2(&p.wind) == bits2(&q.wind)
                    && p.indices == q.indices
            })
    }

    /// A host's folder in memory, shared with the test.
    #[derive(Default)]
    struct Shelf {
        files: BTreeMap<String, Vec<u8>>,
        loads: usize,
        stores: usize,
    }

    struct Memory {
        shelf: Rc<RefCell<Shelf>>,
        writable: bool,
    }

    impl FarLevelFiles for Memory {
        fn load(&mut self, name: &str) -> Option<Vec<u8>> {
            let mut shelf = self.shelf.borrow_mut();
            shelf.loads += 1;
            shelf.files.get(name).cloned()
        }

        fn store(&mut self, name: &str, bytes: &[u8]) {
            let mut shelf = self.shelf.borrow_mut();
            shelf.stores += 1;
            shelf.files.insert(name.to_string(), bytes.to_vec());
        }

        fn writable(&self) -> bool {
            self.writable
        }
    }

    /// A world of `n` patches of `recipes` seeds, side by side.
    fn patches(n: usize, recipes: u64) -> World {
        let mut w = World::new("patches", 1);
        for i in 0..n {
            w.add_entity(EntityDraft {
                position: [i as f64 * 2.0, 0.0, 0.0],
                components: vec![Component::Plant(Plant {
                    species: PATCH.to_string(),
                    seed: 1 + i as u64 % recipes,
                    growth: 1.0,
                    leaf_density_per_m: None,
                    felled: None,
                })],
                ..EntityDraft::default()
            })
            .unwrap();
        }
        w
    }

    /// One open of `world` with the folder `shelf`: the caches and what was done.
    fn open(
        world: &World,
        shelf: &Rc<RefCell<Shelf>>,
        writable: bool,
    ) -> (Coarsest, PlantMeshes, PlantFiles) {
        let mut coarsest = Coarsest::default();
        let mut meshes = PlantMeshes::default();
        let mut files = PlantFiles::default();
        let mut folder: Box<dyn FarLevelFiles> = Box::new(Memory {
            shelf: shelf.clone(),
            writable,
        });
        files.prepare(
            world,
            true,
            &mut coarsest,
            &mut meshes,
            Some(folder.as_mut()),
        );
        (coarsest, meshes, files)
    }

    #[test]
    fn a_file_reads_back_bit_for_bit_and_names_its_plant() {
        for level in Level::ALL {
            let wanted = Wanted {
                species: PATCH.to_string(),
                seed: 4,
                growth: 1.0_f64.to_bits(),
                middle: level == Level::Middle,
                farthest: level == Level::Farthest,
            };
            let levels = plants::generate_wanted(&wanted);
            let plant = match level {
                Level::Middle => levels.middle,
                Level::Farthest => levels.farthest,
            }
            .unwrap();
            let bytes = encode(&recipe(4), level, &plant).unwrap();
            let back = decode(&bytes, &recipe(4), level).unwrap();
            assert!(same(&plant, &back));
            // Another seed, growth, species or level is another plant: no event.
            assert_eq!(decode(&bytes, &recipe(5), level).err(), Some(Unused::Stale));
            let grown = PlantRecipe {
                growth: 0.5_f64.to_bits(),
                ..recipe(4)
            };
            assert_eq!(decode(&bytes, &grown, level).err(), Some(Unused::Stale));
            let other = PlantRecipe {
                species: "quercus-robur".to_string(),
                ..recipe(4)
            };
            assert_eq!(decode(&bytes, &other, level).err(), Some(Unused::Stale));
            let other_level = Level::ALL.into_iter().find(|l| *l != level).unwrap();
            assert_eq!(
                decode(&bytes, &recipe(4), other_level).err(),
                Some(Unused::Stale)
            );
            // Another generator, or another format: no event either.
            let mut older = bytes.clone();
            older[12] ^= 1;
            assert_eq!(decode(&older, &recipe(4), level).err(), Some(Unused::Stale));
            let mut format = bytes.clone();
            format[8] ^= 1;
            assert_eq!(
                decode(&format, &recipe(4), level).err(),
                Some(Unused::Stale)
            );
        }
        // The names differ by recipe and by level, and hold nothing of the species' name.
        let names: std::collections::BTreeSet<String> = [recipe(1), recipe(2)]
            .iter()
            .flat_map(|r| Level::ALL.map(|l| file_name(r, l)))
            .collect();
        assert_eq!(names.len(), 4);
        let hostile = PlantRecipe {
            species: "../../etc/passwd".to_string(),
            ..recipe(1)
        };
        let name = file_name(&hostile, Level::Middle);
        assert!(
            name.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
        );
        assert!(!name.contains(".."));
    }

    #[test]
    fn a_damaged_file_is_never_read_as_a_plant_and_never_panics() {
        let wanted = Wanted {
            species: PATCH.to_string(),
            seed: 4,
            growth: 1.0_f64.to_bits(),
            middle: true,
            farthest: false,
        };
        let plant = plants::generate_wanted(&wanted).middle.unwrap();
        let level = Level::Middle;
        let bytes = encode(&recipe(4), level, &plant).unwrap();
        let damaged =
            |bytes: &[u8]| matches!(decode(bytes, &recipe(4), level), Err(Unused::Damaged(_)));
        // Cut anywhere: damaged, whatever the length.
        for cut in (0..bytes.len()).step_by(7).chain([bytes.len() - 1]) {
            assert!(damaged(&bytes[..cut]), "cut at {cut}");
        }
        // Longer than it says.
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(damaged(&longer));
        // Not a kept plant at all.
        assert!(damaged(
            b"GCFARLVL and then something else, long enough to read a head from"
        ));
        assert!(damaged(&[]));
        // The head ends after the species' name: the tint, then the number of parts.
        let head = 8 + 4 + 8 + 1 + 8 + 8 + 4 + PATCH.len();
        let parts = head + 12;
        // No part, too many parts, a count that no file could hold.
        for count in [0_u32, 5, u32::MAX] {
            let mut b = bytes.clone();
            b[parts..parts + 4].copy_from_slice(&count.to_le_bytes());
            assert!(damaged(&b), "{count} parts");
        }
        // A kind no plant has.
        let mut b = bytes.clone();
        b[parts + 4] = 9;
        assert!(damaged(&b));
        // A count of vertices too large for the bytes (and for any memory).
        let mut b = bytes.clone();
        b[parts + 5..parts + 9].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(damaged(&b));
        // Indices that are not whole triangles.
        let mut b = bytes.clone();
        let indices = u32::from_le_bytes(b[parts + 9..parts + 13].try_into().unwrap());
        b[parts + 9..parts + 13].copy_from_slice(&(indices + 1).to_le_bytes());
        assert!(damaged(&b));
        // A position that is not a number.
        let mut b = bytes.clone();
        b[parts + 13..parts + 17].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(damaged(&b));
        // A tint that is not a colour.
        let mut b = bytes.clone();
        b[head..head + 4].copy_from_slice(&f32::INFINITY.to_le_bytes());
        assert!(damaged(&b));
        // An index past the vertices: the last four bytes are the last index.
        let mut b = bytes.clone();
        let end = b.len();
        b[end - 4..].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(damaged(&b));
        // Every single flipped bit of the head and the first part's head is read without a
        // panic, as the plant or as no plant.
        for at in 0..(parts + 13).min(bytes.len()) {
            for bit in 0..8 {
                let mut b = bytes.clone();
                b[at] ^= 1 << bit;
                let _ = decode(&b, &recipe(4), level);
            }
        }
    }

    #[test]
    fn many_plants_of_few_recipes_generate_each_recipe_once_a_level_and_none_from_their_files() {
        // 40 plants of 5 recipes.
        let world = patches(40, 5);
        let shelf = Rc::new(RefCell::new(Shelf::default()));
        let (coarsest, meshes, cold) = open(&world, &shelf, true);
        assert_eq!(meshes.generated(), 5, "the middle level, once a recipe");
        assert_eq!(coarsest.generated(), 5, "the farthest level, once a recipe");
        assert_eq!(
            cold.stats,
            PlantCacheStats {
                loaded: 0,
                generated: 10,
                written: 10,
                damaged: 0,
            }
        );
        assert_eq!(shelf.borrow().files.len(), 10);
        assert!(cold.notes().is_empty());
        // What the build then asks for is there: nothing more is generated.
        let mut coarsest = coarsest;
        let mut meshes = meshes;
        for seed in 1..=5 {
            assert!(coarsest.vertices(PATCH, seed, 1.0) > 0);
            assert!(meshes.staged_bytes(&recipe(seed)).is_some());
        }
        assert_eq!((meshes.generated(), coarsest.generated()), (5, 5));

        // A second open, of the kept files: nothing is generated, at either level, and what
        // is read is what was generated.
        let (mut warm_coarsest, mut warm_meshes, warm) = open(&world, &shelf, true);
        assert_eq!(warm_meshes.generated(), 0);
        assert_eq!(warm_coarsest.generated(), 0);
        assert_eq!(
            warm.stats,
            PlantCacheStats {
                loaded: 10,
                generated: 0,
                written: 0,
                damaged: 0,
            }
        );
        assert_eq!(shelf.borrow().stores, 10, "nothing kept again");
        for seed in 1..=5 {
            assert_eq!(
                warm_coarsest.vertices(PATCH, seed, 1.0),
                coarsest.vertices(PATCH, seed, 1.0)
            );
            assert_eq!(
                warm_meshes.staged_bytes(&recipe(seed)),
                meshes.staged_bytes(&recipe(seed))
            );
            let made = plants::generate(PATCH, seed, 1.0).unwrap();
            let bytes = shelf.borrow().files[&file_name(&recipe(seed), Level::Middle)].clone();
            assert!(same(
                &decode(&bytes, &recipe(seed), Level::Middle).unwrap(),
                &made
            ));
        }
        assert_eq!((warm_meshes.generated(), warm_coarsest.generated()), (0, 0));

        // A folder that may not be written: generated, nothing kept.
        let empty = Rc::new(RefCell::new(Shelf::default()));
        let (coarsest, meshes, read_only) = open(&world, &empty, false);
        assert_eq!((meshes.generated(), coarsest.generated()), (5, 5));
        assert_eq!(read_only.stats.written, 0);
        assert!(empty.borrow().files.is_empty());

        // No folder at all (the browser): generated, as before.
        let mut coarsest = Coarsest::default();
        let mut meshes = PlantMeshes::default();
        let mut none = PlantFiles::default();
        none.prepare(&world, true, &mut coarsest, &mut meshes, None);
        assert_eq!((meshes.generated(), coarsest.generated()), (5, 5));
        // A second build of the same renderer wants nothing: the caches hold the plants.
        none.prepare(&world, true, &mut coarsest, &mut meshes, None);
        assert_eq!((meshes.generated(), coarsest.generated()), (5, 5));
        assert_eq!(none.stats.generated, 10);

        // A build that draws no plant of its own (cells streamed) wants the farthest only.
        let mut coarsest = Coarsest::default();
        let mut meshes = PlantMeshes::default();
        PlantFiles::default().prepare(&world, false, &mut coarsest, &mut meshes, None);
        assert_eq!((meshes.generated(), coarsest.generated()), (0, 5));
    }

    #[test]
    fn a_corrupt_or_stale_file_is_generated_again_said_of_and_kept_again() {
        let world = patches(6, 3);
        let shelf = Rc::new(RefCell::new(Shelf::default()));
        let (_, _, cold) = open(&world, &shelf, true);
        assert_eq!(cold.stats.written, 6);
        let sound = shelf.borrow().files.clone();
        // One file cut short, one of garbage, one of another generator (stale), one empty.
        let cut = file_name(&recipe(1), Level::Middle);
        let garbage = file_name(&recipe(2), Level::Farthest);
        let stale = file_name(&recipe(3), Level::Middle);
        let empty = file_name(&recipe(3), Level::Farthest);
        {
            let mut shelf = shelf.borrow_mut();
            let half = shelf.files[&cut].len() / 2;
            shelf.files.get_mut(&cut).unwrap().truncate(half);
            shelf.files.insert(garbage.clone(), vec![0xA5; 4096]);
            shelf.files.get_mut(&stale).unwrap()[12] ^= 0xFF;
            shelf.files.insert(empty.clone(), Vec::new());
        }
        let (mut coarsest, mut meshes, again) = open(&world, &shelf, true);
        assert_eq!(
            again.stats,
            PlantCacheStats {
                loaded: 2,
                generated: 4,
                written: 4,
                damaged: 3,
            }
        );
        assert_eq!((meshes.generated(), coarsest.generated()), (2, 2));
        // The three damaged ones are said of, by name; the stale one is no event.
        let notes = again.notes();
        assert_eq!(notes.len(), 3, "{notes:?}");
        for name in [&cut, &garbage, &empty] {
            assert!(
                notes
                    .iter()
                    .any(|n| n.contains(name.as_str()) && n.contains("generated again")),
                "{name}: {notes:?}"
            );
        }
        assert!(!notes.iter().any(|n| n.contains(stale.as_str())));
        // The plants are whole, and the files are the sound ones again.
        for seed in 1..=3 {
            assert!(coarsest.vertices(PATCH, seed, 1.0) > 0);
            assert!(meshes.staged_bytes(&recipe(seed)).is_some());
        }
        assert_eq!(shelf.borrow().files, sound);

        // A read-only folder with a damaged file: generated, said of, left as it is.
        shelf.borrow_mut().files.insert(cut.clone(), vec![1, 2, 3]);
        let (_, meshes, read_only) = open(&world, &shelf, false);
        assert_eq!(meshes.generated(), 1);
        assert_eq!(read_only.stats.damaged, 1);
        assert_eq!(read_only.stats.written, 0);
        assert!(read_only.notes()[0].contains("delete it to stop this warning"));
        assert_eq!(shelf.borrow().files[&cut], vec![1, 2, 3]);

        // Past the first damaged files the rest are counted in one line.
        let world = patches(12, 12);
        let shelf = Rc::new(RefCell::new(Shelf::default()));
        let _ = open(&world, &shelf, true);
        for bytes in shelf.borrow_mut().files.values_mut() {
            bytes.truncate(20);
        }
        let (_, _, all) = open(&world, &shelf, true);
        assert_eq!(all.stats.damaged, 24);
        let notes = all.notes();
        assert_eq!(notes.len(), MAX_NOTES + 1);
        assert!(notes[MAX_NOTES].starts_with("16 more kept plants are damaged"));
    }

    #[test]
    fn the_levels_made_side_by_side_are_the_levels_made_one_by_one() {
        // More recipes than threads, of three forms (a tree, whose two levels share a
        // skeleton; a patch; a species the library does not know).
        let mut list = Vec::new();
        for seed in 1..=3 {
            for (species, middle, farthest) in [
                ("betula-pendula", true, true),
                (PATCH, true, true),
                (PATCH, true, false),
                (PATCH, false, true),
                ("no-such-plant", true, true),
            ] {
                list.push(Wanted {
                    species: species.to_string(),
                    seed,
                    growth: 0.6_f64.to_bits(),
                    middle,
                    farthest,
                });
            }
        }
        let made = plants::generate_many(&list);
        assert_eq!(made.len(), list.len());
        for (wanted, levels) in list.iter().zip(made) {
            let levels = levels.unwrap();
            let middle =
                plants::generate(&wanted.species, wanted.seed, 0.6).filter(|_| wanted.middle);
            let far = plants::generate_wanted(&Wanted {
                middle: false,
                ..wanted.clone()
            })
            .farthest
            .filter(|_| wanted.farthest);
            assert_eq!(levels.middle.is_some(), middle.is_some(), "{wanted:?}");
            assert_eq!(levels.farthest.is_some(), far.is_some(), "{wanted:?}");
            if let (Some(a), Some(b)) = (&levels.middle, &middle) {
                assert!(same(a, b), "{wanted:?}");
            }
            if let (Some(a), Some(b)) = (&levels.farthest, &far) {
                assert!(same(a, b), "{wanted:?}");
            }
        }
        assert!(plants::generate_many(&[]).is_empty());
    }
}
