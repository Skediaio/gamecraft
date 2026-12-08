//! What the launchers did in the steps, kept for a picture (`docs/design/animation.md`, *The
//! shot*; `docs/design/clips.md`): the engine notes here every shot `sim.step` reports, typed
//! and with the launcher's numbers at the time, and the window and `view.render` take the same
//! shots from it, so a picture shows the flash, the kick and the clip's pose the window shows
//! at that clock. A picture-only effect: the simulation and its state hash do not change, and
//! nothing of it is written to the world document.
//!
//! Kept for [`SHOTS_KEPT_S`] and at most [`SHOTS_MAX`] shots, so the cost is bounded whatever a
//! firefight costs the simulation. A shot is told once ([`ShotRing::note`]): the step that
//! reports it, and before that a picture that sees it in the simulation still ([`crate::Session`]).

use std::collections::{BTreeMap, VecDeque};

use gamecraft_sim::{DT, Fired, Shots, TICK_HZ};
use gamecraft_world::{EntityId, FireMode, Launcher};

/// How long a shot is kept for a picture, seconds: the window's own window, which keeps the
/// player's shots as long for the sound. A flash shows for two frames and a kick is over in
/// half a second; a `fire` clip is fitted to its launcher's `rate_s`, and a `dry` pull or a
/// selector lever plays as authored, in well under a second in the models seen.
pub const SHOTS_KEPT_S: f64 = 1.0;
/// Most shots kept, over every launcher: the oldest goes for a new one beyond this.
pub const SHOTS_MAX: usize = 256;
/// [`SHOTS_KEPT_S`] in ticks: the ring is pruned by the tick, the clock the shots are told in.
const SHOTS_KEPT_TICKS: u64 = (SHOTS_KEPT_S * f64::from(TICK_HZ)) as u64;

/// What the picture does with what a launcher did in a tick, as a renderer's shot
/// (`gamecraft_render::Shot`) takes it: the clip it plays, and whether it kicks what fired
/// and lights a muzzle flash.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ShotKind {
    /// A projectile left the muzzle: the clip `fire`, a kick and a muzzle flash.
    Fire,
    /// The trigger was pulled on an empty magazine: the clip `dry`, as authored.
    Dry,
    /// The selector lever moved to a fire mode: the clip `selector_<mode>`, as authored.
    Selector(FireMode),
}

impl ShotKind {
    /// What the picture does with what the simulation says of one launcher in one tick
    /// ([`Shots`]), in the order it did it: a shot, a pull on an empty magazine and a change of
    /// fire mode each are one; the reload a shot starts is none, since a picture plays a
    /// reload from the simulation's state of it, tick by tick, not from the shot that began
    /// it; a change of fire mode without its mode is none.
    pub fn of(fired: Fired, selector: Option<FireMode>) -> Vec<ShotKind> {
        let mut kinds = Vec::new();
        if fired.fires() {
            kinds.push(ShotKind::Fire);
        }
        if fired.is_dry() {
            kinds.push(ShotKind::Dry);
        }
        if fired.selects()
            && let Some(mode) = selector
        {
            kinds.push(ShotKind::Selector(mode));
        }
        kinds
    }
}

/// A launcher's numbers as the simulation keeps them when it fired, for the fit of its
/// clips to the simulation's durations (`docs/design/clips.md`): what a shot cycle and a
/// reload take. The same as `gamecraft_render::Cycle`, which depends on nothing a host
/// without a renderer has.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShotCycle {
    /// Seconds between two shots while firing is held (`rate_s`).
    pub rate_s: f64,
    /// Seconds a reload takes (`reload_s`).
    pub reload_s: f64,
}

impl ShotCycle {
    /// The launcher's numbers.
    pub fn of(launcher: &Launcher) -> ShotCycle {
        ShotCycle {
            rate_s: launcher.rate_s,
            reload_s: launcher.reload_s,
        }
    }
}

