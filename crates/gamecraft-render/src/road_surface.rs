//! Road materials on the GPU: the images a road's `material` names, decoded and uploaded as a
//! model's textures are, with the `wear` of its wheel tracks baked into them. At the pinned
//! VisionCraft rev a material has no second map in other coordinates than its UVs, so the wear
//! is multiplied into a copy of the base image (darkened where worn) and goes into an
//! occlusion-roughness-metallic map (smoothed where worn), both in the image's own tile.
//! One surface per distinct material ([`RoadSurface`]), kept from one build of the scene to
//! the next and read again when one of its files changes
//! ([`crate::WorldRenderer::provide_asset`]), as models are.
//!
//! Everything here is deterministic: `f64` with `gamecraft_math`'s noise and portable powers,
//! so the same images and numbers give the same bytes on every platform.

use crate::images_ahead::ImagesAhead;
use crate::model::Rgba;
use crate::roads::RoadSurface;
use gamecraft_math::noise::fbm2;
use gamecraft_math::{Portable, StateHasher};
use gamecraft_world::RoadWear;
use std::collections::BTreeMap;
use visioncraft_render as vc;

/// Most pixels per side of a baked surface image (a larger one is averaged down).
pub const MAX_SURFACE_SIDE: u32 = 1024;
/// The side of the image baked for a surface without a base image: its colour, shaded.
pub const PLAIN_SIDE: u32 = 256;
/// Half the width of a wheel track, as a share of the tile across (0 to 1): the tracks are a
/// quarter of the way in from either edge and end well before the edges and the middle.
const TRACK_HALF_WIDTH: f64 = 0.11;
/// The share of the roughness full wear takes away (tyres polish the tracks).
const WORN_ROUGHNESS: f64 = 0.6;
/// The seed of the wear's noise: the same on every run, for every road.
const WEAR_SEED: u64 = 0x524f_4144_5745_4152;
/// Octaves of the wear's noise.
const WEAR_OCTAVES: u32 = 3;
/// Steps of the linear-to-sRGB table.
const ENCODE_STEPS: usize = 4096;

/// A road surface on the GPU: its textures, and everything to free with it.
#[derive(Debug)]
pub struct ResidentSurface {
    /// The base colour image, with the wear darkened into it.
    pub base: Option<vc::TextureId>,
    /// The normal map.
    pub normal: Option<vc::TextureId>,
    /// Occlusion 1, roughness and metallic 0: the wear's smoothing. Only with wear.
    pub orm: Option<vc::TextureId>,
    /// The asset files it was read from (a new version of one uploads it again).
    pub files: Vec<String>,
}

impl ResidentSurface {
    /// Frees its textures.
    pub fn free(self, r: &mut vc::Renderer) {
        for id in [self.base, self.normal, self.orm].into_iter().flatten() {
            r.remove_texture(id);
        }
    }
}

/// Why a road surface could not be made, and the files it was being read from.
#[derive(Debug)]
pub struct FailedSurface {
    /// The sentence that says why.
    pub why: String,
    /// The asset files it needs.
    pub files: Vec<String>,
}

impl FailedSurface {
    /// The failure of `surface`, whose files it names.
    pub(crate) fn of(surface: &RoadSurface, why: String) -> FailedSurface {
        FailedSurface {
            why,
            files: surface.files().map(str::to_string).collect(),
        }
    }
}

/// The weight of the wheel tracks at `v` (0 to 1 across the tile): 1 on each track, a quarter
/// of the way in from either edge, falling to 0 within [`TRACK_HALF_WIDTH`], so the edges and
/// the middle of the road have none.
pub fn tracks(v: f64) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    let d = (v - 0.25).abs().min((v - 0.75).abs());
    let q = d / TRACK_HALF_WIDTH;
    if q >= 1.0 {
        0.0
    } else {
        let t = 1.0 - q * q;
        t * t
    }
}

/// The wear's patches over one tile of a road's image: the tile's noise, standardized to the
/// tile, so that every tile has patches from unworn to fully worn, whatever the tile's size
/// against `scale_m` (a tile smaller than a patch would otherwise take the one value the noise
/// happens to have where the tile lies). Deterministic: the same on every run.
#[derive(Clone, Debug, PartialEq)]
pub struct WearPattern {
    strength: f64,
    along: f64,
    across: f64,
    scale: f64,
    /// The tile's noise: its mean and its spread.
    mean: f64,
    spread: f64,
}

