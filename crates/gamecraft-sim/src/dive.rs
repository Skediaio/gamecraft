//! Diving and breath (`docs/design/water.md`, *Diving and breath*): a swimmer goes under the
//! surface, spends its breath there and drowns when it is spent. Built 2026-12-08. Since
//! 2026-12-09 the breath is every character's whose head is under water, a wader's as a
//! diver's, with the `swim` block or without.
//!
//! - **A diver is a swimmer whose feet are below the level it floats at.** There the water is
//!   ground to it from the bed up to that level: it goes down while it holds the crouch input
//!   (`stance: "crouch"`, or `stance_adjust` down), up while it holds `jump`, and up more
//!   slowly with neither, a body full of air being buoyant ([`way`]); never below the bed and
//!   never above the level, where it floats as before. The motion is the motion's own
//!   ([`crate::motion`]): where a diver is, is its position alone.
//! - **A head under water starts the breath** ([`Diver`]): the head is where the eye is by
//!   the character's stance and size ([`Sim::eye`]). A record is kept from the tick the eye
//!   of a character on its feet goes under the surface ([`crate::EventKind::Dived`]) until
//!   the breath is whole again: how much is left and whether the eye is under. It wades,
//!   swims or dives: a short character in its deepest wading water and a tall one crouched
//!   in waist-deep water drown as a diver does. Under water and on its feet, the character
//!   spends [`crate::DT`] seconds of breath a tick, `breath_s` in all (the block's number,
//!   the block on or off; [`gamecraft_world::SWIM_BREATH_DEFAULT_S`] without one); with none
//!   left it loses [`DROWN_DAMAGE_PER_S`] health a second by the health every wound goes
//!   through, and when its health is used up it goes down by drowning, as a diver does. Out
//!   of the water ([`crate::EventKind::Surfaced`]) the breath comes back, the whole of it in
//!   [`BREATH_RECOVER_S`]. A character that is down spends none and drowns not: it rises as
//!   any body without an input and lives on its clock. The water is asked of every character
//!   on its feet and of every one that keeps a breath, never of a body that was down before
//!   its head went under ([`Sim::dive_tick`]).
//! - **A body that is down floats at the surface** ([`DROWNED_FLOAT_DEPTH_M`], built
//!   2026-12-09). In deep water the water is ground to it at the surface less that depth,
//!   block or none: it lies there with its chest at the surface, where a body hanging at its
//!   `float_depth_m` kept its head a metre and a half under. It rises to that level at
//!   [`DIVE_BUOYANCY_MPS`] from wherever it went down, never in one tick, and a flow carries
//!   it along as it carries a swimmer. Only a body that is down: every other character in
//!   the water moves as it did, and a world without one keeps its hashes.
//! - **It shows, and it hashes only where it is.** `sim.state` and `entity.get` say of a
//!   character under water how deep its eye is and how much breath it has left
//!   ([`Sim::diving`]), the HUD
//!   reads `breath.share` and `breath.under`, and the state hash writes the record only
//!   while there is one ([`Sim::hash_divers`]): every world where nobody goes under water
//!   hashes as it did.
//!
//! Pure: a tick of the breath is [`tick`], a function of its arguments.

use gamecraft_math::StateHasher;
use gamecraft_world::{Entity, EntityId, Swim};

use crate::events::{Cause, EventKind};
use crate::{DT, Input, Sim, Stance};

