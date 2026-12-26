//! The entities of a world, by id, shared between copies of the world.
//!
//! A persistent radix tree keyed by the id's bits, 32 ways per level, in the style of the
//! persistent vectors of Bagwell's "Ideal Hash Trees" (2001) and Okasaki's "Purely
//! Functional Data Structures" (1998): nodes sit behind `Arc`s, so a copy of the map is one
//! reference count and a change copies only the nodes on the path to the changed id
//! (O(log n)). A command works on a copy of the world and the session keeps earlier copies as
//! undo steps; with this map neither costs time or memory in proportion to the number of
//! entities. Comparing two maps skips every subtree they share, and [`EntityMap::changes`]
//! lists the ids where one map differs from another, which is what checking a changed world
//! needs (`World::validate_change`).
//!
//! The map holds no empty nodes (a removal prunes them), so two maps with the same entries
//! have the same shape up to their height, which only grows.
//!
//! Beside the entities the map keeps who bears which name (`names.rs`), with the root it was
//! read from: a look-up by name ([`EntityMap::named`]) brings it up to date from what differs
//! between that root and the map as it is, as [`EntityMap::changes`] lists it, so it costs
//! what changed since the last look-up and no walk; copies of a map share it. Nothing tells it of a change, so nothing
//! can forget to: an entity changed through any door is one whose node is no longer shared
//! with that root.

use crate::names::{self, NameIndex};
use crate::placement::Placement;
use crate::{Changes, Entity, EntityId};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// Bits of the id per level.
const BITS: u32 = 5;
/// Children of a node.
const WIDTH: usize = 1 << BITS;
/// The bits of one level.
const MASK: u64 = (1 << BITS) - 1;
/// Most branch levels above the leaves: 13 levels of 5 bits cover all 64 bits of an id.
const MAX_BRANCH_LEVELS: u32 = 12;

