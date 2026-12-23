//! A child of a moving entity, while the world plays (AGENTS.md, rule 6;
//! `docs/design/journal.md`, *Any entity's parent*).
//!
//! A mover is an entity the ticks move by themselves: a rigid body (a vehicle's, a crate
//! pushed) or a character (walking, seated, carried by what it rides on). Everything below a
//! mover is a carried child: the children of the movers first, then theirs, at most
//! [`MAX_HIERARCHY_DEPTH`] levels. After the movers of a tick have stepped
//! ([`Sim::carry_children`]), each carried child stands where it stood in its parent's frame
//! the last time either moved: when the parent moved and the child did not, it is placed at
//! its offset in the parent's new frame; a child that moved itself (a character walking on a
//! character) keeps what it did, and its offset is measured again in the parent's frame of
//! the tick before; when both moved, what the child did itself is taken from the parent's
//! frame of the tick before to the frame now, which is walking on a platform. In id order,
//! level by level: the same on every run.
//!
//! A prefab's child that stands exactly where its prefab puts it is carried as that child,
//! with the prefab's own `offset` and turn, derived to the bit: it stays derived data, and
//! the document of a vehicle prefab with children does not grow a child edit per tick. Any
//! other child keeps an offset measured in metres and degrees of its parent's frame
//! ([`gamecraft_world::hierarchy::relative`]), as [`gamecraft_world::World::place_entity_oriented`]
//! keeps a loose child's when the document moves its parent.
//!
//! What a child of a mover may be is the document's rule ([`gamecraft_world::World::attach`]):
//! no collider and, below a body, no character. So a carried child has no solid and no fixed
//! collider to bring along: its entity's pose is written, and its cell in the spatial index.
//! The pose is in the state hash under a mark of its own ([`Sim::hash_carried`]): it is not
//! in the text of the static hash, which is as of the last take-over.

use std::collections::{BTreeMap, BTreeSet};

use gamecraft_math::{Orientation, StateHasher};
use gamecraft_world::hierarchy::{place_child, relative};
use gamecraft_world::limits::{MAX_COORDINATE_M, MAX_HIERARCHY_DEPTH};
use gamecraft_world::{Entity, EntityId, PrefabChild, Scale, World};

use crate::Sim;
use crate::derived::Derived;

/// The mark of the carried children in the state hash.
pub(crate) const HASH_MARK_CARRIED: u64 = 0xCA77_1ED0_C411_D202;

/// Where an entity stood: its base and its turn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct At {
    /// The base, metres.
    position: [f64; 3],
    /// How it is turned.
    turn: Orientation,
}

impl At {
    fn of(entity: &Entity) -> At {
        At {
            position: entity.position,
            turn: entity.orientation(),
        }
    }

    /// A place in the world: every coordinate finite and within [`MAX_COORDINATE_M`], and a
    /// finite turn.
    fn in_the_world(self) -> bool {
        self.turn.is_finite()
            && self
                .position
                .iter()
                .all(|v| v.is_finite() && v.abs() <= MAX_COORDINATE_M)
    }
}

/// How a carried child stands in its parent's frame, and where each of the two stood when
/// that was last used or measured.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Carry {
    /// The parent, whose frame the place is in.
    parent: EntityId,
    /// The prefab child the entity is, and stands as: carried with the prefab's own `offset`
    /// and turn, derived to the bit. `None` for a child with an offset of its own.
    slot: Option<u32>,
    /// The child's base in the parent's frame, in metres of that frame ([`relative`]: not
    /// divided by the parent's scale).
    offset: [f64; 3],
    /// The child's turn relative to the parent's.
    turn: Orientation,
    /// Where the parent stood.
    parent_at: At,
    /// Where the child stood.
    own: At,
}

/// Whether the ticks move an entity by themselves: it has a `body` or a `character`
/// component (the document's rule for what may stand below it is
/// [`gamecraft_world::World::attach`]'s).
fn is_mover(entity: &Entity) -> bool {
    entity.body().is_some() || entity.character().is_some()
}

/// Whether two places are the same bits.
fn same_place(a: [f64; 3], b: [f64; 3]) -> bool {
    a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}

