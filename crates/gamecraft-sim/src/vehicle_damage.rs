//! What a round does to a vehicle that has hit zones, and what a hurt zone does to the
//! vehicle while it is driven (`docs/design/physics.md`, *Vehicle damage*).
//!
//! - **Meeting a zone.** A vehicle with zones is not a wall to a round: its chassis is left out
//!   of what a round meets, and the round meets the zones instead: each the box, the wheel's
//!   cylinder or the named node of the entity's model the component describes, turned and
//!   placed as the entity is ([`next`]; a node is the box the host measured around it). A zone
//!   that is the cabin (`part: crew`) is hollow: a round that goes through its wall goes on
//!   inside it, where it meets the characters seated there as it meets any body, and leaves
//!   through a wall again for nothing ([`meet`]). Where there is no zone the round passes: out
//!   of the far side or into whatever is behind.
//! - **An opening in a wall (2026-12-27).** A zone may say `opens`, the name of another zone of
//!   the vehicle whose wall it is an opening in ([`VehicleZone::opens`]): a windscreen in a
//!   cab's wall, a port in a gun shield. The wall's armour is not paid where two things hold
//!   of a face the round crosses: the point lies in the opening's box (within
//!   [`OPENING_IN_WALL_M`] of the face, flush, a hair proud or sunk in it), and the round's own
//!   line meets that box within the wall, no further along its path than the slant makes of
//!   [`OPENING_IN_WALL_M`] ([`in_opening`], [`next`], [`meet`]). The opening's own armour is
//!   paid, once, whichever way the round goes, in or out. The footprint alone is not enough:
//!   a slanted round that crosses the face within it and misses the glass pays the wall, and
//!   so does a round from the side that meets the strip of a side wall beside the pane's
//!   thickness; else every slanted round went in for nothing, a slit round every windscreen.
//!   An opening is hollow whatever its `part`: the round goes on into the zone behind with
//!   what it has left. Outside the opening the wall is what it was, right up to the edge. An
//!   opening that is shot out keeps its place as a hole, for exactly the lines that went
//!   through the glass: a round through it pays nothing, and nothing of the wall.
//! - **The rule of the armour.** A round meets the armour of the face it enters, thicker along
//!   its path as the path is more oblique: `armour_mm / cos(angle)` ([`armour_along_mm`]). It
//!   goes through what its card lets at its speed: `penetration_mm x (speed / ref)^2`
//!   ([`gamecraft_world::Penetration::at`]), the simplest published rule, by the round's energy;
//!   else it stops at the wall. Below the zone's `ricochet_deg` between its path and the surface
//!   it bounces off, as off a material ([`crate::penetrate`]). Through, it comes out with the
//!   share of its energy the armour left (`(penetration - armour) / penetration`) and is turned
//!   by the armour; a round that goes in takes health off the zone by the energy it left there.
//! - **What a hurt zone does** ([`VehicleDamage`]). A zone at no health is disabled: a wheel's
//!   tyre is flat (it stands at [`FLAT_RADIUS_SHARE`] of its radius, keeps [`FLAT_GRIP_SHARE`]
//!   of its grip and drags back with [`FLAT_DRAG_SHARE`] of its load, so the vehicle pulls to
//!   that side), an engine gives no torque (the throttle is not read: it coasts), and a tank
//!   leaks `leak_l_per_s` of its `capacity_l`; at 0 litres the engine gives no torque as well.
//!   `vehicle.repair` mends.
//! - **Wear (2026-12-20).** A zone that still has health may already have lost something: an
//!   engine gives the share of its torque that its `torque_at_health` curve leaves it (the
//!   weakest of its engine zones sets it), and the tyre of a zone below its `puncture_below`
//!   share of health loses `leak_kpa_per_s` of air a second, its spring following, until at no
//!   air it is flat as a zone at no health is ([`VehicleDamage::step`],
//!   [`VehicleDamage::engine_power`]). The tick the last of its air goes is said once, as a
//!   `vehicle_tyre_flat` event ([`crate::physics::Physics::step_vehicles`], which sees the
//!   tyre go from air to none over a tick; [`VehicleDamage::has_air`]).
//!   What a run leaves of the zones is written into the document when a session keeps it, and
//!   read back from it ([`VehicleDamage::document`]).
//!
//! Every number here is finite or the round stops: a card that is not a number, a normal that is
//! not one or a speed that is not one give a round that does not go through. A round meets at
//! most [`crate::penetrate::MAX_SURFACES_PER_SUBSTEP`] faces in a substep, as it meets surfaces.

use std::collections::BTreeMap;

use gamecraft_math::{Orientation, StateHasher};
use gamecraft_world::limits::{TYRE_PRESSURE_DEFAULT_KPA, ZONE_PART_ENGINE, ZONE_PART_FUEL};
use gamecraft_world::{
    Entity, EntityId, Penetration, RingMount, TorqueAtHealth, Vehicle, VehicleZone, Wheel, World,
};

use crate::combat::{Field, Projectile};
use crate::events::{EventKind, VehicleOutcome};
use crate::mounts::{MountAt, MountState};
use crate::penetrate::{
    MAX_DEFLECTION_MRAD, RICOCHET_SCATTER_MRAD, SURFACE_SKIN_M, Struck, away_from, bounce, grazes,
    turn, upset,
};
use crate::ray::{self, Cut};

/// The share of its radius a flat tyre stands at: the sidewall squashed onto the rim's shoulder
/// (a quarter of the radius).
pub const FLAT_RADIUS_SHARE: f64 = 0.75;
/// The share of its grip a flat tyre keeps: the tread is off the ground in places and the
/// sidewall rolls under the wheel (a stated number, 0.6).
pub const FLAT_GRIP_SHARE: f64 = 0.6;
/// What a flat tyre drags back, as a share of the load on its wheel: four times a tyre on
/// tarmac (0.015), against the way the vehicle moves.
pub const FLAT_DRAG_SHARE: f64 = 0.06;
/// Radius of the cone a round is turned by per millimre of armour it goes through,
/// milliradians (at most [`MAX_DEFLECTION_MRAD`] in all): steel turns a round more than soil.
pub const ARMOUR_DEFLECT_MRAD_PER_MM: f64 = 2.0;
/// Below this cosine between the round's path and the face's normal the armour counts as
/// infinitely thick along the path: a round that grazes a wall does not go through it sideways.
pub const COS_MIN: f64 = 0.02;
/// The width of a wheel's cylinder, as a share of its radius, where the wheel's tyre names none
/// (the picture's wheel is three fifths of its radius wide).
pub const WHEEL_WIDTH_SHARE: f64 = 0.6;
/// A difference in distance below this is the same place, metres.
pub const SAME_M: f64 = 1e-9;
/// How far back along its path a round that seems to be inside a zone is looked at from, to
/// see whether it only stands on the face it came to, metres.
const LOOK_BACK_M: f64 = 1e-4;
/// How far an opening's box may stand from the face of the wall it is in, on either side, and
/// still be in that wall, metres: a pane is set in a frame within the thickness of a
/// vehicle's wall (the 17 mm of a windscreen, a few centimetres of a cab's frame), flush, a
/// hair proud or sunk in it. Further than a hand's width from the face the opening is a sheet
/// standing before the wall or inside the zone, not an opening in it, and the wall is whole
/// there (`docs/design/physics.md`, *Vehicle damage*).
pub const OPENING_IN_WALL_M: f64 = 0.05;
/// The label of the stream that turns a round through armour (forked from the world seed).
pub const LABEL_ARMOUR: u64 = 0xA4D0_0004_A4D0_0004;

/// A tyre's puncture: below what health its zone's tyre loses air, and how fast
/// (`docs/design/physics.md`, *Vehicle damage*).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Puncture {
    /// Below this share of the zone's whole health the tyre loses air, 0 to 1.
    pub below: f64,
    /// How fast it loses it, kilopascals per second.
    pub kpa_per_s: f64,
    /// The pressure of the wheel's own tyre, kilopascals: what a repair inflates it to.
    pub whole_pressure_kpa: f64,
}

/// A zone's card for the simulation: what does not change while it is hurt
/// ([`crate::physics::VehicleSpec::zones`]).
#[derive(Clone, Debug, PartialEq)]
pub struct ZoneCard {
    /// Its name, as the events and `vehicle.repair` name it.
    pub name: String,
    /// What it is for: `engine`, `fuel`, `crew` or a pack's own; `None` for nothing but health
    /// and armour.
    pub part: Option<String>,
    /// Whether a round that goes through it goes on into it: the cabin.
    pub hollow: bool,
    /// Its health whole.
    pub health: f64,
    /// The health the document gives it now: whole, less what a kept run left
    /// ([`gamecraft_world::VehicleZone::health_left`]).
    pub health_now: f64,
    /// How much fuel its tank holds, litres; `None` where it is no tank.
    pub capacity_l: Option<f64>,
    /// The litres its tank has as the document gives them: a kept run's, else full; `None`
    /// where it is no tank.
    pub fuel_now: Option<f64>,
    /// How fast its tank leaks at no health, litres per second.
    pub leak_l_per_s: f64,
    /// The wheel it is the tyre of, by its place in the vehicle's wheels; `None` for a box.
    pub wheel: Option<usize>,
    /// How the torque of an engine falls with its health, where the zone's data gives the
    /// curve.
    pub torque: Option<TorqueAtHealth>,
    /// Its tyre's puncture, where the zone's data gives a leak.
    pub puncture: Option<Puncture>,
    /// The pressure of its tyre as the document gives it now, kilopascals: a kept run's.
    pub pressure_now: Option<f64>,
    /// The node of a seat's mount the zone hangs under ([`VehicleZone::on`]): it turns with
    /// that mount while it is served.
    pub on: Option<String>,
    /// The zone whose wall this zone is an opening in ([`VehicleZone::opens`]), where it is
    /// one.
    pub opens: Option<String>,
}

impl ZoneCard {
    /// The card of the zone `zone` of the component; `wheel` is the wheel whose tyre it is,
    /// where it is one (the pressure a repair inflates it to is that wheel's own).
    pub fn of(zone: &VehicleZone, wheel: Option<&Wheel>) -> ZoneCard {
        let whole_pressure_kpa = wheel
            .and_then(|wheel| wheel.tyre_pressure_kpa)
            .unwrap_or(TYRE_PRESSURE_DEFAULT_KPA);
        let tank = zone.is_part(ZONE_PART_FUEL);
        ZoneCard {
            name: zone.name.clone(),
            hollow: zone.is_hollow(),
            part: zone.part.clone(),
            health: zone.health,
            health_now: zone.health_left(),
            capacity_l: if tank { zone.capacity_l } else { None },
            fuel_now: match (tank, zone.capacity_l) {
                (true, Some(capacity)) => Some(zone.fuel_l.unwrap_or(capacity)),
                _ => None,
            },
            leak_l_per_s: if tank {
                zone.leak_l_per_s_or_default()
            } else {
                0.0
            },
            wheel: zone.wheel,
            torque: zone.torque_at_health.clone(),
            puncture: zone.punctures().then(|| Puncture {
                below: zone.puncture_below_or_default(),
                kpa_per_s: zone.leak_kpa_per_s.unwrap_or(0.0),
                whole_pressure_kpa,
            }),
            pressure_now: zone.tyre_pressure_kpa,
            on: zone.on.clone(),
            opens: zone.opens.clone(),
        }
    }

    /// Whether it is an engine: no torque at no health.
    pub fn is_engine(&self) -> bool {
        self.part.as_deref() == Some(ZONE_PART_ENGINE)
    }

    /// Whether it is a fuel tank: it leaks at no health, and the engine needs what is in it.
    pub fn is_fuel(&self) -> bool {
        self.part.as_deref() == Some(ZONE_PART_FUEL)
    }

    /// The pressure its tyre starts a run at, kilopascals: what the document kept, else the
    /// wheel's own; `None` where its tyre holds its air.
    pub fn start_pressure_kpa(&self) -> Option<f64> {
        self.puncture
            .map(|puncture| self.pressure_now.unwrap_or(puncture.whole_pressure_kpa))
    }
}

/// What a vehicle with zones keeps from tick to tick: each zone's health, each tank's fuel
/// and each punctured tyre's pressure.
#[derive(Clone, Debug, PartialEq)]
pub struct VehicleDamage {
    /// Each zone's health, by its place.
    health: Vec<f64>,
    /// Each tank's litres left; `None` where the zone is no tank.
    fuel_l: Vec<Option<f64>>,
    /// How many litres each tank has lost, leaks and use alike.
    leaked_l: Vec<f64>,
    /// Each punctured tyre's pressure, kilopascals; `None` where the zone's tyre holds its
    /// air.
    pressure_kpa: Vec<Option<f64>>,
}

