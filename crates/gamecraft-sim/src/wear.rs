//! Plates that wear (`docs/design/ballistics.md`, *Plates wear*): the damage of the plates a
//! character wears, as state of the simulation and not of the document (2026-12-03).
//!
//! A plate of a material that declares `wear` ([`gamecraft_world::Wear`]) keeps what its hits
//! cost it: how many it took, the energy it absorbed, and where on the body each landed with
//! how much effective thickness it took off there ([`Spot`], [`Worn`]). A round that meets the
//! plate again inside `radius_m` of an earlier hit meets what is left of the plate at that
//! point ([`Worn::left_at`]: the walk scales the plate's chord by the share of its thickness
//! left, so the rule of *Materials* applies to less material), and a plate that absorbed the
//! `fails_after_j` of its material fails: it is met no more and the round goes on to the zone
//! under it, or to a plate behind it. A plate whose material declares no `wear` keeps no
//! record, stops every round the same way and changes no hash: nothing here runs for it.
//!
//! Where a hit landed is said in the body's own frame ([`crate::zones::Frame`]): its height
//! along the body's axis as a share of its length (sole to crown), and its distance from the
//! axis in metres to the body's right and to its front. The body moves, turns, crouches and
//! lies down between two hits on one plate: in that frame the same spot of the plate is the
//! same place, whatever the posture, to the share the zone's band scales by.
//!
//! A game master damages or repairs a plate between two ticks: [`Sim::set_plate_wear`] takes
//! the same share of its thickness off everywhere and [`Sim::replace_plate`] puts a fresh one
//! in its place. Both are state of the simulation only: `sim.stop` with `keep` writes none of
//! it into the document, as it writes no limb.

use std::collections::BTreeMap;

use gamecraft_world::{Entity, EntityId, Plate, Plates, Wear};

use crate::zones::{Frame, Spot};
use crate::{Sim, stance::Posture};

/// Most damaged spots one plate keeps. A hit on a plate that has that many adds what it lost
/// to the nearest of them: the damage is kept whole, its place is the neighbour's.
pub const MAX_PLATE_SPOTS: usize = 32;

/// The damage of one plate: what its hits cost it.
#[derive(Clone, Debug, PartialEq)]
pub struct Worn {
    /// The plate as it was when the record began ([`Plates`] by its place). Another plate in
    /// its place (the component changed, a zone's plate swapped for one of another material)
    /// starts fresh: the record is dropped in [`Sim::sync_wear`].
    plate: Plate,
    /// The share of its thickness lost everywhere, 0 to 1: what a game master set with
    /// `plate.set_wear`. Nothing a round did is spread over the whole plate.
    pub uniform: f64,
    /// How many rounds it took energy from: stopped in it or gone through it, ricochets
    /// aside.
    pub hits: u32,
    /// The energy those rounds left in it, joules.
    pub absorbed_j: f64,
    /// It took the `fails_after_j` its material names, in all: it protects no more.
    pub failed: bool,
    /// Where its hits landed and what each took off there, in order.
    pub spots: Vec<Spot>,
}

impl Worn {
    /// A record for `plate` before anything was done to it.
    pub(crate) fn fresh(plate: &Plate) -> Worn {
        Worn {
            plate: plate.clone(),
            uniform: 0.0,
            hits: 0,
            absorbed_j: 0.0,
            failed: false,
            spots: Vec::new(),
        }
    }

    /// Whether the record is of `plate`, as the component lists it now.
    pub(crate) fn is_current(&self, plate: &Plate) -> bool {
        self.plate == *plate
    }

    /// Whether nothing was ever done to it: no record is kept of such a plate.
    pub(crate) fn is_fresh(&self) -> bool {
        self.uniform == 0.0
            && self.hits == 0
            && self.absorbed_j == 0.0
            && !self.failed
            && self.spots.is_empty()
    }

    /// The effective thickness, metres, the plate has lost at `here`: what was set everywhere,
    /// and what every spot within `radius_m` of it took off. The body is `length_m` long now,
    /// which is what a share along it is in metres.
    fn lost_at(&self, here: Spot, thickness_m: f64, length_m: f64, radius_m: f64) -> f64 {
        let mut lost = self.uniform * thickness_m;
        for spot in &self.spots {
            if here.within(*spot, radius_m, length_m) {
                lost += spot.lost_m;
            }
        }
        lost
    }

    /// The share of its thickness, 0 to 1, the plate has left at `here` (1 where it was never
    /// damaged). `length_m` is how long the body is, sole to crown.
    pub(crate) fn left_at(&self, here: Spot, plate: &Plate, rule: &Wear, length_m: f64) -> f64 {
        if !plate.thickness_m.is_finite() || plate.thickness_m <= 0.0 {
            return 1.0;
        }
        let lost = self.lost_at(here, plate.thickness_m, length_m, rule.radius_m);
        (1.0 - lost / plate.thickness_m).clamp(0.0, 1.0)
    }

