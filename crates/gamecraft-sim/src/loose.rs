//! Loose items: an item a character dropped or threw, a rigid body until it lies still
//! (`docs/design/inventory.md`, *A dropped item falls*).
//!
//! A transfer that releases an item ([`gamecraft_world::TransferKind::releases`]) lands as any
//! other, and then the simulation lets go of it from the hand ([`Sim::release_item`]): the
//! item's entity is put where the hand is, turned as the character faces, with a `body`
//! component of the item's mass, and the physics makes it a rigid body from the next tick
//! with the velocity of the hand (a throw: plus its speed along `toward`, a drop: plus what
//! brings it down at `at`). From then on it falls, tumbles, slides and sleeps as any body,
//! listed by `sim.state` under `bodies`, drawn where it is, met by rays and queries, and still
//! the same item: an id a character may pick up (out of the air, or once it lies still).
//!
//! **What is kept** is [`Sim::loose_items`]: per loose item, who let go of it, the tick it did
//! and how fast the item went at its fastest. It is part of the state hash only while any
//! item is loose, so a world where nobody drops anything hashes as it did before the mechanism
//! existed.
//!
//! **Landing.** After every step the loose items are read ([`Sim::settle_loose`]): one that
//! sleeps, and is in nobody's hands, lies still. Its `body` goes (a change taken over like any
//! other, so the physics drops it and the fixed colliders follow), its entity keeps its
//! resting pose, and `item_landed` says where it lies and how fast it came down. An item that
//! is stowed, removed or taken in somebody's hands while it is loose leaves the list.
//!
//! **Characters pass a light one over** ([`loose_item_passed_over`]): the walk does not stop at
//! it and no capsule meets it (the body is on the upper copy of its layers,
//! [`crate::physics::Physics::keep_from_characters`]), so nobody trips over a magazine and
//! nothing kicks it about; a crate is a body like any other.

use crate::events::EventKind;
use crate::physics::Velocity;
use crate::{DT, GRAVITY_MPS2, Sim, SimError};
use gamecraft_math::{DVec3, Orientation};
use gamecraft_world::{Body, Component, Entity, EntityId, Item, World};
use serde::Serialize;

/// The mark of the loose items in the state hash.
pub const HASH_MARK_LOOSE_ITEMS: u64 = 0x105E_117E_D207_0001;

/// The least distance from the hand of a `toward` point that gives a throw its direction,
/// metres: under it the look is used.
const TOWARD_MIN_M: f64 = 0.01;

/// What the simulation keeps of a loose item: state of a playing world, hashed while there is
/// any ([`Sim::loose_items`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Loose {
    /// The character that let go of it.
    pub(crate) who: EntityId,
    /// The tick it left the hand.
    pub(crate) released_tick: u64,
    /// How fast it went at its fastest while it moved, metres per second.
    pub(crate) fastest_mps: f64,
}

/// A loose item as [`Sim::loose_items`] answers and `sim.state` reports.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct LooseItem {
    /// The item.
    pub item: EntityId,
    /// The character that let go of it.
    pub who: EntityId,
    /// How many ticks ago it left the hand.
    pub ticks: u64,
    /// How fast it moves now, metres per second.
    pub speed_mps: f64,
    /// How fast it went at its fastest, metres per second.
    pub fastest_mps: f64,
}

/// What a release did: where the item left the hand and how fast.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Released {
    /// The item's position where it left the hand (its base), world metres.
    pub(crate) from: [f64; 3],
    /// Its velocity, world metres per second.
    pub(crate) velocity: [f64; 3],
    /// How fast that is, metres per second.
    pub(crate) speed_mps: f64,
}

/// Whether `entity` is an item with a `body`: loose, from the moment a drop or a throw lets go
/// of it until it lies still (or a document's own item body, which the physics moves the same
/// way).
pub fn is_loose_item(entity: &Entity) -> bool {
    entity.item().is_some() && entity.body().is_some()
}

/// The mass of an item as a rigid body, kilograms: its own mass times its count, at least the
/// least a body may have ([`gamecraft_world::limits::BODY_MASS_MIN_KG`]).
pub fn item_mass_kg(item: &Item) -> f64 {
    (item.mass_kg * f64::from(item.count)).clamp(
        gamecraft_world::limits::BODY_MASS_MIN_KG,
        gamecraft_world::limits::BODY_MASS_MAX_KG,
    )
}