/// Where the standardized noise reaches unworn (0) and fully worn (1).
const PATCH_Z: f64 = 0.35;
/// Samples per side of the tile the noise is standardized over.
const PATCH_GRID: usize = 16;

impl WearPattern {
    /// The wear `wear` gives over a tile of `along_m` by `across_m` metres.
    pub fn new(wear: &RoadWear, along_m: f64, across_m: f64) -> WearPattern {
        let along = if along_m.is_finite() {
            along_m.max(0.0)
        } else {
            0.0
        };
        let across = if across_m.is_finite() {
            across_m.max(0.0)
        } else {
            0.0
        };
        let scale = if wear.scale_m.is_finite() && wear.scale_m > 0.0 {
            wear.scale_m
        } else {
            1.0
        };
        let raw = |u: f64, v: f64| {
            tiling(
                u * along / scale,
                v * across / scale,
                along / scale,
                across / scale,
                u,
                v,
            )
        };
        let (mut sum, mut squares) = (0.0, 0.0);
        for i in 0..PATCH_GRID {
            for j in 0..PATCH_GRID {
                let n = raw(
                    (i as f64 + 0.5) / PATCH_GRID as f64,
                    (j as f64 + 0.5) / PATCH_GRID as f64,
                );
                sum += n;
                squares += n * n;
            }
        }
        let count = (PATCH_GRID * PATCH_GRID) as f64;
        let mean = sum / count;
        let variance = (squares / count - mean * mean).max(0.0);
        WearPattern {
            strength: if wear.strength.is_finite() {
                wear.strength.clamp(0.0, 1.0)
            } else {
                0.0
            },
            along,
            across,
            scale,
            mean,
            spread: variance.sqrt(),
        }
    }

    /// The wear at a point of the tile, 0 (none) to the strength: the tracks' weight there
    /// times a patch of the tile's noise, which repeats with the tile.
    pub fn at(&self, u: f64, v: f64) -> f64 {
        let t = tracks(v);
        if self.strength <= 0.0 || t <= 0.0 || !u.is_finite() {
            return 0.0;
        }
        let n = tiling(
            u * self.along / self.scale,
            v * self.across / self.scale,
            self.along / self.scale,
            self.across / self.scale,
            u.clamp(0.0, 1.0),
            v.clamp(0.0, 1.0),
        );
        let z = if self.spread > 1e-9 {
            (n - self.mean) / self.spread
        } else {
            0.0
        };
        self.strength * t * (0.5 + PATCH_Z * z).clamp(0.0, 1.0)
    }
}

/// The wear at a point of a tile of `along_m` by `across_m` metres ([`WearPattern::new` on
/// every call: the renderer makes a pattern once per tile and asks it per pixel).
pub fn wear_at(wear: &RoadWear, along_m: f64, across_m: f64, u: f64, v: f64) -> f64 {
    WearPattern::new(wear, along_m, across_m).at(u, v)
}

/// Value noise (three octaves in [-1, 1]) that repeats every `px` units along x and `py`
/// along y: each axis blended with a copy one period away, by `u` and `v`.
fn tiling(x: f64, y: f64, px: f64, py: f64, u: f64, v: f64) -> f64 {
    let n = |x: f64, y: f64| fbm2(WEAR_SEED, x, y, WEAR_OCTAVES, 2.0, 0.5);
    let (a, b) = (n(x, y), n(x - px, y));
    let (c, d) = (n(x, y - py), n(x - px, y - py));
    let along = a + (b - a) * u;
    let across = c + (d - c) * u;
    along + (across - along) * v
}

/// sRGB to linear and back, by tables: the decode of every byte, the encode at
/// [`ENCODE_STEPS`] steps of linear light.
struct Transfer {
    decode: [f64; 256],
    encode: [f64; ENCODE_STEPS + 1],
}

/// sRGB's curve: IEC 61966-2-1.
fn srgb_decode(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).ppowf(2.4)
    }
}

