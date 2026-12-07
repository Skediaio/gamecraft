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
//!   back, which takes longer the more of it was used ([`Breath`]). Let go before the limit,
//!   the breath costs nothing: the steadiness eases out over the pause between two breaths
//!   ([`BREATH_PAUSE_S`]), never a jump.
//! - **Recoil.** A launcher that declares `recoil` kicks its shooter's aim with every shot, up
//!   and sideways ([`Kick`]); the round leaves along the aim as it was kicked before, the kick
//!   comes back linearly over `recovery_s` from the latest shot, and a shot before then adds to
//!   what is left, so automatic fire climbs (`docs/design/ballistics.md`, *Recoil*).

use crate::DT;
use gamecraft_math::Rng;
use gamecraft_world::limits::RECOIL_MAX_MRAD;
use gamecraft_world::{EntityId, FireMode, Launcher, Recoil};

/// The label of the recoil's random stream (forked from the world seed, then by the shooter
/// and its shot number).
pub const LABEL_KICK: u64 = 0x71C4_8D0C_71C4_0001;

/// The kick one shot of `recoil` gives the aim, `[up, side]` in milliradians: the kick up
/// drawn uniformly between the launcher's two numbers, the sideways one within its radius to
/// either side, from the world's seeded stream forked by `LABEL_KICK`, the shooter and the
/// number of its shot. The same shot of the same world kicks the same, on every platform.
pub fn kick_of(seed: u64, shooter: EntityId, number: u64, recoil: &Recoil) -> [f64; 2] {
    let mut rng = Rng::new(seed).fork(LABEL_KICK).fork(shooter.0).fork(number);
    let up = recoil.up_min_mrad + (recoil.up_max_mrad - recoil.up_min_mrad) * rng.unit();
    let side = recoil.side_mrad * (2.0 * rng.unit() - 1.0);
    [up, side]
}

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

/// The pause between two breaths, seconds, over which the steadiness of a breath let go
/// before the limit eases out: the trace of the sway is continuous where the breath is
/// released. An **estimate**.
pub const BREATH_PAUSE_S: f64 = 0.5;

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
    /// The settings a character with `launcher` starts on: the mode the launcher starts on
    /// ([`Launcher::start_mode_index`]: its `start_mode`, else the first), and the zero the
    /// launcher says ([`Launcher::default_zero`]), a trigger at rest.
    pub fn new(launcher: &Launcher) -> Settings {
        Settings {
            mode: launcher.start_mode_index(),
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

/// The breath of one character: how long it has held it, how long before it is back when
/// it was spent, and how much steadiness a release before the limit left. Nothing held,
/// nothing to recover and no steadiness left is the default, which the simulation does not
/// keep.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Breath {
    /// How long the breath has been held in this hold, seconds.
    pub held_s: f64,
    /// How long before the breath is back, seconds; 0 when it is.
    pub recover_s: f64,
    /// How steady the shots still are after the breath was let go before the limit, 0 to 1:
    /// where the hold was, easing out over [`BREATH_PAUSE_S`]; 0 once it has, while the
    /// breath is held, and when the breath was spent.
    pub ease: f64,
}

impl Breath {
    /// One tick: `holding` says whether the character holds its breath and aims (what
    /// steadies it); holding without a breath to hold changes nothing. Let go before the
    /// limit costs nothing: the steadiness there was stays this tick and eases out over
    /// [`BREATH_PAUSE_S`] from the next, so nothing jumps where the breath is released. Let
    /// go past the limit: the recovery starts, in proportion to what was used. `fatigue` is
    /// the rate the breath wears at, 1 for a character without a load
    /// ([`gamecraft_world::Load`]).
    pub fn step(&mut self, holding: bool, fatigue: f64) {
        let steadies = holding && self.recover_s <= 0.0;
        if steadies {
            // Taken again while the steadiness of a release eases out: the hold starts from
            // where that steadiness is, so nothing jumps.
            if self.ease > 0.0 && self.held_s == 0.0 {
                self.held_s = BREATH_EASE_S * self.ease.min(1.0);
                self.ease = 0.0;
            }
            // The breath wears `fatigue` times as fast under a load (1 without one).
            self.held_s += DT * fatigue;
        } else if !holding && self.held_s > 0.0 {
            if self.held_s > BREATH_LIMIT_S {
                self.recover_s = BREATH_RECOVER_S * (self.held_s / BREATH_LIMIT_S).min(1.0);
            } else {
                self.ease = (self.held_s / BREATH_EASE_S).min(1.0);
            }
            self.held_s = 0.0;
        } else if !holding && self.ease > 0.0 {
            self.ease = (self.ease - DT / BREATH_PAUSE_S).max(0.0);
        }
        if !holding && self.recover_s > 0.0 {
            self.recover_s = (self.recover_s - DT).max(0.0);
        }
    }

    /// The multiple of its launcher's dispersion the character's shots take now: 1 with
    /// nothing held and nothing to recover; [`BREATH_STEADY`] once the steadying has arrived;
    /// [`BREATH_SPENT`] past the limit and until the breath is back, easing back to 1; and
    /// after a release before the limit, from wherever the hold was back to 1 over
    /// [`BREATH_PAUSE_S`].
    pub fn spread(&self) -> f64 {
        if self.recover_s > 0.0 {
            1.0 + (BREATH_SPENT - 1.0) * (self.recover_s / BREATH_RECOVER_S)
        } else if self.held_s > BREATH_LIMIT_S {
            BREATH_SPENT
        } else if self.held_s > 0.0 {
            1.0 - (1.0 - BREATH_STEADY) * (self.held_s / BREATH_EASE_S).min(1.0)
        } else if self.ease > 0.0 {
            1.0 - (1.0 - BREATH_STEADY) * self.ease
        } else {
            1.0
        }
    }

    /// Whether nothing is held, nothing is to recover and no steadiness is left.
    pub fn is_default(&self) -> bool {
        self.held_s == 0.0 && self.recover_s == 0.0 && self.ease == 0.0
    }
}

/// The kick the shots of a launcher gave the aim of its shooter
/// (`docs/design/ballistics.md`, *Recoil*): where the aim is off the look, up and sideways,
/// and how fast each comes back. Nothing kicked is the default, which the simulation does
/// not keep.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Kick {
    /// How far the aim is kicked up, milliradians.
    pub up_mrad: f64,
    /// How far the aim is kicked sideways, milliradians: positive to the left (a yaw
    /// counter-clockwise).
    pub side_mrad: f64,
    /// How fast the kick up comes back, milliradians a second.
    pub up_rate: f64,
    /// How fast the kick sideways comes back, milliradians a second.
    pub side_rate: f64,
}