thread_local! {
    /// Walks over a store's entries on this thread.
    static ENTITY_WALKS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Entries two stores' diffs looked at on this thread ([`EntityMap::changes`]).
    static ENTITY_DIFFS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// The walks of this thread by the place that asked for them ([`entity_walk_places`]).
    static WALK_PLACES: std::cell::RefCell<BTreeMap<(&'static str, u32), u64>> =
        const { std::cell::RefCell::new(BTreeMap::new()) };
}

/// One walk more, asked for at `place`.
fn walked(place: &'static std::panic::Location<'static>) {
    ENTITY_WALKS.with(|walks| walks.set(walks.get().saturating_add(1)));
    WALK_PLACES.with(|places| {
        // Nothing here asks again while the table is held; were it so, the walk is counted
        // above and only its place is not.
        if let Ok(mut places) = places.try_borrow_mut() {
            let count = places.entry((place.file(), place.line())).or_default();
            *count = count.saturating_add(1);
        }
    });
}

/// The walks over all the entities of a world on this thread since it started
/// ([`entity_walks`]), by the place in the source that asked for each (`file:line`, of the
/// call to `World::entities` or to what walks inside this crate): which code looked at every
/// entity, for a test that asserts a frame or a command looks at none and names the ones that
/// did. Two readings are compared with [`entity_walk_places_since`]. It never affects a world
/// and is not part of any state.
pub fn entity_walk_places() -> BTreeMap<String, u64> {
    WALK_PLACES.with(|places| {
        places.try_borrow().map_or_else(
            |_| BTreeMap::new(),
            |places| {
                places
                    .iter()
                    .map(|((file, line), count)| (format!("{file}:{line}"), *count))
                    .collect()
            },
        )
    })
}

/// The walks since `before` was read ([`entity_walk_places`]), by place: the places that
/// walked in between, each with how often.
pub fn entity_walk_places_since(before: &BTreeMap<String, u64>) -> BTreeMap<String, u64> {
    entity_walk_places()
        .into_iter()
        .filter_map(|(place, count)| {
            let more = count.saturating_sub(before.get(&place).copied().unwrap_or(0));
            (more > 0).then_some((place, more))
        })
        .collect()
}

/// How many entries the diffs between two entity stores of a world looked at on this thread
/// since it started (`World::changes_since`: every entry it reports, and every pair
/// of entries it compares that are not the same one, counts once): a measure for tests that
/// assert a change is found in work in proportion to what changed and not to the number of
/// entities (AGENTS.md rule 18). It never affects a world and is not part of any state.
pub fn entity_diffs() -> u64 {
    ENTITY_DIFFS.with(std::cell::Cell::get)
}

/// Counts `n` entries a diff looked at.
fn counted(n: u64) {
    ENTITY_DIFFS.with(|diffs| diffs.set(diffs.get().saturating_add(n)));
}

/// How many times the entities of a world were walked on this thread since it started
/// (`World::entities`, validation, serialisation: every visit of all
/// entries counts once, and a visit of a world without an entity is none): a measure for tests that assert a frame or a tick costs work in
/// proportion to what changed or moved and not to the number of entities (AGENTS.md rule 18).
/// It never affects a world and is not part of any state.
pub fn entity_walks() -> u64 {
    ENTITY_WALKS.with(std::cell::Cell::get)
}

#[derive(Clone)]
enum Node {
    /// Level 1 and up: the nodes one level down.
    Branch([Option<Arc<Node>>; WIDTH]),
    /// Level 0: the entities.
    Leaf([Option<Arc<Entity>>; WIDTH]),
}

impl Node {
    fn empty(level: u32) -> Node {
        if level == 0 {
            Node::Leaf(std::array::from_fn(|_| None))
        } else {
            Node::Branch(std::array::from_fn(|_| None))
        }
    }

    fn is_empty(&self) -> bool {
        match self {
            Node::Branch(children) => children
                .iter()
                .all(|c| c.as_ref().is_none_or(|n| n.is_empty())),
            Node::Leaf(items) => items.iter().all(Option::is_none),
        }
    }
}

/// The slot of `key` in a node at `level`.
fn slot(key: u64, level: u32) -> usize {
    ((key >> (BITS * level)) & MASK) as usize
}

/// The lowest key below slot `index` of a node at `level` whose own lowest key is `base`.
fn key_of(base: u64, index: usize, level: u32) -> u64 {
    base | ((index as u64) << (BITS * level))
}

/// The entities of a world by id, in id order; cheap to copy (see the module).
#[derive(Clone, Default)]
pub(crate) struct EntityMap {
    root: Option<Arc<Node>>,
    /// Branch levels above the leaves: the map holds keys below `32^(levels + 1)`.
    levels: u32,
    len: usize,
    /// Where the items are, derived from the containers' slots and shared between copies
    /// like the nodes (`placement.rs`). Not part of what two maps compare.
    pub(crate) placement: Arc<Placement>,
    /// Who bears which name, as of the last look-up by name. Not part of what two maps
    /// compare.
    names: NameCache,
}

/// Who bears which name in the map with the root `root` of `levels` levels.
#[derive(Clone)]
struct Named {
    root: Option<Arc<Node>>,
    levels: u32,
    index: NameIndex,
}

/// The names of a map as of the last look-up by name, behind a lock so that a look-up,
/// which only reads the map, can bring them up to date. The copies of a map share them: a
/// world is copied for every command and every tick's scripts, and each copy's look-up
/// starts from where the last one of any of them ended, at the cost of what differs between
/// the two.
#[derive(Clone, Default)]
struct NameCache(Arc<Mutex<Option<Named>>>);

/// The entity under `key` below `root`, a root of `levels` levels.
fn get_in(root: Option<&Arc<Node>>, levels: u32, key: u64) -> Option<&Entity> {
    if key.checked_shr(BITS * (levels + 1)).unwrap_or(0) != 0 {
        return None;
    }
    find_in(root.map(|node| &**node), levels, key)
}

impl EntityMap {
    /// The entities whose name is `key` when it is compared as names are ([`names::key`]:
    /// `key` is such a key, and not blank), in id order. The first look-up of a map walks
    /// over it once; a later one, of this map or of any copy of it, looks at the entities
    /// that are not the very ones of the map last looked up (and walks again only when the
    /// two cannot be compared node by node: the other is the taller). `None` when the names
    /// cannot be read (a look-up panicked while it held them): the caller walks.
    #[track_caller]
    pub(crate) fn named(&self, key: &str) -> Option<Vec<EntityId>> {
        let mut cache = self.names.0.lock().ok()?;
        let mut named = cache.take().unwrap_or(Named {
            root: None,
            levels: 0,
            index: NameIndex::default(),
        });
        let same_root = match (&named.root, &self.root) {
            (Some(then), Some(now)) => Arc::ptr_eq(then, now),
            (None, None) => true,
            _ => false,
        };
        if !same_root || named.levels != self.levels {
            let mut changes = Changes::default();
            let listed = named.root.is_some()
                && lift(
                    self.root.as_ref(),
                    self.levels,
                    named.root.as_ref(),
                    named.levels,
                    &mut changes,
                );
            if listed {
                let before = |id: EntityId| get_in(named.root.as_ref(), named.levels, id.0);
                for id in changes.removed {
                    if let Some(was) = before(id) {
                        named.index.remove(&was.name, id);
                    }
                }
                for id in changes.changed {
                    let (was, now) = (before(id), self.get(id));
                    if was.map(|e| &e.name) == now.map(|e| &e.name) {
                        continue;
                    }
                    if let Some(was) = was {
                        named.index.remove(&was.name, id);
                    }
                    if let Some(now) = now {
                        named.index.add(&now.name, id);
                    }
                }
            } else {
                named.index = NameIndex::default();
                for (id, entity) in self.iter() {
                    named.index.add(&entity.name, id);
                }
            }
            named.root.clone_from(&self.root);
            named.levels = self.levels;
        }
        // The ids whose name hashes as the key does; the names themselves decide.
        let found = named
            .index
            .candidates(key)
            .into_iter()
            .filter(|id| self.get(*id).is_some_and(|e| names::key(&e.name) == key))
            .collect();
        *cache = Some(named);
        Some(found)
    }

    /// How many entities the map holds.
    pub(crate) fn len(&self) -> usize {
        self.len
    }

    /// Whether `key` fits below the root as it is.
    fn fits(&self, key: u64) -> bool {
        key.checked_shr(BITS * (self.levels + 1)).unwrap_or(0) == 0
    }

    /// The entity stored under `key`.
    pub(crate) fn get(&self, key: EntityId) -> Option<&Entity> {
        let key = key.0;
        if !self.fits(key) {
            return None;
        }
        find_in(self.root.as_deref(), self.levels, key)
    }

    /// Whether an entity is stored under `key`.
    pub(crate) fn contains_key(&self, key: EntityId) -> bool {
        self.get(key).is_some()
    }

    /// The highest key, when the map is not empty.
    pub(crate) fn last_key(&self) -> Option<EntityId> {
        let mut node = self.root.as_deref()?;
        let mut level = self.levels;
        let mut key = 0u64;
        loop {
            match node {
                Node::Branch(children) => {
                    let last = children.iter().rposition(Option::is_some)?;
                    key = key_of(key, last, level);
                    node = children.get(last)?.as_deref()?;
                    level = level.checked_sub(1)?;
                }
                Node::Leaf(items) => {
                    let last = items.iter().rposition(Option::is_some)?;
                    return Some(EntityId(key_of(key, last, 0)));
                }
            }
        }
    }

    /// The entity stored under `key`, to change; copies the nodes on its path that are shared.
    ///
    /// The index of the inventory is not told what the change makes of the entity: whoever
    /// changes the inventory components of an entity brings it up to date afterwards
    /// ([`EntityMap::refresh_placement`], and the session does it for every command).
    pub(crate) fn get_mut(&mut self, key: EntityId) -> Option<&mut Entity> {
        // Copy nothing for a key that is not there.
        self.get(key)?;
        get_mut_in(self.root.as_mut()?, key.0, self.levels)
    }

    /// Brings the index of the inventory up to date for entity `id`, as it is now.
    pub(crate) fn refresh_placement(&mut self, id: EntityId) {
        let fits = self.fits(id.0);
        let Self {
            root,
            levels,
            placement,
            ..
        } = self;
        let entity = fits
            .then(|| find_in(root.as_deref(), *levels, id.0))
            .flatten();
        if entity.is_some_and(Placement::bears) || placement.inventory.contains(&id) {
            Arc::make_mut(placement).refresh(id, entity);
        }
    }

    /// Makes the index of the inventory again from every entity.
    pub(crate) fn rebuild_placement(&mut self) {
        let mut placement = Placement::default();
        for (id, entity) in self.iter_uncounted() {
            placement.learn(id, entity);
        }
        self.placement = Arc::new(placement);
    }

    /// Stores `entity` under `key`; true when it replaced one.
    pub(crate) fn insert(&mut self, id: EntityId, entity: Entity) -> bool {
        if Placement::bears(&entity) || self.placement.inventory.contains(&id) {
            Arc::make_mut(&mut self.placement).refresh(id, Some(&entity));
        }
        let key = id.0;
        while !self.fits(key) && self.levels < MAX_BRANCH_LEVELS {
            if let Some(root) = self.root.take() {
                let mut children: [Option<Arc<Node>>; WIDTH] = std::array::from_fn(|_| None);
                if let Some(first) = children.first_mut() {
                    *first = Some(root);
                }
                self.root = Some(Arc::new(Node::Branch(children)));
            }
            self.levels += 1;
        }
        let replaced = insert_in(&mut self.root, key, self.levels, Arc::new(entity));
        if !replaced {
            self.len = self.len.saturating_add(1);
        }
        replaced
    }

    /// Removes the entity stored under `key` and returns it.
    pub(crate) fn remove(&mut self, key: EntityId) -> Option<Entity> {
        // Copy nothing for a key that is not there.
        self.get(key)?;
        if self.placement.inventory.contains(&key) {
            Arc::make_mut(&mut self.placement).forget(key);
        }
        let removed = remove_in(&mut self.root, key.0, self.levels)?;
        self.len = self.len.saturating_sub(1);
        Some(Arc::try_unwrap(removed).unwrap_or_else(|shared| (*shared).clone()))
    }

    /// Every entry, in key order.
    #[track_caller]
    pub(crate) fn iter(&self) -> Iter<'_> {
        // A store without an entry has nothing to walk over: a command that checks its
        // value on an empty world of its own costs no walk.
        if self.len > 0 {
            walked(std::panic::Location::caller());
        }
        self.iter_uncounted()
    }

    /// Every entity, in key order.
    #[track_caller]
    pub(crate) fn values(&self) -> impl Iterator<Item = &Entity> {
        self.iter().map(|(_, e)| e)
    }

    /// Every entry, in key order, not counted as a walk: for reading the whole map while a
    /// world is made from a document, where nothing is compared with an earlier state.
    pub(crate) fn iter_uncounted(&self) -> Iter<'_> {
        let mut stack = Vec::new();
        if let Some(root) = self.root.as_deref() {
            stack.push((root, 0, 0, self.levels));
        }
        Iter {
            stack,
            remaining: Some(self.len),
        }
    }

    /// Where this map differs from `before`: the keys whose entity is new or not the very
    /// same as in `before` (a shared entity is the same; an equal copy counts as changed) and
    /// the keys of `before` that are gone, both in key order. `None` when the two cannot be
    /// compared node by node (`before` is the taller, which a map made from it by these
    /// functions never is); the caller then looks at every entry.
    pub(crate) fn changes(&self, before: &EntityMap) -> Option<Changes> {
        let mut changes = Changes::default();
        lift(
            self.root.as_ref(),
            self.levels,
            before.root.as_ref(),
            before.levels,
            &mut changes,
        )
        .then_some(changes)
    }

    /// How many nodes of this map are not shared with `other` (a measure of what a change
    /// copied).
    #[cfg(test)]
    pub(crate) fn unshared_nodes(&self, other: &EntityMap) -> usize {
        fn collect(node: &Arc<Node>, out: &mut Vec<*const Node>) {
            out.push(Arc::as_ptr(node));
            if let Node::Branch(children) = &**node {
                for c in children.iter().flatten() {
                    collect(c, out);
                }
            }
        }
        let (mut mine, mut theirs) = (Vec::new(), Vec::new());
        if let Some(r) = &self.root {
            collect(r, &mut mine);
        }
        if let Some(r) = &other.root {
            collect(r, &mut theirs);
        }
        let theirs: std::collections::BTreeSet<*const Node> = theirs.into_iter().collect();
        mine.iter().filter(|p| !theirs.contains(p)).count()
    }
}

