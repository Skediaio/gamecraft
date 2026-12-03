//! Where the items of a world are, derived from the `container` slots (`docs/design/inventory.md`).
//!
//! The slots of the containers are the one source of truth for placement. This index is what
//! follows from them: which entities carry inventory components, what each container lists, and
//! the container each listed item sits in. The entity store keeps it in step on every insert,
//! removal and change ([`crate::EntityMut`]), shares it between copies of the world, and a world
//! without inventory components has an empty one, so it costs nothing there.

use crate::{Entity, EntityId};
use std::collections::{BTreeMap, BTreeSet};

/// The index of the inventory of a world.
#[derive(Clone, Debug, Default)]
pub(crate) struct Placement {
    /// The entities with an `item`, a `magazine` or a `container` component.
    pub(crate) inventory: BTreeSet<EntityId>,
    /// Each container and the items its slots list, in slot order then index.
    pub(crate) listed: BTreeMap<EntityId, Vec<EntityId>>,
    /// Each listed item and the container that lists it (the first one, in a document that
    /// lists it twice: validation refuses such a document).
    pub(crate) stowed: BTreeMap<EntityId, EntityId>,
    /// Each character with transfers under way and the items of them, in queue order.
    pub(crate) pending: BTreeMap<EntityId, Vec<EntityId>>,
    /// Each item a transfer is under way for and the character doing it.
    pub(crate) moving: BTreeMap<EntityId, EntityId>,
}

impl Placement {
    /// Whether `e` carries a component the index is about: an inventory component, or
    /// transfers under way.
    pub(crate) fn bears(e: &Entity) -> bool {
        e.item().is_some()
            || e.magazine().is_some()
            || e.container().is_some()
            || e.character().is_some_and(|c| !c.transfers.is_empty())
    }

    /// Takes what the index knew of entity `id` out.
    pub(crate) fn forget(&mut self, id: EntityId) {
        self.inventory.remove(&id);
        if let Some(items) = self.listed.remove(&id) {
            for item in items {
                if self.stowed.get(&item) == Some(&id) {
                    self.stowed.remove(&item);
                }
            }
        }
        if let Some(items) = self.pending.remove(&id) {
            for item in items {
                if self.moving.get(&item) == Some(&id) {
                    self.moving.remove(&item);
                }
            }
        }
    }

    /// Enters what `e`, stored under `id`, carries.
    pub(crate) fn learn(&mut self, id: EntityId, e: &Entity) {
        if !Placement::bears(e) {
            return;
        }
        self.inventory.insert(id);
        if let Some(container) = e.container() {
            let items: Vec<EntityId> = container.items().collect();
            for &item in &items {
                self.stowed.entry(item).or_insert(id);
            }
            self.listed.insert(id, items);
        }
        if let Some(character) = e.character()
            && !character.transfers.is_empty()
        {
            let items: Vec<EntityId> = character.transfers.iter().map(|t| t.item).collect();
            for &item in &items {
                self.moving.entry(item).or_insert(id);
            }
            self.pending.insert(id, items);
        }
    }

    /// Brings the index up to date for entity `id`, which now is `e` (or is gone).
    pub(crate) fn refresh(&mut self, id: EntityId, e: Option<&Entity>) {
        self.forget(id);
        if let Some(e) = e {
            self.learn(id, e);
        }
    }
}
