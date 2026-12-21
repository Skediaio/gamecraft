//! Breaking: an entity with a `breakable` component is replaced by its pieces as bodies
//! (`docs/design/physics.md`, *Felling and breaking*).
//!
//! [`break_entity`] is the document edit a breaking is, the one the `entity.break` command
//! and the simulation's own breaking by damage ([`Sim::what_damage_brought_about`]) make: the
//! entity goes, and in its place stand `breakable.count` cubes, each a `shape` with a `body`,
//! laid out in the frame of what broke (its base the origin, its right x, its back z) in as
//! many layers as it takes, the biggest pieces first over cells the seed shuffles. Their
//! volumes ([`shares_out`]) added up one by one are the volume of what broke to the bit: a
//! share of it by weight, the smallest last and the rest. A piece weighs its volume at the
//! density of the breakable's material when that names one the world has with a density; else
//! it weighs what an entity without a mass weighs. A piece is made of that material too.
//!
//! The seed decides everything: the same entity broken with the same seed gives the same
//! pieces, bit for bit. In play the pieces are thrown from where they stood
//! ([`Piece::velocity_mps`]), outwards and up, with a spin. What damage breaks is chosen from
//! the entities a round hit or a change brought to no health ([`Sim::note_brought_down`]):
//! a tick never walks the world for it.
//!
//! **Events.** Each breaking is said once, as `entity_broken` ([`Broken::event`]), on the tick
//! of the breaking: the command's, or the hit's that used up the entity's health. A document
//! that brings an entity broken says nothing: it happened in another run.

use gamecraft_math::{Portable, Rng, deg_to_rad, yaw_forward};
use gamecraft_world::limits::{BODY_MASS_MAX_KG, BODY_MASS_MIN_KG, BREAK_PIECES_MAX};
use gamecraft_world::{
    Body, Component, Entity, EntityDraft, EntityId, MadeOf, Scale, Shape, ShapeCollider, ShapeKind,
    World,
};
use serde::Serialize;
use std::collections::BTreeMap;

use crate::Sim;
use crate::SimError;
use crate::events::EventKind;
use crate::physics::Velocity;

/// [`BREAK_PIECES_MAX`] as a count.
pub const PIECES_MAX: usize = BREAK_PIECES_MAX as usize;

/// The room between two pieces where they are laid out, metres, so no two start inside
/// one another.
pub const PIECE_GAP_M: f64 = 0.02;

/// How fast a piece is thrown from the middle of what broke when it breaks in play,
/// metres per second.
pub const PIECE_SPEED_MPS: f64 = 1.5;

/// How fast a piece is thrown up when it breaks in play, metres per second.
pub const PIECE_UP_MPS: f64 = 1.0;

/// How fast a piece may spin when it breaks in play, degrees per second: up to this, either
/// way, on every axis.
pub const PIECE_SPIN_DPS: f64 = 90.0;

/// How far the volumes of the pieces added up may differ from what broke, as a share of it.
pub const VOLUME_TOLERANCE: f64 = 1e-9;

/// A piece of what broke, as [`break_entity`] made it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Piece {
    /// The piece's entity: a cube with a body.
    pub entity: EntityId,
    /// The side of its cube, metres.
    pub side_m: f64,
    /// Its volume, cubic metres.
    pub volume_m3: f64,
    /// How it is thrown when it breaks in play, metres per second on the world axes.
    pub velocity_mps: [f64; 3],
    /// Its spin when it breaks in play, degrees per second on the world axes.
    pub angular_velocity_dps: [f64; 3],
}

/// What a breaking made.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Broken {
    /// What broke; it is gone from the world.
    pub entity: EntityId,
    /// Its name, kept for the pieces'.
    pub name: String,
    /// The volume that was shared out, cubic metres.
    pub volume_m3: f64,
    /// The pieces.
    pub pieces: Vec<Piece>,
}

impl Broken {
    /// The volumes of the pieces added up, cubic metres.
    pub fn pieces_volume_m3(&self) -> f64 {
        self.pieces
            .iter()
            .fold(0.0, |sum, piece| sum + piece.volume_m3)
    }

    /// Whether the pieces fill what broke: their volumes added up are within
    /// [`VOLUME_TOLERANCE`] of its volume.
    pub fn fills(&self) -> bool {
        (self.pieces_volume_m3() - self.volume_m3).abs() <= VOLUME_TOLERANCE * self.volume_m3
    }