/// Every key below `node` (a node at `level` whose lowest key is `base`), in key order. Each
/// is an entry the diff reports ([`entity_diffs`]).
fn keys(node: &Arc<Node>, level: u32, base: u64) -> Vec<EntityId> {
    let keys: Vec<EntityId> = Iter {
        stack: vec![(&**node, 0, base, level)],
        remaining: None,
    }
    .map(|(k, _)| k)
    .collect();
    counted(keys.len() as u64);
    keys
}

/// The entity under `key` below `root` (a node at `levels`).
fn find_in(root: Option<&Node>, levels: u32, key: u64) -> Option<&Entity> {
    let mut node = root?;
    let mut level = levels;
    loop {
        match node {
            Node::Branch(children) => {
                node = children.get(slot(key, level))?.as_deref()?;
                level = level.checked_sub(1)?;
            }
            Node::Leaf(items) => return items.get(slot(key, 0))?.as_deref(),
        }
    }
}

fn get_mut_in(node: &mut Arc<Node>, key: u64, level: u32) -> Option<&mut Entity> {
    match Arc::make_mut(node) {
        Node::Branch(children) => {
            let child = children.get_mut(slot(key, level))?.as_mut()?;
            get_mut_in(child, key, level.checked_sub(1)?)
        }
        Node::Leaf(items) => items.get_mut(slot(key, 0))?.as_mut().map(Arc::make_mut),
    }
}

