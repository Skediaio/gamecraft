//! Weapons held as items (`docs/design/inventory.md`, *Weapons*): a character whose
//! `container` has weapon slots (a slot with a `weapon_key`) carries its weapons as items, each
//! an item with a `launcher` and, if it is fed, a container with a hidden slot `well` that
//! takes one magazine. One weapon slot is held (`container.held`; held is a state, not a
//! place); its launcher is the one that acts for the character ([`Sim::launcher_of`]).
//!
//! - **A switch** is asked by the input's `weapon_slot` (a key, 1 to 8), `weapon_switch` (the
//!   next non-empty weapon slot by key) or `weapon_previous` (the one held before). It takes
//!   the held item's `holster_s` plus the new item's `draw_s` (the item's `hold`), in whole
//!   ticks: nothing fires and the weapon is not aimed meanwhile. A new `weapon_slot` or
//!   `weapon_switch` press replaces the target. While a switch runs, the slot still in the
//!   hands and the slot being drawn do nothing when pressed (no cancel, no event), and so does
//!   `weapon_previous`. When it ends the new item is `held` and `weapon_switched` is said, its
//!   `from_slot` the slot that was in the hands (none only from empty hands).
//! - **A trigger held through a switch fires nothing** ([`Kit::trigger_held_through`]): the
//!   weapon drawn fires on a press that starts after the switch landed, so the trigger is let
//!   go and pressed again; a hold that began before is spent.
//! - **A fed weapon fires the front round of its well's magazine** (`rounds[0]`), flying with
//!   that round's card; a launcher with a `chamber` keeps one round besides, fired first and fed
//!   from the magazine again after every shot. The rounds are the world's: the magazine item's
//!   `rounds`, written when a round is fired. The chamber is the simulation's state
//!   ([`Sim::chambered`]), kept per weapon.
//! - **A reload** (the input `reload`, the last round, or a pull on an empty weapon) takes the
//!   fullest magazine the well accepts from the slots named in the character container's
//!   `reload_from`, takes `reload_s` (`reload_empty_s` for an empty weapon) plus the source
//!   slot's `access_s`, and then swaps: the magazine out of the well goes back where the new
//!   one came from, else into the first `reload_from` slot with room, else to the ground. An
//!   empty one follows `reload_empty`: `drop` lets it fall at once, `keep` puts it away.
//! - **A dropped magazine** that the launcher declares `drops` for keeps its visible flight as a
//!   loose part and becomes an item on the ground where that part rests (or its life ends); one
//!   without `drops` is on the ground at the feet at once. It is the same entity, so it can be
//!   picked up again; until it rests it is nowhere (`Sim::dropped`).
//!
//! All of it is state in the hash, written only where a character has weapon slots.

use crate::combat::Magazine;
use crate::derived::Derived;
use crate::events::EventKind;
use crate::weapons::switch_ticks;
use crate::{DT, Input, Sim, SimError, parts};
use gamecraft_math::StateHasher;
use gamecraft_world::{AmmoRun, Container, Entity, EntityId, Launcher, ReloadEmpty, World};
use serde::Serialize;
use std::collections::BTreeMap;

/// The mark of the weapons held as items in the state hash.
pub(crate) const HASH_MARK_KIT: u64 = 0x4B17_5107_0000_0001;

/// What an input asks of the weapon slots: a press, spent in the tick that takes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ask {
    /// The weapon slot with this key (1 to 8).
    Slot(u8),
    /// The next non-empty weapon slot by key, around to the first.
    Next,
    /// The slot held before the last switch.
    Previous,
}

/// A switch under way: the slot held until it ends, the slot drawn, and the ticks left.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KitSwitch {
    /// The weapon slot held while the switch runs, `None` for empty hands.
    pub from: Option<String>,
    /// The weapon slot drawn.
    pub to: String,
    /// Ticks until the slot drawn is in the hands.
    pub ticks_left: u32,
    /// Ticks the whole switch takes: `holster_s` plus `draw_s`.
    pub ticks_total: u32,
}

impl KitSwitch {
    /// Seconds until the slot drawn is in the hands.
    pub fn left_s(&self) -> f64 {
        f64::from(self.ticks_left) * DT
    }
}

/// A reload under way: the magazine chosen and where it comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KitReload {
    /// The weapon item reloaded.
    pub weapon: EntityId,
    /// The magazine item that goes into its well.
    pub magazine: EntityId,
    /// The container whose slot it comes from.
    pub container: EntityId,
    /// The slot it comes from, by name.
    pub slot: String,
    /// Ticks until the swap.
    pub ticks_left: u32,
    /// Ticks the whole reload takes.
    pub ticks_total: u32,
    /// The weapon was empty when the reload began, chamber included: its reload takes
    /// `reload_empty_s`, and the picture charges it at the end. Follows from the world and
    /// the ticks, so the state hash leaves it out.
    pub empty: bool,
}

impl KitReload {
    /// Seconds until the swap.
    pub fn left_s(&self) -> f64 {
        f64::from(self.ticks_left) * DT
    }
}

/// What the simulation keeps of a character's weapon slots besides the document's `held`: the
/// switch and the reload under way, the slot held before, and a trigger held through a switch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kit {
    /// The switch under way.
    pub switching: Option<KitSwitch>,
    /// The weapon slot held before the last switch ended: what `weapon_previous` goes back to.
    pub previous: Option<String>,
    /// The reload under way.
    pub reload: Option<KitReload>,
    /// The trigger was held as the switch that put the weapon now in the hands ended: it fires
    /// nothing until the trigger is let go (cleared the tick `fire` is not held).
    pub trigger_held_through: bool,
}

