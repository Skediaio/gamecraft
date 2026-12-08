//! What a round does to a vehicle that has hit zones, and what a hurt zone does to the
//! vehicle while it is driven (`docs/design/physics.md`, *Vehicle damage*).
//!
//! - **Meeting a zone.** A vehicle with zones is not a wall to a round: its chassis is left out
//!   of what a round meets, and the round meets the zones instead: each the box, the wheel's
//!   cylinder or the named node of the entity's model the component describes, turned and
//!   placed as the entity is ([`next`]; a node is the box the host measured around it). A zone
//!   that is the cabin (`part: crew`) is hollow: a round that goes through its wall goes on
//!   inside it, where it meets the characters seated there as it meets any body, and leaves
//!   through a wall again, paying for it as for the first ([`meet`]). Where there is no zone the
//!   round passes: out of the far side or into whatever is behind.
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
//!
//! Every number here is finite or the round stops: a card that is not a number, a normal that is
//! not one or a speed that is not one give a round that does not go through. A round meets at
//! most [`crate::penetrate::MAX_SURFACES_PER_SUBSTEP`] faces in a substep, as it meets surfaces.

use gamecraft_math::{Orientation, Rng, StateHasher};
use gamecraft_world::limits::{ZONE_PART_CREW, ZONE_PART_ENGINE, ZONE_PART_FUEL};
use gamecraft_world::{Entity, EntityId, Penetration, VehicleZone, World};

use crate::combat::{Field, Projectile};
use crate::events::{EventKind, VehicleOutcome};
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
/// A difference in distance below this is the same place, metres: a round that starts on a
/// face is inside the zone.
pub const SAME_M: f64 = 1e-9;
/// The label of the stream that turns a round through armour (forked from the world seed).
pub const LABEL_ARMOUR: u64 = 0xA4D0_0004_A4D0_0004;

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
    /// How much fuel its tank holds, litres; `None` where it is no tank.
    pub capacity_l: Option<f64>,
    /// How fast its tank leaks at no health, litres per second.
    pub leak_l_per_s: f64,
    /// The wheel it is the tyre of, by its place in the vehicle's wheels; `None` for a box.
    pub wheel: Option<usize>,
}

impl ZoneCard {
    /// The card of the zone `zone` of the component.
    pub fn of(zone: &VehicleZone) -> ZoneCard {
        ZoneCard {
            name: zone.name.clone(),
            hollow: zone.is_part(ZONE_PART_CREW),
            part: zone.part.clone(),
            health: zone.health,
            capacity_l: if zone.is_part(ZONE_PART_FUEL) {
                zone.capacity_l
            } else {
                None
            },
            leak_l_per_s: if zone.is_part(ZONE_PART_FUEL) {
                zone.leak_l_per_s_or_default()
            } else {
                0.0
            },
            wheel: zone.wheel,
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
}

/// What a vehicle with zones keeps from tick to tick: each zone's health and each tank's fuel.
#[derive(Clone, Debug, PartialEq)]
pub struct VehicleDamage {
    /// Each zone's health, by its place.
    health: Vec<f64>,
    /// Each tank's litres left; `None` where the zone is no tank.
    fuel_l: Vec<Option<f64>>,
    /// How many litres each tank has lost, leaks and use alike.
    leaked_l: Vec<f64>,
}

/// A zone as `sim.state` and `vehicle.inspect` read it.
#[derive(Clone, Debug, PartialEq)]
pub struct ZoneRead {
    /// Its name.
    pub name: String,
    /// What it is for: `wheel` for a wheel's tyre, else its `part` (`None` for nothing).
    pub part: Option<String>,
    /// Whether a round that goes through it goes on into it (the cabin).
    pub hollow: bool,
    /// The wheel it is the tyre of, by its place in the vehicle's wheels; `None` for a box.
    pub wheel: Option<usize>,
    /// Its health now, and whole.
    pub health: f64,
    pub health_max: f64,
    /// Its litres left, where it is a tank.
    pub fuel_l: Option<f64>,
    /// How many litres it has lost, where it is a tank.
    pub leaked_l: Option<f64>,
}

impl VehicleDamage {
    /// The zones of `cards` whole and the tanks full.
    pub fn of(cards: &[ZoneCard]) -> VehicleDamage {
        VehicleDamage {
            health: cards.iter().map(|card| card.health).collect(),
            fuel_l: cards.iter().map(|card| card.capacity_l).collect(),
            leaked_l: vec![0.0; cards.len()],
        }
    }

    /// Whether it is the damage of these cards: as many zones, named the same in the same
    /// order, so a zone list changed in between makes it whole again.
    pub fn fits(&self, cards: &[ZoneCard]) -> bool {
        self.health.len() == cards.len()
            && self
                .fuel_l
                .iter()
                .zip(cards)
                .all(|(fuel, card)| fuel.is_some() == card.capacity_l.is_some())
    }

    /// A zone's health; `None` where there is no such zone.
    pub fn health(&self, zone: usize) -> Option<f64> {
        self.health.get(zone).copied()
    }

    /// Whether the zone `zone` is disabled: at no health (`false` where there is no such zone).
    pub fn disabled(&self, zone: usize) -> bool {
        self.health.get(zone).is_some_and(|health| *health <= 0.0)
    }

    /// Whether the wheel `wheel` has a flat tyre: a zone of that wheel at no health.
    pub fn flat(&self, cards: &[ZoneCard], wheel: usize) -> bool {
        cards
            .iter()
            .enumerate()
            .any(|(index, card)| card.wheel == Some(wheel) && self.disabled(index))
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

    /// What the tick `dt` seconds long takes off the tanks that leak: whether anything changed.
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
        changed
    }

    /// Mends the zone `zone`, or every zone when `None`: the places it mended, in order.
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
            mended.push(index);
        }
        mended
    }

