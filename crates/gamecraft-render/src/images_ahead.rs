//! Images decoded ahead of the frames that upload them (`docs/design/streaming.md`, *Reading
//! off the frame*).
//!
//! What a build decodes on its frame is plain data work: an image's bytes become RGBA8 pixels,
//! a road surface's images are baked (averaged down, the wear darkened into them), a terrain
//! layer's images are averaged down. So it can be made elsewhere, by whoever has the time,
//! while frames are drawn: a host's thread. [`decode_image_ahead`], [`bake_surface_ahead`]
//! and [`read_layer_ahead`] touch no GPU and no renderer; they are the functions the build
//! uses, over the bytes the build would read. The renderer keeps what they made in
//! [`ImagesAhead`], and a build takes a result **by its content**: only while every file the
//! making saw is, in what the renderer holds then, exactly those bytes (or absent, as the
//! making saw); otherwise the build makes the thing itself, by the same functions over the
//! same bytes. So the picture is the same with a result ahead and without.
//!
//! What waits is bounded ([`ImagesAhead::MAX_BYTES`]): an image waits decoded until its frame
//! takes it, and a large game's models alone decode to more than the bound. At the bound the
//! smallest results waiting are dropped first (the cheapest to make again on the spot), and a
//! result dearer than the whole bound is not kept. Counted, not timed ([`ImageDecodes`]).

use crate::model::{Rgba, decode_image};
use crate::road_surface::Baked;
use crate::roads::RoadSurface;
use crate::terrain_surface::LayerImages;
use gamecraft_project::textures::content_hash;
use gamecraft_world::TerrainLayerMaterial;
use gamecraft_world::named::Look;
use std::cell::Cell;
use std::collections::BTreeMap;

/// An image decoded ahead ([`decode_image_ahead`]): the bytes a thread saw, and what it made
/// of them. A build takes it in the place of its own decode only while the bytes it holds are
/// these.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageAhead {
    /// The encoded image (PNG or JPEG) as the thread saw it.
    encoded: Vec<u8>,
    /// Decoded: RGBA8, or why it cannot be.
    decoded: Result<Rgba, String>,
    /// What it costs to wait: the encoded and the decoded bytes together.
    bytes: u64,
}

/// Decodes an image on plain data, for a host's thread: [`crate::model::decode_image`] of
/// `encoded`, with what it saw kept beside it. The size limits of the decode hold here too, so
/// a hostile file is an error ahead as it is on the spot.
pub fn decode_image_ahead(encoded: Vec<u8>) -> ImageAhead {
    let decoded = decode_image(&encoded);
    let bytes = len_of(&encoded).saturating_add(decoded.as_ref().map_or(0, rgba_bytes));
    ImageAhead {
        encoded,
        decoded,
        bytes,
    }
}

/// The bytes of a file, saturating.
fn len_of(bytes: &[u8]) -> u64 {
    u64::try_from(bytes.len()).unwrap_or(u64::MAX)
}

/// The bytes of an image's pixels.
fn rgba_bytes(img: &Rgba) -> u64 {
    len_of(&img.pixels)
}

impl ImageAhead {
    /// The encoded image the decode saw.
    pub fn encoded(&self) -> &[u8] {
        &self.encoded
    }

    /// What was made of it: the pixels, or why none.
    pub fn decoded(&self) -> Result<&Rgba, &str> {
        self.decoded.as_ref().map_err(String::as_str)
    }

    /// The encoded and the decoded bytes together.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }
}

/// Every file a read asked for, with what it saw of it: its bytes as they were, `None` for
/// one that was not there.
type Seen = BTreeMap<String, Option<Vec<u8>>>;

/// What reading a terrain layer's material gives: the base colour image and the normal map,
/// each `None` when the material names none (averaged down to [`crate::terrain_surface::LAYER_IMAGE_SIDE`]).
pub type LayerRead = (Option<Rgba>, Option<Rgba>);

/// Whether `files` holds every file of `seen` as it was seen.
fn holds(seen: &Seen, files: &BTreeMap<String, Vec<u8>>) -> bool {
    seen.iter()
        .all(|(key, seen)| files.get(key) == seen.as_ref())
}