impl Kit {
    /// Whether nothing is kept: no switch, no reload, no slot held before, no trigger held
    /// through.
    pub(crate) fn is_idle(&self) -> bool {
        self.switching.is_none()
            && self.reload.is_none()
            && self.previous.is_none()
            && !self.trigger_held_through
    }
}

/// A magazine dropped from a weapon whose loose part is in flight: nowhere in the world until
/// the part rests, then on the ground there ([`Sim::settle_dropped`]).
#[derive(Clone, Debug)]
pub(crate) struct Dropped {
    /// The loose part carrying it.
    pub part: u64,
    /// The magazine, out of the world while it flies.
    pub entity: Entity,
    /// Where the ground is when the world has none: the height the weapon dropped it from.
    pub fallback_y: f64,
}

/// The magazine in a character's reload source, as a candidate for a reload.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Candidate {
    pub container: EntityId,
    pub slot: String,
    pub magazine: EntityId,
    pub rounds: u64,
    pub access_s: f64,
}

/// The round list of a fed weapon, as the world and the chamber give it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Fed {
    /// The magazine item in the well, if any.
    pub well: Option<EntityId>,
    /// The rounds in the magazine in firing order (less the chambered round).
    pub runs: Vec<AmmoRun>,
    /// The round in the chamber.
    pub chambered: Option<String>,
}

/// Takes one round off the front of `runs`, naming its ammunition.
fn take_front(runs: &mut Vec<AmmoRun>) -> Option<String> {
    let first = runs.first_mut()?;
    let ammo = first.ammo.clone();
    first.n = first.n.saturating_sub(1);
    if first.n == 0 {
        runs.remove(0);
    }
    Some(ammo)
}

impl Fed {
    /// Rounds that can be fired: the chamber's and the magazine's.
    pub(crate) fn total(&self) -> u32 {
        let in_magazine = self
            .runs
            .iter()
            .fold(0u64, |sum, run| sum.saturating_add(u64::from(run.n)));
        let all = in_magazine.saturating_add(u64::from(self.chambered.is_some()));
        u32::try_from(all).unwrap_or(u32::MAX)
    }

    /// The firing order as a launcher's `loadout`: the chambered round, then the magazine's.
    fn loadout(&self) -> Option<Vec<AmmoRun>> {
        let mut out: Vec<AmmoRun> = Vec::new();
        let chambered = self.chambered.iter().map(|ammo| AmmoRun {
            ammo: ammo.clone(),
            n: 1,
        });
        for run in chambered.chain(self.runs.iter().cloned()) {
            match out.last_mut() {
                Some(last) if last.ammo == run.ammo => last.n = last.n.saturating_add(run.n),
                _ => out.push(run),
            }
        }
        (!out.is_empty()).then_some(out)
    }

    /// `base` as the launcher of this moment: a magazine of the rounds there are, in the order
    /// they fire. What `try_fire` takes the round of the shot from.
    pub(crate) fn launcher(&self, base: &Launcher) -> Launcher {
        let mut launcher = base.clone();
        launcher.magazine = self.total();
        launcher.loadout = self.loadout();
        launcher.pattern = None;
        launcher.ammo = None;
        launcher
    }
}

/// Whether a character has weapon slots: a `character` with a `container` with a `weapon_key`
/// slot. The one rule, for the simulation and for a host that decides which fields of
/// `sim.input` a character understands (`weapon_slot`, `weapon_switch` and `weapon_previous`
/// for such a character, `weapon` for one with a `weapons` component).
pub fn is_kit(entity: &Entity) -> bool {
    entity.character().is_some() && entity.container().is_some_and(Container::has_weapon_slots)
}

/// The item in the weapon slot `name` of the container, whatever it is.
pub(crate) fn slot_item(container: &Container, name: &str) -> Option<EntityId> {
    container.slot(name)?.items.first().copied()
}

/// The weapon item held by the character: the item in its `held` slot, when it has a
/// launcher ([`World::held_weapon_of`], the one rule).
pub(crate) fn held_weapon(world: &World, entity: &Entity) -> Option<EntityId> {
    world.held_weapon_of(entity.id)
}

/// The fed view of weapon item `weapon`: its magazine's rounds and its chamber, as the world and
/// `chambers` say. A chamber never touched is virtual: the first round of the magazine.
pub(crate) fn fed(
    world: &World,
    weapon: EntityId,
    chambers: &BTreeMap<EntityId, Option<String>>,
) -> Option<Fed> {
    let entity = world.entity(weapon).filter(|e| e.is_fed())?;
    let launcher = entity.launcher()?;
    let well = entity.container()?.slot("well")?.items.first().copied();
    let mut runs = well
        .and_then(|id| world.entity(id))
        .and_then(Entity::magazine)
        .map(|m| m.effective_rounds())
        .unwrap_or_default();
    let chambered = if launcher.chamber {
        match chambers.get(&weapon) {
            Some(kept) => kept.clone(),
            None => take_front(&mut runs),
        }
    } else {
        None
    };
    Some(Fed {
        well,
        runs,
        chambered,
    })
}

/// Writes the rounds of the fed weapon back after a change: the chamber to `chambers`, the
/// magazine's `rounds` to the world.
fn write_back(
    world: &mut World,
    chambers: &mut BTreeMap<EntityId, Option<String>>,
    weapon: EntityId,
    state: &Fed,
    chamber: bool,
) {
    if chamber {
        chambers.insert(weapon, state.chambered.clone());
    }
    if let Some(magazine) = state
        .well
        .and_then(|id| world.entity_mut(id))
        .and_then(Entity::magazine_mut)
    {
        magazine.rounds = Some(state.runs.clone());
    }
}

