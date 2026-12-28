//! What a character's model is drawn without, read ahead of the frames that upload it
//! (`docs/design/streaming.md`, *Reading off the frame*).
//!
//! A character whose model wears gear is drawn from variants of its body and of the items it
//! wears: the body without the nodes the gear hides, the body without the triangles of the
//! regions the gear covers, an item without the triangles of the regions the layers over it
//! cover. Before 2026-12-28 a build read the model again for each of them, on the frame: a
//! tenth of a second and more a step, five of them in a cold start.
//!
//! What is hidden and what is cut is a function of the **files** of the body and its gear
//! ([`dressed_of`]): a gear model's file says what it hides of the wearer and whether it is
//! worn on the canonical skeleton, whoever reads it, so the answer does not depend on which
//! gear happens to be resident. The read of a variant, and the cutting of its triangles, are
//! plain data ([`read_dressed_ahead`]): a reader's thread makes them, and its result comes
//! with the hand-over after the gear's own jobs, whose files say what is hidden. The renderer
//! keeps what came ([`VariantsAhead`]) by (asset, hidden, regions) and by the content of the
//! files the read saw, and a build takes a read in the place of its own
//! ([`crate::renderer::build_variant`]); only the upload stays on the frame. A variant that is
//! not there is read on the frame, as before, and kept for the cuts that follow of the same
//! read: never a body through its clothes, never a body missing that was there.
//!
//! What waits is counted in bytes in the budget of all that waits ahead of the frames
//! ([`crate::images_ahead::DecodeBudget`]): a thread reserves a read's cost once the read is
//! made (it is not known before), and what has no room is not kept, so the frame reads it.
//! What no build takes is let go of at the end of the second finished build after it came, as
//! images are ([`crate::images_ahead::LET_GO_AFTER_SYNCS`]), and a file that changed forgets
//! the reads that saw its last version. A world of many characters in one outfit reads one
//! variant: the reader lists each outfit once, the reads are kept by asset and names, and a
//! build builds each variant once per resident model.

use crate::images_ahead::{DecodeCount, Room, SharedBudget};
use crate::model::ModelData;
use crate::renderer::{
    FailedModel, MeshRoom, drawn_at, kept_triangles, model_keys, read_model_from, variant_room,
};
use gamecraft_world::Model;
use gamecraft_world::attachments::shown;
use gamecraft_world::gear::{self, Regions};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;

/// What a gear model's file says of the wearer it is worn on: whether the model is worn on
/// the canonical skeleton ([`ModelData::wearable`]), and the nodes of the wearer it hides
/// while it is worn ([`ModelData::gear_hides`]). A model that is not worn on the skeleton
/// hides nothing by its file, whatever it declares.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GearFile {
    /// Worn on the canonical skeleton: a character's attachment in it is drawn with the
    /// wearer's palette, and what its file hides is hidden.
    pub wearable: bool,
    /// What the file declares in `asset.extras.gamecraft.gear.hides`.
    pub hides: Vec<String>,
}

impl GearFile {
    /// What the model `data` read from its file says.
    pub fn of(data: &ModelData) -> Self {
        GearFile {
            wearable: data.wearable,
            hides: data.gear_hides.clone(),
        }
    }

    /// What a resident model read from its file: its declaration, as it keeps it.
    pub fn resident(wearable: bool, hides: &[String]) -> Self {
        GearFile {
            wearable,
            hides: hides.to_vec(),
        }
    }

    /// The body regions the file's names name: a name that is no region adds nothing.
    pub fn regions(&self) -> Regions {
        Regions::all_named(self.hides.iter().map(String::as_str))
    }
}

/// What a dressed character's models are drawn without: of its own model the nodes not drawn
/// and the regions whose triangles are not drawn, and of each item it wears the regions the
/// items above it cover. Nothing for a model that wears nothing and has no mount that hides.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Dressed {
    /// The nodes of the entity's own model that are not drawn: what the mounts on it hide,
    /// what the gear attached to it hides and what it wears hides (each item's `hides` and
    /// its file's), sorted, each once.
    pub hidden: Vec<String>,
    /// The body regions its gear covers, as triangles: the union over what is attached to it
    /// skinned on the skeleton and over what it wears.
    pub regions: Regions,
    /// Of each item it wears (by its place in the worn list), the regions the items worn
    /// **above** it cover ([`gamecraft_world::gear::resolve`]): its triangles there are not
    /// drawn. Only the items something covers.
    pub items: BTreeMap<usize, Regions>,
}