fn srgb_encode(l: f64) -> f64 {
    if l <= 0.003_130_8 {
        12.92 * l
    } else {
        1.055 * l.ppowf(1.0 / 2.4) - 0.055
    }
}

impl Transfer {
    fn new() -> Transfer {
        let mut decode = [0.0; 256];
        for (b, slot) in decode.iter_mut().enumerate() {
            *slot = srgb_decode(b as f64 / 255.0);
        }
        let mut encode = [0.0; ENCODE_STEPS + 1];
        for (i, slot) in encode.iter_mut().enumerate() {
            *slot = srgb_encode(i as f64 / ENCODE_STEPS as f64);
        }
        Transfer { decode, encode }
    }

    /// A linear value in 0..1 back to a byte.
    fn byte(&self, l: f64) -> u8 {
        if !l.is_finite() || l <= 0.0 {
            return 0;
        }
        let at = l * ENCODE_STEPS as f64;
        if at >= ENCODE_STEPS as f64 {
            return 255;
        }
        let i = at as usize;
        let Some(&lo) = self.encode.get(i) else {
            return 255;
        };
        let hi = self.encode.get(i + 1).copied().unwrap_or(lo);
        let v = lo + (hi - lo) * (at - i as f64);
        (v * 255.0 + 0.5).clamp(0.0, 255.0) as u8
    }
}

/// The images of a road surface, as they are uploaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Baked {
    /// The base colour image: the material's, darkened where worn; a white image shaded by
    /// the wear without one.
    pub base: Rgba,
    /// The normal map, as it came.
    pub normal: Option<Rgba>,
    /// The wear's roughness, as an occlusion-roughness-metallic image; `None` without wear.
    pub orm: Option<Rgba>,
}

/// Makes the images of a surface from its decoded files: the base image (averaged down to
/// [`MAX_SURFACE_SIDE`] at most) with the wear darkened into it in linear light, the normal
/// map as it is, and with wear the roughness map in the same size as the baked base. Without
/// a base image, a white one of [`PLAIN_SIDE`] a side.
pub fn bake(
    surface: &RoadSurface,
    base: Option<&Rgba>,
    normal: Option<Rgba>,
) -> Result<Baked, String> {
    let plain = || {
        Ok::<Rgba, String>(Rgba {
            width: PLAIN_SIDE,
            height: PLAIN_SIDE,
            pixels: vec![255; (PLAIN_SIDE * PLAIN_SIDE * 4) as usize],
        })
    };
    let Some(wear) = surface.wear() else {
        let base = match base {
            Some(img) => shrink(img)?,
            None => plain()?,
        };
        return Ok(Baked {
            base,
            normal,
            orm: None,
        });
    };
    let mut img = match base {
        Some(img) => shrink(img)?,
        None => plain()?,
    };
    if img.width == 0 || img.height == 0 {
        return Err("the image has no pixels".to_string());
    }
    let [along, across] = surface.tile_m();
    let pattern = WearPattern::new(&wear, along, across);
    let transfer = Transfer::new();
    let mut orm = Rgba {
        width: img.width,
        height: img.height,
        pixels: Vec::with_capacity(img.pixels.len()),
    };
    let (w, h) = (f64::from(img.width), f64::from(img.height));
    for (i, px) in img.pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let (x, y) = (
            (i % img.width as usize) as f64,
            (i / img.width as usize) as f64,
        );
        let worn = pattern.at((x + 0.5) / w, (y + 0.5) / h);
        let keep = 1.0 - worn;
        for c in px.iter_mut().take(3) {
            let linear = transfer.decode.get(*c as usize).copied().unwrap_or(0.0);
            *c = transfer.byte(linear * keep);
        }
        px[3] = 255;
        orm.pixels.extend([
            255,
            (255.0 * (1.0 - WORN_ROUGHNESS * worn) + 0.5) as u8,
            0,
            255,
        ]);
    }
    Ok(Baked {
        base: img,
        normal,
        orm: Some(orm),
    })
}

/// The image averaged down to at most [`MAX_SURFACE_SIDE`] pixels a side ([`shrink_to`]).
pub(crate) fn shrink(img: &Rgba) -> Result<Rgba, String> {
    shrink_to(img, MAX_SURFACE_SIDE)
}

