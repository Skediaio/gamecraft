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

use gamecraft_world::{Entity, EntityId, Ischaemia, Limb};

use crate::{EventKind, Sim, Treat};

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
    /// looked at are those with a tourniquet on and those with a limb starved now.
    pub(crate) fn starve_limbs(&mut self) -> Vec<EventKind> {
        // What starves each limb, per character looked at: the block, and where its zone is
        // among the character's own zones.
        let mut plan: Vec<(EntityId, Blocks)> = Vec::new();
        for (id, body) in &self.bodies {
            let tied = self
                .bleeds
                .get(id)
                .is_some_and(|b| b.tourniquets().next().is_some());
            if !tied && !body.limbs.starving() {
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
                        if !body.limbs.is_lost(limb) && body.limbs.ischaemia_share(limb) < 1.0 {
                            body.limbs.feed(limb);
                        }
                    }
                }
            }
        }
        events
    }
}
