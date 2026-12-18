//! Incapacitation (`docs/design/ballistics.md`, *Down, revive and die*): a character whose
//! `health` carries an `incapacitation` block that is on is **down and alive** when its health
//! reaches 0, where one without it is dead at once, as it always was.
//!
//! - **The record** ([`Downed`], [`Sim::downed`]). It is made where a character goes down (a
//!   hit, a fall, the clock of a wound or of a bleeding, a command that took its health) and
//!   goes when it dies or is revived: the tick it went down in, who caused it and the zone its
//!   `down` named, the tick it dies at the start of while its clock runs, and its death once it
//!   died. State of the simulation, not of the document: the document says the health is 0
//!   (down, as ever) and its block says the character is alive; the tick and the death follow
//!   from the play, which the journal replays. The `down` event is as it always was; a `died`
//!   or a `revived` event says how it ended.
//! - **The clock.** It dies at the start of the tick it went down in plus `bleed_out_s` in
//!   whole ticks, rounded up (`cause: clock`), unless it is **stabilised** or revived.
//! - **What a treatment does to the clock** ([`Sim::treated_downed`]). A character that is
//!   down and alive takes every treatment a standing one takes, and a revive besides; while it
//!   is down a heal gives blood back but no health (it stays down until it is revived: nothing
//!   else stands it up). A heal, a dressing and a tourniquet that are done on it buy it
//!   `bleed_out_s` again from the tick they are done in; and when after a dressing or a
//!   tourniquet nothing of its wounds bleeds any more it is **stabilised**: the clock stops and
//!   it does not die of it until its bleeding starts again (a tourniquet taken off), which
//!   starts the clock anew from that tick. A splint changes nothing to the clock.
//! - **A hit on it** ([`hit`]). Its health is 0 and stays 0; a hit whose damage, in health
//!   points, is above its `die_above_damage` finishes it at once (`cause: damage`), a lighter
//!   one only moves its limbs, as before. It opens no new wound: the record of what it bled
//!   stays, so there is something to dress, and goes on growing while it is down. The blood
//!   coming back to a limb that was long without it ([`crate::ischaemia`], *Reperfusion*) is
//!   judged the same way, with its own cause: above `die_above_damage` it finishes the
//!   character (`cause: reperfusion`), a lighter release loses it nothing more.
//! - **With the block off** (every world before it) there is no record, nothing is written in
//!   the state hash, a hit, a fall or a clock at 0 kills as it did, and a revive is refused.
//! - **The tick it came back up in** ([`Sim::up_since_tick`]). A revive, or a command that
//!   gives a character down and alive its health again, keeps the tick for half a minute: a
//!   picture blends its getting up from it (`docs/design/animation.md`, *Down and alive, and
//!   getting up*). Not in the state hash, as nothing in the simulation acts on it.

use std::collections::BTreeMap;

use gamecraft_math::StateHasher;
use gamecraft_world::{Entity, EntityId, Health, Treatment as TreatmentData, World};
use serde::Serialize;

use crate::bleed::Bleeding;
use crate::events::EventKind;
use crate::treat::TreatKind;
use crate::{PendingDown, Sim, TICK_HZ, Treat};

/// The mark of the down and alive, and of the dead, in the state hash: written only where
/// there is any.
pub(crate) const HASH_MARK_DOWNED: u64 = 0xD1ED_1ACA_D1ED_1ACA;

/// How long the tick a character came back up in is kept ([`Sim::up_since_tick`]): half a
/// minute, far longer than any picture's getting up.
pub(crate) const UP_SINCE_KEPT_TICKS: u64 = 30 * TICK_HZ as u64;

/// Why a character that was down and alive died ([`EventKind::Died`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeathCause {
    /// The clock of its incapacitation ran out: `bleed_out_s` passed untreated.
    Clock,
    /// A hit on it while it was down hurt more than its `die_above_damage`.
    Damage,
    /// The blood came back to a limb that was long without it, and took more of its health
    /// than its `die_above_damage` ([`crate::ischaemia`], *Reperfusion*).
    Reperfusion,
}

