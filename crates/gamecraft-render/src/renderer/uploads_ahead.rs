//! What a build uploads before it stands anything up, one thing a step between the frames of a
//! loading screen ([`super::far_ahead`]): the models, the terrain layers, the road materials
//! and the images. Each is made by the function the build makes it by and kept where the build
//! looks for it, so the build finds it there and does nothing; one that is missing after all
//! the build makes itself. Nothing that is on the GPU is let go of here: the picture there is
//! may show it.

use super::{
    MeshRoom, WorldRenderer, asset_room, layer_detail, road_surface, separable_of, terrain_surface,
    upload_asset, upload_image, upload_worn, wanted_decals, wanted_models, wanted_surfaces,
};
use crate::roads::RoadSurface;
use gamecraft_world::{EntityId, World};
use std::collections::{BTreeMap, BTreeSet};

/// One thing to upload.
enum Upload {
    /// Reads a model, for the room its meshes take.
    Room(String),
    /// A model, and how it is drawn without each set of nodes.
    Model(String),
    /// What the body and the gear of a character are drawn without.
    Worn(EntityId),
    /// The images of a painted layer of the terrain.
    Layer(usize),
    /// A road material.
    Surface(RoadSurface),
    /// An image of a decal or a road marking, and whether it is tiled.
    Decal(String, bool),
    /// An image of a sheet.
    Sheet(String),
}

/// The uploads a preparation still has to make.
pub(super) struct Uploads {
    todo: std::vec::IntoIter<Upload>,
    wanted: BTreeMap<String, BTreeSet<Vec<String>>>,
    separable: BTreeMap<String, Vec<String>>,
    /// The room of the models read so far, asked for before the first is uploaded.
    room: MeshRoom,
    total: usize,
}

impl Uploads {
    /// How many are made, and out of how many.
    pub(super) fn progress(&self) -> (u64, u64) {
        let done = self.total.saturating_sub(self.todo.len());
        (done as u64, self.total as u64)
    }
}

impl WorldRenderer {
    /// Whether a build of `world` uploads something that is not on the GPU yet.
    pub(super) fn uploads_due(&self, world: &World) -> bool {
        let models = wanted_models(world);
        models.keys().any(|asset| !self.models.contains_key(asset))
            || !self.images_due(world).is_empty()
    }

    /// The images `world` shows that are not on the GPU, a file's failure being an answer too.
    fn images_due(&self, world: &World) -> Vec<Upload> {
        let layers = world
            .terrain
            .iter()
            .flat_map(|t| t.layers.iter().enumerate());
        let layers = layers.filter(|(_, layer)| {
            let images = layer.material.as_ref().map(terrain_surface::images);
            images.is_some_and(|images| !self.layer_details.contains_key(&images))
        });
        let surfaces = wanted_surfaces(world);
        let surfaces = surfaces
            .into_iter()
            .filter(|surface| !self.surfaces.contains_key(surface));
        let decals = wanted_decals(world);
        let decals = decals
            .into_iter()
            .filter(|(image, _)| !self.decal_images.contains_key(image));
        let sheets: BTreeSet<&String> = world.sheets.values().map(|s| &s.image).collect();
        let sheets = sheets
            .into_iter()
            .filter(|image| !self.sheet_images.contains_key(*image));
        layers
            .map(|(at, _)| Upload::Layer(at))
            .chain(surfaces.map(Upload::Surface))
            .chain(decals.map(|(image, tiled)| Upload::Decal(image, tiled)))
            .chain(sheets.map(|image| Upload::Sheet(image.clone())))
            .collect()
    }

    /// Lists what the build of `view` uploads: the models first, read one by one and then
    /// uploaded one by one, since the arenas they go into grow once for all of them.
    pub(super) fn list_uploads(&self, view: &World) -> Uploads {
        let mut wanted = wanted_models(view);
        // The sets of nodes to leave out of a resident model are made here as well.
        wanted.retain(|asset, sets| match self.models.get(asset) {
            Some(Ok(model)) => sets
                .iter()
                .any(|hidden| !hidden.is_empty() && !model.variants.contains_key(hidden)),
            Some(Err(_)) => false,
            None => true,
        });
        let worn = view.entities().filter(|e| {
            e.character().is_some() && e.visible_model().is_some_and(|m| !m.wears.is_empty())
        });
        let todo: Vec<Upload> = (wanted.keys().cloned().map(Upload::Room))
            .chain(wanted.keys().cloned().map(Upload::Model))
            .chain(worn.map(|e| Upload::Worn(e.id)))
            .chain(self.images_due(view))
            .collect();
        Uploads {
            total: todo.len(),
            todo: todo.into_iter(),
            separable: separable_of(view, &self.held_separable),
            wanted,
            room: MeshRoom::default(),
        }
    }

    /// Makes the next upload; false when there was none left.
    pub(super) fn upload_step(&mut self, uploads: &mut Uploads, view: &World) -> bool {
        let Some(next) = uploads.todo.next() else {
            return false;
        };
        let files = &self.asset_files;
        // What was decoded ahead of this step is taken here, and what was not is made here.
        let decoded = &mut self.images_ahead;
        match next {
            Upload::Room(asset) => {
                let parts = uploads.separable.get(&asset).map_or(&[][..], Vec::as_slice);
                if !self.models.contains_key(&asset) {
                    self.models_ahead.keep(&asset, files, parts);
                }
                if let Some(sets) = uploads.wanted.get(&asset) {
                    uploads.room.add(asset_room(
                        &asset,
                        sets,
                        &self.models,
                        files,
                        &uploads.separable,
                        &self.models_ahead,
                        &mut self.variants_ahead,
                    ));
                }
            }
            Upload::Model(asset) => {
                let room = std::mem::take(&mut uploads.room);
                if !room.is_empty() {
                    self.renderer.reserve_meshes(room.vertices, room.indices);
                }
                let Some(sets) = uploads.wanted.remove(&asset) else {
                    return true;
                };
                let problems = upload_asset(
                    &mut self.renderer,
                    &asset,
                    sets,
                    &uploads.separable,
                    &mut self.models,
                    files,
                    &mut self.model_uploads,
                    &mut self.model_textures,
                    &mut 0,
                    &mut self.models_ahead,
                    decoded,
                    &mut self.variants_ahead,
                );
                self.problems_ahead.extend(problems);
            }
            Upload::Worn(id) => {
                if let Some(e) = view.entity(id) {
                    upload_worn(
                        &mut self.renderer,
                        e,
                        view.all_model_sockets(),
                        &mut self.models,
                        files,
                        &mut self.problems_ahead,
                        &mut 0,
                        &mut self.variants_ahead,
                    );
                }
            }
            Upload::Layer(at) => {
                let layer = view.terrain.as_ref().and_then(|t| t.layers.get(at));
                if let Some(layer) = layer {
                    layer_detail(
                        &mut self.renderer,
                        layer,
                        &mut self.layer_details,
                        files,
                        decoded,
                    );
                }
            }
            Upload::Surface(surface) => {
                let made = road_surface::upload_with(&mut self.renderer, &surface, files, decoded);
                self.surfaces.insert(surface, made);
            }
            Upload::Decal(image, tiled) => {
                let made = upload_image(&mut self.renderer, &image, files, tiled, decoded);
                self.decal_images.insert(image, made);
            }
            Upload::Sheet(image) => {
                let made = upload_image(&mut self.renderer, &image, files, false, decoded);
                self.sheet_images.insert(image, made);
            }
        }
        true
    }
}