/// One round fired from the fed weapon: the chambered round is spent and the chamber fed from
/// the magazine, or the front round of the magazine is. What is left, as [`Fed::total`].
pub(crate) fn consume(
    world: &mut World,
    chambers: &mut BTreeMap<EntityId, Option<String>>,
    weapon: EntityId,
) -> u32 {
    let Some(mut state) = fed(world, weapon, chambers) else {
        return 0;
    };
    let chamber = world
        .entity(weapon)
        .and_then(Entity::launcher)
        .is_some_and(|l| l.chamber);
    if chamber {
        state.chambered = take_front(&mut state.runs);
    } else {
        take_front(&mut state.runs);
    }
    write_back(world, chambers, weapon, &state, chamber);
    state.total()
}

/// Makes a chamber that was virtual real (the first round of the magazine in it), where the
/// weapon has one and `chambers` has no word on it yet.
fn materialise(
    world: &mut World,
    chambers: &mut BTreeMap<EntityId, Option<String>>,
    weapon: EntityId,
) {
    let chamber = world
        .entity(weapon)
        .and_then(Entity::launcher)
        .is_some_and(|l| l.chamber);
    if !chamber || chambers.contains_key(&weapon) {
        return;
    }
    if let Some(state) = fed(world, weapon, chambers) {
        write_back(world, chambers, weapon, &state, true);
    }
}

/// Feeds an empty chamber from the magazine now in the well.
fn feed_chamber(
    world: &mut World,
    chambers: &mut BTreeMap<EntityId, Option<String>>,
    weapon: EntityId,
) {
    let chamber = world
        .entity(weapon)
        .and_then(Entity::launcher)
        .is_some_and(|l| l.chamber);
    if !chamber {
        return;
    }
    if let Some(mut state) = fed(world, weapon, chambers)
        && state.chambered.is_none()
    {
        state.chambered = take_front(&mut state.runs);
        write_back(world, chambers, weapon, &state, true);
    }
}

/// Every slot called `name` under the container entity `root`, in search order
/// ([`World::slots_named_in_tree`], the one lookup, shared with `pickup_order`). As
/// (container entity, slot index).
fn slots_named(world: &World, root: EntityId, name: &str) -> Vec<(EntityId, usize)> {
    world.slots_named_in_tree(root, name)
}

/// The magazines in the `reload_from` slots of the character, in search order, each with the
/// slot it is in.
fn pouch_of(world: &World, character: &Entity) -> Vec<Candidate> {
    let Some(container) = character.container() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for name in &container.reload_from {
        for (holder, at) in slots_named(world, character.id, name) {
            let Some(slot) = world
                .entity(holder)
                .and_then(Entity::container)
                .and_then(|c| c.slots.get(at))
            else {
                continue;
            };
            for item in &slot.items {
                let Some(magazine) = world.entity(*item).and_then(Entity::magazine) else {
                    continue;
                };
                out.push(Candidate {
                    container: holder,
                    slot: slot.name.clone(),
                    magazine: *item,
                    rounds: magazine.round_count(),
                    access_s: slot.access_s,
                });
            }
        }
    }
    out
}

/// The round counts of the magazines in the reload slots, fullest first.
pub(crate) fn pouch(world: &World, character: &Entity) -> Vec<u64> {
    let mut counts: Vec<u64> = pouch_of(world, character)
        .into_iter()
        .map(|c| c.rounds)
        .collect();
    counts.sort_unstable_by(|a, b| b.cmp(a));
    counts
}

/// The fullest magazine the well of `weapon` accepts among the character's reload slots, the
/// first found on a tie.
fn choose(world: &World, character: &Entity, weapon: &Entity) -> Option<Candidate> {
    let well = weapon.container()?.slot("well")?;
    let mut best: Option<Candidate> = None;
    for candidate in pouch_of(world, character) {
        let accepts = world
            .entity(candidate.magazine)
            .and_then(Entity::item)
            .is_some_and(|item| well.accepts.accepts(&item.tags));
        if accepts && best.as_ref().is_none_or(|b| candidate.rounds > b.rounds) {
            best = Some(candidate);
        }
    }
    best
}

/// The slot to switch to for `ask`, as (slot name, its item): `current` is the slot held or
/// being drawn, `previous` the one held before.
fn target_of(
    world: &World,
    container: &Container,
    ask: Ask,
    current: Option<&str>,
    previous: Option<&str>,
) -> Option<(String, EntityId)> {
    let usable = |name: &str| -> Option<EntityId> {
        slot_item(container, name).filter(|item| world.entity(*item).is_some())
    };
    let slots = container.weapon_slots();
    match ask {
        Ask::Slot(key) => {
            let slot = slots.iter().find(|s| s.weapon_key == Some(key))?;
            Some((slot.name.clone(), usable(&slot.name)?))
        }
        Ask::Previous => {
            let name = previous?;
            Some((name.to_owned(), usable(name)?))
        }
        Ask::Next => {
            let at = current
                .and_then(|name| slots.iter().position(|s| s.name == name))
                .map_or(0, |i| i + 1);
            (0..slots.len()).find_map(|step| {
                let slot = slots.get((at + step) % slots.len())?;
                if Some(slot.name.as_str()) == current {
                    return None;
                }
                Some((slot.name.clone(), usable(&slot.name)?))
            })
        }
    }
}