/// Whether the characters of `world` pass the loose item `entity` over: it is an item with a
/// `body`, without a `collision` component of its own (data that decides otherwise), and it
/// weighs at most the world's `physics.loose_items.pass_over_kg`
/// ([`gamecraft_world::Layers::pass_over_kg`]; 5 kg unless the world says).
pub fn loose_item_passed_over(world: &World, entity: &Entity) -> bool {
    if !is_loose_item(entity) || entity.collision().is_some() {
        return false;
    }
    let Some(item) = entity.item() else {
        return false;
    };
    item_mass_kg(item) <= world.pass_over_kg()
}

impl Sim {
    /// The loose items of the running world, in id order: what a character dropped or threw
    /// and is still moving.
    pub fn loose_items(&self) -> Vec<LooseItem> {
        self.loose_items
            .iter()
            .map(|(item, kept)| LooseItem {
                item: *item,
                who: kept.who,
                ticks: self.tick.saturating_sub(kept.released_tick),
                speed_mps: self
                    .physics
                    .velocity(*item)
                    .map(|v| speed_of(&v.linear))
                    .unwrap_or(0.0),
                fastest_mps: kept.fastest_mps,
            })
            .collect()
    }

    /// Whether the characters of the running world pass the body of `entity` over as a loose
    /// item ([`loose_item_passed_over`]).
    pub(crate) fn passed_over(&self, entity: &Entity) -> bool {
        loose_item_passed_over(&self.world, entity)
    }

    /// Puts a released item where the hand of `who` is, ready for the physics: on the world
    /// `next` (the one the transfer landed on, not taken over yet) the item entity gets the
    /// hand's pose, turned as the character faces, and a `body` component of the item's mass.
    /// What the release is: where it left and how fast. Nothing is set in motion here; that
    /// is [`Sim::start_loose`], once the world is taken over and the body exists. A sentence
    /// when the hand or the body cannot be (the transfer then lands as a plain drop).
    pub(crate) fn release_item(
        &self,
        next: &mut World,
        who: EntityId,
        item: EntityId,
        release: Release<'_>,
    ) -> Result<Released, SimError> {
        let Some(entity) = next.entity(item) else {
            return Err(SimError::NoEntity(item));
        };
        let Some(item_component) = entity.item().cloned() else {
            return Err(SimError::BadInput(format!(
                "entity {item} is no item, so it cannot be let go of"
            )));
        };
        // The body the item is about to get, on a copy of its entity: the collider is read
        // off that, before anything of the world is changed.
        let body = Body::of_mass(item_mass_kg(&item_component));
        let mut ghost = entity.clone();
        ghost.set_component(Component::Body(body.clone()));
        let spec = crate::colliders::dynamic(next, &ghost)?;
        let extent = crate::colliders::bounding_radius(&spec.shape);
        let Some(centre) = self.hand_point_of(who, crate::throw::LET_GO_AHEAD_M, extent) else {
            return Err(SimError::BadInput(format!(
                "the hands of entity {who} are not at a finite place in the world"
            )));
        };
        let Some(character) = self.world.entity(who) else {
            return Err(SimError::NoEntity(who));
        };
        let yaw = self.looking_deg(who).unwrap_or(character.rotation_y_deg);
        let q = Orientation {
            yaw_deg: yaw,
            pitch_deg: 0.0,
            roll_deg: 0.0,
        }
        .quaternion();
        let at = q * DVec3::from_array(spec.at);
        let from = [centre[0] - at.x, centre[1] - at.y, centre[2] - at.z];
        if !from.iter().all(|v| v.is_finite()) {
            return Err(SimError::BadInput(format!(
                "the item {item} cannot be let go at a finite place"
            )));
        }
        let own = self.bodies.get(&who).map_or([0.0; 3], |body| body.velocity);
        let velocity = match release {
            Release::Drop { at } => {
                let aimed = aim_of(centre, spec.at[1], at, own);
                [aimed[0], own[1], aimed[2]]
            }
            Release::Throw { speed_mps, toward } => {
                let direction = match toward {
                    Some(point) => unit_to(centre, *point),
                    None => self.look(who),
                }
                .unwrap_or([0.0, 0.0, -1.0]);
                [
                    own[0] + direction[0] * speed_mps,
                    own[1] + direction[1] * speed_mps,
                    own[2] + direction[2] * speed_mps,
                ]
            }
        };
        let Some(entity) = next.entity_mut(item) else {
            return Err(SimError::NoEntity(item));
        };
        entity.position = from;
        entity.set_orientation(Orientation {
            yaw_deg: yaw,
            pitch_deg: 0.0,
            roll_deg: 0.0,
        });
        entity.set_component(Component::Body(body));
        Ok(Released {
            from,
            velocity,
            speed_mps: speed_of(&velocity),
        })
    }

