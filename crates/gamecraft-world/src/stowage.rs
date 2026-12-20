//! Putting items in slots and taking them out (`docs/design/inventory.md`): where an item is,
//! what it weighs with its contents, whether a slot takes it, and the moves that keep every
//! invariant: an item is in one place at a time, capacity holds in all three measures, a
//! container never ends up inside itself, and the chain from a root container is at most
//! [`NESTING_MAX`] containers deep. Pure functions of the world: no session, no clock.

use crate::inventory::{NESTING_MAX, Slot};
use crate::{Entity, EntityId, World};
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fmt;

/// Where an item is: the container it is in, the index of its slot in that container and its
/// own index in the slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inside {
    /// The container.
    pub container: EntityId,
    /// The index of the slot in the container's `slots`.
    pub slot: usize,
    /// The index of the item in the slot's `items`.
    pub index: usize,
}

/// Why a slot refused an item (the first word of the error).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// The item's tags do not match the slot's accept rule.
    NotAccepted,
    /// The slot is full in units.
    FullCount,
    /// The slot is full in litres.
    FullVolume,
    /// The slot is full in kilograms.
    FullMass,
    /// The container is the item or lies inside it.
    Cycle,
    /// The nesting would be deeper than [`NESTING_MAX`] containers.
    TooDeep,
    /// The item or its container is farther from the character's eye than it reaches.
    OutOfReach,
    /// The container is not another's to take from or put into (its `lootable`, or a worn
    /// slot without `lootable_slot`).
    NotLootable,
    /// The character is down and acts on nothing.
    Down,
    /// The character has as many transfers under way as the queue holds.
    Busy,
    /// The item has a transfer under way already.
    Moving,
    /// The item is no longer where the transfer found it, or is gone.
    Missing,
    /// The item is held by a joint in the physics world (a lantern on a rope), so it cannot
    /// be taken out of the world into a slot.
    Attached,
    /// A copy of the item out of a container with endless stock would be more entities than
    /// one copy may be (`crate::STOCK_COPY_MAX_ENTITIES`).
    TooLarge,
}

impl Reason {
    /// The name as the error says it.
    pub fn name(self) -> &'static str {
        match self {
            Reason::NotAccepted => "not_accepted",
            Reason::FullCount => "full_count",
            Reason::FullVolume => "full_volume",
            Reason::FullMass => "full_mass",
            Reason::Cycle => "cycle",
            Reason::TooDeep => "too_deep",
            Reason::OutOfReach => "out_of_reach",
            Reason::NotLootable => "not_lootable",
            Reason::Down => "down",
            Reason::Busy => "busy",
            Reason::Moving => "moving",
            Reason::Missing => "missing",
            Reason::Attached => "attached",
            Reason::TooLarge => "too_large",
        }
    }
}

/// A refusal: one reason first, then the item, the slot and the rule, in one sentence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    /// Why.
    pub reason: Reason,
    /// The sentence: `<reason>: item 4113 (...) does not match slot well of 4021 (...): ...`.
    pub message: String,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// Why a put or a move did not happen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StowError {
    /// A rule of the inventory refused it.
    Refused(Refusal),
    /// The request itself is wrong (no such slot, not an item, ...), as a sentence.
    Bad(String),
}

impl fmt::Display for StowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StowError::Refused(r) => r.fmt(f),
            StowError::Bad(m) => f.write_str(m),
        }
    }
}

impl From<Refusal> for StowError {
    fn from(r: Refusal) -> StowError {
        StowError::Refused(r)
    }
}

/// What the sums of a mass found wrong with the ammunition catalog, each ammunition once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MassNotes {
    /// Ammunition the catalog does not have (or no catalog was handed over): its rounds count 0.
    pub unknown_ammo: BTreeSet<String>,
    /// Ammunition whose card has no `cartridge_mass_kg`: its rounds count 0.
    pub unweighed_ammo: BTreeSet<String>,
}

/// What a slot holds now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SlotUse {
    /// Units: a stack counts its `count`.
    pub count: u64,
    /// Litres: the items' own volumes times their counts (not recursive).
    pub volume_l: f64,
    /// Kilograms: the items' carried masses, contents included.
    pub mass_kg: f64,
}

/// The most levels the sums and the walks below go, however deep a document claims to be.
const WALK_CAP: usize = NESTING_MAX + 4;

fn label(e: &Entity) -> &str {
    e.prefab.as_deref().unwrap_or(if e.name.is_empty() {
        "no prefab"
    } else {
        e.name.as_str()
    })
}

