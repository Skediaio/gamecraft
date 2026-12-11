//! What a tourniquet left on costs the limb it is tied to (`docs/design/ballistics.md`,
//! *Treatment and healing*: ischaemia). The engine has the rule and a pack has the numbers:
//! the `ischaemia` block of a limb's zone says how long the limb is without blood before it
//! begins to lose function (`suffers_after_s`) and before it is lost for good
//! (`lost_after_s`). Left out, as in every world before it, a limb under a tourniquet loses
//! nothing.
//!
//! While a tourniquet is on a zone of a limb whose zone has the block, the simulation counts
//! the limb's whole ticks without blood, in whole numbers; they add up over the tourniquets
//! on that limb, and are kept when one comes off. The limb keeps a share of what its wounds
//! leave it ([`crate::zones::Limbs`]): 1 up to `suffers_after_s`, a straight line down to 0
//! at `lost_after_s` (both in whole ticks, rounded up). At that count the limb is lost for
//! good: a `limb_lost` event, 0 from then on whatever is done to it, and a lost leg puts the
//! character on the ground. A tourniquet taken off before gives the limb all of what its
//! wounds leave it back, at once. A zone without a `limb` (a junction, the trunk) starves
//! nothing, whatever a pack says of the limbs elsewhere.
//!
//! # Reperfusion
//!
//! What that coming off costs the **body** (`docs/design/ballistics.md`, *Reperfusion*): the
//! blood that returns to a limb that was long without it washes out what the limb built up,
//! and a casualty can go down or die of it at the moment of the release. The rule is the
//! engine's and the numbers are the zone's: the `reperfusion` block of the `ischaemia` says
//! how long the limb is without blood before a release costs anything (`above_s`), from when
//! it costs all it can (`worst_at_s`), and the share of the body's `max` health it takes then
//! (`takes`). Per limb the simulation keeps its **load**: the whole ticks it has been without
//! blood since the blood last came back to it, counted while the block that starves it says
//! what a release costs ([`Limbs::carry`]). The limb's own count goes by the ischaemia and
//! adds up over the tourniquets; the load starts over at every release, so a tourniquet on
//! again for a moment and off once more costs nothing more. When the last tourniquet that
//! starves a limb comes off ([`Sim::reperfuse`]) the body loses at once what
//! [`release_damage`] makes of the load; a character up that loses its last health to it goes
//! down as one that bled out does, and one down and alive is finished by it as by a hit above
//! its `die_above_damage`. A block without `reperfusion` is as no block at all for this: no
//! load is counted, nothing is paid, nothing is written in the state hash.

use gamecraft_world::{Entity, EntityId, HitZone, Ischaemia, Limb, Reperfusion};

use crate::events::Cause;
use crate::incapacity::{self, DeathCause};
use gamecraft_math::StateHasher;

use crate::{EventKind, Sim, Treat};

/// The mark of what a release of a limb will cost the body: the loads of every character
/// that carries one, in the state hash ([`Sim::hash_reperfusion`]), written only while any
/// limb carries a load: reperfusion, `1E9E`.
pub(crate) const HASH_MARK_REPERFUSION: u64 = 0x1E9E_FF05_1E9E_FF05;

/// What a release costs the body after `without_blood` whole ticks without blood, of a body
/// whose `max` health is `max_health`: nothing up to the tick `above_s` rounds up to, a
/// straight line up to `takes` of the health at the tick `worst_at_s` rounds up to, and no
/// more after. Health points, never below 0; a `max` that is nothing sensible (0, or not a
/// number: a world built in code) costs nothing, and so does a block out of range, which no
/// validated document has.
pub fn release_damage(block: &Reperfusion, without_blood: u64, max_health: f64) -> f64 {
    let above = Treat::ticks_of(block.above_s);
    let worst = Treat::ticks_of(block.worst_at_s).max(above);
    let takes = if block.takes.is_finite() {
        block.takes.clamp(0.0, 1.0)
    } else {
        return 0.0;
    };
    if !(max_health.is_finite() && max_health > 0.0) || without_blood <= above || takes == 0.0 {
        return 0.0;
    }
    let share = if without_blood >= worst {
        takes
    } else {
        takes * (without_blood - above) as f64 / (worst - above) as f64
    };
    (share * max_health).min(max_health)
}

/// The share of what its wounds leave it that a limb keeps after `ticks` whole ticks without
/// blood: 1 up to `suffers` (the tick the block's `suffers_after_s` rounds up to), a straight
/// line down to 0 at `lost` (the tick its `lost_after_s` rounds up to), 0 from there.
pub(crate) fn share_of(suffers: u64, lost: u64, ticks: u64) -> f64 {
    if ticks >= lost {
        0.0
    } else if ticks <= suffers {
        1.0
    } else {
        1.0 - (ticks - suffers) as f64 / (lost - suffers) as f64
    }
}