    /// A round left `absorbed_j` in the plate at `spot`: the plate counts the hit and the
    /// energy, loses what the material says per joule there, and fails when it has taken the
    /// `fails_after_j` of `rule` in all. Whether it failed by this hit.
    pub(crate) fn take_hit(
        &mut self,
        rule: &Wear,
        absorbed_j: f64,
        spot: Spot,
        length_m: f64,
    ) -> bool {
        self.hits = self.hits.saturating_add(1);
        if absorbed_j.is_finite() && absorbed_j > 0.0 {
            self.absorbed_j += absorbed_j;
        }
        // What it loses there. A number that is not finite (a world built in code with a
        // hostile rate) takes nothing off: the plate keeps what it had.
        let lost_m = (absorbed_j * rule.loss_m_per_j).max(0.0);
        if lost_m.is_finite() && lost_m > 0.0 {
            let mut here = spot;
            here.lost_m = lost_m;
            if self.spots.len() < MAX_PLATE_SPOTS {
                self.spots.push(here);
            } else if let Some(nearest) = self.spots.iter_mut().min_by(|a, b| {
                a.distance_to(here, length_m)
                    .total_cmp(&b.distance_to(here, length_m))
            }) {
                nearest.lost_m += lost_m;
            }
        }
        if !self.failed
            && let Some(fails_after_j) = rule.fails_after_j
            && self.absorbed_j >= fails_after_j
        {
            self.failed = true;
            return true;
        }
        false
    }

    /// Its wear, 0 to 1: the greatest share of its thickness it has lost anywhere, read where
    /// its hits landed and where the game master set it. 0 for a plate nothing happened to,
    /// 1 for one that has nothing left at some spot. `length_m` is how long the body is; when
    /// it cannot be measured each spot counts for what it alone took off.
    pub(crate) fn wear(&self, plate: &Plate, rule: &Wear, length_m: Option<f64>) -> f64 {
        if !plate.thickness_m.is_finite() || plate.thickness_m <= 0.0 {
            return 1.0;
        }
        let worst = self
            .spots
            .iter()
            .fold(self.uniform * plate.thickness_m, |worst, spot| {
                let lost = match length_m {
                    Some(length) => self.lost_at(*spot, plate.thickness_m, length, rule.radius_m),
                    None => self.uniform * plate.thickness_m + spot.lost_m,
                };
                worst.max(lost)
            });
        (worst / plate.thickness_m).clamp(0.0, 1.0)
    }
}

/// The worn plates of one character, by the place each has in its `plates` component.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WornPlates {
    plates: BTreeMap<usize, Worn>,
}

impl WornPlates {
    /// The record of the plate at place `index`, if the character has one.
    pub(crate) fn get(&self, index: usize) -> Option<&Worn> {
        self.plates.get(&index)
    }

    /// The record of the plate at place `index`: the one there if it is of `plate`, else a
    /// fresh one in its place (another plate took `plate`'s place: that one starts fresh).
    pub(crate) fn entry(&mut self, index: usize, plate: &Plate) -> &mut Worn {
        use std::collections::btree_map::Entry;
        match self.plates.entry(index) {
            Entry::Occupied(e) if e.get().is_current(plate) => e.into_mut(),
            Entry::Occupied(mut e) => {
                e.insert(Worn::fresh(plate));
                e.into_mut()
            }
            Entry::Vacant(e) => e.insert(Worn::fresh(plate)),
        }
    }

    /// Whether nothing is kept.
    pub(crate) fn is_empty(&self) -> bool {
        self.plates.is_empty()
    }

    /// For the state hash and the listings: the records in the order of their places.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&usize, &Worn)> {
        self.plates.iter()
    }

    /// Drops every record that is not of the plate the component lists at its place now, or
    /// of a plate whose material does not wear, and every record nothing happened to.
    fn sync(&mut self, plates: &Plates, wears: impl Fn(&Plate) -> bool) {
        self.plates.retain(|index, worn| {
            plates
                .plates
                .get(*index)
                .is_some_and(|plate| worn.is_current(plate) && wears(plate))
        });
        self.prune();
    }

    /// Drops every record nothing happened to: nothing would be hashed of it, and it would
    /// be listed as a plate that was never touched.
    fn prune(&mut self) {
        self.plates.retain(|_, worn| !worn.is_fresh());
    }
}

