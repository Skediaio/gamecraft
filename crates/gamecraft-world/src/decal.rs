//! Decals: a flat image lying on a surface (the `decal` component), the first version of
//! wish list item 2: dirt along wall bases, oil stains, posters, bullet pocks.
//!
//! **The recipe** is an image of the pack, a size and where it lies: `size_m` `[w, h]` is the
//! quad in metres, `offset` its centre from the entity's position (times its scale, turned by
//! its yaw), `normal` the side it faces (in the entity's frame; default +Y, lying on the
//! ground), `rotation_deg` a turn about that normal, `tint`, `opacity` and `blend` how it is
//! drawn, and `repeat_m` (since 2026-12-07) repeats the image along the quad: a stain, a tide
//! mark or moss along a wall's foot. Nothing else is stored.
//!
//! **A decal is decoration.** It takes no part in the simulation: nothing collides with it,
//! no ray, line of sight or projectile hits it, and nothing stands on it. It follows its
//! entity like a shape does, and it is an asset's image, so it passes the licence gate of the
//! pack (`gamecraft-project`: a record beside the image, `asset.list`, `asset.credits`).
//!
//! How it is drawn (a quad lifted off its surface by what the depth buffer resolves at the
//! distance it is seen from; its image repeated where `repeat_m` says) is the renderer's, in
//! `gamecraft-render`.

use crate::error::Ctx;
use crate::limits::{
    DECAL_NORMAL_MIN, DECAL_REPEATS_MAX, DECAL_SIZE_MAX_M, DECAL_SIZE_MIN_M, MAX_COORDINATE_M,
};
use crate::{WorldError, is_image_path};
use serde::{Deserialize, Serialize};

/// The folder inside a pack's `assets/` that holds the images models share (the pack's
/// texture store, `gamecraft-project`): a decal's image is an asset of its own elsewhere, so
/// that `asset.list` and `asset.credits` count the decals that show it.
pub const TEXTURE_STORE_DIR: &str = "textures";

/// How a decal's transparency is drawn.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum DecalBlend {
    /// Alpha-blended over what is behind it: soft edges, stains, gradients. Default.
    #[default]
    Alpha,
    /// Cut out below 0.5 alpha: a hard-edged shape (a poster, a bullet pock), drawn in the
    /// depth pre-pass like foliage.
    Cutout,
}

impl DecalBlend {
    /// The name as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            DecalBlend::Alpha => "alpha",
            DecalBlend::Cutout => "cutout",
        }
    }
}

fn default_offset() -> [f64; 3] {
    [0.0; 3]
}

fn default_normal() -> [f64; 3] {
    [0.0, 1.0, 0.0]
}

fn default_tint() -> [f32; 3] {
    [1.0; 3]
}

fn default_opacity() -> f64 {
    1.0
}

// Bit equality for what is left out when it is the default: every other value, -0 included,
// is written and reads back the same.
fn same_bits<const N: usize>(a: &[f64; N], b: &[f64; N]) -> bool {
    a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}

fn is_default_offset(v: &[f64; 3]) -> bool {
    same_bits(v, &[0.0; 3])
}

fn is_default_normal(v: &[f64; 3]) -> bool {
    same_bits(v, &[0.0, 1.0, 0.0])
}

fn is_zero(v: &f64) -> bool {
    v.to_bits() == 0f64.to_bits()
}

fn is_default_tint(v: &[f32; 3]) -> bool {
    [1.0f32; 3]
        .iter()
        .zip(v)
        .all(|(x, y)| x.to_bits() == y.to_bits())
}

fn is_one(v: &f64) -> bool {
    v.to_bits() == 1f64.to_bits()
}

fn is_alpha(v: &DecalBlend) -> bool {
    *v == DecalBlend::Alpha
}