/// A zone as `sim.state` and `vehicle.inspect` read it.
#[derive(Clone, Debug, PartialEq)]
pub struct ZoneRead {
    /// Its name.
    pub name: String,
    /// What it is for: `wheel` for a wheel's tyre, else its `part` (`None` for nothing).
    pub part: Option<String>,
    /// Whether a round that goes through it goes on into it (the cabin, or an opening).
    pub hollow: bool,
    /// The wheel it is the tyre of, by its place in the vehicle's wheels; `None` for a box.
    pub wheel: Option<usize>,
    /// Whether its wheel's tyre is flat: the zone at no health, or its air gone. `false` for
    /// a zone that is no wheel's.
    pub flat: bool,
    /// Its health now, and whole.
    pub health: f64,
    pub health_max: f64,
    /// The share of the engine's torque its curve leaves it as its health is, where the zone
    /// is an engine with a curve.
    pub torque: Option<f64>,
    /// Its litres left, where it is a tank.
    pub fuel_l: Option<f64>,
    /// How many litres it has lost, where it is a tank.
    pub leaked_l: Option<f64>,
    /// Its tyre's pressure now, kilopascals, where its tyre can puncture.
    pub tyre_pressure_kpa: Option<f64>,
    /// The node of a seat's mount the zone hangs under, where it does.
    pub on: Option<String>,
    /// The zone whose wall this zone is an opening in, where it is one.
    pub opens: Option<String>,
}

impl VehicleDamage {
    /// The zones of `cards` as the document gives them: whole and the tanks full and the
    /// tyres at their pressure, less what a kept run left in it.
    pub fn of(cards: &[ZoneCard]) -> VehicleDamage {
        VehicleDamage {
            health: cards.iter().map(|card| card.health_now).collect(),
            fuel_l: cards.iter().map(|card| card.fuel_now).collect(),
            leaked_l: cards
                .iter()
                .map(|card| match (card.capacity_l, card.fuel_now) {
                    (Some(capacity), Some(fuel)) => (capacity - fuel).max(0.0),
                    _ => 0.0,
                })
                .collect(),
            pressure_kpa: cards.iter().map(|card| card.start_pressure_kpa()).collect(),
        }
    }

    /// Whether it is the damage of these cards: as many zones, with tanks and punctured tyres
    /// where they were, so a zone list changed in between makes it as the document says.
    pub fn fits(&self, cards: &[ZoneCard]) -> bool {
        self.health.len() == cards.len()
            && self
                .fuel_l
                .iter()
                .zip(cards)
                .all(|(fuel, card)| fuel.is_some() == card.capacity_l.is_some())
            && self
                .pressure_kpa
                .iter()
                .zip(cards)
                .all(|(pressure, card)| pressure.is_some() == card.puncture.is_some())
    }

    /// A zone's health; `None` where there is no such zone.
    pub fn health(&self, zone: usize) -> Option<f64> {
        self.health.get(zone).copied()
    }

    /// A punctured tyre's pressure, kilopascals; `None` where the zone is no puncture or
    /// there is no such zone.
    pub fn pressure_kpa(&self, zone: usize) -> Option<f64> {
        self.pressure_kpa.get(zone).copied().flatten()
    }

    /// The pressure of the wheel `wheel`'s tyre, kilopascals, where a zone of it can
    /// puncture; `None` where none can or the physics keeps no pressure for it.
    pub fn pressure_of_wheel(&self, cards: &[ZoneCard], wheel: usize) -> Option<f64> {
        cards.iter().enumerate().find_map(|(index, card)| {
            (card.wheel == Some(wheel) && card.puncture.is_some())
                .then(|| self.pressure_kpa(index))
                .flatten()
        })
    }

    /// Whether the zone `zone` is disabled: at no health (`false` where there is no such zone).
    pub fn disabled(&self, zone: usize) -> bool {
        self.health.get(zone).is_some_and(|health| *health <= 0.0)
    }

    /// Whether the tyre of the zone `zone` has air left: `Some(true)` or `Some(false)` for a
    /// tyre that can puncture, `None` where it cannot or there is no such zone. A tyre that
    /// had air before a tick and none after it ran out in that tick ([`Self::step`]): said
    /// once, as `vehicle_tyre_flat`.
    pub fn has_air(&self, zone: usize) -> Option<bool> {
        self.pressure_kpa(zone).map(|pressure| pressure > 0.0)
    }

    /// Whether the tyre of the zone `zone` has no air left: a punctured tyre at 0 kilopascals.
    fn out_of_air(&self, zone: usize) -> bool {
        self.has_air(zone) == Some(false)
    }

    /// Whether the wheel `wheel` has a flat tyre: a zone of that wheel at no health, or a
    /// punctured one with no air left.
    pub fn flat(&self, cards: &[ZoneCard], wheel: usize) -> bool {
        cards.iter().enumerate().any(|(index, card)| {
            card.wheel == Some(wheel) && (self.disabled(index) || self.out_of_air(index))
        })
    }

    /// Whether the engine gives torque: every `engine` zone has health, every tank has fuel
    /// (`true` without zones: nothing to stop it).
    pub fn engine_runs(&self, cards: &[ZoneCard]) -> bool {
        cards.iter().enumerate().all(|(index, card)| {
            if card.is_engine() {
                return !self.disabled(index);
            }
            if card.is_fuel() {
                return self
                    .fuel_l
                    .get(index)
                    .copied()
                    .flatten()
                    .is_none_or(|litres| litres > 0.0);
            }
            true
        })
    }

    /// The share of its torque the engine gives as its zones are: the least its `engine`
    /// zones' curves say at the share of health each has left. 1 without a curve: the whole
    /// torque until the zone has no health ([`Self::engine_runs`]).
    pub fn engine_power(&self, cards: &[ZoneCard]) -> f64 {
        let mut power: f64 = 1.0;
        for (index, card) in cards.iter().enumerate() {
            let Some(curve) = card.torque.as_ref().filter(|_| card.is_engine()) else {
                continue;
            };
            let Some(health) = self.health.get(index).copied() else {
                continue;
            };
            let share = if card.health > 0.0 {
                health / card.health
            } else {
                0.0
            };
            power = power.min(curve.at(share));
        }
        power
    }

    /// Takes `damage` off the zone `zone`: its health before and after; `None` where there is
    /// no such zone. The health never goes below 0, and a damage that is not a number is
    /// nothing.
    pub fn hurt(&mut self, zone: usize, damage: f64) -> Option<(f64, f64)> {
        let health = self.health.get_mut(zone)?;
        let before = *health;
        if damage.is_finite() && damage > 0.0 {
            *health = (before - damage).max(0.0);
        }
        Some((before, *health))
    }

    /// What the tick `dt` seconds long takes off the tanks that leak, and off the air of the
    /// tyres below the health their zone names: whether anything changed. A tyre loses
    /// `leak_kpa_per_s` a second down to no air, and nothing more.
    pub fn step(&mut self, cards: &[ZoneCard], dt: f64) -> bool {
        let mut changed = false;
        for (index, card) in cards.iter().enumerate() {
            if !card.is_fuel() || !self.disabled(index) {
                continue;
            }
            let (Some(fuel), Some(leaked)) =
                (self.fuel_l.get_mut(index), self.leaked_l.get_mut(index))
            else {
                continue;
            };
            let Some(fuel) = fuel.as_mut() else {
                continue;
            };
            if !(dt.is_finite() && dt > 0.0) {
                continue;
            }
            let lost = (card.leak_l_per_s * dt).min(*fuel).max(0.0);
            if lost > 0.0 {
                *fuel -= lost;
                *leaked += lost;
                changed = true;
            }
        }
        for (index, card) in cards.iter().enumerate() {
            let Some(puncture) = &card.puncture else {
                continue;
            };
            let (Some(health), Some(pressure)) = (
                self.health.get(index).copied(),
                self.pressure_kpa.get_mut(index),
            ) else {
                continue;
            };
            let Some(pressure) = pressure.as_mut() else {
                continue;
            };
            let below = card.health > 0.0 && health / card.health < puncture.below;
            if !below || !(dt.is_finite() && dt > 0.0) || *pressure <= 0.0 {
                continue;
            }
            let now = (*pressure - puncture.kpa_per_s * dt).max(0.0);
            if now != *pressure {
                *pressure = now;
                changed = true;
            }
        }
        changed
    }

    /// Mends the zone `zone`, or every zone when `None`: the places it mended, in order. A
    /// mended zone is whole, its tank full and its tyre at its wheel's pressure.
    pub fn repair(&mut self, cards: &[ZoneCard], zone: Option<usize>) -> Vec<usize> {
        let places: Vec<usize> = match zone {
            Some(zone) => vec![zone],
            None => (0..cards.len()).collect(),
        };
        let mut mended = Vec::new();
        for index in places {
            let (Some(health), Some(card)) = (self.health.get_mut(index), cards.get(index)) else {
                continue;
            };
            *health = card.health;
            if let Some(fuel) = self.fuel_l.get_mut(index)
                && card.capacity_l.is_some()
            {
                *fuel = card.capacity_l;
            }
            if let (Some(pressure), Some(puncture)) =
                (self.pressure_kpa.get_mut(index), card.puncture.as_ref())
            {
                *pressure = Some(puncture.whole_pressure_kpa);
            }
            mended.push(index);
        }
        mended
    }

    /// Every zone as it is read.
    pub fn read(&self, cards: &[ZoneCard]) -> Vec<ZoneRead> {
        cards
            .iter()
            .enumerate()
            .map(|(index, card)| {
                let health = self.health.get(index).copied().unwrap_or(0.0);
                let share = if card.health > 0.0 {
                    health / card.health
                } else {
                    0.0
                };
                ZoneRead {
                    name: card.name.clone(),
                    part: card
                        .wheel
                        .map_or_else(|| card.part.clone(), |_| Some("wheel".to_owned())),
                    hollow: card.hollow,
                    wheel: card.wheel,
                    flat: card.wheel.is_some_and(|wheel| self.flat(cards, wheel)),
                    health,
                    health_max: card.health,
                    torque: card
                        .torque
                        .as_ref()
                        .filter(|_| card.is_engine())
                        .map(|curve| curve.at(share)),
                    fuel_l: self.fuel_l.get(index).copied().flatten(),
                    leaked_l: card
                        .capacity_l
                        .map(|_| self.leaked_l.get(index).copied().unwrap_or(0.0)),
                    tyre_pressure_kpa: self.pressure_kpa(index),
                    on: card.on.clone(),
                    opens: card.opens.clone(),
                }
            })
            .collect()
    }

    /// Writes what it keeps into the state's hash: every zone's health, every tank's litres
    /// left, every tank's litres gone and every punctured tyre's pressure.
    pub fn write(&self, hasher: &mut StateHasher) {
        for value in self
            .health
            .iter()
            .chain(self.fuel_l.iter().flatten())
            .chain(self.leaked_l.iter())
            .chain(self.pressure_kpa.iter().flatten())
        {
            hasher.write_f64(*value);
        }
    }

    /// Whether anything is not as it was whole: a zone hurt, a tank not full, a tyre not at
    /// its wheel's pressure.
    pub fn is_whole(&self, cards: &[ZoneCard]) -> bool {
        self.health
            .iter()
            .zip(cards)
            .all(|(health, card)| *health == card.health)
            && self
                .fuel_l
                .iter()
                .zip(cards)
                .all(|(fuel, card)| *fuel == card.capacity_l)
            && self.pressure_kpa.iter().zip(cards).all(|(pressure, card)| {
                pressure.is_none_or(|pressure| {
                    card.puncture
                        .as_ref()
                        .is_some_and(|puncture| pressure == puncture.whole_pressure_kpa)
                })
            })
    }

    /// Writes what it keeps into the zones `zones` of the document, in their order, as a
    /// session that keeps the run leaves them ([`crate::Sim::into_world`]): a hurt zone's
    /// `health_now`, a tank's `fuel_l` and a punctured tyre's `tyre_pressure_kpa`, each the
    /// number the simulation kept, and none of them where the zone is whole, whatever the
    /// document said of it before.
    pub fn document(&self, cards: &[ZoneCard], zones: &mut [VehicleZone]) {
        for (index, (card, zone)) in cards.iter().zip(zones.iter_mut()).enumerate() {
            let health = self.health.get(index).copied().unwrap_or(card.health);
            zone.health_now = (health != card.health).then_some(health);
            zone.fuel_l = match (card.capacity_l, self.fuel_l.get(index).copied().flatten()) {
                (Some(capacity), Some(fuel)) if fuel != capacity => Some(fuel),
                _ => None,
            };
            zone.tyre_pressure_kpa = card
                .puncture
                .zip(self.pressure_kpa(index))
                .filter(|(puncture, pressure)| *pressure != puncture.whole_pressure_kpa)
                .map(|(_, pressure)| pressure);
        }
    }

    /// Hears what the document says of each zone's health, fuel and pressure where it says
    /// else than it did: `before` are the cards the vehicle had and `now` those it has, so a
    /// `vehicle.set` that gives a zone another `health_now`, `fuel_l` or `tyre_pressure_kpa`
    /// (or its wheel another `tyre_pressure_kpa`) is heard while the run goes on, and what it
    /// does not change stays the run's.
    pub fn reseed(&mut self, before: &[ZoneCard], now: &[ZoneCard]) {
        for (index, (was, card)) in before.iter().zip(now).enumerate() {
            if was.health_now != card.health_now
                && let Some(health) = self.health.get_mut(index)
            {
                *health = card.health_now;
            }
            if was.fuel_now != card.fuel_now
                && let Some(fuel) = self.fuel_l.get_mut(index)
            {
                *fuel = card.fuel_now;
            }
            if was.start_pressure_kpa() != card.start_pressure_kpa()
                && let Some(pressure) = self.pressure_kpa.get_mut(index)
            {
                *pressure = card.start_pressure_kpa();
            }
        }
    }
}

