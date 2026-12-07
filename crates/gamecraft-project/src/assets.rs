//! Pack asset records: any licence for a game's own assets, CC0 and CC-BY for this
//! repository's (and OFL for a bitmap font image derived from an OFL font).
//!
//! An asset is a file under the pack's `assets/` folder. Each one has a record beside it,
//! `assets/<path>.license.json`: `{"license": <an SPDX id | "LicenseRef-<id>" | "proprietary">, "author", "source_url",
//! "title"?, "changes"?, "copyright"?}`. A game's own assets may carry any licence (a
//! decision of 2026-12-04): the engine writes the credit line of the three it knows, `CC0-1.0`,
//! `CC-BY-4.0` and `OFL-1.1` (fonts: bitmap font images and, in a pack's own, font files), and keeps any other id as the record writes
//! it. This repository itself holds only those three; a test of `gamecraft-project` enforces it
//! over the records under its root, no longer the loader. The files a `.gltf` model refers to
//! (its buffers and images) belong to the model and are covered by its record, except the
//! textures of the pack's texture store (`assets/textures/`, [`crate::textures`]): those are
//! assets of their own with a record each. Loading a pack refuses an asset without a record, a
//! record whose licence is not an id, a record without an author (or, unless it is proprietary,
//! a source), a record whose file does not exist, an asset path that is not a plain path and a
//! model that refers to a file that is missing, each with a sentence that names the file.

use crate::ProjectError;
use crate::model::{folder_of, references_with_fields, resolve_uri};
use crate::pack::PackSource;
use crate::textures::is_texture;
use gamecraft_world::format::Format;
use gamecraft_world::{is_asset_path, is_image_path, is_model_path};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The folder of a pack that holds its assets.
pub const ASSETS_DIR: &str = "assets";
/// What a licence record's file name adds to its asset's.
pub const RECORD_SUFFIX: &str = ".license.json";
/// Longest author, title or `changes` text of a record, in characters.
pub const MAX_RECORD_TEXT_CHARS: usize = 2000;
/// Longest licence id of a record, in characters.
pub const MAX_LICENSE_ID_CHARS: usize = 128;
/// The licence of art a game made or bought and does not share under a public licence.
pub const PROPRIETARY: &str = "proprietary";

/// The licence of an asset: one the engine knows, or any other a game's own assets carry, kept
/// as the record writes it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum License {
    /// Creative Commons Zero 1.0: no rights reserved, no attribution needed.
    Cc0,
    /// Creative Commons Attribution 4.0: a game must credit the author.
    CcBy,
    /// SIL Open Font License 1.1, for a font: a bitmap font image, or a TrueType or OpenType
    /// file of a pack outside this repository (this one holds fonts under CC0 or CC-BY only,
    /// a decision of 2026-12-05).
    Ofl,
    /// Any other licence, as the record writes it: an SPDX id the engine does not know (`MIT`,
    /// `GPL-3.0-only`), a licence of the game's own (`LicenseRef-<id>`), or `proprietary`.
    Other(String),
}

impl License {
    /// The licences the engine knows, the free ones this repository holds (`AGENTS.md`, rule
    /// 15). Every other id is [`License::Other`].
    pub const FREE: [License; 3] = [License::Cc0, License::CcBy, License::Ofl];

    /// Its id, as a record writes it.
    pub fn id(&self) -> &str {
        match self {
            License::Cc0 => "CC0-1.0",
            License::CcBy => "CC-BY-4.0",
            License::Ofl => "OFL-1.1",
            License::Other(id) => id,
        }
    }

    /// Its name for people: the one it is known by, else its id as written.
    pub fn name(&self) -> &str {
        match self {
            License::Cc0 => "CC0 1.0",
            License::CcBy => "CC BY 4.0",
            License::Ofl => "SIL OFL 1.1",
            License::Other(id) => id,
        }
    }