/// How fast a diver goes down while it holds the crouch input and up while it holds `jump`,
/// metres per second. An **estimate**.
pub const DIVE_SPEED_MPS: f64 = 1.0;
/// How fast a diver rises with neither input, metres per second: a body full of air is
/// buoyant. An **estimate**.
pub const DIVE_BUOYANCY_MPS: f64 = 0.5;
/// How long a spent breath takes to come back whole at the surface, seconds, whatever its
/// size: as long as the held breath of a shot takes ([`crate::weapon::BREATH_RECOVER_S`]).
pub const BREATH_RECOVER_S: f64 = 6.0;
/// The health a character out of breath loses per second under water, through the health
/// every wound goes by: a default character (100) goes down after ten seconds. An
/// **estimate**.
pub const DROWN_DAMAGE_PER_S: f64 = 10.0;
/// How deep under the surface a body that is down lies in deep water, metres: a named depth,
/// not the `float_depth_m` a living body hangs at. A body that is down is drawn lying on its
/// side with the middle of it a `radius_m` over its base, so at this depth its chest is at
/// the surface: it floats, a body in the water and not under it. An **estimate** (a default
/// character's `radius_m`).
pub const DROWNED_FLOAT_DEPTH_M: f64 = 0.3;

/// What keeps a character that finds itself below the level it floats at from floating up to
/// it in the tick ([`crate::motion::Surroundings::step`]): it is a diver, or it is down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Under {
    /// Its eye was under water at the end of the last tick: a diver, which goes where its
    /// input asks.
    pub diver: bool,
    /// It is down: it rises at [`DIVE_BUOYANCY_MPS`] from wherever it went down, never in a
    /// tick, and floats where a body lying in the water does.
    pub down: bool,
}

/// The mark of the divers in the state hash: written only where there is any.
pub(crate) const HASH_MARK_DIVER: u64 = 0xD17E_D17E_B0EA_7001;

/// The breath of a character under water, a diver's or a wader's: state of the simulation,
/// not of the document, kept from the tick its eye went under water until its breath is
/// whole again ([`Sim::divers`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Diver {
    /// The breath left, seconds, 0 to the character's breath.
    pub(crate) left_s: f64,
    /// Whether the eye was under the surface at the end of the last tick.
    pub(crate) under: bool,
    /// The water area the eye was last under: what the `surfaced` event names.
    pub(crate) water: EntityId,
}

/// What is said of a character under water, a diver's or a wader's ([`Sim::diving`]): how
/// deep its eye is and how much breath it has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Diving {
    /// How deep its eye is under the surface, metres: 0 at the surface and out of the water.
    pub eye_depth_m: f64,
    /// Whether its eye is under the surface now.
    pub under: bool,
    /// The breath it has left, seconds.
    pub left_s: f64,
    /// How long its breath is, seconds: the block's `breath_s`, the block on or off, or the
    /// engine's without one.
    pub breath_s: f64,
    /// The share of its breath it has left, 0 to 1: what the HUD's `breath.share` reads.
    pub share: f64,
}

/// What one tick made of a diver's breath ([`tick`]).
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Spent {
    /// The record to keep: `None` when the eye is out of the water and the breath is whole.
    pub(crate) record: Option<Diver>,
    /// The water area the eye went under in this tick.
    pub(crate) dived: Option<EntityId>,
    /// The water area the eye came out of in this tick.
    pub(crate) surfaced: Option<EntityId>,
    /// The health the tick took: under water, on its feet, with no breath left.
    pub(crate) damage: Option<f64>,
}

/// The way a diver goes, metres per second (down is negative): down while it holds the
/// crouch input, up while it holds `jump`, and up more slowly with neither, a body full of
/// air being buoyant. Both held is up, as a `jump` held with a crouch asked for stands a
/// body up ([`Sim::stand_to_jump`]). A character without an input (one that is down) rises.
pub(crate) fn way(input: Option<&Input>) -> f64 {
    match input {
        Some(i) if i.jump => DIVE_SPEED_MPS,
        Some(i) if i.stance == Stance::Crouch || i.stance_adjust < 0 => -DIVE_SPEED_MPS,
        _ => DIVE_BUOYANCY_MPS,
    }
}