/// The face of a zone a round meets next.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Face<'a> {
    /// The vehicle.
    pub vehicle: EntityId,
    /// The vehicle's entity.
    pub entity: &'a Entity,
    /// The zone, by its place in the component's zones.
    pub zone: usize,
    /// How far ahead along the round's path, metres from where it is.
    pub at_m: f64,
    /// The outward normal of the face.
    pub normal: [f64; 3],
    /// The round is inside the zone and leaves it through this face.
    pub leaving: bool,
    /// The turn of the mount a zone under its node hangs under, in the entity's own frame
    /// ([`Turned::orientation`]); `None` for a zone of the hull.
    pub turned: Option<Orientation>,
    /// The wall is crossed in an opening of it ([`VehicleZone::opens`] on another zone): a
    /// hole, nothing to pay.
    pub opening: bool,
}

/// How a zone that hangs under the node of a mount is turned
/// ([`gamecraft_world::VehicleZone::on`], `docs/design/physics.md`, *Vehicle damage*): the
/// mount, whether the zone hangs under its cradle (the elevation moves it) or under its ring
/// (it does not), and where the mount stands. The zone's shape is as the model rests; this
/// carries it as the picture draws the node it hangs under.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Turned<'a> {
    /// The mount of the seat whose node the zone hangs under.
    pub mount: &'a RingMount,
    /// The zone hangs under the cradle: it rises with the elevation too.
    pub cradle: bool,
    /// The ring's bearing, degrees in the entity's own frame.
    pub bearing_deg: f64,
    /// The cradle's elevation, degrees up from level.
    pub elevation_deg: f64,
}

impl Turned<'_> {
    /// The mount's turn in the entity's own frame.
    pub fn orientation(&self) -> Orientation {
        RingMount::orientation(
            self.bearing_deg,
            if self.cradle { self.elevation_deg } else { 0.0 },
        )
    }

    /// Where a point of the entity's own frame at rest is, in the entity's own frame, as the
    /// mount carries it: raised with the cradle about the trunnion where it hangs under the
    /// cradle, and turned with the ring about its axis.
    pub fn place(&self, point: [f64; 3]) -> [f64; 3] {
        if self.cradle {
            self.mount
                .carried(self.bearing_deg, self.elevation_deg, point)
        } else {
            self.mount.on_ring(self.bearing_deg, point)
        }
    }
}

/// How the zone `zone` of the vehicle `id` is turned by the mount it hangs under: `None` for
/// a zone of the hull, and for one under a node no mount of the vehicle names (a document the
/// world refuses; the simulation meets it at its rest, as the hull's, and nothing panics). A
/// mount nobody sat at yet is at its rest, as its gunner will find it.
fn turned_of<'a>(
    id: EntityId,
    vehicle: &'a Vehicle,
    zone: &VehicleZone,
    mounts: &BTreeMap<MountAt, MountState>,
) -> Option<Turned<'a>> {
    let on = zone.on.as_deref()?;
    let (seat, cradle) = vehicle.mount_of_node(on).ok()??;
    let mount = vehicle.seats.get(seat)?.mount.as_ref()?;
    let state = mounts
        .get(&MountAt { vehicle: id, seat })
        .copied()
        .unwrap_or_else(|| MountState::fresh(mount));
    if !(state.bearing_deg.is_finite() && state.elevation_deg.is_finite()) {
        return None;
    }
    Some(Turned {
        mount,
        cradle,
        bearing_deg: state.bearing_deg,
        elevation_deg: state.elevation_deg,
    })
}

/// The cut of a box of the entity's own frame at rest (its centre `centre` and its half
/// extents `half`), carried by the mount `turned`, then turned and placed as the entity is.
fn cut_carried(
    entity: &Entity,
    turned: Turned<'_>,
    centre: [f64; 3],
    half: [f64; 3],
    origin: [f64; 3],
    dir: [f64; 3],
) -> Option<Cut> {
    let own = entity.orientation();
    let carried = own.turn(turned.place(centre));
    let centre = [
        entity.position[0] + carried[0],
        entity.position[1] + carried[1],
        entity.position[2] + carried[2],
    ];
    if !(centre.iter().all(|c| c.is_finite()) && half.iter().all(|c| c.is_finite())) {
        return None;
    }
    ray::cut_box_oriented(origin, dir, centre, half, own.then(turned.orientation()))
}

/// The cut of a zone of `entity` by the ray from `origin` along the unit `dir`. A zone that is
/// a named node of the entity's model is the box the host measured around that node, placed
/// as the model is; `None` where the entity has no model, the asset was not measured or has
/// no such node (`engine`, or `engine_collider` where it follows the convention). A zone that
/// hangs under a mount's node (`turned`) is carried by the mount first, as the picture draws
/// the node it hangs under.
fn cut_of(
    world: &World,
    entity: &Entity,
    zone: &VehicleZone,
    turned: Option<Turned<'_>>,
    origin: [f64; 3],
    dir: [f64; 3],
) -> Option<Cut> {
    if let Some(node) = &zone.node {
        let asset = &entity.model()?.asset;
        let nodes = world.model_nodes(asset)?;
        let part = nodes
            .get(node)
            .or_else(|| nodes.get(&format!("{node}_collider")))?;
        let bounds = part.bounds.as_ref().filter(|b| b.is_valid())?;
        if let Some(turned) = turned {
            // The measured box, times the model's scale and the entity's, as `ModelBox::part`
            // places it, before the mount carries it.
            let model = entity.model()?;
            let scale = entity.scale.times([model.scale; 3]);
            let (c, h) = (bounds.center(), bounds.half());
            return cut_carried(
                entity,
                turned,
                [c[0] * scale[0], c[1] * scale[1], c[2] * scale[2]],
                [h[0] * scale[0], h[1] * scale[1], h[2] * scale[2]],
                origin,
                dir,
            );
        }
        let placed = gamecraft_world::ModelBox::part(entity, bounds.center(), bounds.half())?;
        return ray::cut_box_oriented(
            origin,
            dir,
            placed.center,
            placed.half,
            placed.orientation(),
        );
    }
    let orientation = entity.orientation();
    // World from the entity's own frame: turned as the entity is, from its base.
    let to_world = |local: [f64; 3]| {
        let turned = orientation.turn(local);
        [
            entity.position[0] + turned[0],
            entity.position[1] + turned[1],
            entity.position[2] + turned[2],
        ]
    };
    let vehicle = entity.vehicle()?;
    if let Some(wheel) = zone.wheel {
        let wheel = vehicle.wheels.get(wheel)?;
        let radius = wheel.radius_m;
        let width = wheel
            .tyre_width_m
            .filter(|width| width.is_finite() && *width > 0.0)
            .unwrap_or(radius * WHEEL_WIDTH_SHARE);
        // The wheel stands where the component hangs it at rest: under its mount by the
        // spring's rest length; its axle is the entity's x.
        let centre = to_world([
            wheel.position[0],
            wheel.position[1] - wheel.suspension_m,
            wheel.position[2],
        ]);
        let upright = orientation.then(Orientation {
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            roll_deg: 90.0,
        });
        let axis = upright.turn([0.0, 1.0, 0.0]);
        let base = [
            centre[0] - axis[0] * width * 0.5,
            centre[1] - axis[1] * width * 0.5,
            centre[2] - axis[2] * width * 0.5,
        ];
        return ray::cut_cylinder_oriented(origin, dir, base, radius, width, upright);
    }
    let boxed = zone.boxed.as_ref()?;
    // Metres before the entity's scale, as its `shape`.
    let scale = entity.scale;
    let centre = [
        boxed.at[0] * scale.x,
        boxed.at[1] * scale.y,
        boxed.at[2] * scale.z,
    ];
    let half = [
        boxed.size[0] * scale.x * 0.5,
        boxed.size[1] * scale.y * 0.5,
        boxed.size[2] * scale.z * 0.5,
    ];
    if let Some(turned) = turned {
        return cut_carried(entity, turned, centre, half, origin, dir);
    }
    let centre = to_world(centre);
    ray::cut_box_oriented(origin, dir, centre, half, orientation)
}

/// The zones a round is inside of over one substep, by vehicle and place ([`next`]).
pub(crate) type Inside = Vec<(EntityId, usize)>;

/// The face by which the round at `pos` along the unit `dir` is only now coming into the zone
/// `zone` of `entity`, its outward normal and the point it crosses the face at; `None` where
/// it is inside already. A round that left a zone stands on the face it left by, and one that
/// went into a zone is a hair past that face ([`SURFACE_SKIN_M`]): on or over a face another
/// zone shares, it has not met that zone yet. One less than `within_m` past the face counts
/// as on it.
fn comes_in(
    world: &World,
    entity: &Entity,
    zone: &VehicleZone,
    turned: Option<Turned<'_>>,
    pos: [f64; 3],
    dir: [f64; 3],
    within_m: f64,
) -> Option<([f64; 3], [f64; 3])> {
    let back = ray::along(pos, dir, -LOOK_BACK_M);
    let entry = cut_of(world, entity, zone, turned, back, dir)?.hit;
    // From inside there is no face to come in by.
    if entry.distance_m <= SAME_M {
        return None;
    }
    let normal = entry.normal;
    let cos = -(dir[0] * normal[0] + dir[1] * normal[1] + dir[2] * normal[2]);
    let depth_m = (LOOK_BACK_M - entry.distance_m) * cos;
    (depth_m < within_m).then_some((normal, ray::along(back, dir, entry.distance_m)))
}

/// Whether the zone of `face` is itself an opening ([`VehicleZone::opens`]): a document the
/// world refused gives nothing here, and the wall is paid as it stands.
fn opens_a_zone(face: &Face<'_>) -> bool {
    face.entity
        .vehicle()
        .and_then(|vehicle| vehicle.zones.get(face.zone))
        .is_some_and(|zone| zone.opens.is_some())
}

/// Whether the face of the wall `wall` of the vehicle `id`, whose outward normal is `normal`,
/// crossed at `point` by the round that flies along the unit `dir`, is crossed in an
/// opening. Two things must hold, and both do for a pane flush with the wall, a hair proud
/// of it or sunk in it by a hand's width:
///
/// - The point lies in the opening: one of the zones that open that wall has its box on the
///   face's normal through the point, within [`OPENING_IN_WALL_M`] of the face on either
///   side, as the mount it hangs under turned it ([`cut_of`]).
/// - The round's own line meets that opening's box within the wall: from the point, forward
///   or back, no further along the round's path than the slant makes of [`OPENING_IN_WALL_M`],
///   that is [`OPENING_IN_WALL_M`] / cos(angle between the path and the face's normal).
///
/// The footprint alone is not enough: a slanted round that crosses the face within it and
/// misses the glass, as the glass is sunk and the round passes beside its edge, pays the
/// wall, and so does a round from the side that meets the strip of a side wall beside the
/// pane's thickness. Else the wall would be free armour for every slanted round, a slit
/// round every windscreen. And the line alone is not enough either: a round that leaves a
/// pane standing proud of the wall through its side crosses the wall's plane beside the
/// pane, where the wall is whole, and pays it. Outside the opening the wall is what it is,
/// right up to the edge.
fn in_opening(
    field: &Field<'_>,
    id: EntityId,
    entity: &Entity,
    wall: &VehicleZone,
    point: [f64; 3],
    normal: [f64; 3],
    dir: [f64; 3],
) -> bool {
    let Some(vehicle) = entity.vehicle() else {
        return false;
    };
    vehicle
        .zones
        .iter()
        .filter(|opening| opening.opens.as_deref() == Some(wall.name.as_str()))
        .any(|opening| {
            let turned = turned_of(id, vehicle, opening, field.mounts);
            // The point lies in the opening: its box on the face's normal through the point.
            let back = [-normal[0], -normal[1], -normal[2]];
            let from = ray::along(point, normal, OPENING_IN_WALL_M);
            let on_the_normal = cut_of(field.world, entity, opening, turned, from, back)
                .is_some_and(|cut| cut.hit.distance_m <= 2.0 * OPENING_IN_WALL_M);
            if !on_the_normal {
                return false;
            }
            // And the round's own line meets it within the wall, forward or back.
            let cos = (dir[0] * normal[0] + dir[1] * normal[1] + dir[2] * normal[2]).abs();
            if !(cos.is_finite() && cos >= COS_MIN) {
                return false;
            }
            let reach = OPENING_IN_WALL_M / cos;
            let back = [-dir[0], -dir[1], -dir[2]];
            // Forward from the point, and back from a point as far before it as the slant
            // allows: the opening lies between the two.
            let from = ray::along(point, back, reach);
            cut_of(field.world, entity, opening, turned, from, dir)
                .is_some_and(|cut| cut.hit.distance_m <= 2.0 * reach)
        })
}

