//! Images decoded ahead of the frames that upload them (`docs/design/streaming.md`, *Reading
//! off the frame*).
//!
//! What a build decodes on its frame is plain data work: an image's bytes become RGBA8 pixels,
//! a road surface's images are baked (averaged down, the wear darkened into them), a terrain
//! layer's images are averaged down. So it can be made elsewhere, by whoever has the time,
//! while frames are drawn: a host's thread. The [`DecodeBudget`] says how much may wait
//! decoded at once, wherever it waits (on the thread that decodes, in the hand-over on its way,
//! in the renderer until a build takes it): a thread **reserves an image's cost before it
//! decodes it**, from the size in its header, and what has no room is not decoded ahead; the
//! build decodes it, as it always did. The room comes back when the build takes the result or
//! the result is dropped, wherever that is ([`Room`]), and a job that panics gives it back as
//! it unwinds. So nothing decoded is thrown away to make room, and what waits never passes the
//! budget.
//!
//! [`DecodeBudget::decode_image`], [`DecodeBudget::bake_surface`] and
//! [`DecodeBudget::read_layer`] are the functions the build uses, over the bytes the build
//! would read; they touch no GPU and no renderer. The renderer keeps what they made in
//! [`ImagesAhead`], and a build takes a result **by its content**: only while every file the
//! making saw is, in what the renderer holds then, exactly those bytes (or absent, as the
//! making saw); otherwise the build makes the thing itself, by the same functions over the
//! same bytes. So the picture is the same with a result ahead and without. Counted, not timed
//! ([`ImageDecodes`]).

use crate::model::{Rgba, decode_image, image_dimensions};
use crate::road_surface::{Baked, MAX_SURFACE_SIDE, PLAIN_SIDE};
use crate::roads::RoadSurface;
use crate::terrain_surface::{LAYER_IMAGE_SIDE, LayerImages};
use gamecraft_project::textures::content_hash;
use gamecraft_world::TerrainLayerMaterial;
use gamecraft_world::named::Look;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// The bytes of a slice, saturating.
fn len_of(bytes: &[u8]) -> u64 {
    u64::try_from(bytes.len()).unwrap_or(u64::MAX)
}

/// The bytes of an image's pixels.
fn rgba_bytes(img: &Rgba) -> u64 {
    len_of(&img.pixels)
}

/// The pixels of an image of `width` by `height`: four bytes each, saturating.
fn pixels_of(width: u32, height: u32) -> u64 {
    u64::from(width)
        .saturating_mul(u64::from(height))
        .saturating_mul(4)
}

/// The side an image's side is averaged down to.
fn shrunk(side: u32, max_side: u32) -> u32 {
    side.min(max_side).max(1)
}

/// The budget of all that waits decoded, wherever it waits: one for the threads that decode
/// and the renderer that takes, shared as an [`Arc`]. A thread reserves a cost before it
/// decides ([`Self::reserve`]); the reservation is a [`Room`] that gives the cost back when
/// the result is dropped. Counted with saturating atomics: a reservation that does not fit is
/// refused and counted ([`Self::refused`]), and nothing is dropped to make room.
pub struct DecodeBudget {
    max: u64,
    waiting: AtomicU64,
    refused: AtomicU64,
    decoded: AtomicU64,
    /// Called after an image is decoded under this budget, with its rank (tests: another
    /// thread that takes room while a model's images are decoded one by one).
    #[cfg(test)]
    after_decode: std::sync::Mutex<Option<AfterDecode>>,
}

/// What runs after each image decoded under a budget, by its rank (tests only).
#[cfg(test)]
type AfterDecode = Box<dyn FnMut(usize) + Send>;

/// A budget shared by a host's threads and the renderer.
pub type SharedBudget = Arc<DecodeBudget>;

impl DecodeBudget {
    /// The most that waits decoded at a time: a large game's road materials and layers, its
    /// decals, and the images of the models the loading uploads next.
    pub const MAX_BYTES: u64 = 256 * 1024 * 1024;

    /// A budget of `max_bytes`.
    pub const fn new(max_bytes: u64) -> Self {
        DecodeBudget {
            max: max_bytes,
            waiting: AtomicU64::new(0),
            refused: AtomicU64::new(0),
            decoded: AtomicU64::new(0),
            #[cfg(test)]
            after_decode: std::sync::Mutex::new(None),
        }
    }