/// What the entity's model `model` is drawn without, given what the mounts on it hide of its
/// own nodes (`mounts_hidden`: [`gamecraft_world::attachments::hidden_nodes`] of the entity's
/// own model) and what the gear's files say (`gear`: a gear model's file by its asset, `None`
/// for one that could not be read). A function of the model's component and of files, not of
/// what is resident: a build passes what the resident gear read from its files, a reader's
/// thread what it read from them itself, and the two agree.
pub fn dressed_of(
    model: &Model,
    mounts_hidden: Vec<String>,
    gear: &dyn Fn(&str) -> Option<GearFile>,
) -> Dressed {
    let mut hidden = mounts_hidden;
    let mut regions = Regions::NONE;
    // Gear skinned on the skeleton that is attached to the model.
    for shown in shown(model) {
        if let Some(file) = gear(&shown.asset)
            && file.wearable
        {
            hidden.extend(file.hides.iter().cloned());
            regions = regions.union(file.regions());
        }
    }
    let mut items = BTreeMap::new();
    if !model.wears.is_empty() {
        let resolved = gear::resolve(&model.wears);
        hidden.extend(resolved.hides.iter().map(|h| h.to_string()));
        regions = regions.union(resolved.regions);
        for item in &resolved.items {
            if let Some(file) = gear(item.mesh)
                && file.wearable
            {
                hidden.extend(file.hides.iter().cloned());
                regions = regions.union(file.regions());
            }
        }
        // What a layer above an item covers: its `hides` and its file's.
        let covers = |item: &gear::Item<'_>| {
            let own = item.regions;
            match gear(item.mesh).filter(|file| file.wearable) {
                Some(file) => own.union(file.regions()),
                None => own,
            }
        };
        for item in &resolved.items {
            let above = resolved
                .items
                .iter()
                .filter(|above| above.layer > item.layer)
                .fold(Regions::NONE, |all, above| all.union(covers(above)));
            if !above.is_empty() {
                items.insert(item.index, above);
            }
        }
    }
    hidden.sort();
    hidden.dedup();
    Dressed {
        hidden,
        regions,
        items,
    }
}

/// One cut of a read's triangles ([`read_dressed_ahead`]): per prim of the read, the indices
/// its mesh uploads with (`None`: the file's own), and per level of detail, the triangles a
/// skinned prim leaves out because a layer worn over the model covers their region: what
/// `view.render` counts ([`crate::renderer::Variant::covered`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cuts {
    /// Per prim, in the read's order: the triangles of a skinned prim that are drawn under
    /// the regions, the file's order among them; `None` for a rigid prim, one the model has
    /// no material for, and every prim when no region is covered.
    pub indices: Vec<Option<Vec<u32>>>,
    /// Per level of detail, the triangles the cut leaves out.
    pub covered: Vec<u64>,
}

/// The cut of `data` under `regions`: the triangles of its skinned prims that lie in a region
/// of the set are left out ([`gamecraft_world::gear::triangle_regions`]); a rigid prim keeps
/// its indices. For no region nothing is cut. Plain data: the same cut on a thread as on a
/// frame.
pub fn cut_of(data: &ModelData, regions: Regions) -> Cuts {
    let mut cut = Cuts {
        indices: Vec::with_capacity(data.prims.len()),
        covered: vec![0; data.lods.read.drawn.len()],
    };
    for (at, prim) in data.prims.iter().enumerate() {
        if regions.is_empty()
            || prim.skin.is_none()
            || data.materials.get(prim.material).is_none()
            || drawn_at(data, at) == 0
        {
            cut.indices.push(None);
            continue;
        }
        let kept = kept_triangles(data, prim, regions);
        let left_out =
            u64::try_from(prim.indices.len().saturating_sub(kept.len()) / 3).unwrap_or(u64::MAX);
        let mask = drawn_at(data, at);
        for (level, count) in cut.covered.iter_mut().enumerate() {
            if mask >> level & 1 == 1 {
                *count = count.saturating_add(left_out);
            }
        }
        cut.indices.push(Some(kept));
    }
    cut
}

/// Every file a read asked for, with what it saw of it: its bytes as they were, `None` for
/// one that was not there ([`crate::renderer::ModelAhead`] is taken the same way).
type Seen = BTreeMap<String, Option<Vec<u8>>>;

/// Whether `files` holds every file of `seen` as it was seen.
fn holds(seen: &Seen, files: &BTreeMap<String, Vec<u8>>) -> bool {
    seen.iter().all(|(key, saw)| files.get(key) == saw.as_ref())
}

/// The bytes of the files a read saw that were there.
fn seen_bytes(seen: &Seen) -> u64 {
    seen.values()
        .flatten()
        .map(|bytes| u64::try_from(bytes.len()).unwrap_or(u64::MAX))
        .fold(0, u64::saturating_add)
}

/// A model read with nodes left out, ahead of the frame that uploads it: what
/// [`read_dressed_ahead`] made of the files it was shown, what it saw of each file it asked
/// for, and the triangles cut from it per set of regions. The renderer takes it in the place
/// of its own read only while every file it saw is, in what the renderer holds, exactly what
/// the read saw; so a variant read ahead is drawn as the variant read on the frame is, bit
/// for bit, or not used. What a read keeps waits in the budget ([`Room`]): its cost is
/// counted once the read is made.
pub struct VariantAhead {
    asset: String,
    hidden: Vec<String>,
    parts: Vec<String>,
    seen: Seen,
    read: Result<Arc<ModelData>, FailedModel>,
    cuts: BTreeMap<Regions, Cuts>,
    /// The room the variant's meshes take when they are uploaded ([`variant_room`]).
    room_of_meshes: MeshRoom,
    room: Room,
}

impl VariantAhead {
    /// The asset read.
    pub fn asset(&self) -> &str {
        &self.asset
    }

    /// The nodes it was read without.
    pub fn hidden(&self) -> &[String] {
        &self.hidden
    }

    /// What it costs to wait: the bytes it keeps.
    pub fn bytes(&self) -> u64 {
        self.room.cost()
    }
}