impl Kick {
    /// How far the aim is kicked up, degrees: what comes off a look that is meant to put a
    /// round on a target while the kick lasts.
    pub fn up_deg(&self) -> f64 {
        (self.up_mrad * 1e-3).to_degrees()
    }

    /// How far the aim is kicked sideways, degrees, positive to the left.
    pub fn side_deg(&self) -> f64 {
        (self.side_mrad * 1e-3).to_degrees()
    }

    /// A shot kicked the aim by `up_mrad` and `side_mrad`: both add to what is left, and the
    /// whole comes back to nothing over `recovery_s` from now (nothing with a recovery that
    /// is not above 0). Stacked kicks never take an axis past [`RECOIL_MAX_MRAD`], the
    /// largest kick a document may name: fire faster than the recovery climbs to a steady
    /// kick, and that is its ceiling.
    pub fn kicked(&mut self, up_mrad: f64, side_mrad: f64, recovery_s: f64) {
        if !recovery_s.is_finite() || recovery_s <= 0.0 {
            return;
        }
        self.up_mrad = (self.up_mrad + up_mrad).min(RECOIL_MAX_MRAD);
        self.side_mrad = (self.side_mrad + side_mrad).clamp(-RECOIL_MAX_MRAD, RECOIL_MAX_MRAD);
        self.up_rate = (self.up_mrad / recovery_s).abs();
        self.side_rate = (self.side_mrad / recovery_s).abs();
    }

    /// One tick: each kick comes back by its rate, never past nothing.
    pub fn step(&mut self) {
        self.up_mrad = unwind(self.up_mrad, self.up_rate);
        self.side_mrad = unwind(self.side_mrad, self.side_rate);
        if self.up_mrad == 0.0 {
            self.up_rate = 0.0;
        }
        if self.side_mrad == 0.0 {
            self.side_rate = 0.0;
        }
    }

    /// Whether nothing is kicked.
    pub fn is_default(&self) -> bool {
        self.up_mrad == 0.0 && self.side_mrad == 0.0
    }
}

