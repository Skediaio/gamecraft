//! A terrain layer's images on the GPU: the base colour image and the normal map its
//! `material` names, decoded and uploaded as a road's are ([`crate::road_surface`]), and handed
//! to VisionCraft as the layer's *detail* ([`visioncraft_render::TerrainDetail`]): a finer map
//! over the layer's own colour near the eye that tints that layer only, at `strength`, and is
//! faded out by `fade_m`, so a field reads as grass up close and is its flat colour from afar.
//! VisionCraft copies every layer's maps into its own arrays when the layers are set
//! ([`visioncraft_render::Renderer::set_terrain_layers`]).
//!
//! One upload per distinct pair of images ([`LayerImages`]), kept from one build of the scene
//! to the next and read again when one of its files changes
//! ([`crate::WorldRenderer::provide_asset`]), as a road's surface is. The images are averaged
//! down to the side VisionCraft keeps ([`LAYER_IMAGE_SIDE`]) before they are uploaded.

use crate::model::{Rgba, decode_image};
use crate::road_surface::shrink_to;
use gamecraft_world::TerrainLayerMaterial;
use std::collections::BTreeMap;
use visioncraft_render as vc;

/// The side in pixels the images are averaged down to before they are uploaded: the side
/// VisionCraft keeps of a layer's maps (it resamples them on the GPU into its arrays, 512
/// at the pinned rev; a larger upload would only cost memory).
pub const LAYER_IMAGE_SIDE: u32 = 512;

/// The images a layer's material names, the key of their upload: the base colour image's path
/// and the normal map's, inside `assets/`.
pub type LayerImages = (Option<String>, Option<String>);

/// The images of the layers' materials on the GPU: those uploaded, by the images they were
/// read from.
pub type LayerDetails = BTreeMap<LayerImages, Result<ResidentDetail, FailedDetail>>;

/// A layer's images on the GPU: its textures.
#[derive(Debug)]
pub struct ResidentDetail {
    /// The base colour image.
    pub base: Option<vc::TextureId>,
    /// The normal map.
    pub normal: Option<vc::TextureId>,
    /// The asset files it was read from (a new version of one uploads it again).
    pub files: Vec<String>,
}

impl ResidentDetail {
    /// Frees its textures.
    pub fn free(self, r: &mut vc::Renderer) {
        for id in [self.base, self.normal].into_iter().flatten() {
            r.remove_texture(id);
        }
    }

    /// What the renderer is told of the layer `material` over these images: VisionCraft's
    /// detail of the layer.
    pub fn detail(&self, material: &TerrainLayerMaterial) -> vc::TerrainDetail {
        vc::TerrainDetail {
            base_color_map: self.base,
            normal_map: self.normal,
            tile_m: material.tile_m as f32,
            strength: material.strength as f32,
            fade_m: material.fade_m as f32,
        }
    }
}

/// Why a layer's images could not be made, and the files it was being read from.
#[derive(Debug)]
pub struct FailedDetail {
    /// The sentence that says why.
    pub why: String,
    /// The asset files it needs.
    pub files: Vec<String>,
}

/// The images `material` names, as its upload is known by.
pub fn images(material: &TerrainLayerMaterial) -> LayerImages {
    (material.base.clone(), material.normal.clone())
}

/// Reads the images of `material` from the asset files the host handed over (`files`, by
/// path inside `assets/`) and uploads them. An error says why and which files it needs: a
/// file that was not handed over, an image that cannot be read, a texture the renderer
/// refuses; nothing stays uploaded then.
pub fn upload(
    r: &mut vc::Renderer,
    material: &TerrainLayerMaterial,
    files: &BTreeMap<String, Vec<u8>>,
) -> Result<ResidentDetail, FailedDetail> {
    let not_handed = |why: String| FailedDetail {
        why,
        files: material.images().map(str::to_string).collect(),
    };
    let read = |path: &str| -> Result<Rgba, String> {
        let Some(bytes) = files.get(path) else {
            return Err(format!(
                "its file `{path}` was not handed to the renderer (the host reads the files a \\
                 terrain layer's material names from the pack the world belongs to; asset.list \\
                 shows what it holds)"
            ));
        };
        let img =
            decode_image(bytes).map_err(|e| format!("its image `{path}` cannot be read: {e}"))?;
        shrink_to(&img, LAYER_IMAGE_SIDE)
            .map_err(|e| format!("its image `{path}` cannot be read: {e}"))
    };
    let base = material
        .base
        .as_deref()
        .map(read)
        .transpose()
        .map_err(not_handed)?;
    let normal = material
        .normal
        .as_deref()
        .map(read)
        .transpose()
        .map_err(not_handed)?;
    let mut made = ResidentDetail {
        base: None,
        normal: None,
        files: material.images().map(str::to_string).collect(),
    };
    let texture = |r: &mut vc::Renderer, img: &Rgba, space: vc::ColorSpace| {
        r.add_texture(&vc::TextureDesc {
            width: img.width,
            height: img.height,
            rgba8: &img.pixels,
            color_space: space,
            repeat: true,
        })
    };
    let uploaded = (|| -> Result<(), String> {
        made.base = base
            .as_ref()
            .map(|img| texture(r, img, vc::ColorSpace::Srgb))
            .transpose()?;
        made.normal = normal
            .as_ref()
            .map(|img| texture(r, img, vc::ColorSpace::Linear))
            .transpose()?;
        Ok(())
    })();
    if let Err(e) = uploaded {
        made.free(r);
        return Err(not_handed(format!(
            "its textures could not be uploaded: {e}"
        )));
    }
    Ok(made)
}