/// The prefab child `entity` is (`prefab_child`), as its parent's prefab defines it, when
/// the entity stands exactly where the prefab places it.
fn stands_as_prefab_child<'a>(
    world: &'a World,
    entity: &Entity,
    parent: &Entity,
) -> Option<(u32, &'a PrefabChild)> {
    let slot = entity.prefab_child?;
    let def = world
        .prefab(parent.prefab.as_deref()?)
        .and_then(|prefab| prefab.children.get(slot as usize))?;
    let (was, was_turn) = place_child(
        parent.position,
        parent.orientation(),
        parent.scale,
        def.offset,
        Orientation::yaw(def.rotation_y_deg),
    );
    (same_place(was, entity.position) && was_turn == entity.orientation()).then_some((slot, def))
}

impl Carry {
    /// Measured for `entity`, a child of `parent` in `world`, as both stand.
    fn measured(world: &World, entity: &Entity, parent: &Entity) -> Carry {
        let (own, parent_at) = (At::of(entity), At::of(parent));
        let slot = stands_as_prefab_child(world, entity, parent).map(|(slot, _)| slot);
        let (offset, turn) = relative(parent_at.position, parent_at.turn, own.position, own.turn);
        Carry {
            parent: parent.id,
            slot,
            offset,
            turn,
            parent_at,
            own,
        }
    }

    /// Where the child stands once its parent stands at `at`: its place in the parent's
    /// frame, placed there ([`place_child`]); `None` when the prefab it is a child of is
    /// gone.
    fn placed(self, at: At, world: &World) -> Option<At> {
        match self.slot {
            Some(slot) => {
                let parent = world.entity(self.parent)?;
                let def = world
                    .prefab(parent.prefab.as_deref()?)
                    .and_then(|prefab| prefab.children.get(slot as usize))?;
                Some(placed(
                    at,
                    parent.scale,
                    def.offset,
                    Orientation::yaw(def.rotation_y_deg),
                ))
            }
            None => Some(placed(at, Scale::ONE, self.offset, self.turn)),
        }
    }
}

/// What the pass does with one carried child.
enum Step {
    /// Neither it nor its parent moved.
    Stay,
    /// It moved itself and its parent did not: it keeps where it stands, and its place is
    /// measured again, in the parent's frame.
    Again([f64; 3], Orientation),
    /// Its parent moved and it did not: it goes where its place in the parent's frame puts
    /// it.
    Move(At),
    /// Both moved: it goes where what it did itself stands in the parent's frame of the tick
    /// before, placed in the frame now (walking on a platform).
    MoveAgain(At, [f64; 3], Orientation),
}

/// `offset` and `turn`, a place in the frame of `at`, of a parent of `scale`, placed there.
fn placed(at: At, scale: Scale, offset: [f64; 3], turn: Orientation) -> At {
    let (position, turn) = place_child(at.position, at.turn, scale, offset, turn);
    At { position, turn }
}

