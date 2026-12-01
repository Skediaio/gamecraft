//! Treatment (`docs/design/ballistics.md`, *Bleeding*): a character applies a treatment to a
//! zone of a body as an input ([`crate::Sim::treat`]), and a tourniquet on a limb's zone stops
//! that zone's bleeding.
//!
//! - **An input with a duration the game supplies.** `sim.input {entity, treat: {target, zone,
//!   kind, duration_s}}`: whoever writes a character's input makes it treat, as it makes it
//!   walk or crouch, and `entity` may be the target itself (self-aid). The engine has no item
//!   data: how long tying one takes is the game's, and it comes in as `duration_s` (0 to
//!   [`MAX_TREAT_S`]), in whole ticks, rounded up.
//! - **While it is applied nothing changes**: the zone keeps bleeding. One application per
//!   treater at a time; a new `treat` of the same treater replaces it (`treatment_dropped`,
//!   `replaced`). When the treater or the target goes down, or either leaves the running
//!   world, the application is dropped (`down`, `removed`) and nothing is applied.
//! - **When it is done**, at the start of the tick `start + ticks`: a tourniquet takes its
//!   zone's rate away from the character's ([`crate::bleed::Bleeding::tourniquet`]); the blood
//!   already lost stays lost; the zone is marked, so a later wound there opens no bleeding
//!   wound, while wounds on other zones still do. The tick the remaining bleeding downs the
//!   character at is computed again, as a wound computes it, and replaces the pending slot
//!   that counted the bleed; when nothing bleeds any more that slot goes. A slot a zone's
//!   clock (`down_after_s`) holds is not touched. A down due in the same tick comes first.

use gamecraft_world::{Entity, EntityId};
use serde::{Deserialize, Serialize};

use crate::bleed::Bleeding;
use crate::events::EventKind;
use crate::{Cause, PendingDown, Sim, SimError, TICK_HZ};

/// Most seconds an application may take (`duration_s`): ten minutes, the longest step.
pub const MAX_TREAT_S: f64 = 600.0;

/// What a character applies to a zone of a body (`sim.input` `treat.kind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TreatKind {
    /// A band round a limb, above the wound: from the tick it is on, no more blood leaves
    /// that zone, and a later wound there opens no bleeding wound. Zones without a limb
    /// (truncal) cannot have one. Nothing takes one off again yet (*Open*).
    Tourniquet,
}

impl TreatKind {
    /// Every kind there is, in the order the docs name them.
    pub const ALL: [TreatKind; 1] = [TreatKind::Tourniquet];

    /// The kind's name, as `sim.input` takes it and the events write it.
    pub fn name(self) -> &'static str {
        match self {
            TreatKind::Tourniquet => "tourniquet",
        }
    }

    /// The kind of that name; `None` for any other text.
    pub fn parse(name: &str) -> Option<TreatKind> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }
}

/// What a treatment asks for: the `treat` of an input ([`crate::Sim::treat`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Treat {
    /// The character treated: another one, or the treater itself (self-aid).
    pub target: EntityId,
    /// The zone of its body, as the body names it (`leg_right`). A zone without a `limb`
    /// cannot be treated: no tourniquet reaches it.
    pub zone: String,
    /// What is applied.
    pub kind: TreatKind,
    /// How long the application takes, seconds, 0 to [`MAX_TREAT_S`]: the game's number, from
    /// its own item data.
    pub duration_s: f64,
}

impl Treat {
    /// How many ticks the application takes: `ceil(duration_s * TICK_HZ)`; 0 for seconds
    /// that are not a number, which [`Sim::treat`] refuses anyway.
    pub fn ticks(&self) -> u64 {
        let ticks = (self.duration_s * f64::from(TICK_HZ)).ceil();
        // A cast saturates and makes a NaN 0; the seconds are checked before this is used.
        if ticks.is_finite() && ticks >= 0.0 {
            ticks as u64
        } else {
            0
        }
    }
}

/// Why an application was dropped before it was done ([`EventKind::TreatmentDropped`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DropReason {
    /// The treater or the target went down.
    Down,
    /// The treater or the target left the running world.
    Removed,
    /// The treater started another treatment: one application per character at a time.
    Replaced,
}