impl DeathCause {
    /// Every cause, in the order the docs name them.
    pub const ALL: [DeathCause; 3] = [
        DeathCause::Clock,
        DeathCause::Damage,
        DeathCause::Reperfusion,
    ];

    /// The cause's name, as the events write it.
    pub fn name(self) -> &'static str {
        match self {
            DeathCause::Clock => "clock",
            DeathCause::Damage => "damage",
            DeathCause::Reperfusion => "reperfusion",
        }
    }

    /// The cause as the state hash writes it ([`Sim::hash_downs`]): the values the first two
    /// always had, and a third for the last.
    pub(crate) fn code(self) -> u64 {
        match self {
            DeathCause::Clock => 0,
            DeathCause::Damage => 1,
            DeathCause::Reperfusion => 2,
        }
    }
}

/// A character that is down and alive on its clock, or died of it: state of the simulation,
/// not of the document ([`Sim::downed`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Downed {
    /// The tick it went down in.
    pub since_tick: u64,
    /// Who downed it: the shooter of the round, or the character itself (a fall, a command).
    /// The `died` event's `who` when the clock ran out.
    pub who: EntityId,
    /// The zone of its body the hit that downed it was in, as its `down` event named it;
    /// `None` when it named none.
    pub zone: Option<String>,
    /// The tick it dies at the start of while its clock runs; `None` while it is stabilised
    /// (nothing of its wounds bleeds after a dressing or a tourniquet went on).
    pub dies_at_tick: Option<u64>,
    /// The tick it died at the start of, and why; `None` while it is alive.
    pub death: Option<(u64, DeathCause)>,
}

impl Downed {
    /// The record of a character with the `health` that goes down in the tick `tick`, downed
    /// by `who` in `zone`: its clock starts at the tick plus `bleed_out_s` in whole ticks
    /// (at least one: a world built in code may say nothing sensible). `None` for a health
    /// whose character at 0 is dead at once.
    pub(crate) fn of(
        health: &Health,
        who: EntityId,
        zone: Option<String>,
        tick: u64,
    ) -> Option<Downed> {
        let block = health.incapacitation()?;
        let ticks = Treat::ticks_of(block.bleed_out_s).max(1);
        Some(Downed {
            since_tick: tick,
            who,
            zone,
            dies_at_tick: Some(tick.saturating_add(ticks)),
            death: None,
        })
    }

    /// Whether it died.
    pub fn is_dead(&self) -> bool {
        self.death.is_some()
    }

    /// How long it has before its clock runs out, seconds, at the tick `tick`: `None` while it
    /// is stabilised, and for one that died.
    pub fn dies_in_s(&self, tick: u64) -> Option<f64> {
        if self.is_dead() {
            return None;
        }
        self.dies_at_tick
            .map(|at| at.saturating_sub(tick))
            .map(|ticks| ticks as f64 / f64::from(TICK_HZ))
    }
}

/// The character `id` of `world` went down in the tick `tick`, downed by `who` in `zone`
/// (the zone its `down` event names): with the block on it is down and alive, its record is
/// made in `downs` and its bleeding is kept (it goes on bleeding, to be dressed); without
/// it, it died at once: no record, and its bleeding goes, as it always did. The clock a
/// wound had started for it is dropped either way. Whether it is down and alive.
#[allow(clippy::too_many_arguments)]
pub(crate) fn goes_down(
    world: &World,
    downs: &mut BTreeMap<EntityId, Downed>,
    bleeds: &mut BTreeMap<EntityId, Bleeding>,
    pending: &mut BTreeMap<EntityId, PendingDown>,
    id: EntityId,
    who: EntityId,
    zone: Option<String>,
    tick: u64,
) -> bool {
    pending.remove(&id);
    let downed = world
        .entity(id)
        .and_then(Entity::health)
        .and_then(|health| Downed::of(health, who, zone, tick));
    match downed {
        Some(downed) => {
            downs.insert(id, downed);
            true
        }
        None => {
            downs.remove(&id);
            bleeds.remove(&id);
            false
        }
    }
}