/// The nearest face of a zone of a vehicle with zones ([`Field::zoned`]) the ray from `pos`
/// along the unit `dir` meets within `remaining` metres: the face it enters a zone through, or
/// the face it leaves a hollow zone through when it is inside one. Where two are as far, an
/// opening before the wall it is in (a windscreen flush with a cab's wall is met first), then
/// the vehicle with the lower id and then the lower zone. `None` where no zone is met that
/// near. The face of a wall the ray crosses in an opening of it comes back as `opening`: a
/// hole, nothing to pay.
///
/// `inside` holds the zones the round is in, kept over a substep: the caller adds each one it
/// enters. At the start of the substep (`starts`) it is not known yet, and a zone the round is
/// a hair inside of is one it went into at the end of the last.
pub(crate) fn next<'a>(
    field: &Field<'a>,
    pos: [f64; 3],
    dir: [f64; 3],
    remaining: f64,
    inside: &mut Inside,
    starts: bool,
) -> Option<Face<'a>> {
    let mut best: Option<Face<'a>> = None;
    let mut crossed = [0.0; 3];
    let known = std::mem::take(inside);
    let within_m = SURFACE_SKIN_M * if starts { 0.5 } else { 2.0 };
    for &id in field.zoned {
        let Some(entity) = field.world.entity(id) else {
            continue;
        };
        let Some(vehicle) = entity.vehicle() else {
            continue;
        };
        for (index, zone) in vehicle.zones.iter().enumerate() {
            // How a zone under a mount's node is turned, as the last step left the mount.
            let turned = turned_of(id, vehicle, zone, field.mounts);
            let Some(cut) = cut_of(field.world, entity, zone, turned, pos, dir) else {
                continue;
            };
            let (at_m, normal, leaving, point) = if cut.hit.distance_m > SAME_M {
                (
                    cut.hit.distance_m,
                    cut.hit.normal,
                    false,
                    ray::along(pos, dir, cut.hit.distance_m),
                )
            } else if cut.exit.distance_m <= SAME_M {
                // It is on its way out of it already.
                continue;
            } else {
                let entry = if known.contains(&(id, index)) {
                    None
                } else {
                    comes_in(field.world, entity, zone, turned, pos, dir, within_m)
                };
                if let Some((normal, point)) = entry {
                    (0.0, normal, false, point)
                } else {
                    inside.push((id, index));
                    (
                        cut.exit.distance_m,
                        cut.exit.normal,
                        true,
                        ray::along(pos, dir, cut.exit.distance_m),
                    )
                }
            };
            if at_m.is_nan() || at_m > remaining {
                continue;
            }
            let nearer = best.is_none_or(|face| {
                at_m < face.at_m
                    || (zone.opens.is_some()
                        && !opens_a_zone(&face)
                        && (at_m - face.at_m).abs() <= SAME_M)
            });
            if nearer {
                best = Some(Face {
                    vehicle: id,
                    entity,
                    zone: index,
                    at_m,
                    normal,
                    leaving,
                    turned: turned.as_ref().map(Turned::orientation),
                    opening: false,
                });
                crossed = point;
            }
        }
    }
    let mut face = best?;
    if !face.leaving
        && let Some(wall) = face
            .entity
            .vehicle()
            .and_then(|vehicle| vehicle.zones.get(face.zone))
        && wall.opens.is_none()
    {
        face.opening = in_opening(
            field,
            face.vehicle,
            face.entity,
            wall,
            crossed,
            face.normal,
            dir,
        );
    }
    Some(face)
}

/// The armour of a face, in millimetres along a path that meets the face's outward unit
/// `normal` along the unit `dir`: `armour_mm / cos(angle)`, infinite where the path lies in
/// the surface (nothing goes through sideways).
pub fn armour_along_mm(armour_mm: f64, dir: [f64; 3], normal: [f64; 3]) -> f64 {
    let cos = (dir[0] * normal[0] + dir[1] * normal[1] + dir[2] * normal[2]).abs();
    if !(cos.is_finite() && cos >= COS_MIN) || !armour_mm.is_finite() {
        return f64::INFINITY;
    }
    (armour_mm.max(0.0) / cos).max(0.0)
}

/// Whether a round with the card `card` at `speed_mps` goes through `armour_along_mm` of
/// armour along its path, and with what share of its energy: `(penetration - armour) /
/// penetration`, 1 through no armour. A round without a card goes through no armour but none
/// at all (0 mm): a zone without armour is passed as before.
pub fn through(card: Option<Penetration>, speed_mps: f64, armour_along_mm: f64) -> (bool, f64) {
    if !armour_along_mm.is_finite() || !speed_mps.is_finite() || speed_mps < 0.0 {
        return (false, 0.0);
    }
    let penetration = card.map_or(0.0, |card| card.at(speed_mps));
    if penetration < armour_along_mm || !penetration.is_finite() {
        return (false, 0.0);
    }
    let keep = if penetration > 0.0 {
        ((penetration - armour_along_mm) / penetration).clamp(0.0, 1.0)
    } else {
        1.0
    };
    (true, keep)
}

/// What a round did at a zone's face.
#[derive(Debug, PartialEq)]
pub(crate) enum ZoneMet {
    /// Its flight ends here.
    Ends(Box<Struck>),
    /// It flies on from `point` along `dir` at `speed_mps`; `used` is how far it flew from
    /// where it was.
    GoesOn {
        used: f64,
        point: [f64; 3],
        dir: [f64; 3],
        speed_mps: f64,
    },
}

/// What a round took off a zone: applied when its flight over the substep is over
/// ([`crate::combat::fly`]).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ZoneHit {
    /// The vehicle.
    pub vehicle: EntityId,
    /// The zone, by its place.
    pub zone: usize,
    /// Its name.
    pub name: String,
    /// The health it took off it.
    pub damage: f64,
}

/// Where the health of the zones of the running vehicles lives, for the round that meets one
/// (the physics: [`crate::physics::Physics`]).
pub(crate) trait ZoneHealth {
    /// Takes `damage` off the zone `zone` of the vehicle `vehicle`: its health before and
    /// after; `None` where there is no such vehicle or zone.
    fn hurt_zone(&mut self, vehicle: EntityId, zone: usize, damage: f64) -> Option<(f64, f64)>;

    /// Whether the zone `zone` of the vehicle `vehicle` is disabled, at no health
    /// ([`VehicleDamage::disabled`]); `false` where nothing is known of it.
    fn zone_disabled(&self, vehicle: EntityId, zone: usize) -> bool {
        let _ = (vehicle, zone);
        false
    }
}

