//! The settings of a character's launcher that its input sets while the world plays
//! (`docs/design/ballistics.md`, *Fire modes and zeroes* and *Hold breath*): the fire mode and
//! the zero chosen from what the launcher declares, a burst under way, and the breath it holds.
//! State of the simulation, not of the document: each is part of the state hash only from the
//! moment it is used ([`crate::Sim::state_hash`]), so a world that never presses those actions
//! keeps its hash.
//!
//! - **Fire modes.** A launcher that declares `fire_modes` has a trigger ([`Trigger`]): `safe`
//!   fires nothing, `semi` one shot for each press of `fire`, `burst` its `burst_shots` for
//!   each press, `auto` while `fire` is held. Without modes a launcher fires while `fire` is
//!   held, as every launcher did before, and keeps no trigger.
//! - **Zeroes.** A launcher that declares `zeros_m` has a setting ([`Settings::zero`]) the
//!   `zero_up` and `zero_down` actions step through; the bore is raised over the aim by the
//!   elevation of the setting in use. Without a list the zero is `zero_m`, fixed.
//! - **Breath.** While `hold_breath` is held and the character aims, the breath steadies the
//!   shots for [`BREATH_LIMIT_S`]; held longer, they sway worse than before until the breath is
//!   back, which takes longer the more of it was used ([`Breath`]).

use crate::DT;
use gamecraft_world::{FireMode, Launcher};

/// The share of its launcher's dispersion a character shoots with while its breath holds, once
/// the steadying has arrived. An **estimate**, to be matched by a play test.
pub const BREATH_STEADY: f64 = 0.4;
/// How long the steadying takes to arrive, seconds. An **estimate**.
pub const BREATH_EASE_S: f64 = 0.3;
/// How long a breath holds, seconds; held longer, the shots sway worse. An **estimate**.
pub const BREATH_LIMIT_S: f64 = 8.0;
/// The multiple of its dispersion a character shoots with once its breath is spent, until the
/// breath is back. An **estimate**.
pub const BREATH_SPENT: f64 = 1.6;
/// How long a whole breath takes to come back, seconds (less of it used: proportionally
/// less). An **estimate**.
pub const BREATH_RECOVER_S: f64 = 6.0;

/// What a press or a hold of `fire` asks of a launcher this tick, given its mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pull {
    /// Nothing.
    None,
    /// One shot: this tick only.
    Once,
    /// A shot whenever the launcher is ready.
    Held,
}

impl Pull {
    /// Whether the launcher is asked to fire this tick.
    pub fn fires(self) -> bool {
        !matches!(self, Pull::None)
    }
}

/// The trigger of a launcher that declares fire modes: whether `fire` was held the tick
/// before, and the shots a burst still has to fire.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trigger {
    /// Whether the input held `fire` in the tick before.
    pub held_before: bool,
    /// Shots still to fire of the burst a press started.
    pub burst_left: u32,
}

impl Trigger {
    /// What `fire` (held or not this tick) asks of a launcher in `mode`, counting a burst of
    /// `burst` shots from the press that starts one; the trigger is left as this tick held it.
    pub fn pull(&mut self, held: bool, mode: FireMode, burst: u32) -> Pull {
        let rising = held && !self.held_before;
        let pull = match mode {
            FireMode::Safe => Pull::None,
            FireMode::Semi => {
                if rising {
                    Pull::Once
                } else {
                    Pull::None
                }
            }
            FireMode::Burst => {
                if self.burst_left > 0 {
                    Pull::Held
                } else if rising {
                    self.burst_left = burst;
                    Pull::Held
                } else {
                    Pull::None
                }
            }
            FireMode::Auto => {
                if held {
                    Pull::Held
                } else {
                    Pull::None
                }
            }
        };
        self.held_before = held;
        pull
    }