/// The reads an outfit needs, by (asset, hidden), each with the sets of regions cut from it:
/// the entity's model without the nodes the mounts on it hide (what a build makes of any
/// model with such mounts), without what its gear hides, and with the regions its gear covers
/// cut; each worn item with what the layers above it cover cut.
fn reads_of(model: &Model, mounts_hidden: &[String], dressed: &Dressed) -> Reads {
    let mut reads: Reads = BTreeMap::new();
    if !mounts_hidden.is_empty() {
        reads
            .entry((model.asset.clone(), mounts_hidden.to_vec()))
            .or_default()
            .insert(Regions::NONE);
    }
    if !dressed.hidden.is_empty() {
        let body = reads
            .entry((model.asset.clone(), dressed.hidden.clone()))
            .or_default();
        body.insert(Regions::NONE);
        if !dressed.regions.is_empty() {
            body.insert(dressed.regions);
        }
    }
    for item in gear::resolve(&model.wears).items {
        if let Some(regions) = dressed.items.get(&item.index)
            && !regions.is_empty()
        {
            reads
                .entry((item.mesh.to_string(), Vec::new()))
                .or_default()
                .insert(*regions);
        }
    }
    reads
}

type Reads = BTreeMap<(String, Vec<String>), BTreeSet<Regions>>;

/// The files of an outfit's models: its body and the meshes it wears, each once, sorted.
pub(crate) fn outfit_files(model: &Model) -> Vec<String> {
    let mut files = vec![model.asset.clone()];
    files.extend(
        gear::resolve(&model.wears)
            .items
            .iter()
            .map(|item| item.mesh.to_string()),
    );
    files.sort();
    files.dedup();
    files
}

/// What decides the reads of a [`Make::Variants`](crate::images_ahead::Make::Variants), as a
/// text, for a host that lists outfits: the body, the nodes its mounts hide, what is mounted
/// on it, the worn list's meshes, slots, layers, hides and mounts, and the nodes read apart;
/// not the component's scale, its distances or its place. Two entities whose makes have one
/// key read the same.
pub(crate) fn outfit_key(make: &crate::images_ahead::Make) -> String {
    let crate::images_ahead::Make::Variants {
        model,
        mounts_hidden,
        parts,
    } = make
    else {
        return String::new();
    };
    let mut key = format!("{:?}|{:?}|", model.asset, mounts_hidden);
    for shown in shown(model) {
        key.push_str(&format!("{}@{},", shown.asset, shown.path.join("/")));
    }
    for item in gear::resolve(&model.wears).items {
        key.push_str(&format!(
            "{}/{}/{}/{:?}/{:?},",
            item.worn.mesh,
            item.worn.slot,
            item.worn.layer_of(),
            item.worn.hides,
            item.worn.mount
        ));
    }
    for (asset, nodes) in parts {
        key.push_str(&format!("{asset}:{nodes:?}"));
    }
    key
}

/// Where a read ahead finds a file, by its path inside `assets/`: a host's maps, looked in
/// where they are (nothing is copied for the read). `None` for a file it does not hold.
pub trait Files {
    /// The bytes of `path`, when they are held.
    fn file(&self, path: &str) -> Option<&Vec<u8>>;
}

impl Files for BTreeMap<String, Vec<u8>> {
    fn file(&self, path: &str) -> Option<&Vec<u8>> {
        self.get(path)
    }
}

/// Reads, from `files`, every variant the entity's model `model` is drawn with, as a build
/// reads them: what its gear's files say it hides is found from those files ([`dressed_of`]),
/// then the model is read once without the nodes hidden, each of the outfit's models with its
/// own nodes `parts` apart as its build reads it ([`crate::renderer::separable_of`]), and
/// once more for each item worn that something above it covers; the triangles of each set of
/// regions are cut from the read. `files` is where a file is found ([`Files`]: `None` for
/// one it does not hold, and the read says so, as the build's does); a host passes its maps
/// through one of their own, so nothing is copied for the read. Plain data in, plain data out:
/// it touches no GPU and no renderer, so a reader's thread calls it while frames are drawn.
/// Each read waits in `budget` once it is made; one the budget has no room for is left out,
/// and the frame reads it. A read that could not be made is in the result with its reason:
/// the frame, holding the same files, says the same.
pub fn read_dressed_ahead(
    model: &Model,
    mounts_hidden: &[String],
    parts: &BTreeMap<String, Vec<String>>,
    files: &impl Files,
    budget: &SharedBudget,
) -> Vec<VariantAhead> {
    // The gear's files say what they hide: read whole, for what they declare.
    let mut assets: BTreeSet<String> = shown(model).into_iter().map(|s| s.asset).collect();
    assets.extend(
        gear::resolve(&model.wears)
            .items
            .iter()
            .map(|item| item.mesh.to_string()),
    );
    let facts: BTreeMap<String, GearFile> = assets
        .into_iter()
        .filter_map(|asset| {
            read_model_from(&asset, &|key: &str| files.file(key), &[], &[])
                .ok()
                .map(|(data, _)| (asset, GearFile::of(&data)))
        })
        .collect();
    let dressed = dressed_of(model, mounts_hidden.to_vec(), &|asset| {
        facts.get(asset).cloned()
    });
    reads_of(model, mounts_hidden, &dressed)
        .into_iter()
        .filter_map(|((asset, hidden), regions)| {
            let parts = parts.get(&asset).map_or(&[][..], Vec::as_slice);
            let seen = RefCell::new(Seen::new());
            let read = read_model_from(
                &asset,
                &|key: &str| {
                    let found = files.file(key);
                    seen.borrow_mut()
                        .entry(key.to_string())
                        .or_insert_with(|| found.cloned());
                    found
                },
                &hidden,
                parts,
            );
            let seen = seen.into_inner();
            let (read, cuts, room_of_meshes) = match read {
                Ok((data, _)) => {
                    // The room before anything is let go of: what the prims' materials are.
                    let room_of_meshes = variant_room(&data, &model_keys(&data));
                    let cuts = regions
                        .iter()
                        .map(|&regions| (regions, cut_of(&data, regions)))
                        .collect();
                    (Ok(Arc::new(without_the_unused(data))), cuts, room_of_meshes)
                }
                Err(failed) => (Err(failed), BTreeMap::new(), MeshRoom::default()),
            };
            let cost = kept_bytes(&read).saturating_add(seen_bytes(&seen));
            let room = budget.reserve_for(cost)?;
            Some(VariantAhead {
                asset,
                hidden,
                parts: parts.to_vec(),
                seen,
                read,
                cuts,
                room_of_meshes,
                room,
            })
        })
        .collect()
}

