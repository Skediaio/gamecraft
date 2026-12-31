//! A project: a root pack and its dependencies, layered into one world, with where everything
//! came from, so that a changed world is written back to the files it belongs to.

use crate::assets::{License, PackAsset, check_assets, check_font_uses, font_only_error};
use crate::catalogs::PackCatalogs;
use crate::cells::{Cell, cell_path, check_cell_size};
use crate::effects::EffectCatalog;
use crate::fields::{PROJECT_KEYS, WORLD_FORMAT, WORLD_KEYS, diff, world_fields};
use crate::layer::{Entry, Layer, LayerEntity, LayerFiles};
use crate::manifest::{Manifest, dependency_order};
use crate::pack::{Pack, PackSource, WorldDir, manifest_of, parse_pack};
use crate::paths::{is_plain_name, is_prefab_file_id, layer_path, prefab_path, world_path};
use crate::resolve::{Resolved, Slot, build_world, ordered, resolve};
use crate::sound_catalog::{SoundCatalog, SoundPackSounds};
use crate::terrain::{edits_path, edits_text};
use crate::text::{pretty_ordered, pretty_typed};
use crate::{AmmoCatalog, ProjectError};
use gamecraft_world::{Entity, EntityId, FromPacks, Material, TerrainEdit, World};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};

/// The layer of a world when its `world.json` names none.
pub const DEFAULT_LAYER: &str = "main";
/// Longest string id generated for a new entity before its number, in characters.
const MAX_GENERATED_KEY_CHARS: usize = 48;

// How many lines of the root pack's files `own_of` made anew from the world on this thread
// (AGENTS.md rule 18: the work is counted): none for a project whose files are as the engine
// writes them. Per thread, since tests run side by side.
#[cfg(test)]
thread_local! {
    static NORMALISED_LINES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Where an entity of the resolved world came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntitySource {
    /// Its string id, unique within its pack.
    pub key: String,
    /// The pack whose file defined it last.
    pub pack: String,
    /// The layer file it is in (`layers/<layer>.json`).
    pub layer: String,
}

/// Where everything of the resolved world came from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Provenance {
    /// Every entity loaded or saved, by runtime id.
    pub entities: BTreeMap<EntityId, EntitySource>,
    /// The pack each prefab came from, by prefab id.
    pub prefabs: BTreeMap<String, String>,
    /// The pack that set each top-level `world.json` field last.
    pub world_fields: BTreeMap<String, String>,
}

/// The files of a project's interface, layered ([`Project::interface_files`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InterfaceFiles {
    /// The HUD profiles: `hud/<id>.json` to the file's text, by path.
    pub profiles: BTreeMap<String, String>,
    /// The id of the profile a window starts with, when a pack names one.
    pub default: Option<String>,
    /// The menus of the packs: `menus/<id>.json` to the file's text, by path.
    pub menus: BTreeMap<String, String>,
}

impl InterfaceFiles {
    /// Whether the packs give no profile, no default and no menu.
    pub fn is_empty(&self) -> bool {
        self.profiles.is_empty() && self.default.is_none() && self.menus.is_empty()
    }
}

/// A pack of the project, in load order.
#[derive(Clone, Debug, PartialEq)]
pub struct PackInfo {
    /// Its manifest.
    pub manifest: Manifest,
    /// Where it is, as the host named it.
    pub location: String,
    /// The pack's ammunition catalog.
    pub ammo_catalog: AmmoCatalog,
    /// The pack's kinds of road marking (`markings.json`).
    pub marking_catalog: crate::marking::MarkingCatalog,
    /// The pack's effect presets (`effects.json`), in the order of its file.
    pub effect_presets: EffectCatalog,
    /// The pack's materials (`materials.json`).
    pub materials: crate::MaterialCatalog,
    /// The pack's HUD profiles, parsed ([`crate::hud`]).
    pub hud: Vec<std::sync::Arc<crate::hud::Profile>>,
    /// The text of each profile file, as it was read, in the order of `hud` (empty for a
    /// project made in memory): what an export writes beside a world file.
    pub hud_texts: Vec<String>,
    /// The pack's layout of the inventory screen (`ui/inventory.json`), parsed.
    pub inventory_ui: Option<std::sync::Arc<crate::inventory_ui::Layout>>,
    /// The text of that file, as it was read.
    pub inventory_text: Option<String>,
    /// The pack's language files (`lang/<bcp47>.json`), parsed: a tag to its texts.
    pub locale: BTreeMap<String, crate::locale::Table>,
    /// The state machines the pack gives (`graphs/<id>.json`), by id, with the removals
    /// ([`crate::graphs`]).
    pub graphs: BTreeMap<String, crate::graphs::GraphEntry>,
    /// The pack's menus (`menus/<id>.json`), parsed.
    pub menus: Vec<std::sync::Arc<crate::menu::Menu>>,
    /// The text of each menu file, as it was read, in the order of `menus`.
    pub menu_texts: Vec<String>,
    /// The pack's loading screen files (`loading/<id>.json`), `(path, text)` as read.
    pub loading: Vec<(String, String)>,
    /// The fonts its manifest names for its interface, checked ([`crate::fonts`]).
    pub fonts: Option<crate::fonts::Fonts>,
}

impl PackInfo {
    /// Finds an ammunition type in this pack.
    pub fn ammo(&self, id: &str) -> Option<&gamecraft_world::Ammo> {
        self.ammo_catalog.ammo(id)
    }

    /// Finds a kind of road marking in this pack.
    pub fn marking_kind(&self, id: &str) -> Option<&gamecraft_world::MarkingKind> {
        self.marking_catalog.kind(id)
    }
}

/// An asset of the project: the pack that gives it (the last one in load order with that path)
/// and the asset with its record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectAsset {
    /// The id of the pack it comes from.
    pub pack: String,
    /// Where that pack is, as the host named it.
    pub location: String,
    /// The asset, its record and its files.
    pub asset: PackAsset,
}

/// What a save writes, paths relative to the root pack's folder.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SavePlan {
    /// Files to write (created or replaced), path to text.
    pub writes: BTreeMap<String, String>,
    /// Files to delete (a prefab of the root pack that was removed).
    pub removes: Vec<String>,
}

impl SavePlan {
    /// Whether the save writes nothing.
    pub fn is_empty(&self) -> bool {
        self.writes.is_empty() && self.removes.is_empty()
    }
}

/// A planned save: what to write, and the state the project is in once it is written
/// ([`Project::finish_save`]).
#[derive(Clone, Debug)]
pub struct Saving {
    /// The files.
    pub plan: SavePlan,
    next: Next,
}

#[derive(Clone, Debug)]
struct Next {
    provenance: Provenance,
    own: Own,
    saved: World,
    saved_fields: Map<String, Value>,
}

/// Most levels of parents followed to find the entity whose position places a line in a cell.
const MAX_ROOT_STEPS: usize = gamecraft_world::limits::MAX_HIERARCHY_DEPTH + 1;

/// What the dependencies alone resolve to: what the root pack's files are a difference from.
#[derive(Clone, Debug, Default)]
struct Base {
    has_world: bool,
    fields: Map<String, Value>,
    /// The terrain edits the dependencies give.
    edits: Vec<TerrainEdit>,
    entities: BTreeMap<String, (String, LayerEntity)>,
    prefabs: BTreeSet<String>,
}

/// The root pack's own files of the world, as they are on disk (normalised: each line as a
/// save would write it again).
#[derive(Clone, Debug, Default)]
struct Own {
    /// `world.json` without its version; `None` when the root pack has none.
    fields: Option<Map<String, Value>>,
    /// The layers by name with the order of their lines: after a load, those that are one
    /// file each (a layer split into cells is in `cells` only, and is read as one list of
    /// lines in the order of its cells); after a save was planned, every layer.
    layers: BTreeMap<String, Layer>,
    /// The layers that are split into cells, each cell's file.
    cells: BTreeMap<String, BTreeMap<Cell, Layer>>,
    prefab_files: BTreeSet<String>,
    /// `terrain/edits.json`; `None` when the root pack has none.
    edits: Option<Vec<TerrainEdit>>,
}

/// An open project: the root pack, its dependencies in load order, the world being edited and
/// where every entity, prefab and world field came from.
#[derive(Clone, Debug)]
pub struct Project {
    root: String,
    world: String,
    packs: Vec<PackInfo>,
    worlds: Vec<String>,
    default_layer: String,
    layer_order: Vec<String>,
    provenance: Provenance,
    base: Base,
    own: Own,
    saved: World,
    saved_fields: Map<String, Value>,
    warnings: Vec<String>,
    assets: BTreeMap<String, ProjectAsset>,
    /// The sounds of the packs, layered, and where each of their files is read from.
    sounds: SoundCatalog,
    /// The effect presets of the packs, layered by id ([`crate::effects::layer`]).
    presets: Vec<gamecraft_world::EffectPreset>,
    /// The side of the cells the root pack's layers are saved in; `None`: one file per layer.
    cell_size: Option<f64>,
    /// The cells it was loaded with, when only some were: such a project is not saved.
    partial: Option<BTreeSet<Cell>>,
}

/// The manifests of `packs`, by id; each key must be its pack's id.
pub fn manifests(
    packs: &BTreeMap<String, PackSource>,
) -> Result<BTreeMap<String, Manifest>, ProjectError> {
    let mut out = BTreeMap::new();
    for (id, source) in packs {
        let manifest = manifest_of(source)?;
        if &manifest.id != id {
            return Err(ProjectError::in_file(
                &format!("{}/pack.json", source.location),
                format!(
                    "the pack's id is `{}`, but it was found as the pack `{id}`; a dependency \
                     names a pack by the id in its pack.json",
                    manifest.id
                ),
            ));
        }
        out.insert(id.clone(), manifest);
    }
    Ok(out)
}

/// The world that opens ([`Opening::world`]) of the packs in load `order`: `world`, else the
/// first of the root, else of the nearest dependency that lists one.
pub(crate) fn chosen_world(
    root: &str,
    order: &[String],
    manifests: &BTreeMap<String, Manifest>,
    world: Option<&str>,
) -> Result<String, ProjectError> {
    let mut worlds: Vec<String> = Vec::new();
    for id in order {
        let manifest = manifests
            .get(id)
            .ok_or_else(|| ProjectError::new(format!("the pack `{id}` has no manifest")))?;
        for w in &manifest.worlds {
            if !worlds.contains(w) {
                worlds.push(w.clone());
            }
        }
    }
    match world {
        Some(w) if worlds.iter().any(|x| x == w) => Ok(w.to_string()),
        Some(w) => Err(ProjectError::new(format!(
            "no pack of the project has the world `{w}`; the worlds are: {}",
            list(&worlds)
        ))),
        None => order
            .iter()
            .rev()
            .find_map(|id| manifests.get(id).and_then(|m| m.worlds.first().cloned()))
            .ok_or_else(|| {
                ProjectError::new(format!(
                    "neither the pack `{root}` nor its dependencies list a world in `worlds`; \
                     a game is a pack with worlds"
                ))
            }),
    }
}

/// Which world of a project opens and the side of the cells it is saved in, known from the
/// `pack.json` and `world.json` files alone ([`Project::opening`]): a host knows the grid
/// before it reads any cell, so it can read the cells round a view first
/// (`docs/design/streaming.md`, *Opening from the cells' files*).
#[derive(Clone, Debug, PartialEq)]
pub struct Opening {
    /// The world that opens: the one asked for, else the first of the root pack, else of the
    /// nearest dependency that lists one (as [`Project::load`] chooses).
    pub world: String,
    /// The side of the cells the world's layers are saved in, metres; `None` when every layer
    /// is one file. What [`Project::cell_size`] says once the project is loaded.
    pub cell_size_m: Option<f64>,
    /// The packs in load order, dependencies first and the root last.
    pub packs: Vec<String>,
    /// Where the world's start view stands on the ground, `[x, z]` in metres, as the last
    /// save of the world in cells recorded it (`start` in `world.json`;
    /// [`crate::streaming::start_view`]); `None` when no file says. It decides only which
    /// cells a host reads first: the start itself is found again from the whole document.
    pub start: Option<[f64; 2]>,
}