/// An application in progress on a character, as `sim.state` lists it
/// ([`Sim::treating`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Treating {
    /// The character that applies it: the character itself for self-aid.
    pub treater: EntityId,
    /// What is applied.
    pub kind: TreatKind,
    /// The zone of the character's body.
    pub zone: String,
    /// The tick the application is done at the start of.
    pub done_at_tick: u64,
}

/// An application in progress, by treater ([`Sim::treatments`]): state of the simulation, not
/// of the document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Treatment {
    /// The character treated.
    pub(crate) target: EntityId,
    /// The zone of its body.
    pub(crate) zone: String,
    /// What is applied.
    pub(crate) kind: TreatKind,
    /// The tick the treatment was asked for in: the simulation's tick then.
    pub(crate) started_tick: u64,
    /// The tick the application is done at the start of: `started_tick` plus its ticks.
    pub(crate) done_at_tick: u64,
}

impl Sim {
    /// Why `treater` cannot start `treat` now, if it cannot: the treater is down or is no
    /// character, the seconds are out of range, the target is down or is no body that can
    /// bleed, or the zone is not one of its zones, has no limb, has a tourniquet on already
    /// or is being tied one by another character. Every sentence names the field.
    fn treat_refusal(&self, treater: EntityId, treat: &Treat) -> Option<SimError> {
        match self.world.entity(treater) {
            None => return Some(SimError::NoEntity(treater)),
            Some(e) if e.character().is_none() => return Some(SimError::NotACharacter(treater)),
            Some(e) if e.is_down() => {
                return Some(SimError::BadInput(format!(
                    "`entity` names {treater}, which is down (its health is 0) and does \
                     nothing; a character that is down applies no treatment"
                )));
            }
            _ => {}
        }
        if !treat.duration_s.is_finite() || !(0.0..=MAX_TREAT_S).contains(&treat.duration_s) {
            return Some(SimError::BadInput(format!(
                "`treat.duration_s` is {}; it must be from 0 to {MAX_TREAT_S} seconds, how long \
                 the application takes",
                treat.duration_s
            )));
        }
        let Some(target) = self.world.entity(treat.target) else {
            return Some(SimError::NoEntity(treat.target));
        };
        if target.character().is_none() {
            return Some(SimError::BadInput(format!(
                "`treat.target` names entity {}, which has no `character` component, so it is \
                 no body to treat",
                treat.target
            )));
        }
        if target.is_down() {
            return Some(SimError::BadInput(format!(
                "`treat.target` names entity {}, which is down (its health is 0): nothing can \
                 be applied to it any more",
                treat.target
            )));
        }
        if target.health().is_none() {
            return Some(SimError::BadInput(format!(
                "`treat.target` names entity {}, which has no `health` component: it has no \
                 blood to lose, so there is nothing a treatment can stop",
                treat.target
            )));
        }
        let zones = target.zones();
        let Some(zone) = zones.iter().find(|z| z.name == treat.zone) else {
            let names: Vec<&str> = zones.iter().map(|z| z.name.as_str()).collect();
            return Some(SimError::BadInput(format!(
                "`treat.zone` is {:?}: entity {} has no hit zone of that name; its zones are {}",
                treat.zone,
                treat.target,
                names.join(", ")
            )));
        };
        if zone.limb.is_none() {
            let limbs: Vec<&str> = zones
                .iter()
                .filter(|z| z.limb.is_some())
                .map(|z| z.name.as_str())
                .collect();
            let which = if limbs.is_empty() {
                "none of its zones has one".to_owned()
            } else {
                format!("its zones with a limb are {}", limbs.join(", "))
            };
            return Some(SimError::BadInput(format!(
                "`treat.zone` is {:?}: the {} is truncal (it has no `limb`), and a {} does not \
                 reach it; {}",
                treat.zone,
                treat.zone,
                treat.kind.name(),
                which
            )));
        }
        if self
            .bleeds
            .get(&treat.target)
            .is_some_and(|b| b.is_tourniqueted(&treat.zone))
        {
            return Some(SimError::BadInput(format!(
                "`treat.zone` is {:?}: hit zone {} of entity {} has a tourniquet on already",
                treat.zone, treat.zone, treat.target
            )));
        }
        if let Some((other, done_at_tick)) = self
            .treatments
            .iter()
            .find(|(who, t)| **who != treater && t.target == treat.target && t.zone == treat.zone)
            .map(|(who, t)| (*who, t.done_at_tick))
        {
            return Some(SimError::BadInput(format!(
                "`treat.zone` is {:?}: entity {other} is applying a {} to hit zone {} of \
                 entity {} already, done at tick {done_at_tick}; wait for its `treated` or \
                 `treatment_dropped` event",
                treat.zone,
                treat.kind.name(),
                treat.zone,
                treat.target
            )));
        }
        if !self
            .bleeds
            .get(&treat.target)
            .is_none_or(|b| b.has_room_for(&treat.zone))
        {
            return Some(SimError::BadInput(format!(
                "`treat.zone` is {:?}: the record of what entity {} bled keeps at most {} \
                 zones and has them all, so hit zone {} cannot be marked",
                treat.zone,
                treat.target,
                gamecraft_world::limits::MAX_ZONES,
                treat.zone
            )));
        }
        None
    }