/// One thing a launcher did in a tick of the running world, as the picture takes it: the
/// simulation's own report ([`Shots`]) with the time and the launcher's numbers filled in.
/// Never hashed.
#[derive(Clone, Debug, PartialEq)]
pub struct RecentShot {
    /// The entity with the launcher.
    pub entity: EntityId,
    /// The tick it happened in.
    pub tick: u64,
    /// What it did.
    pub kind: ShotKind,
    /// Seconds on the simulation's clock when it happened: the tick times the step. A clip
    /// starts then, never "now".
    pub at_s: f64,
    /// Where its muzzle was, world metres: where a flash shows.
    pub point: [f64; 3],
    /// The launcher's numbers at the time, to fit its clip to; `None` when the world has no
    /// launcher for the entity any more, and the clip plays as authored.
    pub cycle: Option<ShotCycle>,
    /// The ammunition the launcher named for the shot, when it names a round for it: what its
    /// sound and its tracer are taken from.
    pub round: Option<String>,
}

impl RecentShot {
    /// The shot of one launcher in one tick, for each thing it did ([`ShotKind::of`]), with
    /// the numbers of `cycle`.
    pub fn of(shot: &Shots, cycle: Option<ShotCycle>) -> Vec<RecentShot> {
        ShotKind::of(shot.fired, shot.selector)
            .into_iter()
            .map(|kind| RecentShot {
                entity: shot.entity,
                tick: shot.tick,
                kind,
                at_s: shot.tick as f64 * DT,
                point: shot.point,
                cycle,
                round: shot.round.clone(),
            })
            .collect()
    }

    /// Whether a picture at `at_s` shows it: from its own time for [`SHOTS_KEPT_S`]. A time
    /// that is not a number shows nothing.
    pub fn shows_at(&self, at_s: f64) -> bool {
        at_s.is_finite()
            && self.at_s.is_finite()
            && at_s >= self.at_s
            && at_s - self.at_s < SHOTS_KEPT_S
    }
}

/// The shots of the last [`SHOTS_KEPT_S`], oldest first, and those not taken yet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShotRing {
    kept: VecDeque<RecentShot>,
    /// What was kept since the last [`Self::take_fresh`], in order: each shot once, for a
    /// host that plays them as they come (the window).
    fresh: Vec<RecentShot>,
}

impl ShotRing {
    /// How many shots are kept.
    pub fn len(&self) -> usize {
        self.kept.len()
    }

    /// Whether no shot is kept.
    pub fn is_empty(&self) -> bool {
        self.kept.is_empty()
    }

    /// Notes what `shots` says the launchers did in a tick ([`RecentShot::of`]), with the
    /// numbers of each entity's launcher at the time in `cycles`. Kept oldest first, by tick.
    /// A shot told again (the step that reports what a picture saw first: the same entity, tick
    /// and deed) is kept once and is not fresh again. What is older than the newest shot by
    /// [`SHOTS_KEPT_S`] goes, and the oldest goes beyond [`SHOTS_MAX`]. Returns how many were
    /// new.
    pub fn note(&mut self, shots: &[Shots], cycles: &BTreeMap<EntityId, ShotCycle>) -> usize {
        let mut newest = self.kept.back().map_or(0, |s| s.tick);
        let mut added = 0;
        for told in shots {
            newest = newest.max(told.tick);
            for shot in RecentShot::of(told, cycles.get(&told.entity).copied()) {
                let again = self
                    .kept
                    .iter()
                    .any(|k| k.entity == shot.entity && k.tick == shot.tick && k.kind == shot.kind);
                if again {
                    continue;
                }
                // Kept oldest first, whatever order it is told in: before the first shot of a
                // later tick.
                let at = self
                    .kept
                    .iter()
                    .position(|k| k.tick > shot.tick)
                    .unwrap_or(self.kept.len());
                self.kept.insert(at, shot.clone());
                self.fresh.push(shot);
                added += 1;
            }
        }
        while self
            .kept
            .front()
            .is_some_and(|s| newest.saturating_sub(s.tick) > SHOTS_KEPT_TICKS)
            || self.kept.len() > SHOTS_MAX
        {
            self.kept.pop_front();
        }
        added
    }

    /// The shots a picture at `at_s` shows, oldest first: those of the last [`SHOTS_KEPT_S`]
    /// up to then ([`RecentShot::shows_at`]). A picture before a shot, or one more than that
    /// after it, shows none.
    pub fn showing(&self, at_s: f64) -> Vec<RecentShot> {
        self.kept
            .iter()
            .filter(|s| s.shows_at(at_s))
            .cloned()
            .collect()
    }