impl Sim {
    /// Brings the children the ticks carry from the running world (`before`) to the world
    /// just taken over, `touched` being the entities a listed take-over changed or drove out
    /// (`None`: every entity was looked at, and the lists are made again). The children of
    /// each entity are brought up to date for those, the levels are made again from the
    /// movers, and each carried child keeps what was measured for it when it and its parent
    /// are the very entities they were, or is measured again. Both ways give the same state.
    pub(crate) fn sync_carries(&mut self, before: &World, touched: Option<&[EntityId]>) {
        match touched {
            None => {
                // Made again: a fresh list, which copies nothing of the old.
                self.children = Derived::default();
                let children = self.children.own();
                for entity in self.world.entities() {
                    if let Some(parent) = entity.parent {
                        children.entry(parent).or_default().push(entity.id);
                    }
                }
            }
            Some(touched) => {
                for &id in touched {
                    // Out of the list of the parent it had. A list it is not in is left as
                    // it is: a copy's list is made this simulation's own only where it changes.
                    if let Some(parent) = before.entity(id).and_then(|e| e.parent)
                        && self
                            .children
                            .get(&parent)
                            .is_some_and(|list| list.contains(&id))
                        && let Some(list) = self.children.own().get_mut(&parent)
                        && let Ok(at) = list.binary_search(&id)
                    {
                        list.remove(at);
                    }
                    // Into the list of the parent it has now.
                    if let Some(parent) = self.world.entity(id).and_then(|e| e.parent)
                        && self
                            .children
                            .get(&parent)
                            .is_none_or(|list| list.binary_search(&id).is_err())
                    {
                        let list = self.children.own().entry(parent).or_default();
                        if let Err(at) = list.binary_search(&id) {
                            list.insert(at, id);
                        }
                    }
                }
                if self.children.values().any(Vec::is_empty) {
                    self.children.own().retain(|_, list| !list.is_empty());
                }
            }
        }
        // The levels: the children of the movers nothing carries (no mover above them), then
        // theirs, a mover that is a child itself included: every entity once, each level in id
        // order. A child is placed after its parent was, so a chain rides rigidly within one
        // tick, and a child of a mover that hangs below another one is not placed before it.
        self.carried_levels = Derived::default();
        let movers: Vec<EntityId> = self
            .bodies
            .keys()
            .copied()
            .chain(self.rigids.iter().copied())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let mut above: Vec<EntityId> = movers
            .iter()
            .copied()
            .filter(|mover| !self.has_mover_above(*mover))
            .collect();
        let mut seen: BTreeSet<EntityId> = above.iter().copied().collect();
        while !above.is_empty() && self.carried_levels.len() < MAX_HIERARCHY_DEPTH {
            let level: Vec<EntityId> = above
                .iter()
                .filter_map(|parent| self.children.get(parent))
                .flatten()
                .copied()
                .filter(|child| !seen.contains(child))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect();
            if level.is_empty() {
                break;
            }
            seen.extend(level.iter().copied());
            above.clone_from(&level);
            self.carried_levels.own().push(level);
        }
        let mut carries = BTreeMap::new();
        for level in self.carried_levels.iter() {
            for &id in level {
                let Some(entity) = self.world.entity(id) else {
                    continue;
                };
                let Some(parent) = entity.parent.and_then(|p| self.world.entity(p)) else {
                    continue;
                };
                let kept = self.carries.get(&id).copied().filter(|carry| {
                    carry.parent == parent.id
                        && before.entity(id).is_some_and(|was| was == entity)
                        && before.entity(parent.id).is_some_and(|was| was == parent)
                });
                let carry = kept.unwrap_or_else(|| Carry::measured(&self.world, entity, parent));
                carries.insert(id, carry);
            }
        }
        self.carries = carries;
    }

    /// Whether a mover stands above entity `id`: its parent, or one of theirs, at most
    /// [`MAX_HIERARCHY_DEPTH`] levels up, has a `body` or a `character`.
    fn has_mover_above(&self, id: EntityId) -> bool {
        let Some(entity) = self.world.entity(id) else {
            return false;
        };
        let mut above = entity.parent;
        for _ in 0..MAX_HIERARCHY_DEPTH {
            let Some(parent) = above else {
                return false;
            };
            match self.world.entity(parent) {
                Some(parent) if is_mover(parent) => return true,
                Some(parent) => above = parent.parent,
                None => return false,
            }
        }
        false
    }

    /// Carries the children of what moved in this tick: after the characters, the bodies,
    /// the riders and the mounts stepped, in id order, level by level. Nothing in a world
    /// without a child below a mover.
    pub(crate) fn carry_children(&mut self) {
        if self.carries.is_empty() {
            return;
        }
        let levels = self.carried_levels.clone();
        for level in levels.iter() {
            for &id in level {
                let Some(carry) = self.carries.get(&id).copied() else {
                    continue;
                };
                let (Some(entity), Some(parent)) =
                    (self.world.entity(id), self.world.entity(carry.parent))
                else {
                    // Gone, with the parent it had (a tick took an item out of the world).
                    self.carries.remove(&id);
                    continue;
                };
                // An item in a slot has no place in the world while it is in there.
                if self.world.is_stowed(id) {
                    continue;
                }
                let (own, parent_at) = (At::of(entity), At::of(parent));
                let parent_moved = parent_at != carry.parent_at;
                let own_moved = own != carry.own;
                let step = match (parent_moved, own_moved) {
                    (false, false) => Step::Stay,
                    (false, true) => {
                        let (offset, turn) = relative(
                            carry.parent_at.position,
                            carry.parent_at.turn,
                            own.position,
                            own.turn,
                        );
                        Step::Again(offset, turn)
                    }
                    (true, false) => match carry.placed(parent_at, &self.world) {
                        Some(at) => Step::Move(at),
                        None => {
                            // The prefab it is a child of is gone: an entity of its own from
                            // now on.
                            self.carries.remove(&id);
                            continue;
                        }
                    },
                    (true, true) => {
                        let (offset, turn) = relative(
                            carry.parent_at.position,
                            carry.parent_at.turn,
                            own.position,
                            own.turn,
                        );
                        Step::MoveAgain(placed(parent_at, Scale::ONE, offset, turn), offset, turn)
                    }
                };
                match step {
                    Step::Stay => {}
                    Step::Again(offset, turn) => {
                        if let Some(kept) = self.carries.get_mut(&id) {
                            kept.slot = None;
                            kept.offset = offset;
                            kept.turn = turn;
                            kept.parent_at = parent_at;
                            kept.own = own;
                        }
                    }
                    Step::Move(at) => self.place_carried(id, carry.parent, at, parent_at, None),
                    Step::MoveAgain(at, offset, turn) => {
                        self.place_carried(id, carry.parent, at, parent_at, Some((offset, turn)));
                    }
                }
            }
        }
    }

