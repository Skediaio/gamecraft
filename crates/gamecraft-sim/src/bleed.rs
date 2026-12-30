//! Bleeding (`docs/design/ballistics.md`, *Bleeding*): what the bleeding wounds of a character
//! add up to, how much blood it has lost, and when that downs it.
//!
//! - **Wounds** ([`Bleeding::wound`]). A hit that opens a bleeding wound in a zone of a
//!   character's body (a zone with `bleed_ml_per_min` where the round left `bleed_above_j`;
//!   [`crate::zones`]) adds the zone's rate to the character's, in all and per zone: a later
//!   wound in the same zone adds again. A character has one record ([`crate::Sim::bleeds`]),
//!   with at most [`MAX_ZONES`] zones, the first wound of each zone naming whose round it was.
//!   A zone keeps what its wounds opened ([`ZoneBleed::wound_ul_per_min`]) apart from what
//!   stops it: a tourniquet on the zone takes all of it from the tick it is on and marks the
//!   zone, a dressing takes a share of what was open when it went on
//!   ([`Bleeding::dress`]), and what leaves the zone is the difference
//!   ([`ZoneBleed::rate_ul_per_min`]). So a dressing goes under a tourniquet, and taking the
//!   tourniquet off ([`Bleeding::untourniquet`]) gives back what the dressing left: the
//!   wound's bleeding, whole when it is not dressed ([`crate::treat`] docs). A wound opened
//!   later in a dressed zone bleeds in full: the dressing was for the wounds that were there.
//!   A heal in progress gives blood back ([`Bleeding::heal_ul_per_min`]): the down tick is
//!   computed at the rate that remains after it, as at any change of rate.
//! - **Whole numbers.** A rate is kept in whole microlitres per minute and the loss as the sum,
//!   over the ticks gone by, of the rate of each tick ([`Bleeding::credit`]): microlitres times
//!   ticks per minute, and the volume lost is that over [`TICKS_PER_MINUTE`]. No floating-point
//!   accumulation, as the rest of the simulation keeps its continuous quantities: the same
//!   integers on every platform, and nothing is rounded away between ticks, however slow the
//!   wound (a tick of a 1 µL/min wound is 0.28 µL).
//! - **The down tick is computed, not waited for.** Between two hits the loss is a straight
//!   line, so when the rate changes the tick is computed on which the loss reaches the
//!   character's `bleed_down_share` of its `blood_volume_ml` ([`Bleeding::down_tick`]), and put
//!   in the pending slot with the cause `bleed` ([`crate::PendingDown`], [`crate::Cause`]):
//!   the earliest clock of a character wins there, as a zone's `down_after_s` does, and a down
//!   by any other cause drops it. At that tick the character is down as a hit that used up its
//!   health leaves it, its record goes, and the `down` event names the zone that bled most.
//! - **The tick of a hit counts as a whole one**, as a clock's does: a wound opened in tick
//!   `t` has cost a tick's worth of blood by the end of tick `t`, and the loss reaches the
//!   share at the end of a tick, so the character is down from the start of the next.

use gamecraft_world::limits::MAX_ZONES;
use gamecraft_world::{EntityId, Health};

use crate::TICK_HZ;

/// The ticks in a minute: sixty seconds of [`TICK_HZ`] ticks ([`crate::DT`] is a
/// [`TICK_HZ`]th of a second). A rate is per minute and is counted per tick, so a credit of
/// [`TICKS_PER_MINUTE`] is one minute of bleeding at a rate of 1.
pub const TICKS_PER_MINUTE: u64 = 60 * TICK_HZ as u64;

/// How much a character has bled and how fast, as [`Sim::bleeding`](crate::Sim::bleeding)
/// shows it: `None` while it does not bleed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blood {
    /// What its wounds have cost it so far, millilitres, counted to the end of the last tick
    /// (whole microlitres).
    pub lost_ml: f64,
    /// How fast it bleeds now: the rates of its wounds added up, millilitres per minute.
    pub ml_per_min: f64,
}