/// `value` one tick nearer to nothing, by `rate` a second: exactly nothing on the tick it
/// would reach or pass it. A value that is the step's own to a part in a billion is reached:
/// fifteen steps of a kick that comes back over a quarter of a second leave no speck of it.
fn unwind(value: f64, rate: f64) -> f64 {
    if value == 0.0 || !(rate.is_finite() && rate > 0.0) {
        return 0.0;
    }
    let step = rate * DT;
    if value.abs() <= step * (1.0 + 1e-9) {
        return 0.0;
    }
    value - step * value.signum()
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
    fn a_kick_stacks_and_comes_back_linearly_within_the_recovery_time() {
        let mut k = Kick::default();
        assert!(k.is_default());
        // A shot: 2 mrad up, kicked back over 0.25 s = 15 ticks.
        k.kicked(2.0, 0.0, 0.25);
        assert_eq!((k.up_mrad, k.up_rate), (2.0, 8.0));
        for _ in 0..14 {
            k.step();
        }
        assert!((k.up_mrad - 2.0 / 15.0).abs() < 1e-12, "{}", k.up_mrad);
        k.step();
        assert_eq!(k.up_mrad, 0.0, "exactly nothing 0.25 s after the shot");
        assert!(k.is_default());
        // A second shot six ticks after the first adds to what is left (0.4 of it) and the
        // whole comes back over 0.25 s from then.
        let mut k = Kick::default();
        k.kicked(2.0, 0.0, 0.25);
        for _ in 0..6 {
            k.step();
        }
        assert!((k.up_mrad - 1.2).abs() < 1e-12);
        k.kicked(2.0, -0.5, 0.25);
        assert!((k.up_mrad - 3.2).abs() < 1e-12 && (k.side_mrad + 0.5).abs() < 1e-12);
        for _ in 0..15 {
            k.step();
        }
        assert!(k.is_default(), "{k:?}");
        // A recovery that is nothing kicks nothing.
        let mut k = Kick::default();
        k.kicked(2.0, 1.0, 0.0);
        assert!(k.is_default());
    }

    #[test]
    fn the_kick_of_a_shot_is_drawn_between_the_launcher_s_numbers_and_the_same_every_run() {
        let launcher = Launcher {
            recoil: Some(Box::new(Recoil {
                up_min_mrad: 1.0,
                up_max_mrad: 2.0,
                side_mrad: 0.6,
                recovery_s: 0.25,
            })),
            ..Launcher::default()
        };
        let recoil = launcher.recoil.as_deref();
        let Some(recoil) = recoil else { panic!() };
        let first = kick_of(5, EntityId(3), 0, recoil);
        assert_eq!(first, kick_of(5, EntityId(3), 0, recoil));
        assert_ne!(first, kick_of(5, EntityId(3), 1, recoil));
        assert_ne!(first, kick_of(6, EntityId(3), 0, recoil));
        for number in 0..200 {
            let [up, side] = kick_of(5, EntityId(3), number, recoil);
            assert!((1.0..=2.0).contains(&up), "{up}");
            assert!(side.abs() <= 0.6, "{side}");
        }
        let both: Vec<f64> = (0..200)
            .map(|n| kick_of(5, EntityId(3), n, recoil)[1])
            .collect();
        assert!(both.iter().any(|s| *s < 0.0) && both.iter().any(|s| *s > 0.0));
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
        // Holding again while it recovers steadies nothing and the recovery waits.
        let mut short = Breath {
            recover_s: BREATH_RECOVER_S * 0.5,
            ..Breath::default()
        };
        let before = short.recover_s;
        short.step(true, 1.0);
        assert!((short.recover_s - before).abs() < 1e-12 && short.held_s == 0.0);
        assert!(short.spread() > 1.0, "still worse until it recovers");
        // A short hold (a tenth of the limit) costs nothing: let go before the limit and the
        // steadiness eases out over the pause between two breaths, never a jump.
        let mut short = Breath::default();
        while short.held_s < BREATH_LIMIT_S * 0.1 - DT / 2.0 {
            short.step(true, 1.0);
        }
        let held = short.spread();
        assert_eq!(held, BREATH_STEADY);
        short.step(false, 1.0);
        assert_eq!(
            short.recover_s, 0.0,
            "no penalty for a breath let go in time"
        );
        assert_eq!(
            short.spread(),
            held,
            "the tick of letting go moves nothing: where the breath is released, nothing jumps"
        );
        let step = (1.0 - BREATH_STEADY) * DT / BREATH_PAUSE_S;
        let mut last = held;
        let mut ticks = 1;
        while short.ease > 0.0 {
            short.step(false, 1.0);
            assert!(
                short.spread() >= last,
                "eases out, never back towards steady"
            );
            assert!(
                short.spread() - last <= step + 1e-12,
                "one tick's share at a time: {} then {}",
                last,
                short.spread()
            );
            last = short.spread();
            ticks += 1;
        }
        assert!(short.is_default());
        assert!((last - 1.0).abs() < 1e-9, "{last}");
        assert!(
            (ticks - 1 - (BREATH_PAUSE_S / DT).round() as i32).abs() <= 1,
            "the pause is {ticks} ticks"
        );
        // Taken again while the pause eases out: the hold starts from where the steadiness
        // is, so the trace is continuous.
        let mut again = Breath::default();
        while again.held_s < BREATH_LIMIT_S * 0.1 - DT / 2.0 {
            again.step(true, 1.0);
        }
        again.step(false, 1.0);
        again.step(false, 1.0);
        let at = again.spread();
        again.step(true, 1.0);
        let step = (1.0 - BREATH_STEADY) * DT / BREATH_EASE_S;
        assert!(
            again.spread() < at && at - again.spread() <= step + 1e-12,
            "from where it was, one ease-in tick further: {} then {}",
            at,
            again.spread()
        );
    }
}