/// The read without what no variant is built from: its images (the model's own upload made
/// the textures), its rig, its skins' checks and its reticles. What a variant is built from
/// stays: the prims, the skins, the materials' places, the levels and the animation.
fn without_the_unused(mut data: ModelData) -> ModelData {
    data.images = Vec::new();
    data.rig = None;
    data.rig_checks = Vec::new();
    data.reticles = Vec::new();
    data
}

/// The bytes a read keeps: its geometry, skins, animation and what is left of the rest, or
/// the reason it could not be made.
fn kept_bytes(read: &Result<Arc<ModelData>, FailedModel>) -> u64 {
    match read {
        Ok(data) => data_bytes(data),
        Err(failed) => u64::try_from(failed.why.len()).unwrap_or(u64::MAX),
    }
}

/// The bytes of the model data on the heap, saturating: an over-estimate of what a variant
/// is built from is the point (the room it waits in), never an under-estimate.
fn data_bytes(data: &ModelData) -> u64 {
    use crate::model::INFLUENCES;
    let len = |bytes: usize| u64::try_from(bytes).unwrap_or(u64::MAX);
    let list = |n: usize, each: usize| len(n).saturating_mul(each as u64);
    let mut n = 0_u64;
    for prim in &data.prims {
        n = n
            .saturating_add(list(prim.positions.len(), 12))
            .saturating_add(list(prim.normals.len(), 12))
            .saturating_add(list(prim.tangents.len(), 16))
            .saturating_add(list(prim.uvs.len(), 8))
            .saturating_add(list(prim.indices.len(), 4))
            .saturating_add(list(prim.joints.len(), 2 * INFLUENCES))
            .saturating_add(list(prim.weights.len(), 4 * INFLUENCES));
    }
    for skin in &data.skins {
        n = n
            .saturating_add(list(skin.joints.len(), 8))
            .saturating_add(list(skin.inverse_bind.len(), 64));
        for name in skin.names.iter().chain(skin.follows.iter()) {
            n = n.saturating_add(len(name.len()));
        }
    }
    for image in &data.images {
        n = n.saturating_add(len(image.len()));
    }
    if let Some(animation) = &data.animation {
        n = n
            .saturating_add(list(animation.rig.rest.len(), 40))
            .saturating_add(list(animation.rig.parents.len(), 16));
        for name in &animation.names {
            n = n.saturating_add(len(name.len()));
        }
        n = n.saturating_add(clips_bytes(&animation.clips));
    }
    for warning in &data.warnings {
        n = n.saturating_add(len(warning.len()));
    }
    n
}

/// The bytes of the clips' channels.
fn clips_bytes(clips: &[crate::keyframes::Clip]) -> u64 {
    let len = |bytes: usize| u64::try_from(bytes).unwrap_or(u64::MAX);
    clips
        .iter()
        .map(|clip| {
            len(clip.name.len()).saturating_add(
                clip.channels
                    .iter()
                    .map(|channel| {
                        len(channel.times.len())
                            .saturating_mul(4)
                            .saturating_add(len(channel.values.len()).saturating_mul(4))
                    })
                    .fold(0, u64::saturating_add),
            )
        })
        .fold(0, u64::saturating_add)
}

/// How many reads a build made on the spot are remembered ([`VariantsAhead`]): a result that
/// comes after its read was made here is dropped when it comes.
const READ_HERE: usize = 4096;

/// A variant a build took from the store: the read (shared by every cut of it) with the cut
/// of the regions asked, or the reason the read could not be made, as the build's own read
/// would say it.
pub(crate) enum Taken {
    Read { data: Arc<ModelData>, cut: Cuts },
    Failed(String),
}

/// One read kept: what was seen, what was made of it, the cuts made of it so far, and the
/// room it waits in.
struct ReadAhead {
    parts: Vec<String>,
    seen: Seen,
    read: Result<Arc<ModelData>, FailedModel>,
    cuts: BTreeMap<Regions, Cuts>,
    room_of_meshes: MeshRoom,
    room: Option<Room>,
    /// How many finished builds passed since it came ([`VariantsAhead::end_of_sync`]).
    age: u8,
    /// Read by a build on the spot, not ahead: a result that comes for it later is dropped.
    here: bool,
}

