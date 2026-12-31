//! A pack's materials: the `materials.json` beside `pack.json` (`docs/design/ballistics.md`,
//! *Materials of a pack*).
//!
//! The pieces of a pack say what they are made of by name. A pack that gives the names and the
//! numbers with its pieces has them stop the same rounds in every world they are placed in.
//! Layered by name: a later pack's material stands in for an earlier one's, and the world's own
//! entry stands over them all ([`gamecraft_world::World::material`]). A world inside a project
//! keeps the names only, so the pack must be there; [`standalone`] is the world with the
//! materials in it, for a file that leaves its packs behind.

use std::borrow::Cow;
use std::collections::BTreeMap;

use gamecraft_world::format::{Format, Read};
use gamecraft_world::{
    EFFECT_PRESET_ENGINE, EffectPreset, Material, World, validate_material_catalog,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ProjectError;

/// The catalog file beside `pack.json`.
pub const MATERIALS_FILE: &str = "materials.json";
/// The key that holds the format version of a material catalog.
pub const MATERIALS_KEY: &str = "gamecraft_materials";
/// The version of the material catalog's format this engine reads (`gamecraft_materials`).
pub const MATERIALS_VERSION: u32 = 1;

/// The material catalog's format: its version key, the version this engine reads
/// ([`MATERIALS_VERSION`]) and the steps from older versions: none, since every file ever
/// written is version 1. A file without the key is version 1 too (`docs/design/formats.md`).
pub const MATERIALS_FORMAT: Format = Format {
    kind: "a material catalog",
    key: MATERIALS_KEY,
    current: MATERIALS_VERSION,
    steps: &[],
};

/// A pack's materials by name, each with the fields of an entry of a world's `materials`.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct MaterialCatalog {
    /// The materials, at most [`gamecraft_world::limits::MAX_MATERIALS`].
    pub materials: BTreeMap<String, Material>,
}

/// The catalog file as it is read: each material as its own JSON text, so that one that does
/// not read is named.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogFile<'a> {
    #[serde(default, rename = "gamecraft_materials")]
    _version: Option<Value>,
    #[serde(default, borrow)]
    materials: BTreeMap<String, &'a serde_json::value::RawValue>,
}

/// Reads only the format version of a catalog, ignoring everything else.
#[derive(Deserialize)]
struct VersionProbe {
    #[serde(default, deserialize_with = "gamecraft_world::format::present")]
    gamecraft_materials: Option<Value>,
}

impl MaterialCatalog {
    /// Parses a catalog, naming its file and what is wrong. The format version comes first
    /// ([`MATERIALS_FORMAT`]): a file of a newer version is refused as such, never as an unknown
    /// field. The values are checked where the packs are layered ([`layered`]): an effect may
    /// name a preset of an earlier pack.
    pub fn parse(text: &str, file: &str) -> Result<Self, ProjectError> {
        let bad = |why: String| {
            ProjectError::in_file(file, format!("not a valid material catalog: {why}"))
        };
        // The typed reader takes a list for the fields in their order.
        if !text.trim_start().starts_with('{') {
            return Err(bad("it holds no JSON object".to_owned()));
        }
        let probe: VersionProbe = serde_json::from_str(text).map_err(|e| bad(e.to_string()))?;
        let version = MATERIALS_FORMAT
            .check(probe.gamecraft_materials.as_ref())
            .map_err(|e| ProjectError::in_file(file, e))?;
        if let Read::Older(from) = version {
            return Err(bad(format!("version {from} has no steps to this one")));
        }
        let raw: CatalogFile<'_> = serde_json::from_str(text).map_err(|e| bad(e.to_string()))?;
        let materials = raw
            .materials
            .into_iter()
            .map(|(name, entry)| {
                let material = serde_json::from_str(entry.get())
                    .map_err(|e| ProjectError::in_file(file, format!("materials.{name}: {e}")))?;
                Ok((name, material))
            })
            .collect::<Result<_, ProjectError>>()?;
        Ok(MaterialCatalog { materials })
    }

    /// The text of the file that gives these materials.
    pub(crate) fn to_text(materials: &BTreeMap<String, Material>) -> Result<String, ProjectError> {
        #[derive(Serialize)]
        struct File<'a> {
            gamecraft_materials: u32,
            materials: &'a BTreeMap<String, Material>,
        }
        crate::text::pretty_typed(&File {
            gamecraft_materials: MATERIALS_VERSION,
            materials,
        })
    }
}

/// The materials of the packs' catalogs, in load order: a later one stands in for an earlier
/// one of its name.
pub(crate) fn layered<'a>(
    packs: impl Iterator<Item = &'a MaterialCatalog>,
) -> BTreeMap<String, Material> {
    packs
        .flat_map(|pack| &pack.materials)
        .map(|(name, material)| (name.clone(), material.clone()))
        .collect()
}

/// Checks the layered materials beside the packs' effect presets.
pub(crate) fn check(
    materials: &BTreeMap<String, Material>,
    presets: &[EffectPreset],
) -> Result<(), ProjectError> {
    validate_material_catalog(materials, presets)
        .map_err(|e| ProjectError::in_file(MATERIALS_FILE, e.to_string()))
}

/// `world` with the materials of its packs written among its own, for a file that is read
/// without them: the file opens, and what it holds stops what it stopped. An entry of the
/// world's own stays as it is, but for an effect that names a pack's preset: it is written as
/// the same effect over one of the engine's. The world itself when no pack gives a material.
pub fn standalone(world: &World) -> Cow<'_, World> {
    if world.pack_materials().is_empty() {
        return Cow::Borrowed(world);
    }
    let mut alone = world.clone();
    for (name, material) in world.pack_materials() {
        if !alone.materials.contains_key(name) {
            alone.materials.insert(name.clone(), material.clone());
        }
    }
    for material in alone.materials.values_mut() {
        if let Some(effect) = &mut material.effect
            && let Some(preset) = world.effect_preset(&effect.preset)
            && preset.pack != EFFECT_PRESET_ENGINE
            && let Ok(Some(emitter)) = world.resolve_effect(effect)
            && let Some(own) = crate::effects::over_an_engine_preset(&emitter)
        {
            *effect = own;
        }
    }
    Cow::Owned(alone)
}
