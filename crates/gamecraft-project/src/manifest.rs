//! `pack.json`, the manifest of a pack, and the order packs load in. The sound samples a pack
//! gives are named in it (`Sounds`: `docs/design/sound.md`, *The samples a pack gives*), and
//! so are its map sheets (`maps`: [`MapSheet`], `docs/design/map.md`) and the fonts of its
//! interface (`fonts`: [`FontSpec`], `docs/design/ui.md`, *Fonts*).

use crate::ProjectError;
use crate::fonts::FontSpec;
use crate::hud::HudSpec;
use crate::map::MapSheet;
use crate::paths::is_plain_name;
use crate::sound_events::{AmbienceLayer, SoundEvent};
use gamecraft_world::format::{Format, with_unknown_key_hint};
use serde::{Deserialize, Deserializer, Serialize, de};
use serde_json::Value;
use std::collections::BTreeMap;

/// The version of the `pack.json` format this crate reads and writes (`gamecraft_pack`).
pub const PACK_FORMAT: u32 = 1;

/// The `pack.json` format: its version key, the version this engine writes
/// ([`PACK_FORMAT`]) and the steps from older versions. Every file ever written is version
/// 1, so there are no steps; a file without the key is version 1 too
/// (`docs/design/formats.md`).
pub const MANIFEST_FORMAT: Format = Format {
    kind: "a pack manifest",
    key: "gamecraft_pack",
    current: PACK_FORMAT,
    steps: &[],
};

/// Most packs one project loads, itself and its dependencies together.
pub const MAX_PACKS: usize = 64;

/// The manifest of a pack (`pack.json`). A game is a pack with `worlds`; a mod is a pack that
/// depends on the game and changes it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// The format version, [`PACK_FORMAT`].
    pub gamecraft_pack: u32,
    /// The pack's id: 1 to 64 ASCII letters, digits, `-` and `_`. Other packs depend on it by
    /// this id.
    pub id: String,
    /// The pack's name for people. Default empty.
    #[serde(default)]
    pub name: String,
    /// The pack's version, as text (`0.1.0`). Default `0.1.0`.
    #[serde(default = "default_version")]
    pub version: String,
    /// The packs this one is layered over, in the order given. Default none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub depends: Vec<Dependency>,
    /// The worlds this pack brings (folders under `worlds/`). Default none.
    #[serde(default)]
    pub worlds: Vec<String>,
    /// The licence of the pack's content (an SPDX id). Default none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// Who made it. Default none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub authors: Vec<String>,
    /// The sound samples and sound events the pack gives, by path under its `assets/`.
    /// Default none: the window then sounds its own samples.
    #[serde(default, skip_serializing_if = "Sounds::is_empty")]
    pub sounds: Sounds,
    /// The map sheets the pack gives (`docs/design/map.md`, *The data*): an image under its
    /// `assets/` and the transform and grid that relate it to the world. Default none.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "deserialize_maps"
    )]
    pub maps: Vec<MapSheet>,
    /// The HUD profiles the pack gives and the one a window starts with
    /// (`docs/design/hud.md`): `{"profiles": ["hud/realistic.json"], "default": "realistic"}`.
    /// Default none: a window then draws the built-in profile.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_hud",
        serialize_with = "serialize_hud"
    )]
    pub hud: Option<HudSpec>,
    /// The pack's icon: a PNG under its `assets/`, an asset with its record like any other,
    /// shown where a game of this pack is listed (the AppImage and the desktop file of an
    /// export, `docs/releasing.md`, *Exporting a game*). Default none: the engine's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// The fonts of the pack's interface (`docs/design/ui.md`, *Fonts*): the body's and the
    /// titles', by the id of a font file under its `assets/fonts/`
    /// (`{"body": "round", "title": "round-bold"}`). Default none: the engine's fonts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fonts: Option<FontSpec>,
    /// The assets a script of the pack comes to name by a name it makes up: files under its
    /// `assets/`, or folders of them (ending in `/`), which nothing else in the pack names. An
    /// export copies them (`docs/design/projects.md`, *An export*). Default none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub named_in_play: Vec<String>,
    /// What the player's settings are in this game until the player chooses, by name
    /// (`{"optic_sensitivity": 0.5}`; [`crate::player::read_defaults`],
    /// `docs/design/locale.md`, *A game's own defaults*). Default none.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub settings: BTreeMap<String, Value>,
}