/// A flat image on a surface, centred `offset` from the entity's position (times its scale,
/// turned by its yaw), facing `normal`, `size_m` `[w, h]` wide and high (times the entity's
/// scale). It collides with nothing and is hit by no ray. Its `image` is a file of the pack's
/// `assets/` folder with its licence record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decal {
    /// The image's path inside the pack's `assets/` folder, ending in `.png`, `.jpg` or
    /// `.jpeg` (`decals/dirt.png`): an asset of its own with its licence record, not one of
    /// the pack's texture store (`textures/`), which holds the images models share.
    pub image: String,
    /// The quad's width and height in metres, 0.01 to 1000 each, before the entity's scale.
    pub size_m: [f64; 2],
    /// The quad's centre from the entity's position, metres in its frame (times its scale,
    /// turned by its yaw). Default `[0, 0, 0]`; written only when it is not that.
    #[serde(default = "default_offset", skip_serializing_if = "is_default_offset")]
    pub offset: [f64; 3],
    /// The side the decal faces, in the entity's frame: `[0, 1, 0]` lies on the ground facing
    /// up, `[0, 0, 1]` hangs on a wall facing +Z. Any direction, normalised when drawn; its
    /// length at least 1e-6. Default `[0, 1, 0]`; written only when it is not that.
    #[serde(default = "default_normal", skip_serializing_if = "is_default_normal")]
    pub normal: [f64; 3],
    /// A turn of the image about its normal, degrees, right-handed (counter-clockwise seen
    /// from the side the decal faces; for a decal on the ground the same way as a positive
    /// yaw). Default 0; written only when it is not 0.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rotation_deg: f64,
    /// Linear RGB the image is multiplied with, each channel 0 to 1. Default white `[1, 1, 1]`;
    /// written only when it is not that.
    #[serde(default = "default_tint", skip_serializing_if = "is_default_tint")]
    pub tint: [f32; 3],
    /// How opaque the decal is, 0 to 1, on top of the image's own alpha. Default 1; written
    /// only when it is not 1.
    #[serde(default = "default_opacity", skip_serializing_if = "is_one")]
    pub opacity: f64,
    /// `alpha` (blended, soft edges) or `cutout` (cut below 0.5 alpha, hard edges). Default
    /// `alpha`; written only when it is not that.
    #[serde(default, skip_serializing_if = "is_alpha")]
    pub blend: DecalBlend,
    /// The size of one repeat of the image along the quad's width and height, metres, before
    /// the entity's scale: the image is shown again at every multiple of it, so a stain
    /// `size_m` `[30, 0.6]` with `repeat_m` `[1, 0.6]` repeats its image 30 times along a
    /// wall's foot and shows it once from the ground up. A repeat the whole quad does not
    /// hold shows the part of the image that falls on it. At most `DECAL_REPEATS_MAX` repeats
    /// along a side. `None` (the default, written only when set): the image once over the quad.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat_m: Option<[f64; 2]>,
}

impl Decal {
    /// A decal showing `image` (a path inside a pack's `assets/` folder), `size_m` `[w, h]`
    /// metres, on the ground at its entity's position, unturned, white and fully opaque,
    /// blended.
    pub fn new(image: impl Into<String>, size_m: [f64; 2]) -> Decal {
        Decal {
            image: image.into(),
            size_m,
            offset: default_offset(),
            normal: default_normal(),
            rotation_deg: 0.0,
            tint: default_tint(),
            opacity: default_opacity(),
            blend: DecalBlend::Alpha,
            repeat_m: None,
        }
    }

    /// The same decal facing `normal` (in its entity's frame), for a wall.
    pub fn facing(mut self, normal: [f64; 3]) -> Decal {
        self.normal = normal;
        self
    }

    /// The same decal with its centre at `offset` from its entity's position.
    pub fn at(mut self, offset: [f64; 3]) -> Decal {
        self.offset = offset;
        self
    }

    /// The same decal repeating its image every `repeat_m` metres along its width and height
    /// (before the entity's scale): a stain, a tide mark or moss along a wall's foot.
    pub fn tiled(mut self, repeat_m: [f64; 2]) -> Decal {
        self.repeat_m = Some(repeat_m);
        self
    }

    /// How many times the image is shown along the quad's width and height: `size_m` over
    /// `repeat_m`, or once over the quad when `repeat_m` is not set. What the renderer's texture
    /// coordinates span; not finite for a repeat of zero (a world refuses it).
    pub fn repeats(&self) -> [f64; 2] {
        let [w, h] = self.size_m;
        match self.repeat_m {
            Some([rw, rh]) => [w / rw, h / rh],
            None => [1.0, 1.0],
        }
    }