/// A hit on the character `target` of `world` that is down, with `damage` health points after
/// the armor, in the tick `tick`, dying of `cause`: a character that is down and alive is
/// finished when the damage is above its `die_above_damage`, its death is kept in `downs`,
/// what it bled and any clock kept for it go, and the `died` event names `shooter` and the
/// `zone` (the one the round was in, else the one that downed it); a lighter hit does nothing
/// to it, and one that is down without the block is dead already. The blood coming back to a
/// limb ([`crate::ischaemia`]) is judged by the same rule with `DeathCause::Reperfusion`. The
/// event, when it died.
#[allow(clippy::too_many_arguments)]
pub(crate) fn hit_downed(
    world: &World,
    downs: &mut BTreeMap<EntityId, Downed>,
    bleeds: &mut BTreeMap<EntityId, Bleeding>,
    pending: &mut BTreeMap<EntityId, PendingDown>,
    target: EntityId,
    damage: f64,
    shooter: EntityId,
    zone: Option<String>,
    tick: u64,
    cause: DeathCause,
) -> Option<EventKind> {
    let block = world
        .entity(target)
        .and_then(Entity::health)
        .and_then(|health| health.incapacitation().cloned())?;
    let downed = downs.get_mut(&target)?;
    if downed.is_dead() || !damage.is_finite() || damage <= block.die_above_damage() {
        return None;
    }
    downed.death = Some((tick, cause));
    let zone = zone.or_else(|| downed.zone.clone());
    bleeds.remove(&target);
    pending.remove(&target);
    Some(EventKind::Died {
        who: shooter,
        target,
        zone,
        cause,
    })
}

impl Sim {
    /// The record of the character `id` while it is down and alive on its clock, or died of
    /// it ([`incapacitation`] docs): `None` for a character that is up, and for one that is
    /// down and dead at once (no block, or one that is off: it has no clock to keep).
    pub fn downed(&self, id: EntityId) -> Option<Downed> {
        self.downs.get(&id).cloned()
    }

    /// Whether the character `id` is down and dead: at health 0 with no clock of its own (a
    /// block that is off or absent: it died at once, as it always did), or one whose clock
    /// ran out or that a hit finished. A dead character is down, and nothing brings it back.
    pub fn is_dead(&self, id: EntityId) -> bool {
        self.world.entity(id).is_some_and(Entity::is_down) && !self.down_alive(id)
    }

    /// How the character `id` died, for a refusal of a treatment on it: when and of what
    /// for one that was down and alive (a clock that ran out, a hit that finished it); empty
    /// while it is down and alive or not down at all. A character that died at once, its
    /// health having no block that is on, gets that said with `at_once` (a revive says why
    /// nothing brings it back; any other treatment keeps its refusal of a world without the
    /// block, word for word).
    pub(crate) fn death_note(&self, id: EntityId, at_once: bool) -> String {
        match self.downed(id).and_then(|downed| downed.death) {
            Some((tick, cause)) => match cause {
                DeathCause::Clock => format!(" (it died in tick {tick}: its clock ran out)"),
                DeathCause::Damage => format!(" (it died in tick {tick}: a hit finished it)"),
                DeathCause::Reperfusion => format!(
                    " (it died in tick {tick}: the blood coming back to a limb finished it)"
                ),
            },
            None if at_once && self.is_dead(id) => {
                " (it died at once: its `health` has no `incapacitation` block that is on)"
                    .to_owned()
            }
            None => String::new(),
        }
    }

    /// Whether the character `id` is down and alive, on its clock.
    pub(crate) fn down_alive(&self, id: EntityId) -> bool {
        self.downs.get(&id).is_some_and(|d| d.death.is_none())
    }

    /// The tick the character `id` came back up in after lying down and alive: by a revive,
    /// or by a command that gave a character down and alive its health again; `None` while it
    /// is down, for one that never did, and `UP_SINCE_KEPT_TICKS` ticks after it. For a
    /// picture, which blends its getting up from that tick (`docs/design/animation.md`,
    /// *Down and alive, and getting up*). Not in the state hash: the `revived` event and the
    /// journal say the tick, and nothing in the simulation acts on it.
    pub fn up_since_tick(&self, id: EntityId) -> Option<u64> {
        // One the world shows down went down again, whatever way it was downed: it is not up.
        if self.world.entity(id).is_some_and(Entity::is_down) {
            return None;
        }
        self.ups.get(&id).copied()
    }

