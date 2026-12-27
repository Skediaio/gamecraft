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

use crate::images_ahead::ImagesAhead;
use crate::model::Rgba;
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

impl FailedDetail {
    /// The failure of `material`, whose files it names.
    pub(crate) fn of(material: &TerrainLayerMaterial, why: String) -> FailedDetail {
        FailedDetail {
            why,
            files: material.images().map(str::to_string).collect(),
        }
    }
}

/// Reads the images of `material` through `file` (by path inside `assets/`; every file the
/// read asks for goes through it, found or not, so that a read made ahead can say what it
/// saw), decoding each with `decode` and averaging it down to [`LAYER_IMAGE_SIDE`]: the base
/// colour image and the normal map, as plain data. An error says why and which files it
/// needs: a file that was not handed over, an image that cannot be read, an image with no
/// pixels.
pub fn read<'a>(
    material: &TerrainLayerMaterial,
    file: &dyn Fn(&str) -> Option<&'a Vec<u8>>,
    decode: &mut dyn FnMut(&[u8]) -> Result<Rgba, String>,
) -> Result<(Option<Rgba>, Option<Rgba>), FailedDetail> {
    let not_handed = |why: String| FailedDetail::of(material, why);
    let mut read = |path: &str| -> Result<Rgba, String> {
        let Some(bytes) = file(path) else {
            return Err(format!(
                "its file `{path}` was not handed to the renderer (the host reads the files a \
                 terrain layer's material names from the pack the world belongs to; asset.list \
                 shows what it holds)"
            ));
        };
        let img = decode(bytes).map_err(|e| format!("its image `{path}` cannot be read: {e}"))?;
        shrink_to(&img, LAYER_IMAGE_SIDE)
            .map_err(|e| format!("its image `{path}` cannot be read: {e}"))
    };
    let base = material
        .base
        .as_deref()
        .map(&mut read)
        .transpose()
        .map_err(not_handed)?;
    let normal = material
        .normal
        .as_deref()
        .map(&mut read)
        .transpose()
        .map_err(not_handed)?;
    Ok((base, normal))
}

/// Uploads the images of a layer's material as read ([`read`]): `base` in sRGB, `normal`
/// linear, both repeating. An error says why; nothing stays uploaded then.
pub fn upload_read(
    r: &mut vc::Renderer,
    material: &TerrainLayerMaterial,
    base: Option<Rgba>,
    normal: Option<Rgba>,
) -> Result<ResidentDetail, FailedDetail> {
    let not_handed = |why: String| FailedDetail::of(material, why);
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

/// Reads the images of a layer's `material` from the asset files the host handed over
/// (`files`, by path inside `assets/`) and uploads them: from a result made ahead
/// ([`crate::images_ahead::DecodeBudget::read_layer`]) when `ahead` holds one that saw these files,
/// and else read here, as before; each image decoded ahead when `ahead` holds its bytes. A
/// picture is the same either way. An error says why and which files it needs.
pub fn upload_with(
    r: &mut vc::Renderer,
    material: &TerrainLayerMaterial,
    files: &BTreeMap<String, Vec<u8>>,
    ahead: &mut ImagesAhead,
) -> Result<ResidentDetail, FailedDetail> {
    let (base, normal) = match ahead.take_layer(&images(material), files) {
        Some(made) => made.map_err(|why| FailedDetail::of(material, why)),
        None => {
            ahead.layer_made(&images(material));
            read(
                material,
                &|path: &str| files.get(path),
                &mut |bytes: &[u8]| ahead.decode(bytes),
            )
        }
    }?;
    upload_read(r, material, base, normal)
}