fn tags_of(e: &Entity) -> String {
    match e.item() {
        Some(item) if !item.tags.is_empty() => format!("tags {}", item.tags.join(", ")),
        _ => "no tags".to_owned(),
    }
}

impl World {
    /// Whether item `id` sits in a slot of a container, so that it has no place in the world:
    /// it is not drawn, not hit by rays or projectiles and not found by spatial queries.
    pub fn is_stowed(&self, id: EntityId) -> bool {
        self.entities.placement.stowed.contains_key(&id)
    }

    /// The container whose slot lists item `id`.
    pub fn container_of(&self, id: EntityId) -> Option<EntityId> {
        self.entities.placement.stowed.get(&id).copied()
    }

    /// Where item `id` is, derived from the slots of the container that lists it; `None` for
    /// an entity that is in no slot.
    pub fn inside(&self, id: EntityId) -> Option<Inside> {
        let container = self.container_of(id)?;
        let component = self.entity(container)?.container()?;
        component.slots.iter().enumerate().find_map(|(slot, s)| {
            s.items.iter().position(|i| *i == id).map(|index| Inside {
                container,
                slot,
                index,
            })
        })
    }

    /// The weapon item in the hands of the character `id`: the item in the `held` weapon slot
    /// of its container, when it has a launcher (`docs/design/inventory.md`, *Weapons*).
    /// `None` for a character whose launcher is its own component or one of its `weapons`, for
    /// empty hands, and for anything else. The same rule the simulation's launcher follows.
    pub fn held_weapon_of(&self, id: EntityId) -> Option<EntityId> {
        let entity = self.entity(id)?;
        entity.character()?;
        let container = entity.container().filter(|c| c.has_weapon_slots())?;
        let item = *container.slot(container.held.as_deref()?)?.items.first()?;
        self.entity(item)?.launcher()?;
        Some(item)
    }

    /// The magazine item in the well of the fed weapon `weapon` (`Entity::is_fed`): `None` for
    /// an empty well, a weapon that is not fed or an entity that is gone.
    pub fn well_magazine_of(&self, weapon: EntityId) -> Option<&Entity> {
        let entity = self.entity(weapon).filter(|e| e.is_fed())?;
        let well = *entity.container()?.slot("well")?.items.first()?;
        self.entity(well).filter(|m| m.magazine().is_some())
    }

    /// Every item in a slot, in id order.
    pub fn stowed_ids(&self) -> Vec<EntityId> {
        self.entities.placement.stowed.keys().copied().collect()
    }