/// The variants read ahead ([`VariantAhead`]) that no build took yet, and how the builds came
/// by their variants so far. A read is kept by (asset, hidden) and shared by every cut of it;
/// the cuts are kept by regions. A build takes a cut in the place of its own read only while
/// the read saw every file it asked for as the renderer holds it now; otherwise the build
/// reads itself, and keeps that read here for the cuts that follow. Nothing here is on the
/// GPU, and a read is spent by the builds that take its cuts, never dropped to make room: a
/// thread that had no room kept nothing.
pub struct VariantsAhead {
    budget: SharedBudget,
    reads: BTreeMap<(String, Vec<String>), ReadAhead>,
    taken: Cell<u64>,
    made: Cell<u64>,
    /// The reads a build made on the spot, the most recent first: a result that comes for
    /// one of them is dropped when it comes.
    read_here: VecDeque<(String, Vec<String>)>,
}

impl VariantsAhead {
    /// A store over `budget`, which its reads wait in and which a host's threads reserve
    /// from once they made a read.
    pub fn over(budget: SharedBudget) -> Self {
        Self {
            budget,
            reads: BTreeMap::new(),
            taken: Cell::new(0),
            made: Cell::new(0),
            read_here: VecDeque::new(),
        }
    }

    /// The budget its reads wait in.
    pub fn budget(&self) -> &SharedBudget {
        &self.budget
    }

    /// Takes what a thread read ahead into this ([`read_dressed_ahead`]), as the renderer
    /// does ([`crate::WorldRenderer::provide_variants_ahead`]). A read whose variant a build
    /// made on the spot already is dropped (nothing will take it), its room given back; one
    /// kept before of the same asset and names is replaced.
    pub fn provide(&mut self, ahead: VariantAhead) {
        let key = (ahead.asset.clone(), ahead.hidden.clone());
        if self.read_here.contains(&key) || self.reads.get(&key).is_some_and(|read| read.here) {
            return;
        }
        self.reads.insert(
            key,
            ReadAhead {
                parts: ahead.parts,
                seen: ahead.seen,
                read: ahead.read,
                cuts: ahead.cuts,
                room_of_meshes: ahead.room_of_meshes,
                room: Some(ahead.room),
                age: 0,
                here: false,
            },
        );
    }

    /// The room the meshes of the variant of `asset` without `hidden` take when they are
    /// uploaded, from a read ahead that saw `files` as they are and read the model with the
    /// same nodes apart ([`crate::renderer::asset_room`] asks it once, before the uploads);
    /// `None` when nothing holds.
    pub(crate) fn room_of(
        &self,
        asset: &str,
        hidden: &[String],
        parts: &[String],
        files: &BTreeMap<String, Vec<u8>>,
    ) -> Option<MeshRoom> {
        let read = self.reads.get(&(asset.to_string(), hidden.to_vec()))?;
        (read.parts == parts && holds(&read.seen, files)).then_some(read.room_of_meshes)
    }

    /// The variant of `asset` without `hidden`, with the triangles of `regions` cut, for a
    /// build: the read (taken from one made ahead when there is one that saw `files` as they
    /// are, with the same nodes apart) and the cut, made ahead when it was, else cut here
    /// from the read; or the reason the read could not be made. `None` when nothing holds:
    /// the build reads itself ([`Self::read_here`]). A read a build made on the spot is not
    /// counted again: its read was.
    pub(crate) fn take(
        &mut self,
        asset: &str,
        hidden: &[String],
        regions: Regions,
        parts: &[String],
        files: &BTreeMap<String, Vec<u8>>,
    ) -> Option<Taken> {
        let read = self.reads.get_mut(&(asset.to_string(), hidden.to_vec()))?;
        if read.parts != parts || !holds(&read.seen, files) {
            return None;
        }
        if !read.here {
            self.taken.set(self.taken.get().saturating_add(1));
        }
        let data = match &read.read {
            Ok(data) => data,
            Err(failed) => return Some(Taken::Failed(failed.why.clone())),
        };
        let cut = read
            .cuts
            .remove(&regions)
            .unwrap_or_else(|| cut_of(data, regions));
        Some(Taken::Read {
            data: Arc::clone(data),
            cut,
        })
    }

    /// The variant a build reads itself, there being no read ahead that held
    /// ([`crate::renderer::build_variant`]): the read is made here, counted, and kept for the
    /// cuts that follow of it when the budget has room for what it keeps (it has not: it is
    /// spent by this build alone). A result that comes for it later is dropped.
    pub(crate) fn read_here(
        &mut self,
        asset: &str,
        files: &BTreeMap<String, Vec<u8>>,
        hidden: &[String],
        regions: Regions,
        parts: &[String],
    ) -> Result<(Arc<ModelData>, Cuts), FailedModel> {
        self.made.set(self.made.get().saturating_add(1));
        let key = (asset.to_string(), hidden.to_vec());
        let seen = RefCell::new(Seen::new());
        let read = read_model_from(
            asset,
            &|key: &str| {
                let found = files.get(key);
                seen.borrow_mut()
                    .entry(key.to_string())
                    .or_insert_with(|| found.cloned());
                found
            },
            hidden,
            parts,
        );
        let seen = seen.into_inner();
        let (data, _) = read?;
        let room_of_meshes = variant_room(&data, &model_keys(&data));
        let cut = cut_of(&data, regions);
        let data = Arc::new(without_the_unused(data));
        let kept = BTreeMap::from([(regions, cut.clone())]);
        self.keep_here(
            key,
            parts.to_vec(),
            seen,
            Ok(Arc::clone(&data)),
            kept,
            room_of_meshes,
        );
        Ok((data, cut))
    }