    /// The licence's deed, of the ones the engine knows.
    pub fn url(&self) -> Option<&str> {
        match self {
            License::Cc0 => Some("https://creativecommons.org/publicdomain/zero/1.0/"),
            License::CcBy => Some("https://creativecommons.org/licenses/by/4.0/"),
            License::Ofl => Some("https://openfontlicense.org"),
            License::Other(_) => None,
        }
    }

    /// The licence of an id as a record writes it: one of the known three by its id, any other
    /// SPDX id, a `LicenseRef-<id>` or `proprietary`, kept as written. An id that is not a
    /// plausible one is an error that says what is allowed; the caller says where it is.
    pub fn parse(id: &str) -> Result<License, String> {
        if let Some(known) = License::FREE.into_iter().find(|l| l.id() == id) {
            return Ok(known);
        }
        if !is_license_id(id) {
            return Err(format!(
                "{id:?} is not a licence id: give an SPDX id (ASCII letters, digits, `-`, `.` and \
                 `+`, at most {MAX_LICENSE_ID_CHARS} characters, such as CC0-1.0, CC-BY-4.0 or MIT), a \
                 `LicenseRef-<id>` of the game's own, or {PROPRIETARY:?}"
            ));
        }
        Ok(License::Other(id.to_string()))
    }

    /// Whether it is one of the three the engine knows (those of this repository).
    pub fn is_free(&self) -> bool {
        matches!(self, License::Cc0 | License::CcBy | License::Ofl)
    }

    /// Whether the asset is proprietary: a game's own, made or bought.
    pub fn is_proprietary(&self) -> bool {
        self.id() == PROPRIETARY
    }

    /// Whether the engine writes the asset's credit line: a game must credit the author.
    pub fn needs_attribution(&self) -> bool {
        matches!(self, License::CcBy | License::Ofl)
    }
}

impl Serialize for License {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.id())
    }
}

impl<'de> Deserialize<'de> for License {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let id = String::deserialize(deserializer)?;
        License::parse(&id).map_err(serde::de::Error::custom)
    }
}

/// Whether `id` is a plausible licence id: what an SPDX list id is made of (a letter or a digit,
/// then letters, digits, `-`, `.` and `+`), `LicenseRef-` with such an id after it, or
/// `proprietary`. Not longer than [`MAX_LICENSE_ID_CHARS`]; what follows `LicenseRef-` is an id
/// of its own (`LicenseRef-` alone is not one).
fn is_license_id(id: &str) -> bool {
    let spdx = |text: &str| {
        text.as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'+'))
    };
    id.len() <= MAX_LICENSE_ID_CHARS
        && match id.strip_prefix("LicenseRef-") {
            Some(idstring) => spdx(idstring),
            None => spdx(id),
        }
}

/// The key that holds the format version of a licence record.
pub const RECORD_KEY: &str = "gamecraft_asset_record";
/// The version of the licence record's format this engine reads and writes
/// (`gamecraft_asset_record`).
pub const RECORD_VERSION: u32 = 1;

/// The licence record's format: its version key, the version this engine writes
/// ([`RECORD_VERSION`]) and the steps from older versions. Every file ever written is version
/// 1, so there are no steps; a file without the key is version 1 too (`docs/design/formats.md`).
pub const RECORD_FORMAT: Format = Format {
    kind: "a licence record",
    key: RECORD_KEY,
    current: RECORD_VERSION,
    steps: &[],
};

/// The licence record of an asset (`assets/<path>.license.json`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AssetRecord {
    /// The format version, [`RECORD_VERSION`]; written first.
    pub gamecraft_asset_record: u32,
    /// The asset’s licence.
    pub license: License,
    /// Who made it, as they want to be credited.
    pub author: String,
    /// Where it was found (`https://...`), or where it was made.
    pub source_url: String,
    /// Its name for people.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// What was changed from the source (CC BY asks for it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<String>,
    /// Copyright notice supplied with the asset, especially for OFL fonts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copyright: Option<String>,
}

