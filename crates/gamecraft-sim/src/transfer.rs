//! Transfers by characters landing, and the load they carry (`docs/design/inventory.md`).
//!
//! A character's moves, pick ups and drops wait in its `transfers`, in the world: each carries
//! the tick it lands in. At the start of a tick the simulation lands the first of every
//! character whose tick has come ([`Sim::finish_transfers`]): the world checks it again
//! ([`gamecraft_world::World::apply_transfer`]: reach, state, the slot's rules), makes it or
//! refuses it, and the world is taken over as after a command, so what is derived from it (the
//! index, the static hash, the load) follows. The events are `item_moved`, `item_picked`,
//! `item_dropped` and, for a refusal, `inventory_failed`. A character with transfers under way
//! does not fire, aim or reload ([`Sim::is_transferring`]).
//!
//! The load: the speed, the sway and the fatigue factors a `load` curve makes of what a
//! character carries are kept per character while they are not 1, worked out when what it
//! carries changes (a take-over), never per tick.

use crate::Sim;
use crate::events::{EventKind, ItemPlace};
use gamecraft_world::{
    Applied, Character, EntityId, LoadFactors, StowError, Transfer, TransferKind,
};
use std::borrow::Cow;

impl Sim {
    /// Whether `id` has transfers under way: it fires, aims and reloads nothing meanwhile.
    pub fn is_transferring(&self, id: EntityId) -> bool {
        self.world.is_transferring(id)
    }

    /// The factors the carried load makes of the speed, the sway and the fatigue of
    /// character `id`: no effect (1) for a character without a `load`.
    pub fn load_factors(&self, id: EntityId) -> LoadFactors {
        self.loads.get(&id).copied().unwrap_or(LoadFactors::NONE)
    }