/// The bytes of the files a read saw that were there.
fn seen_bytes(seen: &Seen) -> u64 {
    seen.values()
        .flatten()
        .map(|bytes| len_of(bytes))
        .fold(0, u64::saturating_add)
}

/// A road surface baked ahead ([`bake_surface_ahead`]): what the thread saw of the surface's
/// files and what it baked of them.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceAhead {
    surface: RoadSurface,
    seen: Seen,
    baked: Result<Baked, String>,
    bytes: u64,
}

/// Bakes the images of `surface` from `files` (asset files by their paths inside `assets/`) on
/// plain data: what `road_surface::upload_with` uploads, made by the same read and bake.
/// Plain
/// data in, plain data out: a host may call it on a thread of its own while frames are drawn.
pub fn bake_surface_ahead(
    surface: &RoadSurface,
    files: &BTreeMap<String, Vec<u8>>,
) -> SurfaceAhead {
    let seen = std::cell::RefCell::new(Seen::new());
    let baked = crate::road_surface::read(
        surface,
        &|path: &str| {
            let found = files.get(path);
            seen.borrow_mut()
                .entry(path.to_string())
                .or_insert_with(|| found.cloned());
            found
        },
        &mut decode_image,
    )
    .map_err(|failed| failed.why);
    let seen = seen.into_inner();
    let pixels = baked.as_ref().map_or(0, |baked| {
        [&baked.base]
            .into_iter()
            .chain(baked.normal.iter())
            .chain(baked.orm.iter())
            .map(rgba_bytes)
            .fold(0, u64::saturating_add)
    });
    SurfaceAhead {
        surface: surface.clone(),
        bytes: pixels.saturating_add(seen_bytes(&seen)),
        baked,
        seen,
    }
}

impl SurfaceAhead {
    /// The surface that was baked.
    pub fn surface(&self) -> &RoadSurface {
        &self.surface
    }

    /// What was baked: the images, or why none.
    pub fn baked(&self) -> Result<&Baked, &str> {
        self.baked.as_ref().map_err(String::as_str)
    }

    /// What it costs to wait.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }
}

/// The images of a terrain layer's material read ahead ([`read_layer_ahead`]): averaged down
/// to the side the upload keeps, or why they could not be; with what the thread saw of them.
#[derive(Clone, Debug, PartialEq)]
pub struct LayerAhead {
    images: LayerImages,
    seen: Seen,
    made: Result<LayerRead, String>,
    bytes: u64,
}

/// Reads the images of a layer's `material` from `files` on plain data, averaged down as the
/// upload does: what `terrain_surface::upload_with` uploads, made by the same read. Plain data
/// in,
/// plain data out: a host may call it on a thread of its own while frames are drawn.
pub fn read_layer_ahead(
    material: &TerrainLayerMaterial,
    files: &BTreeMap<String, Vec<u8>>,
) -> LayerAhead {
    let seen = std::cell::RefCell::new(Seen::new());
    let made = crate::terrain_surface::read(
        material,
        &|path: &str| {
            let found = files.get(path);
            seen.borrow_mut()
                .entry(path.to_string())
                .or_insert_with(|| found.cloned());
            found
        },
        &mut decode_image,
    )
    .map_err(|failed| failed.why);
    let seen = seen.into_inner();
    let pixels = made
        .as_ref()
        .map(|(base, normal)| {
            base.iter()
                .chain(normal)
                .map(rgba_bytes)
                .fold(0, u64::saturating_add)
        })
        .unwrap_or(0);
    LayerAhead {
        images: crate::terrain_surface::images(material),
        bytes: pixels.saturating_add(seen_bytes(&seen)),
        made,
        seen,
    }
}

impl LayerAhead {
    /// The images of the material, as its upload is known by.
    pub fn images(&self) -> &LayerImages {
        &self.images
    }

    /// What was made: the base colour image and the normal map, averaged down, or why none.
    pub fn made(&self) -> Result<&LayerRead, &str> {
        self.made.as_ref().map_err(String::as_str)
    }

    /// What it costs to wait.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }
}