impl AssetRecord {
    /// Reads a record; `file` names it in errors. The format version is read first
    /// ([`RECORD_FORMAT`]): a file without the key is version 1, and a newer one is refused
    /// whole, naming both versions and the engine, before anything else of it is read.
    pub fn parse(text: &str, file: &str) -> Result<AssetRecord, ProjectError> {
        let mut value: serde_json::Value = serde_json::from_str(text)
            .map_err(|e| ProjectError::in_file(file, format!("not valid JSON: {e}")))?;
        if let serde_json::Value::Object(map) = &mut value {
            RECORD_FORMAT
                .read(map)
                .map_err(|e| ProjectError::in_file(file, e))?;
        }
        if let Some(license) = value.get("license").and_then(|l| l.as_str()) {
            License::parse(license)
                .map_err(|e| ProjectError::in_file(file, format!("`license`: {e}")))?;
        }
        let record: AssetRecord = serde_json::from_value(value).map_err(|e| {
            ProjectError::in_file(
                file,
                format!(
                    "not a licence record ({e}); a record is {{\"license\": an SPDX id such as \
                     \"CC0-1.0\", a LicenseRef-<id>, or \"proprietary\", \"author\": ..., \"source_url\": ..., \
                     \"title\"?, \"changes\"?, \"copyright\"?}}"
                ),
            )
        })?;
        record
            .validate()
            .map_err(|e| ProjectError::in_file(file, e))?;
        Ok(record)
    }

    /// Checks the texts: an author and a source (a proprietary asset may have none), none too
    /// long.
    pub fn validate(&self) -> Result<(), String> {
        for (field, text) in [
            ("author", Some(&self.author)),
            ("source_url", Some(&self.source_url)),
            ("title", self.title.as_ref()),
            ("changes", self.changes.as_ref()),
            ("copyright", self.copyright.as_ref()),
        ] {
            let Some(text) = text else { continue };
            let required = match field {
                "author" => Some(
                    "`author` is empty; a record names who made the asset, whatever its licence",
                ),
                "source_url" if !self.license.is_proprietary() => Some(
                    "`source_url` is empty; a record names where the asset came from (only a \
                     `proprietary` asset may leave it empty)",
                ),
                _ => None,
            };
            if let Some(sentence) = required
                && text.trim().is_empty()
            {
                return Err(sentence.to_string());
            }
            let chars = text.chars().count();
            if chars > MAX_RECORD_TEXT_CHARS {
                return Err(format!(
                    "`{field}` is {chars} characters long; at most {MAX_RECORD_TEXT_CHARS}"
                ));
            }
        }
        Ok(())
    }

    /// The record as a file: pretty JSON with a final newline.
    pub fn to_text(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).unwrap_or_default();
        text.push('\n');
        text
    }

    /// The credit line of an asset at `path`: `"Title" by Author, CC BY 4.0 (deed), source.`
    /// A licence the engine does not know is named as it was written, without a deed; an
    /// asset without a source has none in the line.
    pub fn credit(&self, path: &str) -> String {
        let title = self.title.as_deref().unwrap_or(path);
        let changes = self
            .changes
            .as_deref()
            .map(|c| format!(" Changes: {c}."))
            .unwrap_or_default();
        let copyright = self
            .copyright
            .as_deref()
            .map(|text| format!(" {text}"))
            .unwrap_or_default();
        let url = self
            .license
            .url()
            .map(|url| format!(" ({url})"))
            .unwrap_or_default();
        let source = if self.source_url.trim().is_empty() {
            String::new()
        } else {
            format!(", from {}", self.source_url)
        };
        format!(
            "\"{title}\" by {}, {}{url}{source}.{changes}{copyright}",
            self.author,
            self.license.name(),
        )
    }
}

/// The pack-relative path of an asset's licence record: `assets/<path>.license.json`.
pub fn record_path(asset: &str) -> String {
    format!("{ASSETS_DIR}/{asset}{RECORD_SUFFIX}")
}