/// One tick of the breath of a character under water. `was` is its record (none: it was not
/// under water
/// with a breath to get back), `capacity` its breath in seconds, `water` the area its eye is
/// under now (none: its eye is out of the water) and `down` whether the character is down.
/// What came of the tick, with the edges: the water the eye went under or came out of.
pub(crate) fn tick(
    was: Option<Diver>,
    capacity: f64,
    water: Option<EntityId>,
    down: bool,
) -> Spent {
    let mut out = Spent::default();
    let Some(water) = water else {
        let Some(mut record) = was else {
            return out;
        };
        // Out of the water: said once, naming the area it was under.
        if record.under {
            out.surfaced = Some(record.water);
        }
        record.under = false;
        // The breath comes back, the whole of it in `BREATH_RECOVER_S`; whole, it keeps no
        // record.
        record.left_s = (record.left_s + capacity / BREATH_RECOVER_S * DT).min(capacity);
        out.record = (record.left_s < capacity).then_some(record);
        return out;
    };
    let mut record = was.unwrap_or(Diver {
        left_s: capacity,
        under: false,
        water,
    });
    // Under water: said once a dive, naming the area it is under.
    if !record.under {
        out.dived = Some(water);
    }
    record.under = true;
    record.water = water;
    // A character that is down spends no breath and drowns not.
    if !down {
        if record.left_s > 0.0 {
            record.left_s = (record.left_s - DT).max(0.0);
        } else {
            out.damage = Some(DROWN_DAMAGE_PER_S * DT);
        }
    }
    out.record = Some(record);
    out
}

impl Sim {
    /// How long the character `id` holds its breath under water, seconds: the `breath_s` of
    /// its `swim` block, the block on or off (the block is where the number lives, and
    /// `enabled` only says whether it swims), and [`gamecraft_world::SWIM_BREATH_DEFAULT_S`]
    /// without one ([`dive`] docs). `None` for anything that is not a character.
    pub(crate) fn breath_capacity(&self, id: EntityId) -> Option<f64> {
        let character = self.world.entity(id)?.character()?;
        Some(character.swim.as_ref().map_or(
            gamecraft_world::SWIM_BREATH_DEFAULT_S,
            Swim::breath_capacity,
        ))
    }

    /// The water area the head of the character `id` is under: where its eye is by its stance
    /// and size ([`Sim::eye`]), and the surface that counts at its eye lies at or above it,
    /// over ground that lies below it ([`crate::water::Waters::submerged`]). `None` in the
    /// air and for anything that is not a character.
    pub(crate) fn eye_under(&self, id: EntityId) -> Option<EntityId> {
        let eye = self.eye(id)?;
        self.water
            .submerged(eye, self.heights.as_deref())
            .map(|area| area.entity)
    }

    /// What is said of the character `id` under water, a diver's or a wader's: how deep its
    /// eye is under the surface and how much breath it has left, from the tick its head went
    /// under water until its breath is whole again ([`dive`] docs). `None` while it keeps no
    /// breath: a character whose head did not go under, and one whose breath is back.
    pub fn diving(&self, id: EntityId) -> Option<Diving> {
        let record = self.divers.get(&id)?;
        let breath_s = self
            .breath_capacity(id)
            .unwrap_or(gamecraft_world::SWIM_BREATH_DEFAULT_S);
        // How deep its eye is under the surface that counts there: nothing out of the water.
        let under = self.eye(id).and_then(|eye| {
            let [_, eye_y, _] = eye;
            self.water
                .submerged(eye, self.heights.as_deref())
                .map(|area| area.level - eye_y)
        });
        Some(Diving {
            under: under.is_some(),
            eye_depth_m: under.unwrap_or(0.0).max(0.0),
            left_s: record.left_s,
            breath_s,
            share: (record.left_s / breath_s).clamp(0.0, 1.0),
        })
    }