    /// `character` with the walking and running speeds its load allows: the same character
    /// when there is no load to speak of.
    pub(crate) fn loaded<'a>(&self, id: EntityId, character: &'a Character) -> Cow<'a, Character> {
        match self.loads.get(&id) {
            Some(f) if f.speed != 1.0 => {
                let mut slowed = character.clone();
                slowed.walk_speed_mps *= f.speed;
                slowed.run_speed_mps *= f.speed;
                Cow::Owned(slowed)
            }
            _ => Cow::Borrowed(character),
        }
    }

    /// [`Sim::loaded`], and for a character that drags a body the walking and running speeds
    /// of its `drag` block's share too ([`crate::drag`] docs): it never runs while it drags.
    pub(crate) fn loaded_for_a_drag<'a>(
        &self,
        id: EntityId,
        character: &'a Character,
    ) -> Cow<'a, Character> {
        let loaded = self.loaded(id, character);
        if !self.dragging.contains_key(&id) {
            return loaded;
        }
        let share = character.drag.map(|drag| drag.speed_share()).unwrap_or(1.0);
        let mut slowed = loaded.into_owned();
        slowed.walk_speed_mps *= share;
        slowed.run_speed_mps = slowed.walk_speed_mps;
        Cow::Owned(slowed)
    }

    /// Works out the load factors of character `id` again from the world as it is.
    fn refresh_load(&mut self, id: EntityId) {
        let has_curve = self
            .world
            .entity(id)
            .and_then(gamecraft_world::Entity::character)
            .is_some_and(|c| c.load.is_some());
        let factors = has_curve
            .then(|| self.world.load_report(id))
            .flatten()
            .map(|r| LoadFactors {
                speed: r.speed,
                sway: r.sway,
                fatigue: r.fatigue,
            })
            .filter(|f| *f != LoadFactors::NONE);
        match factors {
            Some(f) => {
                self.loads.insert(id, f);
            }
            None => {
                self.loads.remove(&id);
            }
        }
    }

    /// Brings the load factors up to date after a take-over: for everything when `touched`
    /// is `None`, else for the characters that hold an entity the change touched (and the
    /// touched characters themselves).
    pub(crate) fn sync_loads(&mut self, touched: Option<&[EntityId]>) {
        match touched {
            None => {
                self.loads.clear();
                let ids: Vec<EntityId> = self.characters.to_vec();
                for id in ids {
                    self.refresh_load(id);
                }
            }
            Some(ids) => {
                self.loads.retain(|id, _| self.bodies.contains_key(id));
                for &id in ids {
                    let holder = self.world.holder_of(id);
                    self.refresh_load(id);
                    if holder != id {
                        self.refresh_load(holder);
                    }
                }
            }
        }
    }

    /// The events of one landed transfer. A drop or a throw that let go of the item from the
    /// hand (`released`) says where it left and how fast; one that could not (a sentence in
    /// `problems`) lands as a drop at rest, and says that.
    fn transfer_event(
        who: EntityId,
        kind: TransferKind,
        applied: &Applied,
        world: &gamecraft_world::World,
        released: Option<&crate::loose::Released>,
    ) -> Option<EventKind> {
        let place = |inside: gamecraft_world::Inside| {
            let slot = world
                .entity(inside.container)
                .and_then(gamecraft_world::Entity::container)
                .and_then(|c| c.slots.get(inside.slot))
                .map_or_else(String::new, |s| s.name.clone());
            ItemPlace {
                container: inside.container,
                slot,
                index: inside.index,
            }
        };
        let from = |position: [f64; 3]| released.map_or(position, |r| r.from);
        let velocity = || released.map_or([0.0; 3], |r| r.velocity);
        match (kind, applied.to, applied.position) {
            (TransferKind::Pickup, Some(to), _) => Some(EventKind::ItemPicked {
                who,
                item: applied.item,
                to: place(to),
            }),
            (_, Some(to), _) => Some(EventKind::ItemMoved {
                who,
                item: applied.item,
                from: applied.from.map(place),
                to: place(to),
            }),
            (TransferKind::Throw, None, Some(position)) => Some(EventKind::ItemThrown {
                who,
                item: applied.item,
                from: from(position),
                velocity: velocity(),
                speed_mps: released.map_or(0.0, |r| r.speed_mps),
            }),
            (_, None, Some(position)) => Some(EventKind::ItemDropped {
                who,
                item: applied.item,
                position,
                from: from(position),
                velocity: velocity(),
            }),
            (_, None, None) => None,
        }
    }

    /// Lands the first transfer of every character whose tick has come (`stepping` is the tick
    /// about to run), in id order of the characters: made, or refused with an
    /// `inventory_failed` that names the reason; either way it leaves the queue. A drop or a
    /// throw lets go of the item from the hand, where the physics takes it as a rigid body
    /// until it lies still ([`crate::loose`]). The world is taken over after each, as after a
    /// command. The events, in that order.
    pub(crate) fn finish_transfers(&mut self, stepping: u64) -> Vec<EventKind> {
        let due: Vec<(EntityId, Transfer)> = self
            .world
            .movers()
            .filter_map(|who| {
                let first = self.world.transfers_of(who).first()?;
                (first.done_tick <= stepping).then(|| (who, first.clone()))
            })
            .collect();
        let mut events = Vec::new();
        for (who, transfer) in due {
            let mut next = self.world.clone();
            let outcome = next.apply_transfer(who, &transfer);
            next.pop_transfer(who);
            // Out of a slot and into the hand: the item is put where the hand is, with a body.
            let released = match &outcome {
                Ok(applied) if transfer.kind.releases() => {
                    let release = match transfer.kind {
                        TransferKind::Throw => crate::loose::Release::Throw {
                            speed_mps: transfer.speed_mps.unwrap_or(0.0),
                            toward: transfer.toward.as_ref(),
                        },
                        _ => crate::loose::Release::Drop {
                            at: transfer.at.as_ref().map_or(&[0.0; 3], |at| at),
                        },
                    };
                    match self.release_item(&mut next, who, applied.item, release) {
                        Ok(released) => Some(released),
                        Err(why) => {
                            self.problem(format!(
                                "item {} could not be let go from the hand: {why}; it is                                  dropped where it was aimed, at rest",
                                applied.item
                            ));
                            None
                        }
                    }
                }
                _ => None,
            };
            let mut event = match &outcome {
                Ok(applied) => {
                    Self::transfer_event(who, transfer.kind, applied, &next, released.as_ref())
                }
                Err(e) => Some(failure(who, transfer.item, e)),
            };
            if self.replace_world(next).is_err() {
                // The change did not hold as a world: the transfer is dropped, nothing moves.
                let mut dropped = self.world.clone();
                dropped.pop_transfer(who);
                let _ = self.replace_world(dropped);
                event = Some(EventKind::InventoryFailed {
                    who,
                    item: transfer.item,
                    reason: "invalid".to_owned(),
                    message: "invalid: the world would no longer be valid".to_owned(),
                });
            } else if let (Some(released), Ok(applied)) = (released, outcome.as_ref()) {
                // The body exists now: it leaves the hand with its speed.
                self.start_loose(who, applied.item, &released);
            }
            if transfer.kind.releases()
                && let Ok(applied) = &outcome
                && !matches!(event, Some(EventKind::InventoryFailed { .. }))
            {
                let thrown = transfer.kind == TransferKind::Throw;
                self.light_fuze(who, applied.item, thrown, stepping);
            }
            events.extend(event);
        }
        events
    }
}

/// The `inventory_failed` event of a refusal.
fn failure(who: EntityId, item: EntityId, e: &StowError) -> EventKind {
    let (reason, message) = match e {
        StowError::Refused(r) => (r.reason.name(), r.message.clone()),
        StowError::Bad(m) => ("invalid", format!("invalid: {m}")),
    };
    EventKind::InventoryFailed {
        who,
        item,
        reason: reason.to_owned(),
        message,
    }
}