/// A bleeding wound's rate in whole microlitres per minute: the document's millilitres per
/// minute to the nearest microlitre. A rate that is not a number above 0 is 0: no wound.
pub(crate) fn rate_ul_per_min(ml_per_min: f64) -> u64 {
    if !ml_per_min.is_finite() || ml_per_min <= 0.0 {
        return 0;
    }
    (ml_per_min * 1000.0).round() as u64
}

/// What one zone's bleeding has come to, as [`Sim::wounds`](crate::Sim::wounds) lists it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WoundState<'a> {
    /// The zone, as the body names it.
    pub zone: &'a str,
    /// How fast it bleeds now, millilitres per minute: 0 under a tourniquet, the part a
    /// dressing leaves under one.
    pub ml_per_min: f64,
    /// What it has cost so far, millilitres, counted to the end of the last tick.
    pub lost_ml: f64,
    /// A tourniquet is on the zone.
    pub tourniquet: bool,
    /// A dressing is on its wounds.
    pub dressed: bool,
}

/// The bleeding wounds of one zone of a character's body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ZoneBleed {
    /// The zone, as the body names it.
    pub name: String,
    /// The rates of its wounds added up as they were opened, microlitres per minute: what a
    /// dressing takes its share of, and what a tourniquet gives back when it comes off.
    pub wound_ul_per_min: u64,
    /// What a dressing on the zone stops of them ([`Bleeding::dress`]), microlitres per
    /// minute. A wound opened later adds to the wounds and not to this.
    pub dressed_ul_per_min: u64,
    /// What the zone has cost so far: the sum over the ticks gone by of the rate of each,
    /// microlitres times ticks per minute.
    pub credit: u64,
    /// Who fired the round that opened the zone's first bleeding wound: the `down` event's
    /// `who` when this is the zone that bled most. `None` for a zone that never bled, which
    /// only a tourniquet put on an unwounded limb makes.
    pub shooter: Option<EntityId>,
    /// A tourniquet is on the zone ([`Bleeding::tourniquet`]): no more blood leaves the
    /// zone, and a later wound there opens none. The loss stays, and so does the mark, until
    /// the character goes down or it is taken off.
    pub tourniqueted: bool,
    /// A dressing is on the wounds that were open when it went on.
    pub dressed: bool,
}

impl ZoneBleed {
    /// What leaves the zone a tick, microlitres per minute: nothing under a tourniquet, else
    /// its wounds less what the dressing stops.
    pub(crate) fn rate_ul_per_min(&self) -> u64 {
        if self.tourniqueted {
            0
        } else {
            self.wound_ul_per_min
                .saturating_sub(self.dressed_ul_per_min)
        }
    }

    /// What is still open to a dressing: the wounds less what one stops already.
    pub(crate) fn open_ul_per_min(&self) -> u64 {
        self.wound_ul_per_min
            .saturating_sub(self.dressed_ul_per_min)
    }

    /// The zone as [`Sim::wounds`](crate::Sim::wounds) lists it.
    pub(crate) fn state(&self) -> WoundState<'_> {
        WoundState {
            zone: &self.name,
            ml_per_min: self.rate_ul_per_min() as f64 / 1000.0,
            lost_ml: (self.credit / TICKS_PER_MINUTE) as f64 / 1000.0,
            tourniquet: self.tourniqueted,
            dressed: self.dressed,
        }
    }
}

/// The bleeding of one character: state of the simulation, not of the document. It is made by
/// the first wound that bleeds and goes when the character goes down or leaves.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Bleeding {
    /// The rates of the wounds added up, microlitres per minute.
    pub(crate) rate_ul_per_min: u64,
    /// What they have cost so far: the sum over the ticks gone by of the rate of each,
    /// microlitres times ticks per minute; the volume in microlitres is this over
    /// [`TICKS_PER_MINUTE`], rounded down.
    pub(crate) credit: u64,
    /// The loss that downs the character, in the unit of `credit`: its `bleed_down_share` of
    /// its `blood_volume_ml`, in whole microlitres rounded up, times [`TICKS_PER_MINUTE`].
    down_at: u64,
    /// The wounds by zone, in the order they were first opened, at most [`MAX_ZONES`]. A
    /// wound in a zone beyond that adds to the whole only.
    pub(crate) zones: Vec<ZoneBleed>,
    /// The tick the loss reaches `down_at` at the rate it has now: a straight line from the
    /// last wound, as [`Self::down_tick`] computes it.
    down_tick: u64,
    /// What a heal in progress on the character gives back, microlitres per minute in the unit
    /// of a rate ([`crate::treat`] docs): the down tick counts at the rate that remains
    /// after it ([`Self::net_ul_per_min`]). 0 while nobody heals it. The blood itself is
    /// given back by the treatment, a tick at a time.
    pub(crate) heal_ul_per_min: u64,
}

