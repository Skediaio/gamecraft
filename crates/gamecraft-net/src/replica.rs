//! A replica: what a client is told of one entity that moves.
//!
//! The server's simulation is exact (`f64`); a replica is that state *quantised* to integers:
//! a position in millimetres, three angles in 65536ths of a turn, a velocity in centimetres a
//! second and a few flags. Integers make two things simple. A replica is compared with `==`,
//! so "the client holds what the server sent" is an equality a test can check bit for bit; and
//! the difference between two replicas is small integers, which the wire writes in a byte each
//! ([`Delta`]). A millimetre is the resolution over the whole range: a world tens of
//! kilometres wide costs a longer first record, never precision (AGENTS.md rule 8).
//!
//! Quantising is where hostile floating point ends: a NaN or an infinity becomes 0, and a
//! number beyond the range is clamped, so nothing non-finite reaches the wire.
//!
//! **A body that fell** (`docs/design/death.md`, *In a shared game*) is a character whose
//! record the server holds; while the body moves, its replica carries the frame of the box it
//! is drawn in: the position is the middle of the box, the angles are its turn as a rigid
//! body's are, and [`FLAG_LYING`] says so, with [`FLAG_SETTLING`] or [`FLAG_FLOATING`] for
//! which stage it is in. At rest the replica is a character's again (where its feet are, its
//! yaw): the pose it lies in travels once, reliably ([`crate::message::Message::Falls`]). A
//! character that stands carries no bit more than before.

use std::collections::BTreeMap;

use gamecraft_math::{DQuat, Orientation};
use gamecraft_sim::Sim;
use gamecraft_sim::collapse::FallStage;
use gamecraft_world::EntityId;

use crate::NetError;
use crate::wire::{Reader, Writer};

/// The furthest a replica can be from the origin, millimetres (a million kilometres): beyond
/// it a position is clamped, so the difference of two positions never overflows.
pub const MAX_POSITION_MM: i64 = 1_000_000_000_000;

/// The fastest a replica can move, centimetres a second (a thousand kilometres a second).
pub const MAX_VELOCITY_CMS: i32 = 100_000_000;

/// Millimetres in a metre.
const MM_PER_M: f64 = 1000.0;

/// Centimetres in a metre.
const CM_PER_M: f64 = 100.0;

/// Steps of an angle in a full turn.
const TURN_STEPS: f64 = 65536.0;

/// The character stands on something, or floats.
pub const FLAG_GROUNDED: u8 = 1;
/// The character swims.
pub const FLAG_SWIMMING: u8 = 2;
/// The rigid body is at rest.
pub const FLAG_SLEEPING: u8 = 4;
/// The character fell and its body moves: the position is the middle of the box it lies in and
/// the angles turn the box (sole to crown up its +Y, its chest out of its -Z), as a rigid
/// body's angles would ([`Replica::box_pose`]).
pub const FLAG_LYING: u8 = 8;
/// With [`FLAG_LYING`]: the body is one of the physics, settling, rather than swinging.
/// Neither: it swings.
pub const FLAG_SETTLING: u8 = 16;
/// With [`FLAG_LYING`]: deep water carries the body.
pub const FLAG_FLOATING: u8 = 32;

/// What kind of entity a replica is of: who moves it in the simulation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// A character: moved by an input record or a behaviour.
    Character,
    /// A rigid body: moved by the physics (a prop, a vehicle's body).
    Body,
}

impl Kind {
    /// The byte of this kind on the wire.
    pub fn code(self) -> u8 {
        match self {
            Kind::Character => 0,
            Kind::Body => 1,
        }
    }

    /// The kind of a byte of the wire, `None` for a byte no kind has.
    pub fn from_code(code: u8) -> Option<Kind> {
        match code {
            0 => Some(Kind::Character),
            1 => Some(Kind::Body),
            _ => None,
        }
    }
}

