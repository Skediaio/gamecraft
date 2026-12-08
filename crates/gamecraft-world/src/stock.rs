//! Endless stock (`docs/design/inventory.md`, *Endless stock*): a container whose stock does
//! not run out.
//!
//! Taking an item out of a slot of a container whose `stock` is `endless` does not move it: a
//! copy of the item and of everything it holds lands where the item was going, every entity
//! under a fresh id, and the original stays in its slot, so the container's contents and their
//! order are stable. Every move into a slot goes through [`World::move_into`] (a character's
//! transfer when it lands, the game master's move, a reload's magazine) and every move onto
//! the ground takes [`World::take_out`] first. A copy is refused before anything changes: it
//! is at most [`STOCK_COPY_MAX_ENTITIES`] entities, and the world must have room and ids for
//! them. The item itself decides nothing: the container whose slot lists it does, so a box
//! inside an endless crate is endless only if it says so.

use crate::inventory::Stock;
use crate::limits::{MAX_ENTITIES, MAX_HIERARCHY_DEPTH};
use crate::stowage::{Inside, Reason, StowError};
use crate::transfer::refuse;
use crate::{Component, Entity, EntityId, World};
use std::collections::{BTreeMap, BTreeSet};

/// The most entities one copy out of a container with endless stock has: the item, what it
/// holds at any depth and what belongs to each of them, all counted.
pub const STOCK_COPY_MAX_ENTITIES: usize = 256;

/// Red before green: whether a take out of endless stock copies. False in the commit that
/// adds the tests, so they fail there; the next commit makes it true.
const COPY_ON_TAKE: bool = false;

/// What lands when an item is taken out of where it is ([`World::take_out`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    /// The item itself: its stock is limited, or it was on the ground.
    Itself(EntityId),
    /// A copy of the item, under a fresh id: the container it was in has endless stock, and
    /// the original stays.
    Copy(EntityId),
}

impl Taken {
    /// The entity that lands.
    pub fn id(self) -> EntityId {
        match self {
            Taken::Itself(id) | Taken::Copy(id) => id,
        }
    }

    /// Whether a copy lands.
    pub fn is_copy(self) -> bool {
        matches!(self, Taken::Copy(_))
    }
}

/// What a move into a slot landed ([`World::move_into`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Landed {
    /// The entity that landed: the item, a new entity for `units` of a stack, a copy out of
    /// endless stock.
    pub item: EntityId,
    /// Where it is now.
    pub inside: Inside,
    /// The item that was copied, for a copy out of endless stock; `None` otherwise.
    pub copy_of: Option<EntityId>,
}

impl World {
    /// Whether `item` sits in a slot of a container whose stock is endless, so that taking
    /// it out lands a copy ([`World::take_out`]) and the item stays where it is.
    pub fn is_endless_stock(&self, item: EntityId) -> bool {
        self.container_of(item)
            .and_then(|container| self.entity(container))
            .and_then(Entity::container)
            .is_some_and(|c| COPY_ON_TAKE && c.stock == Stock::Endless)
    }

    /// Whether a copy of `item` may be made now ([`World::take_out`]): it is at most
    /// [`STOCK_COPY_MAX_ENTITIES`] entities, and the world has room and ids for them. Checked
    /// when a transfer is planned, so that the refusal comes at once; nothing to check for an
    /// item that is not taken out of endless stock.
    pub fn check_stock_copy(&self, item: EntityId) -> Result<(), StowError> {
        if !self.is_endless_stock(item) {
            return Ok(());
        }
        let tree = self.stock_tree(item)?;
        self.check_room_for(&tree)
    }

    /// How many entities a copy of `item` out of endless stock is (`World::stock_tree`):
    /// the item, what it holds at any depth and what belongs to each of them.
    pub fn stock_copy_size(&self, item: EntityId) -> Result<usize, StowError> {
        self.stock_tree(item).map(|tree| tree.len())
    }

    /// The item, or `units` of it, as it is taken out of where it is ([`Taken`]): the item
    /// itself, or, out of a slot of a container with endless stock, a copy of it with `units`
    /// units and of everything it holds and what belongs to each of them, each under the next
    /// free id (`World::copy_stock`); the original stays as it was, with all its units.
    /// Checked first; nothing changes when it is refused. The caller puts what lands where it
    /// goes: a copy is in no slot and lies where the original does until then.
    pub fn take_out(&mut self, item: EntityId, units: u32) -> Result<Taken, StowError> {
        self.check_units(item, units)?;
        if !self.is_endless_stock(item) {
            return Ok(Taken::Itself(item));
        }
        self.copy_stock(item, units).map(Taken::Copy)
    }