/// The ticks a switch takes: the held item's `holster_s` plus the drawn item's `draw_s`.
fn switch_total(world: &World, from: Option<EntityId>, to: EntityId) -> u32 {
    let hold = |id: EntityId| {
        world
            .entity(id)
            .and_then(Entity::item)
            .and_then(|item| item.hold)
            .unwrap_or_default()
    };
    let holster = from.map_or(0.0, |id| hold(id).holster_s);
    switch_ticks(holster + hold(to).draw_s)
}

/// What [`Sim::kit`] says of a character's weapon slots.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct KitState {
    /// The weapon slot held, `None` for empty hands.
    pub held: Option<String>,
    /// The item in it.
    pub item: Option<EntityId>,
    /// The ammunition in the chamber of the held weapon.
    pub chambered: Option<String>,
    /// The switch under way: the slot being drawn and seconds left.
    pub switching: Option<(String, f64)>,
    /// The reload under way: seconds left.
    pub reloading_s: Option<f64>,
    /// The round counts of the reload magazines, fullest first.
    pub pouch: Vec<u64>,
}

impl Sim {
    /// The weapon item acting for entity `id`: the one held by a character with weapon slots,
    /// or the item itself when `id` is a weapon item.
    pub(crate) fn weapon_for(&self, id: EntityId) -> Option<EntityId> {
        let entity = self.world.entity(id)?;
        if entity.item().is_some() && entity.launcher().is_some() {
            return Some(id);
        }
        held_weapon(&self.world, entity)
    }

    /// The state of the launcher of weapon item `weapon`: as the simulation keeps its timing
    /// and shot count, with the rounds from the world for a fed one, and the reload of the
    /// character holding it if one runs.
    pub(crate) fn weapon_magazine(&self, weapon: EntityId, holder: EntityId) -> Option<Magazine> {
        let launcher = self.world.entity(weapon)?.launcher()?;
        let mut magazine = self
            .item_magazines
            .get(&weapon)
            .copied()
            .unwrap_or_else(|| Magazine::full(launcher));
        if let Some(state) = fed(&self.world, weapon, &self.chambers) {
            magazine.left = state.total();
            magazine.reloading = false;
        }
        if let Some(job) = self
            .kits
            .get(&holder)
            .and_then(|kit| kit.reload.as_ref())
            .filter(|job| job.weapon == weapon)
        {
            magazine.reloading = true;
            magazine.ready_in_s = job.left_s();
        }
        Some(magazine)
    }

    /// The ammunition the weapon item `weapon` fires next: the chambered round, else the front
    /// round of its magazine.
    pub(crate) fn weapon_front(&self, weapon: EntityId) -> Option<&str> {
        if let Some(Some(chambered)) = self.chambers.get(&weapon) {
            return Some(chambered.as_str());
        }
        let well = self
            .world
            .entity(weapon)?
            .container()?
            .slot("well")?
            .items
            .first()
            .copied()?;
        self.world.entity(well)?.magazine()?.round_top_str()
    }

    /// The ammunition in the chamber of the weapon held by `id`, `None` for an empty chamber
    /// or no chamber.
    pub fn chambered(&self, id: EntityId) -> Option<String> {
        let weapon = self.weapon_for(id)?;
        fed(&self.world, weapon, &self.chambers)?.chambered
    }

    /// What the simulation says of the weapon slots of the character `id`; `None` for a
    /// character without any.
    pub fn kit(&self, id: EntityId) -> Option<KitState> {
        let entity = self.world.entity(id).filter(|e| is_kit(e))?;
        let container = entity.container()?;
        let kept = self.kits.get(&id);
        Some(KitState {
            held: container.held.clone(),
            item: container
                .held
                .as_deref()
                .and_then(|name| slot_item(container, name)),
            chambered: self.chambered(id),
            switching: kept
                .and_then(|k| k.switching.as_ref())
                .map(|s| (s.to.clone(), s.left_s())),
            reloading_s: kept.and_then(|k| k.reload.as_ref()).map(KitReload::left_s),
            pouch: pouch(&self.world, entity),
        })
    }

