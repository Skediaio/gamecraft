//! The catalogs the packs of a game give beside their assets, their sounds and their
//! interface, layered in load order: the rounds, the kinds of road marking, the state
//! machines, the layout of the inventory screen, the map sheets, the fonts and the defaults of
//! the player's settings
//! ([`PackCatalogs`]). One place layers them, so that a project, a world file inside a pack
//! and an exported game hand a host the same ones.

use std::collections::BTreeMap;
use std::sync::Arc;

use gamecraft_world::{Ammo, EffectPreset, MarkingKind, Material, World};

use crate::fonts::Fonts;
use crate::graphs::{GraphEntry, GraphOf};
use crate::inventory_ui::Layout;
use crate::map::MapSheet;
use crate::pack::{graphs_of, inventory_of, markings_of, materials_of, rounds_of};
use crate::player::{PlayerDefaults, read_defaults};
use crate::{AmmoCatalog, Manifest, MarkingCatalog, PackSource, ProjectError};

/// The catalogs of a chain of packs, layered: a later pack's entry stands in for an earlier
/// one's of the same id.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PackCatalogs {
    /// The rounds of the `ammo.json` files.
    pub ammo: Vec<Ammo>,
    /// The kinds of road marking of the `markings.json` files, without the engine's own.
    pub markings: Vec<MarkingKind>,
    /// The materials of the `materials.json` files, by name.
    pub materials: BTreeMap<String, Material>,
    /// The state machines of the `graphs/` folders, by id, without the engine's own.
    pub graphs: Vec<GraphOf>,
    /// The layout of the inventory screen: the last pack's that has one.
    pub inventory: Option<Arc<Layout>>,
    /// The map sheets the manifests declare, by name.
    pub maps: BTreeMap<String, MapSheet>,
    /// The fonts of the interface: the last pack's whose manifest names any. Filled in by
    /// who has the font files ([`crate::pack_layer`], [`crate::Project::catalogs`]).
    pub fonts: Option<Fonts>,
    /// What the player's settings are until the player chooses: the last pack's word, setting
    /// by setting.
    pub settings: PlayerDefaults,
}

impl PackCatalogs {
    /// Hands `world` what its components name by id: the rounds, the kinds of road marking,
    /// `presets`, the packs' effect presets, and the materials.
    pub fn give(&self, presets: &[EffectPreset], world: &mut World) {
        world.set_ammo_catalog(self.ammo.clone());
        world.set_marking_catalog(self.markings.clone());
        world.set_effect_presets(presets.to_vec());
        world.set_material_catalog(self.materials.clone());
    }

    /// The catalogs of `packs`, in load order, each with its manifest, whose vector map
    /// layers are read; without the fonts. A file that cannot be read is an error naming it;
    /// the materials are the caller's to check beside the effect presets
    /// ([`crate::materials::check`]).
    pub(crate) fn of_packs<'a>(
        packs: impl Iterator<Item = (&'a Manifest, &'a PackSource)>,
    ) -> Result<PackCatalogs, ProjectError> {
        let (mut ammo, mut markings, mut graphs) = (Vec::new(), Vec::new(), Vec::new());
        let mut materials = Vec::new();
        let mut out = PackCatalogs::default();
        for (manifest, source) in packs {
            ammo.push(rounds_of(source)?);
            markings.push(markings_of(source)?);
            materials.push(materials_of(source)?);
            graphs.push((manifest.id.as_str(), graphs_of(source)?));
            if let Some(layout) = inventory_of(source)? {
                out.inventory = Some(layout);
            }
            let sheets = manifest.maps.iter();
            out.maps
                .extend(sheets.map(|sheet| (sheet.name.clone(), sheet.clone())));
            out.settings.extend(settings_of(manifest)?);
        }
        out.ammo = rounds(ammo.iter());
        out.markings = markings_layered(markings.iter());
        out.materials = crate::materials::layered(materials.iter());
        out.graphs = graphs_layered(graphs.iter().map(|(id, given)| (*id, given)));
        Ok(out)
    }
}

/// The defaults `manifest` gives of the player's settings.
pub(crate) fn settings_of(manifest: &Manifest) -> Result<PlayerDefaults, ProjectError> {
    read_defaults(&manifest.settings).map_err(|what| ProjectError::in_file("pack.json", what))
}

/// `items` in order, one of an id already there in the place of the earlier one.
fn by_id<'a, T: Clone + 'a>(items: impl Iterator<Item = &'a T>, id: impl Fn(&T) -> &str) -> Vec<T> {
    let mut out: Vec<T> = Vec::new();
    for item in items {
        match out.iter_mut().find(|earlier| id(earlier) == id(item)) {
            Some(earlier) => *earlier = item.clone(),
            None => out.push(item.clone()),
        }
    }
    out
}

/// The rounds of the packs' catalogs, in load order.
pub(crate) fn rounds<'a>(packs: impl Iterator<Item = &'a AmmoCatalog>) -> Vec<Ammo> {
    by_id(packs.flat_map(|pack| &pack.ammo), |round| &round.id)
}

/// The kinds of road marking of the packs' catalogs, in load order.
pub(crate) fn markings_layered<'a>(
    packs: impl Iterator<Item = &'a MarkingCatalog>,
) -> Vec<MarkingKind> {
    by_id(packs.flat_map(|pack| &pack.markings), |kind| &kind.id)
}

/// The state machines of the packs, each pack by its id, in load order: a removal takes an
/// earlier pack's away. By id.
pub(crate) fn graphs_layered<'a>(
    packs: impl Iterator<Item = (&'a str, &'a BTreeMap<String, GraphEntry>)>,
) -> Vec<GraphOf> {
    let mut out: BTreeMap<&str, GraphOf> = BTreeMap::new();
    for (pack, given) in packs {
        for (id, entry) in given {
            match entry {
                GraphEntry::Machine(machine) => {
                    let graph = GraphOf {
                        id: id.clone(),
                        pack: Some(pack.to_string()),
                        machine: Arc::clone(machine),
                    };
                    out.insert(id, graph);
                }
                GraphEntry::Removed => {
                    out.remove(id.as_str());
                }
            }
        }
    }
    out.into_values().collect()
}