impl Project {
    /// [`Opening`] of the project whose root pack is `root`: the world `world` names or the
    /// one a load chooses, and the side of its cells, from the `pack.json` and `world.json`
    /// files alone. Every other file is left unread: a host reads the cells round a view
    /// first ([`Self::load_cells`]) and the rest after. A world no pack lists, a bad
    /// `cell_size_m` or a pack that is missing is refused as a load refuses it.
    pub fn opening(
        root: &str,
        packs: &BTreeMap<String, PackSource>,
        world: Option<&str>,
    ) -> Result<Opening, ProjectError> {
        let manifests = manifests(packs)?;
        let order = dependency_order(root, &manifests)?;
        let chosen = chosen_world(root, &order, &manifests, world)?;
        // The world's fields merge in load order, as `resolve` merges them: the cell size is
        // whatever the last `world.json` that speaks of it says (a `null` drops it).
        let mut fields: Map<String, Value> = Map::new();
        for id in &order {
            let source = packs
                .get(id)
                .ok_or_else(|| ProjectError::new(format!("the pack `{id}` is missing")))?;
            let path = world_path(&chosen);
            if let Some(text) = source.files.get(&path) {
                let given =
                    crate::fields::parse_world(text, &format!("{}/{path}", source.location))?;
                crate::fields::merge(&mut fields, &given);
            }
        }
        Ok(Opening {
            world: chosen,
            cell_size_m: fields.get("cell_size_m").and_then(Value::as_f64),
            packs: order,
            start: fields.get("start").and_then(crate::fields::start_of),
        })
    }
}

/// The assets, the sounds and the languages of a chain of packs, each layered ([`pack_layer`]).
#[derive(Clone, Debug, PartialEq)]
pub struct PacksLayered {
    /// The assets by path inside `assets/`: a later pack's replaces an earlier one's.
    pub assets: BTreeMap<String, ProjectAsset>,
    /// The sounds of the packs, layered by id, and the pack each of their files is read from
    /// ([`SoundCatalog`]).
    pub sounds: SoundCatalog,
    /// The effect presets of the packs' `effects.json` files, layered by id
    /// ([`crate::effects::of_packs`]).
    pub presets: Vec<gamecraft_world::EffectPreset>,
    /// The language files of each pack, parsed, in load order (a language tag to its texts;
    /// an empty layer for a pack without them): what a host layers over the engine's own
    /// ([`crate::locale::Catalog::of_packs`]), as [`Project::locale_tables`] gives an open
    /// project's.
    pub locale: Vec<BTreeMap<String, crate::locale::Table>>,
    /// The HUD profiles of the packs, layered by id, and the one a window starts with
    /// ([`Project::hud_catalog`] gives an open project's): a world file inside a pack, or
    /// beside an export's files, draws its game's HUD (`docs/design/hud.md`, *A bundle*).
    pub hud: crate::hud::HudCatalog,
    /// The menus of the packs under the engine's own, layered by id
    /// ([`Project::menu_catalog`] gives an open project's).
    pub menus: crate::menu::Catalog,
    /// The loading screens of the packs under the engine's own, layered by id, with the
    /// sentences of the files that could not be read ([`Project::loading_catalog`] gives an
    /// open project's).
    pub loading: crate::loading::Catalog,
    /// The other catalogs of the packs: the rounds, the kinds of road marking, the state
    /// machines, the layout of the inventory screen, the map sheets and the fonts
    /// ([`Project::catalogs`] gives an open project's).
    pub catalogs: PackCatalogs,
}

/// The assets of the project whose root pack is `root`, without loading any world
/// ([`pack_layer`] without the sounds): [`PacksLayered::assets`].
pub fn pack_assets(
    root: &str,
    packs: &BTreeMap<String, PackSource>,
) -> Result<BTreeMap<String, ProjectAsset>, ProjectError> {
    pack_layer(root, packs).map(|layered| layered.assets)
}

/// The assets and the sounds of the project whose root pack is `root`, without loading any
/// world: the packs in dependency order (a missing pack or a cycle is an error naming the
/// chain), each through the licence gate as for a project, a later pack's asset replacing an
/// earlier one's of the same path, and their `sounds` layered with every file found in the
/// pack that names it or in one it depends on (else an error naming the file and the packs
/// searched). What a world file inside a pack needs of it ([`Project::assets`] and
/// [`Project::sound_catalog`] are the same for an open project).
pub fn pack_layer(
    root: &str,
    packs: &BTreeMap<String, PackSource>,
) -> Result<PacksLayered, ProjectError> {
    let manifests = manifests(packs)?;
    let order = dependency_order(root, &manifests)?;
    let mut checked = Vec::with_capacity(order.len());
    let mut locale = Vec::with_capacity(order.len());
    let mut fonts = None;
    for id in &order {
        let source = packs
            .get(id)
            .ok_or_else(|| ProjectError::new(format!("the pack `{id}` is missing")))?;
        let assets = check_assets(source)?;
        if let Some(spec) = manifests.get(id).and_then(|m| m.fonts.as_ref()) {
            let (files, binary) = (&source.assets, &source.binary);
            let resolved = crate::fonts::resolve(spec, &assets, files, binary, &source.location)?;
            fonts = Some(resolved);
        }
        checked.push((id.as_str(), source.location.as_str(), assets));
        locale.push(crate::locale::pack_tables(&source.files, &source.location)?);
    }
    // The interface the packs give: their HUD profiles and their menus, layered as a
    // project's are and checked the same way (the default is a profile, every button opens
    // a menu and a screen there is).
    let mut hud = crate::hud::HudCatalog::default();
    let mut menus = crate::menu::Catalog::engine();
    let mut loading = crate::loading::Catalog::engine();
    for id in &order {
        let (Some(source), Some(manifest)) = (packs.get(id), manifests.get(id)) else {
            continue;
        };
        let profiles: Vec<_> = crate::pack::hud_profiles(manifest, source)?
            .into_iter()
            .map(|(profile, _)| profile)
            .collect();
        let default = manifest.hud.as_ref().and_then(|h| h.default.as_deref());
        hud.add_pack(id, &profiles, default);
        let given: Vec<_> = crate::pack::menus_of(source)
            .into_iter()
            .map(|(menu, _)| menu)
            .collect();
        menus.add_pack(id, &given);
        loading.add_pack(id, &crate::bundle::loading_files(source));
    }
    hud.check_default("pack.json")?;
    let menus = menus.linked();
    let assets = merged_assets(
        checked
            .iter()
            .map(|(id, location, assets)| (*id, *location, assets.iter())),
    );
    check_map_images(order.iter().filter_map(|id| manifests.get(id)), &assets)?;
    let mut sounds = Vec::with_capacity(checked.len());
    let mut paths = Vec::with_capacity(checked.len());
    for (id, location, assets) in &checked {
        let manifest = manifests
            .get(*id)
            .ok_or_else(|| ProjectError::new(format!("the pack `{id}` has no manifest")))?;
        sounds.push(SoundPackSounds {
            id,
            location,
            sounds: &manifest.sounds,
        });
        paths.push(assets.iter().map(|a| a.path.clone()).collect());
    }
    let given = order
        .iter()
        .filter_map(|id| Some((manifests.get(id)?, packs.get(id)?)));
    let catalogs = PackCatalogs {
        fonts,
        ..PackCatalogs::of_packs(given)?
    };
    let presets = crate::effects::of_packs(packs, &order)?;
    crate::materials::check(&catalogs.materials, &presets)?;
    Ok(PacksLayered {
        assets,
        sounds: SoundCatalog::layer(&sounds, &paths)?,
        presets,
        locale,
        hud,
        menus,
        loading,
        catalogs,
    })
}