    /// Moves `units` of `item` (its whole count, or less) into slot `slot` of `container`, out
    /// of where it is, as every move into a slot does: the item itself under the rules of
    /// [`World::stow`]; `units` of a stack as a new entity ([`World::split_stack`]); and out
    /// of a slot of a container with endless stock a copy with `units` units, while the item
    /// stays where it was with all its units. A copy is checked with the item's numbers as the
    /// copy has them, the original going on counting in its slot. Checked first; nothing
    /// changes when it is refused.
    pub fn move_into(
        &mut self,
        item: EntityId,
        units: u32,
        container: EntityId,
        slot: &str,
    ) -> Result<Landed, StowError> {
        let count = self.check_units(item, units)?;
        if !self.is_endless_stock(item) {
            let (moved, inside) = if units >= count {
                (item, self.stow(item, container, slot)?)
            } else {
                self.split_stack(item, units, container, slot)?
            };
            return Ok(Landed {
                item: moved,
                inside,
                copy_of: None,
            });
        }
        self.check_stow_of(item, None, container, slot, units)?;
        let copy = self.copy_stock(item, units)?;
        // Checked just now, and nothing of the container changed since: the slot is there.
        let inside = self.list(copy, container, slot)?;
        Ok(Landed {
            item: copy,
            inside,
            copy_of: Some(item),
        })
    }

    /// Whether `units` is a count of item `item` (1 to its `count`), which then is given.
    fn check_units(&self, item: EntityId, units: u32) -> Result<u32, StowError> {
        let count = self.item_count(item)?;
        if units == 0 || units > count {
            return Err(StowError::Bad(format!(
                "`count` is {units}; item {item} is a stack of {count}: it must be from 1 to \
                 {count}"
            )));
        }
        Ok(count)
    }

    /// How many units item `item` is; an item that is gone is missed and one without an
    /// `item` component cannot be moved.
    fn item_count(&self, item: EntityId) -> Result<u32, StowError> {
        let Some(entity) = self.entity(item) else {
            return Err(refuse(Reason::Missing, format!("item {item} is gone")));
        };
        let Some(part) = entity.item() else {
            return Err(StowError::Bad(format!(
                "entity {item} ({}) has no `item` component, so it cannot be taken out of a \
                 slot nor put in one",
                entity.prefab.as_deref().unwrap_or("no prefab")
            )));
        };
        Ok(part.count)
    }

    /// `item` as an error names it: its id, its prefab and its tags.
    fn named(&self, item: EntityId) -> String {
        self.entity(item)
            .map_or_else(|| format!("item {item}"), |e| Self::describe_item(item, e))
    }

    /// The entities a copy of `item` is, in the order they get their ids: `item` first, then
    /// its children in id order with everything under each, then what it holds, in slot order
    /// and by index, with everything under each. An entity met twice (a loop in a bad
    /// document, or one held and belonging to the tree both) is refused, and so is a tree of
    /// more than [`STOCK_COPY_MAX_ENTITIES`] entities; the error names the item.
    fn stock_tree(&self, item: EntityId) -> Result<Vec<EntityId>, StowError> {
        // What is held, from the slots: no walk of the world.
        let mut tree: Vec<EntityId> = Vec::new();
        self.held_below(item, item, &mut tree)?;
        // What belongs to each of them: children by parent, a walk of the world per level of
        // them (one, and none found, where nothing in a slot has a child).
        let mut own: BTreeMap<EntityId, Vec<EntityId>> = BTreeMap::new();
        let mut level: BTreeSet<EntityId> = tree.iter().copied().collect();
        for _ in 0..MAX_HIERARCHY_DEPTH {
            if level.is_empty() {
                break;
            }
            let mut found: Vec<(EntityId, EntityId)> = Vec::new();
            for entity in self.entities.values() {
                if let Some(parent) = entity.parent
                    && level.contains(&parent)
                {
                    found.push((parent, entity.id));
                }
            }
            let before = tree.len();
            for (parent, child) in found {
                own.entry(parent).or_default().push(child);
                self.held_below(item, child, &mut tree)?;
            }
            level = tree.get(before..).unwrap_or(&[]).iter().copied().collect();
        }
        let mut order: Vec<EntityId> = Vec::new();
        self.stock_order(item, &own, &mut order);
        if order.len() != tree.len() {
            return Err(StowError::Bad(format!(
                "a copy of {} would be {} entities where the tree has {}: nothing is copied",
                self.named(item),
                order.len(),
                tree.len()
            )));
        }
        Ok(order)
    }

    /// `id` and what it holds, in slot order and by index, each with everything under it,
    /// pushed onto `tree` (`World::stock_tree`); `top` is the item named by a refusal.
    /// Recursion is bounded by the tree: every level enters one entity more, and the tree is
    /// at most [`STOCK_COPY_MAX_ENTITIES`] entities.
    fn held_below(
        &self,
        top: EntityId,
        id: EntityId,
        tree: &mut Vec<EntityId>,
    ) -> Result<(), StowError> {
        if tree.contains(&id) {
            return Err(refuse(
                Reason::Cycle,
                format!(
                    "{} is inside what it holds or belongs to, or is held twice; a copy of it \
                     would not end",
                    self.named(id)
                ),
            ));
        }
        let Some(entity) = self.entity(id) else {
            return Err(refuse(Reason::Missing, format!("item {id} is gone")));
        };
        tree.push(id);
        if tree.len() > STOCK_COPY_MAX_ENTITIES {
            return Err(refuse(
                Reason::TooLarge,
                format!(
                    "{} holds more than {STOCK_COPY_MAX_ENTITIES} entities with what it holds \
                     and what belongs to them; a copy out of a container with endless stock \
                     is at most {STOCK_COPY_MAX_ENTITIES} entities",
                    self.named(top)
                ),
            ));
        }
        if let Some(container) = entity.container() {
            for held in container.items() {
                self.held_below(top, held, tree)?;
            }
        }
        Ok(())
    }