    /// The entities with an `item`, a `magazine` or a `container` component, in id order: what
    /// a walk over the inventory takes instead of walking the world.
    pub fn inventory_ids(&self) -> impl Iterator<Item = EntityId> + '_ {
        self.entities.placement.inventory.iter().copied()
    }

    /// The world as a picture sees it: without the items that sit in slots (they have no place
    /// in the world). The world itself, borrowed, when no item does.
    pub fn without_stowed(&self) -> Cow<'_, World> {
        let stowed = &self.entities.placement.stowed;
        if stowed.is_empty() {
            return Cow::Borrowed(self);
        }
        let mut view = self.clone();
        let ids: Vec<EntityId> = stowed.keys().copied().collect();
        for id in ids {
            view.entities.remove(id);
        }
        Cow::Owned(view)
    }

    /// The mass of ammunition `ammo` per round, kilograms; 0, noted, when the catalog does not
    /// say.
    fn cartridge_mass_kg(&self, ammo: &str, notes: &mut MassNotes) -> f64 {
        match self.ammo(ammo) {
            None => {
                notes.unknown_ammo.insert(ammo.to_owned());
                0.0
            }
            Some(card) => match card.cartridge_mass_kg {
                Some(kg) => kg,
                None => {
                    notes.unweighed_ammo.insert(ammo.to_owned());
                    0.0
                }
            },
        }
    }

    /// What entity `id` carries: its own item mass times its count, then its magazine's
    /// rounds in firing order, then everything in its slots, summed in slot order and then by
    /// index (`f64`, in that order, so the sum is the same on every machine). A character, a
    /// crate or anything with a container but no `item` has no mass of its own. 0 for an
    /// entity that does not exist.
    pub fn carried_mass_kg(&self, id: EntityId, notes: &mut MassNotes) -> f64 {
        self.mass_below(id, notes, 0)
    }

    fn mass_below(&self, id: EntityId, notes: &mut MassNotes, depth: usize) -> f64 {
        let Some(e) = self.entity(id) else {
            return 0.0;
        };
        let mut total = 0.0;
        if let Some(item) = e.item() {
            total = item.mass_kg * f64::from(item.count);
        }
        if let Some(magazine) = e.magazine() {
            for run in magazine.effective_rounds() {
                total += f64::from(run.n) * self.cartridge_mass_kg(&run.ammo, notes);
            }
        }
        // What is mounted on the entity's model weighs too, each attachment what its `mass_kg`
        // says (`Model::carried_mass_kg`): a suppressor on a rifle. Added only when there is
        // any, so a world without such a mass counts as it did, to the bit.
        if let Some(model) = e.model() {
            let mounted = model.carried_mass_kg();
            if mounted != 0.0 {
                total += mounted;
            }
        }
        // A load of soil weighs what it says, or what its soil's density makes it
        // (`crate::load`); added only when there is one.
        if let Some(load) = e.load() {
            let density = self.soil(&load.soil).map_or(0.0, |soil| soil.density_kg_m3);
            total += load.weighs_kg(density);
        }
        if depth < WALK_CAP
            && let Some(container) = e.container()
        {
            for item in container.items() {
                total += self.mass_below(item, notes, depth + 1);
            }
        }
        total
    }

    /// What slot `slot` of `container` holds now, without `skip` (an item about to move).
    pub fn slot_use(&self, slot: &Slot, skip: Option<EntityId>, notes: &mut MassNotes) -> SlotUse {
        let mut used = SlotUse::default();
        for &id in &slot.items {
            if Some(id) == skip {
                continue;
            }
            let Some(item) = self.entity(id).and_then(Entity::item) else {
                continue;
            };
            used.count = used.count.saturating_add(u64::from(item.count));
            used.volume_l += item.volume_l * f64::from(item.count);
            used.mass_kg += self.carried_mass_kg(id, notes);
        }
        used
    }

    /// How many containers deep `container` is: 1 for one that is in no slot, one more than
    /// the container it is in otherwise. `None` when the chain loops or is longer than the
    /// walks go.
    pub fn container_depth(&self, container: EntityId) -> Option<usize> {
        let mut depth = 1;
        let mut at = container;
        for _ in 0..WALK_CAP {
            match self.container_of(at) {
                None => return Some(depth),
                Some(above) => {
                    depth += 1;
                    at = above;
                }
            }
        }
        None
    }

    /// How many containers the subtree of `item` adds below it: 0 for something that is no
    /// container, 1 for a container holding no container, and so on.
    pub fn container_height(&self, item: EntityId) -> usize {
        self.height_below(item, 0)
    }

    fn height_below(&self, item: EntityId, depth: usize) -> usize {
        let Some(container) = self.entity(item).and_then(Entity::container) else {
            return 0;
        };
        if depth >= WALK_CAP {
            return WALK_CAP;
        }
        1 + container
            .items()
            .map(|i| self.height_below(i, depth + 1))
            .max()
            .unwrap_or(0)
    }

    /// Whether `container` is `item` or lies inside it (inside one of its slots, at any depth).
    pub fn lies_within(&self, container: EntityId, item: EntityId) -> bool {
        let mut at = container;
        for _ in 0..=WALK_CAP {
            if at == item {
                return true;
            }
            match self.container_of(at) {
                Some(above) => at = above,
                None => return false,
            }
        }
        true
    }

    pub(crate) fn describe_item(id: EntityId, e: &Entity) -> String {
        format!("item {id} ({}, {})", label(e), tags_of(e))
    }

    fn describe_slot(&self, slot: &str, container: EntityId) -> String {
        let name = self.entity(container).map_or("?", label);
        format!("slot {slot} of {container} ({name})")
    }

    /// Whether `units` units of `item` may go into slot `slot` of `container`, as if the item
    /// were first taken out of where it is now. The rules in order: no cycle, no nesting beyond
    /// [`NESTING_MAX`], the accept rule, then the capacity in count, volume and mass.
    pub fn check_stow(
        &self,
        item: EntityId,
        container: EntityId,
        slot: &str,
        units: u32,
    ) -> Result<(), StowError> {
        // The item itself is about to leave its slot: what it holds there goes free.
        self.check_stow_of(item, Some(item), container, slot, units)
    }

    /// [`World::check_stow`] for `units` of `item` going into slot `slot` of `container`
    /// while `stays` stays where it is in that slot and goes on counting (`None`: nothing
    /// does). Checked with the item's own numbers, as a copy of it is checked too: the copy
    /// out of a container with endless stock leaves its original where it was (`stock.rs`).
    pub(crate) fn check_stow_of(
        &self,
        item: EntityId,
        stays: Option<EntityId>,
        container: EntityId,
        slot: &str,
        units: u32,
    ) -> Result<(), StowError> {
        let Some(item_entity) = self.entity(item) else {
            return Err(StowError::Bad(format!("no entity has the id {item}")));
        };
        let Some(item_component) = item_entity.item() else {
            return Err(StowError::Bad(format!(
                "entity {item} ({}) has no `item` component, so it cannot be put in a slot",
                label(item_entity)
            )));
        };
        let Some(holder) = self.entity(container) else {
            return Err(StowError::Bad(format!("no entity has the id {container}")));
        };
        let Some(component) = holder.container() else {
            return Err(StowError::Bad(format!(
                "entity {container} ({}) has no `container` component, so it has no slots",
                label(holder)
            )));
        };
        let Some(target) = component.slot(slot) else {
            let names: Vec<&str> = component.slots.iter().map(|s| s.name.as_str()).collect();
            let hint = nearest_name(slot, &names)
                .map(|n| format!("; the nearest is \"{n}\""))
                .unwrap_or_default();
            return Err(StowError::Bad(format!(
                "entity {container} ({}) has no slot named {slot:?}; its slots are {}{hint}",
                label(holder),
                if names.is_empty() {
                    "none".to_owned()
                } else {
                    names.join(", ")
                }
            )));
        };
        let described = Self::describe_item(item, item_entity);
        let where_to = self.describe_slot(slot, container);
        let refuse = |reason: Reason, text: String| {
            StowError::Refused(Refusal {
                reason,
                message: format!("{}: {described} {text}", reason.name()),
            })
        };
        if self.lies_within(container, item) {
            return Err(refuse(
                Reason::Cycle,
                format!(
                    "cannot go into {where_to}: that container is the item itself or lies \
                     inside it"
                ),
            ));
        }
        let depth = self.container_depth(container).unwrap_or(WALK_CAP);
        let below = self.container_height(item);
        if depth + below > NESTING_MAX {
            return Err(refuse(
                Reason::TooDeep,
                format!(
                    "cannot go into {where_to}: the nesting would be {} containers deep, at \
                     most {NESTING_MAX}",
                    depth + below
                ),
            ));
        }
        if !target.accepts.accepts(&item_component.tags) {
            return Err(refuse(
                Reason::NotAccepted,
                format!("does not match {where_to}: {}", target.accepts.describe()),
            ));
        }
        let mut notes = MassNotes::default();
        let used = self.slot_use(target, stays, &mut notes);
        let adds = u64::from(units);
        if let Some(max) = target.max_count
            && used.count.saturating_add(adds) > u64::from(max)
        {
            return Err(refuse(
                Reason::FullCount,
                format!(
                    "does not fit {where_to}: it holds {} of at most {max} and the item adds \
                     {adds}",
                    used.count
                ),
            ));
        }
        let volume = item_component.volume_l * f64::from(units);
        if let Some(max) = target.max_volume_l
            && used.volume_l + volume > max + VOLUME_TOLERANCE
        {
            return Err(refuse(
                Reason::FullVolume,
                format!(
                    "does not fit {where_to}: it holds {} l of at most {max} l and the item \
                     needs {volume} l",
                    used.volume_l
                ),
            ));
        }
        let whole = self.carried_mass_kg(item, &mut notes);
        let mass = if units >= item_component.count {
            whole
        } else {
            whole / f64::from(item_component.count) * f64::from(units)
        };
        if let Some(max) = target.max_mass_kg
            && used.mass_kg + mass > max + MASS_TOLERANCE
        {
            return Err(refuse(
                Reason::FullMass,
                format!(
                    "does not fit {where_to}: it holds {} kg of at most {max} kg and the item \
                     weighs {mass} kg",
                    used.mass_kg
                ),
            ));
        }
        Ok(())
    }

    /// Takes item `id` out of the slot that lists it; true when it was in one.
    pub fn unstow(&mut self, id: EntityId) -> bool {
        let Some(container) = self.container_of(id) else {
            return false;
        };
        let Some(component) = self.entity_mut(container).and_then(Entity::container_mut) else {
            return false;
        };
        for slot in &mut component.slots {
            slot.items.retain(|i| *i != id);
        }
        self.entities.refresh_placement(container);
        true
    }

    /// Puts item `item` (all its units) at the end of slot `slot` of `container`, out of the
    /// slot it was in. Checked first ([`World::check_stow`]); nothing changes when it is
    /// refused. An item that was in the world keeps its position, which means nothing while
    /// it is in a slot.
    pub fn stow(
        &mut self,
        item: EntityId,
        container: EntityId,
        slot: &str,
    ) -> Result<Inside, StowError> {
        let units = self
            .entity(item)
            .and_then(Entity::item)
            .map_or(1, |i| i.count);
        self.check_stow(item, container, slot, units)?;
        self.unstow(item);
        // An item that goes into a slot is carried from now on: it is no rigid body any
        // longer, however it came to be one (a drop in flight, picked out of the air). Its
        // entity keeps the pose it had.
        if let Some(entity) = self.entity_mut(item)
            && entity.body().is_some()
        {
            entity.remove_component("body");
        }
        self.list(item, container, slot)
    }

    /// Lists `item` at the end of `slot` of `container`, which the caller has checked.
    pub(crate) fn list(
        &mut self,
        item: EntityId,
        container: EntityId,
        slot: &str,
    ) -> Result<Inside, StowError> {
        let bad = || StowError::Bad(format!("entity {container} has no slot named {slot:?}"));
        let component = self
            .entity_mut(container)
            .and_then(Entity::container_mut)
            .ok_or_else(bad)?;
        let at = component
            .slots
            .iter()
            .position(|s| s.name == slot)
            .ok_or_else(bad)?;
        let target = component.slots.get_mut(at).ok_or_else(bad)?;
        target.items.push(item);
        let index = target.items.len() - 1;
        self.entities.refresh_placement(container);
        Ok(Inside {
            container,
            slot: at,
            index,
        })
    }

    /// Splits `units` units off the stack `item` into a new entity put into `slot` of
    /// `container`: the new entity is a copy of the item with `count` = `units`, the item keeps
    /// the rest. `units` must be from 1 to one less than the item's count. Checked first;
    /// nothing changes when it is refused. Returns the new entity and where it is.
    pub fn split_stack(
        &mut self,
        item: EntityId,
        units: u32,
        container: EntityId,
        slot: &str,
    ) -> Result<(EntityId, Inside), StowError> {
        let Some(original) = self.entity(item) else {
            return Err(StowError::Bad(format!("no entity has the id {item}")));
        };
        let Some(count) = original.item().map(|i| i.count) else {
            return Err(StowError::Bad(format!(
                "entity {item} has no `item` component"
            )));
        };
        if units == 0 || units >= count {
            return Err(StowError::Bad(format!(
                "cannot split {units} units off item {item}, which is a stack of {count}: \
                 give a count from 1 to {}",
                count.saturating_sub(1)
            )));
        }
        self.check_stow(item, container, slot, units)?;
        if self.entities.len() >= crate::limits::MAX_ENTITIES {
            return Err(StowError::Bad(format!(
                "the world holds {} entities, the most there can be",
                self.entities.len()
            )));
        }
        let id = self.next_entity_id;
        let next =
            id.0.checked_add(1)
                .ok_or_else(|| StowError::Bad("the entity ids are used up".to_owned()))?;
        let mut copy = original.clone();
        copy.id = id;
        copy.parent = None;
        copy.prefab_child = None;
        if let Some(item_part) = copy.item_mut() {
            item_part.count = units;
        }
        self.entities.insert(id, copy);
        self.next_entity_id = EntityId(next);
        if let Some(item_part) = self.entity_mut(item).and_then(Entity::item_mut) {
            item_part.count = count - units;
        }
        let inside = self.list(id, container, slot)?;
        Ok((id, inside))
    }

    /// The name of the slot `inside` names (the index of it in its container's slots), or
    /// `None` when the container or the slot is gone.
    pub fn slot_name(&self, inside: Inside) -> Option<String> {
        self.entity(inside.container)
            .and_then(Entity::container)
            .and_then(|c| c.slots.get(inside.slot))
            .map(|s| s.name.clone())
    }

    /// Where a split of the stack `item` lands: the slot it is in, and that slot's name
    /// (2026-12-08). `inventory.move` with `count` and without `to` takes `units` units off a
    /// stack into a new item beside it, in its own slot, for the game master's hand and for a
    /// character alike. The slot must hold the stack as a whole: a split leaves what the slot
    /// holds, in units, volume and mass, as it was, so the stack is checked as if it left and
    /// came back whole ([`World::check_stow`]). An item on the ground, one that is a single
    /// unit, `units` that are the whole stack and a stack out of endless stock (a copy would
    /// land and grow the stock) are refused, naming `count` and the nearest valid value.
    /// Nothing changes.
    pub fn split_in_place(
        &self,
        item: EntityId,
        units: u32,
    ) -> Result<(EntityId, String), StowError> {
        let Some(entity) = self.entity(item) else {
            return Err(crate::transfer::refuse(
                Reason::Missing,
                format!("item {item} is gone"),
            ));
        };
        let named = label(entity);
        let Some(part) = entity.item() else {
            return Err(StowError::Bad(format!(
                "entity {item} ({named}) has no `item` component, so there is nothing to split \
                 (give `to` to move it into a slot)"
            )));
        };
        let count = part.count;
        let Some(inside) = self.inside(item) else {
            return Err(StowError::Bad(format!(
                "item {item} ({named}) is on the ground; a split takes units off a stack in a \
                 slot (give `to` to move part of a stack from the ground)"
            )));
        };
        let Some(slot) = self.slot_name(inside) else {
            return Err(crate::transfer::refuse(
                Reason::Missing,
                format!("the slot of item {item} ({named}) is gone"),
            ));
        };
        if count < 2 {
            return Err(StowError::Bad(format!(
                "`count` is {units}; item {item} ({named}) is one unit, not a stack: there is \
                 nothing to split (give `to` to move it)"
            )));
        }
        if units >= count {
            return Err(StowError::Bad(format!(
                "`count` is {units}; item {item} ({named}) is a stack of {count}: without `to` \
                 a split takes 1 to {} units off it (give `to` to move the whole stack)",
                count - 1
            )));
        }
        if self.is_endless_stock(item) {
            return Err(StowError::Bad(format!(
                "item {item} ({named}) comes out of a container with endless stock: a split \
                 would land a copy beside it and grow the stock (give `to` to take units out)"
            )));
        }
        self.check_stow(item, inside.container, &slot, count)?;
        Ok((inside.container, slot))
    }

    /// Every entity inside `id`, at any depth (the contents of its slots, theirs, ...), in the
    /// order found, at most the walks' depth.
    pub fn contents(&self, id: EntityId) -> Vec<EntityId> {
        let mut out: Vec<EntityId> = Vec::new();
        let mut level = vec![id];
        for _ in 0..WALK_CAP {
            let mut next = Vec::new();
            for at in &level {
                if let Some(listed) = self.entities.placement.listed.get(at) {
                    for item in listed {
                        if *item != id && !out.contains(item) {
                            out.push(*item);
                            next.push(*item);
                        }
                    }
                }
            }
            if next.is_empty() {
                break;
            }
            level = next;
        }
        out
    }

    /// Checks the inventory of the world: every item a slot lists exists, is an item, is
    /// listed once in the world, and sits in a slot that accepts it and has room for all it
    /// holds; no container lies inside itself, and none is deeper than [`NESTING_MAX`]. The
    /// error names the container, the slot and the item.
    pub(crate) fn check_inventory(&self) -> Result<(), crate::WorldError> {
        let placement = &self.entities.placement;
        // The slot names of the world and of the prefabs, gathered only when a `pickup_order`
        // names a slot neither its container nor what it wears has.
        let mut everywhere: Option<BTreeSet<String>> = None;
        // Every container's `pickup_order`, also one that holds nothing yet (a body written
        // before anything is put on it).
        for id in self.inventory_ids() {
            let Some(component) = self.entity(id).and_then(Entity::container) else {
                continue;
            };
            if component.pickup_order.is_empty() {
                continue;
            }
            self.check_pickup_order(
                crate::error::Ctx::entity(id),
                Some(id),
                component,
                &mut everywhere,
            )?;
        }
        for (&container, items) in &placement.listed {
            let ctx = crate::error::Ctx::entity(container);
            let Some(holder) = self.entity(container) else {
                continue;
            };
            let Some(component) = holder.container() else {
                continue;
            };
            let depth = self.container_depth(container);
            if depth.is_none_or(|d| d > NESTING_MAX) {
                return Err(ctx.invalid(
                    "container",
                    format!("{} containers deep or in a loop", depth.unwrap_or(WALK_CAP)),
                    format!(
                        "the chain of containers from a root container is at most \
                         {NESTING_MAX} deep and never loops; take it out of a slot"
                    ),
                ));
            }
            for &item in items {
                if item == container {
                    return Err(ctx.invalid(
                        "container.slots",
                        item,
                        "a container is listed in its own slot; an item is never inside itself",
                    ));
                }
                let Some(e) = self.entity(item) else {
                    return Err(ctx.invalid(
                        "container.slots",
                        item,
                        "no entity has that id; a slot lists existing items (or leave it out)",
                    ));
                };
                if e.item().is_none() {
                    return Err(ctx.invalid(
                        "container.slots",
                        item,
                        "the entity has no `item` component; a slot lists items only",
                    ));
                }
                if placement.stowed.get(&item) != Some(&container) {
                    return Err(ctx.invalid(
                        "container.slots",
                        item,
                        "the item is listed in the slots of another container too; an item is \
                         in one place at a time",
                    ));
                }
            }
            for slot in &component.slots {
                let mut notes = MassNotes::default();
                let used = self.slot_use(slot, None, &mut notes);
                for &item in &slot.items {
                    let Some(tags) = self.entity(item).and_then(Entity::item).map(|i| &i.tags)
                    else {
                        continue;
                    };
                    if !slot.accepts.accepts(tags) {
                        return Err(ctx.invalid(
                            format!("container.slots.{}.items", slot.name),
                            item,
                            format!(
                                "the item does not match the slot's accept rule: {}",
                                slot.accepts.describe()
                            ),
                        ));
                    }
                }
                let over = |what: &str, held: String, max: String| {
                    ctx.invalid(
                        format!("container.slots.{}", slot.name),
                        held,
                        format!("the slot holds more than its {what}, {max}"),
                    )
                };
                if let Some(max) = slot.max_count
                    && used.count > u64::from(max)
                {
                    return Err(over("max_count", used.count.to_string(), max.to_string()));
                }
                if let Some(max) = slot.max_volume_l
                    && used.volume_l > max + VOLUME_TOLERANCE
                {
                    return Err(over(
                        "max_volume_l",
                        format!("{} l", used.volume_l),
                        format!("{max} l"),
                    ));
                }
                if let Some(max) = slot.max_mass_kg
                    && used.mass_kg > max + MASS_TOLERANCE
                {
                    return Err(over(
                        "max_mass_kg",
                        format!("{} kg", used.mass_kg),
                        format!("{max} kg"),
                    ));
                }
            }
        }
        Ok(())
    }

    /// The slot names of every container of the world and of the prefabs, sorted.
    fn slot_names_everywhere(&self) -> BTreeSet<String> {
        let mut out: BTreeSet<String> = BTreeSet::new();
        for id in self.inventory_ids() {
            if let Some(container) = self.entity(id).and_then(Entity::container) {
                out.extend(container.slots.iter().map(|s| s.name.clone()));
            }
        }
        for prefab in &self.prefabs {
            for component in &prefab.components {
                if let crate::Component::Container(container) = component {
                    out.extend(container.slots.iter().map(|s| s.name.clone()));
                }
            }
        }
        out
    }

    /// The names the `pickup_order` of the container entity `root` (or of a prefab's, with no
    /// `root`) may use (`docs/design/inventory.md`, *Transfer*): each is a slot of the
    /// container itself or of a container worn in its slots, found as a pick up finds it
    /// ([`World::slots_named_in_tree`]); a name neither has must be a slot of another
    /// container of the world or of the prefabs, which lets a body name its pack's `main`
    /// before the pack is worn and after it is taken off. A typo is refused, naming the field,
    /// the names there are and the nearest. `everywhere` is the set of those other names,
    /// gathered on first use.
    fn check_pickup_order(
        &self,
        ctx: crate::error::Ctx,
        root: Option<EntityId>,
        container: &crate::inventory::Container,
        everywhere: &mut Option<BTreeSet<String>>,
    ) -> Result<(), crate::WorldError> {
        let own: Vec<&str> = container.slots.iter().map(|s| s.name.as_str()).collect();
        for (i, name) in container.pickup_order.iter().enumerate() {
            if container.slot(name).is_some()
                || root.is_some_and(|root| !self.slots_named_in_tree(root, name).is_empty())
                || everywhere
                    .get_or_insert_with(|| self.slot_names_everywhere())
                    .contains(name)
            {
                continue;
            }
            // What the container wears: the slots of the containers in the tree under it.
            let mut worn: Vec<String> = Vec::new();
            if let Some(root) = root {
                let mut level: Vec<EntityId> = vec![root];
                let mut seen: BTreeSet<EntityId> = BTreeSet::from([root]);
                for _ in 0..NESTING_MAX {
                    let mut next = Vec::new();
                    for id in &level {
                        let Some(above) = self.entity(*id).and_then(Entity::container) else {
                            continue;
                        };
                        for item in above.items() {
                            if let Some(inner) =
                                self.entity(item).filter(|e| e.container().is_some())
                                && seen.insert(item)
                            {
                                worn.extend(
                                    inner
                                        .container()
                                        .into_iter()
                                        .flat_map(|c| c.slots.iter().map(|s| s.name.clone())),
                                );
                                next.push(item);
                            }
                        }
                    }
                    if next.is_empty() {
                        break;
                    }
                    level = next;
                }
            }
            worn.sort();
            worn.dedup();
            let worn: Vec<&str> = worn.iter().map(String::as_str).collect();
            let elsewhere: Vec<&str> = everywhere
                .get_or_insert_with(|| self.slot_names_everywhere())
                .iter()
                .map(String::as_str)
                .collect();
            let nearest = nearest_name(name, &own)
                .or_else(|| nearest_name(name, &worn))
                .or_else(|| nearest_name(name, &elsewhere))
                .map(|n| format!("; the nearest is \"{n}\""))
                .unwrap_or_default();
            return Err(ctx.invalid(
                format!("container.pickup_order[{i}]"),
                format!("{name:?}"),
                format!(
                    "the name of a slot of this container ({}), or of a container worn in its \
                     slots ({}), or of another container of the world or its prefabs{nearest}",
                    if own.is_empty() {
                        "none".to_owned()
                    } else {
                        own.join(", ")
                    },
                    if worn.is_empty() {
                        "none".to_owned()
                    } else {
                        worn.join(", ")
                    },
                ),
            ));
        }
        Ok(())
    }

    /// Brings the index of the inventory up to date for the entities that differ from
    /// `before`'s (`entity_mut` does not tell it what a change makes of an entity's `item`,
    /// `magazine` or `container`): the session calls it after every command, before the world
    /// is validated or read. Work in proportion to what changed.
    pub fn resync_placement(&mut self, before: &World) {
        match self.entities.changes(&before.entities) {
            Some(changes) => {
                for id in changes.changed.iter().chain(&changes.removed) {
                    self.entities.refresh_placement(*id);
                }
            }
            None => self.entities.rebuild_placement(),
        }
    }

    /// Takes everything out of the slots that list entities `gone` (items about to leave the
    /// world), so that no slot lists an entity that does not exist.
    pub(crate) fn unlist_all(&mut self, gone: &BTreeSet<EntityId>) {
        let holders: BTreeSet<EntityId> = gone
            .iter()
            .filter_map(|id| self.container_of(*id))
            .filter(|c| !gone.contains(c))
            .collect();
        for holder in holders {
            if let Some(component) = self.entity_mut(holder).and_then(Entity::container_mut) {
                for slot in &mut component.slots {
                    slot.items.retain(|i| !gone.contains(i));
                }
            }
            self.entities.refresh_placement(holder);
        }
    }
}

