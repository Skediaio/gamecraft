//! The weapon down: lowered on a toggle ([`crate::Input::raise_held`]) and down while the
//! character runs, and coming up over the weapon's `raise_s`
//! (`docs/design/held-weapon.md`, *Lowered on a toggle* and *The run pose*).
//!
//! - **Nothing fires until the weapon is up.** A `fire` while it is down is a shot asked for:
//!   it fires once, in the tick the weapon is up, whether the trigger was a click or is still
//!   held; a trigger still held then goes on at its rate as ever. A lowered weapon never eats
//!   a shot the player asked for, but a run that starts before the weapon is up puts it back
//!   down and the shot asked for is dropped with the raise: it fires when the weapon comes up,
//!   not at the end of a run nobody aimed. That is for a player, and for a character whose
//!   input a script or the network writes. A character whose behaviour decides its input
//!   (not taken over) fires only when its behaviour pulls the trigger in that tick and the
//!   weapon is up: a shot it asked for while the weapon was down is dropped with the raise
//!   (2026-12-07: a soldier that held its fire for a team mate beside it still fired, when
//!   its weapon came up, the shot it had asked for while it ran to its cover).
//! - **A press of `raise_held`** lowers the weapon in the hands at once, or raises it over
//!   `raise_s` when it is lowered; one while it comes up puts it back down.
//! - **A run** (the input's `run`, a standing body that asks to move) keeps the weapon down
//!   while it lasts; when it stops the weapon comes up over `raise_s`.
//! - **A seat that refuses the weapon** (since 2026-12-09; a seat's `weapons` is false,
//!   `docs/design/physics.md`, *Seats*) and **a seat with a ring mount** (since 2026-12-22:
//!   its gunner serves the mount, whatever it holds) keep the weapon of the one in it down
//!   while it sits there, as a read: nothing of it is kept here, it follows from who sits where, and the
//!   weapon is up the moment the character stands. Its `fire` is not a shot asked for.
//! - **Hashed only where it is** ([`State::write_hash`]): what is down, coming up or asked for
//!   is written to the state hash only while any is, so a world, a script or a journal that
//!   never lowers a weapon nor runs with one keeps every hash.
//! - **Read, never kept twice**: [`crate::Sim::weapon_down`] says what the picture draws.

use std::collections::{BTreeMap, BTreeSet};

use gamecraft_math::StateHasher;
use gamecraft_world::EntityId;
use serde::{Deserialize, Serialize};

use crate::Input;

/// Marks the weapons that are down, coming up, or have a shot asked for, in the state hash
/// (only while any is).
pub(crate) const HASH_MARK_LOWER: u64 = 0x10D0_7E17_5E17_0D01;

/// What keeps a weapon down ([`WeaponDown::by`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownBy {
    /// The toggle: it stays down until a second press or a shot asked for.
    Lowered,
    /// The character runs: it comes up by itself when the run stops.
    Run,
    /// The seat the character sits in refuses it its own weapon, or has a ring mount it
    /// serves: up by itself when it leaves the seat (never kept by [`State`], only read; [`crate::Sim::weapon_down`]).
    Seat,
}

/// A weapon that is down or coming up, as [`crate::Sim::weapon_down`] gives it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WeaponDown {
    /// What put it down: the pose the picture draws while it is down and eases out of as it
    /// comes up.
    pub by: DownBy,
    /// The seconds until it is up: 0 while it stays down.
    pub raising_s: f64,
    /// The seconds the whole raise takes: the weapon's `raise_s`. How far it still is down is
    /// `raising_s / raise_s`.
    pub raise_s: f64,
}

/// A weapon coming up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Raise {
    /// What put it down: the pose the picture eases out of.
    by: DownBy,
    /// The ticks left, 1 or more: the tick that makes it 0 is the tick the weapon is up.
    left: u32,
    /// The ticks the whole raise takes.
    total: u32,
    /// Started this tick, before the shots: the first tick of a raise counts for itself.
    fresh: bool,
}

impl Raise {
    fn started(by: DownBy, ticks: u32) -> Raise {
        Raise {
            by,
            left: ticks,
            total: ticks,
            fresh: true,
        }
    }
}