    /// A shot left the launcher for `pull`: one fewer of the burst.
    pub fn shot(&mut self, pull: Pull) {
        if pull == Pull::Held && self.burst_left > 0 {
            self.burst_left -= 1;
        }
    }
}

/// The settings of one launcher's character: the fire mode and the zero it is on, counted
/// from the first of what the launcher declares, and its trigger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    /// The fire mode, an index into `fire_modes`.
    pub mode: u8,
    /// The zero, an index into `zeros_m`.
    pub zero: u8,
    /// The trigger.
    pub trigger: Trigger,
}

impl Settings {
    /// The settings a character with `launcher` starts on: the first mode, and the zero the
    /// launcher says ([`Launcher::default_zero`]), a trigger at rest.
    pub fn new(launcher: &Launcher) -> Settings {
        Settings {
            mode: 0,
            zero: launcher.default_zero().unwrap_or(0),
            trigger: Trigger::default(),
        }
    }

    /// The mode the launcher is on (its first when the index is past the list).
    pub fn mode(&self, launcher: &Launcher) -> FireMode {
        launcher
            .fire_modes
            .as_ref()
            .and_then(|modes| modes.get(usize::from(self.mode)))
            .copied()
            .unwrap_or(FireMode::Safe)
    }

    /// Steps to the next of the launcher's modes, around to the first; nothing without modes.
    pub fn next_mode(&mut self, launcher: &Launcher) {
        let Some(count) = launcher.fire_modes.as_ref().map(Vec::len) else {
            return;
        };
        self.mode = (usize::from(self.mode) + 1).min(u8::MAX as usize) as u8 % count.max(1) as u8;
    }

    /// Steps the zero one setting further (1) or nearer (-1), as far as the ends of the
    /// launcher's list; nothing without a list.
    pub fn step_zero(&mut self, launcher: &Launcher, step: i8) {
        let Some(count) = launcher.zeros_m.as_ref().map(Vec::len) else {
            return;
        };
        let now = usize::from(self.zero).min(count.saturating_sub(1));
        let next = match step.cmp(&0) {
            std::cmp::Ordering::Less => now.saturating_sub(1),
            std::cmp::Ordering::Greater => (now + 1).min(count - 1),
            std::cmp::Ordering::Equal => now,
        };
        self.zero = next.min(u8::MAX as usize) as u8;
    }

    /// The zero in use, metres ([`Launcher::zero_at`]).
    pub fn zero_m(&self, launcher: &Launcher) -> Option<f64> {
        launcher.zero_at(self.zero)
    }
}

/// The breath of one character: how long it has held it, and how long before it is back.
/// Nothing held and nothing to recover is the default, which the simulation does not keep.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Breath {
    /// How long the breath has been held in this hold, seconds.
    pub held_s: f64,
    /// How long before the breath is back, seconds; 0 when it is.
    pub recover_s: f64,
}

impl Breath {
    /// One tick: `holding` says whether the character holds its breath and aims (what
    /// steadies it); holding without a breath to hold, or letting go, changes nothing but a
    /// release starts the recovery, in proportion to what was used. `fatigue` is the rate the
    /// breath wears at, 1 for a character without a load ([`gamecraft_world::Load`]).
    pub fn step(&mut self, holding: bool, fatigue: f64) {
        let steadies = holding && self.recover_s <= 0.0;
        if steadies {
            // The breath wears `fatigue` times as fast under a load (1 without one).
            self.held_s += DT * fatigue;
        } else if !holding && self.held_s > 0.0 {
            self.recover_s = BREATH_RECOVER_S * (self.held_s / BREATH_LIMIT_S).min(1.0);
            self.held_s = 0.0;
        }
        if !holding && self.recover_s > 0.0 {
            self.recover_s = (self.recover_s - DT).max(0.0);
        }
    }

