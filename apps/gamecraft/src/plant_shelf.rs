//! The grown plants of a page's world, kept in the browser from one visit to the next.
//!
//! A plant is generated from its recipe (species, seed, growth) at every open. A native host
//! keeps what comes of it as files in the project's cache folder; a page has no folder, but
//! the browser has storage of its own. A world's plants are one record there, a blob of the
//! very files a folder would hold (`gamecraft-render`, `plant_files.rs`), read before the world
//! is built and written after it: the renderer asks for its files at once, and a browser's
//! storage answers later.
//!
//! The record is little-endian: the 8 bytes `GCSHELF` and a zero, the format (u32), the
//! generator's version (u64), the number of files (u32) and the bytes of the whole head (u32),
//! then for each file its name's length and its own (u32) and the name; after the head the
//! files' bytes, in that order. A file's name is the hash of its plant's recipe and level, so
//! the head says which recipes are kept: a world whose plants changed reads what it still
//! has and generates the rest.
//!
//! Nothing here is ever a reason not to open a world. Without storage, with a full one, with
//! a damaged record or one of another generator the plants are generated, as before. A world
//! whose plants are more than [`MAX_KEPT_BYTES`] is not kept at all, and that is said once.
//! What is stored is behind [`Store`]: the browser's (`web_plants.rs`), or a test's.

use gamecraft_render::{FarLevelFiles, PLANT_GENERATOR};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::ops::Range;
use std::rc::Rc;

/// Most bytes kept of a world's plants: some eighty grown trees.
pub const MAX_KEPT_BYTES: usize = 64 * 1024 * 1024;
/// The first bytes of a record.
const MAGIC: [u8; 8] = *b"GCSHELF\0";
/// The version of the record's format; one of another version is not read.
const FORMAT: u32 = 1;
/// The head before the names: the magic, the format, the generator, the number of files and
/// the head's bytes.
const FIXED_BYTES: usize = 8 + 4 + 8 + 4 + 4;
/// Most bytes of a head: more than twelve thousand files.
const MAX_HEAD_BYTES: usize = 1024 * 1024;
/// Most bytes of a file's name.
const MAX_NAME_BYTES: usize = 64;
/// What the name of a plant's file begins with: the renderer's other files (the merged far
/// levels) are not kept.
const PLANT: &str = "plant_";
/// What the name of the file of a species' textures ends with: a few megabytes that take a
/// fifth of a second to draw, so they give way where the plants fill the record.
const TEXTURES: &str = "_textures.plant";

/// Bytes a store keeps, held where the store wants them: a page holds them outside the
/// module's memory, which never shrinks.
pub trait Piece: Clone {
    /// Holds a copy of `bytes`.
    fn holding(bytes: &[u8]) -> Self;
    /// How many bytes it holds.
    fn size(&self) -> usize;
    /// A part of it; `None` when it does not lie within.
    fn part(&self, range: Range<usize>) -> Option<Self>;
    /// The bytes.
    fn copied(&self) -> Vec<u8>;
}

/// Where records are kept by name.
pub trait Store {
    /// What it hands over and takes.
    type Piece: Piece;
    /// The names of every record.
    fn names(&self) -> impl Future<Output = Result<Vec<String>, String>>;
    /// The record `name`; `None` when there is none.
    fn read(&self, name: &str) -> impl Future<Output = Result<Option<Self::Piece>, String>>;
    /// Keeps `pieces`, one after another, as the record `name`, whole or not at all.
    fn write(
        &self,
        name: &str,
        pieces: Vec<Self::Piece>,
    ) -> impl Future<Output = Result<(), String>>;
    /// Removes the record `name`.
    fn remove(&self, name: &str) -> impl Future<Output = Result<(), String>>;
}

/// The name of the record of `page`'s plants, as `generator` grew them.
fn record_name(generator: u64, page: &str) -> String {
    format!("{generator}|{page}")
}

/// Whether the record `name` was grown by a generator before `generator`.
fn is_older(name: &str, generator: u64) -> bool {
    name.split_once('|')
        .and_then(|(version, _)| version.parse::<u64>().ok())
        .is_some_and(|version| version < generator)
}