/// Most entries of [`Manifest::named_in_play`]: a folder is one.
pub const MAX_NAMED_IN_PLAY: usize = 256;

/// Reads `hud` through [`HudSpec::from_value`], whose errors name the field.
fn deserialize_hud<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<HudSpec>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    if value.is_null() {
        return Ok(None);
    }
    HudSpec::from_value(&value)
        .map(Some)
        .map_err(de::Error::custom)
}

fn serialize_hud<S: serde::Serializer>(
    hud: &Option<HudSpec>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match hud {
        Some(spec) => serde::Serialize::serialize(&spec.to_value(), serializer),
        None => serializer.serialize_none(),
    }
}

/// Reads `maps`: each sheet through [`MapSheet`]'s own rules, an error naming `maps[i]` and the
/// sheet's field (`maps[0].grid.figures`), as the lists of `Sounds` are named.
fn deserialize_maps<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<MapSheet>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    let Value::Array(sheets) = value else {
        return Err(de::Error::custom(
            "maps must be a list of sheets, each {\"name\", \"image\", \"world_to_image\", \
             \"grid\"}",
        ));
    };
    sheets
        .into_iter()
        .enumerate()
        .map(|(i, sheet)| {
            MapSheet::from_at(&sheet, &format!("maps[{i}]")).map_err(de::Error::custom)
        })
        .collect()
}

/// Most map sheets one pack declares.
pub const MAX_MAPS: usize = 16;

/// Most entries of each list of [`Sounds`].
pub const MAX_SOUND_ENTRIES: usize = 64;
/// Most miss distances a calibre's cracks name.
pub const MAX_CRACK_SAMPLES: usize = 16;

/// The sound a pack gives (`docs/design/sound.md`, *The samples a pack gives* and *Layers*):
/// events as layers the window mixes, and the first cut's one sample per blast band, crack
/// miss distance, step and impact. Every path is under the pack's `assets/` and names a
/// `.wav` or an `.ogg` (Vorbis).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sounds {
    /// Sound events by name (`rifle.shot`, `crack.5.56`, `impact.concrete`): what a launcher's
    /// `sound_event` names, played as layers. A kind with an event of the pack plays that;
    /// else the one sample of this manifest's older lists.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub events: BTreeMap<String, SoundEvent>,
    /// The gain that undoes a file's normalisation, by path under `assets/`, for the files of
    /// `events` that say none of their own. A file's own `gain_db` wins.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub file_gain_db: BTreeMap<String, f64>,
    /// The muzzle blast of a launcher whose weapon is the model `model` (the asset of the
    /// first model mounted on a character, or of a launcher that is no character), at up to
    /// 50 m, 500 m and farther. An entry without a `model` is for every other launcher.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blast: Vec<BlastSamples>,
    /// The crack of the rounds of a calibre (`diameter_mm`), at the miss distances given. An
    /// entry without a calibre is for every other round.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub crack: Vec<CrackSamples>,
    /// A step, whatever the surface.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
    /// An impact, whatever the material.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub impact: Option<String>,
    /// The ambience: beds played in a loop, heard by the world's weather and the listener's
    /// audio zone (`docs/design/sound.md`, *Ambience*). The window plays them; no state hash
    /// holds them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ambience: Vec<AmbienceLayer>,
}

/// The blasts of one weapon: a sample for each distance band.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlastSamples {
    /// The weapon's model, a path under `assets/` as an entity's `model` names it. Left out:
    /// the default of every launcher whose weapon has no entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Within 50 m of the muzzle.
    pub near: String,
    /// Within 500 m.
    pub middle: String,
    /// Farther.
    pub far: String,
}