    /// The event of this breaking: `entity_broken` with what broke, its name, how many pieces
    /// it broke into, and `who` as the one that broke it when a character did. The one the
    /// `entity.break` command says ([`Sim::break_entity`] says it itself) and the one the tick
    /// says for what damage broke.
    pub fn event(&self, who: Option<EntityId>) -> EventKind {
        EventKind::EntityBroken {
            target: self.entity,
            name: self.name.clone(),
            pieces: self.pieces.len(),
            who,
        }
    }
}

/// The volume of the entity's shape as it stands, its scale applied, cubic metres: of a box,
/// a sphere or a cylinder ([`ShapeCollider::volume_m3`]). `None` for an entity without such
/// a shape or of no finite positive size.
pub fn volume_of(entity: &Entity) -> Option<f64> {
    let (collider, _) = ShapeCollider::of(entity.shape()?, entity.scale);
    let volume_m3 = collider.volume_m3();
    (volume_m3.is_finite() && volume_m3 > 0.0).then_some(volume_m3)
}

/// Shares `volume_m3` out over `count` pieces: a share by weight, the weights `0.5` to `1.5`
/// from the seed, biggest first (of one size, in the order they were drawn), and the last
/// one the rest, so that the volumes added up one by one are the volume to the bit: the
/// smallest is last, so what comes before it is at least half the volume and no more than
/// all of it, over which the subtraction is exact (Sterbenz) and so is the final addition.
/// `None` for no volume or no piece, or for more pieces than [`PIECES_MAX`].
pub fn shares_out(volume_m3: f64, count: usize, seed: u64) -> Option<Vec<f64>> {
    if !(volume_m3.is_finite() && volume_m3 > 0.0) || count == 0 || count > PIECES_MAX {
        return None;
    }
    let mut rng = Rng::new(seed).fork(1);
    let weights: Vec<f64> = (0..count).map(|_| 0.5 + rng.unit()).collect();
    let total: f64 = weights.iter().fold(0.0, |sum, weight| sum + weight);
    let mut shares: Vec<f64> = weights
        .iter()
        .map(|weight| volume_m3 * weight / total)
        .collect();
    // Biggest first; of one size, in the order they were drawn (a stable sort).
    shares.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
    let mut summed = 0.0;
    let mut volumes = Vec::with_capacity(count);
    for (at, share) in shares.iter().enumerate() {
        if at + 1 == count {
            volumes.push(volume_m3 - summed);
        } else {
            volumes.push(*share);
            summed += *share;
        }
    }
    Some(volumes)
}

/// A piece as [`plan`] laid it out, before it is an entity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Planned {
    /// The side of its cube, metres.
    pub side_m: f64,
    /// Its volume, cubic metres.
    pub volume_m3: f64,
    /// The centre of its cube in the frame of what broke: the origin at its base, x its
    /// right, z its back, y up.
    pub centre: [f64; 3],
}

/// Lays the pieces of a breaking out: the volumes of [`shares_out`], each a cube, the biggest
/// first over the cells of a grid with as many cells per axis as it takes, shuffled by the
/// seed, in as many layers above the base as it takes. A cell is as wide as what broke is
/// divided by the grid (`footprint` is its width along x and z, metres) or as the biggest
/// piece when that is more, with [`PIECE_GAP_M`] between cells. `None` for what
/// [`shares_out`] refuses, or for a footprint that is not a positive finite size.
pub fn plan(volume_m3: f64, count: usize, seed: u64, footprint: [f64; 2]) -> Option<Vec<Planned>> {
    let volumes = shares_out(volume_m3, count, seed)?;
    if !footprint.iter().all(|v| v.is_finite() && *v > 0.0) {
        return None;
    }
    // Biggest first, as the volumes came; of one size, in the order they were drawn.
    let cubes: Vec<(usize, f64)> = volumes
        .iter()
        .enumerate()
        .map(|(at, volume_m3)| (at, volume_m3.pcbrt()))
        .collect();
    let biggest = cubes.first().map_or(0.0, |(_, side_m)| *side_m);
    let mut per_axis = 1usize;
    while per_axis
        .checked_mul(per_axis)
        .and_then(|square| square.checked_mul(per_axis))
        .is_some_and(|cells| cells < count)
    {
        per_axis += 1;
    }
    let pitch = |extent_m: f64| (extent_m / per_axis as f64).max(biggest) + PIECE_GAP_M;
    let (pitch_x, pitch_z) = (pitch(footprint[0]), pitch(footprint[1]));
    let pitch_y = biggest + PIECE_GAP_M;
    if !(pitch_x.is_finite() && pitch_z.is_finite() && pitch_y.is_finite()) {
        return None;
    }
    // The cells, layer by layer, in each layer row by row; shuffled by the seed.
    let mut cells: Vec<[usize; 3]> = (0..per_axis)
        .flat_map(|layer| {
            (0..per_axis).flat_map(move |row| (0..per_axis).map(move |column| [row, layer, column]))
        })
        .collect();
    let mut rng = Rng::new(seed).fork(2);
    for last in (1..cells.len()).rev() {
        let other = usize::try_from(rng.below(last as u64 + 1)).unwrap_or(0);
        if other < last {
            cells.swap(last, other);
        }
    }
    let half = f64::from(u32::try_from(per_axis - 1).unwrap_or(u32::MAX)) / 2.0;
    let planned = cubes
        .iter()
        .enumerate()
        .map(|(at, &(drawn, side_m))| {
            let cell = cells.get(at).copied().unwrap_or([0; 3]);
            Planned {
                side_m,
                volume_m3: volumes.get(drawn).copied().unwrap_or(0.0),
                centre: [
                    (cell[0] as f64 - half) * pitch_x,
                    cell[1] as f64 * pitch_y + side_m / 2.0,
                    (cell[2] as f64 - half) * pitch_z,
                ],
            }
        })
        .collect();
    Some(planned)
}

