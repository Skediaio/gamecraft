//! One pack's files, parsed: its manifest, prefab files and worlds with their layers.

use crate::assets::{PackAsset, check_assets};
use crate::cells::Cell;
use crate::fields::parse_world;
use crate::fonts::Fonts;
use crate::hud::Profile;
use crate::inventory_ui::{LAYOUT_FILE, Layout};
use crate::layer::Layer;
use crate::manifest::Manifest;
use crate::paths::{FileKind, classify};
use crate::{
    AMMO_FILE, AmmoCatalog, EFFECTS_FILE, MARKINGS_FILE, MATERIALS_FILE, MarkingCatalog,
    MaterialCatalog, ProjectError, effects::EffectCatalog,
};
use gamecraft_world::format::Format;
use gamecraft_world::{Component, Prefab, TerrainEdit, validate_ammo_refs};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The key that holds the format version of a prefab file.
pub const PREFAB_KEY: &str = "gamecraft_prefab";
/// The version of the prefab file format this engine reads and writes (`gamecraft_prefab`).
pub const PREFAB_VERSION: u32 = 1;

/// The prefab file format: its version key, the version this engine writes
/// ([`PREFAB_VERSION`]) and the steps from older versions. Every file ever written is version
/// 1, so there are no steps; a file without the key is version 1 too (`docs/design/formats.md`).
/// The version is the file's, not the prefab's: a prefab is the same, without a key of its
/// own, in the world document, which has its version.
pub const PREFAB_FILE_FORMAT: Format = Format {
    kind: "a prefab file",
    key: PREFAB_KEY,
    current: PREFAB_VERSION,
    steps: &[],
};

/// Most layer files in one world of one pack.
pub const MAX_LAYERS: usize = 1024;

/// The files of one pack as the host read them: paths relative to the pack's folder (`/`
/// between parts) to their text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PackSource {
    /// Where the pack is, for people (a folder path); errors name files as `location/path`.
    pub location: String,
    /// Path to text: `pack.json`, `ammo.json`, `markings.json`, `effects.json`,
    /// `materials.json`, `prefabs/<id>.json`,
    /// `worlds/<world>/world.json`,
    /// `worlds/<world>/layers/<layer>.json`, `worlds/<world>/terrain/edits.json`. Other paths
    /// are used when they are vector sheets declared in `pack.json`. Also the licence records (`assets/**.license.json`) and the glTF documents
    /// of the models under `assets/` (a `.gltf` as it is, a `.glb`'s JSON chunk), which
    /// [`crate::check_assets`] reads.
    pub files: BTreeMap<String, String>,
    /// Every file under `assets/` (pack-relative path, `assets/...`) with its size in bytes:
    /// the assets, the files `.gltf` models refer to and the licence records.
    pub assets: BTreeMap<String, u64>,
    /// The bytes of the font files under `assets/` the manifest may name (`fonts/*.ttf`,
    /// `fonts/*.otf`; `docs/design/ui.md`, *Fonts*), by pack-relative path, each under
    /// [`crate::fonts::MAX_FONT_BYTES`]. The project checks a font whole before a renderer
    /// reads it; a host reads them as it lists the assets.
    pub binary: BTreeMap<String, Vec<u8>>,
}