/// What a host's thread makes of a look's entities besides reading their files: plain data
/// for the window's reader, by which it works out what to put in a job.
#[derive(Clone, Debug, PartialEq)]
pub enum Make {
    /// A road surface to bake ([`bake_surface_ahead`]).
    Surface(RoadSurface),
    /// The images of a terrain layer's material to read ([`read_layer_ahead`]).
    Layer(TerrainLayerMaterial),
    /// A model to read with the nodes `parts` apart
    /// ([`crate::read_model_ahead_with_parts`]): what a build reads once for the room the
    /// model takes and once for its upload, when the world gives the model parts of its own.
    Read { asset: String, parts: Vec<String> },
}

impl Make {
    /// The files it reads, by their paths inside `assets/`, each once.
    pub fn files(&self) -> Vec<String> {
        match self {
            Make::Surface(surface) => surface.files().map(str::to_string).collect(),
            Make::Layer(material) => material.images().map(str::to_string).collect(),
            Make::Read { asset, .. } => vec![asset.clone()],
        }
    }
}

/// What a reader's threads can make of what `look` is over ([`gamecraft_world::named::Look`]):
/// the road surfaces its entities' roads show, each once ([`crate::roads::surfaces_of`]); the
/// images of the terrain's layers when the look says they may have changed; and, over a look
/// at the whole world alone, the models with parts of their own, read as their build reads
/// them ([`crate::renderer::separable_of`]: the parts are a union over every entity that
/// shows the model, so a look at what changed cannot know them). Plain data, decided over the
/// look's entities and no others: what the build of them would bake, read and decode on its
/// frame.
pub fn makes_of(look: &Look<'_>) -> Vec<Make> {
    let mut makes: Vec<Make> = crate::roads::surfaces_of(look.entities().iter().copied())
        .into_iter()
        .map(Make::Surface)
        .collect();
    if look.layers
        && let Some(terrain) = look.world().terrain.as_ref()
    {
        makes.extend(
            terrain
                .layers
                .iter()
                .filter_map(|layer| layer.material.clone())
                .map(Make::Layer),
        );
    }
    if look.whole {
        let world = look.world();
        let held = crate::held_item::separable(world);
        makes.extend(
            crate::renderer::separable_of(world, &held)
                .into_iter()
                .filter(|(_, parts)| !parts.is_empty())
                .map(|(asset, parts)| Make::Read { asset, parts }),
        );
    }
    makes
}

/// How many of a kind a build took from a result made ahead, and how many it made itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DecodeCount {
    /// Taken from a result made ahead.
    pub taken: u64,
    /// Made on the frame's thread, there being no result ahead that held.
    pub made: u64,
}

/// What a host's threads made ahead for the frames: the results of their jobs, to hand to the
/// renderer together ([`WorldRenderer::provide_decoded_ahead`]).
#[derive(Default)]
pub struct DecodedAhead {
    /// Images decoded ([`decode_image_ahead`]).
    pub images: Vec<ImageAhead>,
    /// Road surfaces baked ([`bake_surface_ahead`]).
    pub surfaces: Vec<SurfaceAhead>,
    /// Terrain layers' images read ([`read_layer_ahead`]).
    pub layers: Vec<LayerAhead>,
}

impl DecodedAhead {
    /// Whether nothing was made.
    pub fn is_empty(&self) -> bool {
        self.images.is_empty() && self.surfaces.is_empty() && self.layers.is_empty()
    }

    /// Takes what `more` holds into this.
    pub fn extend(&mut self, more: DecodedAhead) {
        self.images.extend(more.images);
        self.surfaces.extend(more.surfaces);
        self.layers.extend(more.layers);
    }
}

/// How the builds came by the images they needed, so far: a count of work for tests. An image
/// is one decode: a model's (however many models show it), a decal's, a road marking's, a
/// sheet's, an interface icon's; a road surface is one bake of its images; a terrain layer's
/// material is one read of its images. A build that finds a result made ahead takes it and
/// makes nothing; the clock is not looked at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImageDecodes {
    /// Images, by the bytes they were decoded from.
    pub images: DecodeCount,
    /// Road materials, baked with their wear.
    pub surfaces: DecodeCount,
    /// Terrain layers' images, averaged down.
    pub layers: DecodeCount,
    /// Results dropped at the bound, and results not kept because one alone was dearer than
    /// the bound.
    pub dropped: u64,
    /// What waits for a build now, in bytes.
    pub waiting: u64,
}