/// One asset of a pack, with its record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackAsset {
    /// Its path inside `assets/` (`models/crate.glb`).
    pub path: String,
    /// Its licence record.
    pub record: AssetRecord,
    /// The pack-relative files it reads: itself, then the files it refers to, in order (a
    /// `.gltf`'s buffers and images; the textures of the store included).
    pub files: Vec<String>,
    /// The bytes of its own files: itself and the files beside it it refers to. A texture of
    /// the store it refers to is not counted here: it is an asset of its own, counted once.
    pub bytes: u64,
}

impl PackAsset {
    /// Whether it is a model (`.glb` or `.gltf`).
    pub fn is_model(&self) -> bool {
        is_model_path(&self.path)
    }

    /// Whether it is an image asset (`.png`, `.jpg` or `.jpeg` outside the texture store): a
    /// decal's or a road material's.
    pub fn is_image(&self) -> bool {
        !self.is_model() && !is_texture(&self.path) && is_image_path(&self.path)
    }

    /// Whether it is a font file (`.ttf` or `.otf`) the interface is written in
    /// ([`crate::fonts`]).
    pub fn is_font(&self) -> bool {
        !self.is_model() && !is_texture(&self.path) && crate::fonts::is_font_path(&self.path)
    }

    /// `model`, `image` (an image asset: a decal's or a road material's), `texture` (a file of
    /// the pack's texture store), `font` (a TrueType or OpenType file of the interface) or
    /// `file`, as listings say it.
    pub fn kind(&self) -> &'static str {
        if self.is_model() {
            "model"
        } else if is_texture(&self.path) {
            "texture"
        } else if self.is_image() {
            "image"
        } else if self.is_font() {
            "font"
        } else {
            "file"
        }
    }
}