/// What every character keeps of it: presence is the state, absence is a weapon that is up.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct State {
    /// Lowered by the toggle.
    lowered: BTreeSet<EntityId>,
    /// Coming up, by what: [`Raise`].
    raising: BTreeMap<EntityId, Raise>,
    /// A shot asked for while the weapon was down.
    asked: BTreeSet<EntityId>,
    /// Ran in the tick before: the cache that tells a run that stopped. Follows from the
    /// inputs, so never hashed.
    running: BTreeSet<EntityId>,
}

/// What [`State::gate`] says of a character for this tick's shots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Gate {
    /// The weapon is up: the trigger fires as ever.
    pub up: bool,
    /// A shot asked for while it was down fires this tick, the weapon being up.
    pub fires: bool,
}

impl State {
    /// A press of `raise_held` for the weapon in `id`'s hands, which comes up in `raise_ticks`:
    /// a lowered weapon is raised, one that is up or coming up is lowered (a shot it was asked
    /// for is dropped with the raise).
    pub(crate) fn toggle(&mut self, id: EntityId, raise_ticks: u32) {
        if self.lowered.remove(&id) {
            self.raising
                .insert(id, Raise::started(DownBy::Lowered, raise_ticks));
        } else {
            self.raising.remove(&id);
            self.asked.remove(&id);
            self.lowered.insert(id);
        }
    }

    /// This tick's step of the weapon in `id`'s hands: what the input asks (`run` with a body
    /// that may run (`may_run`: its posture's and its limbs' say, [`crate::Limbs::may_run`])
    /// and asks to move is a run; `fire` is a trigger), and whether the weapon is up and a
    /// shot asked for fires now. Called once a tick, before the shots.
    pub(crate) fn gate(
        &mut self,
        id: EntityId,
        input: Option<&Input>,
        may_run: bool,
        raise_ticks: u32,
    ) -> Gate {
        let (running, fire) = input.map_or((false, false), |i| {
            (
                i.run && may_run && (i.forward != 0.0 || i.right != 0.0),
                i.fire,
            )
        });
        let ran = self.running.remove(&id);
        if running {
            self.running.insert(id);
            // Back down by the run: a raise under way ends there, and a shot asked for with
            // it (the trigger, held or clicked while it runs, is asked for below).
            self.raising.remove(&id);
            self.asked.remove(&id);
        } else if ran && !self.lowered.contains(&id) {
            // The run stopped: up over the raise time, unless the toggle keeps it down.
            self.raising
                .entry(id)
                .or_insert_with(|| Raise::started(DownBy::Run, raise_ticks));
        }
        let mut down = running || self.lowered.contains(&id) || self.raising.contains_key(&id);
        if fire && down {
            self.asked.insert(id);
            // A shot asked for raises a lowered weapon.
            if self.lowered.remove(&id) {
                self.raising
                    .insert(id, Raise::started(DownBy::Lowered, raise_ticks));
            }
        }
        let mut fires = false;
        if !running && let Some(raise) = self.raising.get_mut(&id) {
            if raise.fresh {
                raise.fresh = false;
            } else {
                raise.left = raise.left.saturating_sub(1);
                if raise.left == 0 {
                    self.raising.remove(&id);
                    down = false;
                    fires = self.asked.remove(&id);
                }
            }
        }
        Gate { up: !down, fires }
    }

    /// What is down or coming up for `id`, as [`crate::Sim::weapon_down`] answers it.
    /// ([`DownBy`], the seconds until it is up, the raise's whole ticks where one runs).
    pub(crate) fn weapon_down(&self, id: EntityId) -> Option<(DownBy, f64, Option<u32>)> {
        if let Some(raise) = self.raising.get(&id) {
            return Some((
                raise.by,
                f64::from(raise.left) * crate::DT,
                Some(raise.total),
            ));
        }
        if self.lowered.contains(&id) {
            return Some((DownBy::Lowered, 0.0, None));
        }
        if self.running.contains(&id) {
            return Some((DownBy::Run, 0.0, None));
        }
        None
    }

    /// Forgets `id`, whose weapon or body is gone.
    pub(crate) fn forget(&mut self, id: EntityId) {
        self.lowered.remove(&id);
        self.raising.remove(&id);
        self.asked.remove(&id);
        self.running.remove(&id);
    }

