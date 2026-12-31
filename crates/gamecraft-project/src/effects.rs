//! A pack's effect presets: the `effects.json` beside `pack.json` (`docs/design/effects.md`,
//! *A pack's own presets*).
//!
//! A preset is an id over an effect: a base preset (one of the engine's, or one that is
//! already there: an earlier pack's, or an earlier entry of the same file) with fields given
//! over it. Layered by id as a prefab or a graph is: a later pack's preset of the id of an
//! earlier one's, or of one of the engine's own, stands in its place, and `{"id", "removed":
//! true}` takes an earlier pack's away (never one of the engine's: those are overridden
//! instead). [`layer`] resolves the chain, pack by pack and entry by entry, so nothing can
//! build on itself, and hands each preset over as an emitter whole.

use std::collections::BTreeMap;

use gamecraft_world::format::{Format, Read};
use gamecraft_world::{
    Effect, EffectPreset, Emission, Emitter, is_preset_id, preset, preset_names,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::PackSource;
use crate::ProjectError;

/// The catalog file beside `pack.json`.
pub const EFFECTS_FILE: &str = "effects.json";
/// The key that holds the format version of an effect preset catalog.
pub const EFFECTS_KEY: &str = "gamecraft_effects";
/// The version of the effect preset catalog's format this engine reads (`gamecraft_effects`).
pub const EFFECTS_VERSION: u32 = 1;

/// The effect preset catalog's format: its version key, the version this engine reads
/// ([`EFFECTS_VERSION`]) and the steps from older versions. Every file ever written is
/// version 1, so there are no steps; a file without the key is version 1 too
/// (`docs/design/formats.md`). The engine never writes the file: a pack brings it.
pub const EFFECTS_FORMAT: Format = Format {
    kind: "an effect preset catalog",
    key: EFFECTS_KEY,
    current: EFFECTS_VERSION,
    steps: &[],
};

/// The most presets a pack lists: the world's limit
/// ([`gamecraft_world::limits::EFFECT_PRESETS_MAX`]).
pub const EFFECT_PRESETS_MAX: usize = gamecraft_world::limits::EFFECT_PRESETS_MAX;

/// One named preset of a pack: an id over an effect, or a removal.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresetEntry {
    /// Its id, a plain name: it stands in for a preset of the same id that is already there.
    pub id: String,
    /// `true`: the preset `id` of an earlier pack is taken away. The entry holds nothing else.
    #[serde(default)]
    pub removed: bool,
    /// The effect it is: `preset` names its base (always given in a file: a preset says what
    /// it builds on) and every other field is given over it, as an `effect` component writes
    /// them. Its `offset_m` stays 0: a preset has no place of
    /// its own (what names it gives the place).
    #[serde(default)]
    pub effect: Effect,
}

impl PresetEntry {
    /// The removal of the preset `id`.
    pub fn removal(id: &str) -> PresetEntry {
        PresetEntry {
            id: id.to_owned(),
            removed: true,
            effect: Effect::default(),
        }
    }

    /// Where the entry is, for errors: `presets[2] ("campfire")`.
    fn at(&self, index: usize) -> String {
        format!("presets[{index}] ({:?})", self.id)
    }
}

/// A pack's effect presets, in the order of its file.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectCatalog {
    /// The presets, each with a unique id, at most [`EFFECT_PRESETS_MAX`] of them.
    #[serde(default)]
    pub presets: Vec<PresetEntry>,
}

/// The catalog file as the typed reader finds it: the format version's key and the presets,
/// each read from its own text so that an entry that does not read is named by its place.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogFile<'a> {
    #[serde(default, deserialize_with = "gamecraft_world::format::present")]
    gamecraft_effects: Option<Value>,
    #[serde(default, borrow)]
    presets: Vec<&'a serde_json::value::RawValue>,
}

/// Reads only the format version of a catalog, ignoring everything else.
#[derive(Deserialize)]
struct VersionProbe {
    #[serde(default, deserialize_with = "gamecraft_world::format::present")]
    gamecraft_effects: Option<Value>,
}