/// The round `p` meets the face `face` of a zone of a vehicle: the rule of the armour, and
/// what the round does. `speed` is its speed there and `pos` where it flies from, along the
/// unit `dir`; the events go to `events` and what it took off zones to `zone_hits`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn meet(
    field: &Field<'_>,
    p: &mut Projectile,
    face: Face<'_>,
    pos: [f64; 3],
    dir: [f64; 3],
    speed: f64,
    events: &mut Vec<EventKind>,
    zone_hits: &mut Vec<ZoneHit>,
) -> ZoneMet {
    let Some(zone) = face
        .entity
        .vehicle()
        .and_then(|vehicle| vehicle.zones.get(face.zone))
    else {
        return ZoneMet::GoesOn {
            used: face.at_m,
            point: ray::along(pos, dir, face.at_m),
            dir,
            speed_mps: speed,
        };
    };
    let point = ray::along(pos, dir, face.at_m);
    // The way out of a hollow zone it is in: no armour to go through again, nothing said.
    if face.leaving {
        return ZoneMet::GoesOn {
            used: face.at_m,
            point,
            dir,
            speed_mps: speed,
        };
    }
    let energy = 0.5 * p.mass_kg * speed * speed;
    let ends = |normal: [f64; 3]| {
        ZoneMet::Ends(Box::new(Struck {
            target: Some(face.vehicle),
            attachment: None,
            point,
            normal,
            speed_mps: speed,
            energy_j: energy,
            material: None,
            depth_m: None,
            zone: Some(zone.name.clone()),
            plate: None,
            plate_wear: None,
            plate_failed: None,
            wound: None,
        }))
    };
    let say = |penetrated: bool, damage: f64, outcome: &'static str| EventKind::VehicleHit {
        projectile: p.id,
        shooter: p.shooter,
        target: face.vehicle,
        zone: zone.name.clone(),
        point,
        normal: face.normal,
        speed_mps: speed,
        energy_j: energy,
        penetrated,
        damage,
        outcome: match outcome {
            "ricochet" => VehicleOutcome::Ricochet,
            "stopped" => VehicleOutcome::Stops,
            _ => VehicleOutcome::Through,
        },
    };
    // A hole: the wall is crossed in an opening of it, or an opening shot out is (a pane at
    // no health keeps its place). Nothing is paid, nothing bounces, and the round flies on
    // from just inside the face, unchanged: what is behind takes what it has left.
    let spent = zone.opens.is_some()
        && field
            .zone_health
            .is_some_and(|health| health.zone_disabled(face.vehicle, face.zone));
    if face.opening || spent {
        events.push(say(true, 0.0, "through"));
        return ZoneMet::GoesOn {
            used: face.at_m + SURFACE_SKIN_M,
            point: [
                point[0] - face.normal[0] * SURFACE_SKIN_M,
                point[1] - face.normal[1] * SURFACE_SKIN_M,
                point[2] - face.normal[2] * SURFACE_SKIN_M,
            ],
            dir,
            speed_mps: speed,
        };
    }
    // The face's armour, in the entity's own frame: per face where the zone says so. A zone
    // under a mount's node is turned by it, so its faces are the box's as it rests.
    let mut local = face.entity.orientation().unturn(face.normal);
    if let Some(turned) = face.turned {
        local = turned.unturn(local);
    }
    let armour = zone.armour_on(local);
    let along = armour_along_mm(armour, dir, face.normal);
    // A round that is inside cannot bounce off the way out.
    if !face.leaving && grazes(dir, face.normal, zone.ricochet_deg) {
        let (bounced, share) = bounce(dir, face.normal);
        let speed_out = speed * share;
        if share > 0.0 && speed_out.is_finite() {
            let mut rng = p.draws(field.world.seed, LABEL_ARMOUR);
            let turned = away_from(turn(&mut rng, RICOCHET_SCATTER_MRAD, bounced), face.normal);
            events.push(say(false, 0.0, "ricochet"));
            upset(p);
            return ZoneMet::GoesOn {
                used: face.at_m + SURFACE_SKIN_M,
                point: [
                    point[0] + face.normal[0] * SURFACE_SKIN_M,
                    point[1] + face.normal[1] * SURFACE_SKIN_M,
                    point[2] + face.normal[2] * SURFACE_SKIN_M,
                ],
                dir: turned,
                speed_mps: speed_out,
            };
        }
        events.push(say(false, 0.0, "stopped"));
        return ends(face.normal);
    }
    let (goes, keep) = through(p.penetration, speed, along);
    if !goes {
        events.push(say(false, 0.0, "stopped"));
        return ends(face.normal);
    }
    let speed_out = speed * keep.sqrt();
    // What it left in the zone: all it had where it ends, the share the armour took where it
    // goes on (the cabin, an opening).
    let left = if zone.is_hollow() {
        energy * (1.0 - keep)
    } else {
        energy
    };
    let damage = (left * p.damage_per_joule).max(0.0);
    zone_hits.push(ZoneHit {
        vehicle: face.vehicle,
        zone: face.zone,
        name: zone.name.clone(),
        damage,
    });
    events.push(say(true, damage, "through"));
    if !zone.is_hollow() {
        return ends(face.normal);
    }
    let mut rng = p.draws(field.world.seed, LABEL_ARMOUR);
    let cone = (ARMOUR_DEFLECT_MRAD_PER_MM * along).min(MAX_DEFLECTION_MRAD);
    let turned = turn(&mut rng, cone, dir);
    upset(p);
    // It flies on from just inside the face it went through (a step in, against the outward
    // normal), so the same face is not met again.
    ZoneMet::GoesOn {
        used: face.at_m + SURFACE_SKIN_M,
        point: [
            point[0] - face.normal[0] * SURFACE_SKIN_M,
            point[1] - face.normal[1] * SURFACE_SKIN_M,
            point[2] - face.normal[2] * SURFACE_SKIN_M,
        ],
        dir: turned,
        speed_mps: speed_out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_math::Portable;
    use gamecraft_world::{
        Component, EntityDraft, ModelCollider, NodeBounds, NodePart, NodeParts, Nodes, RingMount,
        Seat, Vehicle, Wheel,
    };

    fn close(a: f64, b: f64, within: f64) -> bool {
        (a - b).abs() <= within
    }

    #[test]
    fn a_round_goes_through_what_its_card_lets_at_its_speed() {
        // A pistol-class round's card, 10 mm at its muzzle; a heavy machine gun's, 20 mm at
        // 800 m/s (the cards of the brief's oracles, generic numbers).
        let pistol = Penetration {
            mm: 10.0,
            ref_mps: 360.0,
        };
        let heavy = Penetration {
            mm: 20.0,
            ref_mps: 800.0,
        };
        // Square on, at the card's speed: exactly its 10 mm; a hair less and it stops.
        assert_eq!(through(Some(pistol), 360.0, 10.0), (true, 0.0));
        assert!(!through(Some(pistol), 360.0, 10.001).0);
        // At 100 m a pistol round keeps the larger share of its speed, say 310 m/s of 360:
        // 10 x (310/360)^2 = 7.4 mm: it does not go through 10 mm.
        let at_100 = pistol.at(310.0);
        assert!(at_100 > 7.0 && at_100 < 7.9, "{at_100}");
        assert!(!through(Some(pistol), 310.0, 10.0).0);
        // The heavy round at 100 m, say 740 m/s: 20 x (740/800)^2 = 17.1 mm: it goes through
        // 10 mm and keeps 42 % of its energy.
        let at_100 = heavy.at(740.0);
        assert!(close(at_100, 17.1, 0.1), "{at_100}");
        let (goes, keep) = through(Some(heavy), 740.0, 10.0);
        assert!(goes && close(keep, 0.417, 0.005), "keep {keep}");
        // Oblique, the armour is thicker along the path: at 60 degrees from the normal
        // (cos 0.5) 10 mm counts as 20: the heavy round stops; the pistol's does too.
        let along = armour_along_mm(10.0, [1.0, 0.0, 0.0], [0.5, 0.866, 0.0]);
        assert!(close(along, 20.0, 1e-9), "{along}");
        assert!(!through(Some(heavy), 740.0, along).0);
        // No armour: a round without a card goes through, losing nothing.
        assert_eq!(through(None, 300.0, 0.0), (true, 1.0));
        assert_eq!(through(Some(pistol), 300.0, 0.0), (true, 1.0));
        // Any armour stops a round without a card.
        assert!(!through(None, 300.0, 0.1).0);
        // A path in the surface, a speed that is not a number: it stops, with a finite answer.
        // A card that is not a number is no card (0 mm): through no armour, stopped by any.
        assert_eq!(
            armour_along_mm(10.0, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            f64::INFINITY
        );
        assert!(!through(None, f64::NAN, 0.0).0);
        assert!(!through(Some(pistol), f64::NAN, 10.0).0);
        let no_card = Some(Penetration {
            mm: f64::NAN,
            ref_mps: 1.0,
        });
        assert_eq!(through(no_card, 300.0, 0.0), (true, 1.0));
        assert_eq!(through(no_card, 300.0, 0.001), (false, 0.0));
        assert_eq!(no_card.map_or(0.0, |card| card.at(300.0)), 0.0);
    }

    #[test]
    fn a_pistol_round_does_not_go_through_ten_mm_and_a_heavy_one_does() {
        // Ten millimetres of armour, shot square on.
        let pistol = Penetration {
            mm: 10.0,
            ref_mps: 360.0,
        };
        let heavy = Penetration {
            mm: 20.0,
            ref_mps: 800.0,
        };
        let (goes, _) = through(Some(pistol), 310.0, 10.0);
        assert!(!goes, "a pistol round at 100 m stays in 10 mm");
        let (goes, keep) = through(Some(heavy), 740.0, 10.0);
        assert!(goes, "a heavy round at 100 m goes through 10 mm");
        assert!(close(keep, 0.417, 0.005));
    }

    #[test]
    fn the_rule_never_gives_a_number_that_is_not_finite() {
        let card = Some(Penetration {
            mm: 20.0,
            ref_mps: 800.0,
        });
        for speed in [f64::NAN, f64::INFINITY, -1.0, 0.0] {
            let (goes, keep) = through(card, speed, 5.0);
            assert!(!goes || keep.is_finite());
            if goes {
                assert!(speed.is_finite() && speed >= 0.0, "speed {speed}");
            }
        }
    }

    #[test]
    fn a_zone_disabled_stops_the_engine_and_a_flat_wheel_is_found() {
        let cards = vec![
            ZoneCard::of(
                &VehicleZone::boxed("engine", [0.0; 3], [1.0; 3]).with_part("engine"),
                None,
            ),
            ZoneCard::of(&VehicleZone::of_wheel("front_left", 0), None),
            ZoneCard::of(
                &VehicleZone::boxed("tank", [0.0; 3], [1.0; 3]).with_part("fuel"),
                None,
            ),
        ];
        let mut damage = VehicleDamage::of(&cards);
        assert!(damage.engine_runs(&cards));
        assert!(!damage.flat(&cards, 0));
        assert!(damage.is_whole(&cards));
        // Hurt the engine past 0: no torque; the wheel is not flat.
        assert_eq!(damage.hurt(0, 60.0), Some((100.0, 40.0)));
        assert!(damage.engine_runs(&cards));
        assert_eq!(damage.hurt(0, 50.0), Some((40.0, 0.0)));
        assert!(!damage.engine_runs(&cards));
        assert!(!damage.flat(&cards, 0));
        // The wheel goes flat, and stays flat whatever else is hurt.
        assert_eq!(damage.hurt(1, 500.0), Some((100.0, 0.0)));
        assert!(damage.flat(&cards, 0));
        assert!(damage.flat(&cards, 0));
        // A damage that is not a number takes nothing off; a zone that is not there gives
        // nothing.
        assert_eq!(damage.hurt(1, f64::NAN), Some((0.0, 0.0)));
        assert_eq!(damage.hurt(9, 10.0), None);
        // Repairing the engine alone leaves the wheel flat; repairing all makes it whole.
        assert_eq!(damage.repair(&cards, Some(0)), vec![0]);
        assert!(damage.engine_runs(&cards));
        assert!(damage.flat(&cards, 0));
        assert_eq!(damage.repair(&cards, None), vec![0, 1, 2]);
        assert!(damage.is_whole(&cards));
    }

    #[test]
    fn a_tank_at_no_health_leaks_its_rate_and_the_engine_stops_at_empty() {
        let mut tank = VehicleZone::boxed("tank", [0.0; 3], [1.0; 3]).with_part("fuel");
        tank.capacity_l = Some(10.0);
        tank.leak_l_per_s = Some(2.0);
        let cards = vec![
            ZoneCard::of(&tank, None),
            ZoneCard::of(
                &VehicleZone::boxed("e", [0.0; 3], [1.0; 3]).with_part("engine"),
                None,
            ),
        ];
        let mut damage = VehicleDamage::of(&cards);
        assert!(!damage.step(&cards, 1.0), "whole, nothing leaks");
        assert!(damage.hurt(0, 150.0).is_some());
        assert!(damage.step(&cards, 1.0));
        assert!(close(
            damage.read(&cards)[0].fuel_l.unwrap_or(0.0),
            8.0,
            1e-12
        ));
        assert!(damage.engine_runs(&cards));
        // Four more seconds: 0 litres, and nothing more comes out.
        for _ in 0..4 {
            damage.step(&cards, 1.0);
        }
        assert!(close(
            damage.read(&cards)[0].fuel_l.unwrap_or(1.0),
            0.0,
            1e-12
        ));
        assert!(!damage.step(&cards, 1.0));
        assert!(!damage.engine_runs(&cards));
        // The litres gone are counted.
        assert!(close(
            damage.read(&cards)[0].leaked_l.unwrap_or(0.0),
            10.0,
            1e-12
        ));
        // Repair refills it.
        damage.repair(&cards, Some(0));
        assert!(damage.engine_runs(&cards));
        assert!(damage.is_whole(&cards));
    }

    #[test]
    fn a_zone_that_is_a_named_node_is_the_box_measured_around_it() {
        // The host measured the node `engine_collider` of the vehicle's model: the box around
        // its triangles where the rest pose has them. A zone that is that node is met where
        // the same box given as a box is, from every side.
        let mut world = World::new("nodes", 3);
        let mut nodes = NodeParts::new();
        nodes.insert(
            "engine_collider".to_owned(),
            NodePart {
                position: [0.0, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                bounds: Some(NodeBounds {
                    min: [-0.8, 0.1, -2.35],
                    max: [0.8, 0.9, -1.35],
                }),
            },
        );
        let mut all = Nodes::new();
        all.insert("truck.glb".to_owned(), nodes);
        world.set_model_nodes(all);
        let mut model = gamecraft_world::Model::of("truck.glb");
        model.collider = ModelCollider::None;
        let id = world
            .add_entity(EntityDraft {
                name: "Truck".to_owned(),
                position: [10.0, 0.41, 5.0],
                rotation_y_deg: 90.0,
                pitch_deg: 2.0,
                components: vec![
                    Component::Model(model),
                    Component::Body(gamecraft_world::Body::default()),
                    Component::Vehicle(Vehicle::on(vec![Wheel::at([0.8, 0.0, -1.3])])),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        let entity = world.entity(id).unwrap();
        let as_node = VehicleZone::of_node("engine", "engine_collider");
        let as_box = VehicleZone::boxed("engine", [0.0, 0.5, -1.85], [1.6, 0.8, 1.0]);
        let origin = entity.orientation().turn([0.0, 0.5, -10.0]);
        let rays: [[f64; 3]; 4] = [
            entity.orientation().turn([0.0, 0.0, 1.0]),
            entity.orientation().turn([0.2, 0.1, 1.0]),
            entity.orientation().turn([0.0, 1.0, 0.0]),
            entity.orientation().turn([0.9, 0.0, 1.0]),
        ];
        for dir in rays {
            let start = [
                entity.position[0] + origin[0],
                entity.position[1] + origin[1],
                entity.position[2] + origin[2],
            ];
            assert_eq!(
                cut_of(&world, entity, &as_node, None, start, dir),
                cut_of(&world, entity, &as_box, None, start, dir),
                "along {dir:?}"
            );
        }
        // A node the asset does not have, or an entity without a model: no shape to meet.
        let missing = VehicleZone::of_node("engine", "gearbox_collider");
        assert!(cut_of(&world, entity, &missing, None, [0.0; 3], [0.0, 0.0, 1.0]).is_none());
        let bare = world
            .add_entity(EntityDraft {
                name: "Bare".to_owned(),
                position: [0.0; 3],
                components: vec![
                    Component::Shape(gamecraft_world::Shape {
                        kind: gamecraft_world::ShapeKind::Box,
                        size: [1.0; 3],
                        ..gamecraft_world::Shape::default()
                    }),
                    Component::Body(gamecraft_world::Body::default()),
                    Component::Vehicle(Vehicle::on(vec![Wheel::at([0.8, 0.0, -1.3])])),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        assert!(
            cut_of(
                &world,
                world.entity(bare).unwrap(),
                &as_node,
                None,
                [0.0; 3],
                [0.0, 0.0, 1.0]
            )
            .is_none()
        );
    }

    /// A car with a gunner's seat whose mount is `mount`, and the one box zone `zone` (its
    /// `at` is the box's centre at rest): where a zone under a mount's node is met.
    fn mounted(mount: Option<RingMount>, zone: &VehicleZone) -> (World, EntityId) {
        let mut world = World::new("mounted", 5);
        let id = world
            .add_entity(EntityDraft {
                name: "Car".to_owned(),
                position: [10.0, 0.65, 5.0],
                rotation_y_deg: 90.0,
                pitch_deg: 3.0,
                components: vec![
                    Component::Shape(gamecraft_world::Shape {
                        kind: gamecraft_world::ShapeKind::Box,
                        size: [1.8, 0.6, 4.0],
                        ..gamecraft_world::Shape::default()
                    }),
                    Component::Body(gamecraft_world::Body::of_mass(1200.0)),
                    Component::Vehicle(Vehicle {
                        wheels: vec![Wheel::at([-0.8, 0.0, -1.3])],
                        seats: vec![Seat {
                            mount,
                            ..Seat::at("gunner", [0.4, 0.1, 0.2], [1.6, 0.0, 0.2])
                        }],
                        zones: vec![zone.clone()],
                        ..Vehicle::default()
                    }),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        (world, id)
    }

    fn mount() -> RingMount {
        serde_json::from_value(serde_json::json!({
            "ring": "ring", "cradle": "cradle",
            "trunnion": [0.0, 1.1, 0.2], "muzzle": [0.0, 1.2, -0.8],
            "launcher": {"muzzle_velocity_mps": 800.0, "magazine": 100}
        }))
        .unwrap()
    }

    /// The zone `name` hanging under `on` (`None`: of the hull): a plate ahead of the ring's
    /// axis.
    fn plate(name: &str, on: Option<&str>) -> VehicleZone {
        let mut value = serde_json::to_value(VehicleZone::boxed(
            name,
            [0.0, 1.25, -0.75],
            [1.0, 0.6, 0.04],
        ))
        .unwrap();
        if let Some(on) = on {
            value["on"] = serde_json::json!(on);
        }
        serde_json::from_value(value).unwrap()
    }

    /// The cut of the box whose centre `centre` and turn (`yaw_deg`, `pitch_deg`) are in the
    /// entity's own frame, as the entity is: what a round meets of a zone the hand says where
    /// it is.
    fn placed_cut(
        entity: &Entity,
        centre: [f64; 3],
        yaw_deg: f64,
        pitch_deg: f64,
        half: [f64; 3],
        origin: [f64; 3],
        dir: [f64; 3],
    ) -> Cut {
        let own = entity.orientation();
        let turned = own.turn(centre);
        ray::cut_box_oriented(
            origin,
            dir,
            [
                entity.position[0] + turned[0],
                entity.position[1] + turned[1],
                entity.position[2] + turned[2],
            ],
            half,
            own.then(Orientation {
                yaw_deg,
                pitch_deg,
                roll_deg: 0.0,
            }),
        )
        .unwrap_or_else(|| {
            panic!(
                "the hand's cut found nothing: centre {centre:?} yaw {yaw_deg} pitch \
                 {pitch_deg} half {half:?} origin {origin:?} dir {dir:?} own {own:?}"
            )
        })
    }

    #[test]
    fn a_zone_under_a_mount_s_node_is_carried_as_the_mount_carries_its_node() {
        let ring = plate("shield", Some("ring"));
        let (world, id) = mounted(Some(mount()), &ring);
        let entity = world.entity(id).unwrap();
        let own = entity.orientation();
        let origin = own.turn([0.0, 1.25, -10.0]);
        let start = [
            entity.position[0] + origin[0],
            entity.position[1] + origin[1],
            entity.position[2] + origin[2],
        ];
        let dir = own.turn([0.0, 0.0, 1.0]);
        // Nobody sat at the mount: the plate is where the hull's is, to the bit (the mount
        // is not read at all).
        let rest = cut_of(&world, entity, &ring, None, start, dir);
        let hull = plate("shield", None);
        assert_eq!(cut_of(&world, entity, &hull, None, start, dir), rest);
        let at = MountAt {
            vehicle: id,
            seat: 0,
        };
        let mut mounts: BTreeMap<MountAt, MountState> = BTreeMap::new();
        mounts.insert(at, MountState::fresh(&mount()));
        // A mount nobody sat at is at its rest too: the same cut, within a nanometre.
        let fresh = turned_of(id, entity.vehicle().unwrap(), &ring, &mounts).unwrap();
        let at_rest = cut_of(&world, entity, &ring, Some(fresh), start, dir).unwrap();
        assert!(
            close(at_rest.hit.distance_m, rest.unwrap().hit.distance_m, 1e-9),
            "{at_rest:?}"
        );

        // The ring turned a quarter to the left: the plate stands 0.95 m to the car's left,
        // its thick face towards the left, where the ring carries it.
        let mut state = MountState::fresh(&mount());
        state.bearing_deg = 90.0;
        mounts.insert(at, state);
        let turned = turned_of(id, entity.vehicle().unwrap(), &ring, &mounts).unwrap();
        assert!(!turned.cradle);
        let half = [0.5, 0.3, 0.02];
        // By hand: the plate's centre was 0.95 m ahead of the ring's axis at [0, 1.1, 0.2]
        // and 0.15 m over it; a quarter turn to the left puts it 0.95 m to the left of the
        // axis, at the axis's height and distance ahead, turned 90 degrees.
        // The round comes from ahead of the car (its -z): the plate left that side.
        assert_eq!(
            cut_of(&world, entity, &ring, Some(turned), start, dir),
            None
        );
        // The round from the car's right, over the plate's middle, meets its back where the
        // ring carried it: the hand's cut, to the bit.
        let from_right = own.turn([10.0, 1.25, 0.2]);
        let from_right = [
            entity.position[0] + from_right[0],
            entity.position[1] + from_right[1],
            entity.position[2] + from_right[2],
        ];
        let right_dir = own.turn([-1.0, 0.0, 0.0]);
        let expected = placed_cut(
            entity,
            [-0.95, 1.25, 0.2],
            90.0,
            0.0,
            half,
            from_right,
            right_dir,
        );
        assert!(expected.hit.distance_m > 9.0, "{expected:?}");
        assert_eq!(
            cut_of(&world, entity, &ring, Some(turned), from_right, right_dir),
            Some(expected)
        );
        // Its outward normal is the rest's back turned by the ring.
        let normal = own
            .then(RingMount::orientation(90.0, 0.0))
            .turn([0.0, 0.0, 1.0]);
        assert!(
            near3(expected.hit.normal, normal),
            "{expected:?} vs {normal:?}"
        );

        // Under the cradle's node the zone rises with the elevation too, about the trunnion.
        let cradle = plate("shield", Some("cradle"));
        let mut state = MountState::fresh(&mount());
        state.bearing_deg = 0.0;
        state.elevation_deg = 30.0;
        mounts.insert(at, state);
        let turned = turned_of(id, entity.vehicle().unwrap(), &cradle, &mounts).unwrap();
        assert!(turned.cradle);
        // By hand: 0.15 m over and 0.95 m ahead of the trunnion, raised 30 degrees about
        // the trunnion's x: 0.15 cos 30 + 0.95 sin 30 = 0.605 m over it, 0.15 sin 30 -
        // 0.95 cos 30 = -0.748 m ahead of it (it went up and back), turned up 30 degrees.
        let (s30, c30) = gamecraft_math::deg_to_rad(30.0).psin_cos();
        let over = 0.15 * c30 + 0.95 * s30;
        let ahead = 0.15 * s30 - 0.95 * c30;
        assert!(
            over > 0.6 && over < 0.61 && ahead < -0.74 && ahead > -0.75,
            "{over} {ahead}"
        );
        // A level round over the rest's middle passes under the raised plate; one over the
        // raised face meets it, face on: the hand's cut.
        assert_eq!(
            cut_of(&world, entity, &cradle, Some(turned), start, dir),
            None,
            "the bar went up: the level round passes under it"
        );
        let raised_origin = own.turn([0.0, 1.1 + over, -10.0]);
        let raised_start = [
            entity.position[0] + raised_origin[0],
            entity.position[1] + raised_origin[1],
            entity.position[2] + raised_origin[2],
        ];
        let expected = placed_cut(
            entity,
            [0.0, 1.1 + over, 0.2 + ahead],
            0.0,
            30.0,
            half,
            raised_start,
            dir,
        );
        assert_eq!(
            cut_of(&world, entity, &cradle, Some(turned), raised_start, dir),
            Some(expected)
        );
    }

    #[test]
    fn a_zone_under_a_node_no_mount_names_is_met_at_its_rest() {
        // The world refuses a document like this; should one reach the simulation, the zone
        // is the hull's: unturned, where it rests, and nothing panics.
        let ring = plate("shield", Some("ring"));
        let (mut world, id) = mounted(Some(mount()), &ring);
        {
            let entity = world.entity_mut(id).unwrap();
            let Component::Vehicle(mut vehicle) = entity.remove_component("vehicle").unwrap()
            else {
                panic!("a vehicle")
            };
            if let Some(seat) = vehicle.seats.first_mut() {
                seat.mount = None;
            }
            entity.set_component(Component::Vehicle(vehicle));
        }
        let entity = world.entity(id).unwrap();
        let own = entity.orientation();
        let origin = own.turn([0.0, 1.25, -10.0]);
        let start = [
            entity.position[0] + origin[0],
            entity.position[1] + origin[1],
            entity.position[2] + origin[2],
        ];
        let dir = own.turn([0.0, 0.0, 1.0]);
        let mounts: BTreeMap<MountAt, MountState> = BTreeMap::new();
        assert!(turned_of(id, entity.vehicle().unwrap(), &ring, &mounts).is_none());
        assert_eq!(
            cut_of(&world, entity, &ring, None, start, dir),
            cut_of(&world, entity, &plate("shield", None), None, start, dir)
        );
        // A mount with no state of its own is at its rest too.
        let (world, id) = mounted(Some(mount()), &ring);
        let entity = world.entity(id).unwrap();
        let turned = turned_of(id, entity.vehicle().unwrap(), &ring, &mounts).unwrap();
        assert!(
            turned.bearing_deg == 0.0 && turned.elevation_deg == 0.0,
            "{turned:?}"
        );
        // The rest pose through the mount's own products: within a nanometre of the hull's
        // (a yaw of 90 and a pitch of 3 compose a hair differently from the two turns apart).
        let (at_rest, hull) = (
            cut_of(&world, entity, &ring, Some(turned), start, dir).unwrap(),
            cut_of(&world, entity, &ring, None, start, dir).unwrap(),
        );
        assert!(
            close(at_rest.hit.distance_m, hull.hit.distance_m, 1e-9)
                && near3(at_rest.hit.normal, hull.hit.normal),
            "{at_rest:?} vs {hull:?}"
        );
    }

    fn near3(a: [f64; 3], b: [f64; 3]) -> bool {
        a.iter().zip(b.iter()).all(|(x, y)| close(*x, *y, 1e-9))
    }

    #[test]
    fn cards_fit_a_damage_or_it_is_made_whole_again() {
        let cards = vec![ZoneCard::of(
            &VehicleZone::boxed("a", [0.0; 3], [1.0; 3]),
            None,
        )];
        let damage = VehicleDamage::of(&cards);
        assert!(damage.fits(&cards));
        assert!(!damage.fits(&[]));
        let other = vec![ZoneCard::of(
            &VehicleZone::boxed("b", [0.0; 3], [1.0; 3]).with_part("fuel"),
            None,
        )];
        // (A fuel zone without a capacity is no tank: the card says so, and the damage still
        // fits by its count and its tanks.)
        assert!(damage.fits(&other));
    }

    /// A wheel with a tyre at `pressure` kilopascals (the default when `None`).
    fn tyred(pressure: Option<f64>) -> Wheel {
        Wheel {
            wheel_mass_kg: Some(35.0),
            tyre_pressure_kpa: pressure,
            ..Wheel::at([0.8, 0.0, -1.3])
        }
    }

    #[test]
    fn a_hurt_engine_gives_the_torque_its_curve_says_and_the_weakest_engine_zone_sets_it() {
        let mut curved = VehicleZone::boxed("engine", [0.0; 3], [1.0; 3]).with_part("engine");
        curved.health = 800.0;
        curved.torque_at_health = Some(TorqueAtHealth(vec![[0.5, 0.6], [0.0, 0.0]]));
        let plain = VehicleZone::boxed("turbo", [0.0; 3], [1.0; 3]).with_part("engine");
        let cards = vec![ZoneCard::of(&curved, None), ZoneCard::of(&plain, None)];
        let mut damage = VehicleDamage::of(&cards);
        assert_eq!(damage.engine_power(&cards), 1.0, "whole: the whole torque");
        assert_eq!(damage.read(&cards)[0].torque, Some(1.0));
        assert_eq!(
            damage.read(&cards)[1].torque,
            None,
            "no curve, no share to read"
        );
        // 480 of 800: between half the health and whole, 68 %.
        assert_eq!(damage.hurt(0, 320.0), Some((800.0, 480.0)));
        assert!(close(damage.engine_power(&cards), 0.68, 1e-12));
        assert!(close(
            damage.read(&cards)[0].torque.unwrap_or(0.0),
            0.68,
            1e-12
        ));
        // The other engine zone, without a curve, keeps the whole torque until it has none.
        assert_eq!(damage.hurt(1, 50.0), Some((100.0, 50.0)));
        assert!(close(damage.engine_power(&cards), 0.68, 1e-12));
        // Below half: linear from 60 % at half to none just above no health.
        assert_eq!(damage.hurt(0, 170.0), Some((480.0, 310.0)));
        assert!(close(damage.engine_power(&cards), 0.465, 1e-12));
        // A second curve, weaker at its health: the least of them is the engine's.
        let mut weak = VehicleZone::boxed("injector", [0.0; 3], [1.0; 3]).with_part("engine");
        weak.torque_at_health = Some(TorqueAtHealth(vec![[0.5, 0.2]]));
        let mut with_weak = cards.clone();
        with_weak.push(ZoneCard::of(&weak, None));
        let mut damage = VehicleDamage::of(&with_weak);
        assert_eq!(damage.hurt(2, 60.0), Some((100.0, 40.0)));
        assert_eq!(damage.hurt(0, 320.0), Some((800.0, 480.0)));
        assert!(close(damage.engine_power(&with_weak), 0.2, 1e-12));
        assert_eq!(damage.hurt(2, 20.0), Some((40.0, 20.0)));
        assert!(
            close(damage.engine_power(&with_weak), 0.2, 1e-12),
            "below the first point of its curve: what it gives there"
        );
        damage.repair(&with_weak, Some(2));
        assert!(close(damage.engine_power(&with_weak), 0.68, 1e-12));
        // A zone at no health is disabled whatever its curve says just above it.
        assert_eq!(damage.hurt(0, 480.0), Some((480.0, 0.0)));
        assert_eq!(damage.engine_power(&with_weak), 0.0);
        assert!(!damage.engine_runs(&with_weak));
        // A kept world starts where the run left it: the health the document has.
        let mut kept = curved.clone();
        kept.health_now = Some(310.0);
        let kept = vec![ZoneCard::of(&kept, None), ZoneCard::of(&plain, None)];
        let damage = VehicleDamage::of(&kept);
        assert_eq!(damage.health(0), Some(310.0));
        assert!(close(damage.engine_power(&kept), 0.465, 1e-12));
        assert!(!damage.is_whole(&kept));
        // The health of a zone whose card is not a number's: nothing, never a number that is
        // not one.
        let mut odd = curved;
        odd.health = 0.0;
        let odd = vec![ZoneCard::of(&odd, None)];
        let mut damage = VehicleDamage::of(&odd);
        assert_eq!(damage.health(0), Some(0.0));
        assert_eq!(damage.engine_power(&odd), 0.0);
        damage.health[0] = f64::NAN;
        assert!(close(damage.engine_power(&odd), 0.0, 0.0));
    }

    #[test]
    fn a_punctured_tyre_loses_its_air_at_its_rate_and_is_flat_with_none_left() {
        let mut zone = VehicleZone::of_wheel("front_left", 0);
        zone.health = 1000.0;
        zone.leak_kpa_per_s = Some(20.0);
        let cards = vec![ZoneCard::of(&zone, Some(&tyred(Some(220.0))))];
        assert_eq!(
            cards[0].puncture.map(|p| p.below),
            Some(1.0),
            "any loss of health"
        );
        let mut damage = VehicleDamage::of(&cards);
        assert_eq!(damage.pressure_kpa(0), Some(220.0));
        assert!(!damage.flat(&cards, 0));
        assert!(damage.is_whole(&cards));
        assert!(!damage.step(&cards, 1.0), "whole: nothing leaks");
        assert_eq!(damage.hurt(0, 500.0), Some((1000.0, 500.0)));
        assert!(!damage.flat(&cards, 0), "hurt, with its air in: it rolls");
        assert!(!damage.is_whole(&cards));
        // A second: 20 kilopascals gone.
        assert!(damage.step(&cards, crate::DT));
        for _ in 0..59 {
            damage.step(&cards, crate::DT);
        }
        assert!(
            close(damage.pressure_kpa(0).unwrap_or(0.0), 200.0, 1e-9),
            "{}",
            damage.pressure_kpa(0).unwrap_or(0.0)
        );
        let read = &damage.read(&cards)[0];
        assert_eq!(
            read.tyre_pressure_kpa,
            Some(damage.pressure_kpa(0).unwrap())
        );
        assert!(!read.flat);
        // Ten more seconds: no air, and nothing more comes out; flat while its zone has
        // health.
        for _ in 0..600 {
            damage.step(&cards, crate::DT);
        }
        assert_eq!(damage.pressure_kpa(0), Some(0.0));
        assert!(close(damage.pressure_kpa(0).unwrap(), 0.0, 0.0));
        assert!(
            !damage.step(&cards, 1.0),
            "an empty tyre loses nothing more"
        );
        assert!(damage.flat(&cards, 0), "no air: flat");
        assert_eq!(damage.health(0), Some(500.0));
        assert!(damage.read(&cards)[0].flat);
        assert!(damage.engine_runs(&cards), "a flat tyre stops no engine");
        // Mended: whole, at its wheel's pressure.
        assert_eq!(damage.repair(&cards, Some(0)), vec![0]);
        assert_eq!(damage.pressure_kpa(0), Some(220.0));
        assert!(!damage.flat(&cards, 0));
        assert!(damage.is_whole(&cards));

        // A threshold: below 80 % of its health it leaks, not above.
        let mut picky = zone.clone();
        picky.puncture_below = Some(0.8);
        let cards = vec![ZoneCard::of(&picky, Some(&tyred(Some(220.0))))];
        let mut damage = VehicleDamage::of(&cards);
        assert_eq!(damage.hurt(0, 100.0), Some((1000.0, 900.0)));
        assert!(
            !damage.step(&cards, 1.0),
            "90 % of its health: above 80 %, it holds"
        );
        assert_eq!(damage.hurt(0, 110.0), Some((900.0, 790.0)));
        assert!(damage.step(&cards, 1.0));
        assert!(close(damage.pressure_kpa(0).unwrap_or(0.0), 200.0, 1e-9));
        assert!(!damage.flat(&cards, 0));
        // What a kept run left is where it starts, and a whole zone there is not whole.
        let mut kept = zone.clone();
        kept.tyre_pressure_kpa = Some(150.0);
        let cards = vec![ZoneCard::of(&kept, Some(&tyred(None)))];
        let mut damage = VehicleDamage::of(&cards);
        assert_eq!(damage.pressure_kpa(0), Some(150.0));
        assert!(!damage.is_whole(&cards), "150 of the default 220");
        assert!(
            !damage.step(&cards, 1.0),
            "whole in health: it holds what it has"
        );
        // A tyre that cannot puncture never runs out of air, whatever its wheel's pressure.
        let mut bare = VehicleZone::of_wheel("front_right", 1);
        bare.health = 1000.0;
        let cards = vec![ZoneCard::of(&bare, Some(&tyred(Some(0.0))))];
        let mut damage = VehicleDamage::of(&cards);
        assert_eq!(damage.pressure_kpa(1), None);
        assert_eq!(damage.hurt(0, 500.0), Some((1000.0, 500.0)));
        assert!(!damage.flat(&cards, 1));
        assert!(!damage.step(&cards, 1.0));
        assert!(
            !damage.is_whole(&cards),
            "hurt, though its air is no state of the run"
        );
    }

    #[test]
    fn the_hash_and_the_document_say_the_wear_and_nothing_of_a_world_without_it() {
        // A world without curves and punctures hashes as before: the health, the tanks' litres
        // and the litres gone, nothing more.
        let mut tank = VehicleZone::boxed("tank", [0.0; 3], [1.0; 3]).with_part("fuel");
        tank.capacity_l = Some(10.0);
        tank.leak_l_per_s = Some(1.0);
        let plain = vec![
            ZoneCard::of(
                &VehicleZone::boxed("engine", [0.0; 3], [1.0; 3]).with_part("engine"),
                None,
            ),
            ZoneCard::of(&tank, None),
        ];
        let mut damage = VehicleDamage::of(&plain);
        damage.hurt(0, 40.0);
        damage.hurt(1, 100.0);
        damage.step(&plain, 1.0);
        let mut hasher = StateHasher::new();
        damage.write(&mut hasher);
        let mut by_hand = StateHasher::new();
        for value in [60.0, 0.0, 9.0, 0.0, 1.0] {
            by_hand.write_f64(value);
        }
        assert_eq!(hasher.finish(), by_hand.finish());
        // A punctured tyre's pressure goes into the hash after them.
        let mut leaking = VehicleZone::of_wheel("front_left", 0);
        leaking.health = 100.0;
        leaking.leak_kpa_per_s = Some(20.0);
        let mut worn = plain.clone();
        worn.insert(0, ZoneCard::of(&leaking, Some(&tyred(Some(220.0)))));
        let mut damage = VehicleDamage::of(&worn);
        assert!(damage.is_whole(&worn), "whole with everything it can lose");
        assert_eq!(damage.hurt(0, 50.0), Some((100.0, 50.0)));
        damage.step(&worn, 1.0);
        // The zones' health, then the tanks' litres, the litres gone and the tyres' pressure.
        let mut hasher = StateHasher::new();
        damage.write(&mut hasher);
        let mut by_hand = StateHasher::new();
        for value in [50.0, 100.0, 100.0, 10.0, 0.0, 0.0, 0.0, 200.0] {
            by_hand.write_f64(value);
        }
        assert_eq!(hasher.finish(), by_hand.finish());

        // The document: what the run leaves, each the number the simulation kept, and nothing
        // where the zone is whole.
        let mut zones = vec![
            VehicleZone::of_wheel("front_left", 0),
            VehicleZone::boxed("engine", [0.0; 3], [1.0; 3]).with_part("engine"),
            {
                let mut tank = VehicleZone::boxed("tank", [0.0; 3], [1.0; 3]).with_part("fuel");
                tank.capacity_l = Some(10.0);
                tank.leak_l_per_s = Some(2.0);
                tank
            },
        ];
        zones[0].health = 100.0;
        zones[0].leak_kpa_per_s = Some(20.0);
        zones[0].health_now = Some(90.0);
        zones[0].tyre_pressure_kpa = Some(100.0);
        zones[2].fuel_l = Some(4.0);
        let cards: Vec<ZoneCard> = zones
            .iter()
            .map(|zone| ZoneCard::of(zone, Some(&tyred(None))))
            .collect();
        let mut damage = VehicleDamage::of(&cards);
        assert_eq!(damage.health(0), Some(90.0));
        assert_eq!(damage.pressure_kpa(0), Some(100.0));
        assert_eq!(damage.read(&cards)[2].fuel_l, Some(4.0));
        assert_eq!(damage.read(&cards)[2].leaked_l, Some(6.0));
        // Half a second: the tyre from 100 kPa at 20 a second, the tank at no health at 2 L.
        assert_eq!(damage.hurt(2, 100.0), Some((100.0, 0.0)));
        for _ in 0..30 {
            damage.step(&cards, crate::DT);
        }
        damage.document(&cards, &mut zones);
        assert_eq!(zones[0].health_now, Some(90.0));
        assert!((zones[0].tyre_pressure_kpa.unwrap_or(0.0) - 90.0).abs() < 1e-9);
        assert_eq!(zones[1].health_now, None, "whole: nothing written");
        assert_eq!(zones[2].health_now, Some(0.0));
        assert!((zones[2].fuel_l.unwrap_or(0.0) - 3.0).abs() < 1e-9);
        // Whole again, the fields go, whatever the document said before.
        damage.repair(&cards, None);
        assert!(damage.is_whole(&cards));
        damage.document(&cards, &mut zones);
        assert!(
            zones.iter().all(|zone| zone.health_now.is_none()
                && zone.fuel_l.is_none()
                && zone.tyre_pressure_kpa.is_none()),
            "{zones:?}"
        );
        assert!(
            zones[0].leak_kpa_per_s.is_some(),
            "the data of the zone stays"
        );
    }

    #[test]
    fn a_set_that_says_else_of_a_zone_is_heard_and_the_rest_is_the_run_s() {
        let mut engine = VehicleZone::boxed("engine", [0.0; 3], [1.0; 3]).with_part("engine");
        engine.health = 800.0;
        let mut tyre = VehicleZone::of_wheel("front_left", 0);
        tyre.health = 1000.0;
        tyre.leak_kpa_per_s = Some(20.0);
        let before = vec![
            ZoneCard::of(&engine, None),
            ZoneCard::of(&tyre, Some(&tyred(Some(220.0)))),
        ];
        let mut damage = VehicleDamage::of(&before);
        assert_eq!(damage.hurt(0, 300.0), Some((800.0, 500.0)));
        assert_eq!(damage.hurt(1, 500.0), Some((1000.0, 500.0)));
        damage.step(&before, 1.0);
        // The same zones again (another field of the vehicle set): the run's stays.
        let mut same = engine.clone();
        same.health_now = Some(800.0);
        let now = vec![
            ZoneCard::of(&same, None),
            ZoneCard::of(&tyre, Some(&tyred(None))),
        ];
        damage.reseed(&before, &now);
        assert_eq!(damage.health(0), Some(500.0));
        assert_eq!(damage.pressure_kpa(1), Some(200.0));
        // The document says the engine has 200 left, the tyre starts at 300 and the wheel's
        // own pressure is another: heard.
        let mut said = engine.clone();
        said.health_now = Some(200.0);
        let mut pumped = tyre.clone();
        pumped.tyre_pressure_kpa = Some(300.0);
        let now = vec![
            ZoneCard::of(&said, None),
            ZoneCard::of(&pumped, Some(&tyred(Some(250.0)))),
        ];
        damage.reseed(&before, &now);
        assert_eq!(damage.health(0), Some(200.0));
        assert_eq!(damage.pressure_kpa(1), Some(300.0));
        assert_eq!(damage.read(&now)[1].tyre_pressure_kpa, Some(300.0));
        // Without the kept pressure, the wheel's own is where it starts.
        let now = vec![
            ZoneCard::of(&said, None),
            ZoneCard::of(&tyre, Some(&tyred(Some(250.0)))),
        ];
        damage.reseed(&before, &now);
        assert_eq!(damage.pressure_kpa(1), Some(250.0));
        // A shorter list changes nothing of what remains by index beyond its end.
        damage.reseed(&now, &now[..1]);
        assert_eq!(damage.health(0), Some(200.0));
        assert_eq!(damage.pressure_kpa(1), Some(250.0));
    }

    /// A truck at the origin, unturned, whose cab (17 mm, a crew) has a windscreen of 17 mm
    /// sunk `sunk` metres into its front wall: the world and the truck. The cab is 2 m wide,
    /// 0.9 m high and 2 m long, its front wall at z = -1.1; the glass is 1 m by 0.4 m, its
    /// middle 0.7 m up. Both last every round of the sweep.
    fn with_pane(sunk: f64) -> (World, EntityId) {
        let zone = |value: serde_json::Value| serde_json::from_value::<VehicleZone>(value).unwrap();
        let cab = zone(serde_json::json!({
            "name": "cab",
            "box": {"at": [0.0, 0.55, -0.1], "size": [2.0, 0.9, 2.0]},
            "part": "crew", "armour_mm": 17.0, "health": 1.0e6
        }));
        let pane = zone(serde_json::json!({
            "name": "windscreen",
            "box": {"at": [0.0, 0.7, -1.1 + sunk + 0.017 / 2.0], "size": [1.0, 0.4, 0.017]},
            "armour_mm": 17.0, "health": 1.0e6, "opens": "cab"
        }));
        let mut world = World::new("pane", 13);
        let id = world
            .add_entity(EntityDraft {
                name: "Truck".into(),
                position: [0.0; 3],
                components: vec![
                    Component::Shape(gamecraft_world::Shape::default()),
                    Component::Body(gamecraft_world::Body::default()),
                    Component::Vehicle(Vehicle {
                        wheels: vec![Wheel::at([0.8, 0.0, -1.3])],
                        zones: vec![cab, pane],
                        ..Vehicle::default()
                    }),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        (world, id)
    }

    /// The cab and the glass, by hand: where each begins and ends on each axis.
    type Box3 = [[f64; 3]; 2];
    const CAB: Box3 = [[-1.0, 0.1, -1.1], [1.0, 1.0, 0.9]];

    fn glass(sunk: f64) -> Box3 {
        [[-0.5, 0.5, -1.1 + sunk], [0.5, 0.9, -1.1 + sunk + 0.017]]
    }

    /// Where the ray from `o` along the unit `d` enters a box and where it leaves it, by its
    /// three slabs: the parameter and the axis of the face it enters by (`None` from inside),
    /// and the parameter it leaves at.
    type Slabs = (Option<(f64, usize)>, f64);

    /// As [`Slabs`], `None` when the ray misses the box.
    fn slabs(o: [f64; 3], d: [f64; 3], b: Box3) -> Option<Slabs> {
        let mut into = f64::NEG_INFINITY;
        let mut out_of = f64::INFINITY;
        let mut face = None;
        for a in 0..3 {
            if d[a] == 0.0 {
                if o[a] < b[0][a] || o[a] > b[1][a] {
                    return None;
                }
                continue;
            }
            let (first, last) = if d[a] > 0.0 {
                ((b[0][a] - o[a]) / d[a], (b[1][a] - o[a]) / d[a])
            } else {
                ((b[1][a] - o[a]) / d[a], (b[0][a] - o[a]) / d[a])
            };
            if first > into {
                into = first;
                face = Some(a);
            }
            out_of = out_of.min(last);
        }
        (into <= out_of && out_of >= 0.0)
            .then(|| ((into > 0.0).then_some((into, face.unwrap_or(0))), out_of))
    }

    /// A crossing too near the edge of the glass to say which side of it a round turned by
    /// the armour it pays would take.
    const EDGE_M: f64 = 0.004;

    /// How far `p` is from the nearer end of the box on each axis but `skip`.
    fn from_edge(p: [f64; 3], skip: usize, b: Box3) -> f64 {
        (0..3)
            .filter(|a| *a != skip)
            .map(|a| (p[a] - b[0][a]).abs().min((p[a] - b[1][a]).abs()))
            .fold(f64::INFINITY, f64::min)
    }

    /// What a round meets, by hand: each zone it comes into, as (zone, outcome, whether it
    /// paid), in the order of its way, and whether its flight ends in the truck.
    type ByHand = (Vec<(&'static str, &'static str, bool)>, bool);

    /// What a round with a card of `card_mm` meets from `o` along the unit `d`, by hand, and
    /// whether its flight ends in the truck. The cab's front wall is not paid where the round
    /// crosses it within the glass's footprint (the glass within [`OPENING_IN_WALL_M`] of
    /// the wall's plane) and its own line meets the glass within the wall, no further along
    /// its path than the slant makes of [`OPENING_IN_WALL_M`]; a glass flush with the wall is
    /// met first. `Err` where the ray comes too near the glass's edge to say.
    fn by_hand(o: [f64; 3], d: [f64; 3], sunk: f64, card_mm: f64) -> Result<ByHand, &'static str> {
        let glass = glass(sunk);
        let at = |t: f64| [o[0] + d[0] * t, o[1] + d[1] * t, o[2] + d[2] * t];
        let cab = slabs(o, d, CAB);
        let pane = slabs(o, d, glass);
        if let Some((Some((t, a)), _)) = pane
            && from_edge(at(t), a, glass) < EDGE_M
        {
            return Err("into the glass too near its edge");
        }
        if pane.is_none() {
            let grown: Box3 = [
                [
                    glass[0][0] - EDGE_M,
                    glass[0][1] - EDGE_M,
                    glass[0][2] - EDGE_M,
                ],
                [
                    glass[1][0] + EDGE_M,
                    glass[1][1] + EDGE_M,
                    glass[1][2] + EDGE_M,
                ],
            ];
            if slabs(o, d, grown).is_some() {
                return Err("grazes the glass");
            }
        }
        if let Some((Some((t, 2)), _)) = cab
            && from_edge(at(t), 2, glass) < EDGE_M
        {
            return Err("crosses the wall too near the glass");
        }
        // The armour along the way through the face it enters.
        let armour = |a: usize| {
            let cos = d[a].abs();
            if cos >= COS_MIN {
                17.0 / cos
            } else {
                f64::INFINITY
            }
        };
        let mut way: Vec<(f64, bool)> = Vec::new();
        if let Some((Some((t, _)), _)) = cab {
            way.push((t + 1e-9, true));
        }
        if let Some((Some((t, _)), _)) = pane {
            way.push((t, false));
        }
        way.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut met = Vec::new();
        for (t, is_cab) in way {
            let (name, a) = if is_cab {
                ("cab", cab.and_then(|(e, _)| e).map(|(_, a)| a).unwrap_or(0))
            } else {
                (
                    "windscreen",
                    pane.and_then(|(e, _)| e).map(|(_, a)| a).unwrap_or(0),
                )
            };
            let p = at(t);
            // A hole where the round crosses the front wall within the glass's footprint and
            // its own line meets the glass within the wall: within what the slant makes of
            // OPENING_IN_WALL_M along its path, forward or back from the face. A round that
            // crosses within the footprint and misses the glass pays the wall.
            let reach = OPENING_IN_WALL_M / d[2].abs().max(COS_MIN);
            let hole = is_cab
                && a == 2
                && p[0] >= glass[0][0]
                && p[0] <= glass[1][0]
                && p[1] >= glass[0][1]
                && p[1] <= glass[1][1]
                && glass[0][2] <= CAB[0][2] + OPENING_IN_WALL_M
                && glass[1][2] >= CAB[0][2] - OPENING_IN_WALL_M
                && pane.is_some_and(|(enter, leave)| {
                    let t_glass = enter.map_or(leave, |(t, _)| t);
                    (t_glass - t).abs() <= reach
                });
            // A hole never bounces; a wall bounces when the angle between its path and the
            // face is below the zone's default `ricochet_deg` (the zones say nothing else).
            let angle_deg = d[a].abs().pasin().to_degrees();
            if hole {
                met.push((name, "Through", false));
            } else if angle_deg < 20.0 {
                met.push((name, "Ricochet", false));
            } else if card_mm >= armour(a) {
                met.push((name, "Through", true));
            } else {
                met.push((name, "Stops", false));
                return Ok((met, true));
            }
        }
        Ok((met, false))
    }

    /// A seeded ray from a metre before the cab's front wall into it, or from inside the cab
    /// out through it: where it starts and how it goes, slanted up to 35 degrees and pitched
    /// up to 5.
    fn seeded_ray(rng: &mut gamecraft_math::Rng) -> ([f64; 3], [f64; 3]) {
        let (slant, pitch) = (rng.range(-35.0, 35.0), rng.range(-5.0, 5.0));
        let (s, c) = gamecraft_math::deg_to_rad(slant).psin_cos();
        let (sp, cp) = gamecraft_math::deg_to_rad(pitch).psin_cos();
        let from_inside = rng.below(2) == 0;
        let d = [s * cp, sp, if from_inside { -c * cp } else { c * cp }];
        let o = if from_inside {
            [
                rng.range(-0.95, 0.95),
                rng.range(0.15, 0.95),
                rng.range(-0.3, 0.85),
            ]
        } else {
            let target = [rng.range(-0.9, 0.9), rng.range(0.3, 0.95)];
            [target[0] - d[0], target[1] - d[1], CAB[0][2] - d[2]]
        };
        (o, d)
    }

    /// A round of `card_mm` at `speed` m/s, 40 g, as the walk meets it.
    fn round_of(card_mm: f64, ref_mps: f64, speed: f64) -> Projectile {
        Projectile {
            id: 1,
            shooter: EntityId(7),
            number: 0,
            position: [0.0; 3],
            velocity: [0.0, 0.0, speed],
            age_s: 0.0,
            mass_kg: 0.040,
            ballistic_coefficient: 500.0,
            damage_per_joule: 0.1,
            max_flight_s: 10.0,
            diameter_mm: Some(12.7),
            penetrator: 1.9,
            tissue_depth_m: None,
            tissue_left_m: None,
            fragmentation: None,
            fragmented: false,
            turns: 0,
            round: None,
            muzzle: [0.0; 3],
            tracer: None,
            penetration: (card_mm > 0.0).then_some(Penetration {
                mm: card_mm,
                ref_mps,
            }),
            burst: None,
            within: None,
            bursts: None,
        }
    }

    #[test]
    fn over_a_sweep_of_seeded_rays_the_walk_pays_the_glass_once_and_the_wall_where_it_is_whole() {
        use crate::index::SpatialIndex;
        use crate::vegetation::PlantSpecies;
        use gamecraft_math::Rng;
        let mut rng = Rng::new(2026_1227);
        let (mut checked, mut too_close) = (0usize, 0usize);
        let mut free = 0usize;
        let mut wrong = Vec::new();
        let index = SpatialIndex::new();
        let no_bodies: BTreeMap<EntityId, crate::Body> = BTreeMap::new();
        let no_plants: BTreeMap<String, PlantSpecies> = BTreeMap::new();
        for sunk in [0.0, 0.01, 0.03] {
            let (world, id) = with_pane(sunk);
            let zoned = [id];
            let field = Field {
                world: &world,
                heights: None,
                index: &index,
                standing: None,
                characters: &[],
                bodies: &no_bodies,
                zoned: &zoned,
                mounts: &BTreeMap::new(),
                zone_health: None,
                plants: &no_plants,
                down: &[],
                solids: &crate::solid::Solids::default(),
            };
            for (card_mm, ref_mps, speed) in [(25.0, 800.0, 800.0), (10.0, 360.0, 360.0)] {
                for _ in 0..600 {
                    let (o, d) = seeded_ray(&mut rng);
                    let (expected, ends) = match by_hand(o, d, sunk, card_mm) {
                        Ok(found) => found,
                        Err(_) => {
                            too_close += 1;
                            continue;
                        }
                    };
                    // The walk, as `penetrate::segment` makes it: the nearest face, met,
                    // and on from where it left the round.
                    let mut p = round_of(card_mm, ref_mps, speed);
                    let (mut pos, mut dir, mut speed) = (o, d, speed);
                    let mut inside = Inside::new();
                    let mut events = Vec::new();
                    let mut zone_hits = Vec::new();
                    let mut ended = false;
                    for step in 0..16 {
                        let Some(face) = next(&field, pos, dir, 100.0, &mut inside, step == 0)
                        else {
                            break;
                        };
                        if !face.leaving {
                            inside.push((face.vehicle, face.zone));
                        }
                        match meet(
                            &field,
                            &mut p,
                            face,
                            pos,
                            dir,
                            speed,
                            &mut events,
                            &mut zone_hits,
                        ) {
                            ZoneMet::Ends(_) => {
                                ended = true;
                                break;
                            }
                            ZoneMet::GoesOn {
                                used,
                                point,
                                dir: on,
                                speed_mps: out,
                            } => {
                                pos = point;
                                dir = on;
                                speed = out;
                                let _ = used;
                            }
                        }
                    }
                    let got: Vec<(&str, &str, bool)> = events
                        .iter()
                        .filter_map(|event| match event {
                            EventKind::VehicleHit {
                                zone,
                                outcome,
                                damage,
                                ..
                            } => Some((
                                zone.as_str(),
                                match outcome {
                                    VehicleOutcome::Through => "Through",
                                    VehicleOutcome::Stops => "Stops",
                                    VehicleOutcome::Ricochet => "Ricochet",
                                },
                                *damage > 0.0,
                            )),
                            _ => None,
                        })
                        .collect();
                    checked += 1;
                    let case = format!(
                        "sunk {sunk}, card {card_mm}: from {o:?} along {d:?}: {got:?} against \
                         {expected:?}"
                    );
                    if got != expected || ended != ends {
                        wrong.push(case);
                        continue;
                    }
                    // Never two walls, never none: what the walk took off the zones is what
                    // it said it paid.
                    let taken: Vec<usize> = zone_hits.iter().map(|hit| hit.zone).collect();
                    let paid: Vec<bool> = got.iter().map(|(_, _, paid)| *paid).collect();
                    if taken.len() != paid.iter().filter(|paid| **paid).count() {
                        wrong.push(format!("{case}: took off {taken:?}"));
                    }
                    // A round that went in through the cab's wall as through a hole and went
                    // on, having paid nothing at all, is free armour: counted, and 0. A round
                    // that ended in the wall or in the glass paid by stopping there, with all it
                    // had, and a round from within pays nothing on its way out, as the cabin's
                    // rule is.
                    let into_cab = got
                        .iter()
                        .any(|(zone, outcome, _)| *zone == "cab" && *outcome == "Through");
                    if into_cab && !ended && !got.iter().any(|(_, _, paid)| *paid) {
                        free += 1;
                        wrong.push(format!("{case}: into the cab and paid nothing"));
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{} of {checked}: {wrong:#?}", wrong.len());
        assert!(
            checked > 3000,
            "{checked} rays checked, {too_close} too near an edge to say"
        );
        assert_eq!(free, 0, "a round into the cab paid nothing");
    }
}
