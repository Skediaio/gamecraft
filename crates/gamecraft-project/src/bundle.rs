//! The packs of a game as one: the catalogs an export writes beside its world file, so that
//! whoever opens the file is handed what the project is handed (`docs/design/projects.md`,
//! *An export*). [`Project::bundle`] writes them, each in the form a pack holds it, and
//! [`Bundled::read`] reads them for a host that has only their texts: a page in a browser.
//! A native host reads the folder as the pack it is ([`crate::pack_layer`]).

use std::collections::{BTreeMap, BTreeSet};

use gamecraft_world::{Ammo, EffectPreset, MarkingKind};
use serde::Serialize;

use crate::ammo::{AMMO_VERSION, NamedLoadout};
use crate::graphs::graph_path;
use crate::inventory_ui::LAYOUT_FILE;
use crate::loading::{self, LOADING_DIR};
use crate::marking::MARKINGS_VERSION;
use crate::pack::manifest_of;
use crate::{
    AMMO_FILE, EFFECTS_FILE, MARKINGS_FILE, Manifest, PackCatalogs, PackSource, Project,
    ProjectError,
};

/// The packs of a project as one pack.
#[derive(Clone, Debug, PartialEq)]
pub struct Bundle {
    /// Its manifest: every pack's sounds, HUD profiles, map sheets and defaults of the
    /// player's settings, layered, and the fonts of its interface.
    pub manifest: Manifest,
    /// Its catalogs, by path: `ammo.json`, `markings.json`, `effects.json`, `materials.json`,
    /// `ui/inventory.json`, `graphs/<id>.json`, `loading/<id>.json` and the vector layers of
    /// its map sheets. A file no pack has anything for is not there.
    pub files: BTreeMap<String, String>,
    /// The assets those files and its map sheets name, by path inside `assets/`: images, and
    /// the models of the cases its rounds throw.
    pub assets: BTreeSet<String>,
}

impl Bundle {
    /// Whether the packs give nothing a manifest or a catalog holds.
    pub fn is_empty(&self) -> bool {
        let Manifest {
            sounds,
            maps,
            hud,
            fonts,
            settings,
            ..
        } = &self.manifest;
        let named = sounds.is_empty() && maps.is_empty() && hud.is_none() && fonts.is_none();
        named && settings.is_empty() && self.files.is_empty()
    }
}

/// What a host is handed of a bundle's manifest and catalogs, read from their texts.
#[derive(Clone, Debug, PartialEq)]
pub struct Bundled {
    /// The manifest.
    pub manifest: Manifest,
    /// The catalogs, without the fonts, which are read from their files.
    pub catalogs: PackCatalogs,
    /// The effect presets.
    pub presets: Vec<EffectPreset>,
    /// The loading screens, over the engine's own.
    pub loading: loading::Catalog,
}

impl Bundled {
    /// Reads the bundle whose `files` are its `pack.json` and its catalogs, by path;
    /// `location` names them in errors.
    pub fn read(location: &str, files: BTreeMap<String, String>) -> Result<Bundled, ProjectError> {
        let source = PackSource {
            location: location.to_string(),
            files,
            ..PackSource::default()
        };
        let manifest = manifest_of(&source)?;
        let catalogs = PackCatalogs::of_packs(std::iter::once((&manifest, &source)))?;
        let mut screens = loading::Catalog::engine();
        screens.add_pack(&manifest.id, &loading_files(&source));
        let id = manifest.id.clone();
        let packs = BTreeMap::from([(id.clone(), source)]);
        let presets = crate::effects::of_packs(&packs, &[id])?;
        crate::materials::check(&catalogs.materials, &presets)?;
        Ok(Bundled {
            manifest,
            catalogs,
            presets,
            loading: screens,
        })
    }

    /// The images its catalogs name, by path inside `assets/`.
    pub fn images(&self) -> BTreeSet<String> {
        let mut out = catalog_assets(&self.catalogs, &self.loading);
        out.retain(|path| gamecraft_world::is_image_path(path));
        out
    }
}

/// The loading screen files of a pack, `(path, text)`.
pub(crate) fn loading_files(source: &PackSource) -> Vec<(String, String)> {
    let folder = format!("{LOADING_DIR}/");
    let ours = source
        .files
        .iter()
        .filter(|(path, _)| path.starts_with(&folder) && path.ends_with(".json"));
    ours.map(|(path, text)| (path.clone(), text.clone()))
        .collect()
}

#[derive(Serialize)]
struct AmmoFile<'a> {
    gamecraft_ammo: u32,
    ammo: &'a [Ammo],
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    loadouts: BTreeMap<&'a String, &'a NamedLoadout>,
}

#[derive(Serialize)]
struct MarkingsFile<'a> {
    gamecraft_markings: u32,
    markings: &'a [MarkingKind],
}