    /// Every zone as it is read.
    pub fn read(&self, cards: &[ZoneCard]) -> Vec<ZoneRead> {
        cards
            .iter()
            .enumerate()
            .map(|(index, card)| ZoneRead {
                name: card.name.clone(),
                part: card
                    .wheel
                    .map_or_else(|| card.part.clone(), |_| Some("wheel".to_owned())),
                hollow: card.hollow,
                wheel: card.wheel,
                health: self.health.get(index).copied().unwrap_or(0.0),
                health_max: card.health,
                fuel_l: self.fuel_l.get(index).copied().flatten(),
                leaked_l: card
                    .capacity_l
                    .map(|_| self.leaked_l.get(index).copied().unwrap_or(0.0)),
            })
            .collect()
    }

    /// Writes what it keeps into the state's hash: every zone's health, every tank's litres
    /// left and every tank's litres gone.
    pub fn write(&self, hasher: &mut StateHasher) {
        for value in self
            .health
            .iter()
            .chain(self.fuel_l.iter().flatten())
            .chain(self.leaked_l.iter())
        {
            hasher.write_f64(*value);
        }
    }

    /// Whether anything is not as it was whole: a zone hurt, a tank not full.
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
}

/// The cut of a zone of `entity` by the ray from `origin` along the unit `dir`. A zone that is
/// a named node of the entity's model is the box the host measured around that node, placed
/// as the model is; `None` where the entity has no model, the asset was not measured or has
/// no such node (`engine`, or `engine_collider` where it follows the convention).
fn cut_of(
    world: &World,
    entity: &Entity,
    zone: &VehicleZone,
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
    let centre = to_world([
        boxed.at[0] * scale.x,
        boxed.at[1] * scale.y,
        boxed.at[2] * scale.z,
    ]);
    let half = [
        boxed.size[0] * scale.x * 0.5,
        boxed.size[1] * scale.y * 0.5,
        boxed.size[2] * scale.z * 0.5,
    ];
    ray::cut_box_oriented(origin, dir, centre, half, orientation)
}