/// The cracks of one calibre: a sample at each of the miss distances given.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrackSamples {
    /// The calibre in millimetres, as a launcher's `diameter_mm`. Left out: the default of
    /// every round whose calibre has no entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diameter_mm: Option<f64>,
    /// The samples by the miss distance they were recorded at; the one nearest to a crack's
    /// `miss_m` is played.
    pub samples: Vec<CrackAtMiss>,
}

/// A crack sample and the miss distance it is for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrackAtMiss {
    /// How far the round passed from the ear, metres, above 0.
    pub miss_m: f64,
    /// The sample, under `assets/`.
    pub file: String,
}

impl Sounds {
    /// Checks the samples: every path under `assets/` and a `.wav` or an `.ogg`, every
    /// model under `assets/`, each list within its cap, and a miss distance above 0.
    pub fn validate(&self) -> Result<(), String> {
        for (i, blast) in self.blast.iter().enumerate() {
            if self.blast.len() > MAX_SOUND_ENTRIES {
                return Err(format!(
                    "sounds.blast lists more than {MAX_SOUND_ENTRIES} weapons"
                ));
            }
            if let Some(model) = &blast.model {
                check_asset_path(model, &format!("sounds.blast[{i}].model"))?;
            }
            for band in ["near", "middle", "far"] {
                let path = match band {
                    "near" => &blast.near,
                    "middle" => &blast.middle,
                    _ => &blast.far,
                };
                check_sample_path(path, &format!("sounds.blast[{i}].{band}"))?;
            }
        }
        for (i, crack) in self.crack.iter().enumerate() {
            if self.crack.len() > MAX_SOUND_ENTRIES {
                return Err(format!(
                    "sounds.crack lists more than {MAX_SOUND_ENTRIES} calibres"
                ));
            }
            if let Some(diameter) = crack.diameter_mm
                && !(diameter.is_finite() && diameter > 0.0)
            {
                return Err(format!(
                    "sounds.crack[{i}].diameter_mm is {diameter}; it must be a number of \
                     millimetres above 0, or left out"
                ));
            }
            if crack.samples.is_empty() {
                return Err(format!(
                    "sounds.crack[{i}].samples is empty: give a sample at a miss distance"
                ));
            }
            if crack.samples.len() > MAX_CRACK_SAMPLES {
                return Err(format!(
                    "sounds.crack[{i}].samples lists more than {MAX_CRACK_SAMPLES} miss \
                     distances"
                ));
            }
            for (j, at) in crack.samples.iter().enumerate() {
                if !(at.miss_m.is_finite() && at.miss_m > 0.0) {
                    return Err(format!(
                        "sounds.crack[{i}].samples[{j}].miss_m is {}; it must be a number of \
                         metres above 0",
                        at.miss_m
                    ));
                }
                check_sample_path(&at.file, &format!("sounds.crack[{i}].samples[{j}].file"))?;
            }
        }
        for (field, path) in [("sounds.step", &self.step), ("sounds.impact", &self.impact)] {
            if let Some(path) = path {
                check_sample_path(path, field)?;
            }
        }
        self.validate_events()?;
        self.validate_ambience()
    }

    /// Every file named, in the order of the manifest, each once.
    pub fn paths(&self) -> Vec<&str> {
        let mut out = Vec::new();
        for blast in &self.blast {
            out.extend([&blast.near, &blast.middle, &blast.far].map(String::as_str));
        }
        for crack in &self.crack {
            out.extend(crack.samples.iter().map(|at| at.file.as_str()));
        }
        out.extend(self.step.as_deref());
        out.extend(self.impact.as_deref());
        out.extend(self.event_paths());
        out.extend(self.ambience_paths());
        out.sort();
        out.dedup();
        out
    }