/// The image averaged down to at most `max_side` pixels a side (bilinear at the centres of
/// the smaller image's pixels: a box filter for whole-number ratios); the same image when it
/// fits.
pub(crate) fn shrink_to(img: &Rgba, max_side: u32) -> Result<Rgba, String> {
    if img.width == 0 || img.height == 0 {
        return Err("the image has no pixels".to_string());
    }
    if img.width <= max_side && img.height <= max_side {
        return Ok(img.clone());
    }
    let share = f64::from(max_side) / f64::from(img.width.max(img.height));
    let width = (f64::from(img.width) * share).round().max(1.0) as u32;
    let height = (f64::from(img.height) * share).round().max(1.0) as u32;
    let mut out = Rgba {
        width,
        height,
        pixels: Vec::with_capacity((width * height * 4) as usize),
    };
    let (sw, sh) = (
        f64::from(img.width) / f64::from(width),
        f64::from(img.height) / f64::from(height),
    );
    for y in 0..height {
        for x in 0..width {
            let fx = (x as f64 + 0.5) * sw - 0.5;
            let fy = (y as f64 + 0.5) * sh - 0.5;
            out.pixels.extend(bilinear(img, fx, fy));
        }
    }
    Ok(out)
}

/// The RGBA of `img` at (`fx`, `fy`) in pixel centres, bilinear, clamped to the edges.
fn bilinear(img: &Rgba, fx: f64, fy: f64) -> [u8; 4] {
    let at = |x: i64, y: i64| -> [f64; 4] {
        let x = x.clamp(0, i64::from(img.width) - 1) as usize;
        let y = y.clamp(0, i64::from(img.height) - 1) as usize;
        let i = (y * img.width as usize + x) * 4;
        let mut out = [0.0; 4];
        for (k, slot) in out.iter_mut().enumerate() {
            *slot = img.pixels.get(i + k).copied().unwrap_or(0) as f64;
        }
        out
    };
    let (x0, y0) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - x0, fy - y0);
    let (a, b) = (at(x0 as i64, y0 as i64), at(x0 as i64 + 1, y0 as i64));
    let (c, d) = (
        at(x0 as i64, y0 as i64 + 1),
        at(x0 as i64 + 1, y0 as i64 + 1),
    );
    let mut out = [0u8; 4];
    for (slot, (((a, b), c), d)) in out.iter_mut().zip(a.iter().zip(&b).zip(&c).zip(&d)) {
        let top = a + (b - a) * tx;
        let bottom = c + (d - c) * tx;
        *slot = (top + (bottom - top) * ty + 0.5).clamp(0.0, 255.0) as u8;
    }
    out
}

/// Reads the images of `surface` through `file` (by path inside `assets/`; every file the
/// read asks for goes through it, found or not, so that a read made ahead can say what it
/// saw), decoding each with `decode`, and bakes them: what [`upload_with`] uploads, as plain
/// data. An error says why and which files it needs: a file that was not handed over, an image
/// that cannot be read, an image with no pixels.
pub fn read<'a>(
    surface: &RoadSurface,
    file: &dyn Fn(&str) -> Option<&'a Vec<u8>>,
    decode: &mut dyn FnMut(&[u8]) -> Result<Rgba, String>,
) -> Result<Baked, FailedSurface> {
    let not_handed = |why: String| FailedSurface::of(surface, why);
    let mut read = |path: &str| -> Result<Rgba, String> {
        let Some(bytes) = file(path) else {
            return Err(format!(
                "its file `{path}` was not handed to the renderer (the host reads the files a \\
                 road's material names from the pack the world belongs to; asset.list shows \\
                 what it holds)"
            ));
        };
        decode(bytes).map_err(|e| format!("its image `{path}` cannot be read: {e}"))
    };
    let base = surface
        .base
        .as_deref()
        .map(&mut read)
        .transpose()
        .map_err(not_handed)?;
    let normal = surface
        .normal
        .as_deref()
        .map(&mut read)
        .transpose()
        .map_err(not_handed)?;
    bake(surface, base.as_ref(), normal).map_err(not_handed)
}