    /// Keeps what is kept by `keep`.
    pub(crate) fn retain(&mut self, keep: impl Fn(EntityId) -> bool) {
        self.lowered.retain(|id| keep(*id));
        self.raising.retain(|id, _| keep(*id));
        self.asked.retain(|id| keep(*id));
        self.running.retain(|id| keep(*id));
    }

    /// The weapons that are down, coming up, or have a shot asked for, in id order, written
    /// only while any is: a world where every weapon is up hashes as it did before.
    pub(crate) fn write_hash(&self, hasher: &mut StateHasher) {
        if self.lowered.is_empty() && self.raising.is_empty() && self.asked.is_empty() {
            return;
        }
        hasher.write_u64(HASH_MARK_LOWER);
        hasher.write_u64(self.lowered.len() as u64);
        for id in &self.lowered {
            hasher.write_u64(id.0);
        }
        hasher.write_u64(self.raising.len() as u64);
        for (id, raise) in &self.raising {
            hasher.write_u64(id.0);
            hasher.write_u64(match raise.by {
                DownBy::Lowered => 0,
                DownBy::Run => 1,
                // No raise carries a seat's refusal ([`crate::Sim::weapon_down`]): nothing is
                // kept for it, so this is never written.
                DownBy::Seat => 2,
            });
            hasher.write_u64(u64::from(raise.left));
        }
        hasher.write_u64(self.asked.len() as u64);
        for id in &self.asked {
            hasher.write_u64(id.0);
        }
    }
}

/// The ticks a weapon takes to come up: its `raise_s`, rounded to whole ticks as a switch is.
pub(crate) fn raise_ticks_of(launcher: &gamecraft_world::Launcher) -> u32 {
    crate::weapons::switch_ticks(launcher.raise_time_s())
}

impl crate::Sim {
    /// A weapon in `id`'s hands that is down or coming up: lowered on a toggle
    /// ([`crate::Input::raise_held`]), down because the character runs, down because the seat
    /// it sits in refuses it its own weapon ([`DownBy::Seat`], since 2026-12-09), or coming up
    /// over the weapon's `raise_s` ([`WeaponDown::raising_s`] seconds left); `None` while it is
    /// up, the character holds no weapon, or it sits in no such seat. What the picture draws
    /// ([`crate::carry`]): a read.
    pub fn weapon_down(&self, id: EntityId) -> Option<WeaponDown> {
        let (by, raising_s, total) = self
            .lower
            .weapon_down(id)
            .or_else(|| self.seat_weapon_down(id))?;
        let raise_ticks = total.or_else(|| {
            crate::launcher_in(&self.world, self.slot_in_hands(id), id).map(raise_ticks_of)
        });
        Some(WeaponDown {
            by,
            raising_s,
            raise_s: f64::from(
                raise_ticks
                    .unwrap_or_else(|| raise_ticks_of(&gamecraft_world::Launcher::default())),
            ) * crate::DT,
        })
    }

    /// The weapon of its own in `id`'s hands, down because the seat it sits in refuses it
    /// ([`crate::Sim::may_use_own_weapon`]) or has a ring mount it serves
    /// ([`crate::Sim::mount_at`]): the lowered pose, staying down (nothing raises until the
    /// character leaves the seat), for the weapon's own raise time. `None` on foot, in a seat
    /// whose `weapons` is true and that has no mount, and without a weapon of its own in the
    /// hands.
    fn seat_weapon_down(&self, id: EntityId) -> Option<(DownBy, f64, Option<u32>)> {
        if self.may_use_own_weapon(id) && self.mount_at(id).is_none() {
            return None;
        }
        let launcher = crate::launcher_in(&self.world, self.slot_in_hands(id), id)?;
        Some((DownBy::Seat, 0.0, Some(raise_ticks_of(launcher))))
    }