    /// What runs after each image decoded under this budget (tests only).
    #[cfg(test)]
    pub(crate) fn after_decode(&self, hook: impl FnMut(usize) + Send + 'static) {
        *self.after_decode.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(hook));
    }

    /// The budget of [`Self::MAX_BYTES`], shared.
    pub fn shared() -> SharedBudget {
        Self::shared_of(Self::MAX_BYTES)
    }

    /// A budget of `max_bytes`, shared.
    pub fn shared_of(max_bytes: u64) -> SharedBudget {
        Arc::new(Self::new(max_bytes))
    }

    /// The most that may wait.
    pub fn max_bytes(&self) -> u64 {
        self.max
    }

    /// What waits now, in bytes.
    pub fn waiting(&self) -> u64 {
        self.waiting.load(Ordering::Relaxed)
    }

    /// How many results were not made ahead because they had no room (a count of work).
    pub fn refused(&self) -> u64 {
        self.refused.load(Ordering::Relaxed)
    }

    /// How many images the threads decoded under this budget (a count of work).
    pub fn decoded(&self) -> u64 {
        self.decoded.load(Ordering::Relaxed)
    }

    /// Whether `cost` bytes fit beside what waits now: a glance for a host that decides what
    /// to ask for; the reservation itself is made by [`Self::reserve`].
    pub fn room_for(&self, cost: u64) -> bool {
        cost <= self.max && self.waiting().saturating_add(cost) <= self.max
    }

    /// Reserves `cost` bytes; `None` (and counted) when they do not fit beside what waits.
    fn reserve(self: &Arc<Self>, cost: u64) -> Option<Room> {
        if cost > self.max {
            self.refused.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        let mut waiting = self.waiting.load(Ordering::Relaxed);
        loop {
            if waiting.saturating_add(cost) > self.max {
                self.refused.fetch_add(1, Ordering::Relaxed);
                return None;
            }
            match self.waiting.compare_exchange_weak(
                waiting,
                waiting + cost,
                Ordering::Relaxed,
                Ordering::Relaxed,
            ) {
                Ok(_) => {
                    return Some(Room {
                        budget: Arc::clone(self),
                        cost,
                    });
                }
                Err(now) => waiting = now,
            }
        }
    }

    /// What `bytes` cost decoded: the size in their header times four, and the bytes
    /// themselves. `None` when the header cannot be read (no image, or a broken one).
    pub fn image_cost(bytes: &[u8]) -> Option<u64> {
        let (width, height) = image_dimensions(bytes).ok()?;
        Some(pixels_of(width, height).saturating_add(len_of(bytes)))
    }

    /// Reserves `cost` bytes for a result a host makes itself, as [`Self::decode_image`],
    /// [`Self::bake_surface`] and [`Self::read_layer`] do: `None` (and counted) when they do
    /// not fit beside what waits. The room is given back when the [`Room`] is dropped.
    pub fn reserve_for(self: &Arc<Self>, cost: u64) -> Option<Room> {
        self.reserve(cost)
    }

    /// Decodes the image file `path` ahead when the budget has room for it, by
    /// [`crate::model::decode_image`]: `None` when there is no room or no image to read (the
    /// build decodes it and says why). A file that is no image gives a result that says so
    /// when its header could be read but its pixels could not.
    pub fn decode_image(self: &Arc<Self>, path: &str, bytes: Vec<u8>) -> Option<ImageAhead> {
        let cost = Self::image_cost(&bytes)?;
        let room = self.reserve(cost)?;
        Some(self.decode_under(path, bytes, room))
    }

    /// Decodes `bytes` under `room` (reserved for it already): what every decode ends with.
    fn decode_under(self: &Arc<Self>, path: &str, bytes: Vec<u8>, mut room: Room) -> ImageAhead {
        self.decoded.fetch_add(1, Ordering::Relaxed);
        let decoded = decode_image(&bytes);
        if decoded.is_err() {
            // Nothing decoded waits: the sentence does.
            room.shrink_to(len_of(&bytes));
        }
        #[cfg(test)]
        if let Some(hook) = self
            .after_decode
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_mut()
        {
            hook(usize::try_from(self.decoded.load(Ordering::Relaxed)).unwrap_or(usize::MAX));
        }
        ImageAhead {
            path: path.to_string(),
            encoded: bytes,
            decoded,
            room,
            age: 0,
        }
    }

    /// Decodes the images `images` (each by the path it is read from) ahead together, as
    /// [`Self::decode_image`] does one: the sum of their costs is reserved **once** before any
    /// is decoded, then each image gets its part; so two threads cannot each lose half way and
    /// decode the same images again later. `None` (and counted once) when the sum does not
    /// fit, or when an image's header cannot be read: nothing is decoded then.
    pub fn decode_images(
        self: &Arc<Self>,
        images: Vec<(String, Vec<u8>)>,
    ) -> Option<Vec<ImageAhead>> {
        let costs: Vec<u64> = images
            .iter()
            .map(|(_, bytes)| Self::image_cost(bytes))
            .collect::<Option<_>>()?;
        let sum = costs
            .iter()
            .fold(0u64, |sum, cost| sum.saturating_add(*cost));
        let mut room = self.reserve(sum)?;
        Some(
            images
                .into_iter()
                .zip(costs)
                .map(|((path, bytes), cost)| {
                    let part = room.split(cost);
                    self.decode_under(&path, bytes, part)
                })
                .collect(),
        )
    }

    /// Bakes the images of `surface` from `files` ahead when the budget has room for what the
    /// baking holds at its peak (the decoded inputs, by their headers, and the files it saw)
    /// and keeps (the baked images): [`road_surface::read`] and its bake, as plain data.
    /// `None` when there is no room.
    pub fn bake_surface(
        self: &Arc<Self>,
        surface: &RoadSurface,
        files: &BTreeMap<String, Vec<u8>>,
    ) -> Option<SurfaceAhead> {
        let cost = surface_cost(surface, files)?;
        let mut room = self.reserve(cost)?;
        let ((surface, seen, baked), kept) = bake_surface_in(surface, files);
        room.shrink_to(kept);
        Some(SurfaceAhead {
            surface,
            seen,
            baked,
            room,
            age: 0,
        })
    }

    /// Reads the images of a layer's `material` from `files` ahead when the budget has room
    /// ([`terrain_surface::read`], averaged down), as plain data. `None` when there is no
    /// room.
    pub fn read_layer(
        self: &Arc<Self>,
        material: &TerrainLayerMaterial,
        files: &BTreeMap<String, Vec<u8>>,
    ) -> Option<LayerAhead> {
        let cost = layer_cost(material, files)?;
        let mut room = self.reserve(cost)?;
        let (made, seen) = read_layer_in(material, files);
        let kept = made
            .as_ref()
            .map(|(base, normal)| {
                base.iter()
                    .chain(normal)
                    .map(rgba_bytes)
                    .fold(0, u64::saturating_add)
            })
            .unwrap_or(0)
            .saturating_add(seen_bytes(&seen));
        room.shrink_to(kept);
        Some(LayerAhead {
            images: crate::terrain_surface::images(material),
            seen,
            made,
            room,
            age: 0,
        })
    }
}

impl std::fmt::Debug for DecodeBudget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DecodeBudget")
            .field("max", &self.max)
            .field("waiting", &self.waiting())
            .field("refused", &self.refused())
            .field("decoded", &self.decoded())
            .finish()
    }
}

impl Default for DecodeBudget {
    fn default() -> Self {
        Self::new(Self::MAX_BYTES)
    }
}

/// Room taken in a [`DecodeBudget`] by one result that waits, given back when the result is
/// dropped, wherever that is: taken by a build, dropped by a hand-over that ends, forgotten
/// with its file, or unwound by a job that panicked.
#[derive(Debug)]
pub struct Room {
    budget: SharedBudget,
    cost: u64,
}

impl Room {
    /// The bytes it holds.
    pub fn cost(&self) -> u64 {
        self.cost
    }

    /// Hands `cost` of this room to a room of its own (an image's part of a model's
    /// reservation); what is left of this one is given back when it is dropped.
    fn split(&mut self, cost: u64) -> Room {
        let cost = cost.min(self.cost);
        self.budget.waiting.fetch_sub(cost, Ordering::Relaxed);
        self.cost = self.cost.saturating_sub(cost);
        self.budget.waiting.fetch_add(cost, Ordering::Relaxed);
        Room {
            budget: Arc::clone(&self.budget),
            cost,
        }
    }

    /// Keeps less: the difference is given back now (a result that held more while it was
    /// made than it keeps).
    fn shrink_to(&mut self, kept: u64) {
        let back = self.cost.saturating_sub(kept);
        if back > 0 {
            self.budget.waiting.fetch_sub(back, Ordering::Relaxed);
            self.cost = self.cost.saturating_sub(back);
        }
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        self.budget.waiting.fetch_sub(self.cost, Ordering::Relaxed);
    }
}

/// An image decoded ahead: the bytes a thread saw, what it made of them, and the room they
/// wait in. A build takes it in the place of its own decode only while the bytes it holds are
/// these.
#[derive(Debug)]
pub struct ImageAhead {
    /// The file it was read from (a model's image: the model's asset), for
    /// [`ImagesAhead::forget`].
    path: String,
    /// The encoded image (PNG or JPEG) as the thread saw it.
    encoded: Vec<u8>,
    /// Decoded: RGBA8, or why it cannot be.
    decoded: Result<Rgba, String>,
    room: Room,
    /// How many finished builds passed since it came ([`ImagesAhead::end_of_sync`]).
    age: u8,
}