    /// Whether this names no sample at all, which no `pack.json` writes.
    pub fn is_empty(&self) -> bool {
        self.blast.is_empty()
            && self.crack.is_empty()
            && self.step.is_none()
            && self.impact.is_none()
            && self.events.is_empty()
            && self.file_gain_db.is_empty()
            && self.ambience.is_empty()
    }
}

/// A path under a pack's `assets/`, as a manifest names one: it starts with `assets/`, climbs
/// nowhere (`..`), has no backslash, no empty part and no trailing slash.
fn check_asset_path(path: &str, field: &str) -> Result<(), String> {
    let plain = "a path under the pack's assets/ folder, like assets/sounds/shot.wav";
    let bad = |why: &str| Err(format!("{field} is {path:?}: {why}; it must be {plain}"));
    if !path.starts_with("assets/") {
        return bad("it does not start with assets/");
    }
    if path.contains('\\') || path.contains("//") || path.ends_with('/') {
        return bad("it has a backslash, an empty part or a trailing slash");
    }
    if path
        .split('/')
        .any(|part| part.is_empty() || part == ".." || part == ".")
    {
        return bad("it climbs out of the pack or has an empty part");
    }
    Ok(())
}

/// A sample file under `assets/`: [`check_asset_path`], and a `.wav` or an `.ogg`.
pub(crate) fn check_sample_path(path: &str, field: &str) -> Result<(), String> {
    check_asset_path(path, field)?;
    let lower = path.to_ascii_lowercase();
    if !(lower.ends_with(".wav") || lower.ends_with(".ogg")) {
        return Err(format!(
            "{field} is {path:?}: a sample is a .wav or an .ogg (Vorbis) file"
        ));
    }
    Ok(())
}

/// A pack another pack is layered over.
/// A pack another pack is layered over.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dependency {
    /// The pack's id.
    pub id: String,
    /// The versions that fit, as text (`>=0.1`); not checked yet. Default none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Where the pack's folder is, relative to the folder of the pack that depends on it.
    /// Default `packs/<id>` inside the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

fn default_version() -> String {
    "0.1.0".to_string()
}

impl Manifest {
    /// A manifest of a new pack with one world and no dependencies.
    pub fn new(id: &str, name: &str, worlds: Vec<String>) -> Manifest {
        Manifest {
            gamecraft_pack: PACK_FORMAT,
            id: id.to_string(),
            name: name.to_string(),
            version: default_version(),
            depends: Vec::new(),
            worlds,
            license: None,
            authors: Vec::new(),
            sounds: Sounds::default(),
            maps: Vec::new(),
            hud: None,
            icon: None,
            fonts: None,
            named_in_play: Vec::new(),
            settings: BTreeMap::new(),
        }
    }

    /// Reads and checks a `pack.json` (`file` names it in errors): the format version
    /// first (a file of another version is refused as such, never as a list of unknown
    /// keys, and one without the key is version 1), then a plain id, plain world names,
    /// dependencies with plain ids, none twice and not itself.
    pub fn parse(text: &str, file: &str) -> Result<Manifest, ProjectError> {
        let mut probe: serde_json::Value = serde_json::from_str(text).map_err(|e| {
            ProjectError::in_file(
                file,
                format!("not valid JSON: {e}; a pack.json is an object"),
            )
        })?;
        if let serde_json::Value::Object(map) = &mut probe {
            MANIFEST_FORMAT
                .read(map)
                .map_err(|e| ProjectError::in_file(file, e))?;
        }
        let manifest: Manifest = serde_json::from_value(probe).map_err(|e| {
            ProjectError::in_file(
                file,
                format!(
                    "not a valid pack.json: {}",
                    with_unknown_key_hint(e.to_string())
                ),
            )
        })?;
        manifest.validate(file)?;
        Ok(manifest)
    }