/// The whole ticks the two seconds of `block` are ([`Treat::ticks_of`]): when the limb
/// begins to suffer, and when it is lost.
pub(crate) fn ticks_of(block: &Ischaemia) -> (u64, u64) {
    (
        Treat::ticks_of(block.suffers_after_s),
        Treat::ticks_of(block.lost_after_s),
    )
}

/// Per limb of one character ([`Limb::index`]): the `ischaemia` block that starves it and
/// where its zone is among the character's own zones.
type Blocks = [Option<(Ischaemia, usize)>; 4];

impl Sim {
    /// One tick of ischaemia, at the start of the tick, once what the tick's applications did
    /// are done, so that a tourniquet that went on at the start of this tick counts from
    /// it: every limb of every character a tourniquet is on has one tick more without blood
    /// when the zone it is on is that limb's and has an `ischaemia` block; a limb starved
    /// now and short of lost goes on losing function by the line of the block; one that
    /// reaches its `lost_after_s` is lost for good (a `limb_lost` event, and a lost leg puts
    /// the character on the ground). A limb with no tourniquet on any of its zones with a
    /// block any more gets all of what its wounds leave it back, at once. Where two zones of
    /// one limb with a block are tied, the block of the first tied (in the order they went
    /// on) is the one that counts. Nothing changes where no limb ever starved: the bodies
    /// looked at are those with a tourniquet on and those with a limb starved now, and, where
    /// a zone says what a release costs, those with a limb that carries a load: a limb the
    /// blood came back to by another way than a tourniquet taken off (its zone's block left
    /// the document while it was tied) is unloaded there ([`Limbs::unload`]).
    pub(crate) fn starve_limbs(&mut self) -> Vec<EventKind> {
        // What starves each limb, per character looked at: the block, and where its zone is
        // among the character's own zones.
        let mut plan: Vec<(EntityId, Blocks)> = Vec::new();
        for (id, body) in &self.bodies {
            let tied = self
                .bleeds
                .get(id)
                .is_some_and(|b| b.tourniquets().next().is_some());
            if !tied && !body.limbs.starving() && !body.limbs.carrying_a_load() {
                continue;
            }
            let mut blocks: Blocks = [None; 4];
            if tied && let Some(zones) = self.world.entity(*id).and_then(Entity::hit_zones) {
                for name in self
                    .bleeds
                    .get(id)
                    .into_iter()
                    .flat_map(|b| b.tourniquets())
                {
                    let Some(at) = zones
                        .zones
                        .iter()
                        .position(|z| z.name == name && z.ischaemia.is_some())
                    else {
                        continue;
                    };
                    let Some(zone) = zones.zones.get(at) else {
                        continue;
                    };
                    let Some(limb) = zone.limb else {
                        continue;
                    };
                    let Some(block) = zone.ischaemia else {
                        continue;
                    };
                    if let Some(slot) = blocks.get_mut(limb.index())
                        && slot.is_none()
                    {
                        *slot = Some((block, at));
                    }
                }
            }
            plan.push((*id, blocks));
        }
        let mut events = Vec::new();
        for (id, blocks) in plan {
            let zones = self.world.entity(id).and_then(Entity::hit_zones);
            let Some(body) = self.bodies.get_mut(&id) else {
                continue;
            };
            for limb in Limb::ALL {
                match blocks.get(limb.index()).copied().flatten() {
                    Some((block, at)) => {
                        let ticks = body.limbs.without_blood_ticks(limb).saturating_add(1);
                        let (suffers, lost) = ticks_of(&block);
                        let just_lost =
                            body.limbs
                                .starve(limb, ticks, share_of(suffers, lost, ticks), lost);
                        // What a release will cost the body is counted by the block that
                        // starves the limb, where it says so.
                        if block.reperfusion.is_some() {
                            body.limbs.carry(limb);
                        }
                        if just_lost {
                            // A lost leg carries no weight from this tick: the body is on the
                            // ground, as a broken leg puts it.
                            if matches!(limb, Limb::LegLeft | Limb::LegRight)
                                && body.limbs.rise_ceiling().is_some()
                            {
                                body.posture = body.posture.dropped();
                            }
                            let zone = zones
                                .and_then(|z| z.zones.get(at))
                                .map_or(String::new(), |z| z.name.clone());
                            events.push(EventKind::LimbLost {
                                target: id,
                                limb,
                                zone,
                                without_blood_s: ticks as f64 / f64::from(crate::TICK_HZ),
                            });
                        }
                    }
                    None => {
                        // No tourniquet on a zone of this limb with a block: blood is back.
                        // (A tourniquet taken off paid for its load where it came off,
                        // [`Sim::reperfuse`]; this is every other way back.)
                        if body.limbs.carries_a_load(limb) {
                            body.limbs.unload(limb);
                        }
                        if !body.limbs.is_lost(limb) && body.limbs.ischaemia_share(limb) < 1.0 {
                            body.limbs.feed(limb);
                        }
                    }
                }
            }
        }
        events
    }