/// A plate and its wear as [`Sim::worn_plates`] and [`Sim::worn_plate`] give it.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct WornPlate<'a> {
    /// Its place in the character's `plates` component.
    pub index: usize,
    /// The zone it covers.
    pub zone: &'a str,
    /// What it is made of.
    pub material: &'a str,
    /// How thick it is, metres.
    pub thickness_m: f64,
    /// The share of its thickness lost everywhere (a game master's doing).
    pub uniform: f64,
    /// The rounds it took.
    pub hits: u32,
    /// The energy they left in it, joules.
    pub absorbed_j: f64,
    /// Whether it failed and protects no more.
    pub failed: bool,
    /// Its wear, 0 to 1: the greatest share of its thickness lost anywhere.
    pub wear: f64,
    /// Where its hits landed, in order.
    pub spots: Vec<Spot>,
}

/// The sentences of the plate commands' refusals: each names the parameter at fault and the
/// nearest valid value.
pub mod refused {
    use gamecraft_world::EntityId;

    /// `entity` names no entity of the running world.
    pub fn no_entity(id: EntityId) -> String {
        format!("no entity has the id {}", id.0)
    }

    /// The entity is not a character wearing plates.
    pub fn no_plates(name: &str) -> String {
        format!("`{name}` wears no plate: it has no `plates` component")
    }

    /// No plate of the character covers the zone; the zones its plates do cover are listed.
    pub fn no_zone(name: &str, zone: &str, zones: &[String]) -> String {
        format!(
            "`zone` is `{zone}`: no plate of `{name}` covers it; its plates cover: {}",
            zones.join(", ")
        )
    }

    /// The ordinal is beyond the plates the character wears over the zone.
    pub fn no_plate(name: &str, zone: &str, nth: usize, count: usize) -> String {
        format!(
            "`plate` is {nth}: `{name}` wears {count} plate{} over `{zone}`; `plate` is 0 to {}",
            if count == 1 { "" } else { "s" },
            count.saturating_sub(1)
        )
    }

    /// The share is not 0 to 1.
    pub fn bad_wear(wear: f64) -> String {
        format!(
            "`wear` is {wear}; it must be from 0 to 1 (the share of the plate's thickness that \
             is lost everywhere)"
        )
    }

    /// The plate's material does not wear.
    pub fn does_not_wear(zone: &str, material: &str) -> String {
        format!(
            "the plate over `{zone}` is made of `{material}`, which declares no `wear`: it \
             stops every round the same way however often it is hit, and nothing can be set \
             on it; give the material a `wear` block to let it wear"
        )
    }
}