fn check_map_images<'a>(
    manifests: impl Iterator<Item = &'a Manifest>,
    assets: &BTreeMap<String, ProjectAsset>,
) -> Result<(), ProjectError> {
    let sheets: BTreeMap<_, _> = manifests
        .flat_map(|manifest| manifest.maps.iter().enumerate())
        .map(|(index, sheet)| (sheet.name.as_str(), (index, sheet)))
        .collect();
    for (index, sheet) in sheets.into_values() {
        if let Some(font) = &sheet.font
            && sheet
                .vector_layer()
                .is_some_and(|layer| layer.counts().labels > 0)
            && !assets.contains_key(&font.image)
        {
            return Err(ProjectError::new(format!(
                "maps[{index}].font.image ({}): vector labels require the font asset `{}` in the project's packs",
                sheet.name, font.image,
            )));
        }
        for (field, path) in sheet.image_paths() {
            let at = format!("maps[{index}].{field} ({})", sheet.name);
            let symbol = field.starts_with("vector.");
            let point_byte_cap = crate::map::MAX_MAP_VECTOR_POINT_IMAGE_BYTES;
            match assets.get(path) {
                Some(a) if a.asset.record.license == License::Ofl => {
                    return Err(font_only_error(path, &at));
                }
                Some(a) if symbol && a.asset.bytes > point_byte_cap => {
                    return Err(ProjectError::new(format!(
                        "{at}: point asset `{path}` exceeds the {point_byte_cap}-byte cap"
                    )));
                }
                None if symbol
                    || matches!(sheet.image, Some(crate::map::MapImage::Tiled { .. })) =>
                {
                    return Err(ProjectError::new(format!(
                        "{at}: asset `{path}` is missing from the project's packs"
                    )));
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// The assets of packs in load order, by path inside `assets/`: a later pack's replaces an
/// earlier one's of the same path.
fn merged_assets<'a>(
    packs: impl IntoIterator<Item = (&'a str, &'a str, std::slice::Iter<'a, PackAsset>)>,
) -> BTreeMap<String, ProjectAsset> {
    packs
        .into_iter()
        .flat_map(|(pack, location, assets)| {
            assets.map(move |a| {
                (
                    a.path.clone(),
                    ProjectAsset {
                        pack: pack.to_string(),
                        location: location.to_string(),
                        asset: a.clone(),
                    },
                )
            })
        })
        .collect()
}

impl Project {
    /// Loads the project whose root pack is `root`: orders `packs` by their dependencies,
    /// layers them and resolves `world` (by default the first world of the root pack, else of
    /// the nearest dependency that lists one). Returns the project and the world.
    pub fn load(
        root: &str,
        packs: &BTreeMap<String, PackSource>,
        world: Option<&str>,
    ) -> Result<(Project, World), ProjectError> {
        Project::load_cells(root, packs, world, None)
    }

    /// [`Project::load`] of only the entities in `cells` of layers split into cells (every
    /// entity of a layer that is one file is loaded): the first step of opening a large
    /// world round a view. The cells come from [`crate::streaming::cells_round`], nearest
    /// first; once they are loaded a picture can be drawn, and [`Project::load`] over the
    /// packs with every cell read opens the project whole (the same world, ids included, as
    /// if it had been opened whole from the start), which saves as any project does. A
    /// project left at the first step refuses to save, since the other cells are not in its
    /// world.
    pub fn load_cells(
        root: &str,
        packs: &BTreeMap<String, PackSource>,
        world: Option<&str>,
        cells: Option<&BTreeSet<Cell>>,
    ) -> Result<(Project, World), ProjectError> {
        let mut manifests = manifests(packs)?;
        let order = dependency_order(root, &manifests)?;
        let mut parsed = Vec::with_capacity(order.len());
        for id in &order {
            let source = packs
                .get(id)
                .ok_or_else(|| ProjectError::new(format!("the pack `{id}` is missing")))?;
            let manifest = manifests
                .remove(id)
                .ok_or_else(|| ProjectError::new(format!("the pack `{id}` has no manifest")))?;
            parsed.push(parse_pack(source, cells, manifest)?);
        }
        let mut worlds: Vec<String> = Vec::new();
        for pack in &parsed {
            for w in &pack.manifest.worlds {
                if !worlds.contains(w) {
                    worlds.push(w.clone());
                }
            }
        }
        for pack in &parsed {
            if let Some(w) = pack.worlds.keys().find(|w| !worlds.contains(w)) {
                return Err(ProjectError::in_file(
                    &pack.file(&format!("worlds/{w}")),
                    format!(
                        "the world `{w}` is not listed in the `worlds` of any pack; add it to \
                         the `worlds` of `{}/pack.json`",
                        pack.location
                    ),
                ));
            }
        }
        let chosen = match world {
            Some(w) if worlds.iter().any(|x| x == w) => w.to_string(),
            Some(w) => {
                return Err(ProjectError::new(format!(
                    "no pack of the project has the world `{w}`; the worlds are: {}",
                    list(&worlds)
                )));
            }
            None => parsed
                .iter()
                .rev()
                .find_map(|p| p.manifest.worlds.first().cloned())
                .ok_or_else(|| {
                    ProjectError::new(format!(
                        "neither the pack `{root}` nor its dependencies list a world in `worlds`; \
                         a game is a pack with worlds"
                    ))
                })?,
        };
        let all: Vec<&Pack> = parsed.iter().collect();
        // The effect presets, layered by id: each over what its `preset` names as it stands
        // in load order (`docs/design/effects.md`), and the materials. They are the world's
        // before its entities are checked, so an effect may name its own pack's preset and a
        // surface its own pack's material.
        let (presets, materials) = named_by_worlds(&all)?;
        let mut resolved = resolve(&all, &chosen)?;
        let default_layer = resolved.default_layer();
        let world = build_world(
            &mut resolved,
            &chosen,
            &default_layer,
            FromPacks {
                presets: &presets,
                materials: Some(&materials),
            },
        )?;
        let Some((_, deps)) = all.split_last() else {
            return Err(ProjectError::new("the project has no packs"));
        };
        let base = base_of(deps, &chosen, &default_layer)?;
        // The sounds of every pack, layered, each file found in its pack or in a dependency.
        let sounds_of: Vec<SoundPackSounds> = parsed
            .iter()
            .map(|p| SoundPackSounds {
                id: p.manifest.id.as_str(),
                location: p.location.as_str(),
                sounds: &p.manifest.sounds,
            })
            .collect();
        let sound_files: Vec<Vec<String>> = parsed
            .iter()
            .map(|p| p.assets.iter().map(|a| a.path.clone()).collect())
            .collect();
        let sounds = SoundCatalog::layer(&sounds_of, &sound_files)?;
        let mut project = Project {
            root: root.to_string(),
            world: chosen.clone(),
            packs: parsed
                .iter()
                .map(|p| PackInfo {
                    manifest: p.manifest.clone(),
                    location: p.location.clone(),
                    ammo_catalog: p.ammo.clone(),
                    marking_catalog: p.markings.clone(),
                    effect_presets: p.presets.clone(),
                    materials: p.materials.clone(),
                    hud: p.hud.clone(),
                    hud_texts: p.hud_texts.clone(),
                    inventory_ui: p.inventory_ui.clone(),
                    inventory_text: p.inventory_text.clone(),
                    locale: p.locale.clone(),
                    graphs: p.graphs.clone(),
                    menus: p.menus.clone(),
                    menu_texts: p.menu_texts.clone(),
                    loading: p.loading.clone(),
                    fonts: p.fonts.clone(),
                })
                .collect(),
            worlds,
            default_layer,
            layer_order: resolved.layer_order(),
            cell_size: resolved.cell_size(),
            partial: cells.cloned(),
            provenance: provenance_of(&resolved, &world),
            base,
            own: Own::default(),
            saved_fields: world_fields(&world)?,
            saved: world.clone(),
            warnings: resolved.warnings.clone(),
            assets: merged_assets(
                parsed
                    .iter()
                    .map(|p| (p.manifest.id.as_str(), p.location.as_str(), p.assets.iter())),
            ),
            sounds,
            presets,
        };
        check_map_images(parsed.iter().map(|p| &p.manifest), &project.assets)?;
        let hud = project.hud_catalog();
        hud.check_default("pack.json")?;
        for entry in &hud.profiles {
            for image in entry.profile.images() {
                if !project.assets.contains_key(image) {
                    return Err(ProjectError::new(format!(
                        "the HUD profile `{}` names the image `{image}`, which no pack has under \
                         assets/; add it with its licence record",
                        entry.profile.id
                    )));
                }
            }
        }
        if let Some(layout) = project.inventory_layout() {
            for image in layout.images() {
                if !project.assets.contains_key(image) {
                    return Err(ProjectError::new(format!(
                        "the inventory screen's layout ({}) names the image `{image}`, which no \
                         pack has under assets/; add it with its licence record",
                        crate::inventory_ui::LAYOUT_FILE
                    )));
                }
            }
        }
        if project
            .assets
            .values()
            .any(|a| a.asset.record.license == License::Ofl)
        {
            // The packs' rounds and marking kinds name files too, and `world` gets them from
            // the host, later.
            let mut named = world.clone();
            named.set_ammo_catalog(project.ammo_catalog());
            named.set_marking_catalog(project.marking_catalog());
            check_font_uses(&named, |path| {
                project
                    .assets
                    .get(path)
                    .is_some_and(|a| a.asset.record.license == License::Ofl)
            })?;
        }
        // What is wrong with the languages is a warning, not an error: a missing key shows
        // as `en` (`docs/design/locale.md`).
        let locale = project.locale_warnings();
        project.warnings.extend(locale);
        drop(all);
        let Some(root) = parsed.last_mut() else {
            return Err(ProjectError::new("the project has no packs"));
        };
        project.own = project.own_of(root, &resolved, &world);
        Ok((project, world))
    }

    /// A new project of one pack `id` (named `name`) holding `world` as its world
    /// `world_name`, every entity in its layer (the default layer `main` when it has none).
    /// Returns the project and the save that writes all of its files, `pack.json` included;
    /// call [`Project::finish_save`] once they are written.
    pub fn create(
        id: &str,
        name: &str,
        world_name: &str,
        world: &World,
    ) -> Result<(Project, Saving), ProjectError> {
        Project::create_cells(id, name, world_name, world, None)
    }

    /// [`Project::create`] with the layers split into cells of `cell_size_m` metres
    /// (`cells.rs`); `None` is one file per layer.
    pub fn create_cells(
        id: &str,
        name: &str,
        world_name: &str,
        world: &World,
        cell_size_m: Option<f64>,
    ) -> Result<(Project, Saving), ProjectError> {
        let manifest = Manifest::new(id, name, vec![world_name.to_string()]);
        manifest.validate("pack.json")?;
        if !is_plain_name(world_name) {
            return Err(ProjectError::new(format!(
                "the world name {world_name:?} is not a plain name: 1 to 64 ASCII letters, \
                 digits, `-` and `_`"
            )));
        }
        world
            .validate()
            .map_err(|e| ProjectError::new(format!("the world is not valid: {e}")))?;
        if let Some(size) = cell_size_m {
            check_cell_size(size, "`cell_size_m`")?;
        }
        let project = Project {
            root: id.to_string(),
            world: world_name.to_string(),
            packs: vec![PackInfo {
                manifest: manifest.clone(),
                location: String::new(),
                ammo_catalog: AmmoCatalog::default(),
                marking_catalog: crate::marking::MarkingCatalog::default(),
                effect_presets: EffectCatalog::default(),
                materials: crate::MaterialCatalog::default(),
                hud: Vec::new(),
                hud_texts: Vec::new(),
                inventory_ui: None,
                inventory_text: None,
                locale: BTreeMap::new(),
                graphs: BTreeMap::new(),
                menus: Vec::new(),
                menu_texts: Vec::new(),
                loading: Vec::new(),
                fonts: None,
            }],
            worlds: vec![world_name.to_string()],
            default_layer: DEFAULT_LAYER.to_string(),
            layer_order: Vec::new(),
            provenance: Provenance::default(),
            base: Base::default(),
            own: Own::default(),
            saved: World::new("", 0),
            saved_fields: Map::new(),
            warnings: Vec::new(),
            assets: BTreeMap::new(),
            sounds: SoundCatalog::layer(&[], &[])?,
            presets: Vec::new(),
            cell_size: cell_size_m,
            partial: None,
        };
        let mut saving = project.plan_save(world)?;
        saving
            .plan
            .writes
            .insert("pack.json".into(), manifest.to_text()?);
        Ok((project, saving))
    }

    /// The root pack's id.
    pub fn root(&self) -> &str {
        &self.root
    }

    /// The world being edited.
    pub fn world(&self) -> &str {
        &self.world
    }

    /// The worlds the packs list, in load order.
    pub fn worlds(&self) -> &[String] {
        &self.worlds
    }

    /// The assets of every pack by path inside `assets/`: a later pack's asset replaces an
    /// earlier one's of the same path.
    pub fn assets(&self) -> &BTreeMap<String, ProjectAsset> {
        &self.assets
    }

    /// The sounds of every pack, layered by id (a later pack's event, ambience layer, blast,
    /// crack, step or impact overrides an earlier one's), and the pack each of their files is
    /// read from (`docs/design/projects.md`, *Layering*): what a host hands a window's bank
    /// and what an export carries.
    pub fn sound_catalog(&self) -> &SoundCatalog {
        &self.sounds
    }

    /// The effect presets of every pack, layered by id: a preset of a later pack stands in
    /// for one of an earlier pack's with the same id, or for one of the engine's own
    /// (`docs/design/effects.md`, *A pack's own presets*). What a session is handed as the
    /// world's ([`gamecraft_world::World::set_effect_presets`]).
    pub fn effect_presets(&self) -> &[gamecraft_world::EffectPreset] {
        &self.presets
    }

    /// The packs, in load order (the root pack last).
    pub fn packs(&self) -> &[PackInfo] {
        &self.packs
    }

    /// The rounds of every pack of the project, in load order: a round of a later pack
    /// stands in for one of an earlier pack with the same id, as an asset does. What a
    /// simulation is handed as the world's catalog ([`gamecraft_world::World::set_ammo_catalog`]).
    pub fn ammo_catalog(&self) -> Vec<gamecraft_world::Ammo> {
        crate::catalogs::rounds(self.packs.iter().map(|pack| &pack.ammo_catalog))
    }

    /// The round `id` of the project's ammunition catalog ([`Self::ammo_catalog`]).
    pub fn ammo(&self, id: &str) -> Option<&gamecraft_world::Ammo> {
        self.packs
            .iter()
            .rev()
            .find_map(|pack| pack.ammo_catalog.ammo(id))
    }

    /// The kinds of road marking of every pack of the project, in load order: a kind of a
    /// later pack stands in for one of an earlier pack with the same id. What a session is
    /// handed as the world's catalog ([`gamecraft_world::World::set_marking_catalog`]); the
    /// engine's own kinds stay behind it.
    pub fn marking_catalog(&self) -> Vec<gamecraft_world::MarkingKind> {
        crate::catalogs::markings_layered(self.packs.iter().map(|pack| &pack.marking_catalog))
    }

    /// The kind `id` of the project's marking catalog ([`Self::marking_catalog`]), the
    /// engine's own when no pack has it.
    pub fn marking_kind(&self, id: &str) -> Option<gamecraft_world::MarkingKind> {
        self.packs
            .iter()
            .rev()
            .find_map(|pack| pack.marking_catalog.kind(id))
            .cloned()
            .or_else(|| {
                gamecraft_world::default_marking_kinds()
                    .iter()
                    .find(|k| k.id == id)
                    .cloned()
            })
    }

    /// The HUD profiles of every pack of the project, in load order, and the default: a later
    /// pack's profile of the same id replaces an earlier one's (`docs/design/hud.md`). Without
    /// the built-in profile, which a host adds ([`crate::hud::builtin`]).
    pub fn hud_catalog(&self) -> crate::hud::HudCatalog {
        let mut catalog = crate::hud::HudCatalog::default();
        for pack in &self.packs {
            let default = pack
                .manifest
                .hud
                .as_ref()
                .and_then(|h| h.default.as_deref());
            catalog.add_pack(&pack.manifest.id, &pack.hud, default);
        }
        catalog
    }

    /// The state machines the packs give, in load order: a later pack's graph of the same id
    /// replaces an earlier one's and `{"id", "removed": true}` removes it, as a prefab does
    /// (`docs/design/state-machines.md`). Without the engine's own `locomotion`
    /// ([`crate::graphs::builtin_locomotion`]), which a host adds. By id.
    pub fn graphs(&self) -> Vec<crate::graphs::GraphOf> {
        crate::catalogs::graphs_layered(
            self.packs
                .iter()
                .map(|pack| (pack.manifest.id.as_str(), &pack.graphs)),
        )
    }

    /// Every catalog of the packs, layered: what a host keeps of an open project as it does
    /// of the pack a world file found ([`PacksLayered::catalogs`]).
    pub fn catalogs(&self) -> PackCatalogs {
        let sheets = self.maps().into_iter();
        PackCatalogs {
            ammo: self.ammo_catalog(),
            markings: self.marking_catalog(),
            materials: crate::materials::layered(self.packs.iter().map(|p| &p.materials)),
            graphs: self.graphs(),
            inventory: self.inventory_layout(),
            maps: sheets
                .map(|(name, sheet)| (name.to_string(), sheet.clone()))
                .collect(),
            fonts: self.fonts().cloned(),
            settings: self.setting_defaults(),
        }
    }

    /// What the player's settings are in this game until the player chooses: the last pack's
    /// word, setting by setting. (Each manifest was checked when it was read.)
    pub fn setting_defaults(&self) -> crate::PlayerDefaults {
        self.packs
            .iter()
            .filter_map(|pack| crate::player::read_defaults(&pack.manifest.settings).ok())
            .flatten()
            .collect()
    }

    /// The machine `id`: a pack's ([`Self::graphs`]), else the engine's own `locomotion`.
    pub fn graph(
        &self,
        id: &str,
    ) -> Option<std::sync::Arc<gamecraft_world::statemachine::Machine>> {
        self.graphs()
            .into_iter()
            .find(|g| g.id == id)
            .map(|g| g.machine)
            .or_else(|| {
                (id == crate::graphs::LOCOMOTION_ID).then(crate::graphs::builtin_locomotion)
            })
    }

    /// The fonts of the interface: those of the last pack in load order whose manifest names
    /// any (`fonts` in its `pack.json`; a mod's fonts replace the game's whole, as its layout
    /// of the inventory screen does; `docs/design/ui.md`, *Fonts*). `None`: the engine's fonts.
    pub fn fonts(&self) -> Option<&crate::fonts::Fonts> {
        self.packs.iter().rev().find_map(|p| p.fonts.as_ref())
    }

    /// Every font file of the project's packs, a later pack's asset of the same path
    /// replacing an earlier one's, in path order: the ones its interface uses among them.
    pub fn font_assets(&self) -> Vec<&ProjectAsset> {
        self.assets.values().filter(|a| a.asset.is_font()).collect()
    }

    /// The layout of the inventory screen: the last pack's in load order that has a
    /// `ui/inventory.json` (a later pack replaces an earlier one's); `None` for plain lists.
    pub fn inventory_layout(&self) -> Option<std::sync::Arc<crate::inventory_ui::Layout>> {
        self.packs.iter().rev().find_map(|p| p.inventory_ui.clone())
    }

    /// The language files of every pack of the project, in load order, each a language tag to
    /// its texts (`docs/design/locale.md`): what a host layers over the engine's own
    /// ([`gamecraft_engine::Session::set_locale_tables`]). A pack without files is an empty
    /// layer.
    pub fn locale_tables(&self) -> Vec<BTreeMap<String, crate::locale::Table>> {
        self.packs.iter().map(|p| p.locale.clone()).collect()
    }

    /// The catalog of the project: the engine's own strings under the packs'.
    pub fn locale_catalog(&self) -> crate::locale::Catalog {
        crate::locale::Catalog::of_packs(&self.locale_tables())
    }

    /// The keys of the language files the project's files use: the HUD profiles', the
    /// inventory layout's and the menus'.
    pub fn locale_used_keys(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for entry in &self.hud_catalog().profiles {
            out.extend(entry.profile.keys());
        }
        if let Some(layout) = self.inventory_layout() {
            out.extend(layout.keys());
        }
        out.extend(self.menu_catalog().keys());
        out
    }

    /// The files of the interface the packs give, layered, as an export writes them beside a
    /// world file (`docs/design/hud.md`, *A bundle*): each HUD profile as `hud/<id>.json` and
    /// each menu as `menus/<id>.json`, with the text its file had; a later pack's profile or
    /// menu of the same id is the one kept. The engine's own menus and its built-in profile are
    /// not among them: every host has those.
    pub fn interface_files(&self) -> InterfaceFiles {
        let mut out = InterfaceFiles::default();
        for pack in &self.packs {
            for (profile, text) in pack.hud.iter().zip(&pack.hud_texts) {
                out.profiles
                    .insert(format!("hud/{}.json", profile.id), text.clone());
            }
            // A menu file that could not be read is not written: what is shown is.
            let read = pack.menus.iter().zip(&pack.menu_texts);
            for (menu, text) in read.filter(|(menu, _)| menu.broken.is_none()) {
                out.menus
                    .insert(crate::menu::menu_path(&menu.id), text.clone());
            }
        }
        out.default = self.hud_catalog().default;
        out
    }

    /// The loading screens of every pack of the project under the engine's own `default`, in
    /// load order: a later pack's screen of the same id replaces an earlier one's
    /// (`docs/design/hud.md`, *Loading screens*). A file that cannot be read is a sentence of
    /// the catalog's `problems`, and the screen before it stays.
    pub fn loading_catalog(&self) -> crate::loading::Catalog {
        let mut catalog = crate::loading::Catalog::engine();
        for pack in &self.packs {
            catalog.add_pack(&pack.manifest.id, &pack.loading);
        }
        catalog
    }

    /// The menus of every pack of the project under the engine's own (`start`, `pause`,
    /// `settings`), in load order: a later pack's menu of the same id replaces an earlier
    /// one's (`docs/design/ui.md`), as a HUD profile does. What is wrong with a menu file is
    /// among the catalog's `problems`.
    pub fn menu_catalog(&self) -> crate::menu::Catalog {
        crate::menu::Catalog::of_packs(
            &self
                .packs
                .iter()
                .map(|p| (p.manifest.id.as_str(), p.menus.as_slice()))
                .collect::<Vec<_>>(),
        )
        .linked()
        .with_assets(self.assets.keys().cloned().collect())
    }

    /// What is wrong with the project's languages, as sentences (`locale: ...`): keys of `en` a
    /// language lacks, keys nothing uses, placeholders that differ from `en`'s.
    pub fn locale_warnings(&self) -> Vec<String> {
        self.locale_catalog()
            .check(&self.locale_used_keys())
            .sentences()
    }

    /// The root pack's manifest.
    pub fn manifest(&self) -> Option<&Manifest> {
        self.packs.last().map(|p| &p.manifest)
    }

    /// The map sheets of every pack, by name (`docs/design/map.md`): a later pack's sheet of
    /// the same name replaces an earlier one's, as its asset of the same path replaces it.
    pub fn maps(&self) -> BTreeMap<&str, &crate::map::MapSheet> {
        self.packs
            .iter()
            .flat_map(|pack| pack.manifest.maps.iter())
            .map(|sheet| (sheet.name.as_str(), sheet))
            .collect()
    }

    /// The layer entities without a layer are saved to.
    pub fn default_layer(&self) -> &str {
        &self.default_layer
    }

    /// Where the loaded and saved entities, the prefabs and the world fields came from.
    pub fn provenance(&self) -> &Provenance {
        &self.provenance
    }

    /// Problems that did not stop the load (a removal of an id no earlier pack has).
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// The world as it was opened or last saved.
    pub fn saved_world(&self) -> &World {
        &self.saved
    }

    /// The layer entity `e` is in: its own, or the world's default layer.
    pub fn layer_of<'a>(&'a self, e: &'a Entity) -> &'a str {
        e.layer.as_deref().unwrap_or(&self.default_layer)
    }

    /// The root pack's files of the world as they are on disk: each line as its file holds
    /// it, except one the world says more than it does, which is as [`form`] writes it.
    /// `r` is the layering: `ids` says where each string id is among the slots, and the slot
    /// which pack defined it. The files leave `root` (their lines are moved into the answer):
    /// this is the last read of the parsed packs.
    fn own_of(&self, root: &mut Pack, r: &Resolved, world: &World) -> Own {
        let mut own = Own {
            fields: None,
            layers: BTreeMap::new(),
            cells: BTreeMap::new(),
            prefab_files: root.prefabs.keys().cloned().collect(),
            edits: None,
        };
        let Some(dir) = root.worlds.remove(&self.world) else {
            return own;
        };
        let WorldDir {
            fields,
            layers,
            cells,
            edits,
        } = dir;
        own.fields = fields;
        own.edits = edits;
        for (name, layer) in layers {
            own.layers.insert(name, self.as_on_disk(layer, r, world));
        }
        for (name, cells) in cells {
            own.cells.insert(
                name,
                cells
                    .into_iter()
                    .map(|(cell, layer)| (cell, self.as_on_disk(layer, r, world)))
                    .collect(),
            );
        }
        own
    }

    /// `layer`, a file of the root pack, as it is on disk: its lines moved as the file holds
    /// them ([`Project::line_on_disk`]).
    fn as_on_disk(&self, layer: Layer, r: &Resolved, world: &World) -> Layer {
        Layer {
            replace: layer.replace,
            entries: layer
                .entries
                .into_iter()
                .map(|entry| self.line_on_disk(entry, r, world))
                .collect(),
        }
    }

    /// The line `entry` of the root pack's files as it is on disk. A removal stays. An entity
    /// the world no longer has (a replaced layer, a removal) stays as its file holds it. One
    /// the world has stays as the file holds it when that line already is what a save writes
    /// ([`settled`]); else it is as the world holds the entity ([`form`]). A line that is so
    /// by itself needs no lookup: most lines of a project the engine wrote are.
    fn line_on_disk(&self, entry: Entry, r: &Resolved, world: &World) -> Entry {
        let Entry::Entity(raw) = entry else {
            return entry;
        };
        if settled_by_line(&raw) {
            return Entry::Entity(raw);
        };
        let raw = *raw;
        // The entity of the slot at place `i` is the one with the runtime id `i + 1`.
        let entity = r
            .ids
            .get(raw.id.as_str())
            .copied()
            .filter(|&i| r.slots.get(i).is_some_and(|s| s.pack == self.root))
            .map(|i| EntityId(i as u64 + 1))
            .and_then(|id| world.entity(id));
        match entity {
            Some(e) if !settled(&raw, e, world) => {
                #[cfg(test)]
                NORMALISED_LINES.with(|n| n.set(n.get() + 1));
                Entry::Entity(Box::new(form(&self.provenance, world, e, &raw.id)))
            }
            _ => Entry::Entity(Box::new(raw)),
        }
    }

    /// Plans the save of `world`: the minimal set of file texts, each change in the file it
    /// belongs to in the root pack; a change to something a dependency brought is written to
    /// the root pack as an override (or a removal), never to the dependency. A world that did
    /// not change writes nothing. Nothing is changed until [`Project::finish_save`].
    pub fn plan_save(&self, world: &World) -> Result<Saving, ProjectError> {
        if let Some(cells) = &self.partial {
            return Err(ProjectError::new(format!(
                "the project was opened with {} of its cells only, so its world lacks the \
                 others; open it whole (project.open without `cells`, or with `near`, which \
                 reads the rest of the cells before anything but a picture) to save",
                cells.len()
            )));
        }
        world
            .validate()
            .map_err(|e| ProjectError::new(format!("the world is not valid: {e}")))?;
        let mut plan = SavePlan::default();
        let mut provenance = self.provenance.clone();
        let mut own = self.own.clone();
        let saved_fields = world_fields(world)?;

        // String ids for entities that have none yet. Taken are the ids the dependencies
        // define (a removed one still gets its removal line) and those of the entities that
        // exist, in the provenance and in the root pack's files as they are. The id of an
        // entity of the root pack that is gone is free again: its line leaves the file and
        // nothing refers to it, so a script that replaces a layer gives its entities the same
        // ids as before (a bake of the same script writes the same files).
        let root_keys: BTreeMap<&str, EntityId> = provenance
            .entities
            .iter()
            .filter(|(_, s)| s.pack == self.root)
            .map(|(id, s)| (s.key.as_str(), *id))
            .collect();
        let gone = |key: &str| {
            root_keys
                .get(key)
                .is_some_and(|id| world.entity(*id).is_none())
        };
        let mut used: BTreeSet<String> = self.base.entities.keys().cloned().collect();
        used.extend(
            provenance
                .entities
                .iter()
                .filter(|(id, _)| world.entity(**id).is_some())
                .map(|(_, s)| s.key.clone()),
        );
        let disk = LayerFiles::new(&own.layers, &own.cells);
        for name in disk.names() {
            let Some(lines) = disk.lines(name) else {
                continue;
            };
            for entry in lines {
                let key = entry.key();
                if !gone(key) {
                    used.insert(key.to_string());
                }
            }
        }
        let mut numbered: BTreeMap<String, u64> = BTreeMap::new();
        for e in world.entities() {
            if let std::collections::btree_map::Entry::Vacant(slot) =
                provenance.entities.entry(e.id)
            {
                slot.insert(EntitySource {
                    key: new_key(&e.name, &mut used, &mut numbered),
                    pack: self.root.clone(),
                    layer: self.layer_of(e).to_string(),
                });
            }
        }

        // Which entities the root pack's files must hold, and their lines.
        let mut wanted: BTreeMap<String, (String, LayerEntity)> = BTreeMap::new();
        let mut present: BTreeSet<String> = BTreeSet::new();
        let mut moved: Vec<(EntityId, String)> = Vec::new();
        for e in world.entities() {
            let Some(source) = provenance.entities.get(&e.id) else {
                continue;
            };
            let layer = e
                .layer
                .clone()
                .unwrap_or_else(|| self.default_layer.clone());
            let form = form(&provenance, world, e, &source.key);
            present.insert(source.key.clone());
            let needed = source.pack == self.root
                || self
                    .base
                    .entities
                    .get(&source.key)
                    .is_none_or(|(l, f)| *l != layer || *f != form);
            if needed {
                moved.push((e.id, layer.clone()));
                wanted.insert(source.key.clone(), (layer, form));
            }
        }
        for (id, layer) in moved {
            if let Some(source) = provenance.entities.get_mut(&id) {
                source.pack.clone_from(&self.root);
                source.layer = layer;
            }
        }
        let mut layers: BTreeMap<String, Layer> = BTreeMap::new();
        let mut placed: BTreeSet<String> = BTreeSet::new();
        let mut names: Vec<&str> = disk.names().collect();
        names.sort_unstable();
        for name in names {
            let (Some(replace), Some(lines)) = (disk.replaces(name), disk.lines(name)) else {
                continue;
            };
            let mut entries = Vec::new();
            for entry in lines {
                let key = entry.key();
                match entry {
                    Entry::Removed(_) if !present.contains(key) => {
                        entries.push(entry.clone());
                        placed.insert(key.to_string());
                    }
                    Entry::Removed(_) => {}
                    Entry::Entity(_) => {
                        if let Some((l, form)) = wanted.get(key)
                            && l == name
                        {
                            entries.push(Entry::Entity(Box::new(form.clone())));
                            placed.insert(key.to_string());
                        }
                    }
                }
            }
            layers.insert(name.to_string(), Layer { replace, entries });
        }
        for e in world.entities() {
            let Some(source) = provenance.entities.get(&e.id) else {
                continue;
            };
            if placed.contains(&source.key) {
                continue;
            }
            if let Some((layer, form)) = wanted.get(&source.key) {
                layers
                    .entry(layer.clone())
                    .or_default()
                    .entries
                    .push(Entry::Entity(Box::new(form.clone())));
                placed.insert(source.key.clone());
            }
        }
        for (key, (layer, _)) in &self.base.entities {
            if present.contains(key) || placed.contains(key) {
                continue;
            }
            if disk.replaces(layer) == Some(true) {
                continue;
            }
            layers
                .entry(layer.clone())
                .or_default()
                .entries
                .push(Entry::Removed(key.clone()));
        }
        let mut cells_now: BTreeMap<String, BTreeMap<Cell, Layer>> = BTreeMap::new();
        let places = match self.cell_size {
            Some(_) => self.places(&layers),
            None => BTreeMap::new(),
        };
        for (name, layer) in &layers {
            let on_disk = own.cells.get(name);
            let Some(size) = self.cell_size else {
                if own.layers.get(name) != Some(layer) || on_disk.is_some() {
                    plan.writes
                        .insert(layer_path(&self.world, name), layer.to_text()?);
                }
                for cell in on_disk.into_iter().flat_map(BTreeMap::keys) {
                    plan.removes.push(cell_path(&self.world, name, *cell));
                }
                continue;
            };
            let split = split_cells(layer, size, &places);
            for (cell, part) in &split {
                if on_disk.and_then(|d| d.get(cell)) != Some(part) {
                    plan.writes
                        .insert(cell_path(&self.world, name, *cell), part.to_text()?);
                }
            }
            for cell in on_disk.into_iter().flat_map(BTreeMap::keys) {
                if !split.contains_key(cell) {
                    plan.removes.push(cell_path(&self.world, name, *cell));
                }
            }
            if self.own.layers.contains_key(name) && on_disk.is_none() {
                plan.removes.push(layer_path(&self.world, name));
            }
            cells_now.insert(name.clone(), split);
        }
        own.layers = layers;
        own.cells = cells_now;

        // world.json: a merge patch over what the dependencies give.
        let owns_world = !self.base.has_world;
        let cell_key = self.cell_key();
        let cells_changed =
            own.fields.as_ref().and_then(|f| f.get("cell_size_m")) != cell_key.as_ref();
        // Where the start view stands, for a world in cells: what a host reads first.
        let start_key = self.start_key(world);
        let start_changed = own.fields.as_ref().and_then(|f| f.get("start")) != start_key.as_ref();
        if saved_fields != self.saved_fields
            || (own.fields.is_none() && owns_world)
            || cells_changed
            || start_changed
        {
            let mut patch = diff(&self.base.fields, &saved_fields);
            let mut keep = own.fields.clone().unwrap_or_default();
            keep.retain(|k, _| {
                PROJECT_KEYS.contains(&k.as_str()) && k != "cell_size_m" && k != "start"
            });
            if let Some(v) = cell_key {
                keep.insert("cell_size_m".into(), v);
            }
            if let Some(v) = start_key {
                keep.insert("start".into(), v);
            }
            if own.fields.is_none() && owns_world {
                keep.insert(
                    "default_layer".into(),
                    Value::String(self.default_layer.clone()),
                );
            }
            patch.extend(keep);
            for key in patch.keys() {
                provenance
                    .world_fields
                    .insert(key.clone(), self.root.clone());
            }
            let mut file = Map::new();
            file.insert("gamecraft_world".into(), json!(WORLD_FORMAT));
            file.extend(patch.clone());
            plan.writes
                .insert(world_path(&self.world), pretty_ordered(&file, &WORLD_KEYS)?);
            own.fields = Some(patch);
        }

        // Terrain edits: the whole list to the root pack's file when it differs from what
        // the files give.
        let edits = world
            .terrain
            .as_ref()
            .map(|t| t.edits.to_vec())
            .unwrap_or_default();
        let given = own.edits.as_ref().unwrap_or(&self.base.edits);
        if edits != *given {
            plan.writes
                .insert(edits_path(&self.world), edits_text(&edits)?);
            own.edits = Some(edits);
        }

        // Prefabs: a changed or new one is written whole; a removed one is deleted, or
        // removed by a marker when a dependency brings it.
        for prefab in &world.prefabs {
            if self.saved.prefab(&prefab.id) == Some(prefab) {
                continue;
            }
            if !is_prefab_file_id(&prefab.id) {
                return Err(ProjectError::new(format!(
                    "the prefab `{}` cannot be saved: a prefab file is named after its id, and \
                     an id saved to a file is ASCII letters, digits, `-`, `_` and `.`; give it \
                     such an id",
                    prefab.id
                )));
            }
            plan.writes
                .insert(prefab_path(&prefab.id), prefab_file(prefab)?);
            own.prefab_files.insert(prefab.id.clone());
            provenance
                .prefabs
                .insert(prefab.id.clone(), self.root.clone());
        }
        for prefab in &self.saved.prefabs {
            if world.prefab(&prefab.id).is_some() {
                continue;
            }
            provenance.prefabs.remove(&prefab.id);
            if self.base.prefabs.contains(&prefab.id) {
                plan.writes
                    .insert(prefab_path(&prefab.id), removal_file(&prefab.id)?);
                own.prefab_files.insert(prefab.id.clone());
            } else if own.prefab_files.remove(&prefab.id) {
                plan.removes.push(prefab_path(&prefab.id));
            }
        }

        Ok(Saving {
            plan,
            next: Next {
                provenance,
                own,
                saved: world.clone(),
                saved_fields,
            },
        })
    }

    /// The side of the cells the world's layers are saved in, metres; `None`: one file per
    /// layer.
    pub fn cell_size(&self) -> Option<f64> {
        self.cell_size
    }

    /// The cells the project was loaded with, when only some were ([`Project::load_cells`]).
    pub fn partial(&self) -> Option<&BTreeSet<Cell>> {
        self.partial.as_ref()
    }

    /// Saves the world's layers in cells of `size_m` metres from the next save on (the root
    /// pack's `world.json` gets `cell_size_m`), or in one file per layer with `None`. The old
    /// files are removed by that save.
    pub fn set_cell_size(&mut self, size_m: Option<f64>) -> Result<(), ProjectError> {
        if let Some(size) = size_m {
            check_cell_size(size, "`cell_size_m`")?;
        }
        self.cell_size = size_m;
        Ok(())
    }

    /// What the root pack's `world.json` holds as `start`: the place of the start view of
    /// `world` ([`crate::streaming::start_view`]) when the world is saved in cells, so that a
    /// host can read the cells round it first without reading any cell to find it; nothing
    /// for a world in one file per layer (there is nothing to read first) or without a start
    /// view, and `null` then to drop a dependency's.
    fn start_key(&self, world: &World) -> Option<Value> {
        let inherited = self.base.fields.get("start");
        let found = self
            .cell_size
            .and_then(|_| crate::streaming::start_view(world))
            .map(|start| json!([start.at[0], start.at[1]]));
        match found {
            Some(v) if inherited == Some(&v) => None,
            Some(v) => Some(v),
            None if inherited.is_some_and(|v| !v.is_null()) => Some(Value::Null),
            None => None,
        }
    }

    /// What the root pack's `world.json` holds as `cell_size_m`: nothing when the dependencies
    /// give the same, `null` to drop a dependency's.
    fn cell_key(&self) -> Option<Value> {
        let inherited = self.base.fields.get("cell_size_m").and_then(Value::as_f64);
        match self.cell_size {
            Some(v) if inherited == Some(v) => None,
            Some(v) => Some(json!(v)),
            None if inherited.is_some() => Some(Value::Null),
            None => None,
        }
    }

    /// Where each line of the root pack's `layers` stands for its cell: the position of the
    /// entity at the top of its chain of parents, by string id (the dependencies' entities
    /// too, for a removal or a parent they bring).
    fn places(&self, layers: &BTreeMap<String, Layer>) -> BTreeMap<String, [f64; 3]> {
        let mut known: BTreeMap<&str, ([f64; 3], Option<&str>)> = self
            .base
            .entities
            .iter()
            .map(|(k, (_, e))| (k.as_str(), (e.position, e.parent.as_deref())))
            .collect();
        for layer in layers.values() {
            for entry in &layer.entries {
                if let Entry::Entity(e) = entry {
                    known.insert(e.id.as_str(), (e.position, e.parent.as_deref()));
                }
            }
        }
        let root_of = |key: &str| -> Option<[f64; 3]> {
            let mut at = key;
            let mut position = known.get(at)?.0;
            for _ in 0..MAX_ROOT_STEPS {
                let Some((p, parent)) = known.get(at) else {
                    break;
                };
                position = *p;
                match parent {
                    Some(up) if known.contains_key(up) => at = up,
                    _ => break,
                }
            }
            Some(position)
        };
        layers
            .values()
            .flat_map(|l| l.entries.iter())
            .filter_map(|entry| {
                let key = entry.key();
                root_of(key).map(|p| (key.to_string(), p))
            })
            .collect()
    }

    /// Takes the state of a save whose files were written.
    pub fn finish_save(&mut self, saving: Saving) {
        self.provenance = saving.next.provenance;
        self.own = saving.next.own;
        self.saved = saving.next.saved;
        self.saved_fields = saving.next.saved_fields;
    }

    /// What the project holds, as JSON: packs, worlds, the layers of the current world with
    /// their entity counts, prefabs with their packs, and what changed since it was opened or
    /// last saved (the files a save would write).
    pub fn info(&self, world: &World) -> Result<Value, ProjectError> {
        let packs: Vec<Value> = self
            .packs
            .iter()
            .map(|p| {
                json!({
                    "id": p.manifest.id,
                    "name": p.manifest.name,
                    "version": p.manifest.version,
                    "location": p.location,
                    "depends": p.manifest.depends.iter().map(|d| d.id.clone()).collect::<Vec<_>>(),
                    "worlds": p.manifest.worlds,
                    "root": p.manifest.id == self.root,
                })
            })
            .collect();
        let mut counts: BTreeMap<String, u64> = BTreeMap::new();
        for e in world.entities() {
            *counts.entry(self.layer_of(e).to_string()).or_insert(0) += 1;
        }
        for layer in LayerFiles::new(&self.own.layers, &self.own.cells).names() {
            counts.entry(layer.to_string()).or_insert(0);
        }
        for (layer, _) in self.base.entities.values() {
            counts.entry(layer.clone()).or_insert(0);
        }
        let names = ordered(counts.keys(), &self.layer_order);
        let layers: Vec<Value> = names
            .iter()
            .map(|name| {
                json!({
                    "name": name,
                    "entities": counts.get(name).copied().unwrap_or(0),
                    "default": *name == self.default_layer,
                })
            })
            .collect();
        let prefabs: Vec<Value> = world
            .prefabs
            .iter()
            .map(|p| {
                json!({
                    "id": p.id,
                    "pack": self.provenance.prefabs.get(&p.id),
                    "instances": world.prefab_instances(&p.id).len(),
                })
            })
            .collect();
        // A project loaded in part is not saved, so it has no files to write.
        let plan = match &self.partial {
            Some(_) => SavePlan::default(),
            None => self.plan_save(world)?.plan,
        };
        let (mut added, mut changed, mut removed) = (0u64, 0u64, 0u64);
        for e in world.entities() {
            match self.saved.entity(e.id) {
                None => added += 1,
                Some(old) if old != e => changed += 1,
                Some(_) => {}
            }
        }
        for e in self.saved.entities() {
            if world.entity(e.id).is_none() {
                removed += 1;
            }
        }
        let prefabs_changed: Vec<&str> = world
            .prefabs
            .iter()
            .filter(|p| self.saved.prefab(&p.id) != Some(*p))
            .map(|p| p.id.as_str())
            .chain(
                self.saved
                    .prefabs
                    .iter()
                    .filter(|p| world.prefab(&p.id).is_none())
                    .map(|p| p.id.as_str()),
            )
            .collect();
        // The font files of the packs (`docs/design/ui.md`, *Fonts*): each with its licence, and
        // which of them the interface is written in (`use`: `body`, `title`, or null).
        let used = self.fonts();
        let fonts: Vec<Value> = self
            .font_assets()
            .iter()
            .map(|a| {
                let path = format!("assets/{}", a.asset.path);
                let is = |f: &crate::fonts::FontFile| format!("assets/{}", f.path) == path;
                let use_ = match used {
                    Some(fonts) if is(&fonts.body) => "body",
                    Some(fonts) if fonts.title_or_body().path == a.asset.path => "title",
                    _ => "",
                };
                json!({
                    "path": a.asset.path,
                    "pack": a.pack,
                    "license": a.asset.record.license,
                    "author": a.asset.record.author,
                    "source_url": a.asset.record.source_url,
                    "title": a.asset.record.title,
                    "bytes": a.asset.bytes,
                    "use": if use_.is_empty() { Value::Null } else { json!(use_) },
                })
            })
            .collect();
        Ok(json!({
            "root": self.root,
            "world": self.world,
            "worlds": self.worlds,
            "default_layer": self.default_layer,
            "packs": packs,
            "layers": layers,
            "prefabs": prefabs,
            "fonts": fonts,
            "sounds": self.sounds.info(),
            "entities": world.entity_count(),
            "changes": {
                "entities_added": added,
                "entities_changed": changed,
                "entities_removed": removed,
                "prefabs_changed": prefabs_changed,
                "world_fields_changed": world_fields(world)? != self.saved_fields,
                "terrain_edits_changed": world.terrain.as_ref().map(|t| &t.edits)
                    != self.saved.terrain.as_ref().map(|t| &t.edits),
                "files": plan.writes.keys().collect::<Vec<_>>(),
                "removes": plan.removes,
            },
            "cell_size_m": self.cell_size,
            "cells": self.partial.as_ref().map(|c| c.iter().map(|c| [c.x, c.z]).collect::<Vec<_>>()),
            "warnings": self.warnings,
        }))
    }
}

/// Whether the line `raw` of the root pack's files is what a save writes again, whatever the
/// world made of it: an entity of its own whose components are written out, or an instance
/// without overrides. The world took the line's fields as they are (a tilt of `-0.0` is the 0
/// the file leaves out). A line without `components` is not: the world gives the entity `[]`,
/// and a save writes that.
/// A prefab file's text: the format version first ([`crate::pack::PREFAB_FILE_FORMAT`]),
/// then the prefab as the world document holds it. The key is written by a wrapper around
/// the prefab, never by `Prefab` itself, so the world document's text, and with it the state
/// hash, is as it was.
fn prefab_file(prefab: &gamecraft_world::Prefab) -> Result<String, ProjectError> {
    #[derive(serde::Serialize)]
    struct File<'a> {
        gamecraft_prefab: u32,
        #[serde(flatten)]
        prefab: &'a gamecraft_world::Prefab,
    }
    pretty_typed(&File {
        gamecraft_prefab: crate::pack::PREFAB_VERSION,
        prefab,
    })
}

/// The text of the marker that removes the prefab `id` of a pack below: a prefab file, so it
/// says the format version too.
fn removal_file(id: &str) -> Result<String, ProjectError> {
    #[derive(serde::Serialize)]
    struct Marker<'a> {
        gamecraft_prefab: u32,
        id: &'a str,
        removed: bool,
    }
    pretty_typed(&Marker {
        gamecraft_prefab: crate::pack::PREFAB_VERSION,
        id,
        removed: true,
    })
}

fn settled_by_line(raw: &LayerEntity) -> bool {
    // A line with `overrides` or `removed_components` is compared with the world below: a
    // save writes an instance's differences as the world has them, not as the line does.
    raw.overrides.is_none()
        && raw.removed_components.is_none()
        && matches!(
            (&raw.prefab, &raw.components),
            (None, Some(_)) | (Some(_), None)
        )
}

/// Whether the line `raw` of the root pack's files is what a save writes again for `e`, the
/// entity the world made of that line. The two differ only where the world says more than the
/// line does ([`settled_by_line`]): an instance keeps only the overrides that change its
/// prefab's components, in the order of those components, and only the component types it
/// lacks of the prefab, in the prefab's order (an empty list, another order or a type the
/// prefab has not is written differently, so the line is made anew).
fn settled(raw: &LayerEntity, e: &Entity, world: &World) -> bool {
    if settled_by_line(raw) {
        return true;
    }
    let Some(id) = raw.prefab.as_deref() else {
        return false;
    };
    if raw.components.is_some() {
        return false;
    }
    let Some(prefab) = world.prefab(id) else {
        return false;
    };
    let overrides_as_written = match &raw.overrides {
        None => prefab.overrides_of(&e.components).is_empty(),
        Some(given) => !given.is_empty() && prefab.overrides_of(&e.components) == *given,
    };
    let removed_as_written = match &raw.removed_components {
        None => prefab.removed_of(&e.components).is_empty(),
        Some(given) => !given.is_empty() && prefab.removed_of(&e.components) == *given,
    };
    overrides_as_written && removed_as_written
}

/// What the dependencies alone resolve to for `world`, normalised through a world document.
/// `default_layer` is the default layer of the whole project (`base_of` is given the
/// dependencies without the root pack, whose `world.json` may name it): the entities of the
/// dependencies are on the default layer exactly where a save puts them back.
/// The effect presets of the `effects.json` files of `packs`, in their order, layered by id
/// ([`crate::effects::layer`]).
fn presets_of(packs: &[&Pack]) -> Result<Vec<gamecraft_world::EffectPreset>, ProjectError> {
    crate::effects::layer(
        &packs
            .iter()
            .map(|p| {
                (
                    p.manifest.id.clone(),
                    p.file(crate::effects::EFFECTS_FILE),
                    p.presets.clone(),
                )
            })
            .collect::<Vec<_>>(),
    )
}

/// What a world document may name of `packs` that is not in it: their effect presets
/// ([`presets_of`]) and their materials, layered and checked.
fn named_by_worlds(
    packs: &[&Pack],
) -> Result<
    (
        Vec<gamecraft_world::EffectPreset>,
        BTreeMap<String, Material>,
    ),
    ProjectError,
> {
    let presets = presets_of(packs)?;
    let materials = crate::materials::layered(packs.iter().map(|p| &p.materials));
    crate::materials::check(&materials, &presets)?;
    Ok((presets, materials))
}

fn base_of(deps: &[&Pack], world: &str, default_layer: &str) -> Result<Base, ProjectError> {
    let mut resolved = resolve(deps, world)?;
    let mut base = Base {
        has_world: resolved.has_world,
        prefabs: resolved.prefabs.keys().cloned().collect(),
        ..Base::default()
    };
    if !resolved.has_world {
        return Ok(base);
    }
    let (presets, materials) = named_by_worlds(deps)?;
    let given = FromPacks {
        presets: &presets,
        materials: Some(&materials),
    };
    let built = build_world(&mut resolved, world, default_layer, given)?;
    base.fields = world_fields(&built)?;
    base.edits = built
        .terrain
        .as_ref()
        .map(|t| t.edits.to_vec())
        .unwrap_or_default();
    let keys: BTreeMap<EntityId, &str> = resolved
        .slots
        .iter()
        .enumerate()
        .map(|(i, s)| (EntityId(i as u64 + 1), s.key.as_str()))
        .collect();
    for (e, slot) in built.entities().zip(&resolved.slots) {
        let parent = e
            .parent
            .and_then(|p| keys.get(&p))
            .map(|k| (*k).to_string());
        base.entities.insert(
            slot.key.clone(),
            (
                slot.layer.clone(),
                LayerEntity::of(&built, e, &slot.key, parent),
            ),
        );
    }
    Ok(base)
}

/// `layer` split into cells of `size_m` by `places` (a line without a place goes to cell
/// `0_0`), each cell's lines in the layer's order. A layer with no lines that replaces the
/// one of earlier packs keeps that as an empty cell `0_0`.
fn split_cells(
    layer: &Layer,
    size_m: f64,
    places: &BTreeMap<String, [f64; 3]>,
) -> BTreeMap<Cell, Layer> {
    let mut out: BTreeMap<Cell, Layer> = BTreeMap::new();
    for entry in &layer.entries {
        let cell = places
            .get(entry.key())
            .map_or_else(Cell::default, |p| Cell::of(p[0], p[2], size_m));
        out.entry(cell)
            .or_insert_with(|| Layer {
                replace: layer.replace,
                entries: Vec::new(),
            })
            .entries
            .push(entry.clone());
    }
    if out.is_empty() && layer.replace {
        out.insert(
            Cell::default(),
            Layer {
                replace: true,
                entries: Vec::new(),
            },
        );
    }
    out
}

/// The file form of `e` under `key`, its parent by the parent's string id in `provenance`.
fn form(provenance: &Provenance, world: &World, e: &Entity, key: &str) -> LayerEntity {
    let parent = e.parent.map(|p| {
        provenance
            .entities
            .get(&p)
            .map_or_else(|| format!("entity-{}", p.0), |s| s.key.clone())
    });
    LayerEntity::of(world, e, key, parent)
}

/// Where everything of a resolved and built world came from.
fn provenance_of(r: &Resolved, world: &World) -> Provenance {
    let entities = world
        .entities()
        .zip(&r.slots)
        .map(|(e, s): (&Entity, &Slot)| {
            (
                e.id,
                EntitySource {
                    key: s.key.clone(),
                    pack: s.pack.clone(),
                    layer: s.layer.clone(),
                },
            )
        })
        .collect();
    Provenance {
        entities,
        prefabs: r
            .prefabs
            .iter()
            .map(|(id, (_, pack))| (id.clone(), pack.clone()))
            .collect(),
        world_fields: r.field_packs.clone(),
    }
}

/// A new string id from an entity's name (`Oak 3` -> `oak-3`), not yet in `used`, which it
/// joins. `numbered` remembers per stem the next number to try, so naming many entities alike
/// costs one try each, not one per entity named so before (44 000 walls of one name took
/// hours).
fn new_key(
    name: &str,
    used: &mut BTreeSet<String>,
    numbered: &mut BTreeMap<String, u64>,
) -> String {
    let mut stem = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            stem.push(c);
        } else if !stem.ends_with('-') && !stem.is_empty() {
            stem.push('-');
        }
        if stem.len() >= MAX_GENERATED_KEY_CHARS {
            break;
        }
    }
    let stem = stem.trim_end_matches('-');
    let stem = if stem.is_empty() { "entity" } else { stem };
    let mut key = stem.to_string();
    let next = numbered.entry(stem.to_string()).or_insert(2);
    while used.contains(&key) {
        key = format!("{stem}-{next}");
        *next = next.saturating_add(1);
    }
    used.insert(key.clone());
    key
}

/// `a, b, c`, or `none`.
fn list(items: &[String]) -> String {
    if items.is_empty() {
        "none".to_string()
    } else {
        items.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pack::parse_pack;
    use gamecraft_world::{
        Component, EntityDraft, Prefab, PrefabChild, Shape, Spawn, Tags, Terrain, TerrainSource,
    };
    use std::collections::BTreeMap;

    type Files = BTreeMap<String, String>;

    fn files(pairs: &[(&str, &str)]) -> Files {
        pairs
            .iter()
            .map(|(p, t)| ((*p).to_string(), (*t).to_string()))
            .collect()
    }

    fn source(location: &str, files: &Files) -> PackSource {
        PackSource {
            location: location.to_string(),
            files: files.clone(),
            assets: BTreeMap::new(),
            binary: BTreeMap::new(),
        }
    }

    const WALL: &str =
        r#"{"type": "shape", "kind": "box", "size": [12, 6, 0.3], "color": [0.5, 0.5, 0.5]}"#;
    const LIGHT: &str = r#"{"type": "light", "color": [1.0, 0.6, 0.2], "intensity_cd": 400, "range_m": 20, "on": false}"#;

    fn layer(lines: &[String]) -> String {
        format!(
            "{{\"gamecraft_layer\": 1, \"entities\": [\n{}\n]}}",
            lines.join(",\n")
        )
    }

    /// A line of an instance of `tower` at `x`, with its wall right after it (a project writes
    /// a prefab's children as lines of their own, under their instance).
    fn tower(id: &str, x: usize, overrides: &str) -> Vec<String> {
        let extra = if overrides.is_empty() {
            String::new()
        } else {
            format!(r#", "overrides": {overrides}"#)
        };
        vec![
            format!(
                r#"{{"id": "{id}", "name": "Tower {id}", "position": [{x}, 0, 0], "prefab": "tower"{extra}}}"#
            ),
            format!(
                r#"{{"id": "{id}-wall", "name": "Wall", "parent": "{id}", "position": [{x}, 0, -5], "components": [{WALL}]}}"#
            ),
        ]
    }

    /// A game written by hand, with lines as a person or another tool may write them and the
    /// engine never would: an entity without `components`, an instance whose one override is
    /// its prefab's own component, one with `overrides: []`, a scale of `[1, 1, 1]`, a tilt
    /// of `-0.0`; beside lines as the engine writes them (instances with overrides that
    /// change something, their children, an entity of the dependency replaced by the root
    /// pack, removals, a layer that replaces the dependency's). With `celled`, every layer
    /// of the root pack is split into cells of 256 m, each entity in the cell of its place
    /// and every cell of the replacing layer saying `replace`; without, every layer is one
    /// file. In both, a save of the unchanged world writes nothing.
    fn hand_written(celled: bool) -> BTreeMap<String, PackSource> {
        let cell_size = if celled {
            r#""cell_size_m": 256.0, "#
        } else {
            ""
        };
        let dependency = files(&[
            (
                "pack.json",
                r#"{"gamecraft_pack": 1, "id": "d", "name": "D", "worlds": ["w"]}"#,
            ),
            (
                "worlds/w/world.json",
                &format!(
                    r#"{{"gamecraft_world": 1, "name": "W", "seed": 5, "default_layer": "main", "layers": ["extra", "main"], {cell_size}"terrain": {{"cell_m": 4.0, "size_m": 256.0, "source": {{"kind": "flat", "height_m": 2.0}}}}}}"#
                ),
            ),
            (
                "prefabs/tower.json",
                r#"{"id": "tower", "name": "Tower", "components": [{"type": "tags", "tags": ["building"]}], "children": [{"name": "Wall", "offset": [0, 0, -5], "components": [{"type": "shape", "kind": "box", "size": [12, 6, 0.3]}]}]}"#,
            ),
            (
                "worlds/w/layers/main.json",
                &layer(&[
                    r#"{"id": "dep-plain", "name": "Plain", "position": [0, 5, 0], "components": [{"type": "shape", "kind": "sphere"}]}"#.to_string(),
                    r#"{"id": "dep-over", "name": "Old", "position": [40, 0, 0], "components": [{"type": "shape", "kind": "sphere"}]}"#.to_string(),
                    r#"{"id": "dep-gone", "name": "Gone", "position": [50, 0, 0], "components": []}"#.to_string(),
                ]),
            ),
            (
                "worlds/w/layers/extra.json",
                r#"{"gamecraft_layer": 1, "entities": [{"id": "dep-rock", "name": "Rock", "position": [100.5, 0, 3], "rotation_y_deg": 45, "components": [{"type": "shape", "kind": "sphere"}]}]}"#,
            ),
        ]);
        let mut main = vec![r#"{"id": "bare", "name": "Bare", "position": [1, 2, 3]}"#.to_string()];
        main.extend(tower("t1", 0, ""));
        main.extend(tower("t2", 10, r#"[{"type": "tags", "tags": ["x"]}]"#));
        main.extend(tower(
            "t3",
            20,
            r#"[{"type": "tags", "tags": ["building"]}]"#,
        ));
        main.extend(tower("t4", 30, "[]"));
        main.extend([
            format!(r#"{{"id": "dep-over", "name": "Over", "position": [40, 0, 0], "components": [{LIGHT}]}}"#),
            r#"{"id": "dep-gone", "removed": true}"#.to_string(),
            r#"{"id": "tilt", "name": "Tilt", "pitch_deg": -0.0, "roll_deg": 5, "components": [{"type": "shape", "kind": "box", "size": [1, 1, 2]}]}"#.to_string(),
            r#"{"id": "dep-rock", "removed": true}"#.to_string(),
        ]);
        let sign = r#"{"id": "sign", "name": "Sign", "position": [100, 0, 0], "scale": [1, 1, 1]}"#;
        let lamp = format!(
            r#"{{"id": "lamp", "name": "Lamp", "position": [300, 0, 0], "components": [{LIGHT}]}}"#
        );
        let root = if celled {
            files(&[
                (
                    "pack.json",
                    r#"{"gamecraft_pack": 1, "id": "p", "name": "P", "worlds": ["w"], "depends": [{"id": "d"}]}"#,
                ),
                // The root pack names the cell size itself: one it only inherits would be
                // written to its own world.json by the first save.
                (
                    "worlds/w/world.json",
                    r#"{"gamecraft_world": 1, "cell_size_m": 256.0}"#,
                ),
                ("worlds/w/layers/main/0_0.json", &layer(&main)),
                (
                    "worlds/w/layers/extra/0_0.json",
                    &format!(r#"{{"gamecraft_layer": 1, "replace": true, "entities": [{sign}]}}"#),
                ),
                (
                    "worlds/w/layers/extra/1_0.json",
                    &format!(r#"{{"gamecraft_layer": 1, "replace": true, "entities": [{lamp}]}}"#),
                ),
            ])
        } else {
            files(&[
                (
                    "pack.json",
                    r#"{"gamecraft_pack": 1, "id": "p", "name": "P", "worlds": ["w"], "depends": [{"id": "d"}]}"#,
                ),
                ("worlds/w/layers/main.json", &layer(&main)),
                (
                    "worlds/w/layers/extra.json",
                    &format!(
                        r#"{{"gamecraft_layer": 1, "replace": true, "entities": [{sign}, {lamp}]}}"#
                    ),
                ),
            ])
        };
        BTreeMap::from([
            ("d".to_string(), source("packs/d", &dependency)),
            ("p".to_string(), source("packs/p", &root)),
        ])
    }

    /// A small town as the engine writes it: instances of a prefab with children, some with
    /// overrides, and plain entities with components, in cells.
    fn written() -> (BTreeMap<String, PackSource>, World) {
        let mut world = World::new("Probe", 3);
        world.terrain = Some(Terrain {
            size_m: 8192.0,
            cell_m: 4.0,
            source: TerrainSource::Flat { height_m: 10.0 },
            ..Default::default()
        });
        world
            .put_prefab(Prefab {
                id: "house".into(),
                name: "House".into(),
                components: vec![Component::Tags(Tags {
                    tags: vec!["building".into()],
                })],
                children: (0..3)
                    .map(|i| PrefabChild {
                        name: format!("Wall {i}"),
                        offset: [8.0 * (i as f64 - 1.0), 0.0, 0.0],
                        rotation_y_deg: 0.0,
                        prefab: None,
                        components: vec![Component::Shape(Shape {
                            kind: gamecraft_world::ShapeKind::Box,
                            size: [6.0, 4.0, 0.3],
                            solid: true,
                            ..Shape::default()
                        })],
                    })
                    .collect(),
            })
            .unwrap();
        for i in 0..200u32 {
            world
                .spawn_prefab(
                    "house",
                    Spawn {
                        name: Some(format!("House {i}")),
                        position: [f64::from(i) * 37.0, 10.0, f64::from(i % 9) * 53.0],
                        rotation_y_deg: f64::from(i) * 1.5,
                        overrides: if i % 4 == 0 {
                            vec![Component::Tags(Tags {
                                tags: vec!["ruin".into()],
                            })]
                        } else {
                            Vec::new()
                        },
                        ..Spawn::default()
                    },
                )
                .unwrap();
        }
        for i in 0..100u32 {
            world
                .add_entity(EntityDraft {
                    name: format!("Block {i}"),
                    position: [f64::from(i) * 91.0, 10.0, 700.0],
                    pitch_deg: -0.0,
                    components: vec![Component::Shape(Shape {
                        kind: gamecraft_world::ShapeKind::Box,
                        size: [4.0, 2.0, 4.0],
                        solid: true,
                        ..Shape::default()
                    })],
                    ..EntityDraft::default()
                })
                .unwrap();
        }
        let (mut project, saving) =
            Project::create_cells("probe", "Probe", "main", &world, Some(256.0)).unwrap();
        let packs = BTreeMap::from([(
            "probe".to_string(),
            PackSource {
                location: "packs/probe".to_string(),
                files: saving.plan.writes.clone(),
                assets: BTreeMap::new(),
                binary: BTreeMap::new(),
            },
        )]);
        project.finish_save(saving);
        (packs, world)
    }

    /// How `own_of` read the root pack's files before its lines were kept as they are: every
    /// line made anew from the world, and a layer split into cells once more as one layer.
    /// The reading of today is checked against this one.
    fn own_as_before(project: &Project, root: &Pack, world: &World) -> Own {
        let mut own = Own {
            fields: None,
            layers: BTreeMap::new(),
            cells: BTreeMap::new(),
            prefab_files: root.prefabs.keys().cloned().collect(),
            edits: None,
        };
        let by_key: BTreeMap<&str, EntityId> = project
            .provenance
            .entities
            .iter()
            .filter(|(_, s)| s.pack == project.root)
            .map(|(id, s)| (s.key.as_str(), *id))
            .collect();
        let Some(dir) = root.worlds.get(&project.world) else {
            return own;
        };
        own.fields.clone_from(&dir.fields);
        own.edits.clone_from(&dir.edits);
        let normalised = |layer: &Layer| Layer {
            replace: layer.replace,
            entries: layer
                .entries
                .iter()
                .map(|entry| match entry {
                    Entry::Entity(raw) => by_key
                        .get(raw.id.as_str())
                        .and_then(|id| world.entity(*id))
                        .map_or_else(
                            || entry.clone(),
                            |e| {
                                Entry::Entity(Box::new(form(
                                    &project.provenance,
                                    world,
                                    e,
                                    &raw.id,
                                )))
                            },
                        ),
                    Entry::Removed(_) => entry.clone(),
                })
                .collect(),
        };
        for (name, layer) in &dir.layers {
            own.layers.insert(
                name.clone(),
                Layer {
                    replace: layer.replace,
                    entries: layer.entries.clone(),
                },
            );
        }
        for (name, cells) in &dir.cells {
            own.layers.insert(
                name.clone(),
                Layer {
                    replace: cells.values().any(|c| c.replace),
                    entries: cells
                        .values()
                        .flat_map(|c| c.entries.iter().cloned())
                        .collect(),
                },
            );
            own.cells.insert(
                name.clone(),
                cells.iter().map(|(c, l)| (*c, normalised(l))).collect(),
            );
        }
        for (name, layer) in own.layers.clone() {
            let normalised = normalised(&layer);
            own.layers.insert(name, normalised);
        }
        own
    }

    /// `own` layer by layer, by name: whether the layer says `replace` and its lines in file
    /// order (a layer split into cells as one list, its cells in order).
    fn merged(own: &Own) -> BTreeMap<String, (bool, Vec<Entry>)> {
        let mut out: BTreeMap<String, (bool, Vec<Entry>)> = BTreeMap::new();
        for (name, layer) in &own.layers {
            out.insert(name.clone(), (layer.replace, layer.entries.clone()));
        }
        for (name, cells) in &own.cells {
            let entry = out
                .entry(name.clone())
                .or_insert_with(|| (false, Vec::new()));
            for layer in cells.values() {
                entry.0 |= layer.replace;
                entry.1.extend(layer.entries.iter().cloned());
            }
        }
        out
    }

    /// The root pack's files as `project` read them are what the reading of before gives,
    /// and it made anew from the world exactly the lines that differ from it.
    fn own_agrees(packs: &BTreeMap<String, PackSource>, root: &str, normalised: usize) {
        NORMALISED_LINES.with(|n| n.set(0));
        let (project, world) = Project::load(root, packs, None).unwrap();
        assert_eq!(
            NORMALISED_LINES.with(|n| n.get()),
            normalised,
            "lines made anew from the world"
        );
        let before = own_as_before(
            &project,
            &parse_pack(&packs[root], None, manifest_of(&packs[root]).unwrap()).unwrap(),
            &world,
        );
        let after = &project.own;
        let before_layers: BTreeMap<String, (bool, Vec<Entry>)> = before
            .layers
            .iter()
            .map(|(name, layer)| (name.clone(), (layer.replace, layer.entries.clone())))
            .collect();
        assert_eq!(merged(after), before_layers, "the lines of each layer");
        assert_eq!(after.cells, before.cells, "the cells of each layer");
        assert_eq!(after.fields, before.fields);
        assert_eq!(after.edits, before.edits);
        assert_eq!(after.prefab_files, before.prefab_files);
        // And a save of the world as it was loaded writes nothing, cell by cell.
        let plan = project.plan_save(&world).unwrap().plan;
        assert!(
            plan.is_empty(),
            "an unchanged save writes: {:?}, removes {:?}",
            plan.writes.keys().collect::<Vec<_>>(),
            plan.removes
        );
    }

    #[test]
    fn the_root_packs_lines_are_kept_unless_the_world_says_more_than_they_do() {
        own_agrees(&hand_written(true), "p", 4);
        own_agrees(&hand_written(false), "p", 4);
    }

    /// A project whose root pack places a `crate` that lost its health, and a second pack
    /// above it that replaces the prefab without a health: a game a mod changed under. The
    /// world loads, the instance is as the prefab, and a save leaves the stale key out.
    fn crate_project(second_without_health: bool) -> BTreeMap<String, PackSource> {
        let health = r#", {"type": "health", "max": 100, "current": 100}"#;
        let whole = format!(
            r#"{{"id": "crate", "name": "Crate", "components": [{{"type": "shape", "kind": "box", "size": [1, 1, 1]}}{health}]}}"#
        );
        let world = r#"{"gamecraft_world": 1, "name": "W", "seed": 5, "default_layer": "main", "layers": ["main"], "terrain": {"cell_m": 4.0, "size_m": 256.0, "source": {"kind": "flat", "height_m": 0.0}}}"#;
        let mut p: BTreeMap<String, PackSource> = BTreeMap::new();
        p.insert(
            "p".to_string(),
            source(
                "p",
                &files(&[
                    (
                        "pack.json",
                        r#"{"gamecraft_pack": 1, "id": "p", "name": "P", "worlds": ["w"]}"#,
                    ),
                    ("worlds/w/world.json", world),
                    ("prefabs/crate.json", &whole),
                    (
                        "worlds/w/layers/main.json",
                        &layer(&[
                            r#"{"id": "crate-1", "name": "Crate", "position": [2, 0, 2], "prefab": "crate", "removed_components": ["health"]}"#
                                .to_string(),
                        ]),
                    ),
                ]),
            ),
        );
        if second_without_health {
            p.insert(
                "m".to_string(),
                source(
                    "m",
                    &files(&[
                        (
                            "pack.json",
                            r#"{"gamecraft_pack": 1, "id": "m", "name": "M", "worlds": ["w"], "depends": [{"id": "p"}]}"#,
                        ),
                        ("worlds/w/world.json", world),
                        (
                            "prefabs/crate.json",
                            r#"{"id": "crate", "name": "Crate", "components": [{"type": "shape", "kind": "box", "size": [1, 1, 1]}]}"#,
                        ),
                    ]),
                ),
            );
        }
        p
    }

    #[test]
    fn a_later_pack_that_replaces_the_prefab_without_the_type_still_loads() {
        let packs = crate_project(false);
        let root = "p";
        let (_, world) = Project::load(root, &packs, None).unwrap();
        let crate_id = world.find("Crate").unwrap();
        let kinds: Vec<&str> = world
            .entity(crate_id)
            .unwrap()
            .components
            .iter()
            .map(Component::kind)
            .collect();
        assert_eq!(kinds, ["shape"], "the base pack's crate lost its health");
        // The mod replaces the prefab without a health: nothing to take off, and the world
        // loads.
        let packs = crate_project(true);
        let (_, world) = Project::load("m", &packs, None).unwrap();
        let crate_id = world.find("Crate").unwrap();
        let kinds: Vec<&str> = world
            .entity(crate_id)
            .unwrap()
            .components
            .iter()
            .map(Component::kind)
            .collect();
        assert_eq!(kinds, ["shape"]);
        assert!(world.removed_components_of(crate_id).is_empty());
        // A save leaves the stale key out: the line is written once, as the instance is,
        // and the next save writes nothing.
        let (project, world) = Project::load("m", &packs, None).unwrap();
        let saving = project.plan_save(&world).unwrap();
        let written: Vec<&str> = saving.plan.writes.keys().map(String::as_str).collect();
        assert_eq!(
            written,
            ["worlds/w/layers/main.json"],
            "the line with the stale key is written anew"
        );
        let text = &saving.plan.writes["worlds/w/layers/main.json"];
        assert!(
            text.contains("\"prefab\":\"crate\"") && !text.contains("removed_components"),
            "{text}"
        );
        // The written files go into the mod's pack as a host would lay them on disk.
        let mut packs_after = packs.clone();
        let Some(mod_pack) = packs_after.get_mut("m") else {
            panic!("the mod pack");
        };
        for (path, text) in &saving.plan.writes {
            mod_pack.files.insert(path.clone(), text.clone());
        }
        let (project, after) = Project::load("m", &packs_after, None).unwrap();
        let plan = project.plan_save(&after).unwrap().plan;
        assert!(
            plan.is_empty(),
            "an unchanged save writes: {:?}, removes {:?}",
            plan.writes.keys().collect::<Vec<_>>(),
            plan.removes
        );
    }

    /// A line whose `removed_components` a save would write differently (an empty list,
    /// another order, a type the prefab has not) is made anew as the world has it; one that
    /// says exactly what the instance lacks stays as it is.
    #[test]
    fn a_line_s_removed_components_are_compared_with_what_the_instance_lacks() {
        let crate_line = |removed: &str| {
            format!(
                r#"{{"id": "crate-1", "name": "Crate", "position": [2, 0, 2], "prefab": "crate", "removed_components": {removed}}}"#
            )
        };
        let with_line = |line: String| {
            let mut packs: BTreeMap<String, PackSource> = BTreeMap::new();
            packs.insert(
                "p".to_string(),
                source(
                    "p",
                    &files(&[
                        (
                            "pack.json",
                            r#"{"gamecraft_pack": 1, "id": "p", "name": "P", "worlds": ["w"]}"#,
                        ),
                        (
                            "worlds/w/world.json",
                            r#"{"gamecraft_world": 1, "name": "W", "seed": 5, "default_layer": "main", "layers": ["main"], "terrain": {"cell_m": 4.0, "size_m": 256.0, "source": {"kind": "flat", "height_m": 0.0}}}"#,
                        ),
                        (
                            "prefabs/crate.json",
                            r#"{"id": "crate", "name": "Crate", "components": [{"type": "shape", "kind": "box", "size": [1, 1, 1]}, {"type": "health", "max": 100, "current": 100}, {"type": "tags", "tags": ["crate"]}]}"#,
                        ),
                        ("worlds/w/layers/main.json", &layer(&[line])),
                    ]),
                ),
            );
            packs
        };
        // The prefab has a health and a tag: both can be lost, in the prefab's order. A
        // line that says exactly what the instance lacks stays; one that says it otherwise
        // is made anew, and then says it as the prefab orders it, or nothing when the
        // instance lacks nothing.
        for (written, normalised, said_after) in [
            (r#"["health"]"#, 0, Some(vec!["health".to_string()])),
            (
                r#"["health", "tags"]"#,
                0,
                Some(vec!["health".to_string(), "tags".to_string()]),
            ),
            (r#"[]"#, 1, None),
            (
                r#"["tags", "health"]"#,
                1,
                Some(vec!["health".to_string(), "tags".to_string()]),
            ),
            (r#"["glow"]"#, 1, None),
            (r#"["health", "glow"]"#, 1, Some(vec!["health".to_string()])),
        ] {
            let packs = with_line(crate_line(written));
            let (_project, world) = Project::load("p", &packs, None).unwrap();
            // The line as the world would write it now.
            let entity = world.find("Crate").unwrap();
            let entity = world.entity(entity).unwrap();
            let as_written = LayerEntity::of(&world, entity, "crate-1", None);
            assert_eq!(
                as_written.removed_components.clone(),
                said_after,
                "{written}: what a save writes"
            );
            NORMALISED_LINES.with(|n| n.set(0));
            let (project, world) = Project::load("p", &packs, None).unwrap();
            assert_eq!(
                NORMALISED_LINES.with(|n| n.get()),
                normalised,
                "{written}: lines made anew from the world"
            );
            let own = &project.own.layers["main"].entries;
            let line = match own.first() {
                Some(Entry::Entity(e)) => e,
                other => panic!("{written}: {other:?}"),
            };
            assert_eq!(
                line.removed_components, said_after,
                "{written}: the line as a save writes it"
            );
            let plan = project.plan_save(&world).unwrap().plan;
            assert!(
                plan.is_empty(),
                "{written}: a second save writes {:?}",
                plan.writes.keys().collect::<Vec<_>>()
            );
        }
    }

    /// A load round a view parses the cells of the round only, though the pack holds them
    /// all (counted); the whole load after parses every cell file, and the two together
    /// give the world a whole open gives.
    #[test]
    fn a_load_round_a_view_parses_those_cells_only_and_the_whole_load_all_of_them() {
        use crate::pack::CELL_FILES_PARSED;
        let (packs, world) = written();
        let cell_files = |cells: &BTreeSet<Cell>| {
            cells
                .iter()
                .filter(|c| {
                    packs["probe"]
                        .files
                        .contains_key(&format!("worlds/main/layers/main/{c}.json"))
                })
                .count()
        };
        let all: BTreeSet<Cell> = packs["probe"]
            .files
            .keys()
            .filter_map(|p| {
                p.strip_prefix("worlds/main/layers/main/")?
                    .strip_suffix(".json")
            })
            .filter_map(Cell::parse)
            .collect();
        let opening = Project::opening("probe", &packs, None).unwrap();
        let round =
            crate::streaming::cells_round([0.0, 0.0, 0.0], 500.0, opening.cell_size_m.unwrap())
                .unwrap();
        let only: BTreeSet<Cell> = round.iter().copied().collect();
        assert!(
            only.len() > cell_files(&only),
            "cells of the round without a file"
        );
        CELL_FILES_PARSED.with(|n| n.set(0));
        let (part, part_world) = Project::load_cells("probe", &packs, None, Some(&only)).unwrap();
        assert_eq!(
            CELL_FILES_PARSED.with(|n| n.get()),
            cell_files(&only),
            "the cells of the round only"
        );
        assert!(part_world.entity_count() < world.entity_count());
        assert!(part.plan_save(&part_world).is_err());
        CELL_FILES_PARSED.with(|n| n.set(0));
        let (whole, loaded) = Project::load("probe", &packs, None).unwrap();
        assert_eq!(CELL_FILES_PARSED.with(|n| n.get()), all.len());
        assert!(whole.partial().is_none());
        let (_, again) = Project::load("probe", &packs, None).unwrap();
        assert!(
            loaded == again,
            "the world a whole open gives, ids included"
        );
        assert_eq!(loaded.entity_count(), world.entity_count());
        assert!(whole.plan_save(&loaded).unwrap().plan.is_empty());
    }

    #[test]
    fn a_project_as_the_engine_writes_it_makes_no_line_anew() {
        let (packs, world) = written();
        own_agrees(&packs, "probe", 0);
        assert!(
            packs["probe"]
                .files
                .keys()
                .any(|path| path.contains("/layers/main/"))
        );
        let (_, loaded) = Project::load("probe", &packs, None).unwrap();
        assert_eq!(loaded.entity_count(), world.entity_count());
    }
}