/// The replicated state of one entity, quantised.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Replica {
    /// Who moves the entity.
    pub kind: Kind,
    /// Where its base is, millimetres on the world axes.
    pub position_mm: [i64; 3],
    /// Its yaw, pitch and roll, each in 65536ths of a turn.
    pub rotation: [u16; 3],
    /// How fast it moves, centimetres a second on the world axes.
    pub velocity_cms: [i32; 3],
    /// [`FLAG_GROUNDED`], [`FLAG_SWIMMING`], [`FLAG_SLEEPING`].
    pub flags: u8,
}

/// Metres to millimetres: rounded, clamped to [`MAX_POSITION_MM`], 0 for a non-finite number.
pub fn quantise_mm(metres: f64) -> i64 {
    if !metres.is_finite() {
        return 0;
    }
    ((metres * MM_PER_M).round() as i64).clamp(-MAX_POSITION_MM, MAX_POSITION_MM)
}

/// Metres a second to centimetres a second: rounded, clamped to [`MAX_VELOCITY_CMS`], 0 for a
/// non-finite number.
pub fn quantise_cms(mps: f64) -> i32 {
    if !mps.is_finite() {
        return 0;
    }
    ((mps * CM_PER_M).round() as i32).clamp(-MAX_VELOCITY_CMS, MAX_VELOCITY_CMS)
}

/// Degrees to 65536ths of a turn, wrapped into one turn; 0 for a non-finite number.
pub fn quantise_turn(degrees: f64) -> u16 {
    if !degrees.is_finite() {
        return 0;
    }
    let turns = (degrees / 360.0).rem_euclid(1.0);
    // `turns` is in [0, 1]; a value that rounds up to a whole turn is the angle 0.
    ((turns * TURN_STEPS).round() as u32 % 65536) as u16
}

/// Millimetres back to metres.
pub fn mm_to_m(mm: i64) -> f64 {
    mm as f64 / MM_PER_M
}

/// Centimetres a second back to metres a second.
pub fn cms_to_mps(cms: i32) -> f64 {
    f64::from(cms) / CM_PER_M
}

/// 65536ths of a turn back to degrees, 0 to under 360.
pub fn turn_to_deg(turn: u16) -> f64 {
    f64::from(turn) * 360.0 / TURN_STEPS
}

impl Replica {
    /// The replica every first record is a difference from: at the origin, at rest.
    pub fn zero(kind: Kind) -> Replica {
        Replica {
            kind,
            position_mm: [0; 3],
            rotation: [0; 3],
            velocity_cms: [0; 3],
            flags: 0,
        }
    }

    /// A replica of exact state: a position in metres, yaw, pitch and roll in degrees and a
    /// velocity in metres a second.
    pub fn from_parts(
        kind: Kind,
        position: [f64; 3],
        angles_deg: [f64; 3],
        velocity_mps: [f64; 3],
        flags: u8,
    ) -> Replica {
        Replica {
            kind,
            position_mm: position.map(quantise_mm),
            rotation: angles_deg.map(quantise_turn),
            velocity_cms: velocity_mps.map(quantise_cms),
            flags,
        }
    }

    /// The position in metres.
    pub fn position(&self) -> [f64; 3] {
        self.position_mm.map(mm_to_m)
    }

    /// The box of a fallen body this replica carries ([`FLAG_LYING`]): where its middle is and
    /// how it is turned, as the simulation writes a pose (a unit quaternion `[x, y, z, w]`).
    /// `None` for a replica that carries none.
    pub fn box_pose(&self) -> Option<([f64; 3], [f64; 4])> {
        if self.flags & FLAG_LYING == 0 {
            return None;
        }
        let [yaw, pitch, roll] = self.rotation.map(turn_to_deg);
        let turn = Orientation {
            yaw_deg: yaw,
            pitch_deg: pitch,
            roll_deg: roll,
        }
        .quaternion();
        Some((self.position(), turn.to_array()))
    }