    /// A press of `raise_held` for `id`: the weapon in its hands is lowered, or raised over
    /// its `raise_s`; nothing without a weapon in the hands.
    pub(crate) fn toggle_lowered(&mut self, id: EntityId) {
        let Some(launcher) = crate::launcher_in(&self.world, self.slot_in_hands(id), id) else {
            return;
        };
        let ticks = raise_ticks_of(launcher);
        self.lower.toggle(id, ticks);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_toggle_lowers_and_raises_over_the_raise_ticks() {
        let mut s = State::default();
        let id = EntityId(7);
        s.toggle(id, 15);
        assert!(s.weapon_down(id).is_some());
        assert_eq!(s.weapon_down(id).map(|d| d.1), Some(0.0));
        s.toggle(id, 15);
        let mut left = Vec::new();
        for _ in 0..15 {
            s.gate(id, None, true, 15);
            left.push(s.weapon_down(id).map(|d| d.1));
        }
        assert_eq!(
            left[0],
            Some(15.0 * crate::DT),
            "the tick of the press counts for itself"
        );
        assert_eq!(left[14], Some(crate::DT), "one tick left after fifteen");
        s.gate(id, None, true, 15);
        assert!(
            s.weapon_down(id).is_none(),
            "up fifteen ticks after the press"
        );
    }

    #[test]
    fn a_shot_asked_for_fires_once_up() {
        let mut s = State::default();
        let id = EntityId(1);
        s.toggle(id, 3);
        let fire = Input {
            fire: true,
            ..Input::default()
        };
        let gate = s.gate(id, Some(&fire), true, 3);
        assert!(
            !gate.up && !gate.fires,
            "the tick of the click counts for itself"
        );
        for _ in 0..2 {
            let gate = s.gate(id, Some(&Input::default()), true, 3);
            assert!(!gate.up && !gate.fires);
        }
        let gate = s.gate(id, Some(&Input::default()), true, 3);
        assert!(
            gate.up && gate.fires,
            "the click fires once it is up, three ticks after the tick of the click"
        );
        let gate = s.gate(id, Some(&Input::default()), true, 3);
        assert!(gate.up && !gate.fires, "once");
    }

    #[test]
    fn a_run_before_the_weapon_is_up_puts_it_back_down_and_drops_the_shot_asked_for() {
        let mut s = State::default();
        let id = EntityId(2);
        s.toggle(id, 10);
        let fire = Input {
            fire: true,
            ..Input::default()
        };
        let _ = s.gate(id, Some(&fire), true, 10);
        let still = Input::default();
        for _ in 0..3 {
            let _ = s.gate(id, Some(&still), true, 10);
        }
        assert!(
            matches!(s.weapon_down(id), Some((DownBy::Lowered, raising_s, _)) if raising_s > 0.0),
            "coming up"
        );
        // A run starts: the weapon is down by the run, the whole way.
        let mut run = Input {
            run: true,
            forward: 1.0,
            ..Input::default()
        };
        let gate = s.gate(id, Some(&run), true, 10);
        assert!(!gate.up && !gate.fires);
        assert_eq!(
            s.weapon_down(id),
            Some((DownBy::Run, 0.0, None)),
            "down by the run"
        );
        // The run stops with the trigger let go: the raise starts anew, and nothing fires
        // once it is up: the shot asked for went with the first raise.
        run.run = false;
        run.forward = 0.0;
        let mut ups = Vec::new();
        for _ in 0..11 {
            ups.push(s.gate(id, Some(&run), true, 10));
        }
        assert!(ups.iter().all(|g| !g.fires), "no shot asked for is left");
        assert!(
            !ups[9].up && ups[10].up,
            "up after the whole raise, its first tick counting for itself"
        );
    }

    #[test]
    fn a_body_that_may_not_run_lowers_nothing_by_its_run() {
        // The same input on a body whose legs refuse the run (a broken bone,
        // `Limbs::may_run`): it walks, and the weapon stays up: the trigger fires as ever.
        let mut s = State::default();
        let id = EntityId(7);
        let run = Input {
            run: true,
            forward: 1.0,
            ..Input::default()
        };
        let gate = s.gate(id, Some(&run), false, 10);
        assert!(gate.up && !gate.fires);
        assert_eq!(s.weapon_down(id), None, "no run, nothing down");
        let mut fire = run.clone();
        fire.fire = true;
        let gate = s.gate(id, Some(&fire), false, 10);
        assert!(gate.up && !gate.fires, "up: nothing is put by");
    }
}