impl Bleeding {
    /// The record of a character whose `health` says how much blood it has and what share of
    /// it downs it. A world built in code may say nothing sensible (0 or less): then the
    /// first wound downs at once.
    pub(crate) fn of(health: &Health) -> Bleeding {
        let ul = (health.bleed_down_share() * health.blood_volume_ml() * 1000.0).ceil();
        let down_at = if ul.is_finite() && ul >= 0.0 {
            (ul as u64).saturating_mul(TICKS_PER_MINUTE)
        } else {
            0
        };
        Bleeding {
            rate_ul_per_min: 0,
            credit: 0,
            down_at,
            zones: Vec::new(),
            down_tick: u64::MAX,
            heal_ul_per_min: 0,
        }
    }

    /// The rate the loss grows at: the bleeding less what a heal gives back, 0 when the heal
    /// outruns it.
    pub(crate) fn net_ul_per_min(&self) -> u64 {
        self.rate_ul_per_min.saturating_sub(self.heal_ul_per_min)
    }

    /// Computes the down tick again from what was lost, at the rate the loss grows at now
    /// ([`Self::down_tick_after`]), the first tick of the straight line being `tick`; with
    /// nothing growing there is none.
    fn recompute(&mut self, tick: u64) {
        let net = self.net_ul_per_min();
        self.down_tick = if net > 0 {
            Self::down_tick_after(self.credit, net, self.down_at, tick)
        } else {
            u64::MAX
        };
    }

    /// Whether a wound bleeding at `rate_ul_per_min` is heavy: alone, on a body that lost
    /// nothing yet, it would down it within [`crate::treat::HEAVY_BLEED_DOWN_MIN`] minutes,
    /// counted as a wound counts its down tick ([`Self::down_tick_after`]). A rate of 0 is
    /// light; a body whose health says nothing sensible (down at once) finds every wound heavy.
    pub(crate) fn is_heavy(&self, rate_ul_per_min: u64) -> bool {
        if rate_ul_per_min == 0 {
            return false;
        }
        Self::down_tick_after(0, rate_ul_per_min, self.down_at, 0)
            <= crate::treat::HEAVY_BLEED_DOWN_TICKS
    }

    /// A heal that gives back `heal_ul_per_min` (in the unit of a rate) is in progress from
    /// the tick `tick` on: the down tick counts at what the loss grows at after it.
    pub(crate) fn set_heal(&mut self, heal_ul_per_min: u64, tick: u64) {
        self.heal_ul_per_min = heal_ul_per_min;
        self.recompute(tick);
    }

    /// What the character has lost, in the unit of the credit.
    pub(crate) fn credit(&self) -> u64 {
        self.credit
    }

    /// A tick of a heal that gives back `credit` (in the unit of the credit), at the start of
    /// tick `tick`: the loss goes down by it, to 0 at most (blood is never had beyond what
    /// the character lost), taken from the zones in the order they were opened so none keeps
    /// more than the whole; the down tick is computed again at the rate the loss grows at
    /// from that tick ([`Self::net_ul_per_min`]).
    pub(crate) fn restore(&mut self, credit: u64, tick: u64) {
        let mut left = credit;
        for zone in &mut self.zones {
            let take = left.min(zone.credit);
            zone.credit -= take;
            left -= take;
        }
        self.credit = self.credit.saturating_sub(credit);
        self.recompute(tick);
    }