    /// The tourniquet is off `zone` of `target`, taken off by `treater` in the tick `tick`
    /// ([`crate::treat`] docs): what that costs the body ([`self`] docs, *Reperfusion*).
    /// When the limb the zone is a zone of is starved no longer, nothing else of it being tied
    /// on a zone with an `ischaemia` block, the `reperfusion` block of `zone` says the price
    /// of its load: the body loses it off its health at once, and a `reperfused` event says it
    /// (only when it took something). A character up that loses its last health to it goes
    /// down as one that bled out does (`cause: "reperfusion"`, itself its `who`), down and
    /// alive where its `health` has the `incapacitation` block on; one down and alive is
    /// finished when the hit is above its `die_above_damage`, as a hit on it is (`cause:
    /// "reperfusion"`), and a lighter one loses nothing more. The limb's load starts over. A
    /// limb another tourniquet still starves is no release: the blood is not back, nothing is
    /// paid and the load stays. The events, `treated` aside: a `reperfused`, and the `down`
    /// or the `died` it brought.
    pub(crate) fn reperfuse(
        &mut self,
        treater: EntityId,
        target: EntityId,
        zone: &str,
        tick: u64,
    ) -> Vec<EventKind> {
        let Some(hit_zone) = self
            .world
            .entity(target)
            .and_then(Entity::hit_zones)
            .and_then(|zones| zones.zones.iter().find(|z| z.name == zone))
        else {
            return Vec::new();
        };
        let Some(limb) = hit_zone.limb else {
            return Vec::new();
        };
        // The tourniquet of `zone` is off the record already: another one on a zone of the
        // same limb that has a block keeps the limb without blood.
        let still_starved = self.bleeds.get(&target).is_some_and(|bleeding| {
            bleeding.tourniquets().any(|tied| {
                self.hit_zone(target, tied)
                    .is_some_and(|z| z.limb == Some(limb) && z.ischaemia.is_some())
            })
        });
        if still_starved {
            return Vec::new();
        }
        let Some(body) = self.bodies.get_mut(&target) else {
            return Vec::new();
        };
        let without_blood = body.limbs.load_ticks(limb);
        body.limbs.unload(limb);
        // The block is copied out: the world is borrowed again to take the health off it.
        let Some(block) = hit_zone.ischaemia.as_ref().and_then(|b| b.reperfusion) else {
            return Vec::new();
        };
        let max = self
            .world
            .entity(target)
            .and_then(Entity::health)
            .map_or(0.0, |health| health.max);
        let damage = release_damage(&block, without_blood, max);
        if damage <= 0.0 {
            return Vec::new();
        }
        let mut events = Vec::new();
        let down = {
            let Some(health) = self.world.entity_mut(target).and_then(Entity::health_mut) else {
                return Vec::new();
            };
            if health.is_down() {
                None
            } else {
                health.current = (health.current - damage).max(0.0);
                health.is_down().then_some(())
            }
        };
        events.push(EventKind::Reperfused {
            who: treater,
            target,
            limb,
            zone: zone.to_owned(),
            without_blood_s: without_blood as f64 / f64::from(crate::TICK_HZ),
            damage,
        });
        match down {
            Some(()) => {
                self.goes_down(target, target, Some(zone.to_owned()), tick);
                events.push(EventKind::Down {
                    who: target,
                    target,
                    zone: Some(zone.to_owned()),
                    delayed: true,
                    cause: Some(Cause::Reperfusion),
                });
            }
            // Down and alive: its health is 0 and stays 0; judged as a hit on it is.
            None => {
                if let Some(kind) = incapacity::hit_downed(
                    &self.world,
                    &mut self.downs,
                    &mut self.bleeds,
                    &mut self.pending_downs,
                    target,
                    damage,
                    target,
                    Some(zone.to_owned()),
                    tick,
                    DeathCause::Reperfusion,
                ) {
                    events.push(kind);
                }
            }
        }
        events
    }

    /// The hit zone called `name` of the character `id` of the running world: one of its own,
    /// as the defaults carry no block.
    fn hit_zone(&self, id: EntityId, name: &str) -> Option<&HitZone> {
        self.world
            .entity(id)
            .and_then(Entity::hit_zones)
            .and_then(|zones| zones.zones.iter().find(|z| z.name == name))
    }

    /// The load of every limb that carries one, of every character with one, in id order,
    /// written only while any limb carries a load ([`Limbs::carrying_a_load`]): a world
    /// without a `reperfusion` block, as every world before it, writes nothing here, and what
    /// a release cost is in the health, which the hash writes as ever.
    pub(crate) fn hash_reperfusion(&self, hasher: &mut StateHasher) {
        let loaded: Vec<(EntityId, [u64; 4])> = self
            .bodies
            .iter()
            .filter_map(|(id, body)| {
                body.limbs
                    .carrying_a_load()
                    .then_some((*id, body.limbs.load_counts()))
            })
            .collect();
        if loaded.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_REPERFUSION);
        hasher.write_u64(loaded.len() as u64);
        for (id, ticks) in loaded {
            hasher.write_u64(id.0);
            for t in ticks {
                hasher.write_u64(t);
            }
        }
    }
}