// How many cell files `parse_pack` parsed on this thread (AGENTS.md rule 18: the work is
// counted): a project opened round a view parses the cells of the round only, although the
// packs hold every cell. Per thread, since tests run side by side.
#[cfg(test)]
thread_local! {
    pub(crate) static CELL_FILES_PARSED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A prefab file: a prefab, or a marker that removes the prefab of an earlier pack.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PrefabEntry {
    Prefab(Prefab),
    Removed,
}

/// One world folder of a pack.
#[derive(Clone, Debug, Default)]
pub(crate) struct WorldDir {
    /// `world.json` without its version, if the pack has one.
    pub fields: Option<Map<String, Value>>,
    /// The layers that are one file each (`layers/<layer>.json`), by name; a layer split into
    /// cells is in `cells` only. Both are read together through [`LayerFiles`](
    /// `crate::layer::LayerFiles`).
    pub layers: BTreeMap<String, Layer>,
    /// The layers split into cells, with each cell's file.
    pub cells: BTreeMap<String, BTreeMap<Cell, Layer>>,
    /// `terrain/edits.json`, if the pack has one.
    pub edits: Option<Vec<TerrainEdit>>,
}

/// A parsed pack.
#[derive(Clone, Debug)]
pub(crate) struct Pack {
    pub manifest: Manifest,
    pub location: String,
    pub prefabs: BTreeMap<String, PrefabEntry>,
    pub worlds: BTreeMap<String, WorldDir>,
    /// The pack's assets with their records, checked.
    pub assets: Vec<PackAsset>,
    pub ammo: AmmoCatalog,
    /// The pack's kinds of road marking (`markings.json`), parsed.
    pub markings: crate::marking::MarkingCatalog,
    /// The pack's effect presets (`effects.json`), parsed, in the order of its file.
    pub presets: EffectCatalog,
    /// The pack's materials (`materials.json`), parsed.
    pub materials: MaterialCatalog,
    /// The profile files the manifest names, parsed, in its order.
    pub hud: Vec<std::sync::Arc<Profile>>,
    /// The text of each profile file, as it was read, in the order of `hud`: what an export
    /// writes beside a world file ([`crate::Project::interface_files`]).
    pub hud_texts: Vec<String>,
    /// The layout of the inventory screen (`ui/inventory.json`), when the pack has one.
    pub inventory_ui: Option<std::sync::Arc<crate::inventory_ui::Layout>>,
    /// The text of that file, as it was read.
    pub inventory_text: Option<String>,
    /// The pack's language files (`lang/<bcp47>.json`, `docs/design/locale.md`), parsed: a
    /// language tag to its texts. Empty when the pack has none.
    pub locale: BTreeMap<String, crate::locale::Table>,
    /// The state machines the pack gives (`graphs/<id>.json`), by id, with the removals
    /// ([`crate::graphs`]).
    pub graphs: BTreeMap<String, crate::graphs::GraphEntry>,
    /// The menus the pack gives (`menus/<id>.json`, `docs/design/ui.md`), parsed, in the
    /// order of their ids; a later pack's menu of the same id replaces an earlier one's.
    pub menus: Vec<std::sync::Arc<crate::menu::Menu>>,
    /// The text of each menu file, as it was read, in the order of `menus`.
    pub menu_texts: Vec<String>,
    /// The loading screen files the pack gives (`loading/<id>.json`, `docs/design/hud.md`,
    /// *Loading screens*), `(path, text)` as read: parsed by the catalog
    /// ([`crate::loading::Catalog::add_pack`]), which falls back on one that cannot be read.
    pub loading: Vec<(String, String)>,
    /// The fonts its manifest names for its interface, resolved to their files and checked;
    /// `None` when it names none (the engine's fonts).
    pub fonts: Option<Fonts>,
}

impl Pack {
    /// `location/path`, how errors name a file of this pack.
    pub(crate) fn file(&self, path: &str) -> String {
        format!("{}/{path}", self.location)
    }
}

/// The pack's rounds (`ammo.json`), none without the file.
pub(crate) fn rounds_of(source: &PackSource) -> Result<AmmoCatalog, ProjectError> {
    match source.files.get(AMMO_FILE) {
        Some(text) => AmmoCatalog::parse(text, &format!("{}/{AMMO_FILE}", source.location)),
        None => Ok(AmmoCatalog::default()),
    }
}

/// The pack's kinds of road marking (`markings.json`), none without the file.
pub(crate) fn markings_of(source: &PackSource) -> Result<MarkingCatalog, ProjectError> {
    match source.files.get(MARKINGS_FILE) {
        Some(text) => MarkingCatalog::parse(text, &format!("{}/{MARKINGS_FILE}", source.location)),
        None => Ok(MarkingCatalog::default()),
    }
}

/// The pack's materials (`materials.json`), none without the file.
pub(crate) fn materials_of(source: &PackSource) -> Result<MaterialCatalog, ProjectError> {
    match source.files.get(MATERIALS_FILE) {
        Some(text) => {
            MaterialCatalog::parse(text, &format!("{}/{MATERIALS_FILE}", source.location))
        }
        None => Ok(MaterialCatalog::default()),
    }
}

/// The pack's layout of the inventory screen (`ui/inventory.json`), when it has one.
pub(crate) fn inventory_of(
    source: &PackSource,
) -> Result<Option<std::sync::Arc<Layout>>, ProjectError> {
    let Some(text) = source.files.get(LAYOUT_FILE) else {
        return Ok(None);
    };
    let layout = Layout::parse(text, &format!("{}/{LAYOUT_FILE}", source.location))?;
    Ok(Some(std::sync::Arc::new(layout)))
}

/// The pack's state machines (`graphs/<id>.json`) by id, with the removals.
pub(crate) fn graphs_of(
    source: &PackSource,
) -> Result<BTreeMap<String, crate::graphs::GraphEntry>, ProjectError> {
    let mut out = BTreeMap::new();
    let folder = format!("{}/", crate::graphs::GRAPHS_DIR);
    for (path, text) in source.files.iter().filter(|(p, _)| p.starts_with(&folder)) {
        let FileKind::Graph(id) = classify(path, &source.location)? else {
            continue;
        };
        let file = format!("{}/{path}", source.location);
        if out.len() >= crate::graphs::MAX_GRAPHS {
            let most = crate::graphs::MAX_GRAPHS;
            return Err(ProjectError::in_file(
                &file,
                format!("a pack gives at most {most} state machines"),
            ));
        }
        let entry = crate::graphs::graph_entry(text, &file, &id)?;
        out.insert(id, entry);
    }
    Ok(out)
}

/// The HUD profiles the manifest of a pack names (`hud.profiles`), parsed, in its order, each
/// with the text of its file: a file that is missing is an error naming the manifest, and so
/// is a profile id two files of the pack use.
pub(crate) fn hud_profiles(
    manifest: &Manifest,
    source: &PackSource,
) -> Result<Vec<(std::sync::Arc<Profile>, String)>, ProjectError> {
    let mut out: Vec<(std::sync::Arc<Profile>, String)> = Vec::new();
    let Some(spec) = &manifest.hud else {
        return Ok(out);
    };
    for path in &spec.profiles {
        let file = format!("{}/{path}", source.location);
        let text = source.files.get(path).ok_or_else(|| {
            ProjectError::in_file(
                &format!("{}/pack.json", source.location),
                format!("hud.profiles: the file `{path}` is missing"),
            )
        })?;
        let profile = Profile::parse(text, &file)?;
        if out.iter().any(|(p, _)| p.id == profile.id) {
            return Err(ProjectError::in_file(
                &file,
                format!(
                    "the profile id {:?} is already used by another file of the pack",
                    profile.id
                ),
            ));
        }
        out.push((std::sync::Arc::new(profile), text.clone()));
    }
    Ok(out)
}

/// The menu files of a pack (`menus/<id>.json`), in the order of their paths, each with its
/// text. A file that cannot be read, or whose name is no id, refuses nothing: it is a
/// [`crate::menu::Menu::unreadable`], which the catalog turns into a problem.
pub fn menus_of(source: &PackSource) -> Vec<(std::sync::Arc<crate::menu::Menu>, String)> {
    let mut out = Vec::new();
    for (path, text) in &source.files {
        let Some(name) = path.strip_prefix("menus/") else {
            continue;
        };
        let menu = match classify(path, &source.location) {
            Ok(FileKind::Menu(id)) => {
                let file = format!("{}/{path}", source.location);
                crate::menu::Menu::of_file(text, &file, &id, out.len())
            }
            Ok(_) => continue,
            Err(e) => crate::menu::Menu::unreadable(name, e.to_string()),
        };
        out.push((std::sync::Arc::new(menu), text.clone()));
    }
    out
}

/// The language files of a pack (`lang/<tag>.json`), a tag to its texts: what a host that
/// reads them again while a game runs parses, as the open did.
pub fn languages_of(
    source: &PackSource,
) -> Result<BTreeMap<String, crate::locale::Table>, ProjectError> {
    crate::locale::pack_tables(&source.files, &source.location)
}

/// The manifest of a pack's files.
pub(crate) fn manifest_of(source: &PackSource) -> Result<Manifest, ProjectError> {
    let file = format!("{}/pack.json", source.location);
    let text = source.files.get("pack.json").ok_or_else(|| {
        ProjectError::in_file(
            &file,
            "missing; a pack is a folder with a pack.json: {\"gamecraft_pack\": 1, \"id\": ..., \
             \"name\": ...}",
        )
    })?;
    let mut manifest = Manifest::parse(text, &file)?;
    for (i, sheet) in manifest.maps.iter_mut().enumerate() {
        let Some(path) = sheet.vector_path() else {
            continue;
        };
        let vector_file = format!("{}/{path}", source.location);
        let text = source.files.get(path).ok_or_else(|| {
            ProjectError::in_file(&file, format!("maps[{i}].vector: file `{path}` is missing"))
        })?;
        sheet
            .load_vector(text)
            .map_err(|why| ProjectError::in_file(&vector_file, format!("maps[{i}].{why}")))?;
    }
    Ok(manifest)
}

/// Whether `text` is a layer file that [`Project::load`] takes, `file` naming it in the error.
/// A host that reads cell files in steps of its own (`docs/design/streaming.md`, *Opening
/// from the cells' files*) checks each as it reads it: a file that is no layer file then fails
/// the read, and what was read before stays read.
pub fn check_layer_file(text: &str, file: &str) -> Result<(), ProjectError> {
    Layer::parse(text, file).map(|_| ())
}

/// Parses every file of `source`; with `only`, the cell files of other cells are left out (a
/// world loaded in part).
pub(crate) fn parse_pack(
    source: &PackSource,
    only: Option<&BTreeSet<Cell>>,
    manifest: Manifest,
) -> Result<Pack, ProjectError> {
    // The assets through the licence gate, and the fonts the manifest names among them, each
    // checked whole (`docs/design/ui.md`, *Fonts*).
    let assets = check_assets(source)?;
    let fonts = match &manifest.fonts {
        Some(spec) => Some(crate::fonts::resolve(
            spec,
            &assets,
            &source.assets,
            &source.binary,
            &source.location,
        )?),
        None => None,
    };
    let (menus, menu_texts) = menus_of(source).into_iter().unzip();
    let mut pack = Pack {
        manifest,
        location: source.location.clone(),
        prefabs: BTreeMap::new(),
        worlds: BTreeMap::new(),
        assets,
        ammo: rounds_of(source)?,
        markings: markings_of(source)?,
        presets: match source.files.get(EFFECTS_FILE) {
            Some(text) => {
                EffectCatalog::parse(text, &format!("{}/{EFFECTS_FILE}", source.location))?
            }
            None => EffectCatalog::default(),
        },
        materials: materials_of(source)?,
        hud: Vec::new(),
        hud_texts: Vec::new(),
        inventory_ui: inventory_of(source)?,
        inventory_text: source.files.get(LAYOUT_FILE).cloned(),
        locale: crate::locale::pack_tables(&source.files, &source.location)?,
        graphs: graphs_of(source)?,
        menus,
        menu_texts,
        loading: crate::bundle::loading_files(source),
        fonts,
    };
    for (profile, text) in hud_profiles(&pack.manifest, source)? {
        pack.hud.push(profile);
        pack.hud_texts.push(text);
    }
    for (path, text) in &source.files {
        crate::steps::step();
        let file = pack.file(path);
        if path.starts_with("assets/") || path.starts_with("menus/") {
            continue;
        }
        match classify(path, &source.location)? {
            FileKind::Manifest | FileKind::Other => {}
            // Read by `menus_of`, which refuses nothing.
            FileKind::Menu(_) => {}
            // Read by `graphs_of`.
            FileKind::Graph(_) => {}
            FileKind::Prefab(id) => {
                let entry = prefab_entry(text, &file, &id)?;
                if pack.prefabs.len() >= gamecraft_world::limits::MAX_PREFABS {
                    return Err(ProjectError::in_file(
                        &file,
                        format!(
                            "a pack holds at most {} prefabs",
                            gamecraft_world::limits::MAX_PREFABS
                        ),
                    ));
                }
                pack.prefabs.insert(id, entry);
            }
            FileKind::World(world) => {
                let fields = parse_world(text, &file)?;
                pack.worlds.entry(world).or_default().fields = Some(fields);
            }
            FileKind::TerrainEdits(world) => {
                let edits = crate::terrain::parse_edits(text, &file)?;
                pack.worlds.entry(world).or_default().edits = Some(edits);
            }
            FileKind::Layer(world, layer) => {
                let parsed = Layer::parse(text, &file)?;
                let dir = pack.worlds.entry(world).or_default();
                if dir.layers.len() >= MAX_LAYERS {
                    return Err(ProjectError::in_file(
                        &file,
                        format!("a world of a pack holds at most {MAX_LAYERS} layer files"),
                    ));
                }
                dir.layers.insert(layer, parsed);
            }
            FileKind::LayerCell(world, layer, cell) => {
                if only.is_some_and(|o| !o.contains(&cell)) {
                    continue;
                }
                #[cfg(test)]
                CELL_FILES_PARSED.with(|n| n.set(n.get() + 1));
                let parsed = Layer::parse(text, &file)?;
                let dir = pack.worlds.entry(world).or_default();
                if !dir.cells.contains_key(&layer)
                    && dir.layers.len().saturating_add(dir.cells.len()) >= MAX_LAYERS
                {
                    return Err(ProjectError::in_file(
                        &file,
                        format!("a world of a pack holds at most {MAX_LAYERS} layers"),
                    ));
                }
                dir.cells.entry(layer).or_default().insert(cell, parsed);
            }
        }
    }
    for (id, entry) in &pack.prefabs {
        if let PrefabEntry::Prefab(prefab) = entry {
            let components = prefab.components.iter().chain(
                prefab
                    .children
                    .iter()
                    .flat_map(|child| child.components.iter()),
            );
            for component in components {
                if let Component::Launcher(launcher) = component {
                    validate_ammo_refs(launcher, &pack.ammo.ammo).map_err(|error| {
                        ProjectError::in_file(
                            &pack.file(&format!("prefabs/{id}.json")),
                            format!("prefab {id:?}: {error}"),
                        )
                    })?;
                }
            }
        }
    }
    for (name, dir) in &pack.worlds {
        for layer in dir.cells.keys() {
            if dir.layers.contains_key(layer) {
                return Err(ProjectError::in_file(
                    &pack.location,
                    format!(
                        "the layer `{layer}` of the world `{name}` is both one file \
                         (layers/{layer}.json) and split into cells (layers/{layer}/); keep one \
                         of them"
                    ),
                ));
            }
        }
    }
    Ok(pack)
}

/// A prefab file whose name says `id`: its format version first ([`PREFAB_FILE_FORMAT`]: a
/// file without the key is version 1, a newer one is refused whole), then a marker that removes
/// the prefab, or the prefab itself as the world document holds it, without the key.
fn prefab_entry(text: &str, file: &str, id: &str) -> Result<PrefabEntry, ProjectError> {
    let mut value: Value = serde_json::from_str(text)
        .map_err(|e| ProjectError::in_file(file, format!("not valid JSON: {e}")))?;
    if let Value::Object(map) = &mut value {
        PREFAB_FILE_FORMAT
            .read(map)
            .map_err(|e| ProjectError::in_file(file, e))?;
        map.remove(PREFAB_KEY);
    }
    if let Some(removed) = value.get("removed") {
        let only_id = value.as_object().is_some_and(|m| m.len() == 2)
            && value.get("id").and_then(Value::as_str) == Some(id);
        if removed != &Value::Bool(true) || !only_id {
            return Err(ProjectError::in_file(
                file,
                format!(
                    "a removal is exactly {{\"id\": \"{id}\", \"removed\": true}}, besides \
                     the format key `{PREFAB_KEY}`"
                ),
            ));
        }
        return Ok(PrefabEntry::Removed);
    }
    let prefab: Prefab = serde_json::from_value(value)
        .map_err(|e| ProjectError::in_file(file, format!("not a valid prefab: {e}")))?;
    if prefab.id != id {
        return Err(ProjectError::in_file(
            file,
            format!(
                "the prefab's id is {:?}; a prefab file is named after its id, so it must be \
                 {id:?} (or rename the file)",
                prefab.id
            ),
        ));
    }
    prefab
        .validate()
        .map_err(|e| ProjectError::in_file(file, e))?;
    Ok(PrefabEntry::Prefab(prefab))
}