    /// The character `id` went down in the tick `tick`, downed by `who` in `zone` (the zone
    /// its `down` event names): with the block on it is down and alive, its record is made
    /// and its bleeding is kept (it goes on bleeding, to be dressed); without it, it died at
    /// once: no record, and its bleeding goes, as it always did. Whether it is down and
    /// alive. The clock a wound had started for it is dropped either way.
    pub(crate) fn goes_down(
        &mut self,
        id: EntityId,
        who: EntityId,
        zone: Option<String>,
        tick: u64,
    ) -> bool {
        // Down again: it is no longer one that came back up.
        self.ups.remove(&id);
        goes_down(
            &self.world,
            &mut self.downs,
            &mut self.bleeds,
            &mut self.pending_downs,
            id,
            who,
            zone,
            tick,
        )
    }

    /// The characters down and alive whose clock counts to `tick` or to a tick before it die
    /// now (`cause: clock`), each with a `died` event, in id order. From that tick they bleed
    /// no more: the record of what they lost goes. Nothing while nobody is down. The tick a
    /// character came back up in ([`Sim::up_since_tick`]) goes half a minute after it.
    pub(crate) fn expire_downs(&mut self, tick: u64) -> Vec<EventKind> {
        if !self.ups.is_empty() {
            // A round, a fall or a command can down a character by a way that does not pass
            // by [`Sim::goes_down`]: the record of one the world shows down goes here.
            self.ups.retain(|id, since| {
                tick.saturating_sub(*since) <= UP_SINCE_KEPT_TICKS
                    && !self.world.entity(*id).is_some_and(Entity::is_down)
            });
        }
        let due: Vec<EntityId> = self
            .downs
            .iter()
            .filter(|(_, downed)| {
                !downed.is_dead() && downed.dies_at_tick.is_some_and(|at| at <= tick)
            })
            .map(|(id, _)| *id)
            .collect();
        let mut events = Vec::new();
        for id in due {
            if let Some(kind) = self.dies(&id, None, tick, DeathCause::Clock) {
                events.push(kind);
            }
        }
        events
    }

    /// The character `id` that is down and alive dies in the tick `tick` of `cause`: its
    /// death is kept, what it bled and any clock still kept for it go, and the `died` event
    /// says it, `who` being `by` when a round finished it and else the one that downed it.
    /// `None` when it is not down and alive. The treatments on it and the ones it applies are
    /// dropped by the next [`Sim::drop_broken_treatments`], reason `dead`.
    fn dies(
        &mut self,
        id: &EntityId,
        by: Option<EntityId>,
        tick: u64,
        cause: DeathCause,
    ) -> Option<EventKind> {
        let downed = self.downs.get_mut(id)?;
        if downed.is_dead() {
            return None;
        }
        downed.death = Some((tick, cause));
        let who = by.unwrap_or(downed.who);
        let zone = downed.zone.clone();
        self.bleeds.remove(id);
        self.pending_downs.remove(id);
        Some(EventKind::Died {
            who,
            target: *id,
            zone,
            cause,
        })
    }

    /// The treatment `kind` is done on the character `target` in the tick `tick`
    /// ([`incapacitation`] docs): what it does to the clock of a character that is down and
    /// alive. A heal, a dressing and a tourniquet put on buy it `bleed_out_s` again from this
    /// tick; when after a dressing or a tourniquet nothing of its wounds bleeds any more it
    /// is stabilised, the clock stops; a tourniquet taken off that leaves something bleeding
    /// again starts the clock of a stabilised character anew. A splint and a revive change
    /// nothing to it (a revive ends the down, [`Sim::revive`]).
    pub(crate) fn treated_downed(
        &mut self,
        target: EntityId,
        kind: TreatKind,
        remove: bool,
        tick: u64,
    ) {
        let Some(downed) = self.downs.get_mut(&target) else {
            return;
        };
        if downed.is_dead() {
            return;
        }
        let Some(block) = self
            .world
            .entity(target)
            .and_then(Entity::health)
            .and_then(|health| health.incapacitation().cloned())
        else {
            return;
        };
        let bleeding = self.bleeds.get(&target);
        let wounds = bleeding.is_some_and(|b| b.zones.iter().any(|z| z.wound_ul_per_min > 0));
        let stopped = wounds && bleeding.is_some_and(|b| b.rate_ul_per_min == 0);
        let again = || Some(tick.saturating_add(Treat::ticks_of(block.bleed_out_s).max(1)));
        match (kind, remove) {
            (TreatKind::Heal, _) => downed.dies_at_tick = again(),
            (TreatKind::Tourniquet, false) | (TreatKind::Dressing, _) => {
                downed.dies_at_tick = if stopped { None } else { again() };
            }
            (TreatKind::Tourniquet, true) => {
                if !stopped && downed.dies_at_tick.is_none() {
                    downed.dies_at_tick = again();
                }
            }
            (TreatKind::Splint, _) | (TreatKind::Revive, _) => {}
        }
    }