    /// The multiple of its launcher's dispersion the character's shots take now: 1 with
    /// nothing held and nothing to recover; [`BREATH_STEADY`] once the steadying has arrived;
    /// [`BREATH_SPENT`] past the limit and until the breath is back, easing back to 1.
    pub fn spread(&self) -> f64 {
        if self.recover_s > 0.0 {
            1.0 + (BREATH_SPENT - 1.0) * (self.recover_s / BREATH_RECOVER_S)
        } else if self.held_s > BREATH_LIMIT_S {
            BREATH_SPENT
        } else if self.held_s > 0.0 {
            1.0 - (1.0 - BREATH_STEADY) * (self.held_s / BREATH_EASE_S).min(1.0)
        } else {
            1.0
        }
    }

    /// Whether nothing is held and nothing is to recover.
    pub fn is_default(&self) -> bool {
        self.held_s == 0.0 && self.recover_s == 0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_semi_burst_and_auto_do_what_a_press_and_a_hold_ask() {
        let mut t = Trigger::default();
        // Safe: nothing, however long the press.
        assert_eq!(t.pull(true, FireMode::Safe, 3), Pull::None);
        assert_eq!(t.pull(true, FireMode::Safe, 3), Pull::None);
        // Semi: the first tick of a press fires, the rest of the hold does not; a new press does.
        assert_eq!(
            t.pull(true, FireMode::Semi, 3),
            Pull::None,
            "held from before: no new press"
        );
        assert_eq!(t.pull(false, FireMode::Semi, 3), Pull::None);
        assert_eq!(t.pull(true, FireMode::Semi, 3), Pull::Once);
        assert_eq!(t.pull(true, FireMode::Semi, 3), Pull::None);
        // Burst: three shots of one press, let go or not; a press during the burst is nothing.
        assert_eq!(t.pull(false, FireMode::Burst, 3), Pull::None);
        assert_eq!(t.pull(true, FireMode::Burst, 3), Pull::Held);
        assert_eq!(t.burst_left, 3);
        t.shot(Pull::Held);
        assert_eq!(t.pull(true, FireMode::Burst, 3), Pull::Held);
        t.shot(Pull::Held);
        assert_eq!(
            t.pull(false, FireMode::Burst, 3),
            Pull::Held,
            "let go: the burst goes on"
        );
        t.shot(Pull::Held);
        assert_eq!(t.burst_left, 0);
        assert_eq!(
            t.pull(true, FireMode::Burst, 3),
            Pull::Held,
            "a press after the burst, let go or not: a new burst"
        );
        assert_eq!(t.burst_left, 3);
        assert_eq!(
            t.pull(true, FireMode::Burst, 3),
            Pull::Held,
            "it goes on while held"
        );
        for _ in 0..3 {
            t.shot(Pull::Held);
        }
        assert_eq!(
            t.pull(true, FireMode::Burst, 3),
            Pull::None,
            "held on once the burst is done: no new press"
        );
        assert_eq!(t.pull(false, FireMode::Burst, 3), Pull::None);
        // Auto: while held.
        assert_eq!(t.pull(false, FireMode::Auto, 3), Pull::None);
        assert_eq!(t.pull(true, FireMode::Auto, 3), Pull::Held);
        assert_eq!(t.pull(true, FireMode::Auto, 3), Pull::Held);
        assert!(!Pull::None.fires() && Pull::Once.fires() && Pull::Held.fires());
    }

    fn launcher(
        modes: Option<Vec<FireMode>>,
        zeros: Option<Vec<f64>>,
        zero_m: Option<f64>,
    ) -> Launcher {
        Launcher {
            fire_modes: modes,
            zeros_m: zeros,
            zero_m,
            ..Launcher::default()
        }
    }

    #[test]
    fn the_mode_goes_round_and_the_zero_as_far_as_the_ends() {
        let with = launcher(
            Some(vec![FireMode::Semi, FireMode::Auto, FireMode::Safe]),
            Some(vec![100.0, 200.0, 300.0]),
            Some(200.0),
        );
        let mut s = Settings::new(&with);
        assert_eq!(s.mode(&with), FireMode::Semi, "the first");
        assert_eq!(
            s.zero, 1,
            "the launcher's own zero, 200, is where it starts"
        );
        assert_eq!(s.zero_m(&with), Some(200.0));
        s.next_mode(&with);
        assert_eq!(s.mode(&with), FireMode::Auto);
        s.next_mode(&with);
        assert_eq!(s.mode(&with), FireMode::Safe);
        s.next_mode(&with);
        assert_eq!(s.mode(&with), FireMode::Semi, "around");
        s.step_zero(&with, 1);
        assert_eq!(s.zero_m(&with), Some(300.0));
        s.step_zero(&with, 1);
        assert_eq!(s.zero_m(&with), Some(300.0), "no further");
        for _ in 0..5 {
            s.step_zero(&with, -1);
        }
        assert_eq!(s.zero_m(&with), Some(100.0), "no nearer");
        // Without modes or zeroes the steps change nothing, and the fixed zero stands.
        let plain = launcher(None, None, Some(300.0));
        let mut s = Settings::new(&plain);
        s.next_mode(&plain);
        s.step_zero(&plain, 1);
        assert_eq!((s.mode, s.zero), (0, 0));
        assert_eq!(s.zero_m(&plain), Some(300.0));
        assert_eq!(s.mode(&plain), FireMode::Safe, "no modes: nothing fires");
    }

    #[test]
    fn the_breath_steadies_for_a_limit_then_sways_worse_until_it_recovers() {
        let mut b = Breath::default();
        assert_eq!(b.spread(), 1.0, "nothing held");
        // Steadying arrives over 0.3 s to 0.4 of the spread.
        let mut ticks = 0;
        while b.held_s < BREATH_EASE_S - DT / 2.0 {
            b.step(true, 1.0);
            ticks += 1;
        }
        assert!(
            (b.spread() - BREATH_STEADY).abs() < 1e-9,
            "{} ticks",
            b.spread()
        );
        assert_eq!(ticks, 18, "0.3 s of 60 ticks a second");
        // At half the limit it is still steady.
        while b.held_s < BREATH_LIMIT_S / 2.0 {
            b.step(true, 1.0);
        }
        assert_eq!(b.spread(), BREATH_STEADY);
        // Past the limit: worse, while it is still held.
        while b.held_s <= BREATH_LIMIT_S {
            b.step(true, 1.0);
        }
        assert_eq!(b.spread(), BREATH_SPENT);
        // Holding on with no breath left is no steadier; letting go starts the recovery: a
        // whole breath's, and it eases back to 1.
        b.step(false, 1.0);
        assert!(
            (b.recover_s - (BREATH_RECOVER_S - DT)).abs() < 1e-9,
            "the tick of letting go is the first of the recovery: {}",
            b.recover_s
        );
        let half = Breath {
            recover_s: BREATH_RECOVER_S / 2.0,
            ..Breath::default()
        };
        assert_eq!(half.spread(), 1.0 + (BREATH_SPENT - 1.0) / 2.0);
        while b.recover_s > 0.0 {
            b.step(false, 1.0);
        }
        assert!(b.is_default());
        assert_eq!(b.spread(), 1.0);
        // A short hold (a tenth of the limit) recovers in a tenth of the time.
        let mut short = Breath::default();
        while short.held_s < BREATH_LIMIT_S * 0.1 - DT / 2.0 {
            short.step(true, 1.0);
        }
        short.step(false, 1.0);
        assert!(
            (short.recover_s - BREATH_RECOVER_S * 0.1).abs() < DT,
            "{}",
            short.recover_s
        );
        // Holding again while it recovers steadies nothing and the recovery waits.
        let before = short.recover_s;
        short.step(true, 1.0);
        assert!((short.recover_s - before).abs() < 1e-12 && short.held_s == 0.0);
        assert!(short.spread() > 1.0, "still worse until it recovers");
    }
}