    /// Which stage of its fall the body is in, as the replica says it: `None` for a replica
    /// that carries no box (a character that stands, or a body at rest, whose pose travelled
    /// reliably).
    pub fn fall_stage(&self) -> Option<FallStage> {
        if self.flags & FLAG_LYING == 0 {
            return None;
        }
        Some(if self.flags & FLAG_FLOATING != 0 {
            FallStage::Floating
        } else if self.flags & FLAG_SETTLING != 0 {
            FallStage::Settling
        } else {
            FallStage::Falling
        })
    }

    /// Writes this replica whole: its kind and its difference from [`Replica::zero`].
    pub fn write_full(&self, w: &mut Writer) {
        w.u8(self.kind.code());
        Delta::between(&Replica::zero(self.kind), self).write(w);
    }

    /// Reads a replica [`Replica::write_full`] wrote.
    pub fn read_full(r: &mut Reader<'_>) -> Result<Replica, NetError> {
        let code = r.u8("record kind")?;
        let kind = Kind::from_code(code).ok_or_else(|| NetError::Malformed {
            what: "record kind",
            detail: format!("{code} is no kind; 0 is a character and 1 a rigid body"),
        })?;
        Ok(Delta::read(r)?.apply(&Replica::zero(kind)))
    }
}

/// The position changed.
const MASK_POSITION: u8 = 1;
/// The rotation changed.
const MASK_ROTATION: u8 = 2;
/// The velocity changed.
const MASK_VELOCITY: u8 = 4;
/// The flags changed.
const MASK_FLAGS: u8 = 8;
/// Every bit a mask may have.
const MASK_ALL: u8 = MASK_POSITION | MASK_ROTATION | MASK_VELOCITY | MASK_FLAGS;

/// The difference between two replicas of one entity: what changed, and by how much. On the
/// wire it is a byte saying which of the four groups follow, then only those; an entity that
/// moved a little costs a few bytes, and one that only turned does not pay for its position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Delta {
    mask: u8,
    position: [i64; 3],
    rotation: [i16; 3],
    velocity: [i64; 3],
    flags: u8,
}

impl Delta {
    /// The difference that turns `base` into `now`. The kind is not part of it: a record of
    /// another kind is sent whole.
    pub fn between(base: &Replica, now: &Replica) -> Delta {
        let mut delta = Delta {
            mask: 0,
            position: [0; 3],
            rotation: [0; 3],
            velocity: [0; 3],
            flags: 0,
        };
        if base.position_mm != now.position_mm {
            delta.mask |= MASK_POSITION;
            for ((out, was), is) in delta
                .position
                .iter_mut()
                .zip(base.position_mm.iter())
                .zip(now.position_mm.iter())
            {
                *out = is.wrapping_sub(*was);
            }
        }
        if base.rotation != now.rotation {
            delta.mask |= MASK_ROTATION;
            for ((out, was), is) in delta
                .rotation
                .iter_mut()
                .zip(base.rotation.iter())
                .zip(now.rotation.iter())
            {
                // The short way round: a turn from 359 to 1 degree is +2, not -358.
                *out = is.wrapping_sub(*was) as i16;
            }
        }
        if base.velocity_cms != now.velocity_cms {
            delta.mask |= MASK_VELOCITY;
            for ((out, was), is) in delta
                .velocity
                .iter_mut()
                .zip(base.velocity_cms.iter())
                .zip(now.velocity_cms.iter())
            {
                *out = i64::from(*is) - i64::from(*was);
            }
        }
        if base.flags != now.flags {
            delta.mask |= MASK_FLAGS;
            delta.flags = now.flags;
        }
        delta
    }

    /// Whether nothing changed.
    pub fn is_empty(&self) -> bool {
        self.mask == 0
    }