    /// Sets the loose item `item` in motion after the take-over that gave it its body: its
    /// velocity, and the layers that keep a light one from characters. It joins the loose
    /// items ([`Sim::loose_items`]).
    pub(crate) fn start_loose(&mut self, who: EntityId, item: EntityId, released: &Released) {
        let velocity = Velocity {
            linear: released.velocity,
            angular: [0.0; 3],
        };
        if let Err(why) = self.physics.set_velocity(item, velocity) {
            self.problem(format!(
                "the dropped item {item} could not be set in motion: {why}; it falls from \
                 where it was let go"
            ));
        }
        self.item_layers(item);
        self.loose_items.insert(
            item,
            Loose {
                who,
                released_tick: self.tick.saturating_add(1),
                fastest_mps: released.speed_mps,
            },
        );
    }

    /// Gives the loose item `id` the layers its mass asks for: kept from characters when they
    /// pass it over, on its layers when not. After its body was made or made again.
    pub(crate) fn item_layers(&mut self, id: EntityId) {
        let Some(passed) = self
            .world
            .entity(id)
            .filter(|entity| is_loose_item(entity))
            .map(|entity| self.passed_over(entity))
        else {
            return;
        };
        if let Err(why) = self.physics.keep_from_characters(id, passed) {
            self.problem(format!(
                "the loose item {id} could not be given its layers: {why}"
            ));
        }
    }

    /// Gives every loose item its layers again after the world's physics settings changed
    /// (another `pass_over_kg`): passed over by its mass against the limit as it stands now.
    pub(crate) fn reloose(&mut self) {
        let ids: Vec<EntityId> = self
            .rigids
            .iter()
            .copied()
            .filter(|id| self.world.entity(*id).is_some_and(is_loose_item))
            .collect();
        for id in ids {
            self.item_layers(id);
        }
    }

    /// Reads the loose items after the step: the fastest of each, and those that lie still
    /// (asleep, in nobody's hands) lose their `body`, all in one change taken over, and are
    /// said with `item_landed`. Those that are stowed, gone or no body any longer leave the
    /// list unsaid. The events, in id order.
    pub(crate) fn settle_loose(&mut self) -> Vec<EventKind> {
        let ids: Vec<EntityId> = self.loose_items.keys().copied().collect();
        let mut landed: Vec<(EntityId, Loose)> = Vec::new();
        for id in ids {
            let still_loose = self.world.entity(id).is_some_and(is_loose_item)
                && self.physics.is_dynamic(id) == Some(true);
            if !still_loose || self.holder_of(id).is_some() {
                if !still_loose {
                    self.loose_items.remove(&id);
                }
                continue;
            }
            let Ok(velocity) = self.physics.velocity(id) else {
                self.loose_items.remove(&id);
                continue;
            };
            let speed = speed_of(&velocity.linear);
            let Some(kept) = self.loose_items.get_mut(&id) else {
                continue;
            };
            if speed.is_finite() {
                kept.fastest_mps = kept.fastest_mps.max(speed);
            }
            match self.physics.is_sleeping(id) {
                Ok(true) => landed.push((id, *kept)),
                Ok(false) => {}
                Err(_) => {
                    self.loose_items.remove(&id);
                }
            }
        }
        if landed.is_empty() {
            return Vec::new();
        }
        let mut next = self.world.clone();
        for (id, _) in &landed {
            if let Some(entity) = next.entity_mut(*id) {
                entity.remove_component("body");
            }
        }
        if let Err(why) = self.replace_world(next) {
            self.problem(format!(
                "a loose item that lies still could not be set down as an item again: {why}"
            ));
            return Vec::new();
        }
        let mut events = Vec::with_capacity(landed.len());
        for (id, kept) in landed {
            self.loose_items.remove(&id);
            let Some(entity) = self.world.entity(id) else {
                continue;
            };
            let who = self.world.entity(kept.who).map(|_| kept.who);
            events.push(EventKind::ItemLanded {
                who,
                item: id,
                position: entity.position,
                speed_mps: kept.fastest_mps,
            });
        }
        events
    }

    /// Writes the loose items in the state hash: nothing for a world without any.
    pub(crate) fn hash_loose(&self, hasher: &mut gamecraft_math::StateHasher) {
        if self.loose_items.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_LOOSE_ITEMS);
        hasher.write_u64(self.loose_items.len() as u64);
        for (id, kept) in &self.loose_items {
            hasher.write_u64(id.0);
            hasher.write_u64(kept.who.0);
            hasher.write_u64(kept.released_tick);
            hasher.write_u64(kept.fastest_mps.to_bits());
        }
    }
}