/// What was decoded ahead of the frames ([`ImageAhead`], [`SurfaceAhead`], [`LayerAhead`])
/// and no build took yet, with how the builds came by their images. Nothing here is on the
/// GPU; a result is spent by the build that takes it.
pub struct ImagesAhead {
    /// Decoded images by the content hash of their encoded bytes
    /// ([`gamecraft_project::textures::content_hash`]): another image whose hash collides is
    /// another entry, told apart by its bytes.
    images: BTreeMap<u64, Vec<ImageAhead>>,
    surfaces: BTreeMap<RoadSurface, SurfaceAhead>,
    layers: BTreeMap<LayerImages, LayerAhead>,
    /// The most that waits, in bytes.
    max_bytes: u64,
    /// What waits, in bytes.
    bytes: u64,
    images_taken: Cell<u64>,
    images_made: Cell<u64>,
    surfaces_taken: Cell<u64>,
    surfaces_made: Cell<u64>,
    layers_taken: Cell<u64>,
    layers_made: Cell<u64>,
    dropped: Cell<u64>,
}

impl Default for ImagesAhead {
    /// A store bounded by [`ImagesAhead::MAX_BYTES`].
    fn default() -> Self {
        Self::with_max_bytes(Self::MAX_BYTES)
    }
}

impl ImagesAhead {
    /// The most that waits decoded at a time: a large game's road materials and layers with
    /// some models' images. Beyond it the smallest results are dropped first.
    pub const MAX_BYTES: u64 = 256 * 1024 * 1024;

    /// A store that keeps at most `max_bytes` waiting (the bound, for tests).
    pub fn with_max_bytes(max_bytes: u64) -> Self {
        Self {
            images: BTreeMap::new(),
            surfaces: BTreeMap::new(),
            layers: BTreeMap::new(),
            max_bytes,
            bytes: 0,
            images_taken: Cell::new(0),
            images_made: Cell::new(0),
            surfaces_taken: Cell::new(0),
            surfaces_made: Cell::new(0),
            layers_taken: Cell::new(0),
            layers_made: Cell::new(0),
            dropped: Cell::new(0),
        }
    }

    /// The bound.
    pub fn max_bytes(&self) -> u64 {
        self.max_bytes
    }

    /// Keeps an image decoded ahead; false when it was dropped at the bound. The same bytes
    /// kept already are the same image: kept once.
    pub fn keep_image(&mut self, ahead: ImageAhead) -> bool {
        let hash = content_hash(&ahead.encoded);
        if let Some(bucket) = self.images.get(&hash)
            && bucket.iter().any(|kept| kept.encoded == ahead.encoded)
        {
            return true;
        }
        if !self.make_room(ahead.bytes) {
            return false;
        }
        self.bytes = self.bytes.saturating_add(ahead.bytes);
        self.images.entry(hash).or_default().push(ahead);
        true
    }

    /// Keeps a surface baked ahead, in the place of one kept before of the same surface;
    /// false when it was dropped at the bound.
    pub fn keep_surface(&mut self, ahead: SurfaceAhead) -> bool {
        if let Some(old) = self.surfaces.remove(&ahead.surface) {
            self.bytes = self.bytes.saturating_sub(old.bytes);
        }
        if !self.make_room(ahead.bytes) {
            return false;
        }
        self.bytes = self.bytes.saturating_add(ahead.bytes);
        self.surfaces.insert(ahead.surface.clone(), ahead);
        true
    }

    /// Keeps a layer's images read ahead, in the place of ones kept before of the same images;
    /// false when they were dropped at the bound.
    pub fn keep_layer(&mut self, ahead: LayerAhead) -> bool {
        if let Some(old) = self.layers.remove(&ahead.images) {
            self.bytes = self.bytes.saturating_sub(old.bytes);
        }
        if !self.make_room(ahead.bytes) {
            return false;
        }
        self.bytes = self.bytes.saturating_add(ahead.bytes);
        self.layers.insert(ahead.images.clone(), ahead);
        true
    }

    /// Makes room for `bytes`: false when that alone is more than the bound. The smallest
    /// results waiting go first, until what waits and `bytes` fit.
    fn make_room(&mut self, bytes: u64) -> bool {
        if bytes > self.max_bytes {
            self.dropped.set(self.dropped.get().saturating_add(1));
            return false;
        }
        while self.bytes.saturating_add(bytes) > self.max_bytes && self.drop_smallest() {}
        true
    }