    /// Checks the rules of [`Manifest::parse`].
    pub fn validate(&self, file: &str) -> Result<(), ProjectError> {
        let plain = "1 to 64 ASCII letters, digits, `-` and `_`";
        if !is_plain_name(&self.id) {
            return Err(ProjectError::in_file(
                file,
                format!("the pack id {:?} is not a plain name: {plain}", self.id),
            ));
        }
        for (i, world) in self.worlds.iter().enumerate() {
            if !is_plain_name(world) {
                return Err(ProjectError::in_file(
                    file,
                    format!("worlds[{i}] {world:?} is not a plain name: {plain}"),
                ));
            }
            if self.worlds.iter().take(i).any(|w| w == world) {
                return Err(ProjectError::in_file(
                    file,
                    format!("the world {world:?} is listed twice in `worlds`"),
                ));
            }
        }
        for (i, dep) in self.depends.iter().enumerate() {
            if !is_plain_name(&dep.id) {
                return Err(ProjectError::in_file(
                    file,
                    format!("depends[{i}].id {:?} is not a plain name: {plain}", dep.id),
                ));
            }
            if dep.id == self.id {
                return Err(ProjectError::in_file(
                    file,
                    format!("the pack `{}` depends on itself", self.id),
                ));
            }
            if self.depends.iter().take(i).any(|d| d.id == dep.id) {
                return Err(ProjectError::in_file(
                    file,
                    format!("the pack `{}` is listed twice in `depends`", dep.id),
                ));
            }
        }
        if let Some(icon) = &self.icon {
            check_asset_path(icon, "icon").map_err(|what| ProjectError::in_file(file, what))?;
            if !icon.to_ascii_lowercase().ends_with(".png") {
                return Err(ProjectError::in_file(
                    file,
                    format!("icon is {icon:?}: an icon is a PNG inside assets/"),
                ));
            }
        }
        if self.named_in_play.len() > MAX_NAMED_IN_PLAY {
            return Err(ProjectError::in_file(
                file,
                format!(
                    "named_in_play lists {} files; it lists at most {MAX_NAMED_IN_PLAY}: a folder \
                     (assets/models/rocks/) is one",
                    self.named_in_play.len()
                ),
            ));
        }
        for (i, path) in self.named_in_play.iter().enumerate() {
            let whole = path.strip_suffix('/').unwrap_or(path);
            check_asset_path(whole, &format!("named_in_play[{i}]"))
                .map_err(|what| ProjectError::in_file(file, what))?;
        }
        if let Some(fonts) = &self.fonts {
            fonts
                .validate()
                .map_err(|what| ProjectError::in_file(file, what))?;
        }
        crate::player::read_defaults(&self.settings)
            .map_err(|what| ProjectError::in_file(file, what))?;
        self.sounds
            .validate()
            .map_err(|what| ProjectError::in_file(file, what))?;
        self.validate_maps()
            .map_err(|what| ProjectError::in_file(file, what))?;
        Ok(())
    }

    /// The icon's path inside `assets/` (`icon` without that folder), when the pack has one.
    pub fn icon_path(&self) -> Option<&str> {
        self.icon
            .as_deref()
            .and_then(|icon| icon.strip_prefix("assets/"))
    }

    /// Checks the map sheets: each a valid [`MapSheet`] whose image is a PNG or a JPEG inside
    /// the pack's `assets/`, their names apart from each other, at most [`MAX_MAPS`]. An
    /// error names the field (`maps[0].grid.figures`).
    pub fn validate_maps(&self) -> Result<(), String> {
        if self.maps.len() > MAX_MAPS {
            return Err(format!(
                "maps lists {} sheets; a pack declares at most {MAX_MAPS}",
                self.maps.len()
            ));
        }
        for (i, sheet) in self.maps.iter().enumerate() {
            sheet
                .validate()
                .map_err(|what| crate::map::under(&format!("maps[{i}]"), what))?;
            for (field, path) in sheet.image_paths() {
                let lower = path.to_ascii_lowercase();
                if !(lower.ends_with(".png") || lower.ends_with(".jpg") || lower.ends_with(".jpeg"))
                {
                    return Err(format!(
                        "maps[{i}].{field} is {path:?}: a sheet image must be a PNG or JPEG inside assets/"
                    ));
                }
            }
            if self
                .maps
                .iter()
                .take(i)
                .any(|other| other.name == sheet.name)
            {
                return Err(format!(
                    "maps[{i}].name is {:?}, declared twice in `maps`: a sheet's name tells \
                     the sheets apart",
                    sheet.name
                ));
            }
        }
        Ok(())
    }