    /// The magazines dropped and still in flight: (loose part, magazine entity).
    pub fn dropped_magazines(&self) -> impl Iterator<Item = (u64, EntityId)> + '_ {
        self.dropped.iter().map(|d| (d.part, d.entity.id))
    }

    /// Refuses an input that asks of weapon slots what the character does not have, or a key
    /// that is no key: a sentence naming the field.
    pub(crate) fn check_kit_input(&self, id: EntityId, input: &Input) -> Result<(), SimError> {
        if let Some(key) = input.weapon_slot
            && !(1..=8).contains(&key)
        {
            return Err(SimError::BadInput(format!(
                "`weapon_slot` of the input for entity {id} is {key}; it must be the key of a \
                 weapon slot, 1 to 8"
            )));
        }
        let asked = [
            ("weapon_slot", input.weapon_slot.is_some()),
            ("weapon_switch", input.weapon_switch),
            ("weapon_previous", input.weapon_previous),
        ]
        .into_iter()
        .find_map(|(field, on)| on.then_some(field));
        if let Some(field) = asked
            && !self.world.entity(id).is_some_and(is_kit)
        {
            return Err(SimError::BadInput(format!(
                "`{field}` of the input for entity {id} asks for a weapon slot, but the \
                 entity has no `container` with weapon slots; give a slot a `weapon_key` \
                 with entity.set_component"
            )));
        }
        // A press of `reload` is for any launcher in the hands ([`Sim::begin_reload`]): a fed
        // weapon takes a magazine, a plain launcher or a slot refills.
        if input.reload
            && !self.world.entity(id).is_some_and(is_kit)
            && self.launcher_of(id).is_none()
        {
            return Err(SimError::BadInput(format!(
                "`reload` of the input for entity {id} asks for a reload, but the entity has no \
                 launcher to reload: no `launcher`, no `weapons` and no `container` with \
                 weapon slots"
            )));
        }
        Ok(())
    }

    /// Whether the character `id` is switching or reloading its weapon: it fires and aims at
    /// nothing meanwhile.
    pub(crate) fn kit_busy(&self, id: EntityId) -> bool {
        self.kits
            .get(&id)
            .is_some_and(|k| k.switching.is_some() || k.reload.is_some())
    }

    /// Takes the press `ask` of the character `id`: a switch to another weapon slot. Nothing
    /// for a slot that is empty, the one in the hands, the one being drawn, or a character
    /// that is down; while a switch runs, `weapon_previous` does nothing too. A switch under
    /// way is replaced, and a reload under way is cancelled.
    pub(crate) fn kit_switch(&mut self, id: EntityId, ask: Ask) {
        let Some(entity) = self.world.entity(id).filter(|e| !e.is_down() && is_kit(e)) else {
            return;
        };
        let Some(container) = entity.container() else {
            return;
        };
        let held = container.held.clone();
        let kept = self.kits.get(&id);
        let drawing = kept
            .and_then(|k| k.switching.as_ref())
            .map(|s| s.to.clone());
        // The slot held before is the one a switch under way put away, not one to go back
        // to while it runs: `weapon_previous` waits for the switch to end.
        if drawing.is_some() && ask == Ask::Previous {
            return;
        }
        let current = drawing.clone().or_else(|| held.clone());
        let previous = kept.and_then(|k| k.previous.clone());
        let Some((to, item)) = target_of(
            &self.world,
            container,
            ask,
            current.as_deref(),
            previous.as_deref(),
        ) else {
            return;
        };
        // The slot in the hands and the slot being drawn do nothing when pressed, during a
        // switch as well: the switch is not called off and takes no longer (contract 3.2).
        if Some(&to) == held.as_ref() || Some(&to) == drawing.as_ref() {
            return;
        }
        let from_item = held.as_deref().and_then(|name| slot_item(container, name));
        let ticks = switch_total(&self.world, from_item, item);
        let kit = self.kits.entry(id).or_default();
        kit.switching = Some(KitSwitch {
            from: held,
            to,
            ticks_left: ticks,
            ticks_total: ticks,
        });
        kit.reload = None;
    }

    /// One tick of every switch and reload under way: a switch that ends puts its slot in the
    /// hands (`container.held`) and says `weapon_switched`; a reload that ends swaps the
    /// magazines and says `reloaded`. What they say is kept for [`Sim::take_kit_events`].
    pub(crate) fn count_kits(&mut self) {
        let ids: Vec<EntityId> = self.kits.keys().copied().collect();
        for id in ids {
            // A character with a transfer under way does not reload: the countdown stands
            // still until the transfer lands (`design/inventory.md`, slice 3).
            let transferring = self.world.is_transferring(id);
            // A trigger let go ends a hold that came through a switch: the next press is a
            // press that starts after the switch.
            let trigger = self.inputs.get(&id).is_some_and(|i| i.fire);
            let (switch_done, reload_done) = {
                let Some(kit) = self.kits.get_mut(&id) else {
                    continue;
                };
                if !trigger {
                    kit.trigger_held_through = false;
                }
                let switch_done = kit.switching.as_ref().is_some_and(|s| s.ticks_left <= 1);
                if let Some(s) = kit.switching.as_mut() {
                    s.ticks_left = s.ticks_left.saturating_sub(1);
                }
                let reload_done =
                    !transferring && kit.reload.as_ref().is_some_and(|r| r.ticks_left <= 1);
                if !transferring && let Some(r) = kit.reload.as_mut() {
                    r.ticks_left = r.ticks_left.saturating_sub(1);
                }
                (switch_done, reload_done)
            };
            if switch_done {
                self.finish_switch(id);
            }
            if reload_done {
                self.finish_reload(id);
            }
            if self.kits.get(&id).is_some_and(Kit::is_idle) {
                self.kits.remove(&id);
            }
        }
    }

    /// The switch of `id` is over: its slot is in the hands.
    fn finish_switch(&mut self, id: EntityId) {
        let Some(switching) = self.kits.get_mut(&id).and_then(|k| k.switching.take()) else {
            return;
        };
        let Some(entity) = self.world.entity(id) else {
            return;
        };
        let item = entity.container().and_then(|c| slot_item(c, &switching.to));
        let Some(item) = item else {
            return;
        };
        if let Some(container) = self.world.entity_mut(id).and_then(Entity::container_mut) {
            container.held = Some(switching.to.clone());
        }
        // The trigger held as the switch ends was pressed before the weapon drawn was in the
        // hands: it fires from a press that starts now or later, not from this hold.
        let trigger = self.inputs.get(&id).is_some_and(|i| i.fire);
        if let Some(kit) = self.kits.get_mut(&id) {
            kit.previous = switching.from.clone();
            kit.trigger_held_through = trigger;
        }
        self.draw_kit_parts(id, item);
        self.kit_events.push(EventKind::WeaponSwitched {
            who: id,
            from_slot: switching.from,
            to_slot: switching.to,
            item,
        });
    }

    /// The held parts of the character `id` are those of the weapon item `weapon` it just
    /// drew: started where its launcher declares, the cover open where it has fired, the bolt
    /// back where it is empty, the selector at its fire mode.
    fn draw_kit_parts(&mut self, id: EntityId, weapon: EntityId) {
        let Some(launcher) = self.world.entity(weapon).and_then(Entity::launcher) else {
            self.part_states.remove(&id);
            return;
        };
        let Some(mut states) = launcher.start_states() else {
            self.part_states.remove(&id);
            return;
        };
        let magazine = self.weapon_magazine(weapon, id);
        if launcher.part(gamecraft_world::PartRole::Cover).is_some()
            && magazine.as_ref().is_some_and(|m| m.shots > 0)
        {
            states.insert(
                gamecraft_world::PartRole::Cover,
                gamecraft_world::Part::OPEN.to_string(),
            );
        }
        if launcher.part(gamecraft_world::PartRole::Bolt).is_some()
            && magazine.as_ref().is_some_and(|m| m.left == 0)
        {
            states.insert(
                gamecraft_world::PartRole::Bolt,
                gamecraft_world::Part::BACK.to_string(),
            );
        }
        let mode = self
            .item_settings
            .get(&weapon)
            .copied()
            .unwrap_or_else(|| crate::weapon::Settings::new(launcher))
            .mode(launcher);
        self.part_states.insert(id, states);
        parts::follow_selector(&mut self.part_states, id, launcher, mode);
    }

    /// Hands out the events the weapon slots made (a switch ended, a reload ended, a weapon
    /// ran empty) since the last call.
    pub(crate) fn take_kit_events(&mut self) -> Vec<EventKind> {
        std::mem::take(&mut self.kit_events)
    }

    /// Starts a reload of the launcher that acts for `id` on a press of `reload`, or when
    /// an empty one was pulled (`manual` false). A fed weapon held as an item takes the
    /// fullest magazine of the reload slots, when it is any use (a manual reload needs one
    /// fuller than the magazine in the well); any other launcher in the hands, a plain one's
    /// or a slot's or an item's without a well, refills its magazine with rounds left or
    /// empty ([`Sim::reload_magazine`]). Nothing for a reload already under way, a switch
    /// under way, a character that is down or no magazine to take.
    pub(crate) fn begin_reload(&mut self, id: EntityId, manual: bool) {
        let Some(entity) = self.world.entity(id).filter(|e| !e.is_down() && is_kit(e)) else {
            self.reload_magazine(id, manual);
            return;
        };
        let Some(weapon_id) = held_weapon(&self.world, entity) else {
            return;
        };
        if self.kit_busy(id) {
            return;
        }
        let Some(weapon) = self.world.entity(weapon_id).filter(|w| w.is_fed()) else {
            self.reload_magazine(id, manual);
            return;
        };
        let Some(launcher) = weapon.launcher() else {
            return;
        };
        let Some(choice) = choose(&self.world, entity, weapon).filter(|c| c.rounds > 0) else {
            return;
        };
        let Some(state) = fed(&self.world, weapon_id, &self.chambers) else {
            return;
        };
        let in_well = state.runs.iter().map(|r| u64::from(r.n)).sum::<u64>();
        // A reload that changes nothing is none: the magazine to take must be fuller.
        if manual && state.well.is_some() && choice.rounds <= in_well {
            return;
        }
        let empty = state.total() == 0;
        let seconds = if empty {
            launcher.reload_empty_s.unwrap_or(launcher.reload_s)
        } else {
            launcher.reload_s
        } + choice.access_s;
        let ticks = switch_ticks(seconds);
        let drop_now = state.well.is_some_and(|mag| {
            in_well == 0
                && self
                    .world
                    .entity(mag)
                    .and_then(Entity::magazine)
                    .is_some_and(|m| m.round_count() == 0)
        }) && entity
            .container()
            .is_some_and(|c| c.reload_empty == ReloadEmpty::Drop);
        let (well, holder) = (state.well, id);
        self.kits.entry(id).or_default().reload = Some(KitReload {
            weapon: weapon_id,
            magazine: choice.magazine,
            container: choice.container,
            slot: choice.slot,
            ticks_left: ticks,
            ticks_total: ticks,
            empty,
        });
        if drop_now && let Some(mag) = well {
            self.drop_magazine(holder, weapon_id, mag);
        }
    }

    /// The reload of `id` is over: the new magazine into the well, the old one away.
    fn finish_reload(&mut self, id: EntityId) {
        let Some(job) = self.kits.get_mut(&id).and_then(|k| k.reload.take()) else {
            return;
        };
        // The world may have changed under the reload: the magazine must still be where it
        // was chosen from, and the character still hold the weapon.
        let still = self.world.inside(job.magazine).is_some_and(|inside| {
            inside.container == job.container
                && self
                    .world
                    .entity(job.container)
                    .and_then(Entity::container)
                    .and_then(|c| c.slots.get(inside.slot))
                    .is_some_and(|s| s.name == job.slot)
        });
        let holds = self
            .world
            .entity(id)
            .is_some_and(|e| !e.is_down() && held_weapon(&self.world, e) == Some(job.weapon));
        if !still || !holds {
            return;
        }
        materialise(&mut self.world, &mut self.chambers, job.weapon);
        let old = self
            .world
            .entity(job.weapon)
            .and_then(Entity::container)
            .and_then(|c| c.slot("well"))
            .and_then(|s| s.items.first().copied());
        // The new magazine out of its slot, so that the old one finds room there. Out of a
        // container with endless stock it is not taken out: a copy of it goes to the well and
        // the magazine stays (`docs/design/inventory.md`, *Endless stock*).
        let endless = self.world.is_endless_stock(job.magazine);
        if !endless {
            self.world.unstow(job.magazine);
        }
        if let Some(old) = old {
            self.put_old_magazine(id, job.weapon, old, &job);
        }
        let units = self
            .world
            .entity(job.magazine)
            .and_then(Entity::item)
            .map_or(1, |item| item.count);
        // The well would not take it: back where it came from, nothing changed for good.
        let Ok(loaded) = self
            .world
            .move_into(job.magazine, units, job.weapon, "well")
        else {
            if !endless {
                let _ = self.world.stow(job.magazine, job.container, &job.slot);
            }
            return;
        };
        feed_chamber(&mut self.world, &mut self.chambers, job.weapon);
        self.kit_events.push(EventKind::Reloaded {
            who: id,
            weapon: job.weapon,
            magazine: loaded.item,
            from: crate::events::Source {
                container: job.container,
                slot: job.slot,
            },
        });
    }

    /// Puts the magazine `old` that left the well of `weapon` away: back where the new one
    /// came from, else the first reload slot with room, else the ground; an empty one with
    /// `reload_empty: drop` falls instead.
    fn put_old_magazine(&mut self, id: EntityId, weapon: EntityId, old: EntityId, job: &KitReload) {
        let empty = self
            .world
            .entity(old)
            .and_then(Entity::magazine)
            .is_some_and(|m| m.round_count() == 0);
        let drop_empty = empty
            && self
                .world
                .entity(id)
                .and_then(Entity::container)
                .is_some_and(|c| c.reload_empty == ReloadEmpty::Drop);
        if drop_empty {
            self.drop_magazine(id, weapon, old);
            return;
        }
        self.world.unstow(old);
        if self.world.stow(old, job.container, &job.slot).is_ok() {
            return;
        }
        let places: Vec<(EntityId, String)> = self
            .world
            .entity(id)
            .map(|character| pouch_slots(&self.world, character))
            .unwrap_or_default();
        for (holder, slot) in places {
            if self.world.stow(old, holder, &slot).is_ok() {
                return;
            }
        }
        self.place_on_ground(id, old);
    }

    /// Puts the item `item` on the ground at the feet of the character `id`, snapped to it.
    fn place_on_ground(&mut self, id: EntityId, item: EntityId) {
        let Some(feet) = self.world.entity(id).map(|e| e.position) else {
            return;
        };
        self.world.unstow(item);
        let y = self.ground_y(feet[0], feet[2]).unwrap_or(feet[1]);
        if let Some(entity) = self.world.entity_mut(item) {
            entity.position = [feet[0], y, feet[2]];
        }
    }

    /// The height of the ground at `x`, `z`, `None` without terrain there.
    fn ground_y(&self, x: f64, z: f64) -> Option<f64> {
        self.heights.as_deref().and_then(|h| h.height_at(x, z))
    }

    /// Drops the magazine `mag` out of the well of `weapon` held by `id`: where the launcher
    /// declares `drops` and the throw makes a loose part, it flies and becomes an item on the
    /// ground where the part rests; else it is on the ground at the feet at once.
    fn drop_magazine(&mut self, id: EntityId, weapon: EntityId, mag: EntityId) {
        self.world.unstow(mag);
        let Some(character) = self.world.entity(id) else {
            return;
        };
        let feet_y = character.position[1];
        let has_drops = self
            .world
            .entity(weapon)
            .and_then(Entity::launcher)
            .is_some_and(|l| l.drops.is_some());
        if has_drops {
            let number = self.item_magazines.get(&weapon).map_or(0, |m| m.shots);
            let carrying = self.bodies.get(&id).map_or([0.0; 3], |b| b.velocity);
            let thrown = parts::Thrown {
                entity: id,
                tick: self.tick.saturating_add(1),
                case: false,
                number,
                carrying,
                case_of: None,
                item: Some(mag),
                // Where the body carries the weapon it drops it from.
                posture: self.posture_or_default(id),
            };
            let next = self.loose.next_id();
            if let (Some(entity), Some(launcher)) = (
                self.world.entity(id),
                self.world.entity(weapon).and_then(Entity::launcher),
            ) {
                let why = self.loose.throw(
                    &self.world,
                    self.heights.as_deref(),
                    &self.index,
                    entity,
                    launcher,
                    &thrown,
                );
                if let Some(why) = why {
                    self.problem(why);
                }
            }
            if self.loose.next_id() != next
                && let Some(entity) = self.world.remove_entity(mag)
            {
                self.dropped.push(Dropped {
                    part: next.max(1),
                    entity,
                    fallback_y: feet_y,
                });
                return;
            }
        }
        self.place_on_ground(id, mag);
    }

    /// Puts the dropped magazines whose loose part came to rest (`rested`) on the ground
    /// there, snapped to it.
    pub(crate) fn settle_dropped(&mut self, rested: Vec<parts::Rested>) {
        for rest in rested {
            let Some(at) = self.dropped.iter().position(|d| d.entity.id == rest.item) else {
                continue;
            };
            let dropped = self.dropped.remove(at);
            let mut entity = dropped.entity;
            let [x, y, z] = rest.position;
            let y =
                self.ground_y(x, z)
                    .unwrap_or(if y.is_finite() { y } else { dropped.fallback_y });
            entity.position = [x, y, z];
            if let Err(why) = self.world.restore_entity(entity) {
                self.problem(format!("a dropped magazine could not land: {why}"));
            }
        }
    }

    /// After a take-over: the lists and what is kept follow the world taken over.
    pub(crate) fn sync_kits(&mut self) {
        let world = &self.world;
        self.kit_ids = Derived::new(
            self.characters
                .iter()
                .copied()
                .filter(|id| world.entity(*id).is_some_and(is_kit))
                .collect(),
        );
        let kit_ids = &self.kit_ids;
        self.kits.retain(|id, _| kit_ids.binary_search(id).is_ok());
        self.item_magazines
            .retain(|id, _| world.entity(*id).is_some_and(|e| e.launcher().is_some()));
        self.item_settings
            .retain(|id, _| world.entity(*id).is_some_and(|e| e.launcher().is_some()));
        self.chambers
            .retain(|id, _| world.entity(*id).is_some_and(Entity::is_fed));
    }

    /// Writes the weapons held as items into the state hash: the switches and reloads under
    /// way, what each weapon item keeps (timing, settings, chamber) and the magazines in
    /// flight; the rounds are the world's. Nothing for a world without any.
    pub(crate) fn hash_kits(&self, hasher: &mut StateHasher) {
        if self.kits.is_empty()
            && self.item_magazines.is_empty()
            && self.item_settings.is_empty()
            && self.chambers.is_empty()
            && self.dropped.is_empty()
            && self.kit_ids.is_empty()
        {
            return;
        }
        hasher.write_u64(HASH_MARK_KIT);
        hasher.write_u64(self.kit_ids.len() as u64);
        for id in self.kit_ids.iter() {
            hasher.write_u64(id.0);
            let held = self
                .world
                .entity(*id)
                .and_then(Entity::container)
                .and_then(|c| c.held.as_deref());
            write_opt(hasher, held);
        }
        hasher.write_u64(self.kits.len() as u64);
        for (id, kit) in &self.kits {
            hasher.write_u64(id.0);
            match &kit.switching {
                Some(s) => {
                    hasher.write_bool(true);
                    write_opt(hasher, s.from.as_deref());
                    hasher.write_str(&s.to);
                    hasher.write_u64(u64::from(s.ticks_left));
                    hasher.write_u64(u64::from(s.ticks_total));
                }
                None => hasher.write_bool(false),
            }
            write_opt(hasher, kit.previous.as_deref());
            match &kit.reload {
                Some(r) => {
                    hasher.write_bool(true);
                    hasher.write_u64(r.weapon.0);
                    hasher.write_u64(r.magazine.0);
                    hasher.write_u64(r.container.0);
                    hasher.write_str(&r.slot);
                    hasher.write_u64(u64::from(r.ticks_left));
                    hasher.write_u64(u64::from(r.ticks_total));
                }
                None => hasher.write_bool(false),
            }
        }
        hasher.write_u64(self.item_magazines.len() as u64);
        for (id, m) in &self.item_magazines {
            hasher.write_u64(id.0);
            hasher.write_u64(m.shots);
            hasher.write_f64(m.ready_in_s);
            hasher.write_bool(m.reloading);
        }
        hasher.write_u64(self.item_settings.len() as u64);
        for (id, settings) in &self.item_settings {
            hasher.write_u64(id.0);
            hasher.write_u64(u64::from(settings.mode));
            hasher.write_u64(u64::from(settings.zero));
            hasher.write_bool(settings.trigger.held_before);
            hasher.write_u64(u64::from(settings.trigger.burst_left));
        }
        hasher.write_u64(self.chambers.len() as u64);
        for (id, chambered) in &self.chambers {
            hasher.write_u64(id.0);
            write_opt(hasher, chambered.as_deref());
        }
        hasher.write_u64(self.dropped.len() as u64);
        for d in &self.dropped {
            hasher.write_u64(d.part);
            hasher.write_u64(d.entity.id.0);
        }
        // The rounds of every magazine in a well of a weapon item: the world's own text is not
        // in this hash, and what a shot or a reload changes there is state.
        let wells: Vec<(EntityId, EntityId)> = self
            .world
            .inventory_ids()
            .filter_map(|id| self.world.entity(id))
            .filter(|e| e.is_fed())
            .filter_map(|e| {
                let mag = e.container()?.slot("well")?.items.first().copied()?;
                Some((e.id, mag))
            })
            .collect();
        hasher.write_u64(wells.len() as u64);
        for (weapon, mag) in wells {
            hasher.write_u64(weapon.0);
            hasher.write_u64(mag.0);
            let runs = self
                .world
                .entity(mag)
                .and_then(Entity::magazine)
                .map(|m| m.effective_rounds())
                .unwrap_or_default();
            hasher.write_u64(runs.len() as u64);
            for run in runs {
                hasher.write_str(&run.ammo);
                hasher.write_u64(u64::from(run.n));
            }
        }
        // The characters whose trigger came held through a switch ([`Kit::trigger_held_through`]),
        // written only where one does: the hash of every other world with weapon slots is as
        // it was before the rule existed.
        let through = self
            .kits
            .iter()
            .filter(|(_, kit)| kit.trigger_held_through)
            .map(|(id, _)| id.0)
            .collect::<Vec<u64>>();
        if !through.is_empty() {
            hasher.write_u64(through.len() as u64);
            for id in through {
                hasher.write_u64(id);
            }
        }
    }
}

/// The slots a magazine may be put away in when its own slot is full: the `reload_from` slots
/// of the character, in order, as (container entity, slot name).
fn pouch_slots(world: &World, character: &Entity) -> Vec<(EntityId, String)> {
    let Some(container) = character.container() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for name in &container.reload_from {
        for (holder, _) in slots_named(world, character.id, name) {
            out.push((holder, name.clone()));
        }
    }
    out
}

/// An optional string in the hash: absent and present are not the same.
fn write_opt(hasher: &mut StateHasher, text: Option<&str>) {
    match text {
        Some(text) => {
            hasher.write_bool(true);
            hasher.write_str(text);
        }
        None => hasher.write_bool(false),
    }
}