    /// `base` with this difference applied. Never fails: a difference that would leave the
    /// range (only a hostile sender writes one) is clamped into it.
    pub fn apply(&self, base: &Replica) -> Replica {
        let mut out = *base;
        if self.mask & MASK_POSITION != 0 {
            for (slot, d) in out.position_mm.iter_mut().zip(self.position.iter()) {
                *slot = slot
                    .saturating_add(*d)
                    .clamp(-MAX_POSITION_MM, MAX_POSITION_MM);
            }
        }
        if self.mask & MASK_ROTATION != 0 {
            for (slot, d) in out.rotation.iter_mut().zip(self.rotation.iter()) {
                *slot = slot.wrapping_add(*d as u16);
            }
        }
        if self.mask & MASK_VELOCITY != 0 {
            let max = i64::from(MAX_VELOCITY_CMS);
            for (slot, d) in out.velocity_cms.iter_mut().zip(self.velocity.iter()) {
                let v = i64::from(*slot).saturating_add(*d).clamp(-max, max);
                *slot = i32::try_from(v).unwrap_or(0);
            }
        }
        if self.mask & MASK_FLAGS != 0 {
            out.flags = self.flags;
        }
        out
    }

    /// Writes the mask and the groups it names.
    pub fn write(&self, w: &mut Writer) {
        w.u8(self.mask);
        if self.mask & MASK_POSITION != 0 {
            for d in self.position {
                w.var_i64(d);
            }
        }
        if self.mask & MASK_ROTATION != 0 {
            for d in self.rotation {
                w.var_i64(i64::from(d));
            }
        }
        if self.mask & MASK_VELOCITY != 0 {
            for d in self.velocity {
                w.var_i64(d);
            }
        }
        if self.mask & MASK_FLAGS != 0 {
            w.u8(self.flags);
        }
    }

    /// Reads a difference [`Delta::write`] wrote. It needs no base to be read, so a record
    /// whose base is missing can still be stepped over.
    pub fn read(r: &mut Reader<'_>) -> Result<Delta, NetError> {
        let mask = r.u8("record mask")?;
        if mask & !MASK_ALL != 0 {
            return Err(NetError::Malformed {
                what: "record mask",
                detail: format!(
                    "{mask:#04x} has bits no group has; the groups are position (1), rotation \
                     (2), velocity (4) and flags (8)"
                ),
            });
        }
        let mut delta = Delta {
            mask,
            position: [0; 3],
            rotation: [0; 3],
            velocity: [0; 3],
            flags: 0,
        };
        if mask & MASK_POSITION != 0 {
            for slot in delta.position.iter_mut() {
                *slot = r.var_i64("record position")?;
            }
        }
        if mask & MASK_ROTATION != 0 {
            for slot in delta.rotation.iter_mut() {
                let d = r.var_i64("record rotation")?;
                *slot = i16::try_from(d).map_err(|_| NetError::Malformed {
                    what: "record rotation",
                    detail: format!(
                        "a turn of {d} steps; an angle changes by -32768 to 32767 steps of a \
                         65536th of a turn"
                    ),
                })?;
            }
        }
        if mask & MASK_VELOCITY != 0 {
            for slot in delta.velocity.iter_mut() {
                *slot = r.var_i64("record velocity")?;
            }
        }
        if mask & MASK_FLAGS != 0 {
            delta.flags = r.u8("record flags")?;
        }
        Ok(delta)
    }
}