impl ImageAhead {
    /// The file it was read from, inside `assets/`.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The encoded image the decode saw.
    pub fn encoded(&self) -> &[u8] {
        &self.encoded
    }

    /// What was made of it: the pixels, or why none.
    pub fn decoded(&self) -> Result<&Rgba, &str> {
        self.decoded.as_ref().map_err(String::as_str)
    }

    /// What it costs to wait: the encoded and the decoded bytes together.
    pub fn bytes(&self) -> u64 {
        self.room.cost()
    }
}

/// Every file a read asked for, with what it saw of it: its bytes as they were, `None` for
/// one that was not there.
type Seen = BTreeMap<String, Option<Vec<u8>>>;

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

/// What a file the read asks for is to the cost: its decoded pixels by its header, and its
/// bytes; nothing for a file that is not there or whose header cannot be read.
fn file_cost(files: &BTreeMap<String, Vec<u8>>, path: &str) -> u64 {
    files
        .get(path)
        .and_then(|bytes| DecodeBudget::image_cost(bytes))
        .unwrap_or(0)
}

/// What baking `surface` holds at its peak: the decoded inputs and their files, and the
/// baked images (the base and the wear's roughness map averaged down to
/// [`MAX_SURFACE_SIDE`], the normal map whole). `None` when a file's header cannot be read
/// (no image: the bake says so, cheaply).
fn surface_cost(surface: &RoadSurface, files: &BTreeMap<String, Vec<u8>>) -> Option<u64> {
    let decoded = |path: &str| -> Option<(u32, u32)> {
        let bytes = files.get(path).map(Vec::as_slice).unwrap_or(&[]);
        image_dimensions(bytes).ok()
    };
    let mut cost = 0u64;
    for path in surface.files() {
        cost = cost.saturating_add(file_cost(files, path));
        if files.contains_key(path) && decoded(path).is_none() {
            return None;
        }
    }
    let side = |path: &str| -> u64 {
        decoded(path)
            .map(|(w, h)| pixels_of(shrunk(w, MAX_SURFACE_SIDE), shrunk(h, MAX_SURFACE_SIDE)))
            .unwrap_or(0)
    };
    let baked_base = match surface.base.as_deref() {
        Some(base) => side(base),
        None => pixels_of(PLAIN_SIDE, PLAIN_SIDE),
    };
    let mut baked = baked_base.saturating_add(side(surface.normal.as_deref().unwrap_or("")));
    if surface.wear().is_some() {
        baked = baked.saturating_add(baked_base);
    }
    let seen = surface
        .files()
        .filter_map(|path| files.get(path))
        .map(|bytes| len_of(bytes))
        .fold(0, u64::saturating_add);
    Some(cost.saturating_add(baked).saturating_add(seen))
}

/// What reading a layer's material holds at its peak and keeps: the decoded inputs by their
/// headers, their files, and the images averaged down to [`LAYER_IMAGE_SIDE`]. `None` when a
/// file's header cannot be read (no image: the read says so, cheaply).
fn layer_cost(material: &TerrainLayerMaterial, files: &BTreeMap<String, Vec<u8>>) -> Option<u64> {
    let mut cost = 0u64;
    for path in material.images() {
        let Some(bytes) = files.get(path) else {
            continue;
        };
        DecodeBudget::image_cost(bytes)?;
        cost = cost.saturating_add(file_cost(files, path));
    }
    let kept = material
        .images()
        .filter_map(|path| files.get(path))
        .filter_map(|bytes| image_dimensions(bytes).ok())
        .map(|(w, h)| pixels_of(shrunk(w, LAYER_IMAGE_SIDE), shrunk(h, LAYER_IMAGE_SIDE)))
        .fold(0, u64::saturating_add);
    Some(cost.saturating_add(kept))
}

/// A road surface baked ahead ([`DecodeBudget::bake_surface`]): what the thread saw of the
/// surface's files, what it baked of them, and the room they wait in.
#[derive(Debug)]
pub struct SurfaceAhead {
    surface: RoadSurface,
    seen: Seen,
    baked: Result<Baked, String>,
    room: Room,
    /// How many finished builds passed since it came ([`ImagesAhead::end_of_sync`]).
    age: u8,
}

/// A surface's read ahead without its room: the surface, what it saw, what it baked.
type SurfaceParts = (RoadSurface, Seen, Result<Baked, String>);

/// Reads and bakes the surface's images, recording what it saw, and what the result keeps.
fn bake_surface_in(
    surface: &RoadSurface,
    files: &BTreeMap<String, Vec<u8>>,
) -> (SurfaceParts, u64) {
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
    let kept = baked
        .as_ref()
        .map(|baked| {
            [&baked.base]
                .into_iter()
                .chain(baked.normal.iter())
                .chain(baked.orm.iter())
                .map(rgba_bytes)
                .fold(0, u64::saturating_add)
        })
        .unwrap_or(0)
        .saturating_add(seen_bytes(&seen));
    ((surface.clone(), seen, baked), kept)
}

/// The images of a terrain layer's material read ahead ([`DecodeBudget::read_layer`]):
/// averaged down to the side the upload keeps, or why they could not be; with what the thread
/// saw of them, and the room they wait in.
#[derive(Debug)]
pub struct LayerAhead {
    images: LayerImages,
    seen: Seen,
    made: Result<LayerRead, String>,
    room: Room,
    /// How many finished builds passed since it came ([`ImagesAhead::end_of_sync`]).
    age: u8,
}

/// What reading a terrain layer's material gives: the base colour image and the normal map,
/// each `None` when the material names none (averaged down to
/// [`crate::terrain_surface::LAYER_IMAGE_SIDE`]).
pub type LayerRead = (Option<Rgba>, Option<Rgba>);

/// Reads the layer's images, recording what it saw.
fn read_layer_in(
    material: &TerrainLayerMaterial,
    files: &BTreeMap<String, Vec<u8>>,
) -> (Result<LayerRead, String>, Seen) {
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
    (made, seen.into_inner())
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
        self.room.cost()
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
        self.room.cost()
    }
}

/// What a host's thread makes of a look's entities besides reading their files: plain data
/// for the window's reader, by which it works out what to put in a job.
#[derive(Clone, Debug, PartialEq)]
pub enum Make {
    /// A road surface to bake ([`DecodeBudget::bake_surface`]).
    Surface(RoadSurface),
    /// The images of a terrain layer's material to read ([`DecodeBudget::read_layer`]).
    Layer(TerrainLayerMaterial),
    /// A model to read with the nodes `parts` apart
    /// ([`crate::read_model_ahead_with_parts`]): what a build reads once for the room the
    /// model takes and once for its upload, when the world gives the model parts of its own.
    Read { asset: String, parts: Vec<String> },
    /// The variants of an entity's model, read as its build reads them
    /// ([`crate::variants_ahead::read_dressed_ahead`]): what a character's body and the items
    /// it wears are drawn without, found from the gear's files; and the model without the
    /// nodes the mounts on it hide (`mounts_hidden`), with the nodes `parts` apart as the
    /// build reads it. Its own job, after the files' ([`crate::variants_ahead`]).
    Variants {
        model: gamecraft_world::Model,
        mounts_hidden: Vec<String>,
        /// The separable nodes of the outfit's models, by asset, as their builds read them
        /// ([`crate::renderer::separable_of`]); known over a look at the whole world alone.
        parts: BTreeMap<String, Vec<String>>,
    },
}