    /// Keeps a read a build made on the spot, for the cuts that follow of it, when the
    /// budget has room for what it keeps (it has not: it is spent by that build alone). From
    /// now on a result that comes for the same asset and names is dropped when it comes.
    fn keep_here(
        &mut self,
        key: (String, Vec<String>),
        parts: Vec<String>,
        seen: Seen,
        read: Result<Arc<ModelData>, FailedModel>,
        cuts: BTreeMap<Regions, Cuts>,
        room_of_meshes: MeshRoom,
    ) {
        self.read_here_names(key.clone());
        let cost = kept_bytes(&read).saturating_add(seen_bytes(&seen));
        let Some(room) = self.budget.reserve_for(cost) else {
            return;
        };
        self.reads.insert(
            key,
            ReadAhead {
                parts,
                seen,
                read,
                cuts,
                room_of_meshes,
                room: Some(room),
                age: 0,
                here: true,
            },
        );
    }

    /// Remembers that a build read `key` on the spot: a result that comes for it later is
    /// dropped when it comes ([`Self::provide`]), the most recent [`READ_HERE`] kept.
    fn read_here_names(&mut self, key: (String, Vec<String>)) {
        if !self.read_here.contains(&key) {
            self.read_here.push_front(key);
            if self.read_here.len() > READ_HERE {
                let _ = self.read_here.pop_back();
            }
        }
    }

    /// A build finished: every read still waiting is one build older, and one that has seen
    /// [`crate::images_ahead::LET_GO_AFTER_SYNCS`] finished builds since it came is let go
    /// of, its room back to the threads. What a build did not take it did not need (an outfit
    /// changed while its variant was read, a model no entity shows); a build that needs it
    /// later asks for it through the hand-over, as ever. A loading's steps do not count as
    /// builds: nothing ages while they run.
    pub fn end_of_sync(&mut self) {
        for read in self.reads.values_mut() {
            read.age = read.age.saturating_add(1);
        }
        self.reads
            .retain(|_, read| read.age < crate::images_ahead::LET_GO_AFTER_SYNCS);
    }

    /// Forgets every read that saw the last version of `path` and would not hold now that
    /// the file is `now`, and the memory of the reads made on the spot of `path`'s asset: a
    /// result made again from the file's new version is taken. Their room is given back.
    pub fn forget(&mut self, path: &str, now: Option<&[u8]>) {
        self.reads
            .retain(|_, read| !read.seen.get(path).is_some_and(|saw| saw.as_deref() != now));
        self.read_here.retain(|(asset, _)| asset != path);
    }

    /// How many reads wait: a count for tests.
    pub fn reading(&self) -> usize {
        self.reads.len()
    }

    /// The bytes the reads that wait keep, in the budget: a count for tests and for a host
    /// that wants to know what its threads' reads hold.
    pub fn waiting_bytes(&self) -> u64 {
        self.reads
            .values()
            .map(|read| read.room.as_ref().map_or(0, Room::cost))
            .fold(0, u64::saturating_add)
    }