/// The assets of a pack, checked: every file under `assets/` is an asset with a record or a
/// file a model refers to, every record has its file, every record is valid, every file a model
/// refers to exists. Sorted by path. `source.assets` lists the files with their sizes; the
/// records' and the model documents' texts (a `.gltf` as it is, a `.glb`'s JSON chunk) are in
/// `source.files`.
pub fn check_assets(source: &PackSource) -> Result<Vec<PackAsset>, ProjectError> {
    let file = |path: &str| format!("{}/{path}", source.location);
    let prefix = format!("{ASSETS_DIR}/");
    let mut records = BTreeMap::new();
    let mut plain = BTreeMap::new();
    for (path, size) in &source.assets {
        let Some(inside) = path.strip_prefix(&prefix) else {
            return Err(ProjectError::in_file(
                &file(path),
                "is listed as an asset but is not inside the pack's assets/ folder",
            ));
        };
        if let Some(asset) = inside.strip_suffix(RECORD_SUFFIX) {
            records.insert(asset.to_string(), path.clone());
        } else {
            if !is_asset_path(inside) {
                return Err(ProjectError::in_file(
                    &file(path),
                    "is not a plain asset path: ASCII letters, digits, `-`, `_` and `.`, \
                     folders separated by `/`; rename it",
                ));
            }
            plain.insert(inside.to_string(), *size);
        }
    }
    // The files the model documents refer to belong to the models (their paths inside assets/,
    // `..` resolved) when they lie in the model's own folder; the textures of the store and
    // files anywhere else have records of their own.
    let mut parts = BTreeMap::new();
    let mut covered = BTreeSet::new();
    for asset in plain.keys().filter(|p| is_model_path(p)) {
        let path = format!("{prefix}{asset}");
        let text = source.files.get(&path).ok_or_else(|| {
            ProjectError::in_file(
                &file(&path),
                "was not read; the host reads every model document (a .gltf's text, a .glb's \
                 JSON chunk)",
            )
        })?;
        let refs = references_with_fields(text.as_bytes())
            .map_err(|e| ProjectError::in_file(&file(&path), e))?;
        let folder = folder_of(asset);
        let mut list = Vec::new();
        for (uri, field, index) in refs {
            let inside =
                resolve_uri(folder, &uri).map_err(|e| ProjectError::in_file(&file(&path), e))?;
            if !plain.contains_key(&inside) {
                return Err(ProjectError::in_file(
                    &file(&path),
                    format!("refers to `{prefix}{inside}`, which does not exist in the pack"),
                ));
            }
            if !is_texture(&inside) && inside.starts_with(folder) {
                covered.insert(inside.clone());
            }
            list.push((inside, field, index));
        }
        // A joint map beside the model (`docs/design/skeleton.md`, *A rig checked at import*)
        // belongs to it: handed over with it, without a record of its own.
        let joint_map = format!("{asset}{}", crate::rig_check::JOINT_MAP_SUFFIX);
        if plain.contains_key(&joint_map) {
            covered.insert(joint_map.clone());
            list.push((joint_map, "joint_map", 0));
        }
        // A clip list beside the model (`docs/design/mocap.md`, *A clip list beside a model*)
        // belongs to it: handed over with it, without a record of its own. The motion files
        // and clip files its recipes name are assets of their own with a record (a capture
        // has a licence, an author and a source), handed over with the model too.
        let clip_list = format!("{asset}{}", crate::retarget::LIST_SUFFIX);
        if plain.contains_key(&clip_list) {
            let text = source
                .files
                .get(&format!("{prefix}{clip_list}"))
                .ok_or_else(|| {
                    ProjectError::in_file(
                        &file(&format!("{prefix}{clip_list}")),
                        "was not read; the host reads a model's clip list with its documents",
                    )
                })?;
            let sources = crate::retarget::referred(asset, text.as_bytes())
                .map_err(|e| ProjectError::in_file(&file(&format!("{prefix}{clip_list}")), e))?;
            covered.insert(clip_list.clone());
            list.push((clip_list.clone(), "clip_list", 0));
            for source in sources {
                if !plain.contains_key(&source) {
                    return Err(ProjectError::in_file(
                        &file(&format!("{prefix}{clip_list}")),
                        format!("names `{source}`, which does not exist in the pack"),
                    ));
                }
                list.push((source, "source", 0));
            }
        }
        parts.insert(asset.clone(), list);
    }
    for (asset, record_file) in &records {
        if !plain.contains_key(asset) {
            return Err(ProjectError::in_file(
                &file(record_file),
                format!(
                    "is the licence record of `{prefix}{asset}`, which does not exist; a record \
                     sits beside its asset with the asset's file name plus {RECORD_SUFFIX}"
                ),
            ));
        }
    }
    let mut out = Vec::new();
    for (asset, size) in &plain {
        let record_file = record_path(asset);
        let Some(text) = source.files.get(&record_file) else {
            if covered.contains(asset) && !is_model_path(asset) {
                continue;
            }
            let what = if is_texture(asset) {
                "a texture of the pack's texture store (textures/) has a record of its own"
            } else {
                "every asset needs"
            };
            return Err(ProjectError::in_file(
                &file(&format!("{prefix}{asset}")),
                format!(
                    "has no licence record; {what} `{record_file}` with \
                     {{\"license\": \"CC0-1.0\" or any other licence id, \"author\": ..., \
                     \"source_url\": ...}} (asset.import writes it)"
                ),
            ));
        };
        let record = AssetRecord::parse(text, &file(&record_file))?;
        let mut files = vec![format!("{prefix}{asset}")];
        let mut bytes = *size;
        for (part, _, _) in parts.get(asset).into_iter().flatten() {
            files.push(format!("{prefix}{part}"));
            if !is_texture(part) {
                bytes = bytes.saturating_add(plain.get(part).copied().unwrap_or(0));
            }
        }
        out.push(PackAsset {
            path: asset.clone(),
            record,
            files,
            bytes,
        });
    }
    let ofl: BTreeSet<&str> = out
        .iter()
        .filter(|a| a.record.license == License::Ofl)
        .map(|a| a.path.as_str())
        .collect();
    if !ofl.is_empty() {
        for (model, files) in &parts {
            for (path, field, index) in files {
                if ofl.contains(path.as_str()) {
                    return Err(font_only_error(
                        path,
                        &format!("{} {field}[{index}].uri", file(&format!("{prefix}{model}"))),
                    ));
                }
            }
        }
        for path in ofl {
            if (!is_image_path(path) && !crate::fonts::is_font_path(path)) || is_texture(path) {
                return Err(font_only_error(path, "license"));
            }
        }
    }
    Ok(out)
}