/// What a release is asked to do with the item once it is out of the slot.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Release<'a> {
    /// A drop: let go from the hand, moving as brings it down at the ground point `at`.
    Drop { at: &'a [f64; 3] },
    /// A throw: let go with `speed_mps` along `toward` (the look when left out).
    Throw {
        speed_mps: f64,
        toward: Option<&'a [f64; 3]>,
    },
}

/// The horizontal velocity, world metres per second, that brings a body let go at `centre`
/// (its collider's centre) down at the ground point `at` on flat clear ground, over the hand's
/// own horizontal motion `own`: the closed form of a free fall without drag, in the physics'
/// own gravity. The fall is from the centre to the ground plus the collider's half height
/// (`half_height`, its centre above its base); none when the place is not below it.
fn aim_of(centre: [f64; 3], half_height: f64, at: &[f64; 3], own: [f64; 3]) -> [f64; 3] {
    let Some(at) = at.first_chunk::<3>().copied() else {
        return [own[0], 0.0, own[2]];
    };
    if !at.iter().all(|v| v.is_finite()) {
        return [own[0], 0.0, own[2]];
    }
    let fall = centre[1] - at[1] - half_height;
    if !(fall.is_finite() && fall > 0.0) {
        return [own[0], 0.0, own[2]];
    }
    let seconds = (2.0 * fall / GRAVITY_MPS2).sqrt();
    if !(seconds.is_finite() && seconds > DT / 64.0) {
        return [own[0], 0.0, own[2]];
    }
    [
        (at[0] - centre[0]) / seconds,
        0.0,
        (at[2] - centre[2]) / seconds,
    ]
}

/// The unit vector from `from` to `to`; `None` when they are the same place.
fn unit_to(from: [f64; 3], to: [f64; 3]) -> Option<[f64; 3]> {
    let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    (length.is_finite() && length >= TOWARD_MIN_M)
        .then(|| [d[0] / length, d[1] / length, d[2] / length])
}

/// How fast a velocity is, metres per second; 0 for one that is not finite.
fn speed_of(v: &[f64; 3]) -> f64 {
    let speed = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if speed.is_finite() { speed } else { 0.0 }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]

    use super::*;

    #[test]
    fn an_aimed_drop_falls_the_closed_form_and_aims_where_the_hand_is_not() {
        // From 1.5 m over half a centimetre cube: 1.495 m in about 0.55 s, so 2 m ahead
        // needs about 3.6 m/s; the hand's own motion is replaced, not added to.
        let centre = [0.0, 1.5, 0.0];
        let at = [0.0, 0.0, -2.0];
        let v = aim_of(centre, 0.005, &at, [1.0, 0.0, 0.0]);
        let seconds = (2.0 * 1.495 / GRAVITY_MPS2).sqrt();
        assert!((v[2] + 2.0 / seconds).abs() < 1e-12, "{v:?}");
        assert_eq!(v[0], 0.0, "the hand's motion sideways is not kept");
        assert!((2.0 / -v[2] - seconds).abs() < 1e-12);
        // A place at or above the hand, or one that is not a place: no aim, the hand's own
        // horizontal motion.
        let v = aim_of(centre, 0.005, &[0.0, 1.6, 0.0], [1.0, 0.0, 2.0]);
        assert_eq!(v, [1.0, 0.0, 2.0]);
        let v = aim_of(centre, 0.005, &[f64::NAN, 0.0, 0.0], [1.0, 0.0, 2.0]);
        assert_eq!(v, [1.0, 0.0, 2.0]);
    }

    #[test]
    fn an_item_weighs_its_mass_times_its_count_and_never_less_than_a_body() {
        let mut item = Item::default();
        assert_eq!(
            item_mass_kg(&item),
            gamecraft_world::limits::BODY_MASS_MIN_KG
        );
        item.mass_kg = 0.117;
        item.count = 3;
        assert!((item_mass_kg(&item) - 0.351).abs() < 1e-12);
    }

    #[test]
    fn a_toward_point_needs_a_direction() {
        assert_eq!(unit_to([0.0; 3], [0.0, 0.0, -2.0]), Some([0.0, 0.0, -1.0]));
        assert_eq!(unit_to([1.0, 0.0, 0.0], [1.0, 0.0, 0.0]), None);
        assert_eq!(unit_to([1.0, 0.0, 0.0], [1.0, 0.0, 0.005]), None);
        assert_eq!(unit_to([0.0; 3], [3.0, 4.0, 0.0]), Some([0.6, 0.8, 0.0]));
    }
}