    /// The revive `data` is done on the character `target` by `treater` in the tick `tick`:
    /// the character is up from this tick with the share of its `max` health the item names
    /// or, left out, its own block ([`Treatment::revive_health`]), never above `max`; its
    /// record goes, and its bleeding counts again from what was lost (so with more lost than
    /// its `bleed_down_share` it goes down again at the next tick unless the bleeding is
    /// stopped or blood is given back). The `revived` event; `None` when the character is not
    /// down and alive (it died meanwhile: nothing is applied) or its `max` health is nothing
    /// sensible (a world built in code: it stays down). The tick it is up from is kept half a
    /// minute for a picture ([`Sim::up_since_tick`]).
    pub(crate) fn revive(
        &mut self,
        target: EntityId,
        treater: EntityId,
        data: &TreatmentData,
        tick: u64,
    ) -> Option<EventKind> {
        let block = self
            .world
            .entity(target)
            .and_then(Entity::health)
            .and_then(|health| health.incapacitation().cloned())?;
        if !self.down_alive(target) {
            return None;
        }
        let max = self
            .world
            .entity(target)
            .and_then(Entity::health)
            .map_or(f64::NAN, |health| health.max);
        let health = (data.revive_health(block.revive_health) * max).min(max);
        if !(health.is_finite() && health > 0.0) {
            return None;
        }
        self.downs.remove(&target);
        self.ups.insert(target, tick);
        if let Some(health_now) = self.world.entity_mut(target).and_then(Entity::health_mut) {
            health_now.current = health;
        }
        Some(EventKind::Revived {
            who: treater,
            target,
            health,
        })
    }

    /// Keeps the records over a take-over: a character the new world still shows as down
    /// keeps its clock (the record goes with the character), one it shows as up again (a
    /// command gave it health, or raised the dead) loses it, and one it shows as down, with
    /// the block on and no record (a command took its health, or the world began so), went
    /// down by a command: no event, and its clock starts here, the character itself its
    /// cause. What a character that is down and alive bled is kept with it.
    pub(crate) fn sync_downs(&mut self, world: &World) {
        // One the new world shows up again, alive, came back up from here: a command gave a
        // character down and alive its health. The dead raised by a command did not get up
        // from lying alive, and keeps no tick.
        let up_again: Vec<EntityId> = self
            .downs
            .iter()
            .filter(|(id, downed)| {
                !downed.is_dead()
                    && self.bodies.contains_key(id)
                    && world.entity(**id).is_some_and(|e| !e.is_down())
            })
            .map(|(id, _)| *id)
            .collect();
        self.downs.retain(|id, _| {
            self.bodies.contains_key(id) && world.entity(*id).is_some_and(Entity::is_down)
        });
        for id in up_again {
            self.ups.insert(id, self.tick);
        }
        self.ups.retain(|id, _| {
            self.bodies.contains_key(id) && world.entity(*id).is_some_and(|e| !e.is_down())
        });
        let started: Vec<(EntityId, Downed)> = self
            .bodies
            .keys()
            .filter_map(|id| {
                let health = world.entity(*id).and_then(Entity::health)?;
                if !health.is_down() || self.downs.contains_key(id) {
                    return None;
                }
                Downed::of(health, *id, None, self.tick).map(|downed| (*id, downed))
            })
            .collect();
        self.downs.extend(started);
    }