    /// One tick of the breath of every character ([`dive`] docs), in id order, after they
    /// moved: whose head went under water or came out, and what a spent breath cost through
    /// the health. The events of it.
    ///
    /// **The water is asked of the head of every character on its feet**, wading, swimming or
    /// diving, with the `swim` block or without, **and of every character that keeps a
    /// breath**, so that what it spent comes back. Never of a character that is down and
    /// keeps none: it has no breath to spend, and nothing is said of a body lying in the
    /// water. A character that is down spends no breath and drowns not, as before. Nothing
    /// in a world without water and without a breath to get back; and a character whose head
    /// stays over the water keeps no record, says no event and is not written in the hash, so
    /// every world where no head goes under reads and hashes as it did.
    pub(crate) fn dive_tick(&mut self, tick_of_sim: u64) -> Vec<EventKind> {
        if self.characters.is_empty() || (self.water.is_empty() && self.divers.is_empty()) {
            return Vec::new();
        }
        let mut events = Vec::new();
        // By place in the list, which nothing here changes: the characters are not copied
        // out of it tick after tick.
        let mut at = 0;
        while let Some(&id) = self.characters.get(at) {
            at += 1;
            let Some(capacity) = self.breath_capacity(id) else {
                // Not a character: no breath of its own to get back.
                self.divers.remove(&id);
                continue;
            };
            let was = self.divers.get(&id).copied();
            let down = self.world.entity(id).is_some_and(Entity::is_down);
            let water = if down && was.is_none() {
                None
            } else {
                self.eye_under(id)
            };
            if was.is_none() && water.is_none() {
                continue;
            }
            let spent = tick(was, capacity, water, down);
            match spent.record {
                Some(record) => {
                    self.divers.insert(id, record);
                }
                None => {
                    self.divers.remove(&id);
                }
            }
            if let Some(water) = spent.dived {
                events.push(EventKind::Dived {
                    who: id,
                    target: water,
                });
            }
            if let Some(water) = spent.surfaced {
                events.push(EventKind::Surfaced {
                    who: id,
                    target: water,
                });
            }
            // Out of breath under water: the health every wound goes by. Nothing for a
            // character without a `health` or one that is down already; one whose health is
            // used up goes down as one that bled out does (`delayed`: no hit downed it), and
            // the event says the water did it.
            if let Some(lost) = spent.damage {
                let down_now = {
                    let Some(health) = self.world.entity_mut(id).and_then(Entity::health_mut)
                    else {
                        continue;
                    };
                    if health.is_down() {
                        continue;
                    }
                    health.current = (health.current - lost).max(0.0);
                    health.is_down()
                };
                if down_now {
                    self.goes_down(id, id, None, tick_of_sim);
                    events.push(EventKind::Down {
                        who: id,
                        target: id,
                        zone: None,
                        delayed: true,
                        cause: Some(Cause::Drowning),
                    });
                }
            }
        }
        events
    }

