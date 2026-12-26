//! Which entities bear a name, for [`crate::World::find`] to look one up without walking
//! over every entity.
//!
//! A name is looked up as it is compared: without the spaces around it and without regard
//! to case ([`key`]). The index holds, for each entity with a name, the hash of that key
//! and the id, in 256 buckets by the hash, each sorted: a look-up reads one bucket and
//! takes the ids whose hash is the key's, and the caller reads those entities' names, so a
//! hash two names share costs a look and never a wrong answer. No name is kept twice: the
//! entities hold them.
//!
//! The buckets sit behind `Arc`s, as the store's nodes do: a copy of the index is one
//! reference count, and a change copies the list of buckets and the one bucket it touches.
//! The entity store keeps the index beside the entities it was made from and brings it up
//! to date from what differs since (`store.rs`), so nothing has to tell it of a change.

use crate::EntityId;
use std::sync::Arc;

/// Buckets of the index.
const BUCKETS: usize = 256;

/// What a name is compared by: without the spaces around it, in lower case.
pub(crate) fn key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// The FNV-1a hash of `key`'s bytes (Fowler, Noll and Vo): the same on every platform and
/// in every run, as nothing here may follow a hasher seeded by the process.
fn hash(key: &str) -> u64 {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;
    key.bytes().fold(OFFSET, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(PRIME)
    })
}

/// One bucket: the hash of a name's key and the entity that bears the name, sorted.
type Bucket = Vec<(u64, EntityId)>;

/// The bucket of a hash.
fn bucket_of(hash: u64) -> usize {
    (hash % BUCKETS as u64) as usize
}

/// The entities that bear a name, by the hash of its key. An entity whose name is blank is
/// not in it.
#[derive(Clone, Debug, Default)]
pub(crate) struct NameIndex {
    /// Empty until the first name is entered, then [`BUCKETS`] buckets, each sorted.
    buckets: Arc<Vec<Arc<Bucket>>>,
}

impl NameIndex {
    /// The bucket of `hash`, to change, and the place of `(hash, id)` in it or where it
    /// belongs.
    fn place(&mut self, hash: u64, id: EntityId) -> Option<(&mut Bucket, Result<usize, usize>)> {
        let buckets = Arc::make_mut(&mut self.buckets);
        if buckets.is_empty() {
            buckets.resize_with(BUCKETS, Arc::default);
        }
        let bucket = Arc::make_mut(buckets.get_mut(bucket_of(hash))?);
        let at = bucket.binary_search(&(hash, id));
        Some((bucket, at))
    }

    /// Enters entity `id` under `name`; nothing for a blank name.
    pub(crate) fn add(&mut self, name: &str, id: EntityId) {
        let key = key(name);
        if key.is_empty() {
            return;
        }
        let hash = hash(&key);
        if let Some((bucket, Err(at))) = self.place(hash, id) {
            bucket.insert(at, (hash, id));
        }
    }

    /// Takes entity `id` out from under `name`; nothing when it is not there.
    pub(crate) fn remove(&mut self, name: &str, id: EntityId) {
        let key = key(name);
        if key.is_empty() || self.buckets.is_empty() {
            return;
        }
        let hash = hash(&key);
        if let Some((bucket, Ok(at))) = self.place(hash, id) {
            bucket.remove(at);
        }
    }

    /// The entities entered under a name whose key hashes as `key` does, in id order: those
    /// named so, and any whose name shares the hash.
    pub(crate) fn candidates(&self, key: &str) -> Vec<EntityId> {
        let hash = hash(key);
        let Some(bucket) = self.buckets.get(bucket_of(hash)) else {
            return Vec::new();
        };
        let from = bucket.partition_point(|(h, _)| *h < hash);
        bucket
            .iter()
            .skip(from)
            .take_while(|(h, _)| *h == hash)
            .map(|(_, id)| *id)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_entered_found_and_taken_out_by_their_key() {
        let mut index = NameIndex::default();
        assert!(index.candidates("crate").is_empty());
        index.add("  Crate ", EntityId(7));
        index.add("crate", EntityId(3));
        index.add("CRATE", EntityId(3));
        index.add("   ", EntityId(9));
        index.add("Barrel", EntityId(4));
        assert_eq!(index.candidates("crate"), vec![EntityId(3), EntityId(7)]);
        assert_eq!(index.candidates("barrel"), vec![EntityId(4)]);
        assert!(
            index.candidates("").is_empty(),
            "a blank name is not entered"
        );
        // A copy shares the buckets; a change to one leaves the other as it was.
        let copy = index.clone();
        index.remove("Crate", EntityId(3));
        index.remove("Crate", EntityId(99));
        index.remove("Nothing", EntityId(3));
        assert_eq!(index.candidates("crate"), vec![EntityId(7)]);
        assert_eq!(copy.candidates("crate"), vec![EntityId(3), EntityId(7)]);
        assert_eq!(
            Arc::as_ptr(&index.buckets[bucket_of(hash("barrel"))]),
            Arc::as_ptr(&copy.buckets[bucket_of(hash("barrel"))]),
            "the bucket that did not change is shared"
        );
    }

    #[test]
    fn the_hash_is_the_published_fnv_1a() {
        // The test vectors of the reference implementation.
        assert_eq!(hash(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(hash("a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(hash("foobar"), 0x8594_4171_f739_67e8);
    }
}