/// Stores `entity` under `key` below `node` (a node at `level`, made when missing); true when
/// it replaced an entity.
fn insert_in(node: &mut Option<Arc<Node>>, key: u64, level: u32, entity: Arc<Entity>) -> bool {
    let node = Arc::make_mut(node.get_or_insert_with(|| Arc::new(Node::empty(level))));
    match node {
        Node::Branch(children) => {
            match (children.get_mut(slot(key, level)), level.checked_sub(1)) {
                (Some(child), Some(below)) => insert_in(child, key, below, entity),
                // Unreachable for a map built by these functions: a branch sits above level 0.
                _ => false,
            }
        }
        Node::Leaf(items) => match items.get_mut(slot(key, 0)) {
            Some(item) => item.replace(entity).is_some(),
            None => false,
        },
    }
}

/// Removes the entity under `key` below `node` (at `level`) and drops nodes left empty.
fn remove_in(node: &mut Option<Arc<Node>>, key: u64, level: u32) -> Option<Arc<Entity>> {
    let inner = Arc::make_mut(node.as_mut()?);
    let removed = match inner {
        Node::Branch(children) => {
            let child = children.get_mut(slot(key, level))?;
            remove_in(child, key, level.checked_sub(1)?)
        }
        Node::Leaf(items) => items.get_mut(slot(key, 0))?.take(),
    };
    if inner.is_empty_shallow() {
        *node = None;
    }
    removed
}