/// Breaks the entity `id` of `world`: it goes, and its pieces stand in its place
/// ([`plan`]), so [`Broken`] says. The document edit of a breaking, the one the
/// `entity.break` command and the simulation's breaking by damage make. Each piece is a cube
/// `shape` with a `body`, in the entity's layer and turned as it is; a piece weighs its volume
/// at the density of the breakable's material when the world has that material with a
/// density, and is made of it; else it weighs what an entity without a mass weighs and names
/// no material. The pieces are thrown in play with what [`Piece`] says ([`Sim::break_entity`]
/// does). Refused, changing nothing, for an entity that is not in the world, one without a
/// `breakable` component, one without a box, sphere or cylinder shape of a positive size, and
/// one whose pieces could not all be made (those that were go again).
pub fn break_entity(world: &mut World, id: EntityId) -> Result<Broken, SimError> {
    let entity = world.entity(id).ok_or(SimError::NoEntity(id))?;
    let Some(breakable) = entity.breakable() else {
        return Err(SimError::BadInput(format!(
            "entity {id} (\"{}\") is not breakable: it has no `breakable` component; add one \
             with entity.set_component, or name an entity that has one",
            entity.name
        )));
    };
    let breakable = breakable.clone();
    let name = entity.name.clone();
    let volume_m3 = volume_of(entity).ok_or_else(|| {
        SimError::BadInput(format!(
            "entity {id} (\"{name}\") is breakable but has no box, sphere or cylinder shape \
             of a positive size to share out among its pieces"
        ))
    })?;
    let shape = entity.shape().cloned().ok_or_else(|| {
        SimError::BadInput(format!(
            "entity {id} (\"{name}\") is breakable but has no shape to share out"
        ))
    })?;
    let count = usize::try_from(breakable.count)
        .ok()
        .filter(|count| (1..=PIECES_MAX).contains(count))
        .ok_or_else(|| {
            SimError::BadInput(format!(
                "entity {id} (\"{name}\") is breakable but its `breakable.count` ({}) is not \
                 1 to {PIECES_MAX}",
                breakable.count
            ))
        })?;
    let (layer, base, yaw) = (entity.layer.clone(), entity.position, entity.rotation_y_deg);
    let material = breakable
        .material
        .as_deref()
        .filter(|material| world.material(material).is_some())
        .map(str::to_owned);
    let density_kg_m3 = material
        .as_deref()
        .and_then(|material| world.material(material))
        .and_then(|material| material.density_kg_m3)
        .filter(|density_kg_m3| density_kg_m3.is_finite() && *density_kg_m3 > 0.0);
    let [width_x, _, width_z] = entity.scale.times(shape.size);
    let planned = plan(volume_m3, count, breakable.seed, [width_x, width_z]).ok_or_else(|| {
        SimError::BadInput(format!(
            "the pieces of entity {id} (\"{name}\") could not be laid out: its shape is not \
             of a positive finite size"
        ))
    })?;
    let forward = yaw_forward(yaw);
    // The frame of what broke in the world: its back and its right, horizontal.
    let back = [-forward.x, 0.0, -forward.z];
    let right = [-forward.z, 0.0, forward.x];
    if !(base.iter().all(|v| v.is_finite())
        && back.iter().all(|v| v.is_finite())
        && right.iter().all(|v| v.is_finite()))
    {
        return Err(SimError::BadInput(format!(
            "entity {id} (\"{name}\") does not stand at a finite place nor faces a finite \
             way, so its pieces cannot be laid out where it stands"
        )));
    }
    let mut rng = Rng::new(breakable.seed).fork(3);
    let mut pieces: Vec<Piece> = Vec::with_capacity(planned.len());
    let mut made: Vec<EntityId> = Vec::with_capacity(planned.len());
    for (at, piece) in planned.iter().enumerate() {
        let [cx, cy, cz] = piece.centre;
        let position = [
            base[0] + cx * right[0] + cz * back[0],
            base[1] + cy,
            base[2] + cx * right[2] + cz * back[2],
        ];
        // Thrown from the middle of what broke, the way the piece lies from it; a piece on
        // the middle itself a way the seed picks.
        let from_middle = (cx * cx + cz * cz).sqrt();
        let (out_x, out_z) = if from_middle.is_finite() && from_middle > 1e-9 {
            (cx / from_middle, cz / from_middle)
        } else {
            let way = yaw_forward(rng.unit() * 360.0);
            (way.x, way.z)
        };
        let velocity_mps = [
            (out_x * right[0] + out_z * back[0]) * PIECE_SPEED_MPS,
            PIECE_UP_MPS,
            (out_x * right[2] + out_z * back[2]) * PIECE_SPEED_MPS,
        ];
        let angular_velocity_dps =
            [rng.unit(), rng.unit(), rng.unit()].map(|unit| (unit - 0.5) * 2.0 * PIECE_SPIN_DPS);
        let mut components = vec![Component::Shape(Shape {
            kind: ShapeKind::Box,
            size: [piece.side_m; 3],
            color: shape.color,
            solid: true,
            visible: true,
            ..Shape::default()
        })];
        if let Some(material) = &material {
            components.push(Component::Material(MadeOf {
                material: material.clone(),
            }));
        }
        components.push(Component::Body(match density_kg_m3 {
            Some(density_kg_m3) => Body::of_mass(
                (piece.volume_m3 * density_kg_m3).clamp(BODY_MASS_MIN_KG, BODY_MASS_MAX_KG),
            ),
            None => Body::new(),
        }));
        let piece_id = match world.add_entity(EntityDraft {
            name: format!("{name} piece {}", at + 1),
            position,
            rotation_y_deg: yaw,
            pitch_deg: 0.0,
            roll_deg: 0.0,
            scale: Scale::uniform(1.0),
            components,
            layer: layer.clone(),
        }) {
            Ok(piece_id) => piece_id,
            Err(why) => {
                // Nothing half broken: the pieces made so far go again.
                for gone in made {
                    world.remove_entity(gone);
                }
                return Err(SimError::World(format!(
                    "the pieces of entity {id} (\"{name}\") could not all be made: {why}"
                )));
            }
        };
        made.push(piece_id);
        pieces.push(Piece {
            entity: piece_id,
            side_m: piece.side_m,
            volume_m3: piece.volume_m3,
            velocity_mps,
            angular_velocity_dps,
        });
    }
    world.remove_entity(id);
    Ok(Broken {
        entity: id,
        name,
        volume_m3,
        pieces,
    })
}