/// The head of a record of `files`, by name and size; `None` when they are more than a head
/// says.
fn head<'a>(files: impl ExactSizeIterator<Item = (&'a str, usize)>) -> Option<Vec<u8>> {
    let count = u32::try_from(files.len()).ok()?;
    let mut names = Vec::new();
    for (name, size) in files {
        names.extend_from_slice(&u32::try_from(name.len()).ok()?.to_le_bytes());
        names.extend_from_slice(&u32::try_from(size).ok()?.to_le_bytes());
        names.extend_from_slice(name.as_bytes());
    }
    let whole = FIXED_BYTES + names.len();
    if whole > MAX_HEAD_BYTES {
        return None;
    }
    let mut out = Vec::with_capacity(whole);
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&FORMAT.to_le_bytes());
    out.extend_from_slice(&PLANT_GENERATOR.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&u32::try_from(whole).ok()?.to_le_bytes());
    out.extend_from_slice(&names);
    Some(out)
}

/// Takes the first `N` bytes off `bytes`.
fn take<const N: usize>(bytes: &mut &[u8]) -> Option<[u8; N]> {
    let (first, rest) = bytes.split_first_chunk::<N>()?;
    *bytes = rest;
    Some(*first)
}

/// The files of a record; `None` for one that is damaged or not of this format and generator.
fn files_of<P: Piece>(record: &P) -> Option<BTreeMap<String, P>> {
    let fixed = record.part(0..FIXED_BYTES)?.copied();
    let mut fixed = fixed.as_slice();
    if take(&mut fixed)? != MAGIC
        || u32::from_le_bytes(take(&mut fixed)?) != FORMAT
        || u64::from_le_bytes(take(&mut fixed)?) != PLANT_GENERATOR
    {
        return None;
    }
    let count = u32::from_le_bytes(take(&mut fixed)?);
    let head = u32::from_le_bytes(take(&mut fixed)?) as usize;
    if head > MAX_HEAD_BYTES {
        return None;
    }
    let names = record.part(FIXED_BYTES..head)?.copied();
    let mut names = names.as_slice();
    let mut files = BTreeMap::new();
    let mut at = head;
    // A count too large for the head runs out of names: nothing is made ahead for it.
    for _ in 0..count {
        let name_bytes = u32::from_le_bytes(take(&mut names)?) as usize;
        let size = u32::from_le_bytes(take(&mut names)?) as usize;
        if name_bytes > MAX_NAME_BYTES {
            return None;
        }
        let (name, rest) = names.split_at_checked(name_bytes)?;
        names = rest;
        let name = std::str::from_utf8(name).ok()?;
        let end = at.checked_add(size)?;
        files.insert(name.to_string(), record.part(at..end)?);
        at = end;
    }
    (names.is_empty() && at == record.size()).then_some(files)
}

/// What is to be done with the record once the world is built.
enum Outcome<P> {
    /// It is as it should be.
    Leave,
    /// It is written: the head and the files.
    Write(Vec<P>),
    /// The plants are more than is kept: it goes.
    TooLarge,
}

/// The plants of a world while it is built: those of its record, and those generated.
struct Shelf<P> {
    /// The files of the record.
    kept: BTreeMap<String, P>,
    /// Which of them the renderer read.
    read: BTreeSet<String>,
    /// The files generated at this visit.
    fresh: BTreeMap<String, P>,
    /// The bytes of the files read and generated: what the world needs.
    needed: usize,
    /// Whether what is generated is taken.
    open: bool,
}

impl<P: Piece> Shelf<P> {
    fn new(kept: BTreeMap<String, P>) -> Shelf<P> {
        Shelf {
            kept,
            read: BTreeSet::new(),
            fresh: BTreeMap::new(),
            needed: 0,
            open: true,
        }
    }

    fn load(&mut self, name: &str) -> Option<Vec<u8>> {
        let file = self.kept.get(name)?;
        if self.read.insert(name.to_string()) {
            self.needed = self.needed.saturating_add(file.size());
        }
        Some(file.copied())
    }

    fn store(&mut self, name: &str, bytes: &[u8]) {
        if !self.open || !name.starts_with(PLANT) || name.len() > MAX_NAME_BYTES {
            return;
        }
        // One read and found damaged, or generated a second time, makes place for this one.
        if let Some(before) = self.kept.remove(name)
            && self.read.remove(name)
        {
            self.needed = self.needed.saturating_sub(before.size());
        }
        if let Some(before) = self.fresh.remove(name) {
            self.needed = self.needed.saturating_sub(before.size());
        }
        self.needed = self.needed.saturating_add(bytes.len());
        if self.needed > MAX_KEPT_BYTES {
            self.drop_textures();
            if name.ends_with(TEXTURES) {
                self.needed = self.needed.saturating_sub(bytes.len());
                return;
            }
        }
        if self.needed > MAX_KEPT_BYTES {
            self.open = false;
            self.fresh.clear();
            return;
        }
        self.fresh.insert(name.to_string(), P::holding(bytes));
    }