impl Make {
    /// The files it reads, by their paths inside `assets/`, each once.
    pub fn files(&self) -> Vec<String> {
        match self {
            Make::Surface(surface) => surface.files().map(str::to_string).collect(),
            Make::Layer(material) => material.images().map(str::to_string).collect(),
            Make::Read { asset, .. } => vec![asset.clone()],
            Make::Variants { model, .. } => crate::variants_ahead::outfit_files(model),
        }
    }

    /// What it holds at its peak when it is made from `files`, `None` when that is not known
    /// (a read of a model: its images are not in `files` by their own paths) or when a file
    /// is no image.
    pub fn cost(&self, files: &BTreeMap<String, Vec<u8>>) -> Option<u64> {
        match self {
            Make::Surface(surface) => surface_cost(surface, files),
            Make::Layer(material) => layer_cost(material, files),
            Make::Read { .. } => None,
            Make::Variants { .. } => None,
        }
    }
}

/// What a reader's threads can make of what `look` is over ([`gamecraft_world::named::Look`]):
/// the road surfaces its entities' roads show, each once ([`crate::roads::surfaces_of`]); the
/// images of the terrain's layers when the look says they may have changed; the variants of
/// the models its entities show, each outfit once ([`Make::Variants`]: what their mounts and
/// their gear hide of them, found from the gear's files when the job runs); and, over a look
/// at the whole world alone, the models with parts of their own, read as their build reads
/// them ([`crate::renderer::separable_of`]: the parts are a union over every entity that
/// shows the model, so a look at what changed cannot know them, and a variant read over such
/// a look names none: the build reads the model itself where it has some). Plain data,
/// decided over the look's entities and no others: what the build of them would bake, read
/// and decode on its frame.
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
    // The separable nodes of the world's models, known over a look at the whole world alone.
    let mut separable: BTreeMap<String, Vec<String>> = BTreeMap::new();
    if look.whole {
        let world = look.world();
        let held = crate::held_item::separable(world);
        separable = crate::renderer::separable_of(world, &held);
        makes.extend(separable.iter().filter(|(_, parts)| !parts.is_empty()).map(
            |(asset, parts)| Make::Read {
                asset: asset.clone(),
                parts: parts.clone(),
            },
        ));
    }
    // The variants of the models the entities show: a character's body and worn items
    // without what the gear hides and covers, and a model without what the mounts on it
    // hide. Each outfit and each mounted model once, whatever the number of entities.
    let mut keys: BTreeSet<String> = BTreeSet::new();
    if !look.entities().is_empty() {
        let world = look.world();
        let sockets = world.all_model_sockets();
        for e in look.entities() {
            let Some(m) = e.visible_model() else {
                continue;
            };
            let mounts_hidden = gamecraft_world::attachments::hidden_nodes(m, sockets, &[]);
            let dressed = e.character().is_some() && !m.wears.is_empty();
            if !dressed && mounts_hidden.is_empty() {
                continue;
            }
            let files = crate::variants_ahead::outfit_files(m);
            let parts: BTreeMap<String, Vec<String>> = separable
                .iter()
                .filter(|(asset, nodes)| !nodes.is_empty() && files.contains(*asset))
                .map(|(asset, nodes)| (asset.clone(), nodes.clone()))
                .collect();
            let make = Make::Variants {
                model: m.clone(),
                mounts_hidden,
                parts,
            };
            // Each outfit once: what decides its reads is the body, what is mounted on it
            // and the worn list, not the component's scale or distances.
            let key = crate::variants_ahead::outfit_key(&make);
            if !keys.contains(&key) {
                keys.insert(key);
                makes.push(make);
            }
        }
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
    /// Results a thread did not make ahead because the budget had no room for them.
    pub refused: u64,
    /// What waits for a build now, in bytes, wherever it waits.
    pub waiting: u64,
}

/// What a host's threads made ahead for the frames: the results of their jobs, to hand to the
/// renderer together ([`crate::WorldRenderer::provide_decoded_ahead`]).
#[derive(Default)]
pub struct DecodedAhead {
    /// Images decoded ([`DecodeBudget::decode_image`]).
    pub images: Vec<ImageAhead>,
    /// Road surfaces baked ([`DecodeBudget::bake_surface`]).
    pub surfaces: Vec<SurfaceAhead>,
    /// Terrain layers' images read ([`DecodeBudget::read_layer`]).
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

    /// What waits in it, in bytes.
    pub fn bytes(&self) -> u64 {
        self.images
            .iter()
            .map(ImageAhead::bytes)
            .chain(self.surfaces.iter().map(SurfaceAhead::bytes))
            .chain(self.layers.iter().map(LayerAhead::bytes))
            .fold(0, u64::saturating_add)
    }
}

/// What was decoded ahead of the frames ([`ImageAhead`], [`SurfaceAhead`], [`LayerAhead`])
/// and no build took yet, with how the builds came by their images, over the budget the
/// results wait in. Nothing here is on the GPU; a result is spent by the build that takes
/// it, and nothing is dropped to make room (a thread that had no room made nothing).
pub struct ImagesAhead {
    /// The budget every result kept here waits in, shared with the threads that decode.
    budget: SharedBudget,
    /// Decoded images by the content hash of their encoded bytes
    /// ([`gamecraft_project::textures::content_hash`]): another image whose hash collides is
    /// another entry, told apart by its bytes.
    images: BTreeMap<u64, Vec<ImageAhead>>,
    surfaces: BTreeMap<RoadSurface, SurfaceAhead>,
    layers: BTreeMap<LayerImages, LayerAhead>,
    images_taken: Cell<u64>,
    images_made: Cell<u64>,
    surfaces_taken: Cell<u64>,
    surfaces_made: Cell<u64>,
    layers_taken: Cell<u64>,
    layers_made: Cell<u64>,
    /// The content hashes of the images the builds decoded on the spot, the most recent
    /// first: a result that comes after its image was decoded here is dropped when it comes
    /// (nothing will take it), its room given back.
    decoded_here: VecDeque<u64>,
    /// The surfaces the builds baked on the spot: a result for one of them that comes later
    /// is dropped.
    baked_here: BTreeSet<RoadSurface>,
    /// The layers' images the builds read on the spot: a result for one of them that comes
    /// later is dropped.
    read_here: BTreeSet<LayerImages>,
}

/// How many images decoded on the spot are remembered ([`ImagesAhead::decoded_here`]).
const DECODED_HERE: usize = 4096;