    /// How many ticks after a hit in the tick `tick` the loss, `credit` by the tick before
    /// the hit and growing by `rate_ul_per_min` a tick from the hit's tick on, reaches
    /// `down_at`: the whole number of ticks of the straight line, rounded up, and at least 1
    /// (a loss that is at the share already downs at the next tick). `rate` above 0.
    pub(crate) fn down_tick_after(
        credit: u64,
        rate_ul_per_min: u64,
        down_at: u64,
        tick: u64,
    ) -> u64 {
        let ticks = down_at
            .saturating_sub(credit)
            .div_ceil(rate_ul_per_min)
            .max(1);
        tick.saturating_add(ticks)
    }

    /// A wound opened in `zone` by the round of `shooter` in the tick `tick`, bleeding at
    /// `rate_ul_per_min`: the zone's rate and the whole grow, and the down tick is computed
    /// again from what was lost by the tick before. Whether a wound opened: a rate of 0
    /// opens nothing, and neither does a zone that has a tourniquet on it (the tourniquet
    /// sits above the wound), whatever is left there.
    pub(crate) fn wound(
        &mut self,
        zone: &str,
        rate_ul_per_min: u64,
        shooter: EntityId,
        tick: u64,
    ) -> bool {
        if rate_ul_per_min == 0 {
            return false;
        }
        if let Some(open) = self.zones.iter_mut().find(|z| z.name == zone) {
            if open.tourniqueted {
                return false;
            }
            open.wound_ul_per_min = open.wound_ul_per_min.saturating_add(rate_ul_per_min);
        } else if self.zones.len() < MAX_ZONES {
            self.zones.push(ZoneBleed {
                name: zone.to_owned(),
                wound_ul_per_min: rate_ul_per_min,
                dressed_ul_per_min: 0,
                credit: 0,
                shooter: Some(shooter),
                tourniqueted: false,
                dressed: false,
            });
        }
        // A new wound is not under the dressing that was for the wounds that were there: it
        // bleeds in full.
        self.rate_ul_per_min = self.rate_ul_per_min.saturating_add(rate_ul_per_min);
        self.recompute(tick);
        true
    }

    /// A tourniquet goes on `zone` in the tick `tick` ([`crate::treat`]): from that tick no
    /// blood leaves it. Its rate leaves the whole, its loss stays (blood already lost stays
    /// lost), and the zone is marked: a later wound there opens none, wounds on other zones
    /// still do. A zone that never bled is recorded with no rate and no loss. The down tick
    /// is computed again, as a wound computes it, from what was lost by the tick before at
    /// the rate that remains; with nothing bleeding there is none. Whether the zone is marked:
    /// `false` only when the record keeps [`MAX_ZONES`] zones already and this is not one of
    /// them (the simulation refuses such a treatment before it starts).
    pub(crate) fn tourniquet(&mut self, zone: &str, tick: u64) -> bool {
        if let Some(known) = self.zones.iter_mut().find(|z| z.name == zone) {
            if !known.tourniqueted {
                self.rate_ul_per_min = self.rate_ul_per_min.saturating_sub(known.rate_ul_per_min());
                known.tourniqueted = true;
            }
        } else if self.zones.len() < MAX_ZONES {
            self.zones.push(ZoneBleed {
                name: zone.to_owned(),
                wound_ul_per_min: 0,
                dressed_ul_per_min: 0,
                credit: 0,
                shooter: None,
                tourniqueted: true,
                dressed: false,
            });
        } else {
            return false;
        }
        self.recompute(tick);
        true
    }

    /// A tourniquet is taken off `zone` in the tick `tick` ([`crate::treat`] docs): the
    /// zone's wounds bleed again from that tick, less what a dressing on them stops, and the
    /// mark goes, so a later wound there opens a bleeding wound again. The loss stays. The
    /// down tick is computed again as a wound computes it. Whether there was one to take off.
    pub(crate) fn untourniquet(&mut self, zone: &str, tick: u64) -> bool {
        let Some(known) = self.zones.iter_mut().find(|z| z.name == zone) else {
            return false;
        };
        if !known.tourniqueted {
            return false;
        }
        known.tourniqueted = false;
        self.rate_ul_per_min = self.rate_ul_per_min.saturating_add(known.rate_ul_per_min());
        self.recompute(tick);
        true
    }