    /// Whether `treater` may start `treat` now, with every refusal [`Sim::treat`] gives,
    /// changing nothing: for a host that applies other changes of the same command only when
    /// the whole of it will run.
    pub fn check_treat(&self, treater: EntityId, treat: &Treat) -> Result<(), SimError> {
        match self.treat_refusal(treater, treat) {
            Some(refused) => Err(refused),
            None => Ok(()),
        }
    }

    /// Makes the character `treater` start applying `treat` to `treat.target`: a `treating`
    /// event says when it will be done, at the start of tick `tick + ceil(duration_s *
    /// TICK_HZ)`. The zone keeps bleeding meanwhile. One application per character at a time:
    /// the treater's earlier one, if any, is replaced (a `treatment_dropped` event, reason
    /// `replaced`) and this one takes its place. Refused, naming the field, when the treater
    /// or the target is down, the seconds are out of range, the target is no character that
    /// can bleed, or the zone is not one of its zones, has no limb (truncal), has a
    /// tourniquet on already or is being tied one by another character; nothing changes then.
    pub fn treat(&mut self, treater: EntityId, treat: Treat) -> Result<(), SimError> {
        if let Some(refused) = self.treat_refusal(treater, &treat) {
            return Err(refused);
        }
        let tick = self.tick;
        let ticks = treat.ticks();
        let treatment = Treatment {
            target: treat.target,
            zone: treat.zone,
            kind: treat.kind,
            started_tick: tick,
            done_at_tick: tick.saturating_add(ticks),
        };
        let event = EventKind::Treating {
            who: treater,
            target: treatment.target,
            zone: treatment.zone.clone(),
            kind: treatment.kind,
            done_at_tick: treatment.done_at_tick,
        };
        if let Some(old) = self.treatments.insert(treater, treatment) {
            self.push_event(
                tick,
                EventKind::TreatmentDropped {
                    who: treater,
                    target: old.target,
                    zone: old.zone,
                    kind: old.kind,
                    reason: DropReason::Replaced,
                },
            );
        }
        self.push_event(tick, event);
        Ok(())
    }

    /// The zones of the character `id` a tourniquet is on, in the order they went on; empty
    /// while it has none. A zone with one bleeds no more, and a wound there opens no bleeding
    /// wound, until the character goes down.
    pub fn tourniquets(&self, id: EntityId) -> impl Iterator<Item = &str> {
        self.bleeds
            .get(&id)
            .map(Bleeding::tourniquets)
            .into_iter()
            .flatten()
    }

    /// The treatment being applied to the character `id` that will be done first (the lowest
    /// treater on a tie): `None` while none is.
    pub fn treating(&self, id: EntityId) -> Option<Treating> {
        self.treatments
            .iter()
            .filter(|(_, t)| t.target == id)
            .min_by_key(|(_, t)| t.done_at_tick)
            .map(|(treater, t)| Treating {
                treater: *treater,
                kind: t.kind,
                zone: t.zone.clone(),
                done_at_tick: t.done_at_tick,
            })
    }