    /// The images and fonts of the pack's map sheets, paths inside `assets/`, each once, in order.
    pub fn map_images(&self) -> Vec<&str> {
        let mut out: Vec<&str> = self
            .maps
            .iter()
            .flat_map(|m| {
                m.image_paths()
                    .map(|(_, path)| path)
                    .chain(m.font.as_ref().map(|f| f.image.as_str()))
            })
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// The manifest as the text of a `pack.json`: pretty, fields in a fixed order, a newline
    /// at the end.
    pub fn to_text(&self) -> Result<String, ProjectError> {
        crate::text::pretty_typed(self)
    }

    /// Adds a dependency on `id` at `path` (relative to this pack's folder), or changes the
    /// path of an existing one.
    pub fn add_dependency(&mut self, id: &str, path: &str) -> Result<(), ProjectError> {
        if !is_plain_name(id) {
            return Err(ProjectError::new(format!(
                "the pack id {id:?} is not a plain name: 1 to 64 ASCII letters, digits, `-` and `_`"
            )));
        }
        if id == self.id {
            return Err(ProjectError::new(format!(
                "the pack `{id}` cannot depend on itself"
            )));
        }
        match self.depends.iter_mut().find(|d| d.id == id) {
            Some(dep) => dep.path = Some(path.to_string()),
            None => self.depends.push(Dependency {
                id: id.to_string(),
                version: None,
                path: Some(path.to_string()),
            }),
        }
        Ok(())
    }
}

/// The order packs load in: every dependency before the packs that depend on it, `root`
/// last, dependencies in the order each manifest lists them.
///
/// A dependency that is not in `manifests` is an error naming the chain that needs it
/// (`mod -> game -> nature`), and so is a cycle (`a -> b -> a`), or more than [`MAX_PACKS`]
/// packs.
pub fn dependency_order(
    root: &str,
    manifests: &BTreeMap<String, Manifest>,
) -> Result<Vec<String>, ProjectError> {
    let mut order = Vec::new();
    let mut chain = Vec::new();
    visit(root, manifests, &mut chain, &mut order)?;
    Ok(order)
}

fn visit(
    id: &str,
    manifests: &BTreeMap<String, Manifest>,
    chain: &mut Vec<String>,
    order: &mut Vec<String>,
) -> Result<(), ProjectError> {
    if order.iter().any(|o| o == id) {
        return Ok(());
    }
    if let Some(start) = chain.iter().position(|c| c == id) {
        let mut cycle: Vec<&str> = chain.iter().skip(start).map(String::as_str).collect();
        cycle.push(id);
        return Err(ProjectError::new(format!(
            "the packs depend on each other in a cycle: {}; remove one of these dependencies",
            cycle.join(" -> ")
        )));
    }
    let Some(manifest) = manifests.get(id) else {
        let mut needed: Vec<&str> = chain.iter().map(String::as_str).collect();
        needed.push(id);
        return Err(ProjectError::new(format!(
            "the pack `{id}` is missing (needed by {}); give its folder with `path` in the \
             dependency, or put it in the project's packs/{id}",
            needed.join(" -> ")
        )));
    };
    if chain.len() >= MAX_PACKS || order.len() >= MAX_PACKS {
        return Err(ProjectError::new(format!(
            "a project loads at most {MAX_PACKS} packs"
        )));
    }
    chain.push(id.to_string());
    for dep in &manifest.depends {
        visit(&dep.id, manifests, chain, order)?;
    }
    chain.pop();
    order.push(id.to_string());
    Ok(())
}