/// After how many finished builds a result no build took is let go of
/// ([`ImagesAhead::end_of_sync`]): two, so that a result handed over with a frame's files
/// outlives that frame's sync and is taken by what the frame draws after it (the icons of
/// the HUD, a held view and the map are drawn after the sync), whatever is missing.
pub const LET_GO_AFTER_SYNCS: u8 = 2;

impl Default for ImagesAhead {
    fn default() -> Self {
        Self::over(DecodeBudget::shared())
    }
}

impl ImagesAhead {
    /// A store over `budget`, which its results wait in and which a host's threads reserve
    /// from before they decode.
    pub fn over(budget: SharedBudget) -> Self {
        Self {
            budget,
            images: BTreeMap::new(),
            surfaces: BTreeMap::new(),
            layers: BTreeMap::new(),
            images_taken: Cell::new(0),
            images_made: Cell::new(0),
            surfaces_taken: Cell::new(0),
            surfaces_made: Cell::new(0),
            layers_taken: Cell::new(0),
            layers_made: Cell::new(0),
            decoded_here: VecDeque::new(),
            baked_here: BTreeSet::new(),
            read_here: BTreeSet::new(),
        }
    }

    /// The budget its results wait in, shared with the threads that decode: what a host's
    /// reader reserves from.
    pub fn budget(&self) -> &SharedBudget {
        &self.budget
    }

    /// Takes what the threads made into this ([`DecodedAhead`]), as the renderer does
    /// ([`crate::WorldRenderer::provide_decoded_ahead`]).
    pub fn provide(&mut self, decoded: DecodedAhead) {
        for image in decoded.images {
            self.keep_image(image);
        }
        for surface in decoded.surfaces {
            self.keep_surface(surface);
        }
        for layer in decoded.layers {
            self.keep_layer(layer);
        }
    }

    /// Keeps an image decoded ahead. The same bytes kept already are the same image: kept
    /// once, and the other result is dropped, giving its room back.
    pub fn keep_image(&mut self, ahead: ImageAhead) {
        let hash = content_hash(&ahead.encoded);
        if self.decoded_here.contains(&hash) {
            return;
        }
        if let Some(bucket) = self.images.get(&hash)
            && bucket.iter().any(|kept| kept.encoded == ahead.encoded)
        {
            return;
        }
        self.images.entry(hash).or_default().push(ahead);
    }

    /// Keeps a surface baked ahead, in the place of one kept before of the same surface;
    /// dropped when a build baked this surface on the spot already (nothing will take it).
    pub fn keep_surface(&mut self, ahead: SurfaceAhead) {
        if self.baked_here.contains(&ahead.surface) {
            return;
        }
        self.surfaces.insert(ahead.surface.clone(), ahead);
    }

    /// Keeps a layer's images read ahead, in the place of ones kept before of the same
    /// images; dropped when a build read them on the spot already.
    pub fn keep_layer(&mut self, ahead: LayerAhead) {
        if self.read_here.contains(&ahead.images) {
            return;
        }
        self.layers.insert(ahead.images.clone(), ahead);
    }

    /// What a build does with the encoded image `encoded`: the pixels decoded ahead when a
    /// result saw these bytes (spent by this, its room given back), else decoded here and
    /// counted. The same decode either way, so the pixels are the same.
    pub fn decode(&mut self, encoded: &[u8]) -> Result<Rgba, String> {
        if let Some(decoded) = self.take_image(encoded) {
            return decoded;
        }
        self.images_made
            .set(self.images_made.get().saturating_add(1));
        let hash = content_hash(encoded);
        self.decoded_here.push_front(hash);
        if self.decoded_here.len() > DECODED_HERE {
            self.decoded_here.truncate(DECODED_HERE);
        }
        decode_image(encoded)
    }

    /// The result a thread decoded ahead for exactly these bytes, spent: for a host that
    /// keeps its own results and wants to know whether a frame will find one (the renderer
    /// does this in [`Self::decode`], and counts). `None` when nothing holds.
    pub fn take_decoded(&mut self, encoded: &[u8]) -> Option<Result<Rgba, String>> {
        self.take_image(encoded)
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
        self.surfaces_taken
            .set(self.surfaces_taken.get().saturating_add(1));
        Some(ahead.baked)
    }

    /// Counts a surface a build baked itself, there being no result ahead that held; a
    /// result for it that comes later is dropped ([`Self::keep_surface`]).
    pub fn surface_made(&mut self, surface: &RoadSurface) {
        self.surfaces_made
            .set(self.surfaces_made.get().saturating_add(1));
        self.baked_here.insert(surface.clone());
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
        self.layers_taken
            .set(self.layers_taken.get().saturating_add(1));
        Some(ahead.made)
    }

    /// Counts a layer's images a build read itself, there being no result ahead that held;
    /// a result for them that comes later is dropped ([`Self::keep_layer`]).
    pub fn layer_made(&mut self, images: &LayerImages) {
        self.layers_made
            .set(self.layers_made.get().saturating_add(1));
        self.read_here.insert(images.clone());
    }

    /// A build finished: every result still waiting is one build older, and one that has
    /// seen [`LET_GO_AFTER_SYNCS`] finished builds since it came is let go of, its room back
    /// to the threads, whatever is missing. What a build did not take it did not need (the
    /// same image in a second model shares the GPU's texture, a model no entity shows is not
    /// uploaded); a build that comes later asks for what it needs through the hand-over, as
    /// ever; a result that comes after its thing was made on the spot is dropped when it
    /// comes. So in a long game, with or without a file that never comes, what waits goes
    /// back to nought. A loading's steps do not count as builds: nothing ages while they run.
    pub fn end_of_sync(&mut self) {
        for bucket in self.images.values_mut() {
            for image in bucket.iter_mut() {
                image.age = image.age.saturating_add(1);
            }
            bucket.retain(|image| image.age < LET_GO_AFTER_SYNCS);
        }
        self.images.retain(|_, bucket| !bucket.is_empty());
        for surface in self.surfaces.values_mut() {
            surface.age = surface.age.saturating_add(1);
        }
        self.surfaces
            .retain(|_, surface| surface.age < LET_GO_AFTER_SYNCS);
        for layer in self.layers.values_mut() {
            layer.age = layer.age.saturating_add(1);
        }
        self.layers
            .retain(|_, layer| layer.age < LET_GO_AFTER_SYNCS);
    }