    /// Puts the carried child `id` where its parent's frame puts it (`at`), the parent
    /// standing at `parent_at`: the entity's pose, what is kept for it for the next pass
    /// (its own offset and turn when it moved itself too: `own`) and its cell in the spatial
    /// index. A place that is not in the world is not written: said once in `problems`, the
    /// child stays where it is and is no longer carried.
    fn place_carried(
        &mut self,
        id: EntityId,
        parent: EntityId,
        at: At,
        parent_at: At,
        own: Option<([f64; 3], Orientation)>,
    ) {
        if !at.in_the_world() {
            self.problem(format!(
                "entity {id}, a child of entity {parent}, cannot be carried: where its place \
                 in that entity's frame puts it is not a place in the world; it stays where it \
                 is and is no longer carried"
            ));
            self.carries.remove(&id);
            return;
        }
        if let Some(entity) = self.world.entity_mut(id) {
            entity.position = at.position;
            entity.set_orientation(at.turn);
        }
        if let Some(kept) = self.carries.get_mut(&id) {
            if let Some((offset, turn)) = own {
                kept.slot = None;
                kept.offset = offset;
                kept.turn = turn;
            }
            kept.parent_at = parent_at;
            kept.own = at;
        }
        // The index: where it is found from now on.
        if let Some(entity) = self.world.entity(id) {
            self.index.own().insert(&self.world, entity);
        }
    }