impl Sim {
    /// The worn plates of the character `id`, in the order of its `plates` component: those
    /// a round hit or a game master damaged, and only while their material declares `wear`
    /// (a plate whose material does not wear keeps no record, whatever hit it). Empty for
    /// anything else and for a character whose plates are all fresh.
    pub fn worn_plates(&self, id: EntityId) -> Vec<WornPlate<'_>> {
        let Some(plates) = self.world.entity(id).and_then(Entity::plates) else {
            return Vec::new();
        };
        let worn = self.wear.get(&id);
        plates
            .plates
            .iter()
            .enumerate()
            .filter_map(|(index, plate)| {
                let record = worn.and_then(|w| w.get(index))?;
                if !record.is_current(plate) || record.is_fresh() {
                    return None;
                }
                self.plate_view(id, index, plate, Some(record))
            })
            .collect()
    }

    /// The plate `nth` over the zone `zone` of the character `id` and its wear: a fresh one
    /// (nothing hit it, nothing was set) as all zeros. `None` when there is no such plate or
    /// its material does not wear.
    pub fn worn_plate(&self, id: EntityId, zone: &str, nth: usize) -> Option<WornPlate<'_>> {
        let (index, _) = self.plate_at(id, zone, nth).ok()?;
        let plate: &Plate = self
            .world
            .entity(id)
            .and_then(Entity::plates)
            .and_then(|plates| plates.plates.get(index))?;
        let record = self
            .wear
            .get(&id)
            .and_then(|w| w.get(index))
            .filter(|record| record.is_current(plate) && !record.is_fresh());
        self.plate_view(id, index, plate, record)
    }

    /// The view of the plate at place `index` with its `record` (`None`: fresh).
    fn plate_view<'a>(
        &'a self,
        id: EntityId,
        index: usize,
        plate: &'a Plate,
        record: Option<&Worn>,
    ) -> Option<WornPlate<'a>> {
        let rule = self.world.material(&plate.material)?.wear.as_ref()?;
        let fresh = Worn::fresh(plate);
        let record = record.unwrap_or(&fresh);
        Some(WornPlate {
            index,
            zone: plate.zone.as_str(),
            material: plate.material.as_str(),
            thickness_m: plate.thickness_m,
            uniform: record.uniform,
            hits: record.hits,
            absorbed_j: record.absorbed_j,
            failed: record.failed,
            wear: record.wear(plate, rule, self.body_length(id)),
            spots: record.spots.clone(),
        })
    }

    /// The length of the body of the character `id` as its posture puts it now, sole to
    /// crown; `None` when it cannot be measured (then a share along it is not in metres).
    pub(crate) fn body_length(&self, id: EntityId) -> Option<f64> {
        let entity = self.world.entity(id)?;
        let character = entity.character()?;
        let posture = self
            .bodies
            .get(&id)
            .map_or_else(Posture::default, |b| b.posture);
        Frame::of(entity.position, entity.rotation_y_deg, character, &posture).map(|f| f.length)
    }

    /// Brings the records of worn plates in line with the world: a character that is gone,
    /// a plate that another took the place of in its component, or whose material no longer
    /// wears, and a plate nothing happened to lose their record. Done once per tick and at
    /// every take-over, so the state hash and the walk read what is.
    pub(crate) fn sync_wear(&mut self) {
        if self.wear.is_empty() {
            return;
        }
        self.wear.retain(|id, worn| {
            let Some(plates) = self.world.entity(*id).and_then(Entity::plates) else {
                return false;
            };
            worn.sync(plates, |plate| {
                self.world
                    .material(&plate.material)
                    .and_then(|m| m.wear.as_ref())
                    .is_some()
            });
            !worn.is_empty()
        });
    }

    /// A game master damages or repairs the plate `nth` over the zone `zone` of the character
    /// `id` (0 for the first one the component lists over that zone): `wear`, 0 to 1, is the
    /// share of its thickness the plate has lost everywhere. What rounds did to it is
    /// forgotten: its hits, its energy and its spots go, so a plate set to 0 is fresh and one
    /// set to 0.5 has half its thickness left everywhere. Refused, naming the parameter: an
    /// entity there is not, one without plates, a zone no plate covers, an ordinal beyond the
    /// plates over the zone, a share outside 0 to 1, and a plate whose material does not wear.
    pub fn set_plate_wear(
        &mut self,
        id: EntityId,
        zone: &str,
        nth: usize,
        wear: f64,
    ) -> Result<(), String> {
        self.sync_wear();
        let (index, plate) = self.plate_at(id, zone, nth)?;
        if !(wear.is_finite() && (0.0..=1.0).contains(&wear)) {
            return Err(refused::bad_wear(wear));
        }
        if self
            .world
            .material(&plate.material)
            .and_then(|m| m.wear.as_ref())
            .is_none()
        {
            return Err(refused::does_not_wear(zone, &plate.material));
        }
        let worn = self.wear.entry(id).or_default().entry(index, &plate);
        worn.uniform = wear;
        worn.hits = 0;
        worn.absorbed_j = 0.0;
        worn.failed = false;
        worn.spots.clear();
        self.sync_wear();
        Ok(())
    }

    /// A game master puts a fresh plate where the plate `nth` over the zone `zone` of the
    /// character `id` was: nothing is kept of what the old one took, and the next round meets
    /// its whole thickness. A plate that is fresh already changes nothing. Refused as
    /// [`Sim::set_plate_wear`] refuses, the share aside.
    pub fn replace_plate(&mut self, id: EntityId, zone: &str, nth: usize) -> Result<(), String> {
        self.sync_wear();
        let (index, plate) = self.plate_at(id, zone, nth)?;
        let material = plate.material.clone();
        if self
            .world
            .material(&material)
            .and_then(|m| m.wear.as_ref())
            .is_none()
        {
            return Err(refused::does_not_wear(zone, &material));
        }
        if let Some(worn) = self.wear.get_mut(&id) {
            worn.plates.remove(&index);
            worn.prune();
            if worn.is_empty() {
                self.wear.remove(&id);
            }
        }
        Ok(())
    }

    /// The plate `nth` over the zone `zone` of the character `id`: its place in the component
    /// and the plate itself.
    fn plate_at(&self, id: EntityId, zone: &str, nth: usize) -> Result<(usize, Plate), String> {
        let entity = self
            .world
            .entity(id)
            .ok_or_else(|| refused::no_entity(id))?;
        let name = entity.name.as_str();
        let plates = entity.plates().ok_or_else(|| refused::no_plates(name))?;
        let mut over: Vec<(usize, &Plate)> = plates
            .plates
            .iter()
            .enumerate()
            .filter(|(_, p)| p.zone == zone)
            .collect();
        if over.is_empty() {
            let mut zones: Vec<String> = plates.plates.iter().map(|p| p.zone.clone()).collect();
            zones.sort();
            zones.dedup();
            return Err(refused::no_zone(name, zone, &zones));
        }
        let count = over.len();
        let (index, plate) = over
            .get_mut(nth)
            .map(|(i, p)| (*i, p.clone()))
            .ok_or_else(|| refused::no_plate(name, zone, nth, count))?;
        Ok((index, plate))
    }
}