/// Uploads the images of `surface` as `baked` ([`read`]): the base, the normal map and the
/// wear's roughness. An error says why; nothing stays uploaded then.
pub fn upload_baked(
    r: &mut vc::Renderer,
    surface: &RoadSurface,
    baked: Baked,
) -> Result<ResidentSurface, FailedSurface> {
    let not_handed = |why: String| FailedSurface::of(surface, why);
    let mut made = ResidentSurface {
        base: None,
        normal: None,
        orm: None,
        files: surface.files().map(str::to_string).collect(),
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
        made.base = Some(texture(r, &baked.base, vc::ColorSpace::Srgb)?);
        made.normal = baked
            .normal
            .as_ref()
            .map(|img| texture(r, img, vc::ColorSpace::Linear))
            .transpose()?;
        made.orm = baked
            .orm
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

/// Reads and bakes the images of `surface` from the asset files the host handed over
/// (`files`, by path inside `assets/`) and uploads them: from a result made ahead
/// ([`crate::images_ahead::DecodeBudget::bake_surface`]) when `ahead` holds one that saw these files,
/// and else read and baked here, as before; each image decoded ahead when `ahead` holds its
/// bytes. A picture is the same either way. An error says why and which files it needs.
pub fn upload_with(
    r: &mut vc::Renderer,
    surface: &RoadSurface,
    files: &BTreeMap<String, Vec<u8>>,
    ahead: &mut ImagesAhead,
) -> Result<ResidentSurface, FailedSurface> {
    let baked = match ahead.take_surface(surface, files) {
        Some(baked) => baked.map_err(|why| FailedSurface::of(surface, why)),
        None => {
            ahead.surface_made(surface);
            read(
                surface,
                &|path: &str| files.get(path),
                &mut |bytes: &[u8]| ahead.decode(bytes),
            )
        }
    }?;
    upload_baked(r, surface, baked)
}

/// The renderer's material of a resident surface: the base image (or the road's colour)
/// times the tint, the normal map, the wear's roughness; rough like a flat road, puddles
/// when wet.
pub fn material(surface: &RoadSurface, resident: &ResidentSurface, roughness: f32) -> vc::Material {
    vc::Material {
        base_color: surface.factor(),
        roughness,
        base_color_map: resident.base,
        normal_map: resident.normal,
        orm_map: resident.orm,
        puddles: true,
        ..Default::default()
    }
}

/// A hash of a baked surface's bytes, for tests that the same inputs give the same image.
pub fn baked_hash(baked: &Baked) -> u64 {
    let mut h = StateHasher::new();
    for img in std::iter::once(&baked.base)
        .chain(baked.normal.iter())
        .chain(baked.orm.iter())
    {
        h.write_u32(img.width);
        h.write_u32(img.height);
        h.write_bytes(&img.pixels);
    }
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{Road, RoadMaterial, RoadWear};

    fn surface(wear: Option<RoadWear>) -> RoadSurface {
        RoadSurface::of(&Road {
            material: Some(RoadMaterial {
                base: Some("roads/a.png".into()),
                ..RoadMaterial::default()
            }),
            wear,
            ..Road::new(vec![[0.0, 0.0], [10.0, 0.0]])
        })
    }

    fn white(side: u32) -> Rgba {
        Rgba {
            width: side,
            height: side,
            pixels: vec![255; (side * side * 4) as usize],
        }
    }

    /// The mean of a channel over the rows `rows` (by `v` range) of an image.
    fn mean_channel(img: &Rgba, rows: std::ops::Range<f64>, channel: usize) -> f64 {
        let (mut sum, mut n) = (0.0, 0usize);
        for (i, px) in img.pixels.as_chunks::<4>().0.iter().enumerate() {
            let v = ((i / img.width as usize) as f64 + 0.5) / f64::from(img.height);
            if rows.contains(&v) {
                sum += f64::from(px[channel]);
                n += 1;
            }
        }
        sum / n as f64
    }

    #[test]
    fn the_tracks_are_two_bands_a_quarter_in_from_the_edges() {
        assert_eq!(tracks(0.25), 1.0);
        assert_eq!(tracks(0.75), 1.0);
        for v in [
            0.0,
            0.1,
            0.14,
            0.36,
            0.5,
            0.64,
            0.86,
            0.9,
            1.0,
            -1.0,
            2.0,
            f64::NAN,
        ] {
            assert!(tracks(v) < 1e-9, "{v}: {}", tracks(v));
        }
        assert!(tracks(0.14) < 1e-9 && tracks(0.36) < 1e-9);
        assert!(tracks(0.2) > 0.5 && tracks(0.3) > 0.5);
        // Symmetric about the middle.
        for i in 0..=100 {
            let v = i as f64 / 100.0;
            assert!((tracks(v) - tracks(1.0 - v)).abs() < 1e-12);
        }
    }

    #[test]
    fn wear_is_strongest_in_the_tracks_patchy_and_repeats_with_the_tile() {
        let wear = RoadWear {
            strength: 0.6,
            scale_m: 1.5,
        };
        let at = |u: f64, v: f64| wear_at(&wear, 4.0, 6.0, u, v);
        // Nothing at the edges or the middle, however noisy.
        for i in 0..=200 {
            let u = i as f64 / 200.0;
            assert_eq!(at(u, 0.0), 0.0);
            assert_eq!(at(u, 1.0), 0.0);
            assert_eq!(at(u, 0.5), 0.0);
            assert!(at(u, 0.06) < 1e-9 && at(u, 0.94) < 1e-9, "{u}");
        }
        // Patchy along a track (a tile of 40 m here, 27 features): some of it barely worn,
        // some more than half, all of it within the strength.
        let wide = |u: f64, v: f64| wear_at(&wear, 40.0, 6.0, u, v);
        let along: Vec<f64> = (0..2000).map(|i| wide(i as f64 / 2000.0, 0.25)).collect();
        assert!(along.iter().all(|w| (0.0..=0.6).contains(w)), "{along:?}");
        assert!(along.iter().any(|w| *w > 0.3), "{along:?}");
        assert!(along.iter().any(|w| *w < 0.12), "{along:?}");
        let along: Vec<f64> = (0..400).map(|i| at(i as f64 / 400.0, 0.25)).collect();
        assert!(along.iter().all(|w| (0.0..=0.6).contains(w)), "{along:?}");
        // The same on every run, and it repeats with the tile: the two ends of the tile
        // agree, along and across.
        for i in 0..=50 {
            let t = i as f64 / 50.0;
            assert!((at(0.0, t) - at(1.0, t)).abs() < 1e-12);
            assert!((at(t, 0.14) - at(t, 0.86)).abs() < 1e-12 || at(t, 0.14) < 1e-9);
            // And it is continuous: a step of 1 % of the tile moves it a little.
            if t < 1.0 {
                assert!((at(t, 0.25) - at(t + 0.01, 0.25)).abs() < 0.2, "{t}");
            }
        }
        // No strength, no wear; hostile numbers give none either.
        assert_eq!(
            wear_at(
                &RoadWear {
                    strength: 0.0,
                    scale_m: 1.0
                },
                4.0,
                6.0,
                0.3,
                0.25
            ),
            0.0
        );
        for wear in [
            RoadWear {
                strength: f64::NAN,
                scale_m: 1.0,
            },
            RoadWear {
                strength: 1.0,
                scale_m: 0.0,
            },
            RoadWear {
                strength: 1.0,
                scale_m: f64::NAN,
            },
        ] {
            for (u, v) in [(0.3, 0.25), (f64::NAN, 0.25), (0.5, f64::NAN)] {
                assert!(wear_at(&wear, 4.0, 6.0, u, v).is_finite());
            }
        }
        assert!(
            wear_at(
                &RoadWear {
                    strength: 1.0,
                    scale_m: 1.0
                },
                0.0,
                0.0,
                0.3,
                0.25
            )
            .is_finite()
        );
    }

    #[test]
    fn the_transfer_round_trips_every_byte() {
        let t = Transfer::new();
        for b in 0..=255u8 {
            let back = t.byte(t.decode[b as usize]);
            assert!(back.abs_diff(b) <= 1, "{b} -> {back}");
        }
        assert_eq!(t.byte(0.0), 0);
        assert_eq!(t.byte(1.0), 255);
        assert_eq!(t.byte(f64::NAN), 0);
    }

    #[test]
    fn wear_darkens_and_smooths_the_tracks_and_leaves_the_edges() {
        let worn = surface(Some(RoadWear {
            strength: 0.8,
            scale_m: 1.0,
        }));
        let plain = surface(None);
        let base = white(64);
        // Without wear the base image is the file's bytes, and there is no roughness map.
        let baked = bake(&plain, Some(&base), None).unwrap();
        assert_eq!(baked.base, base);
        assert!(baked.orm.is_none());
        // With wear: the edges and the middle stay white, the tracks darken.
        let baked = bake(&worn, Some(&base), None).unwrap();
        assert_eq!((baked.base.width, baked.base.height), (64, 64));
        let edge = (mean_channel(&baked.base, 0.0..0.06, 1)
            + mean_channel(&baked.base, 0.94..1.0, 1))
            / 2.0;
        assert_eq!(edge, 255.0, "the edges are not worn");
        assert_eq!(
            mean_channel(&baked.base, 0.47..0.53, 1),
            255.0,
            "the middle is not worn"
        );
        let track = (mean_channel(&baked.base, 0.22..0.28, 1)
            + mean_channel(&baked.base, 0.72..0.78, 1))
            / 2.0;
        println!("edges {edge}, tracks {track}");
        assert!(track < 228.0, "the tracks are darker: {track}");
        assert!(edge > track + 25.0);
        // Grey: the three channels alike (the base was white).
        let band = mean_channel(&baked.base, 0.22..0.28, 1);
        for c in 0..3 {
            assert!((mean_channel(&baked.base, 0.22..0.28, c) - band).abs() < 1e-9);
        }
        // The darkest pixels of a track are well below the mean, the lightest near white: patches.
        let mut lanes: Vec<u8> = baked
            .base
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                let v = ((i / 64) as f64 + 0.5) / 64.0;
                (0.24..0.26).contains(&v)
            })
            .map(|(_, px)| px[1])
            .collect();
        lanes.sort_unstable();
        // Some patches more than half worn (below 205: 0.6 of the light left at most), some
        // barely worn (above 235).
        assert!(lanes[0] < 205, "{lanes:?}");
        assert!(lanes[lanes.len() - 1] > 235, "{lanes:?}");
        // The roughness map: 1 (255) where nothing is worn, lower in the tracks, occlusion 1
        // and metallic 0 everywhere.
        let orm = baked.orm.as_ref().unwrap();
        assert_eq!((orm.width, orm.height), (64, 64));
        assert_eq!(mean_channel(orm, 0.0..0.06, 1), 255.0);
        let rough = (mean_channel(orm, 0.22..0.28, 1) + mean_channel(orm, 0.72..0.78, 1)) / 2.0;
        assert!(rough < 240.0 && rough > 180.0, "{rough}");
        assert!(
            orm.pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|px| px[0] == 255 && px[2] == 0 && px[3] == 255)
        );
        // The same inputs, the same bytes.
        assert_eq!(
            baked_hash(&bake(&worn, Some(&base), None).unwrap()),
            baked_hash(&baked)
        );
    }

    #[test]
    fn a_large_image_is_averaged_down_and_a_small_one_kept() {
        let big = Rgba {
            width: 4096,
            height: 2048,
            pixels: (0..4096 * 2048)
                .map(|i| if i % 4096 < 2048 { 255 } else { 0 })
                .flat_map(|v| [v, v, v, 255])
                .collect(),
        };
        let small = shrink(&big).unwrap();
        assert_eq!((small.width, small.height), (1024, 512));
        // The left half white, the right black: the filter keeps the halves apart.
        assert!(
            small
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|px| px[0] == 0 || px[0] == 255)
        );
        assert_eq!(mean_channel(&small, 0.0..1.0, 0), 127.5);
        let kept = shrink(&white(16)).unwrap();
        assert_eq!(kept, white(16));
        assert!(
            shrink(&Rgba {
                width: 0,
                height: 4,
                pixels: vec![]
            })
            .is_err()
        );
        // A 2 by 2 image of four different pixels, doubled.
        let quad = Rgba {
            width: 2,
            height: 2,
            pixels: vec![
                255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
            ],
        };
        let px = bilinear(&quad, 0.5, 0.5);
        assert_eq!(px, [128, 128, 128, 255], "the mean of the four");
        assert_eq!(bilinear(&quad, -5.0, 9.0), [0, 0, 255, 255], "clamped");
    }
}