    /// Lets go of the textures, for the plants.
    fn drop_textures(&mut self) {
        let is_texture = |name: &str| name.ends_with(TEXTURES);
        for (name, file) in &self.kept {
            if is_texture(name) && self.read.remove(name) {
                self.needed = self.needed.saturating_sub(file.size());
            }
        }
        for (name, file) in &self.fresh {
            if is_texture(name) {
                self.needed = self.needed.saturating_sub(file.size());
            }
        }
        self.kept.retain(|name, _| !is_texture(name));
        self.fresh.retain(|name, _| !is_texture(name));
    }

    /// The world is built: what becomes of its record. The shelf is empty after it.
    fn finish(&mut self) -> Outcome<P> {
        let too_large = !self.open;
        self.open = false;
        let mut files = std::mem::take(&mut self.fresh);
        let mut kept = std::mem::take(&mut self.kept);
        if too_large {
            return Outcome::TooLarge;
        }
        if files.is_empty() {
            return Outcome::Leave;
        }
        for name in &self.read {
            if let Some((name, file)) = kept.remove_entry(name) {
                files.insert(name, file);
            }
        }
        // What this visit did not ask for (a tree since cut, a cell not come to) stays while
        // there is place for all of it.
        let rest = kept
            .values()
            .map(P::size)
            .fold(self.needed, usize::saturating_add);
        if rest <= MAX_KEPT_BYTES {
            files.extend(kept);
        }
        let Some(head) = head(
            files
                .iter()
                .map(|(name, file)| (name.as_str(), file.size())),
        ) else {
            return Outcome::TooLarge;
        };
        let mut pieces = vec![P::holding(&head)];
        pieces.extend(files.into_values());
        Outcome::Write(pieces)
    }
}

/// The renderer's side of a shelf.
struct Files<P>(Rc<RefCell<Shelf<P>>>);

impl<P: Piece> FarLevelFiles for Files<P> {
    fn load(&mut self, name: &str) -> Option<Vec<u8>> {
        self.0.borrow_mut().load(name)
    }

    fn store(&mut self, name: &str, bytes: &[u8]) {
        self.0.borrow_mut().store(name, bytes);
    }

    fn writable(&self) -> bool {
        self.0.borrow().open
    }
}

/// The kept plants of a page, from before its world is built until after.
pub struct KeptPlants<S: Store> {
    store: S,
    name: String,
    shelf: Rc<RefCell<Shelf<S::Piece>>>,
}

impl<S: Store> KeptPlants<S> {
    /// Reads the record of `page` from `store`. One that cannot be read or used is as none:
    /// it is written again.
    pub async fn open(store: S, page: &str) -> KeptPlants<S> {
        let name = record_name(PLANT_GENERATOR, page);
        let record = store.read(&name).await.ok().flatten();
        let files = record.as_ref().and_then(files_of).unwrap_or_default();
        KeptPlants {
            store,
            name,
            shelf: Rc::new(RefCell::new(Shelf::new(files))),
        }
    }

    /// What the renderer reads them from and hands new ones to
    /// (`WorldRenderer::set_plant_files`).
    pub fn files(&self) -> Box<dyn FarLevelFiles>
    where
        S::Piece: 'static,
    {
        Box::new(Files(self.shelf.clone()))
    }