impl Sim {
    /// Breaks the entity `id` of the running world ([`break_entity`] on a copy of the world,
    /// taken over as a change), throws its pieces as [`Piece`] says, and says `entity_broken`
    /// with the next events, naming nobody. What [`break_entity`] refuses is the error, and
    /// nothing changes and nothing is said.
    pub fn break_entity(&mut self, id: EntityId) -> Result<Broken, SimError> {
        let broken = self.break_unsaid(id)?;
        self.raise(broken.event(None));
        Ok(broken)
    }

    /// Breaks the entity `id` of the running world and throws its pieces, as
    /// [`Sim::break_entity`] does, without saying it: for the tick, which says what it broke
    /// with the tick's own number ([`Sim::what_damage_brought_about`]).
    fn break_unsaid(&mut self, id: EntityId) -> Result<Broken, SimError> {
        let mut next = self.world.clone();
        let broken = break_entity(&mut next, id)?;
        self.replace_world(next)?;
        self.throw_pieces(&broken);
        Ok(broken)
    }

    /// Throws the pieces of what just broke in the running world: the velocity and the spin
    /// each was given, as a breaking in play does. For a host that took the document edit of
    /// a breaking ([`break_entity`]) over itself, as the engine's World commands do; the
    /// pieces are bodies of the running world by then.
    pub fn throw_pieces(&mut self, broken: &Broken) {
        self.burst(broken);
    }