    /// How the builds came by their images so far, how many results had no room, and what
    /// waits.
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
            refused: self.budget.refused(),
            waiting: self.budget.waiting(),
        }
    }

    /// Forgets every result that saw the last version of `path` and would not hold now that
    /// the file is `now`: a surface or a layer that read it as other bytes (or found it
    /// missing), and an image decoded from other bytes than the file's now. A result that
    /// saw these bytes stays. Their room is given back.
    pub fn forget(&mut self, path: &str, now: Option<&[u8]>) {
        let stale = |seen: &Seen| seen.get(path).is_some_and(|saw| saw.as_deref() != now);
        // Made on the spot from the file's last version: a result made again from its new
        // one is taken.
        self.baked_here
            .retain(|surface| !surface.files().any(|file| file == path));
        self.read_here.retain(|images| {
            images.0.as_deref() != Some(path) && images.1.as_deref() != Some(path)
        });
        let stale_surfaces: Vec<RoadSurface> = self
            .surfaces
            .values()
            .filter(|ahead| stale(&ahead.seen))
            .map(|ahead| ahead.surface.clone())
            .collect();
        for surface in stale_surfaces {
            self.surfaces.remove(&surface);
        }
        let stale_layers: Vec<LayerImages> = self
            .layers
            .values()
            .filter(|ahead| stale(&ahead.seen))
            .map(|ahead| ahead.images.clone())
            .collect();
        for images in stale_layers {
            self.layers.remove(&images);
        }
        let hashes: Vec<u64> = self
            .images
            .iter()
            .filter(|(_, bucket)| {
                bucket
                    .iter()
                    .any(|image| image.path == path && Some(image.encoded.as_slice()) != now)
            })
            .map(|(hash, _)| *hash)
            .collect();
        for hash in hashes {
            if let Some(bucket) = self.images.get_mut(&hash) {
                bucket
                    .retain(|image| !(image.path == path && Some(image.encoded.as_slice()) != now));
                if bucket.is_empty() {
                    self.images.remove(&hash);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::road_surface::baked_hash;
    use gamecraft_world::{Road, RoadMaterial, RoadWear};

    /// A PNG of `side` by `side` pixels, all one shade: encoded bytes for the decodes.
    fn png(side: u32) -> Vec<u8> {
        png_of(side, 7)
    }

    /// [`png`] with another shade in every channel: other bytes, the same size.
    fn png_of(side: u32, shade: u8) -> Vec<u8> {
        let pixels = vec![shade; (side * side * 4) as usize];
        crate::image::encode_png(&pixels, side, side).unwrap()
    }

    fn surface(base: Option<&str>, normal: Option<&str>, wear: Option<RoadWear>) -> RoadSurface {
        let mut s = RoadSurface::of(&Road {
            material: base.map(|base| RoadMaterial {
                base: Some(base.to_string()),
                normal: normal.map(str::to_string),
                ..RoadMaterial::default()
            }),
            wear,
            ..Road::new(vec![[0.0, 0.0], [10.0, 0.0]])
        });
        if s.normal.is_none() {
            s.normal = normal.map(str::to_string);
        }
        s
    }

    fn material(base: &str, normal: Option<&str>) -> TerrainLayerMaterial {
        TerrainLayerMaterial {
            base: Some(base.to_string()),
            normal: normal.map(str::to_string),
            ..TerrainLayerMaterial::default()
        }
    }

    /// The cost of an image is its header's pixels and its bytes, known before it is decoded;
    /// a decode ahead is the decode of the spot, pixels and error alike; the size limit holds
    /// on a thread too; a file whose header cannot be read is not decoded ahead.
    #[test]
    fn a_decode_ahead_costs_its_header_and_is_the_decode_of_the_spot() {
        let bytes = png(16);
        let cost = DecodeBudget::image_cost(&bytes).unwrap();
        assert_eq!(cost, 16 * 16 * 4 + bytes.len() as u64);
        let budget = DecodeBudget::shared_of(1 << 20);
        let ahead = budget.decode_image("a.png", bytes.clone()).unwrap();
        assert_eq!(ahead.decoded(), Ok(&decode_image(&bytes).unwrap()));
        assert_eq!(ahead.bytes(), cost);
        assert_eq!(budget.waiting(), cost);
        assert_eq!(ahead.path(), "a.png");
        let broken = budget.decode_image("b.png", b"not an image".to_vec());
        assert!(broken.is_none(), "no header: not decoded ahead");
        assert_eq!(budget.refused(), 0, "not a question of room");
        // A header that claims more than the limit (9000 a side, the CRC made to match): a
        // result that says so, as the spot does. Its cost by the header is 324 MB, so the
        // budget for it is a large one.
        let claimed = claiming_side(png(1), 9000);
        assert_eq!(
            DecodeBudget::image_cost(&claimed).map(|cost| cost > 324_000_000),
            Some(true)
        );
        let big = DecodeBudget::shared_of(1 << 30);
        let refused = big.decode_image("c.png", claimed.clone()).unwrap();
        assert_eq!(
            refused.decoded().unwrap_err(),
            decode_image(&claimed).unwrap_err()
        );
        drop(refused);
        drop(ahead);
        assert_eq!(budget.waiting(), 0, "dropped results give their room back");
        assert_eq!(big.waiting(), 0);
    }

    /// Without room nothing is decoded ahead and the refusal is counted; a cost dearer than
    /// the whole budget is never kept.
    #[test]
    fn without_room_nothing_is_decoded_ahead() {
        let bytes = png(32);
        let cost = DecodeBudget::image_cost(&bytes).unwrap();
        let budget = DecodeBudget::shared_of(cost.saturating_add(cost / 2));
        let first = budget.decode_image("a.png", bytes.clone()).unwrap();
        assert!(budget.decode_image("b.png", bytes.clone()).is_none());
        assert_eq!(budget.refused(), 1);
        assert!(!budget.room_for(cost));
        drop(first);
        assert!(budget.room_for(cost));
        assert!(budget.decode_image("b.png", bytes.clone()).is_some());
        let dearer = DecodeBudget::shared_of(cost - 1);
        assert!(dearer.decode_image("c.png", bytes).is_none());
        assert_eq!(dearer.refused(), 1);
    }

    /// A surface baked ahead is the bake of the spot from the same files; a file that is not
    /// there gives the same sentence; its room is what it keeps; and a result holds only for
    /// the files it saw.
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
        let budget = DecodeBudget::shared_of(1 << 20);
        for s in [&worn, &plain, &none] {
            let ahead = budget.bake_surface(s, &files).unwrap();
            let on_the_spot =
                crate::road_surface::read(s, &|p: &str| files.get(p), &mut decode_image).unwrap();
            assert_eq!(ahead.baked(), Ok(&on_the_spot), "{s:?}");
            let kept = ahead.bytes();
            assert!(
                kept > 0 && kept <= budget.waiting(),
                "{kept} {}",
                budget.waiting()
            );
            drop(ahead);
            assert_eq!(budget.waiting(), 0, "dropped: its room back");
        }
        // The peak is reserved before the baking, and only what is kept waits after it.
        let ahead = budget.bake_surface(&worn, &files).unwrap();
        let baked = ahead.baked().unwrap();
        let kept = [&baked.base]
            .into_iter()
            .chain(baked.normal.iter())
            .chain(baked.orm.iter())
            .map(rgba_bytes)
            .fold(0, u64::saturating_add)
            + seen_bytes_of_files(&files, &worn);
        assert_eq!(ahead.bytes(), kept);
        assert_eq!(budget.waiting(), kept);
        let empty = BTreeMap::new();
        let missing = budget.bake_surface(&worn, &empty).unwrap();
        let on_the_spot =
            crate::road_surface::read(&worn, &|_: &str| None, &mut decode_image).unwrap_err();
        assert_eq!(missing.baked().unwrap_err(), on_the_spot.why);
        assert!(
            on_the_spot.why.contains("roads/a.png"),
            "{}",
            on_the_spot.why
        );
    }

    fn seen_bytes_of_files(files: &BTreeMap<String, Vec<u8>>, s: &RoadSurface) -> u64 {
        s.files()
            .filter_map(|path| files.get(path))
            .map(|bytes| len_of(bytes))
            .sum()
    }

    /// A layer read ahead is the read of the spot, averaged down, and its room is what it
    /// keeps.
    #[test]
    fn a_layer_read_ahead_is_the_read_of_the_spot() {
        let m = material("ground/a.png", Some("ground/a_n.png"));
        let files: BTreeMap<String, Vec<u8>> = [
            ("ground/a.png".to_string(), png(600)),
            ("ground/a_n.png".to_string(), png(64)),
        ]
        .into_iter()
        .collect();
        let budget = DecodeBudget::shared_of(1 << 24);
        let ahead = budget.read_layer(&m, &files).unwrap();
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
        let kept =
            512 * 512 * 4 + 64 * 64 * 4 + files.values().map(|bytes| len_of(bytes)).sum::<u64>();
        assert_eq!(ahead.bytes(), kept);
        assert_eq!(budget.waiting(), kept);
        let missing = budget.read_layer(&m, &BTreeMap::new()).unwrap();
        assert!(missing.made().is_err());
    }

    /// What waits never passes the budget: images decoded ahead over a small budget, some
    /// refused; what a build takes frees its room and is spent; the same bytes kept twice are
    /// kept once; a changed file forgets what was made from its last version.
    #[test]
    fn what_waits_never_passes_the_budget_and_a_take_frees_its_room() {
        let a = png(8);
        let b = png(10);
        let cost = |bytes: &[u8]| DecodeBudget::image_cost(bytes).unwrap();
        let budget = DecodeBudget::shared_of(cost(&a) + cost(&b) + cost(&b) / 2);
        let mut ahead = ImagesAhead::over(Arc::clone(&budget));
        let first = budget.decode_image("a.png", a.clone()).unwrap();
        ahead.keep_image(first);
        // The same bytes again, while the first waits: the second result is kept too (the
        // store keeps the first it has; the second is dropped by the store, its room back).
        let again = budget.decode_image("a-copy.png", a.clone()).unwrap();
        ahead.keep_image(again);
        assert_eq!(
            budget.waiting(),
            cost(&a),
            "the same bytes kept once; the other result dropped, its room back"
        );
        ahead.keep_image(budget.decode_image("b.png", b.clone()).unwrap());
        assert!(budget.decode_image("c.png", b.clone()).is_none(), "no room");
        assert_eq!(budget.refused(), 1);
        assert_eq!(ahead.counts().refused, 1);
        assert!(budget.waiting() <= budget.max_bytes());
        assert_eq!(ahead.counts().waiting, budget.waiting());
        // Taken by its bytes: spent, and its room freed.
        assert_eq!(ahead.decode(a.as_slice()).unwrap().width, 8);
        assert_eq!(budget.waiting(), cost(&b));
        assert_eq!(ahead.counts().images, DecodeCount { taken: 1, made: 0 });
        // Bytes never kept: decoded here, and counted.
        assert_eq!(ahead.decode(&png(4)).unwrap().width, 4);
        assert_eq!(ahead.counts().images, DecodeCount { taken: 1, made: 1 });
        assert_eq!(ahead.decode(b.as_slice()).unwrap().width, 10);
        assert_eq!(ahead.counts().images, DecodeCount { taken: 2, made: 1 });
        assert_eq!(budget.waiting(), 0);
        // A changed file forgets what was made from its last version, and only that.
        let budget = DecodeBudget::shared_of(1 << 22);
        let mut ahead = ImagesAhead::over(Arc::clone(&budget));
        let files: BTreeMap<String, Vec<u8>> =
            [("roads/a.png".to_string(), png(16))].into_iter().collect();
        let s = surface(Some("roads/a.png"), None, None);
        let m = material("roads/a.png", None);
        ahead.keep_surface(budget.bake_surface(&s, &files).unwrap());
        ahead.keep_layer(budget.read_layer(&m, &files).unwrap());
        ahead.keep_image(budget.decode_image("roads/a.png", png(16)).unwrap());
        ahead.keep_image(budget.decode_image("other.png", png_of(16, 9)).unwrap());
        let before = budget.waiting();
        ahead.forget("roads/a.png", Some(&png(16)));
        assert_eq!(
            budget.waiting(),
            before,
            "the file's bytes are the same: nothing stale"
        );
        ahead.forget("roads/a.png", Some(&png(32)));
        assert!(ahead.take_surface(&s, &files).is_none());
        assert!(ahead.take_layer(&layer_images(&m), &files).is_none());
        assert_eq!(
            budget.waiting(),
            cost(&png_of(16, 9)),
            "only the other file's image waits"
        );
        ahead.surface_made(&s);
        ahead.layer_made(&layer_images(&m));
        assert_eq!(ahead.counts().surfaces, DecodeCount { taken: 0, made: 1 });
    }

    fn layer_images(m: &TerrainLayerMaterial) -> LayerImages {
        crate::terrain_surface::images(m)
    }

    /// `bytes` with `side` written into the PNG header's width and height, its CRC made
    /// to match: an image that claims to be larger than the limit.
    fn claiming_side(mut bytes: Vec<u8>, side: u32) -> Vec<u8> {
        fn crc(data: &[u8]) -> u32 {
            let mut c: u32 = 0xffff_ffff;
            for &b in data {
                c ^= u32::from(b);
                for _ in 0..8 {
                    let odd = c & 1;
                    c >>= 1;
                    if odd == 1 {
                        c ^= 0xedb8_8320;
                    }
                }
            }
            !c
        }
        let width: [u8; 4] = side.to_be_bytes();
        let height: [u8; 4] = side.to_be_bytes();
        bytes
            .get_mut(16..20)
            .unwrap_or(&mut [])
            .copy_from_slice(&width);
        bytes
            .get_mut(20..24)
            .unwrap_or(&mut [])
            .copy_from_slice(&height);
        let sum = bytes.get(12..29).map(crc).unwrap_or(0);
        if let Some(at) = bytes.get_mut(29..33) {
            at.copy_from_slice(&sum.to_be_bytes());
        }
        bytes
    }

    /// A surface baked on the spot is not refused ahead for good: when its file changes,
    /// a result made from the file's new bytes is taken. The same for a layer.
    #[test]
    fn what_was_made_on_the_spot_is_taken_from_ahead_again_after_its_file_changed() {
        let budget = DecodeBudget::shared_of(1 << 22);
        let mut ahead = ImagesAhead::over(Arc::clone(&budget));
        let s = surface(Some("roads/a.png"), None, None);
        let m = material("roads/a.png", None);
        let old: BTreeMap<String, Vec<u8>> =
            [("roads/a.png".to_string(), png(16))].into_iter().collect();
        assert!(ahead.take_surface(&s, &old).is_none());
        ahead.surface_made(&s);
        assert!(ahead.take_layer(&layer_images(&m), &old).is_none());
        ahead.layer_made(&layer_images(&m));
        // The file's new version, and results made ahead from it.
        let new: BTreeMap<String, Vec<u8>> = [("roads/a.png".to_string(), png_of(16, 9))]
            .into_iter()
            .collect();
        ahead.forget("roads/a.png", Some(&png_of(16, 9)));
        ahead.keep_surface(budget.bake_surface(&s, &new).unwrap());
        ahead.keep_layer(budget.read_layer(&m, &new).unwrap());
        assert!(
            ahead.take_surface(&s, &new).is_some(),
            "the surface, taken from ahead"
        );
        assert!(
            ahead.take_layer(&layer_images(&m), &new).is_some(),
            "the layer, taken from ahead"
        );
        assert_eq!(ahead.counts().surfaces, DecodeCount { taken: 1, made: 1 });
        assert_eq!(budget.waiting(), 0);
        // An image decoded on the spot from the old bytes does not refuse the new ones.
        let mut ahead = ImagesAhead::over(Arc::clone(&budget));
        assert_eq!(ahead.decode(&png(16)).unwrap().width, 16);
        ahead.forget("roads/a.png", Some(&png_of(16, 9)));
        ahead.keep_image(budget.decode_image("roads/a.png", png_of(16, 9)).unwrap());
        assert!(ahead.decode(png_of(16, 9).as_slice()).is_ok());
        assert_eq!(ahead.counts().images, DecodeCount { taken: 1, made: 1 });
    }

    /// A model's images are reserved together, the sum once before any is decoded: with room
    /// for all but one, nothing is decoded; with room for all, each image holds its part.
    #[test]
    fn a_model_s_images_are_reserved_together_or_not_at_all() {
        let images = || {
            vec![
                ("models/m.png".to_string(), png(8)),
                ("models/m_n.png".to_string(), png(16)),
                ("models/m_orm.png".to_string(), png(32)),
            ]
        };
        let costs: Vec<u64> = images()
            .iter()
            .map(|(_, bytes)| DecodeBudget::image_cost(bytes).unwrap())
            .collect();
        let sum: u64 = costs.iter().sum();
        let budget = DecodeBudget::shared_of(sum - 1);
        assert!(
            budget.decode_images(images()).is_none(),
            "one byte short: nothing"
        );
        assert_eq!(budget.decoded(), 0, "nothing decoded");
        assert_eq!(budget.waiting(), 0);
        assert_eq!(budget.refused(), 1);
        let budget = DecodeBudget::shared_of(sum);
        let decoded = budget.decode_images(images()).unwrap();
        assert_eq!(budget.decoded(), 3);
        assert_eq!(budget.waiting(), sum);
        let held: Vec<u64> = decoded.iter().map(ImageAhead::bytes).collect();
        assert_eq!(held, costs, "each image holds its own part");
        drop(decoded);
        assert_eq!(budget.waiting(), 0, "all of it back together");
    }

    /// Two threads that decode the same model's images at once: one reserves the sum and
    /// decodes them all, the other gets nothing and decodes nothing. A thread that reserved
    /// image by image could lose half way and throw away what it decoded, to be decoded
    /// again later.
    #[test]
    fn two_threads_decoding_one_model_s_images_decode_them_once() {
        let images = || {
            vec![
                ("models/m.png".to_string(), png(8)),
                ("models/m_n.png".to_string(), png(16)),
                ("models/m_orm.png".to_string(), png(32)),
            ]
        };
        let sum: u64 = images()
            .iter()
            .map(|(_, bytes)| DecodeBudget::image_cost(bytes).unwrap())
            .sum();
        let budget = DecodeBudget::shared_of(sum);
        let start = Arc::new(std::sync::Barrier::new(3));
        let mut threads = Vec::new();
        for _ in 0..2 {
            let budget = Arc::clone(&budget);
            let start = Arc::clone(&start);
            threads.push(std::thread::spawn(move || {
                start.wait();
                budget.decode_images(images())
            }));
        }
        start.wait();
        // What the threads decoded is kept, as a hand-over keeps it until a build takes it.
        let kept: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
        let got: Vec<bool> = kept.iter().map(|images| images.is_some()).collect();
        assert_eq!(
            got.iter().filter(|got| **got).count(),
            1,
            "one thread, all of it: {got:?}"
        );
        assert_eq!(budget.decoded(), 3, "decoded once in all");
        assert_eq!(budget.waiting(), sum);
        drop(kept);
        assert_eq!(budget.waiting(), 0);
    }

    /// Another thread takes room while a model's images are decoded: the sum was reserved
    /// once before the first, so the other gets nothing of it and the model's images are all
    /// decoded; a thread that reserved image by image would lose half way and throw away
    /// what it decoded.
    #[test]
    fn room_taken_midway_by_another_thread_costs_no_model_its_images() {
        let images = || {
            vec![
                ("models/m.png".to_string(), png(8)),
                ("models/m_n.png".to_string(), png(16)),
                ("models/m_orm.png".to_string(), png(32)),
            ]
        };
        let costs: Vec<u64> = images()
            .iter()
            .map(|(_, bytes)| DecodeBudget::image_cost(bytes).unwrap())
            .collect();
        let sum: u64 = costs.iter().sum();
        let budget = DecodeBudget::shared_of(sum);
        // Right after the first image: another thread asks for all the room but one image.
        let other = Arc::new(std::sync::Mutex::new(None));
        budget.after_decode({
            let budget = Arc::clone(&budget);
            let other = Arc::clone(&other);
            move |rank| {
                if rank == 1 {
                    *other.lock().unwrap_or_else(|e| e.into_inner()) =
                        budget.reserve_for(sum - costs[0]);
                }
            }
        });
        let decoded = budget
            .decode_images(images())
            .expect("the sum was reserved first");
        assert_eq!(decoded.len(), 3, "all of the model's images");
        assert!(
            other.lock().unwrap_or_else(|e| e.into_inner()).is_none(),
            "the other thread found no room: the sum was taken"
        );
        assert_eq!(budget.decoded(), 3, "no image decoded to be thrown away");
        assert_eq!(budget.waiting(), sum);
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
        let budget = DecodeBudget::shared();
        let ahead = budget.bake_surface(&s, &files).unwrap();
        let baked = ahead.baked().unwrap().clone();
        let base = decode_image(&bytes).unwrap();
        let on_the_spot = crate::road_surface::bake(&s, Some(&base), None).unwrap();
        assert_eq!(baked_hash(&baked), baked_hash(&on_the_spot));
        assert!(baked.orm.is_some(), "the wear's roughness map");
    }
}