    /// The applications that cannot be finished any more, dropped with a `treatment_dropped`
    /// event each, in id order of the treater: the treater or the target went down (`down`),
    /// or left the running world (`removed`; a target that lost its health too). Run at the
    /// end of a take-over and of every tick, and before a tick's applications are finished,
    /// so nothing is applied by or to a character that is down. Nothing while nobody treats.
    pub(crate) fn drop_broken_treatments(&mut self) -> Vec<EventKind> {
        let mut events = Vec::new();
        if self.treatments.is_empty() {
            return events;
        }
        let ended: Vec<(EntityId, DropReason)> = self
            .treatments
            .iter()
            .filter_map(|(treater, t)| {
                self.ended(treater, false)
                    .or_else(|| self.ended(&t.target, true))
                    .map(|reason| (*treater, reason))
            })
            .collect();
        for (treater, reason) in ended {
            if let Some(t) = self.treatments.remove(&treater) {
                events.push(EventKind::TreatmentDropped {
                    who: treater,
                    target: t.target,
                    zone: t.zone,
                    kind: t.kind,
                    reason,
                });
            }
        }
        events
    }

    /// Why the character `id` can no longer give a treatment (or, with `as_target`, take
    /// one): it is no character of the running world any more, it is down, or a target that
    /// has no health any more; `None` while it can.
    fn ended(&self, id: &EntityId, as_target: bool) -> Option<DropReason> {
        let Some(entity) = self
            .world
            .entity(*id)
            .filter(|_| self.bodies.contains_key(id))
        else {
            return Some(DropReason::Removed);
        };
        if entity.is_down() {
            return Some(DropReason::Down);
        }
        if as_target && entity.health().is_none() {
            return Some(DropReason::Removed);
        }
        None
    }

    /// The applications done at the start of tick `tick`, applied in id order of the treater
    /// with a `treated` event each: their treater and target are up, as
    /// [`Sim::drop_broken_treatments`] ran first.
    pub(crate) fn finish_treatments(&mut self, tick: u64) -> Vec<EventKind> {
        let due: Vec<EntityId> = self
            .treatments
            .iter()
            .filter(|(_, t)| t.done_at_tick <= tick)
            .map(|(treater, _)| *treater)
            .collect();
        let mut events = Vec::new();
        for treater in due {
            let Some(treatment) = self.treatments.remove(&treater) else {
                continue;
            };
            let down_at_tick = match treatment.kind {
                TreatKind::Tourniquet => self.tourniquet(treatment.target, &treatment.zone, tick),
            };
            events.push(EventKind::Treated {
                who: treater,
                target: treatment.target,
                zone: treatment.zone,
                kind: treatment.kind,
                down_at_tick,
            });
        }
        events
    }

    /// A tourniquet goes on `zone` of `target` in the tick `tick` ([`bleed`],
    /// [`Bleeding::tourniquet`]): the zone's rate leaves the character's, its loss stays and
    /// it is marked. The slot that counted the bleeding is computed again at the rate that
    /// remains, as a new wound computes it, and goes when nothing bleeds any more; a slot a
    /// zone's clock holds is not touched (it was the earlier, and the bleeding only comes
    /// later now). What the slot says after: the tick the character will go down in, `None`
    /// when no clock counts any more.
    fn tourniquet(&mut self, target: EntityId, zone: &str, tick: u64) -> Option<u64> {
        let Some(health) = self.world.entity(target).and_then(Entity::health).cloned() else {
            return self.pending_downs.get(&target).map(|p| p.at_tick);
        };
        let bleeding = self
            .bleeds
            .entry(target)
            .or_insert_with(|| Bleeding::of(&health));
        bleeding.tourniquet(zone, tick);
        let slot = self.pending_downs.get(&target)?;
        if slot.cause != Cause::Bleed {
            return Some(slot.at_tick);
        }
        let Some(bleeding) = self.bleeds.get(&target) else {
            self.pending_downs.remove(&target);
            return None;
        };
        if bleeding.rate_ul_per_min == 0 {
            self.pending_downs.remove(&target);
        } else {
            let top = bleeding.top();
            self.pending_downs.insert(
                target,
                PendingDown {
                    at_tick: bleeding.down_tick(),
                    zone: top.map_or_else(String::new, |z| z.name.clone()),
                    shooter: top.and_then(|z| z.shooter).unwrap_or(slot.shooter),
                    cause: Cause::Bleed,
                },
            );
        }
        self.pending_downs.get(&target).map(|p| p.at_tick)
    }
}