/// The nearest face of a zone of a vehicle with zones ([`Field::zoned`]) the ray from `pos`
/// along the unit `dir` meets within `remaining` metres: the face it enters a zone through, or
/// the face it leaves a hollow zone through when it is inside one. Where two are as far, the
/// vehicle with the lower id and then the lower zone. `None` where no zone is met that near.
pub(crate) fn next<'a>(
    field: &Field<'a>,
    pos: [f64; 3],
    dir: [f64; 3],
    remaining: f64,
) -> Option<Face<'a>> {
    let mut best: Option<Face<'a>> = None;
    for &id in field.zoned {
        let Some(entity) = field.world.entity(id) else {
            continue;
        };
        let Some(vehicle) = entity.vehicle() else {
            continue;
        };
        for (index, zone) in vehicle.zones.iter().enumerate() {
            let Some(cut) = cut_of(field.world, entity, zone, pos, dir) else {
                continue;
            };
            let inside = cut.hit.distance_m <= SAME_M;
            let (at_m, normal, leaving) = if inside {
                (cut.exit.distance_m, cut.exit.normal, true)
            } else {
                (cut.hit.distance_m, cut.hit.normal, false)
            };
            if !(at_m > SAME_M && at_m <= remaining) {
                continue;
            }
            if best.is_none_or(|face| at_m < face.at_m) {
                best = Some(Face {
                    vehicle: id,
                    entity,
                    zone: index,
                    at_m,
                    normal,
                    leaving,
                });
            }
        }
    }
    best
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
    // The face's armour, in the entity's own frame: per face where the zone says so.
    let local = face.entity.orientation().unturn(face.normal);
    let armour = zone.armour_on(local);
    let along = armour_along_mm(armour, dir, face.normal);
    // A round that is inside cannot bounce off the way out.
    if !face.leaving && grazes(dir, face.normal, zone.ricochet_deg) {
        let (bounced, share) = bounce(dir, face.normal);
        let speed_out = speed * share;
        if share > 0.0 && speed_out.is_finite() {
            let mut rng = Rng::new(field.world.seed)
                .fork(LABEL_ARMOUR)
                .fork(p.id)
                .fork(u64::from(p.turns));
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
    // goes on.
    let left = if zone.is_part(ZONE_PART_CREW) {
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
    if !zone.is_part(ZONE_PART_CREW) {
        return ends(face.normal);
    }
    let mut rng = Rng::new(field.world.seed)
        .fork(LABEL_ARMOUR)
        .fork(p.id)
        .fork(u64::from(p.turns));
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
    use gamecraft_world::{
        Component, EntityDraft, ModelCollider, NodeBounds, NodePart, NodeParts, Nodes, Vehicle,
        Wheel,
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
            ZoneCard::of(&VehicleZone::boxed("engine", [0.0; 3], [1.0; 3]).with_part("engine")),
            ZoneCard::of(&VehicleZone::of_wheel("front_left", 0)),
            ZoneCard::of(&VehicleZone::boxed("tank", [0.0; 3], [1.0; 3]).with_part("fuel")),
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
            ZoneCard::of(&tank),
            ZoneCard::of(&VehicleZone::boxed("e", [0.0; 3], [1.0; 3]).with_part("engine")),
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
                cut_of(&world, entity, &as_node, start, dir),
                cut_of(&world, entity, &as_box, start, dir),
                "along {dir:?}"
            );
        }
        // A node the asset does not have, or an entity without a model: no shape to meet.
        let missing = VehicleZone::of_node("engine", "gearbox_collider");
        assert!(cut_of(&world, entity, &missing, [0.0; 3], [0.0, 0.0, 1.0]).is_none());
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
                [0.0; 3],
                [0.0, 0.0, 1.0]
            )
            .is_none()
        );
    }

    #[test]
    fn cards_fit_a_damage_or_it_is_made_whole_again() {
        let cards = vec![ZoneCard::of(&VehicleZone::boxed("a", [0.0; 3], [1.0; 3]))];
        let damage = VehicleDamage::of(&cards);
        assert!(damage.fits(&cards));
        assert!(!damage.fits(&[]));
        let other = vec![ZoneCard::of(
            &VehicleZone::boxed("b", [0.0; 3], [1.0; 3]).with_part("fuel"),
        )];
        // (A fuel zone without a capacity is no tank: the card says so, and the damage still
        // fits by its count and its tanks.)
        assert!(damage.fits(&other));
    }
}