    /// A dressing goes on the wounds of `zone` in the tick `tick` and stops `stop_share` of
    /// what they bleed that nothing stopped yet ([`ZoneBleed::open_ul_per_min`]), in whole
    /// microlitres rounded to the nearest; the zone is marked. Under a tourniquet nothing
    /// changes for now: what the dressing left comes back when the tourniquet comes off. The
    /// down tick is computed again. What it stopped, microlitres per minute; 0 when the zone
    /// has nothing open (the simulation refuses such a treatment before it starts).
    pub(crate) fn dress(&mut self, zone: &str, stop_share: f64, tick: u64) -> u64 {
        let Some(known) = self.zones.iter_mut().find(|z| z.name == zone) else {
            return 0;
        };
        let open = known.open_ul_per_min();
        if open == 0 {
            return 0;
        }
        let stopped = if stop_share.is_finite() && stop_share > 0.0 {
            ((open as f64 * stop_share.min(1.0)).round() as u64).min(open)
        } else {
            0
        };
        known.dressed_ul_per_min = known.dressed_ul_per_min.saturating_add(stopped);
        known.dressed = true;
        if !known.tourniqueted {
            self.rate_ul_per_min = self.rate_ul_per_min.saturating_sub(stopped);
        }
        self.recompute(tick);
        stopped
    }

    /// The zones a dressing is on, in the order they were recorded.
    pub(crate) fn dressed_zones(&self) -> impl Iterator<Item = &str> {
        self.zones
            .iter()
            .filter(|z| z.dressed)
            .map(|z| z.name.as_str())
    }

    /// The zone's record, to see what is open to a treatment.
    pub(crate) fn zone(&self, zone: &str) -> Option<&ZoneBleed> {
        self.zones.iter().find(|z| z.name == zone)
    }