    /// `id`, then its children (`own`, in id order) with everything under each, then what it
    /// holds with everything under each, pushed onto `order`: the ids of a copy in their
    /// order. Every entity is there once, as [`World::stock_tree`] refused one met twice.
    fn stock_order(
        &self,
        id: EntityId,
        own: &BTreeMap<EntityId, Vec<EntityId>>,
        order: &mut Vec<EntityId>,
    ) {
        order.push(id);
        if let Some(children) = own.get(&id) {
            for child in children {
                self.stock_order(*child, own, order);
            }
        }
        if let Some(container) = self.entity(id).and_then(Entity::container) {
            for held in container.items() {
                self.stock_order(held, own, order);
            }
        }
    }

    /// Whether the world can hold a copy of `tree` more: room under [`MAX_ENTITIES`] and ids
    /// to hand out.
    fn check_room_for(&self, tree: &[EntityId]) -> Result<(), StowError> {
        if self.entities.len().saturating_add(tree.len()) > MAX_ENTITIES {
            return Err(StowError::Bad(format!(
                "the world holds {} entities, and a copy of {} more is over the most there \
                 can be, {MAX_ENTITIES}",
                self.entities.len(),
                tree.len()
            )));
        }
        let more = u64::try_from(tree.len()).unwrap_or(u64::MAX);
        if self.next_entity_id.0.checked_add(more).is_none() {
            return Err(StowError::Bad(
                "the entity ids are used up; no copy can be made".to_owned(),
            ));
        }
        Ok(())
    }

    /// A copy of `item` with `units` units (its whole count, or less) and of everything it
    /// holds and what belongs to each of them, each under the next free id in the order of
    /// [`World::stock_tree`]; the copy of `item` is given. The copies' components are the
    /// originals', except that the slots of a copy list the copies of what it held; a copy
    /// belongs to the copy of what its original belonged to when that is copied too, and to
    /// nothing else (then it is no prefab child either). Checked first; nothing changes when
    /// it is refused.
    fn copy_stock(&mut self, item: EntityId, units: u32) -> Result<EntityId, StowError> {
        let tree = self.stock_tree(item)?;
        self.check_room_for(&tree)?;
        let ids: Vec<EntityId> = {
            let mut next = self.next_entity_id.0;
            let mut ids = Vec::with_capacity(tree.len());
            for _ in &tree {
                ids.push(EntityId(next));
                next = next
                    .checked_add(1)
                    .ok_or_else(|| StowError::Bad("the entity ids are used up".to_owned()))?;
            }
            ids
        };
        let fresh: BTreeMap<EntityId, EntityId> =
            tree.iter().copied().zip(ids.iter().copied()).collect();
        // The entities as they are now, before anything is inserted.
        let mut originals: Vec<Entity> = Vec::with_capacity(tree.len());
        for id in &tree {
            let Some(entity) = self.entity(*id) else {
                return Err(refuse(Reason::Missing, format!("item {id} is gone")));
            };
            originals.push(entity.clone());
        }
        let mut copies: Vec<(EntityId, Entity)> = Vec::with_capacity(originals.len());
        for (at, original) in originals.iter().enumerate() {
            let Some(id) = ids.get(at).copied() else {
                return Err(StowError::Bad(format!(
                    "a copy of {} lost its id; nothing is copied",
                    self.named(item)
                )));
            };
            let mut copy = original.clone();
            copy.id = id;
            copy.parent = original.parent.and_then(|above| fresh.get(&above).copied());
            if copy.parent.is_none() {
                copy.prefab_child = None;
            }
            for component in &mut copy.components {
                if let Component::Container(container) = component {
                    for slot in &mut container.slots {
                        for listed in &mut slot.items {
                            let was = *listed;
                            *listed = fresh.get(&was).copied().ok_or_else(|| {
                                refuse(
                                    Reason::Missing,
                                    format!("item {was}, which {} holds, is gone", self.named(id)),
                                )
                            })?;
                        }
                    }
                }
            }
            if at == 0
                && let Some(part) = copy.item_mut()
                && units < part.count
            {
                part.count = units;
            }
            copy.validate().map_err(|e| StowError::Bad(e.to_string()))?;
            copies.push((id, copy));
        }
        for (id, copy) in copies {
            self.entities.insert(id, copy);
        }
        self.next_entity_id = EntityId(
            self.next_entity_id
                .0
                .saturating_add(u64::try_from(tree.len()).unwrap_or(u64::MAX)),
        );
        ids.first()
            .copied()
            .ok_or_else(|| StowError::Bad("a copy of nothing was asked".to_owned()))
    }
}