    /// Drops the smallest result waiting; false when nothing waits.
    fn drop_smallest(&mut self) -> bool {
        let mut smallest: Option<(u64, Waiting)> = None;
        let mut note = |bytes: u64, what: Waiting| match smallest {
            Some((small, _)) if small <= bytes => {}
            _ => smallest = Some((bytes, what)),
        };
        for (hash, bucket) in &self.images {
            for (at, image) in bucket.iter().enumerate() {
                note(image.bytes, Waiting::Image(*hash, at));
            }
        }
        for (surface, ahead) in &self.surfaces {
            note(ahead.bytes(), Waiting::Surface(surface.clone()));
        }
        for (images, ahead) in &self.layers {
            note(ahead.bytes(), Waiting::Layer(images.clone()));
        }
        let Some((bytes, what)) = smallest else {
            return false;
        };
        match what {
            Waiting::Image(hash, at) => {
                if let Some(bucket) = self.images.get_mut(&hash)
                    && bucket.get(at).is_some()
                {
                    bucket.remove(at);
                }
                if self.images.get(&hash).is_some_and(Vec::is_empty) {
                    self.images.remove(&hash);
                }
            }
            Waiting::Surface(surface) => {
                self.surfaces.remove(&surface);
            }
            Waiting::Layer(images) => {
                self.layers.remove(&images);
            }
        }
        self.bytes = self.bytes.saturating_sub(bytes);
        self.dropped.set(self.dropped.get().saturating_add(1));
        true
    }

    /// What a build does with the encoded image `encoded`: the pixels decoded ahead when a
    /// result saw these bytes (spent by this), else decoded here and counted. The same decode
    /// either way, so the pixels are the same.
    pub fn decode(&mut self, encoded: &[u8]) -> Result<Rgba, String> {
        if let Some(decoded) = self.take_image(encoded) {
            return decoded;
        }
        self.images_made
            .set(self.images_made.get().saturating_add(1));
        decode_image(encoded)
    }

    /// The result decoded ahead for exactly these bytes, spent.
    fn take_image(&mut self, encoded: &[u8]) -> Option<Result<Rgba, String>> {
        let hash = content_hash(encoded);
        let bucket = self.images.get_mut(&hash)?;
        let at = bucket.iter().position(|kept| kept.encoded == encoded)?;
        let taken = bucket.remove(at);
        let empty = bucket.is_empty();
        if empty {
            self.images.remove(&hash);
        }
        self.bytes = self.bytes.saturating_sub(taken.bytes);
        self.images_taken
            .set(self.images_taken.get().saturating_add(1));
        Some(taken.decoded)
    }

    /// The surface `surface` baked ahead, spent, when a result saw every file it asked for as
    /// the renderer holds them now; `None` when nothing holds, and the build bakes it itself.
    pub fn take_surface(
        &mut self,
        surface: &RoadSurface,
        files: &BTreeMap<String, Vec<u8>>,
    ) -> Option<Result<Baked, String>> {
        let ahead = self.surfaces.get(surface)?;
        if !holds(&ahead.seen, files) {
            return None;
        }
        let ahead = self.surfaces.remove(surface)?;
        self.bytes = self.bytes.saturating_sub(ahead.bytes);
        self.surfaces_taken
            .set(self.surfaces_taken.get().saturating_add(1));
        Some(ahead.baked)
    }

    /// Counts a surface a build baked itself, there being no result ahead that held.
    pub fn surface_made(&mut self) {
        self.surfaces_made
            .set(self.surfaces_made.get().saturating_add(1));
    }

    /// The images `images` of a layer's material read ahead, spent, when a result saw every
    /// file it asked for as the renderer holds them now; `None` when nothing holds.
    pub fn take_layer(
        &mut self,
        images: &LayerImages,
        files: &BTreeMap<String, Vec<u8>>,
    ) -> Option<Result<LayerRead, String>> {
        let ahead = self.layers.get(images)?;
        if !holds(&ahead.seen, files) {
            return None;
        }
        let ahead = self.layers.remove(images)?;
        self.bytes = self.bytes.saturating_sub(ahead.bytes);
        self.layers_taken
            .set(self.layers_taken.get().saturating_add(1));
        Some(ahead.made)
    }