    /// How the builds came by their variants so far: (the reads taken from one made ahead,
    /// the reads a build made itself), a count of work for tests.
    pub fn counts(&self) -> DecodeCount {
        DecodeCount {
            taken: self.taken.get(),
            made: self.made.get(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::images_ahead::DecodeBudget;
    use gamecraft_world::{Component, EntityDraft, World, gear::Worn};

    fn item(mesh: &str, id: &str, slot: &str, layer: u32, hides: &[&str]) -> Worn {
        let mut worn = Worn::of(mesh);
        worn.id = id.into();
        worn.slot = slot.into();
        worn.layer = layer;
        worn.hides = hides.iter().map(|h| h.to_string()).collect();
        worn
    }

    fn a_model(wears: Vec<Worn>) -> Model {
        let mut world = World::new("dressed", 7);
        let mut model = Model::of("characters/mannequin.glb");
        model.wears = wears;
        let id = world
            .add_entity(EntityDraft {
                name: "Soldier".into(),
                components: vec![
                    Component::Character(Default::default()),
                    Component::Model(model.clone()),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        world.entity(id).unwrap().model().unwrap().clone()
    }

    fn file(wearable: bool, hides: &[&str]) -> GearFile {
        GearFile::resident(
            wearable,
            &hides.iter().map(|h| h.to_string()).collect::<Vec<_>>(),
        )
    }

    /// Two pieces hiding the same node name it once; a gear file that names a node the body
    /// does not have is kept as it is (the read leaves out what is there, and nothing else);
    /// a garment not worn on the skeleton hides nothing by its file, whatever it declares;
    /// what the worn list hides and what its files hide are one answer.
    #[test]
    fn what_is_hidden_and_cut_comes_from_the_worn_list_and_the_gear_files() {
        let coat = item("gear/coat.glb", "coat", "uniform_top", 20, &["body_torso"]);
        let vest = item("gear/vest.glb", "vest", "armour", 40, &["body_torso"]);
        let helmet = item("gear/helmet.glb", "helmet", "helmet", 50, &[]);
        let model = a_model(vec![coat, vest, helmet]);
        let files: BTreeMap<String, GearFile> = [
            (
                "gear/coat.glb".to_string(),
                file(true, &["body_torso", "body_head"]),
            ),
            (
                "gear/vest.glb".to_string(),
                file(true, &["body_torso", "no_such_node"]),
            ),
            // Rigid: not worn on the skeleton, so its declaration hides nothing.
            ("gear/helmet.glb".to_string(), file(false, &["body_head"])),
        ]
        .into_iter()
        .collect();
        let dressed = dressed_of(&model, Vec::new(), &|asset| files.get(asset).cloned());
        assert_eq!(
            dressed.hidden,
            ["body_head", "body_torso", "no_such_node"],
            "sorted, each once, the files' and the list's"
        );
        assert_eq!(
            dressed.regions,
            Regions::named("body_torso").union(Regions::named("body_head"))
        );
        // The coat is covered by the vest (the torso); the vest by nobody; the helmet by
        // nobody, and it covers nobody's regions.
        assert_eq!(dressed.items.len(), 1, "{:?}", dressed.items);
        assert_eq!(
            dressed.items.values().next(),
            Some(&Regions::named("body_torso"))
        );
        // Without the gear's files nothing of theirs is known: the list's alone.
        let bare = dressed_of(&model, Vec::new(), &|_| None);
        assert_eq!(bare.hidden, ["body_torso"]);
        assert_eq!(bare.items.len(), 1);
        // The mounts' names join, once.
        let mounted = dressed_of(&model, vec!["muzzle".into()], &|_| None);
        assert_eq!(mounted.hidden, ["body_torso", "muzzle"]);
        // Nothing worn and nothing declared: nothing.
        let plain_model = a_model(Vec::new());
        let plain = dressed_of(&plain_model, Vec::new(), &|_| None);
        assert_eq!(plain, Dressed::default());
    }

    /// The reads an outfit needs, each (asset, hidden) once with its cuts: the body twice
    /// over (no region, and the regions covered) in one read, each covered item in its own.
    #[test]
    fn the_reads_of_an_outfit_are_one_per_asset_and_names() {
        let coat = item("gear/coat.glb", "coat", "uniform_top", 20, &["body_torso"]);
        let vest = item("gear/vest.glb", "vest", "armour", 40, &["body_torso"]);
        let model = a_model(vec![coat, vest]);
        let files: BTreeMap<String, GearFile> =
            [("gear/vest.glb".to_string(), file(true, &["body_torso"]))]
                .into_iter()
                .collect();
        let dressed = dressed_of(&model, Vec::new(), &|asset| files.get(asset).cloned());
        let reads = reads_of(&model, &[], &dressed);
        let keys: Vec<(String, Vec<String>)> = reads.into_keys().collect();
        assert_eq!(
            keys,
            [
                (
                    "characters/mannequin.glb".to_string(),
                    vec!["body_torso".to_string()]
                ),
                ("gear/coat.glb".to_string(), Vec::new()),
            ]
        );
        // With a mount hiding a node of the body, its variant is a read of its own.
        let reads = reads_of(&model, &["muzzle".to_string()], &dressed);
        assert_eq!(reads.len(), 3);
    }

    /// The cut of a read with no region is nothing: every prim keeps its indices.
    #[test]
    fn nothing_is_cut_for_no_region() {
        let data = ModelData::default();
        let cut = cut_of(&data, Regions::NONE);
        assert!(cut.indices.is_empty());
        assert!(cut.covered.is_empty());
        assert_eq!(cut, Cuts::default());
    }

    /// A result a thread made ahead, as [`read_dressed_ahead`] hands one over: a read of
    /// `asset` that saw `files`.
    fn ahead(budget: &SharedBudget, asset: &str, files: &Seen) -> VariantAhead {
        VariantAhead {
            asset: asset.to_string(),
            hidden: vec!["node".to_string()],
            parts: Vec::new(),
            seen: files.clone(),
            read: Ok(Arc::new(ModelData::default())),
            cuts: BTreeMap::from([(Regions::NONE, Cuts::default())]),
            room_of_meshes: MeshRoom::default(),
            room: budget.reserve_for(16).unwrap(),
        }
    }

    /// A result is taken only while the files are as it saw them; a file's new version
    /// forgets what saw its last; a read made on the spot shuts the door on a result that
    /// comes later for it; what no build takes is let go of after enough builds, its room
    /// back.
    #[test]
    fn a_result_holds_by_its_content_is_forgotten_with_its_file_and_let_go_of_in_time() {
        let budget = DecodeBudget::shared();
        let mut store = VariantsAhead::over(Arc::clone(&budget));
        let hidden = ["node".to_string()];
        let old: Seen = BTreeMap::from([("models/a.glb".to_string(), Some(vec![1u8; 10]))]);
        let files: BTreeMap<String, Vec<u8>> =
            BTreeMap::from([("models/a.glb".to_string(), vec![1u8; 10])]);
        store.provide(ahead(&budget, "models/a.glb", &old));
        assert_eq!(budget.waiting(), 16, "its room is taken in the budget");
        assert_eq!(store.counts(), DecodeCount::default());
        assert!(matches!(
            store.take("models/a.glb", &hidden, Regions::NONE, &[], &files),
            Some(Taken::Read { .. })
        ));
        assert_eq!(store.counts().taken, 1, "taken from the read ahead");
        // Other bytes than the renderer holds: not used.
        let other: Seen = BTreeMap::from([("models/a.glb".to_string(), Some(vec![2u8; 10]))]);
        store.provide(ahead(&budget, "models/a.glb", &other));
        assert_eq!(
            budget.waiting(),
            16,
            "the read it replaced gave its room back"
        );
        assert!(
            store
                .take("models/a.glb", &hidden, Regions::NONE, &[], &files)
                .is_none()
        );
        // The file is new: a read that saw its last version is forgotten, its room back, and
        // one that saw the new bytes is kept.
        store.provide(ahead(&budget, "models/a.glb", &old));
        store.forget("models/a.glb", Some(&[2u8; 10]));
        assert_eq!(
            store.reading(),
            0,
            "the read of the last version is forgotten"
        );
        store.provide(ahead(&budget, "models/a.glb", &other));
        store.forget("models/a.glb", Some(&[2u8; 10]));
        assert_eq!(store.reading(), 1, "the read of the new bytes stays");
        assert_eq!(budget.waiting(), 16);
        store.forget("models/a.glb", Some(&[3u8; 10]));
        assert_eq!(
            store.reading(),
            0,
            "the read of the new bytes goes when the file moves on"
        );
        assert_eq!(budget.waiting(), 0);
        // Read on the spot and kept (as `read_here` keeps it when the budget has room):
        // a result for it that comes later is dropped, and a cut taken of it is not counted
        // as taken, nor as made again.
        let seen: Seen = files
            .iter()
            .map(|(key, bytes)| (key.clone(), Some(bytes.clone())))
            .collect();
        store.keep_here(
            ("models/b.glb".to_string(), hidden.to_vec()),
            Vec::new(),
            seen.clone(),
            Ok(Arc::new(ModelData::default())),
            BTreeMap::from([(Regions::NONE, Cuts::default())]),
            MeshRoom::default(),
        );
        assert_eq!(store.reading(), 1);
        assert!(
            store.waiting_bytes() > 0,
            "the read made here waits for the cuts that follow"
        );
        store.provide(ahead(&budget, "models/b.glb", &old));
        assert_eq!(
            store.waiting_bytes(),
            data_bytes(&ModelData::default()).saturating_add(seen_bytes(&seen)),
            "the late result was dropped at the door: only the read made here waits"
        );
        assert!(matches!(
            store.take("models/b.glb", &hidden, Regions::NONE, &[], &files),
            Some(Taken::Read { .. })
        ));
        assert_eq!(store.counts(), DecodeCount { taken: 1, made: 0 });
        // What no build takes is let go of after LET_GO_AFTER_SYNCS builds.
        for _ in 0..crate::images_ahead::LET_GO_AFTER_SYNCS {
            store.end_of_sync();
        }
        assert!(store.reads.is_empty());
        assert_eq!(budget.waiting(), 0, "every room is back");
    }

    /// A world of 200 soldiers in the same outfit lists the variants of that outfit once:
    /// what decides the reads is the body and the worn list, not an entity's place, scale or
    /// distances. Another outfit is another make.
    #[test]
    fn two_hundred_soldiers_in_one_outfit_are_one_outfit_to_read() {
        use crate::images_ahead::{Make, makes_of};
        use gamecraft_world::named::Looks;
        let mut world = World::new("many", 7);
        let coat = item("gear/coat.glb", "coat", "uniform_top", 20, &["body_torso"]);
        let vest = item("gear/vest.glb", "vest", "armour", 40, &["body_torso"]);
        for i in 0..200 {
            let mut model = Model::of("characters/mannequin.glb");
            model.wears = if i % 4 == 3 {
                vec![coat.clone()]
            } else {
                vec![coat.clone(), vest.clone()]
            };
            model.scale = 1.0 + 0.001 * f64::from(i % 3);
            world
                .add_entity(EntityDraft {
                    name: format!("Soldier {i}"),
                    position: [f64::from(i) * 2.0, 0.0, 0.0],
                    components: vec![
                        Component::Character(Default::default()),
                        Component::Model(model),
                    ],
                    ..EntityDraft::default()
                })
                .unwrap();
        }
        let mut looks = Looks::default();
        let look = looks.look(&world);
        let makes = makes_of(&look);
        let outfits: Vec<String> = makes
            .iter()
            .filter(|make| matches!(make, Make::Variants { .. }))
            .map(outfit_key)
            .collect();
        assert_eq!(
            outfits.len(),
            2,
            "the coat alone, and the coat under the vest: {outfits:?}"
        );
        assert_ne!(outfits[0], outfits[1]);
        // The second look sees nobody changed: nothing to read.
        let look = looks.look(&world);
        assert!(makes_of(&look).is_empty());
    }

    /// A read made on the spot whose file is no model says so, as the build's own read does,
    /// counts as made, and keeps nothing.
    #[test]
    fn a_file_that_is_no_model_says_so_and_waits_nothing() {
        let budget = DecodeBudget::shared_of(8);
        let mut store = VariantsAhead::over(Arc::clone(&budget));
        let hidden = ["node".to_string()];
        let files: BTreeMap<String, Vec<u8>> =
            BTreeMap::from([("models/b.glb".to_string(), vec![1u8; 10])]);
        let read = store.read_here("models/b.glb", &files, &hidden, Regions::NONE, &[]);
        let why = read
            .as_ref()
            .err()
            .map_or(String::new(), |failed| failed.why.clone());
        assert!(read.is_err(), "the read made here: {why}");
        assert_eq!(budget.waiting(), 0);
        assert_eq!(store.reading(), 0);
        assert_eq!(store.counts().made, 1, "counted, failed or not");
    }
}