impl Project {
    /// The packs of the project as the one pack `id`, whose name for people is `name`. An
    /// error says what one pack cannot hold of them (two packs may give more map sheets
    /// than one does).
    pub fn bundle(&self, id: &str, name: &str) -> Result<Bundle, ProjectError> {
        let catalogs = self.catalogs();
        let (files, maps) = self.catalog_files(&catalogs)?;
        let mut manifest = Manifest::new(id, name, Vec::new());
        manifest.sounds = self.sound_catalog().sounds().clone();
        let interface = self.interface_files();
        if !interface.profiles.is_empty() || interface.default.is_some() {
            manifest.hud = Some(crate::hud::HudSpec {
                profiles: interface.profiles.into_keys().collect(),
                default: interface.default,
            });
        }
        manifest.maps = maps;
        manifest.settings = catalogs
            .settings
            .iter()
            .map(|(setting, value)| (setting.name().to_string(), value.to_json()))
            .collect();
        manifest.fonts = self
            .packs()
            .iter()
            .rev()
            .find_map(|pack| pack.manifest.fonts.clone());
        let mut texts = files.clone();
        texts.insert("pack.json".to_string(), manifest.to_text()?);
        // Read again before anything is written: what one pack may hold is its reader's to say.
        let read = Bundled::read("the packs as one", texts)?;
        if let Some(problem) = read.loading.problems.first() {
            return Err(ProjectError::new(problem.clone()));
        }
        Ok(Bundle {
            assets: catalog_assets(&catalogs, &self.loading_catalog()),
            manifest,
            files,
        })
    }

    /// The files of `catalogs`, and the map sheets as the manifest declares them beside those.
    fn catalog_files(
        &self,
        catalogs: &PackCatalogs,
    ) -> Result<(BTreeMap<String, String>, Vec<crate::map::MapSheet>), ProjectError> {
        let mut files = BTreeMap::new();
        let packs = self.packs();
        let loadouts: BTreeMap<_, _> = packs
            .iter()
            .flat_map(|p| &p.ammo_catalog.loadouts)
            .collect();
        if !(catalogs.ammo.is_empty() && loadouts.is_empty()) {
            let file = AmmoFile {
                gamecraft_ammo: AMMO_VERSION,
                ammo: &catalogs.ammo,
                loadouts,
            };
            files.insert(AMMO_FILE.to_string(), crate::text::pretty_typed(&file)?);
        }
        if !catalogs.markings.is_empty() {
            let file = MarkingsFile {
                gamecraft_markings: MARKINGS_VERSION,
                markings: &catalogs.markings,
            };
            files.insert(MARKINGS_FILE.to_string(), crate::text::pretty_typed(&file)?);
        }
        if !self.effect_presets().is_empty() {
            let text = crate::effects::text_of(self.effect_presets())?;
            files.insert(EFFECTS_FILE.to_string(), text);
        }
        if !catalogs.materials.is_empty() {
            let text = crate::MaterialCatalog::to_text(&catalogs.materials)?;
            files.insert(crate::MATERIALS_FILE.to_string(), text);
        }
        if let Some(text) = packs.iter().rev().find_map(|p| p.inventory_text.clone()) {
            files.insert(LAYOUT_FILE.to_string(), text);
        }
        for graph in &catalogs.graphs {
            files.insert(graph_path(&graph.id), graph.machine.to_text());
        }
        for pack in packs {
            let read = loading::Catalog::readable(&pack.loading).into_iter();
            files.extend(read.map(|(path, text)| (path.clone(), text.clone())));
        }
        let mut maps = Vec::with_capacity(catalogs.maps.len());
        for sheet in catalogs.maps.values() {
            let mut sheet = sheet.clone();
            if let Some((path, text)) = sheet.vector_file()? {
                // Two packs may each have a file of that name: the second is held in its sheet.
                match files.get(&path) {
                    Some(other) if *other != text => sheet.inline_vector(),
                    _ => {
                        files.insert(path, text);
                    }
                }
            }
            maps.push(sheet);
        }
        Ok((files, maps))
    }
}

/// The assets the catalogs and the loading screens name.
fn catalog_assets(catalogs: &PackCatalogs, screens: &loading::Catalog) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let cases = catalogs.ammo.iter().filter_map(|round| round.case.as_ref());
    out.extend(cases.map(|case| case.asset.clone()));
    let markings = catalogs.markings.iter().flat_map(MarkingKind::images);
    out.extend(markings.map(str::to_string));
    let layout = catalogs.inventory.iter().flat_map(|layout| layout.images());
    out.extend(layout.map(str::to_string));
    for sheet in catalogs.maps.values() {
        out.extend(sheet.image_paths().map(|(_, path)| path.to_string()));
        out.extend(sheet.font.iter().map(|font| font.image.clone()));
    }
    out.extend(
        screens
            .screens
            .iter()
            .flat_map(|(screen, _)| screen.images()),
    );
    out
}