impl Node {
    /// No child at all (children are never empty themselves).
    fn is_empty_shallow(&self) -> bool {
        match self {
            Node::Branch(children) => children.iter().all(Option::is_none),
            Node::Leaf(items) => items.iter().all(Option::is_none),
        }
    }
}

/// [`diff`] of a root `now` at `now_level` and a root `before` at `before_level`: the
/// lowest slots of the taller `now` hold what `before` holds, the other slots only new keys.
/// False when `before` is the taller or the shapes do not match.
fn lift(
    now: Option<&Arc<Node>>,
    now_level: u32,
    before: Option<&Arc<Node>>,
    before_level: u32,
    out: &mut Changes,
) -> bool {
    if now_level == before_level {
        return diff(now, before, now_level, 0, out);
    }
    let Some(below) = now_level
        .checked_sub(1)
        .filter(|_| now_level > before_level)
    else {
        return false;
    };
    let Some(node) = now else {
        if let Some(b) = before {
            out.removed.extend(keys(b, before_level, 0));
        }
        return true;
    };
    let Node::Branch(children) = &**node else {
        return false;
    };
    // Slot 0 holds the lower keys, so it comes first in key order.
    if !lift(
        children.first().and_then(Option::as_ref),
        below,
        before,
        before_level,
        out,
    ) {
        return false;
    }
    for (i, child) in children.iter().enumerate().skip(1) {
        if let Some(child) = child {
            out.changed
                .extend(keys(child, below, key_of(0, i, now_level)));
        }
    }
    true
}