    /// The carried children in the state hash: each with its parent and where it stands, in
    /// id order, under a mark. Nothing when there are none, so a world without a child below
    /// a mover hashes as it did before.
    pub(crate) fn hash_carried(&self, hasher: &mut StateHasher) {
        if self.carries.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_CARRIED);
        hasher.write_u64(self.carries.len() as u64);
        for (id, carry) in &self.carries {
            hasher.write_u64(id.0);
            hasher.write_u64(carry.parent.0);
            if let Some(entity) = self.world.entity(*id) {
                for v in entity.position {
                    hasher.write_f64(v);
                }
                hasher.write_f64(entity.rotation_y_deg);
                hasher.write_f64(entity.pitch_deg);
                hasher.write_f64(entity.roll_deg);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Input;
    use crate::physics::VehicleInput;
    use gamecraft_world::Character;

    /// A box nothing meets.
    fn marker() -> gamecraft_world::Component {
        gamecraft_world::Component::Shape(gamecraft_world::Shape {
            solid: false,
            ..gamecraft_world::Shape::default()
        })
    }

    /// A flat world of 256 m.
    fn flat(name: &str) -> World {
        let mut world = World::new(name, 7);
        world.terrain = Some(gamecraft_world::Terrain {
            size_m: 256.0,
            cell_m: 4.0,
            source: gamecraft_world::TerrainSource::Flat { height_m: 0.0 },
            ..gamecraft_world::Terrain::default()
        });
        world
    }

    /// A flat world with a car of 1200 kg on four wheels at the origin: its entity.
    fn with_car(name: &str) -> (World, EntityId) {
        let mut world = flat(name);
        let car = world
            .add_entity(gamecraft_world::EntityDraft {
                name: "Car".into(),
                position: [0.0, 0.66, 0.0],
                components: vec![
                    gamecraft_world::Component::Shape(gamecraft_world::Shape {
                        kind: gamecraft_world::ShapeKind::Box,
                        size: [1.8, 0.6, 4.0],
                        ..gamecraft_world::Shape::default()
                    }),
                    gamecraft_world::Component::Body(gamecraft_world::Body::of_mass(1200.0)),
                    gamecraft_world::Component::Vehicle(car_vehicle()),
                ],
                ..gamecraft_world::EntityDraft::default()
            })
            .expect("a valid entity");
        world.validate().expect("a valid world");
        (world, car)
    }

    /// The car's vehicle: 4000 N of engine force, a drag of 40.
    fn car_vehicle() -> gamecraft_world::Vehicle {
        let wheel = |x: f64, z: f64| gamecraft_world::Wheel {
            drive: z > 0.0,
            steer: z < 0.0,
            ..gamecraft_world::Wheel::at([x, 0.0, z])
        };
        let mut vehicle = gamecraft_world::Vehicle::on(vec![
            wheel(-0.8, -1.3),
            wheel(0.8, -1.3),
            wheel(-0.8, 1.3),
            wheel(0.8, 1.3),
        ]);
        vehicle.engine_force_n = 4000.0;
        vehicle.drag = 40.0;
        vehicle
    }

    fn near(a: [f64; 3], b: [f64; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() <= 1e-9)
    }

    /// The place of `child` in the frame of `parent`, as both stand in the world.
    fn offset_of(world: &World, parent: EntityId, child: EntityId) -> [f64; 3] {
        let (Some(parent), Some(child)) = (world.entity(parent), world.entity(child)) else {
            panic!("both entities are in the world");
        };
        relative(
            parent.position,
            parent.orientation(),
            child.position,
            child.orientation(),
        )
        .0
    }

    #[test]
    fn a_box_on_a_driving_car_rides_at_its_offset() {
        let (mut world, car) = with_car("cars");
        let local = [0.5, 1.0, -1.0];
        let mirror = world
            .add_entity_under(
                gamecraft_world::EntityDraft {
                    name: "Mirror".into(),
                    position: local,
                    ..gamecraft_world::EntityDraft::default()
                },
                car,
            )
            .expect("a child below a body");
        let mut sim = Sim::new(world).expect("a valid world");
        assert_eq!(sim.carried_levels.to_vec(), vec![vec![mirror]]);
        assert_eq!(sim.carries.len(), 1);
        assert!(!sim.carries.get(&mirror).expect("measured").slot.is_some());
        let start = sim.world().entity(car).expect("the car").position;
        sim.set_vehicle_input(
            car,
            VehicleInput {
                throttle: 1.0,
                ..VehicleInput::default()
            },
        )
        .expect("the car takes an input");
        sim.step(150);
        let driven = sim.world().entity(car).expect("the car");
        assert!(
            driven.position[2] - start[2] < -5.0,
            "the car drove: {:?}",
            driven.position
        );
        // The mirror is where the car's frame puts its offset, within a nanometre.
        let where_it_is = offset_of(sim.world(), car, mirror);
        assert!(near(where_it_is, local), "{where_it_is:?}");
        sim.world().validate().expect("a valid document");
        // A turn: still at its offset, turned with the car.
        sim.set_vehicle_input(
            car,
            VehicleInput {
                throttle: 0.6,
                steer: 0.5,
                ..VehicleInput::default()
            },
        )
        .expect("the car takes an input");
        sim.step(90);
        let turned = sim.world().entity(car).expect("the car");
        assert!(
            turned.rotation_y_deg.abs() > 5.0,
            "{:?}",
            turned.orientation()
        );
        let where_it_is = offset_of(sim.world(), car, mirror);
        assert!(near(where_it_is, local), "{where_it_is:?}");
        sim.world().validate().expect("a valid document");
        // The same drive twice: the same state, to the bit.
        let (world, car) = with_car("cars");
        let mut world = world;
        let mirror_again = world
            .add_entity_under(
                gamecraft_world::EntityDraft {
                    name: "Mirror".into(),
                    position: local,
                    ..gamecraft_world::EntityDraft::default()
                },
                car,
            )
            .expect("a child below a body");
        let mut again = Sim::new(world).expect("a valid world");
        again
            .set_vehicle_input(
                car,
                VehicleInput {
                    throttle: 1.0,
                    ..VehicleInput::default()
                },
            )
            .expect("an input");
        again.step(150);
        again
            .set_vehicle_input(
                car,
                VehicleInput {
                    throttle: 0.6,
                    steer: 0.5,
                    ..VehicleInput::default()
                },
            )
            .expect("an input");
        again.step(90);
        assert_eq!(
            sim.world().entity(mirror).expect("the mirror"),
            again.world().entity(mirror_again).expect("the mirror")
        );
        assert_eq!(sim.state_hash(), again.state_hash());
    }

    #[test]
    fn a_take_over_mid_drive_leaves_the_carried_where_they_were() {
        // A take-over of a change (an entity elsewhere moved) and a whole one, on the same
        // tick of the same drive: the same state, to the bit, and the mirror still at its
        // offset in the car's frame, before and after.
        let (world, car) = with_car("cars");
        let mut world = world;
        let mirror = world
            .add_entity_under(
                gamecraft_world::EntityDraft {
                    name: "Mirror".into(),
                    position: [0.5, 1.0, -1.0],
                    ..gamecraft_world::EntityDraft::default()
                },
                car,
            )
            .expect("a child below a body");
        let bystander = world
            .add_entity(gamecraft_world::EntityDraft {
                name: "Post".into(),
                position: [20.0, 0.0, 20.0],
                ..gamecraft_world::EntityDraft::default()
            })
            .expect("valid");
        let drive = |sim: &mut Sim| {
            sim.set_vehicle_input(
                car,
                VehicleInput {
                    throttle: 1.0,
                    ..VehicleInput::default()
                },
            )
            .expect("an input");
        };
        let mut listed = Sim::new(world.clone()).expect("a valid world");
        let mut whole = Sim::new(world).expect("a valid world");
        for sim in [&mut listed, &mut whole] {
            drive(sim);
            sim.step(90);
            assert!(
                near(offset_of(sim.world(), car, mirror), [0.5, 1.0, -1.0]),
                "driving"
            );
        }
        let mut changed = listed.world().clone();
        changed.entity_mut(bystander).expect("the post").position = [21.0, 0.0, 20.0];
        listed.replace_world(changed).expect("a valid change");
        let mut changed = whole.world().clone();
        changed.entity_mut(bystander).expect("the post").position = [21.0, 0.0, 20.0];
        whole
            .replace_world_whole(changed)
            .expect("the same change, taken over whole");
        for sim in [&mut listed, &mut whole] {
            drive(sim);
            sim.step(90);
        }
        for id in [car, mirror] {
            let a = listed.world().entity(id).expect("there");
            let b = whole.world().entity(id).expect("there");
            assert_eq!(a, b, "the whole take-over agrees, to the bit");
        }
        assert_eq!(listed.state_hash(), whole.state_hash());
        assert_eq!(listed.carries, whole.carries);
        for sim in [&listed, &whole] {
            assert!(
                near(offset_of(sim.world(), car, mirror), [0.5, 1.0, -1.0]),
                "after the take-over"
            );
        }
    }

    #[test]
    fn a_child_of_a_walking_character_is_carried_and_keeps_its_own_walk() {
        let mut world = flat("walk");
        let walker = world
            .add_entity(gamecraft_world::EntityDraft {
                name: "Walker".into(),
                components: vec![gamecraft_world::Component::Character(Character::default())],
                ..gamecraft_world::EntityDraft::default()
            })
            .expect("valid");
        let rider = world
            .add_entity_under(
                gamecraft_world::EntityDraft {
                    name: "Rider".into(),
                    position: [1.2, 0.0, 0.0],
                    components: vec![gamecraft_world::Component::Character(Character::default())],
                    ..gamecraft_world::EntityDraft::default()
                },
                walker,
            )
            .expect("a character below a character");
        let bag = world
            .add_entity_under(
                gamecraft_world::EntityDraft {
                    name: "Bag".into(),
                    position: [-0.3, 1.0, 0.2],
                    components: vec![marker()],
                    ..gamecraft_world::EntityDraft::default()
                },
                rider,
            )
            .expect("a child below the rider");
        world.validate().expect("a valid world");
        let mut sim = Sim::new(world).expect("a valid world");
        // Two levels: the rider below the walker, the bag below the rider.
        assert_eq!(sim.carried_levels.to_vec(), vec![vec![rider], vec![bag]]);
        sim.set_input(
            walker,
            Input {
                forward: 1.0,
                ..Input::default()
            },
        )
        .expect("an input");
        sim.step(120);
        let went = sim.world().entity(walker).expect("the walker").position;
        assert!(went[2] < -1.0, "the walker walked: {went:?}");
        // Without an input of its own the rider rides, 1.2 m to the walker's right, and the
        // bag rides with the rider.
        assert!(near(offset_of(sim.world(), walker, rider), [1.2, 0.0, 0.0]));
        assert!(near(offset_of(sim.world(), rider, bag), [-0.3, 1.0, 0.2]));
        // The rider walks too: what it walks itself is kept in the walker's frame, as on a
        // moving walkway: it gets ahead by the distance it walked itself, stays 1.2 m to
        // the walker's right, and the bag rides with the rider.
        let (walker_from, rider_from) = (
            sim.world().entity(walker).expect("the walker").position,
            sim.world().entity(rider).expect("the rider").position,
        );
        sim.set_input(
            rider,
            Input {
                forward: 1.0,
                ..Input::default()
            },
        )
        .expect("an input");
        sim.step(120);
        let (walker_to, rider_to) = (
            sim.world().entity(walker).expect("the walker").position,
            sim.world().entity(rider).expect("the rider").position,
        );
        let (walker_went, rider_went) =
            (walker_from[2] - walker_to[2], rider_from[2] - rider_to[2]);
        assert!(
            rider_went > walker_went + 2.0,
            "the rider walked itself and rode: {rider_from:?} to {rider_to:?}"
        );
        let offset = offset_of(sim.world(), walker, rider);
        assert!(
            near(offset, [1.2, 0.0, -(rider_went - walker_went)]),
            "{offset:?}, the rider {rider_went} and the walker {walker_went}"
        );
        assert!(near(offset_of(sim.world(), rider, bag), [-0.3, 1.0, 0.2]));
        sim.world().validate().expect("a valid document");
        // An entity the world no longer has is dropped by the pass, without a panic.
        assert!(sim.world.remove_entity(rider).is_some());
        sim.carry_children();
        assert!(!sim.carries.contains_key(&rider));
        assert!(!sim.carries.contains_key(&bag));
    }

    #[test]
    fn a_prefabs_child_is_carried_as_that_child() {
        let mut world = flat("prefab");
        world
            .put_prefab(gamecraft_world::Prefab {
                id: "van".into(),
                name: "Van".into(),
                components: vec![
                    gamecraft_world::Component::Shape(gamecraft_world::Shape {
                        kind: gamecraft_world::ShapeKind::Box,
                        size: [1.8, 0.6, 4.0],
                        ..gamecraft_world::Shape::default()
                    }),
                    gamecraft_world::Component::Body(gamecraft_world::Body::of_mass(1200.0)),
                ],
                children: vec![gamecraft_world::PrefabChild {
                    name: "Flag".into(),
                    offset: [0.0, 1.5, 1.8],
                    rotation_y_deg: 0.0,
                    prefab: None,
                    components: vec![marker()],
                }],
            })
            .expect("a valid prefab");
        let placed = world
            .spawn_prefab("van", gamecraft_world::Spawn::default())
            .expect("placed");
        let (van, flag) = (placed.id, placed.children[0]);
        assert_eq!(world.entity(flag).expect("the flag").prefab_child, Some(0));
        let mut sim = Sim::new(world).expect("a valid world");
        assert_eq!(sim.carries.get(&flag).expect("carried").slot, Some(0));
        // The van is moved by a command between two ticks (its child follows, derived): the
        // flag is still that prefab child, and still carried as it.
        let mut moved = sim.world().clone();
        moved
            .place_entity_oriented(van, [5.0, 0.0, 5.0], Orientation::yaw(90.0))
            .expect("moved");
        sim.replace_world(moved).expect("a valid change");
        assert_eq!(sim.carries.get(&flag).expect("carried").slot, Some(0));
        let flag_at = sim.world().entity(flag).expect("the flag").position;
        assert!(near(flag_at, [6.8, 1.5, 5.0]), "{flag_at:?}");
        // The child edit of the instance: none, the flag stands where the prefab puts it.
        let text = sim.world().to_json().expect("a valid document");
        assert!(!text.contains("child_edits"), "{text}");
    }

    #[test]
    fn without_a_child_below_a_mover_nothing_is_carried_and_nothing_is_hashed() {
        let (world, car) = with_car("cars");
        let mut sim = Sim::new(world).expect("a valid world");
        assert!(sim.carries.is_empty());
        assert!(sim.carried_levels.is_empty());
        let before = sim.state_hash();
        sim.set_vehicle_input(
            car,
            VehicleInput {
                throttle: 1.0,
                ..VehicleInput::default()
            },
        )
        .expect("an input");
        sim.step(30);
        assert_ne!(sim.state_hash(), before, "the car drove");
        assert!(sim.carries.is_empty());
    }
}