impl EffectCatalog {
    /// Parses and checks a catalog, naming its file, the preset and the field. The format
    /// version comes first ([`EFFECTS_FORMAT`]): a file of another version is refused as such,
    /// never as an unknown field, and a file without the key is version 1. A file the typed
    /// reader cannot read is refused by its version first when that is what is wrong with it.
    pub fn parse(text: &str, file: &str) -> Result<Self, ProjectError> {
        let raw: CatalogFile<'_> = match serde_json::from_str(text) {
            Ok(raw) => raw,
            Err(e) => return Self::refused(text, file, e),
        };
        if let Read::Older(from) = read_version(raw.gamecraft_effects.as_ref(), file)? {
            return Self::brought_up(text, file, from);
        }
        let mut presets = Vec::with_capacity(raw.presets.len());
        for (index, entry) in raw.presets.iter().enumerate() {
            presets.push(read_entry(entry.get(), file, index)?);
        }
        let catalog = EffectCatalog { presets };
        catalog
            .validate()
            .map_err(|e| ProjectError::in_file(file, e))?;
        Ok(catalog)
    }

    /// Why a catalog the typed reader cannot read is refused: its format version, when that
    /// is what is wrong with it (a newer file, a value that is not a version; an older one is
    /// brought up), else the reader's own sentence.
    fn refused(text: &str, file: &str, error: serde_json::Error) -> Result<Self, ProjectError> {
        if let Ok(probe) = serde_json::from_str::<VersionProbe>(text)
            && let Read::Older(from) = read_version(probe.gamecraft_effects.as_ref(), file)?
        {
            return Self::brought_up(text, file, from);
        }
        Err(ProjectError::in_file(
            file,
            format!("not a valid effect preset catalog: {error}"),
        ))
    }

    /// The entry `id`, if the pack has it.
    pub fn get(&self, id: &str) -> Option<&PresetEntry> {
        self.presets.iter().find(|p| p.id == id)
    }

    /// Checks the count, the ids and every field of every entry: the ranges a command checks
    /// (`Effect::check`), a base that is a plain name, and no place of its own. A base that
    /// is not one of the engine's may be another pack's: [`layer`] finds it when the packs
    /// are read together.
    pub fn validate(&self) -> Result<(), String> {
        if self.presets.len() > EFFECT_PRESETS_MAX {
            return Err(format!(
                "presets lists more than {EFFECT_PRESETS_MAX} entries"
            ));
        }
        let mut ids = BTreeMap::new();
        for (index, entry) in self.presets.iter().enumerate() {
            if !is_preset_id(&entry.id) {
                return Err(format!(
                    "{}: the id must be 1 to {} ASCII letters, digits, `-` and `_`, and not \
                     \"none\"",
                    entry.at(index),
                    gamecraft_world::limits::EFFECT_PRESET_ID_CHARS
                ));
            }
            if let Some(first) = ids.insert(entry.id.clone(), index) {
                return Err(format!(
                    "{}: the id is already presets[{first}] of this file",
                    entry.at(index)
                ));
            }
            if entry.removed {
                if entry.effect != Effect::default() {
                    return Err(format!(
                        "{}: a removal is exactly {{\"id\": {:?}, \"removed\": true}}",
                        entry.at(index),
                        entry.id
                    ));
                }
                continue;
            }
            let at = entry.at(index);
            if entry.effect.offset_m.iter().any(|c| *c != 0.0) {
                return Err(format!(
                    "{at}: a preset has no place of its own: `offset_m` stays [0, 0, 0] (what \
                     names the preset gives the place)"
                ));
            }
            if !is_preset_id(&entry.effect.preset) {
                return Err(format!(
                    "{at}: `preset` is {:?}; {}",
                    entry.effect.preset,
                    unknown_base_expected()
                ));
            }
            // The fields over the base: the ranges a command checks, under the entry's name.
            entry.effect.check(&at).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// A catalog of an older format version, brought up on read: the whole file as a value,
    /// the format's steps ([`EFFECTS_FORMAT`]), then read again as the current version. No
    /// version older than the one this engine reads exists, so no file takes this path today.
    fn brought_up(text: &str, file: &str, from: u32) -> Result<Self, ProjectError> {
        let bad = |why: String| {
            ProjectError::in_file(file, format!("not a valid effect preset catalog: {why}"))
        };
        let value: Value = serde_json::from_str(text).map_err(|e| bad(e.to_string()))?;
        let Value::Object(mut map) = value else {
            return Err(bad(format!("a catalog is an object, not {value}")));
        };
        EFFECTS_FORMAT
            .migrate(&mut map, from)
            .map_err(|e| ProjectError::in_file(file, e))?;
        let text = Value::Object(map).to_string();
        Self::parse(&text, file)
    }
}

/// One entry of the file, `presets[index]`, read from its own text: an object with an `id`
/// and either `removed: true` alone or the fields of an effect. An unknown field names the
/// file, the entry and the field.
fn read_entry(text: &str, file: &str, index: usize) -> Result<PresetEntry, ProjectError> {
    let mut value: Value = serde_json::from_str(text)
        .map_err(|e| ProjectError::in_file(file, format!("presets[{index}]: {e}")))?;
    let Value::Object(map) = &mut value else {
        return Err(ProjectError::in_file(
            file,
            format!("presets[{index}]: a preset is an object, not {value}"),
        ));
    };
    let id = match map.remove("id") {
        Some(Value::String(id)) => id,
        Some(other) => {
            return Err(ProjectError::in_file(
                file,
                format!("presets[{index}]: `id` is {other}; it must be a name"),
            ));
        }
        None => {
            return Err(ProjectError::in_file(
                file,
                format!("presets[{index}]: `id` is missing; every preset has one"),
            ));
        }
    };
    let removed = match map.remove("removed") {
        None | Some(Value::Bool(false)) => false,
        Some(Value::Bool(true)) => true,
        Some(other) => {
            return Err(ProjectError::in_file(
                file,
                format!(
                    "{file}: presets[{index}] ({id:?}): `removed` is {other}; it is true or left \
                     out"
                ),
            ));
        }
    };
    if removed {
        let entry = PresetEntry::removal(&id);
        if !map.is_empty() {
            return Err(ProjectError::in_file(
                file,
                format!(
                    "presets[{index}] ({id:?}): a removal is exactly {{\"id\": {id:?}, \"removed\": \
                     true}}, but it also has {}",
                    map.keys()
                        .map(|k| format!("`{k}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            ));
        }
        return Ok(entry);
    }
    if !map.contains_key("preset") {
        return Err(ProjectError::in_file(
            file,
            format!(
                "presets[{index}] ({id:?}): `preset` is missing; it names the preset this one \
                 builds on (smoke, dust, sparks, splash, or one that is already here)"
            ),
        ));
    }
    let effect: Effect = match serde_json::from_value(Value::Object(map.clone())) {
        Ok(effect) => effect,
        Err(e) => return Err(entry_error(file, index, &id, e)),
    };
    Ok(PresetEntry {
        id,
        removed: false,
        effect,
    })
}

/// The reader's sentence for an entry, naming the file, the entry and the field: an unknown
/// field says what a preset holds.
fn entry_error(file: &str, index: usize, id: &str, e: serde_json::Error) -> ProjectError {
    let text = e.to_string();
    let shown = match text.strip_prefix("unknown field `") {
        Some(rest) => {
            let field = rest.split('`').next().unwrap_or("");
            format!(
                "unknown field `{field}`; a preset is an `id` and the fields of an effect: its \
                 `preset` and what is given over it (count, per_s, duration_s, lifetime_s, \
                 speed_mps, spread_deg, direction, shape, radius_m, box_m, angle_deg, gravity, \
                 drag, wind, size_m, color, spin_degps, blend, sprite, lit, seed)"
            )
        }
        None => text,
    };
    ProjectError::in_file(file, format!("presets[{index}] ({id:?}): {shown}"))
}

/// What an error says of a base that is none of the engine's: their names.
fn unknown_base_expected() -> String {
    let names: Vec<String> = preset_names().iter().map(|n| format!("\"{n}\"")).collect();
    format!(
        "it must name a preset that is already there: one of the engine's ({}) or one of an \
         earlier pack's or an earlier entry of this file",
        names.join(", ")
    )
}

/// The presets of the packs' catalogs, layered in load order: an entry builds on the preset
/// its `preset` names as it stands at that point (the engine's, an earlier pack's or an
/// earlier entry's), a preset of the id of one that is already there replaces it, and a
/// removal takes an earlier pack's away. An entry whose base is not there, or that removes
/// one of the engine's, is an error naming the pack's file and the entry.
pub fn layer(
    catalogs: &[(String, String, EffectCatalog)],
) -> Result<Vec<EffectPreset>, ProjectError> {
    let mut merged: BTreeMap<String, EffectPreset> = BTreeMap::new();
    for (pack, file, catalog) in catalogs {
        for (index, entry) in catalog.presets.iter().enumerate() {
            let at = || format!("{file}: {}", entry.at(index));
            if entry.removed {
                if preset(&entry.id).is_some() {
                    return Err(ProjectError::new(format!(
                        "{}: the engine's presets are not removed; give a preset of the same \
                         id to change what it lets out",
                        at()
                    )));
                }
                merged.remove(&entry.id);
                continue;
            }
            let base = merged
                .get(&entry.effect.preset)
                .map(|p| p.emitter.clone())
                .or_else(|| preset(&entry.effect.preset));
            let Some(base) = base else {
                return Err(ProjectError::new(format!(
                    "{}: `preset` is {:?}; {}",
                    at(),
                    entry.effect.preset,
                    unknown_base_expected()
                )));
            };
            let resolved =
                entry
                    .effect
                    .resolve_with(move |_| Some(base))
                    .map_err(|(field, expected)| {
                        ProjectError::new(format!("{}: `{field}`: {expected}", at()))
                    })?;
            let Some(emitter) = resolved else {
                return Err(ProjectError::new(format!(
                    "{}: `preset` is \"none\"; a preset is an emitter, not none",
                    at()
                )));
            };
            merged.insert(
                entry.id.clone(),
                EffectPreset::new(&entry.id, pack, emitter),
            );
        }
    }
    Ok(merged.into_values().collect())
}

/// One `effects.json` that gives the layered `presets` ([`layer`]) again: each as the fields
/// that differ from one of the engine's presets.
pub(crate) fn text_of(presets: &[EffectPreset]) -> Result<String, ProjectError> {
    #[derive(Serialize)]
    struct Entry<'a> {
        id: &'a str,
        /// Said here: an effect leaves the preset it takes by default out.
        #[serde(rename = "preset")]
        base: String,
        #[serde(flatten)]
        effect: Effect,
    }
    #[derive(Serialize)]
    struct File<'a> {
        gamecraft_effects: u32,
        presets: Vec<Entry<'a>>,
    }
    let Some((name, base)) = base_preset() else {
        return Err(ProjectError::new(
            "no preset of the engine lets out without an end",
        ));
    };
    // Every preset of the packs stands on the engine's own `name`, so one of that id, which
    // the others would build on, comes last.
    let (own, others): (Vec<_>, Vec<_>) = presets.iter().partition(|p| p.id == name);
    let presets = others.into_iter().chain(own).map(|given| Entry {
        id: &given.id,
        base: name.to_string(),
        effect: difference(&base, &given.emitter),
    });
    crate::text::pretty_typed(&File {
        gamecraft_effects: EFFECTS_VERSION,
        presets: presets.collect(),
    })
}

/// The engine's preset every other emitter can be written over: an override gives an emitter an
/// end, and nothing takes one away, so it has none.
fn base_preset() -> Option<(&'static str, Emitter)> {
    preset_names()
        .into_iter()
        .filter_map(|name| Some((name, preset(name)?)))
        .find(|(_, emitter)| emitter.duration_s.is_none())
}

/// The effect that is `emitter`, written over one of the engine's presets.
pub(crate) fn over_an_engine_preset(emitter: &Emitter) -> Option<Effect> {
    let (name, base) = base_preset()?;
    Some(Effect {
        preset: name.to_owned(),
        ..difference(&base, emitter)
    })
}

/// The effect that makes `to` of the emitter `base`: its preset is left to who writes it.
fn difference(base: &Emitter, to: &Emitter) -> Effect {
    fn set<T: PartialEq + Clone>(base: &T, to: &T) -> Option<T> {
        (base != to).then(|| to.clone())
    }
    let (count, per_s) = match to.emission {
        _ if to.emission == base.emission => (None, None),
        Emission::Burst { count } => (Some(count), None),
        Emission::Rate { per_s } => (None, Some(per_s)),
    };
    Effect {
        shape: set(&base.shape, &to.shape),
        radius_m: set(&base.radius_m, &to.radius_m),
        box_m: set(&base.box_m, &to.box_m),
        angle_deg: set(&base.angle_deg, &to.angle_deg),
        direction: set(&base.direction, &to.direction),
        count,
        per_s,
        duration_s: to.duration_s,
        lifetime_s: set(&base.lifetime_s, &to.lifetime_s),
        speed_mps: set(&base.speed_mps, &to.speed_mps),
        spread_deg: set(&base.spread_deg, &to.spread_deg),
        gravity: set(&base.gravity, &to.gravity),
        drag: set(&base.drag, &to.drag),
        wind: set(&base.wind, &to.wind),
        size_m: set(&base.size_m, &to.size_m),
        color: set(&base.color, &to.color),
        spin_degps: set(&base.spin_degps, &to.spin_degps),
        blend: set(&base.blend, &to.blend),
        sprite: set(&base.sprite, &to.sprite),
        lit: set(&base.lit, &to.lit),
        seed: set(&base.seed, &to.seed),
        ..Effect::default()
    }
}

/// The presets of the `effects.json` files of `packs`, in the load order `order` gives:
/// each catalog read and checked on its own (an error names its file), then [`layer`]ed. A
/// pack without the file gives none.
pub fn of_packs(
    packs: &BTreeMap<String, PackSource>,
    order: &[String],
) -> Result<Vec<EffectPreset>, ProjectError> {
    let mut catalogs = Vec::with_capacity(order.len());
    for id in order {
        let Some(source) = packs.get(id) else {
            return Err(ProjectError::new(format!("the pack `{id}` is missing")));
        };
        let Some(text) = source.files.get(EFFECTS_FILE) else {
            continue;
        };
        let file = format!("{}/{EFFECTS_FILE}", source.location);
        let catalog = EffectCatalog::parse(text, &file)?;
        catalogs.push((id.clone(), file, catalog));
    }
    layer(&catalogs)
}

/// The version of a catalog, read before anything else of it ([`EFFECTS_FORMAT`]): `version`
/// is what its `gamecraft_effects` holds, `None` when the file has no such key (version 1).
fn read_version(version: Option<&Value>, file: &str) -> Result<Read, ProjectError> {
    EFFECTS_FORMAT
        .check(version)
        .map_err(|e| ProjectError::in_file(file, e))
}