    /// Counts a layer's images a build read itself, there being no result ahead that held.
    pub fn layer_made(&mut self) {
        self.layers_made
            .set(self.layers_made.get().saturating_add(1));
    }

    /// How the builds came by their images so far, and what waits.
    pub fn counts(&self) -> ImageDecodes {
        ImageDecodes {
            images: DecodeCount {
                taken: self.images_taken.get(),
                made: self.images_made.get(),
            },
            surfaces: DecodeCount {
                taken: self.surfaces_taken.get(),
                made: self.surfaces_made.get(),
            },
            layers: DecodeCount {
                taken: self.layers_taken.get(),
                made: self.layers_made.get(),
            },
            dropped: self.dropped.get(),
            waiting: self.bytes,
        }
    }

    /// Forgets every result whose files name `path` (its file changed): a surface or a layer
    /// read from it is stale. An image is known by its bytes, which a new version of the file
    /// does not match, so it waits for the bound to drop it.
    pub fn forget(&mut self, path: &str) {
        let stale: Vec<RoadSurface> = self
            .surfaces
            .values()
            .filter(|ahead| ahead.surface.files().any(|file| file == path))
            .map(|ahead| ahead.surface.clone())
            .collect();
        for surface in stale {
            if let Some(old) = self.surfaces.remove(&surface) {
                self.bytes = self.bytes.saturating_sub(old.bytes);
            }
        }
        let stale: Vec<LayerImages> = self
            .layers
            .values()
            .filter(|ahead| {
                ahead.images.0.as_deref() == Some(path) || ahead.images.1.as_deref() == Some(path)
            })
            .map(|ahead| ahead.images.clone())
            .collect();
        for images in stale {
            if let Some(old) = self.layers.remove(&images) {
                self.bytes = self.bytes.saturating_sub(old.bytes);
            }
        }
    }
}

/// Which result is the smallest: an image of a bucket by its place, a surface, a layer.
enum Waiting {
    Image(u64, usize),
    Surface(RoadSurface),
    Layer(LayerImages),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::road_surface::{bake, baked_hash};
    use gamecraft_world::{Road, RoadMaterial, RoadWear};

    /// A PNG of `side` by `side` pixels, all one shade: encoded bytes for the decodes.
    fn png(side: u32) -> Vec<u8> {
        let pixels = vec![7u8; (side * side * 4) as usize];
        crate::image::encode_png(&pixels, side, side).unwrap()
    }

    fn surface(base: Option<&str>, normal: Option<&str>, wear: Option<RoadWear>) -> RoadSurface {
        let mut s = RoadSurface::of(&Road {
            material: base.map(|base| RoadMaterial {
                base: Some(base.to_string()),
                ..RoadMaterial::default()
            }),
            wear,
            ..Road::new(vec![[0.0, 0.0], [10.0, 0.0]])
        });
        s.normal = normal.map(str::to_string);
        s
    }

    fn material(base: &str, normal: Option<&str>) -> TerrainLayerMaterial {
        TerrainLayerMaterial {
            base: Some(base.to_string()),
            normal: normal.map(str::to_string),
            ..TerrainLayerMaterial::default()
        }
    }

    /// A decode ahead is the decode of the spot, pixels and error alike, and the size limit
    /// holds on a thread too.
    #[test]
    fn a_decode_ahead_is_the_decode_of_the_spot() {
        let bytes = png(16);
        let ahead = decode_image_ahead(bytes.clone());
        assert_eq!(ahead.decoded(), Ok(&decode_image(&bytes).unwrap()));
        assert_eq!(ahead.bytes(), 16 * 16 * 4 + bytes.len() as u64);
        assert_eq!(ahead.encoded(), bytes.as_slice());
        let broken = decode_image_ahead(b"not an image".to_vec());
        assert_eq!(
            broken.decoded().unwrap_err(),
            decode_image(b"not an image").unwrap_err()
        );
        // A header that claims more than the limit: an error ahead and on the spot.
        let mut claimed = png(1);
        claimed[16..20].copy_from_slice(&9000u32.to_be_bytes());
        claimed[20..24].copy_from_slice(&9000u32.to_be_bytes());
        assert!(decode_image_ahead(claimed.clone()).decoded().is_err());
        assert!(decode_image(&claimed).is_err());
    }