    pub(crate) fn validate(&self, ctx: Ctx) -> Result<(), WorldError> {
        let shown: String = self
            .image
            .chars()
            .take(crate::MAX_ASSET_PATH_CHARS + 8)
            .collect();
        if is_image_path(&self.image) && self.image.starts_with(&format!("{TEXTURE_STORE_DIR}/")) {
            return Err(ctx.invalid(
                "decal.image",
                format!("{shown:?}"),
                format!(
                    "it lies in the pack's texture store ({TEXTURE_STORE_DIR}/), which holds the \
                     images models share; give a decal an image of its own elsewhere, such as \
                     \"decals/dirt.png\""
                ),
            ));
        }
        if !is_image_path(&self.image) {
            return Err(ctx.invalid(
                "decal.image",
                format!("{shown:?}"),
                format!(
                    "it must be a path inside the pack's assets/ folder ending in .png, .jpg or \
                     .jpeg, 1 to {} ASCII letters, digits, `-`, `_`, `.` and `/`, without `..`, \
                     such as \"decals/dirt.png\"",
                    crate::MAX_ASSET_PATH_CHARS
                ),
            ));
        }
        for (axis, &v) in self.size_m.iter().enumerate() {
            ctx.range(
                || format!("decal.size_m[{axis}]"),
                v,
                DECAL_SIZE_MIN_M,
                DECAL_SIZE_MAX_M,
                " metres",
            )?;
        }
        if let Some(tile) = self.repeat_m {
            for (axis, &v) in tile.iter().enumerate() {
                ctx.range(
                    || format!("decal.repeat_m[{axis}]"),
                    v,
                    DECAL_SIZE_MIN_M,
                    DECAL_SIZE_MAX_M,
                    " metres",
                )?;
            }
            // Both are finite and positive here: the repeat count is finite.
            let [w, h] = self.size_m;
            let [rw, rh] = tile;
            for (axis, side, size, repeat) in [(0, "width", w, rw), (1, "height", h, rh)] {
                if size / repeat > DECAL_REPEATS_MAX {
                    return Err(ctx.invalid(
                        format!("decal.repeat_m[{axis}]"),
                        format!("{repeat}"),
                        format!(
                            "the image would repeat {} times along the quad's {side}, more than \
                             {DECAL_REPEATS_MAX}: give a repeat of at least {:.4} metres",
                            (size / repeat).round(),
                            (size / DECAL_REPEATS_MAX).max(DECAL_SIZE_MIN_M)
                        ),
                    ));
                }
            }
        }
        for (axis, &v) in self.offset.iter().enumerate() {
            ctx.range(
                || format!("decal.offset[{axis}]"),
                v,
                -MAX_COORDINATE_M,
                MAX_COORDINATE_M,
                " metres",
            )?;
        }
        for (axis, &v) in self.normal.iter().enumerate() {
            ctx.range(
                || format!("decal.normal[{axis}]"),
                v,
                -MAX_COORDINATE_M,
                MAX_COORDINATE_M,
                "",
            )?;
        }
        let [nx, ny, nz] = self.normal;
        let length = (nx * nx + ny * ny + nz * nz).sqrt();
        if length.is_nan() || length < DECAL_NORMAL_MIN {
            return Err(ctx.invalid(
                "decal.normal",
                format!("[{nx}, {ny}, {nz}]"),
                format!(
                    "it must point out of the surface the decal lies on (its length at least \
                     {DECAL_NORMAL_MIN}): [0, 1, 0] on the ground, [0, 0, 1] on a wall facing +Z"
                ),
            ));
        }
        ctx.finite("decal.rotation_deg", self.rotation_deg)?;
        for (channel, &c) in self.tint.iter().enumerate() {
            ctx.range(
                || format!("decal.tint[{channel}]"),
                f64::from(c),
                0.0,
                1.0,
                " (linear RGB)",
            )?;
        }
        ctx.range("decal.opacity", self.opacity, 0.0, 1.0, "")
    }
}