    /// Every character down and alive or dead of it, in id order: the tick it went down in,
    /// the tick its clock counts to (none: stabilised), who caused it, the zone, and the tick
    /// and the cause of its death (none while it lives), under a mark of its own written only
    /// where there is any, so a world where nobody is down and alive hashes as it did.
    pub(crate) fn hash_downs(&self, hasher: &mut StateHasher) {
        if self.downs.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_DOWNED);
        hasher.write_u64(self.downs.len() as u64);
        for (id, downed) in &self.downs {
            hasher.write_u64(id.0);
            hasher.write_u64(downed.since_tick);
            hasher.write_u64(downed.dies_at_tick.unwrap_or(u64::MAX));
            hasher.write_u64(downed.who.0);
            match &downed.zone {
                Some(zone) => {
                    hasher.write_u64(1);
                    hasher.write_str(zone);
                }
                None => hasher.write_u64(0),
            }
            match downed.death {
                Some((tick, cause)) => {
                    hasher.write_u64(tick);
                    hasher.write_u64(cause.code());
                }
                None => {
                    hasher.write_u64(u64::MAX);
                    hasher.write_u64(u64::MAX);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_world::{
        Character, Component, EntityDraft, Incapacitation, Terrain, TreatmentKind,
    };

    /// A flat range that begins with the target down and alive (at 0 health, the block on:
    /// ten seconds, brought back with three tenths of it) and a medic in full health beside it.
    fn field() -> (Sim, EntityId, EntityId) {
        let mut world = World::new("range", 1);
        world.terrain = Some(Terrain {
            size_m: 64.0,
            cell_m: 2.0,
            source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
            ..Terrain::default()
        });
        let body =
            |name: &str, at: [f64; 3], current: f64, block: Option<Incapacitation>| EntityDraft {
                name: name.into(),
                position: at,
                components: vec![
                    Component::Character(Character::default()),
                    Component::Health(Health {
                        max: 100.0,
                        current,
                        incapacitation: block,
                        ..Health::default()
                    }),
                ],
                ..EntityDraft::default()
            };
        let target = world
            .add_entity(body(
                "Target",
                [0.0, 0.0, 0.0],
                0.0,
                Some(Incapacitation {
                    enabled: true,
                    bleed_out_s: 10.0,
                    revive_health: 0.3,
                    die_above_damage: None,
                }),
            ))
            .expect("a valid entity");
        let medic = world
            .add_entity(body("Medic", [1.0, 0.0, 0.0], 100.0, None))
            .expect("a valid entity");
        let mut sim = Sim::new(world).expect("a valid world");
        sim.step(5);
        (sim, target, medic)
    }

    #[test]
    fn the_tick_a_character_came_up_in_is_kept_half_a_minute_and_is_in_no_state_hash() {
        let (mut sim, target, medic) = field();
        assert!(sim.down_alive(target));
        assert_eq!(sim.up_since_tick(target), None, "it has not come up");
        let revive = TreatmentData {
            kind: TreatmentKind::Revive,
            applies_to: None,
            duration_s: 1.0,
            stop_share: None,
            function_share: None,
            health_per_s: None,
            blood_ml_per_s: None,
            up_to: None,
            revive_health: None,
        };
        let revived = sim
            .revive(target, medic, &revive, sim.tick())
            .expect("a character down and alive is revived");
        assert_eq!(revived.name(), "revived");
        assert_eq!(sim.up_since_tick(target), Some(5));
        assert_eq!(sim.up_since_tick(medic), None);
        // In no state hash: with the record gone the hash is the same.
        let hashed = sim.state_hash();
        sim.ups.clear();
        assert_eq!(
            sim.state_hash(),
            hashed,
            "the tick a character came up in is in no state hash"
        );
        // Kept half a minute from the tick it came up in, then gone.
        sim.ups.insert(target, 5);
        sim.step(1800);
        assert_eq!(sim.tick(), 1805);
        assert_eq!(sim.up_since_tick(target), Some(5));
        sim.step(1);
        assert_eq!(sim.tick(), 1806);
        assert_eq!(sim.up_since_tick(target), None);
    }
}