    /// The world is built: writes the record when plants were generated, and removes those of
    /// older generators. What the console is told of it, when anything.
    pub async fn settle(self) -> Option<String> {
        let outcome = self.shelf.borrow_mut().finish();
        // First, for the place they leave.
        for name in self.store.names().await.unwrap_or_default() {
            if is_older(&name, PLANT_GENERATOR) {
                // One that stays is tried again at the next visit.
                let _ = self.store.remove(&name).await;
            }
        }
        match outcome {
            Outcome::Leave => None,
            Outcome::Write(pieces) => self.store.write(&self.name, pieces).await.err().map(|why| {
                format!(
                    "GameCraft: the browser did not keep this world's plants ({why}); they \
                         are generated again at the next visit"
                )
            }),
            Outcome::TooLarge => {
                let _ = self.store.remove(&self.name).await;
                Some(format!(
                    "GameCraft: this world's plants are more than the {} MB a page keeps, so \
                     they are generated at every visit; fewer different plants \
                     (`entity.scatter`'s `variants`) open sooner",
                    MAX_KEPT_BYTES / (1024 * 1024)
                ))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pollster::block_on;

    impl Piece for Vec<u8> {
        fn holding(bytes: &[u8]) -> Self {
            bytes.to_vec()
        }
        fn size(&self) -> usize {
            self.len()
        }
        fn part(&self, range: Range<usize>) -> Option<Self> {
            self.get(range).map(<[u8]>::to_vec)
        }
        fn copied(&self) -> Vec<u8> {
            self.clone()
        }
    }

    /// A browser's storage in memory, which can refuse to read or to write.
    #[derive(Clone, Default)]
    struct Memory {
        records: Rc<RefCell<BTreeMap<String, Vec<u8>>>>,
        unreadable: bool,
        full: bool,
        writes: Rc<RefCell<usize>>,
    }

    impl Store for Memory {
        type Piece = Vec<u8>;
        async fn names(&self) -> Result<Vec<String>, String> {
            if self.unreadable {
                return Err("refused".into());
            }
            Ok(self.records.borrow().keys().cloned().collect())
        }
        async fn read(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
            if self.unreadable {
                return Err("refused".into());
            }
            Ok(self.records.borrow().get(name).cloned())
        }
        async fn write(&self, name: &str, pieces: Vec<Vec<u8>>) -> Result<(), String> {
            if self.full {
                return Err("QuotaExceededError".into());
            }
            *self.writes.borrow_mut() += 1;
            self.records
                .borrow_mut()
                .insert(name.into(), pieces.concat());
            Ok(())
        }
        async fn remove(&self, name: &str) -> Result<(), String> {
            self.records.borrow_mut().remove(name);
            Ok(())
        }
    }

    const PAGE: &str = "/game/|Wood";

    fn plant(n: usize) -> String {
        format!("plant_{n:016x}_1.plant")
    }

    /// One visit that asks for `wanted` as the renderer does (what is not kept is generated,
    /// `size` bytes, and handed over): how many were generated, and what the console is told.
    fn visit(store: &Memory, wanted: Range<usize>, size: usize) -> (usize, Option<String>) {
        let kept = block_on(KeptPlants::open(store.clone(), PAGE));
        let mut files = kept.files();
        let mut generated = 0;
        for n in wanted {
            let grown = vec![n as u8; size];
            match files.load(&plant(n)) {
                Some(bytes) => assert_eq!(bytes, grown),
                None => {
                    generated += 1;
                    if files.writable() {
                        files.store(&plant(n), &grown);
                    }
                }
            }
        }
        (generated, block_on(kept.settle()))
    }

    #[test]
    fn a_second_visit_reads_what_the_first_generated() {
        let store = Memory::default();
        assert_eq!(visit(&store, 0..5, 100), (5, None));
        assert_eq!(visit(&store, 0..5, 100), (0, None));
        assert_eq!(*store.writes.borrow(), 1, "nothing new, nothing written");
        // Other recipes: what is still wanted is read, the rest generated and kept with it.
        assert_eq!(visit(&store, 3..8, 100), (3, None));
        assert_eq!(visit(&store, 0..8, 100), (0, None));
        assert_eq!(*store.writes.borrow(), 2);
    }

    #[test]
    fn a_record_reads_back_and_a_damaged_one_is_no_record() {
        let store = Memory::default();
        visit(&store, 0..3, 50);
        let name = record_name(PLANT_GENERATOR, PAGE);
        let whole = store.records.borrow().get(&name).unwrap().clone();
        let files = files_of(&whole).unwrap();
        assert_eq!(files.len(), 3);
        assert_eq!(files[&plant(2)], vec![2; 50]);
        // Cut anywhere, or longer than it says.
        for cut in 0..whole.len() {
            assert!(files_of(&whole[..cut].to_vec()).is_none(), "cut at {cut}");
        }
        assert!(files_of(&[whole.as_slice(), &[0]].concat()).is_none());
        // Any bit of the head flipped: no panic, and never a file past the record.
        let head = whole.len() - 150;
        for bit in 0..head * 8 {
            let mut b = whole.clone();
            b[bit / 8] ^= 1 << (bit % 8);
            if let Some(files) = files_of(&b) {
                assert!(files.values().map(Vec::len).sum::<usize>() <= 150);
            }
        }
        // Another format or generator is not read, though its lengths are right.
        for at in [8, 12] {
            let mut b = whole.clone();
            b[at] ^= 0x40;
            assert!(files_of(&b).is_none(), "byte {at}");
        }
        // A visit that finds a damaged record generates all and writes a sound one.
        store
            .records
            .borrow_mut()
            .insert(name, whole[..whole.len() - 1].to_vec());
        assert_eq!(visit(&store, 0..3, 50), (3, None));
        assert_eq!(visit(&store, 0..3, 50), (0, None));
    }

    #[test]
    fn a_damaged_file_of_a_sound_record_is_replaced() {
        let store = Memory::default();
        visit(&store, 0..3, 50);
        let kept = block_on(KeptPlants::open(store.clone(), PAGE));
        let mut files = kept.files();
        // Read, found damaged by the renderer, and generated again.
        assert!(files.load(&plant(1)).is_some());
        files.store(&plant(1), &[9; 70]);
        assert_eq!(kept.shelf.borrow().needed, 70);
        assert_eq!(block_on(kept.settle()), None);
        let kept = block_on(KeptPlants::open(store, PAGE));
        let mut files = kept.files();
        assert_eq!(files.load(&plant(1)), Some(vec![9; 70]));
        assert_eq!(files.load(&plant(0)), Some(vec![0; 50]));
    }

    #[test]
    fn more_than_the_cap_is_not_kept_and_said_once() {
        let store = Memory::default();
        let third = MAX_KEPT_BYTES / 3;
        assert_eq!(visit(&store, 0..3, third), (3, None));
        assert_eq!(store.records.borrow().len(), 1);
        // One more than fits: the two that are read and the one generated are the world's.
        let (generated, told) = visit(&store, 0..4, third);
        assert_eq!(generated, 1);
        assert!(told.unwrap().contains("64 MB"));
        assert!(store.records.borrow().is_empty(), "nothing is kept");
        // Files no plant asks for any more make place.
        assert_eq!(visit(&store, 0..3, third), (3, None));
        assert_eq!(visit(&store, 2..5, third), (2, None));
        assert_eq!(visit(&store, 2..5, third), (0, None));
        assert_eq!(visit(&store, 0..1, third), (1, None), "0 went");
    }

    #[test]
    fn textures_give_way_to_the_plants() {
        let store = Memory::default();
        let textures = "plant_00000000000000aa_textures.plant";
        let third = MAX_KEPT_BYTES / 3;
        let visit = |plants: Range<usize>| {
            let kept = block_on(KeptPlants::open(store.clone(), PAGE));
            let mut files = kept.files();
            let found = files.load(textures).is_some();
            if !found {
                files.store(textures, &vec![7; third]);
            }
            for n in plants {
                if files.load(&plant(n)).is_none() {
                    files.store(&plant(n), &vec![1; third]);
                }
            }
            assert_eq!(block_on(kept.settle()), None);
            found
        };
        // Two plants and the textures have place.
        assert!(!visit(0..2));
        assert!(visit(0..2));
        // A third plant takes that of the textures, read as they were; the plants stay.
        assert!(visit(0..3));
        assert!(!visit(0..3), "the textures went");
        let kept = block_on(KeptPlants::open(store.clone(), PAGE));
        assert!((0..3).all(|n| kept.files().load(&plant(n)).is_some()));
    }

    #[test]
    fn storage_that_refuses_costs_nothing_but_the_generating() {
        // It cannot be read.
        let store = Memory {
            unreadable: true,
            ..Memory::default()
        };
        assert_eq!(visit(&store, 0..3, 50), (3, None));
        // It is full: said, and generated again.
        let store = Memory {
            full: true,
            ..Memory::default()
        };
        for _ in 0..2 {
            let (generated, told) = visit(&store, 0..3, 50);
            assert_eq!(generated, 3);
            assert!(told.unwrap().contains("QuotaExceededError"));
        }
    }

    #[test]
    fn records_of_older_generators_go_and_others_stay() {
        let store = Memory::default();
        let newer = record_name(PLANT_GENERATOR + 1, PAGE);
        let names = [
            record_name(PLANT_GENERATOR - 1, PAGE),
            record_name(PLANT_GENERATOR - 1, "/another/|Wood"),
            newer.clone(),
            "not one of ours".to_string(),
        ];
        for name in names {
            store.records.borrow_mut().insert(name, vec![1]);
        }
        assert_eq!(visit(&store, 0..1, 10), (1, None));
        let left: Vec<String> = store.records.borrow().keys().cloned().collect();
        assert_eq!(
            left,
            [
                record_name(PLANT_GENERATOR, PAGE),
                newer,
                "not one of ours".to_string()
            ]
        );
    }

    #[test]
    fn merged_far_levels_are_not_kept_and_nothing_is_taken_after_the_build() {
        let store = Memory::default();
        let kept = block_on(KeptPlants::open(store.clone(), PAGE));
        let mut files = kept.files();
        files.store("cell_0_0.bin", &[1; 10]);
        assert_eq!(block_on(kept.settle()), None);
        assert!(store.records.borrow().is_empty());
        assert!(!files.writable());
        files.store(&plant(1), &[1; 10]);
        assert!(files.load(&plant(1)).is_none());
    }
}