    /// Its wounds, in the order they were first opened, as [`Sim::wounds`](crate::Sim::wounds)
    /// lists them.
    pub(crate) fn wounds(&self) -> impl Iterator<Item = WoundState<'_>> {
        self.zones.iter().map(ZoneBleed::state)
    }

    /// Whether a tourniquet is on `zone`.
    pub(crate) fn is_tourniqueted(&self, zone: &str) -> bool {
        self.zones.iter().any(|z| z.name == zone && z.tourniqueted)
    }

    /// Whether a tourniquet on `zone` can be recorded: the zone is known already, or there
    /// is room for one more ([`MAX_ZONES`]).
    pub(crate) fn has_room_for(&self, zone: &str) -> bool {
        self.zones.iter().any(|z| z.name == zone) || self.zones.len() < MAX_ZONES
    }

    /// The zones a tourniquet is on, in the order they were recorded.
    pub(crate) fn tourniquets(&self) -> impl Iterator<Item = &str> {
        self.zones
            .iter()
            .filter(|z| z.tourniqueted)
            .map(|z| z.name.as_str())
    }

    /// One tick at the rate it has: the whole and each zone lose a tick's worth.
    pub(crate) fn tick(&mut self) {
        self.credit = self.credit.saturating_add(self.rate_ul_per_min);
        for z in &mut self.zones {
            z.credit = z.credit.saturating_add(z.rate_ul_per_min());
        }
    }

    /// The tick the character goes down in, at the rate it has now.
    pub(crate) fn down_tick(&self) -> u64 {
        self.down_tick
    }

    /// The first zone in the record that was opened by a round: the one whose shooter a
    /// `down` names when no zone has bled more than another yet. `None` when none bled.
    pub(crate) fn first_bleeding_zone(&self) -> Option<&ZoneBleed> {
        self.zones.iter().find(|z| z.shooter.is_some())
    }

    /// The zone that has bled most so far: the first of it on a tie (the earliest wound).
    /// `None` while no zone is recorded, which is never once a wound is opened (the first
    /// makes one).
    pub(crate) fn top(&self) -> Option<&ZoneBleed> {
        let mut best: Option<&ZoneBleed> = None;
        for z in &self.zones {
            if best.is_none_or(|b| z.credit > b.credit) {
                best = Some(z);
            }
        }
        best
    }

    /// How much it has lost and how fast it bleeds, as [`Sim::bleeding`](crate::Sim::bleeding)
    /// shows it.
    pub(crate) fn blood(&self) -> Blood {
        Blood {
            lost_ml: (self.credit / TICKS_PER_MINUTE) as f64 / 1000.0,
            ml_per_min: self.rate_ul_per_min as f64 / 1000.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DT;

    /// The default body (5000 mL, down at 35 %) with a thigh wound at 200 mL/min opened in
    /// tick 1, bled for 600 ticks: 120,000,000 of the credit (33.333 mL).
    fn thigh_bled_600() -> Bleeding {
        let mut b = Bleeding::of(&Health::default());
        assert!(b.wound("leg_right", 200_000, EntityId(3), 1));
        for _ in 0..600 {
            b.tick();
        }
        assert_eq!(b.credit, 120_000_000);
        b
    }

    #[test]
    fn a_dressing_stops_a_share_of_what_is_open_and_a_later_wound_bleeds_in_full() {
        let mut b = thigh_bled_600();
        // Nine tenths of 200 mL/min, in whole microlitres; the down tick is a line from
        // the tick of the dressing: (6,300,000,000 - 120,000,000) / 20,000 = 309,000.
        assert_eq!(b.dress("leg_right", 0.9, 601), 180_000);
        assert_eq!(b.net_ul_per_min(), 20_000);
        assert_eq!(b.down_tick(), 309_601);
        assert_eq!(
            b.zone("leg_right").map(|z| z.open_ul_per_min()),
            Some(20_000)
        );
        assert_eq!(b.wounds().next().map(|w| w.dressed), Some(true));
        // A second dressing takes its share of what is left open.
        assert_eq!(b.dress("leg_right", 0.5, 901), 10_000);
        assert_eq!(b.net_ul_per_min(), 10_000);
        // A new wound there adds to the wounds and not to what the dressings stop.
        assert!(b.wound("leg_right", 100_000, EntityId(4), 1000));
        assert_eq!(b.net_ul_per_min(), 110_000);
        assert_eq!(
            b.zone("leg_right").map(|z| z.open_ul_per_min()),
            Some(110_000)
        );
        // A share that is nothing stops nothing and marks nothing; nor does a zone there
        // is not.
        assert_eq!(b.dress("thorax", 0.9, 1001), 0);
        assert_eq!(b.dress("leg_right", 0.0, 1001), 0);
        assert_eq!(b.dressed_zones().collect::<Vec<_>>(), ["leg_right"]);
        // What each tick costs now, and what is lost, as `sim.state` shows them.
        b.tick();
        assert_eq!(b.blood().ml_per_min, 110.0);
        assert_eq!(b.wounds().next().map(|w| w.ml_per_min), Some(110.0));
    }

    #[test]
    fn a_dressing_under_a_tourniquet_waits_and_the_tourniquet_off_gives_the_rest_back() {
        let mut b = thigh_bled_600();
        assert!(b.tourniquet("leg_right", 601));
        assert_eq!(b.net_ul_per_min(), 0);
        assert_eq!(b.down_tick(), u64::MAX);
        // Under the tourniquet a dressing changes nothing for now.
        assert_eq!(b.dress("leg_right", 0.9, 901), 180_000);
        assert_eq!(b.net_ul_per_min(), 0);
        assert_eq!(b.wounds().next().map(|w| w.ml_per_min), Some(0.0));
        // Off: a tenth of the wound bleeds again; the line runs from the tick it came off.
        assert!(b.untourniquet("leg_right", 1801));
        assert_eq!(b.net_ul_per_min(), 20_000);
        // The whole is what the zones bleed added up: the dressed tenth, not the wound's
        // 200,000 (the zone keeps the wound, the dressing and the mark apart).
        assert_eq!(b.rate_ul_per_min, 20_000);
        assert_eq!(b.wounds().next().map(|w| w.ml_per_min), Some(20.0));
        assert_eq!(b.credit, 120_000_000);
        assert_eq!(b.down_tick(), 1801 + 309_000);
        assert!(!b.untourniquet("leg_right", 1802));
        // A wound opened under the tourniquet opened nothing; the one there is the first.
        assert_eq!(
            b.zone("leg_right").map(|z| z.wound_ul_per_min),
            Some(200_000)
        );
    }

    #[test]
    fn a_heal_gives_back_a_tick_at_a_time_and_never_beyond_what_was_lost() {
        let mut b = thigh_bled_600();
        b.set_heal(60_000, 601);
        assert_eq!(b.net_ul_per_min(), 140_000);
        // A tick: the wound takes its rate, the heal gives a tick of its own back.
        b.tick();
        b.restore(60_000, 602);
        assert_eq!(b.credit, 120_140_000);
        assert_eq!(b.zone("leg_right").map(|z| z.credit), Some(120_140_000));
        // (6,300,000,000 - 120,140,000) / 140,000 = 44,141.86: 44,142 ticks after 602.
        assert_eq!(b.down_tick(), 602 + 44_142);
        // The heal ends: the line runs at the full rate again.
        b.set_heal(0, 602);
        assert_eq!(b.net_ul_per_min(), 200_000);
        assert_eq!(b.down_tick(), 602 + 30_900);
        // Never beyond what was lost, and the zone keeps no more than the whole.
        b.restore(u64::MAX, 603);
        assert_eq!(b.credit, 0);
        assert_eq!(b.zone("leg_right").map(|z| z.credit), Some(0));
        assert_eq!(b.down_tick(), 603 + 31_500);
        assert_eq!(b.blood().lost_ml, 0.0);
    }

    #[test]
    fn the_arithmetic_of_a_bleed_is_whole_numbers() {
        // A minute is 3600 ticks.
        assert_eq!(TICKS_PER_MINUTE, 3600);
        assert_eq!((1.0 / DT) as u64, u64::from(TICK_HZ));
        // Rates are whole microlitres per minute, rounded to the nearest.
        assert_eq!(rate_ul_per_min(200.0), 200_000);
        assert_eq!(rate_ul_per_min(0.029), 29);
        assert_eq!(rate_ul_per_min(0.0), 0);
        assert_eq!(rate_ul_per_min(f64::NAN), 0);
        assert_eq!(rate_ul_per_min(-1.0), 0);
        // The defaults: 0.35 of 5000 mL is 1750 mL, in the unit of the credit.
        let health = Health::default();
        assert_eq!(health.blood_volume_ml(), 5000.0);
        assert_eq!(health.bleed_down_share(), 0.35);
        let b = Bleeding::of(&health);
        assert_eq!(b.down_at, 1_750_000 * 3600);
        // A thigh at 200 mL/min from a hit in tick 1: 1750 / 200 = 8.75 minutes = 525 s =
        // 31500 ticks; a second wound of 100 mL/min in tick 601, after 600 ticks of the
        // first: (1750 - 600 * 200 / 3600) / 300 = 343.33 s = 20600 ticks.
        let mut b = Bleeding::of(&health);
        b.wound("leg_right", 200_000, EntityId(3), 1);
        assert_eq!(b.down_tick(), 31_501);
        for _ in 0..600 {
            b.tick();
        }
        assert_eq!(b.credit, 600 * 200_000);
        assert_eq!(b.blood().lost_ml, 33.333);
        b.wound("thorax", 100_000, EntityId(4), 601);
        assert_eq!(b.down_tick(), 21_201);
        assert_eq!(b.blood().ml_per_min, 300.0);
        // The zone that bled most at that tick.
        for _ in 0..20_599 {
            b.tick();
        }
        // (The thigh has bled most there: 21199 ticks of 200 against 20599 of 100.)
        assert_eq!(b.top().map(|z| z.name.as_str()), Some("leg_right"));
        assert_eq!(b.top().and_then(|z| z.shooter), Some(EntityId(3)));
        // The loss reaches the share at the end of the tick before the down tick: whole.
        b.tick();
        assert_eq!(b.credit, b.down_at);
        assert_eq!(b.blood().lost_ml, 1750.0);
        // Nothing sensible in the health: the first wound downs at once.
        let mut none = Bleeding::of(&Health {
            blood_volume_ml: Some(0.0),
            bleed_down_share: Some(0.0),
            ..Health::default()
        });
        none.wound("head", 1, EntityId(1), 7);
        assert_eq!(none.down_tick(), 8);
    }

    #[test]
    fn a_tourniquet_takes_the_zone_s_rate_away_and_keeps_what_was_lost() {
        // The thigh at 200 mL/min from tick 1 and the abdomen at 250 from tick 301; a
        // tourniquet on the thigh goes on at the start of tick 2401. By the tick before it
        // 2400 ticks of 200 and 2100 of 250 were lost: 480,000,000 + 525,000,000 =
        // 1,005,000,000 (279.166 mL). The 250 that remain need (6.3e9 - 1.005e9) / 250,000 =
        // 21180 ticks: down in tick 23581. Without it: (6.3e9 - 60,000,000) / 450,000 =
        // 13867 ticks after tick 301: 14168.
        let mut b = Bleeding::of(&Health::default());
        assert!(b.wound("leg_right", 200_000, EntityId(3), 1));
        for _ in 0..300 {
            b.tick();
        }
        assert!(b.wound("abdomen", 250_000, EntityId(4), 301));
        assert_eq!(b.down_tick(), 14_168);
        for _ in 0..2_100 {
            b.tick();
        }
        assert_eq!(b.credit, 1_005_000_000);
        assert_eq!(b.blood().lost_ml, 279.166);
        assert!(b.tourniquet("leg_right", 2_401));
        assert_eq!(b.rate_ul_per_min, 250_000);
        assert_eq!(b.down_tick(), 23_581);
        assert!(!b.wound("leg_right", 500_000, EntityId(5), 2_402));
        assert_eq!(b.rate_ul_per_min, 250_000);
        assert!(b.wound("thorax", 50_000, EntityId(5), 2_402));
        assert_eq!(b.rate_ul_per_min, 300_000);
        // A zone that never bled is recorded by the tourniquet alone, and named with it.
        assert!(b.tourniquet("arm_left", 2_402));
        assert_eq!(
            b.tourniquets().collect::<Vec<_>>(),
            ["leg_right", "arm_left"]
        );
        assert!(b.is_tourniqueted("arm_left"));
        assert!(!b.is_tourniqueted("thorax"));
        // Nothing bleeding any more: no down tick, and the loss is kept.
        assert!(b.tourniquet("abdomen", 2_403));
        assert!(b.tourniquet("thorax", 2_403));
        assert_eq!(b.rate_ul_per_min, 0);
        assert_eq!(b.down_tick(), u64::MAX);
        assert_eq!(b.credit, 1_005_000_000);
        b.tick();
        assert_eq!(b.credit, 1_005_000_000);
        // What bled most is still the zone that lost most.
        assert_eq!(b.top().map(|z| z.name.as_str()), Some("abdomen"));
        assert_eq!(b.top().and_then(|z| z.shooter), Some(EntityId(4)));
    }

    #[test]
    fn a_wound_is_heavy_that_alone_downs_the_body_within_ten_minutes() {
        let b = Bleeding::of(&Health::default());
        // 1750 mL at 175 mL/min is ten minutes, 36,000 ticks: heavy, to the tick.
        assert_eq!(Bleeding::down_tick_after(0, 175_000, b.down_at, 0), 36_000);
        assert!(b.is_heavy(175_000));
        assert!(b.is_heavy(200_000));
        assert!(b.is_heavy(1_000_000));
        assert!(!b.is_heavy(174_999));
        assert!(!b.is_heavy(100_000));
        assert!(!b.is_heavy(0));
        // A body whose health says nothing sensible is downed by anything: every wound is heavy.
        let none = Bleeding::of(&Health {
            blood_volume_ml: Some(0.0),
            bleed_down_share: Some(0.0),
            ..Health::default()
        });
        assert!(none.is_heavy(1));
        assert!(!none.is_heavy(0));
        // A body with more blood finds the same wound lighter.
        let big = Bleeding::of(&Health {
            blood_volume_ml: Some(10_000.0),
            ..Health::default()
        });
        assert!(!big.is_heavy(200_000));
        assert!(big.is_heavy(350_000));
    }
}