    /// A surface baked ahead is the bake of the spot from the same files; a file that is not
    /// there gives the same sentence, and a result holds only for the files it saw.
    #[test]
    fn a_surface_baked_ahead_is_the_bake_of_the_spot() {
        let files: BTreeMap<String, Vec<u8>> = [
            ("roads/a.png".to_string(), png(64)),
            ("roads/a_n.png".to_string(), png(32)),
        ]
        .into_iter()
        .collect();
        let worn = surface(
            Some("roads/a.png"),
            Some("roads/a_n.png"),
            Some(RoadWear {
                strength: 0.7,
                scale_m: 1.0,
            }),
        );
        let plain = surface(Some("roads/a.png"), None, None);
        let none = surface(None, None, None);
        for s in [&worn, &plain, &none] {
            let ahead = bake_surface_ahead(s, &files);
            let on_the_spot =
                crate::road_surface::read(s, &|p: &str| files.get(p), &mut decode_image).unwrap();
            assert_eq!(ahead.baked(), Ok(&on_the_spot), "{s:?}");
            assert!(ahead.bytes() > 0);
        }
        let empty = BTreeMap::new();
        let ahead = bake_surface_ahead(&worn, &empty);
        let on_the_spot =
            crate::road_surface::read(&worn, &|_: &str| None, &mut decode_image).unwrap_err();
        assert_eq!(ahead.baked().unwrap_err(), on_the_spot.why);
        assert!(
            on_the_spot.why.contains("roads/a.png"),
            "{}",
            on_the_spot.why
        );
    }

    /// A layer read ahead is the read of the spot, averaged down.
    #[test]
    fn a_layer_read_ahead_is_the_read_of_the_spot() {
        let m = material("ground/a.png", Some("ground/a_n.png"));
        let files: BTreeMap<String, Vec<u8>> = [
            ("ground/a.png".to_string(), png(600)),
            ("ground/a_n.png".to_string(), png(64)),
        ]
        .into_iter()
        .collect();
        let ahead = read_layer_ahead(&m, &files);
        let (base, normal) = ahead.made().unwrap();
        assert_eq!(
            (base.as_ref().unwrap().width, base.as_ref().unwrap().height),
            (512, 512)
        );
        assert_eq!(normal.as_ref().unwrap().width, 64);
        let on_the_spot =
            crate::terrain_surface::read(&m, &|p: &str| files.get(p), &mut decode_image).unwrap();
        assert_eq!(ahead.made().unwrap(), &on_the_spot);
        assert_eq!(ahead.images(), &crate::terrain_surface::images(&m));
        let missing = read_layer_ahead(&m, &BTreeMap::new());
        assert!(missing.made().is_err());
    }

    /// The bound: what alone is dearer than it is not kept; at it the smallest waiting go
    /// first, so the dearest stay; what is taken frees its bytes and is spent.
    #[test]
    fn at_the_bound_the_smallest_go_first_and_a_take_frees_its_bytes() {
        let a = decode_image_ahead(png(8));
        let b = decode_image_ahead(png(10));
        let c = decode_image_ahead(png(12));
        let bound = a.bytes() + b.bytes() + c.bytes() - 1;
        assert!(a.bytes() < b.bytes() && b.bytes() < c.bytes());
        let mut ahead = ImagesAhead::with_max_bytes(bound);
        assert!(ahead.keep_image(a.clone()));
        assert!(ahead.keep_image(b.clone()));
        // The same bytes again: the same image, kept once.
        assert!(ahead.keep_image(a.clone()));
        assert_eq!(ahead.counts().waiting, a.bytes() + b.bytes());
        // Dearer than the whole bound: not kept, and counted.
        assert!(!ahead.keep_image(decode_image_ahead(png(64))));
        assert_eq!(ahead.counts().dropped, 1);
        // `c` does not fit beside both: the smallest waiting (`a`) goes, and `c` is kept.
        assert!(ahead.keep_image(c.clone()));
        assert_eq!(ahead.counts().waiting, b.bytes() + c.bytes());
        assert_eq!(ahead.counts().dropped, 2);
        assert_eq!(ahead.counts().images, DecodeCount::default());
        // `a` is gone: decoded here, and counted; `b` and `c` are taken, and spent.
        assert_eq!(ahead.decode(a.encoded()).unwrap().width, 8);
        assert_eq!(ahead.decode(b.encoded()).unwrap().width, 10);
        assert_eq!(ahead.decode(c.encoded()).unwrap().width, 12);
        assert_eq!(
            ahead.decode(c.encoded()).unwrap().width,
            12,
            "decoded again once spent"
        );
        assert_eq!(ahead.counts().images, DecodeCount { taken: 2, made: 2 });
        assert_eq!(ahead.counts().waiting, 0);
    }