    /// The shots kept since the last call, in order: each once.
    pub fn take_fresh(&mut self) -> Vec<RecentShot> {
        std::mem::take(&mut self.fresh)
    }

    /// Forgets every shot: nothing plays any more.
    pub fn clear(&mut self) {
        self.kept.clear();
        self.fresh.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const E: EntityId = EntityId(7);
    const OTHER: EntityId = EntityId(9);

    fn told(entity: EntityId, tick: u64, fired: Fired, selector: Option<FireMode>) -> Shots {
        Shots {
            entity,
            tick,
            fired,
            point: [1.0, 1.5, 0.0],
            selector,
            round: None,
        }
    }

    fn cycle(rate_s: f64) -> Option<ShotCycle> {
        Some(ShotCycle {
            rate_s,
            reload_s: 2.4,
        })
    }

    /// A shot is one thing the picture does; the reload it starts is not one (a picture plays
    /// a reload from its state), a dry pull and a change of fire mode are one each, as
    /// authored; a change without its mode is nothing. (The simulation's `Fired` combines its
    /// flags within the simulation only; a step reports a shot with the reload it starts, and
    /// that is the one shot here.)
    #[test]
    fn the_picture_takes_a_shot_a_dry_pull_and_a_change_not_the_reload() {
        assert_eq!(ShotKind::of(Fired::FIRE, None), vec![ShotKind::Fire]);
        assert_eq!(ShotKind::of(Fired::RELOAD, None), Vec::<ShotKind>::new());
        assert_eq!(ShotKind::of(Fired::DRY, None), vec![ShotKind::Dry]);
        assert_eq!(
            ShotKind::of(Fired::SELECTOR, Some(FireMode::Auto)),
            vec![ShotKind::Selector(FireMode::Auto)]
        );
        assert_eq!(ShotKind::of(Fired::SELECTOR, None), Vec::<ShotKind>::new());
        assert_eq!(ShotKind::of(Fired::default(), None), Vec::<ShotKind>::new());
    }

    /// A recent shot is the simulation's report with its time and its launcher's numbers: the
    /// tick times the step, the point where the flash shows, the round for the sound.
    #[test]
    fn a_recent_shot_is_the_report_at_its_time_with_its_numbers() {
        let mut report = told(E, 30, Fired::FIRE, None);
        report.round = Some("5.56".into());
        let shots = RecentShot::of(&report, cycle(0.075));
        assert_eq!(shots.len(), 1);
        let shot = &shots[0];
        assert_eq!(shot.entity, E);
        assert_eq!(shot.tick, 30);
        assert_eq!(shot.kind, ShotKind::Fire);
        assert!((shot.at_s - 0.5).abs() < 1e-12, "{}", shot.at_s);
        assert_eq!(shot.point, [1.0, 1.5, 0.0]);
        assert_eq!(shot.cycle, cycle(0.075));
        assert_eq!(shot.round.as_deref(), Some("5.56"));
        assert_eq!(RecentShot::of(&report, None)[0].cycle, None);
    }

    /// A picture shows a shot from its own time for a second, and never before it, never a
    /// second after, never at a time that is no number; a shot at a time that is no number
    /// shows never.
    #[test]
    fn a_shot_shows_from_its_time_for_a_second() {
        let mut shot = RecentShot::of(&told(E, 60, Fired::FIRE, None), None).remove(0);
        assert_eq!(shot.at_s, 1.0);
        assert!(!shot.shows_at(0.999) && !shot.shows_at(0.0));
        assert!(shot.shows_at(1.0) && shot.shows_at(1.0167) && shot.shows_at(1.5));
        assert!(shot.shows_at(1.0 + SHOTS_KEPT_S - 1e-9));
        assert!(!shot.shows_at(1.0 + SHOTS_KEPT_S), "a second after: over");
        assert!(!shot.shows_at(10.0) && !shot.shows_at(60.0));
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(!shot.shows_at(bad), "{bad}");
        }
        shot.at_s = f64::NAN;
        assert!(!shot.shows_at(1.0));
    }