/// Collects into `out` where `now` differs from `before`, both at `level` with lowest key
/// `base`; false when their shapes do not match.
fn diff(
    now: Option<&Arc<Node>>,
    before: Option<&Arc<Node>>,
    level: u32,
    base: u64,
    out: &mut Changes,
) -> bool {
    match (now, before) {
        (None, None) => true,
        (Some(a), Some(b)) if Arc::ptr_eq(a, b) => true,
        (None, Some(b)) => {
            out.removed.extend(keys(b, level, base));
            true
        }
        (Some(a), None) => {
            out.changed.extend(keys(a, level, base));
            true
        }
        (Some(a), Some(b)) => match (&**a, &**b) {
            (Node::Branch(x), Node::Branch(y)) => {
                let Some(below) = level.checked_sub(1) else {
                    return false;
                };
                x.iter().zip(y.iter()).enumerate().all(|(i, (c, d))| {
                    diff(c.as_ref(), d.as_ref(), below, key_of(base, i, level), out)
                })
            }
            (Node::Leaf(x), Node::Leaf(y)) => {
                for (i, (c, d)) in x.iter().zip(y.iter()).enumerate() {
                    match (c, d) {
                        (Some(e), Some(f)) if Arc::ptr_eq(e, f) => {}
                        (Some(_), _) => {
                            counted(1);
                            out.changed.push(EntityId(key_of(base, i, 0)));
                        }
                        (None, Some(_)) => {
                            counted(1);
                            out.removed.push(EntityId(key_of(base, i, 0)));
                        }
                        (None, None) => {}
                    }
                }
                true
            }
            _ => false,
        },
    }
}

/// Whether the subtrees `a` and `b` (at the same level) hold the same entries.
fn same(a: Option<&Arc<Node>>, b: Option<&Arc<Node>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) if Arc::ptr_eq(x, y) => true,
        (Some(x), None) | (None, Some(x)) => x.is_empty(),
        (Some(x), Some(y)) => match (&**x, &**y) {
            (Node::Branch(p), Node::Branch(q)) => p
                .iter()
                .zip(q.iter())
                .all(|(c, d)| same(c.as_ref(), d.as_ref())),
            (Node::Leaf(p), Node::Leaf(q)) => p.iter().zip(q.iter()).all(|(c, d)| match (c, d) {
                (None, None) => true,
                (Some(e), Some(f)) => Arc::ptr_eq(e, f) || **e == **f,
                _ => false,
            }),
            _ => false,
        },
    }
}

impl PartialEq for EntityMap {
    /// The same entries: compares only the subtrees the two maps do not share.
    fn eq(&self, other: &EntityMap) -> bool {
        if self.len != other.len {
            return false;
        }
        // Bring the taller root down to the other's height: what lies outside its first
        // slot must be empty.
        let (mut tall, mut tall_levels, short, short_levels) = if self.levels >= other.levels {
            (
                self.root.as_ref(),
                self.levels,
                other.root.as_ref(),
                other.levels,
            )
        } else {
            (
                other.root.as_ref(),
                other.levels,
                self.root.as_ref(),
                self.levels,
            )
        };
        while tall_levels > short_levels {
            let Some(node) = tall else {
                break;
            };
            let Node::Branch(children) = &**node else {
                return false;
            };
            if children
                .iter()
                .skip(1)
                .any(|c| c.as_ref().is_some_and(|n| !n.is_empty()))
            {
                return false;
            }
            tall = children.first().and_then(Option::as_ref);
            tall_levels -= 1;
        }
        same(tall, short)
    }
}

impl std::fmt::Debug for EntityMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl FromIterator<(EntityId, Entity)> for EntityMap {
    fn from_iter<I: IntoIterator<Item = (EntityId, Entity)>>(entries: I) -> EntityMap {
        let mut map = EntityMap::default();
        for (key, entity) in entries {
            map.insert(key, entity);
        }
        map
    }
}

/// The entries of an [`EntityMap`] in key order.
pub(crate) struct Iter<'a> {
    /// The nodes being walked: node, next slot, lowest key, level.
    stack: Vec<(&'a Node, usize, u64, u32)>,
    /// Entries still to come, when known.
    remaining: Option<usize>,
}

impl<'a> Iterator for Iter<'a> {
    type Item = (EntityId, &'a Entity);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let (node, next, base, level) = self.stack.last_mut()?;
            let index = *next;
            if index >= WIDTH {
                self.stack.pop();
                continue;
            }
            *next += 1;
            let (node, base, level) = (*node, *base, *level);
            match node {
                Node::Branch(children) => {
                    if let (Some(Some(child)), Some(below)) =
                        (children.get(index), level.checked_sub(1))
                    {
                        self.stack
                            .push((&**child, 0, key_of(base, index, level), below));
                    }
                }
                Node::Leaf(items) => {
                    if let Some(Some(entity)) = items.get(index) {
                        self.remaining = self.remaining.map(|n| n.saturating_sub(1));
                        return Some((EntityId(key_of(base, index, 0)), &**entity));
                    }
                }
            }
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        match self.remaining {
            Some(n) => (n, Some(n)),
            None => (0, None),
        }
    }
}