/// The error for a reference that uses an OFL asset outside a font: an OFL asset is a bitmap
/// font image a held view or a map sheet shows, or a font file of the interface.
pub fn font_only_error(path: &str, field: &str) -> ProjectError {
    ProjectError::new(format!(
        "`{field}` uses asset `{path}`: OFL-1.1 covers fonts: this asset may be a bitmap font \
         image (a held view's or a map sheet's) or a font file of the interface only"
    ))
}

/// Checks the world's non-font references against the effective pack asset licences.
/// The two bitmap font fields are allowed and need no licence restriction here.
pub fn check_font_uses(
    world: &gamecraft_world::World,
    is_ofl: impl Fn(&str) -> bool,
) -> Result<(), ProjectError> {
    use gamecraft_world::{Component, attachments::visit_assets, held_view::views_of};

    let check = |path: &str, field: &str| {
        if is_ofl(path) {
            return Err(font_only_error(path, field));
        }
        Ok(())
    };
    let components = |components: &[Component]| {
        for component in components {
            match component {
                Component::Model(model) => {
                    check(&model.asset, "model.asset")?;
                    let mut bad = None;
                    visit_assets(model, &mut |path| {
                        if bad.is_none() && is_ofl(path) {
                            bad = Some(path);
                        }
                    });
                    if let Some(path) = bad {
                        return Err(font_only_error(path, "model.attachments[].asset"));
                    }
                    for view in views_of(model) {
                        if let Some(path) = &view.overlay {
                            check(path, "model.attachments[].held_view.overlay")?;
                        }
                        if let Some(needle) = &view.needle {
                            check(&needle.image, "model.attachments[].held_view.needle.image")?;
                        }
                    }
                }
                Component::Road(road) => {
                    if let Some(material) = &road.material {
                        if let Some(path) = &material.base {
                            check(path, "road.material.base")?;
                        }
                        if let Some(path) = &material.normal {
                            check(path, "road.material.normal")?;
                        }
                    }
                }
                Component::Decal(decal) => check(&decal.image, "decal.image")?,
                _ => {}
            }
        }
        Ok(())
    };
    for entity in world.entities() {
        components(&entity.components)?;
    }
    for prefab in &world.prefabs {
        components(&prefab.components)?;
        for child in &prefab.children {
            components(&child.components)?;
        }
    }
    for (i, layer) in world.terrain.iter().flat_map(|t| &t.layers).enumerate() {
        if let Some(material) = &layer.material {
            if let Some(path) = &material.base {
                check(path, &format!("terrain.layers[{i}].material.base"))?;
            }
            if let Some(path) = &material.normal {
                check(path, &format!("terrain.layers[{i}].material.normal"))?;
            }
        }
    }
    Ok(())
}

/// The attribution text a game must show: every CC-BY or OFL asset with its title, author, licence
/// and source, one line each, in path order. Assets under CC0 need none.
pub fn credits<'a>(assets: impl IntoIterator<Item = &'a PackAsset>) -> String {
    let lines: Vec<String> = assets
        .into_iter()
        .filter(|a| a.record.license.needs_attribution())
        .map(|a| a.record.credit(&a.path))
        .collect();
    if lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", lines.join("\n"))
    }
}