    /// The breath of every character under water, in id order, written only while there is
    /// any: a world where no head goes under water hashes as it did ([`dive`] docs).
    pub(crate) fn hash_divers(&self, hasher: &mut StateHasher) {
        if self.divers.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_DIVER);
        hasher.write_u64(self.divers.len() as u64);
        for (id, diver) in &self.divers {
            hasher.write_u64(id.0);
            hasher.write_f64(diver.left_s);
            hasher.write_bool(diver.under);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_diver_goes_down_by_the_crouch_and_up_by_the_jump() {
        let crouch = Input {
            stance: Stance::Crouch,
            ..Input::default()
        };
        assert_eq!(way(Some(&crouch)), -DIVE_SPEED_MPS);
        let adjust = Input {
            stance_adjust: -1,
            ..Input::default()
        };
        assert_eq!(way(Some(&adjust)), -DIVE_SPEED_MPS);
        // Both held: up, as the jump stands a crouched body up.
        let both = Input {
            jump: true,
            stance: Stance::Crouch,
            stance_adjust: -1,
            ..Input::default()
        };
        assert_eq!(way(Some(&both)), DIVE_SPEED_MPS);
        // Neither, a prone ask or a stance step up: buoyant.
        assert_eq!(way(Some(&Input::default())), DIVE_BUOYANCY_MPS);
        let prone = Input {
            stance: Stance::Prone,
            stance_adjust: 1,
            ..Input::default()
        };
        assert_eq!(way(Some(&prone)), DIVE_BUOYANCY_MPS);
        // No input (a character that is down): buoyant too, and never faster than a jump
        // brings it up.
        assert_eq!(way(None), DIVE_BUOYANCY_MPS);
        assert!(
            DIVE_BUOYANCY_MPS
                < way(Some(&Input {
                    jump: true,
                    ..Input::default()
                }))
        );
    }

    #[test]
    fn the_breath_is_spent_under_water_and_comes_back_whole_in_its_time() {
        let pond = EntityId(7);
        // Out of the water with no record: nothing.
        assert_eq!(tick(None, 30.0, None, false), Spent::default());
        // The first tick under: a record with the whole breath less this tick, and `dived`.
        let first = tick(None, 10.0, Some(pond), false);
        assert_eq!(first.dived, Some(pond));
        assert!(first.surfaced.is_none() && first.damage.is_none());
        let under = first.record.expect("a record");
        assert!(under.under && under.water == pond);
        assert!(
            (under.left_s - (10.0 - DT)).abs() < 1e-12,
            "{}",
            under.left_s
        );
        // Said once: the next ticks under are no dive again.
        let next = tick(Some(under), 10.0, Some(pond), false);
        assert!(next.dived.is_none() && next.surfaced.is_none());
        // Ten seconds of ticks spend ten seconds of breath; the first tick after that takes
        // health, and every tick under after it.
        let mut record = Some(under);
        let mut ticks = 1;
        let mut damage = None;
        while damage.is_none() && ticks < 700 {
            let spent = tick(record, 10.0, Some(pond), false);
            damage = spent.damage;
            record = spent.record;
            ticks += 1;
        }
        assert!(
            (600..=601).contains(&ticks),
            "ten seconds of ticks, to the tick: {ticks}"
        );
        assert_eq!(damage, Some(DROWN_DAMAGE_PER_S * DT));
        assert_eq!(record.expect("kept while under").left_s, 0.0);
        let again = tick(record, 10.0, Some(pond), false);
        assert_eq!(again.damage, Some(DROWN_DAMAGE_PER_S * DT));
        // A character that is down spends no breath and drowns not.
        let spent = tick(record, 10.0, Some(pond), true);
        assert!(spent.damage.is_none());
        assert_eq!(spent.record.map(|r| r.left_s), Some(0.0));
        // Out of the water: `surfaced` once, naming the area, and the breath comes back, the
        // whole ten seconds of it in six seconds of ticks; whole, no record.
        let up = tick(record, 10.0, None, false);
        assert_eq!(up.surfaced, Some(pond));
        assert!(up.dived.is_none() && up.damage.is_none());
        let mut record = up.record;
        assert!(record.is_some_and(|r| !r.under && r.left_s > 0.0 && r.left_s < 10.0));
        let mut back = 1;
        while let Some(now) = record {
            let spent = tick(Some(now), 10.0, None, false);
            assert!(spent.surfaced.is_none(), "said once");
            record = spent.record;
            back += 1;
        }
        assert!(
            (360..=361).contains(&back),
            "six seconds of ticks, to the tick: {back}"
        );
        // Down at the surface, it breathes too.
        let spent = tick(up.record, 10.0, None, true);
        assert!(
            spent
                .record
                .is_some_and(|r| r.left_s > up.record.map_or(0.0, |r| r.left_s))
        );
        // A smaller breath than what is left (a command changed the block): whole at once.
        let small = tick(
            Some(Diver {
                left_s: 8.0,
                under: false,
                water: pond,
            }),
            5.0,
            None,
            false,
        );
        assert_eq!(small.record, None);
        // From one area to another under the surface: no edge, and the record names the one
        // it is under now.
        let sea = EntityId(9);
        let moved = tick(record_for(pond), 10.0, Some(sea), false);
        assert!(moved.dived.is_none() && moved.surfaced.is_none());
        assert_eq!(moved.record.map(|r| r.water), Some(sea));
    }

    /// A record that is under the water `water`, a second of breath in.
    fn record_for(water: EntityId) -> Option<Diver> {
        Some(Diver {
            left_s: 1.0,
            under: true,
            water,
        })
    }
}