/// The replicas of a running simulation, by entity: every character and every rigid body, as
/// the tick left them. What moves is what replicates; an entity that is neither is part of the
/// document and travels as the commands that change it (`docs/design/networking.md`).
pub fn capture(sim: &Sim) -> BTreeMap<EntityId, Replica> {
    let mut out = BTreeMap::new();
    let world = sim.world();
    for (id, body) in sim.bodies() {
        let Some(entity) = world.entity(id) else {
            continue;
        };
        let mut flags = 0;
        if body.grounded {
            flags |= FLAG_GROUNDED;
        }
        if body.swimming {
            flags |= FLAG_SWIMMING;
        }
        // A body that fell travels in the box it is drawn in while it moves: its middle, its
        // turn as a rigid body's angles, and how it moves. At rest it is a character's again
        // (`docs/design/death.md`, *In a shared game*); the pose it lies in travels once.
        if let Some(fallen) = sim
            .fallen(id)
            .filter(|fallen| fallen.stage != FallStage::Resting)
        {
            let turn = Orientation::of_quaternion(DQuat::from_array(fallen.pose.rotation));
            flags |= FLAG_LYING;
            if fallen.stage == FallStage::Settling {
                flags |= FLAG_SETTLING;
            }
            if fallen.stage == FallStage::Floating {
                flags |= FLAG_FLOATING;
            }
            out.insert(
                id,
                Replica::from_parts(
                    Kind::Character,
                    fallen.pose.position,
                    [turn.yaw_deg, turn.pitch_deg, turn.roll_deg],
                    fallen.velocity.linear,
                    flags,
                ),
            );
            continue;
        }
        out.insert(
            id,
            Replica::from_parts(
                Kind::Character,
                entity.position,
                [entity.rotation_y_deg, entity.pitch_deg, entity.roll_deg],
                body.velocity,
                flags,
            ),
        );
    }
    for rigid in sim.rigid_bodies() {
        let Some(entity) = world.entity(rigid.id) else {
            continue;
        };
        let flags = if rigid.sleeping { FLAG_SLEEPING } else { 0 };
        out.entry(rigid.id).or_insert_with(|| {
            Replica::from_parts(
                Kind::Body,
                rigid.position,
                [entity.rotation_y_deg, entity.pitch_deg, entity.roll_deg],
                rigid.velocity_mps,
                flags,
            )
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use gamecraft_math::{DVec3, Rng};
    use gamecraft_sim::Sim;
    use gamecraft_world::{
        Character, Component, EntityDraft, Health, Terrain, TerrainSource, World,
    };

    fn random_replica(rng: &mut Rng) -> Replica {
        let kind = if rng.below(2) == 0 {
            Kind::Character
        } else {
            Kind::Body
        };
        // Mostly small worlds, sometimes the edge of the range.
        let span = if rng.below(8) == 0 { 2.0e9 } else { 2.0e4 };
        Replica::from_parts(
            kind,
            [
                rng.range(-span, span),
                rng.range(-500.0, 9000.0),
                rng.range(-span, span),
            ],
            [
                rng.range(-720.0, 720.0),
                rng.range(-180.0, 180.0),
                rng.range(-180.0, 180.0),
            ],
            [
                rng.range(-1200.0, 1200.0),
                rng.range(-90.0, 90.0),
                rng.range(-1200.0, 1200.0),
            ],
            rng.below(8) as u8,
        )
    }

    #[test]
    fn a_non_finite_number_never_reaches_a_replica() {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(quantise_mm(bad), 0);
            assert_eq!(quantise_cms(bad), 0);
            assert_eq!(quantise_turn(bad), 0);
        }
        assert_eq!(quantise_mm(1.0e300), MAX_POSITION_MM);
        assert_eq!(quantise_mm(-1.0e300), -MAX_POSITION_MM);
        assert_eq!(quantise_cms(1.0e300), MAX_VELOCITY_CMS);
        assert_eq!(quantise_cms(-1.0e300), -MAX_VELOCITY_CMS);
    }

    #[test]
    fn a_millimetre_is_kept_tens_of_kilometres_out() {
        let far = 40_000.0;
        assert_eq!(quantise_mm(far + 0.001) - quantise_mm(far), 1);
        assert_eq!(mm_to_m(quantise_mm(12_345.678)), 12_345.678);
    }

    #[test]
    fn an_angle_wraps_into_one_turn() {
        assert_eq!(quantise_turn(0.0), 0);
        assert_eq!(quantise_turn(360.0), 0);
        assert_eq!(quantise_turn(-360.0), 0);
        assert_eq!(quantise_turn(180.0), 32768);
        assert_eq!(quantise_turn(-90.0), quantise_turn(270.0));
        assert_eq!(quantise_turn(359.9999), 0);
        assert_eq!(turn_to_deg(quantise_turn(90.0)), 90.0);
    }

    #[test]
    fn a_turn_through_north_is_the_short_way() {
        let mut a = Replica::zero(Kind::Character);
        let mut b = a;
        a.rotation[0] = quantise_turn(359.0);
        b.rotation[0] = quantise_turn(1.0);
        let delta = Delta::between(&a, &b);
        let mut w = Writer::new();
        delta.write(&mut w);
        // The mask, a two-byte yaw (364 steps) and a byte each for pitch and roll.
        assert_eq!(w.len(), 5);
        assert_eq!(delta.apply(&a), b);
    }

    #[test]
    fn a_difference_applied_to_its_base_is_the_replica() {
        let mut rng = Rng::new(20_261_209);
        for _ in 0..5000 {
            let base = random_replica(&mut rng);
            let mut now = random_replica(&mut rng);
            now.kind = base.kind;
            let delta = Delta::between(&base, &now);
            let mut w = Writer::new();
            delta.write(&mut w);
            let bytes = w.into_bytes();
            let mut r = Reader::new(&bytes);
            let read = Delta::read(&mut r).unwrap();
            r.finish("delta").unwrap();
            assert_eq!(read, delta);
            assert_eq!(read.apply(&base), now);
        }
    }

    #[test]
    fn a_whole_record_comes_back_as_it_went() {
        let mut rng = Rng::new(7);
        for _ in 0..2000 {
            let replica = random_replica(&mut rng);
            let mut w = Writer::new();
            replica.write_full(&mut w);
            let bytes = w.into_bytes();
            let mut r = Reader::new(&bytes);
            assert_eq!(Replica::read_full(&mut r).unwrap(), replica);
            r.finish("record").unwrap();
        }
    }

    #[test]
    fn an_unchanged_replica_is_one_byte() {
        let mut rng = Rng::new(3);
        let replica = random_replica(&mut rng);
        let delta = Delta::between(&replica, &replica);
        assert!(delta.is_empty());
        let mut w = Writer::new();
        delta.write(&mut w);
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn a_step_of_a_walk_is_a_few_bytes() {
        // A character walking 1.5 m/s north-east for a twentieth of a second.
        let base = Replica::from_parts(
            Kind::Character,
            [5210.0, 31.5, -7733.25],
            [45.0, 0.0, 0.0],
            [1.06, 0.0, -1.06],
            FLAG_GROUNDED,
        );
        let now = Replica::from_parts(
            Kind::Character,
            [5210.053, 31.5, -7733.303],
            [45.0, 0.0, 0.0],
            [1.06, 0.0, -1.06],
            FLAG_GROUNDED,
        );
        let mut w = Writer::new();
        Delta::between(&base, &now).write(&mut w);
        // The mask and three one-byte steps.
        assert_eq!(w.len(), 4);
        let mut w = Writer::new();
        now.write_full(&mut w);
        // Whole, kilometres from the origin: under thirty-two bytes.
        assert!(w.len() < 32, "{}", w.len());
    }

    #[test]
    fn a_bad_kind_a_bad_mask_and_a_wild_turn_are_errors() {
        assert!(matches!(
            Replica::read_full(&mut Reader::new(&[9, 0])),
            Err(NetError::Malformed { .. })
        ));
        assert!(matches!(
            Delta::read(&mut Reader::new(&[0xf0])),
            Err(NetError::Malformed { .. })
        ));
        let mut w = Writer::new();
        w.u8(MASK_ROTATION);
        w.var_i64(40_000);
        w.var_i64(0);
        w.var_i64(0);
        assert!(matches!(
            Delta::read(&mut Reader::new(w.as_bytes())),
            Err(NetError::Malformed { .. })
        ));
    }

    #[test]
    fn a_hostile_difference_is_clamped_into_the_range() {
        let base = Replica::zero(Kind::Body);
        let mut w = Writer::new();
        w.u8(MASK_POSITION | MASK_VELOCITY);
        for _ in 0..3 {
            w.var_i64(i64::MAX);
        }
        for _ in 0..3 {
            w.var_i64(i64::MIN);
        }
        let delta = Delta::read(&mut Reader::new(w.as_bytes())).unwrap();
        let out = delta.apply(&base);
        assert_eq!(out.position_mm, [MAX_POSITION_MM; 3]);
        assert_eq!(out.velocity_cms, [-MAX_VELOCITY_CMS; 3]);
    }

    /// A flat world with one character that has `collapse`, standing at the origin, one tick
    /// in.
    fn live_man() -> (Sim, EntityId) {
        let mut world = World::new("replica", 11);
        world.terrain = Some(Terrain {
            size_m: 64.0,
            cell_m: 4.0,
            source: TerrainSource::Flat { height_m: 0.0 },
            ..Terrain::default()
        });
        let id = world
            .add_entity(EntityDraft {
                name: "man".into(),
                position: [0.0; 3],
                components: vec![
                    Component::Character(Character::falling()),
                    Component::Health(Health {
                        max: 100.0,
                        current: 100.0,
                        armor: 0.0,
                        blood_volume_ml: None,
                        bleed_down_share: None,
                        incapacitation: None,
                    }),
                ],
                ..EntityDraft::default()
            })
            .unwrap();
        let mut sim = Sim::new(world).unwrap();
        sim.step(1);
        (sim, id)
    }

    /// Downs it by a command, as `entity.set_component` does.
    fn dead(sim: &mut Sim, id: EntityId) {
        let mut next = sim.world().clone();
        next.entity_mut(id)
            .unwrap()
            .set_component(Component::Health(Health {
                max: 100.0,
                current: 0.0,
                armor: 0.0,
                blood_volume_ml: None,
                bleed_down_share: None,
                incapacitation: None,
            }));
        sim.replace_world(next).unwrap();
    }

    fn one(sim: &Sim, id: EntityId) -> Replica {
        let mut replicas = capture(sim);
        replicas.remove(&id).expect("the character replicates")
    }

    #[test]
    fn a_character_that_stands_replicates_as_it_did() {
        let (mut sim, id) = live_man();
        sim.step(5);
        let now = one(&sim, id);
        let entity = sim.world().entity(id).unwrap();
        assert_eq!(
            now,
            Replica::from_parts(
                Kind::Character,
                entity.position,
                [entity.rotation_y_deg, 0.0, 0.0],
                sim.body(id).unwrap().velocity,
                FLAG_GROUNDED,
            )
        );
        assert_eq!(now.flags & (FLAG_LYING | FLAG_SETTLING | FLAG_FLOATING), 0);
        assert!(now.box_pose().is_none());
        assert!(now.fall_stage().is_none());
        // Standing still, nothing of it travels: the same one byte as before.
        sim.step(3);
        let mut w = Writer::new();
        Delta::between(&now, &one(&sim, id)).write(&mut w);
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn a_body_that_falls_travels_in_its_box_while_it_moves_and_as_a_character_at_rest() {
        let (mut sim, id) = live_man();
        dead(&mut sim, id);
        let mut last = one(&sim, id);
        let (mut swung, mut settled, mut rested) = (false, false, false);
        let mut most_bytes = 0;
        let mut bytes_all = 0;
        let mut still = 0;
        for _ in 0..900 {
            sim.step(3);
            let record = sim.fallen(id).expect("it fell").clone();
            let now = one(&sim, id);
            let mut w = Writer::new();
            Delta::between(&last, &now).write(&mut w);
            let entity = sim.world().entity(id).unwrap();
            if record.stage == FallStage::Resting {
                assert_eq!(
                    now.flags & (FLAG_LYING | FLAG_SETTLING | FLAG_FLOATING),
                    0,
                    "a body at rest is a character's replica again"
                );
                assert_eq!(now.position_mm, entity.position.map(quantise_mm));
                assert_eq!(now.rotation, [quantise_turn(entity.rotation_y_deg), 0, 0]);
                assert!(now.box_pose().is_none());
                assert!(now.fall_stage().is_none());
                if rested {
                    assert_eq!(w.len(), 1, "nothing once it rests");
                }
                rested = true;
            } else {
                assert_eq!(
                    now.flags & FLAG_LYING,
                    FLAG_LYING,
                    "{}",
                    record.stage.name()
                );
                assert_eq!(now.fall_stage(), Some(record.stage));
                assert_eq!(now.position_mm, record.pose.position.map(quantise_mm));
                assert_eq!(now.velocity_cms, record.velocity.linear.map(quantise_cms));
                // The box comes back: its middle to a millimetre, its axes to a step of a turn.
                let (at, turn) = now.box_pose().expect("the box");
                assert_eq!(at.map(quantise_mm), record.pose.position.map(quantise_mm));
                let (want, got) = (
                    DQuat::from_array(record.pose.rotation),
                    DQuat::from_array(turn),
                );
                for axis in [DVec3::Y, DVec3::NEG_Z, DVec3::X] {
                    assert!(
                        (got * axis - want * axis).length() < 1e-4,
                        "{} against {}",
                        got * axis,
                        want * axis
                    );
                }
                most_bytes = most_bytes.max(w.len());
                bytes_all += w.len();
                swung |= record.stage == FallStage::Falling;
                settled |= record.stage == FallStage::Settling;
            }
            last = now;
            if rested {
                still += 1;
                if still >= 10 {
                    break;
                }
            }
            if still >= 10 {
                break;
            }
        }
        assert!(swung, "it swung");
        assert!(rested, "it came to rest");
        eprintln!(
            "a falling body: most {} bytes in three ticks, {} over the fall; settling seen: \
             {settled}",
            most_bytes, bytes_all
        );
        // Little while it falls: a tenth of a packet's budget, a body.
        assert!(most_bytes <= 64, "{}", most_bytes);
    }

    #[test]
    fn a_replica_s_angles_carry_the_turn_of_a_box() {
        let mut rng = Rng::new(20_261_227);
        for _ in 0..4000 {
            let lying = rng.below(2) == 0;
            let angles = [
                rng.range(0.0, 360.0),
                if lying {
                    (if rng.below(2) == 0 { 90.0 } else { -90.0 }) + rng.range(-20.0, 20.0)
                } else {
                    rng.range(-90.0, 90.0)
                },
                rng.range(-180.0, 180.0),
            ];
            let want = Orientation {
                yaw_deg: angles[0],
                pitch_deg: angles[1],
                roll_deg: angles[2],
            }
            .quaternion();
            let replica = Replica::from_parts(
                Kind::Character,
                [1.0, 0.2, -3.0],
                angles,
                [0.0; 3],
                FLAG_GROUNDED | FLAG_LYING,
            );
            let (at, turn) = replica.box_pose().expect("it carries a box");
            assert_eq!(at, [1.0, 0.2, -3.0]);
            let got = DQuat::from_array(turn);
            assert!((got.length() - 1.0).abs() < 1e-9);
            for axis in [DVec3::Y, DVec3::NEG_Z, DVec3::X] {
                assert!(
                    (got * axis - want * axis).length() < 2e-4,
                    "{angles:?}: {} against {}",
                    got * axis,
                    want * axis
                );
            }
            assert_eq!(replica.fall_stage(), Some(FallStage::Falling));
        }
    }

    #[test]
    fn a_replica_with_any_bits_and_angles_gives_a_box_that_is_a_turn_or_none() {
        let mut rng = Rng::new(99);
        for _ in 0..2000 {
            let mut replica = random_replica(&mut rng);
            replica.flags = rng.below(256) as u8;
            if let Some((at, turn)) = replica.box_pose() {
                assert!(at.iter().all(|v| v.is_finite()));
                assert!((DQuat::from_array(turn).length() - 1.0).abs() < 1e-9);
            } else {
                assert_eq!(replica.flags & FLAG_LYING, 0);
                assert!(replica.fall_stage().is_none());
            }
        }
    }
}