    /// The ring keeps each shot once however often it is told (the step reports what a picture
    /// saw first), hands what is new to a host that plays it as it comes, shows a picture what
    /// is within the second, forgets what is older by the newest shot, and caps the rest.
    #[test]
    fn the_ring_keeps_each_shot_once_and_for_a_second() {
        let mut ring = ShotRing::default();
        let mut cycles = BTreeMap::new();
        cycles.insert(E, cycle(0.1).unwrap());
        assert!(ring.is_empty() && ring.showing(0.0).is_empty());
        // The step reports a shot at tick 60; told twice, it is one shot, fresh once.
        let report = told(E, 60, Fired::FIRE, None);
        assert_eq!(ring.note(&[report.clone()], &cycles), 1);
        assert_eq!(ring.note(&[report.clone()], &cycles), 0, "told again");
        assert_eq!(ring.len(), 1);
        let fresh = ring.take_fresh();
        assert_eq!(fresh.len(), 1);
        assert_eq!(fresh[0].kind, ShotKind::Fire);
        assert_eq!(fresh[0].cycle, cycle(0.1));
        assert!(ring.take_fresh().is_empty(), "each once");
        // A picture shows it from its time to a second after, and only then.
        assert_eq!(ring.showing(0.99).len(), 0);
        assert_eq!(ring.showing(1.0).len(), 1);
        assert_eq!(ring.showing(1.99).len(), 1);
        assert_eq!(ring.showing(2.0).len(), 0);
        // The same entity fires again at tick 75 (another tick): a second shot, the first
        // still kept; another entity's shot at the same tick is its own.
        cycles.insert(
            OTHER,
            ShotCycle {
                rate_s: 0.2,
                reload_s: 3.0,
            },
        );
        assert_eq!(
            ring.note(
                &[
                    told(E, 75, Fired::DRY, None),
                    told(OTHER, 75, Fired::SELECTOR, Some(FireMode::Semi))
                ],
                &cycles
            ),
            2
        );
        assert_eq!(ring.len(), 3);
        let fresh = ring.take_fresh();
        assert_eq!(
            fresh.iter().map(|s| (s.entity, s.kind)).collect::<Vec<_>>(),
            vec![
                (E, ShotKind::Dry),
                (OTHER, ShotKind::Selector(FireMode::Semi))
            ]
        );
        assert_eq!(
            fresh[0].cycle,
            cycle(0.1),
            "the numbers of its own launcher"
        );
        assert_eq!(fresh[1].cycle.map(|c| c.rate_s), Some(0.2));
        // Shots told out of order are kept by the time they are told in, oldest first.
        assert_eq!(ring.note(&[told(E, 70, Fired::FIRE, None)], &cycles), 1);
        let ticks: Vec<u64> = ring.showing(1.3).iter().map(|s| s.tick).collect::<Vec<_>>();
        assert_eq!(ticks, vec![60, 70, 75, 75], "oldest first");
        // A shot 61 ticks after the first one drops it (a second is 60 ticks); the rest stay.
        assert_eq!(ring.note(&[told(E, 121, Fired::FIRE, None)], &cycles), 1);
        assert_eq!(ring.showing(1.0).len(), 0, "the first went");
        assert_eq!(ring.showing(121.0 / 60.0).len(), 4);
        // Beyond the cap the oldest goes: 300 launchers firing in one tick keep the last 256.
        let volley: Vec<Shots> = (0..300)
            .map(|n| told(EntityId(n), 300, Fired::FIRE, None))
            .collect();
        assert_eq!(ring.note(&volley, &cycles), 300);
        assert_eq!(ring.len(), SHOTS_MAX);
        assert_eq!(ring.kept.front().map(|s| s.entity), Some(EntityId(44)));
        assert_eq!(ring.showing(5.0).len(), SHOTS_MAX);
        let _ = ring.take_fresh();
        ring.clear();
        assert_eq!(ring, ShotRing::default());
    }

    /// The launcher's numbers are its own.
    #[test]
    fn a_cycle_is_the_launcher_s_numbers() {
        let launcher = Launcher {
            rate_s: 0.075,
            reload_s: 2.4,
            ..Launcher::default()
        };
        assert_eq!(
            ShotCycle::of(&launcher),
            ShotCycle {
                rate_s: 0.075,
                reload_s: 2.4
            }
        );
    }
}