    /// What a tick breaks or fells for damage ([`break_entity`], [`fell`]): among the
    /// entities a round hit this tick or a change brought to no health ([`Sim::at_stake`]),
    /// in the order of their ids and each once, every `breakable` with a `health` component
    /// at 0 is broken, one change each, and its pieces thrown; then every standing plant with
    /// a `health` component at 0 is felled ([`Sim::fell_damaged`]), one change for all. The
    /// list is spent: nothing is looked for again in the next tick. What could not be done is
    /// a sentence in `problems`. `shooters` names, by entity at stake, the shooter of the last
    /// round that hit it this tick: the one that broke or cut each, for the events the tick
    /// says for them: every `entity_broken`, then every `plant_felled`, each kind in the order
    /// of the entities' ids.
    pub(crate) fn what_damage_brought_about(
        &mut self,
        shooters: &BTreeMap<EntityId, EntityId>,
    ) -> Vec<EventKind> {
        let mut at_stake = std::mem::take(&mut self.at_stake);
        at_stake.sort_unstable();
        at_stake.dedup();
        let breakables: Vec<EntityId> = at_stake
            .iter()
            .copied()
            .filter(|&id| {
                self.world.entity(id).is_some_and(|entity| {
                    entity.breakable().is_some()
                        && entity.health().is_some_and(|health| health.is_down())
                })
            })
            .collect();
        let mut events = Vec::new();
        for id in breakables {
            match self.break_unsaid(id) {
                Ok(broken) => events.push(broken.event(shooters.get(&id).copied())),
                Err(why) => self.problem(format!("entity {id} was not broken at no health: {why}")),
            }
        }
        events.extend(self.fell_damaged(&at_stake, shooters));
        events
    }

    /// Queues what a change taken over brought to no health ([`Sim::note_brought_down`]
    /// of the take-over): a `breakable`, or a standing plant with a `health` component, at 0,
    /// among the entities the change touched, or all of them for the whole world. So a
    /// document that holds one at no health is set right in the first tick, and a command
    /// that uses one up in the next, without a tick ever walking the world for it.
    pub(crate) fn note_brought_down(&mut self, touched: Option<&[EntityId]>) {
        let brought = |entity: &Entity| {
            entity.health().is_some_and(|health| health.is_down())
                && (entity.breakable().is_some()
                    || entity.plant().is_some_and(|plant| plant.felled.is_none()))
        };
        match touched {
            Some(touched) => self.at_stake.extend(
                touched
                    .iter()
                    .filter(|&&id| self.world.entity(id).is_some_and(brought))
                    .copied(),
            ),
            None => self.at_stake.extend(
                self.world
                    .entities()
                    .filter(|entity| brought(entity))
                    .map(|entity| entity.id),
            ),
        }
    }

    /// Throws the pieces of what just broke: the velocity and the spin each was given.
    fn burst(&mut self, broken: &Broken) {
        for piece in &broken.pieces {
            let velocity = Velocity {
                linear: piece.velocity_mps,
                angular: piece.angular_velocity_dps.map(deg_to_rad),
            };
            if let Err(why) = self.physics.set_velocity(piece.entity, velocity) {
                self.problem(format!(
                    "the piece {} of the broken entity {} (\"{}\") could not be thrown: {why}",
                    piece.entity, broken.entity, broken.name
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{PIECES_MAX, shares_out};

    #[test]
    fn the_shares_added_up_one_by_one_are_the_volume_to_the_bit() {
        for count in 1..=PIECES_MAX {
            for seed in 0..400u64 {
                let volume_m3 = 0.001 + (seed % 37) as f64 * 0.731 + count as f64 * 0.017;
                let shares = shares_out(volume_m3, count, seed).unwrap();
                assert_eq!(shares.len(), count);
                let summed = shares.iter().fold(0.0, |sum, share| sum + share);
                assert_eq!(
                    summed, volume_m3,
                    "count {count} seed {seed}: {summed} against {volume_m3}"
                );
                assert!(shares.iter().all(|share| *share > 0.0 && share.is_finite()));
            }
        }
    }

    #[test]
    fn what_is_no_volume_or_no_count_is_refused() {
        assert_eq!(shares_out(1.0, 0, 1), None);
        assert_eq!(shares_out(1.0, PIECES_MAX + 1, 1), None);
        assert_eq!(shares_out(0.0, 3, 1), None);
        assert_eq!(shares_out(f64::NAN, 3, 1), None);
        assert_eq!(shares_out(f64::INFINITY, 3, 1), None);
        assert_eq!(shares_out(-1.0, 3, 1), None);
    }
}