    /// Surfaces and layers wait under the same bound as images, each in the place of the one
    /// kept before of its own; a surface whose file changed is forgotten with a layer's.
    #[test]
    fn surfaces_and_layers_wait_under_the_bound_and_are_forgotten_with_their_file() {
        let files: BTreeMap<String, Vec<u8>> =
            [("roads/a.png".to_string(), png(16))].into_iter().collect();
        let s = surface(Some("roads/a.png"), None, None);
        let m = material("roads/a.png", None);
        let baked = bake_surface_ahead(&s, &files);
        let layer = read_layer_ahead(&m, &files);
        let mut ahead = ImagesAhead::with_max_bytes(baked.bytes() + layer.bytes());
        assert!(ahead.keep_surface(baked.clone()));
        assert!(
            ahead.keep_surface(bake_surface_ahead(&s, &files)),
            "takes its place"
        );
        assert_eq!(ahead.counts().waiting, baked.bytes());
        assert!(ahead.keep_layer(layer.clone()));
        assert_eq!(ahead.counts().waiting, baked.bytes() + layer.bytes());
        // One more image: the smallest waiting goes.
        let image = decode_image_ahead(png(4));
        assert!(ahead.keep_image(image));
        assert!(ahead.counts().waiting <= ahead.max_bytes());
        assert_eq!(ahead.counts().dropped, 1);
        // Taken when the files are those the making saw.
        let files2: BTreeMap<String, Vec<u8>> =
            [("roads/a.png".to_string(), png(32))].into_iter().collect();
        let mut ahead = ImagesAhead::default();
        assert!(ahead.keep_surface(baked.clone()));
        assert!(ahead.keep_layer(layer.clone()));
        assert!(
            ahead.take_surface(&s, &files2).is_none(),
            "another version of the file"
        );
        assert!(ahead.take_surface(&s, &files).unwrap().is_ok());
        assert!(ahead.take_surface(&s, &files).is_none(), "spent");
        assert!(ahead.take_layer(layer.images(), &files).unwrap().is_ok());
        assert!(ahead.take_layer(layer.images(), &files).is_none(), "spent");
        assert_eq!(ahead.counts().surfaces, DecodeCount { taken: 1, made: 0 });
        assert_eq!(ahead.counts().layers, DecodeCount { taken: 1, made: 0 });
        // Forgotten with its file: a surface and a layer that read it are stale.
        assert!(ahead.keep_surface(baked.clone()));
        assert!(ahead.keep_layer(layer.clone()));
        ahead.surface_made();
        ahead.layer_made();
        ahead.forget("roads/a.png");
        assert!(ahead.take_surface(&s, &files).is_none());
        assert!(ahead.take_layer(layer.images(), &files).is_none());
        assert_eq!(ahead.counts().waiting, 0);
        assert_eq!(ahead.counts().surfaces, DecodeCount { taken: 1, made: 1 });
    }

    /// A worn road bakes the same bytes ahead and on the spot: the wear is deterministic.
    #[test]
    fn a_worn_surface_bakes_the_same_bytes_ahead_and_on_the_spot() {
        let bytes = png(48);
        let files: BTreeMap<String, Vec<u8>> = [("roads/a.png".to_string(), bytes.clone())]
            .into_iter()
            .collect();
        let s = surface(
            Some("roads/a.png"),
            None,
            Some(RoadWear {
                strength: 0.5,
                scale_m: 2.0,
            }),
        );
        let ahead = bake_surface_ahead(&s, &files).baked().unwrap().clone();
        let base = decode_image(&bytes).unwrap();
        let on_the_spot = bake(&s, Some(&base), None).unwrap();
        assert_eq!(baked_hash(&ahead), baked_hash(&on_the_spot));
        assert!(ahead.orm.is_some(), "the wear's roughness map");
    }
}