/// How much a litre sum may exceed a limit before it is over it: the float noise of adding
/// volumes.
const VOLUME_TOLERANCE: f64 = 1e-9;
/// As [`VOLUME_TOLERANCE`], for kilograms.
const MASS_TOLERANCE: f64 = 1e-9;

/// The name of `names` closest to `wanted` (the same in any case, or a few letters away), for
/// an error that names the nearest valid value.
fn nearest_name<'a>(wanted: &str, names: &[&'a str]) -> Option<&'a str> {
    let wanted: Vec<char> = wanted.to_lowercase().chars().take(80).collect();
    names
        .iter()
        .map(|n| {
            let theirs: Vec<char> = n.to_lowercase().chars().take(80).collect();
            (edit_distance(&wanted, &theirs), *n)
        })
        .filter(|(d, _)| *d <= 3)
        .min_by_key(|(d, _)| *d)
        .map(|(_, n)| n)
}

/// The edit distance of two short strings (insert, delete, replace).
fn edit_distance(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut diagonal = row.first().copied().unwrap_or(0);
        if let Some(first) = row.first_mut() {
            *first = i + 1;
        }
        for (j, cb) in b.iter().enumerate() {
            let above = row.get(j + 1).copied().unwrap_or(0);
            let left = row.get(j).copied().unwrap_or(0);
            let cost = if ca == cb { 0 } else { 1 };
            let value = (diagonal + cost).min(above + 1).min(left + 1);
            if let Some(cell) = row.get_mut(j + 1) {
                *cell = value;
            }
            diagonal = above;
        }
    }
    row.last().copied().unwrap_or(0)
}
