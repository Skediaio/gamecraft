//! What a patrol does with its alertness (`docs/design/ai.md`, *A patrol and its alertness*).
//!
//! A patrol without the AI numbers walks its route whatever happens, and on hearing a shot
//! searches towards it, as it always did. A patrol **with** the numbers (a behaviour that sets
//! one of them, [`gamecraft_world::Behaviour::uses_ai_numbers`]) has a **mode** each tick,
//! derived from its alertness and never stored as a decision ([`Patrol::mode`]):
//!
//! - **calm**: it walks its route as before.
//! - **wary** (from the alertness `wary_at`, `aware` by default): it walks at the pace
//!   `wary_pace` (half its walking speed), stands `wary_pause_s` at every corner of its route
//!   it comes to, and turns to look towards the last shot it heard or the enemy it last knew.
//! - **alert** (from the alertness `alert_at`, `combat` by default, or knowing an enemy well
//!   enough to react to it without seeing it): it leaves its route and searches the last place
//!   it knew an enemy, else where it last heard a shot, for `search_s`, and returns.
//!
//! What makes it wary is what it has noticed and does not see: a shot heard (remembered for
//! `wary_s`: [`Noise`]), an enemy it knows out of sight (told, or the shooter of a near miss),
//! a near miss, or the alertness its behaviour puts it in. An enemy it is only just getting to
//! know in plain sight (knowledge below a quarter, seen now) does not slow it down: it has not
//! noticed it yet, and reacts in a moment. So a patrol hears a shot **as a wary patrol**, not
//! as a search: the search is for what it knows.
//!
//! The state this needs (the noise, the pause and the corners it paused at, the place it last
//! searched) is kept in [`Patrol`], on what the behaviour knows ([`crate::ai::Ai`]), and is in
//! the state hash under [`HASH_MARK_PATROL`] only while any patrol has some: a world where no
//! patrol ever heard a shot nor paused hashes as it did. A guard shares the stance from the
//! mode ([`takes_a_stance`], 2026-12-11): it has no route, and its mode is its alertness
//! ([`guard_mode`]), so nothing of it is remembered here.

use gamecraft_math::StateHasher;
use gamecraft_world::{Alertness, Behaviour, EntityId};
use serde::Serialize;

use crate::ai::Ai;
use crate::behaviour::BrainState;
use crate::{DT, Input};

/// Marks what the patrols remember in the state hash (only while any does).
pub const HASH_MARK_PATROL: u64 = 0x9A7A_9A70_47A8_0111;

/// What a patrol is doing with its route.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PatrolMode {
    /// Walks its route as before.
    Calm,
    /// Walks slowly, pauses at the corners and looks towards what it noticed.
    Wary,
    /// Leaves its route to search the last place it knew an enemy, or heard a shot.
    Alert,
}

impl PatrolMode {
    /// Every mode, as in JSON.
    pub const NAMES: [&'static str; 3] = ["calm", "wary", "alert"];

    /// The mode's name, as in JSON.
    pub fn name(self) -> &'static str {
        match self {
            PatrolMode::Calm => "calm",
            PatrolMode::Wary => "wary",
            PatrolMode::Alert => "alert",
        }
    }
}

/// A shot a patrol heard: where it started, and how long the patrol is wary of it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Noise {
    /// Where the shot was heard (the muzzle), world metres.
    pub point: [f64; 3],
    /// Seconds left before it is forgotten.
    pub left_s: f64,
}

/// What a patrol remembers between ticks ([`crate::ai::Ai::patrol`]): empty while nothing
/// was heard and it neither pauses nor searched.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Patrol {
    /// The last shot it heard, while it is wary of it.
    pub noise: Option<Noise>,
    /// Seconds left of the pause it takes (at a corner, or on hearing a shot).
    pub pause_s: f64,
    /// The corner of the route (its waypoint) it last paused at, so that it pauses there once.
    pub paused_at: Option<usize>,
    /// The place it last left its route to search while alert: it does not go there again
    /// until it has something else to search.
    pub searched: Option<[f64; 3]>,
}

impl Patrol {
    /// Whether nothing is remembered: the state hash writes nothing of it.
    pub fn is_empty(&self) -> bool {
        self.noise.is_none()
            && self.pause_s <= 0.0
            && self.paused_at.is_none()
            && self.searched.is_none()
    }

    /// The enemy the behaviour knows best (the lowest id on a tie), and what it knows of it.
    fn best_known(ai: &Ai) -> Option<(EntityId, f64, [f64; 3])> {
        ai.knowledge
            .iter()
            .filter(|(_, k)| k.knowledge > 0.0)
            .map(|(id, k)| (*id, k.knowledge, k.last_known))
            .min_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)))
    }

    /// Where it looks and goes when it is wary or alert: where it last knew the enemy it
    /// knows best, else where it last heard a shot; `None` when it knows neither.
    pub fn looks_at(&self, ai: &Ai) -> Option<[f64; 3]> {
        Self::best_known(ai)
            .map(|(_, _, at)| at)
            .or(self.noise.map(|n| n.point))
    }

    /// The patrol's mode this tick (the module docs), from what the behaviour `b` knows and
    /// feels (`ai`). Its state is not looked at: the mode is that of a patrol on its route.
    pub fn mode(&self, ai: &Ai, b: &Behaviour) -> PatrolMode {
        let mut unseen = false;
        for k in ai.knowledge.values() {
            unseen |= !k.seen && k.knowledge > 0.0;
        }
        let reacts_unseen = ai.unseen_react().is_some();
        // An enemy it is only just getting to know in plain sight is no reason to be wary:
        // the alertness it derives from it does not count, the rest does.
        let noticed = unseen || ai.stress > 0.0 || self.noise.is_some();
        let level = if ai.alertness == Alertness::Combat {
            Alertness::Combat
        } else if noticed || b.alertness.rank() >= Alertness::Aware.rank() {
            Alertness::Aware
        } else {
            Alertness::Safe
        };
        if level.rank() >= b.alert_at.rank() || reacts_unseen {
            PatrolMode::Alert
        } else if level.rank() >= b.wary_at.rank() {
            PatrolMode::Wary
        } else {
            PatrolMode::Calm
        }
    }

    /// A tick went by on the route: the noise it remembers and its pause count down, and
    /// what a calm patrol had of them is forgotten. Less than half a tick left is nothing,
    /// so a pause or a memory of whole ticks ends on its tick whatever the subtractions leave.
    pub(crate) fn tick(&mut self, calm: bool) {
        if let Some(n) = self.noise.as_mut() {
            n.left_s -= DT;
            if n.left_s < DT / 2.0 {
                self.noise = None;
            }
        }
        if self.pause_s > 0.0 {
            self.pause_s = (self.pause_s - DT).max(0.0);
            if self.pause_s < DT / 2.0 {
                self.pause_s = 0.0;
            }
        }
        if calm {
            self.paused_at = None;
            self.searched = None;
        }
    }

    /// A shot heard at `point`: remembered for the behaviour's `wary_s`, and the patrol
    /// stands to look towards it for `wary_pause_s` (a pause under way lasts that long from
    /// now, not less).
    pub(crate) fn hears(&mut self, b: &Behaviour, point: [f64; 3]) {
        self.noise = Some(Noise {
            point,
            left_s: b.wary_s,
        });
        self.pause_s = self.pause_s.max(b.wary_pause_s);
    }

    /// Where the patrol leaves its route for this tick because it is alert: the place it
    /// looks at ([`Patrol::looks_at`]) when it is not the place it last searched. `None` when
    /// it has nothing to go by: an alert patrol then walks on, wary.
    pub(crate) fn leaves(&self, ai: &Ai) -> Option<[f64; 3]> {
        let to = self.looks_at(ai)?;
        let again = self
            .searched
            .is_some_and(|at| horizontal(at, to) <= crate::behaviour::ARRIVE_M);
        if again { None } else { Some(to) }
    }

    /// Whether the patrol stands this tick to look (and which way: `Some(None)` keeps its
    /// facing), `None` when it walks on. `wary`: it is wary (or alert with nowhere to go);
    /// `home`: the corner of its route it walks to, `waypoint` its index; `look_at`: where to
    /// look. A pause under way goes on; a wary patrol that comes to a corner it has not paused
    /// at yet pauses there, once.
    pub(crate) fn pause(
        &mut self,
        b: &Behaviour,
        wary: bool,
        me: [f64; 3],
        home: [f64; 3],
        waypoint: usize,
        look_at: Option<[f64; 3]>,
    ) -> Option<Option<f64>> {
        if !wary {
            self.pause_s = 0.0;
            return None;
        }
        let look = || look_at.and_then(|to| crate::behaviour::yaw_towards(me, to));
        if self.pause_s > 0.0 {
            return Some(look());
        }
        if horizontal(me, home) > crate::behaviour::ARRIVE_M || self.paused_at == Some(waypoint) {
            return None;
        }
        self.paused_at = Some(waypoint);
        self.pause_s = (b.wary_pause_s - DT).max(0.0);
        Some(look())
    }

    /// Writes everything of this into the state hash.
    pub(crate) fn write_hash(&self, hasher: &mut StateHasher) {
        match &self.noise {
            Some(n) => {
                hasher.write_bool(true);
                for v in n.point {
                    hasher.write_f64(v);
                }
                hasher.write_f64(n.left_s);
            }
            None => hasher.write_bool(false),
        }
        hasher.write_f64(self.pause_s);
        hasher.write_u64(self.paused_at.map_or(u64::MAX, |w| w as u64));
        match self.searched {
            Some(at) => {
                hasher.write_bool(true);
                for v in at {
                    hasher.write_f64(v);
                }
            }
            None => hasher.write_bool(false),
        }
    }
}

/// The pace of a wary patrol: `input.pace` is the behaviour's `wary_pace` while it moves.
pub(crate) fn slow(input: &mut Input, b: &Behaviour) {
    if input.forward != 0.0 || input.right != 0.0 {
        input.pace = b.wary_pace;
    }
}

/// Whether the behaviour is a patrol on its route, with the numbers: the one a shot makes
/// wary rather than making it search ([`Patrol::hears`]).
pub(crate) fn on_the_route(
    ai: bool,
    mode: gamecraft_world::BehaviourMode,
    state: BrainState,
) -> bool {
    ai && mode == gamecraft_world::BehaviourMode::Patrol && state == BrainState::Patrol
}

/// Whether the behaviour is a patrol with the numbers: the one that, having lost an enemy,
/// leaves its route only when alert, and once per place ([`Patrol::leaves`]).
pub(crate) fn of_a_route(ai: bool, mode: gamecraft_world::BehaviourMode) -> bool {
    ai && mode == gamecraft_world::BehaviourMode::Patrol
}

/// Whether the behaviour takes its stance from its mode with `crouch_when_wary`
/// (`docs/design/ai.md`, *A stance from alertness*): a patrol or a guard with the numbers.
pub(crate) fn takes_a_stance(ai: bool, mode: gamecraft_world::BehaviourMode) -> bool {
    ai && matches!(
        mode,
        gamecraft_world::BehaviourMode::Patrol | gamecraft_world::BehaviourMode::Guard
    )
}

/// The mode the stance of a behaviour follows with `crouch_when_wary`
/// ([`crate::behaviour::Mind::in_its_stance`]): a patrol's ([`Patrol::mode`]); a guard's is
/// its alertness alone ([`guard_mode`]).
pub(crate) fn stance_mode(patrol: &Patrol, ai: &Ai, b: &Behaviour) -> PatrolMode {
    if b.mode == gamecraft_world::BehaviourMode::Guard {
        guard_mode(ai, b)
    } else {
        patrol.mode(ai, b)
    }
}

/// The mode of a guard (2026-12-11): its alertness. A guard has no route to leave and keeps
/// no shot of its own (one it heard it searches for, as any behaviour does), so what it is
/// wary of is what the simulation says it is: alert from `alert_at`, or while it reacts to
/// an enemy it does not see; wary from `wary_at`.
pub(crate) fn guard_mode(ai: &Ai, b: &Behaviour) -> PatrolMode {
    let level = ai.alertness.rank();
    if level >= b.alert_at.rank() || ai.unseen_react().is_some() {
        PatrolMode::Alert
    } else if level >= b.wary_at.rank() {
        PatrolMode::Wary
    } else {
        PatrolMode::Calm
    }
}

fn horizontal(a: [f64; 3], b: [f64; 3]) -> f64 {
    let (dx, dz) = (b[0] - a[0], b[2] - a[2]);
    (dx * dx + dz * dz).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::Knowledge;
    use gamecraft_world::BehaviourMode;

    #[test]
    fn a_patrol_hears_a_shot_as_wary_and_pauses_once_a_corner() {
        let b = Behaviour::default();
        let mut p = Patrol::default();
        assert!(p.is_empty());
        p.hears(&b, [10.0, 0.0, -5.0]);
        assert!(!p.is_empty());
        assert_eq!(p.noise.map(|n| n.point), Some([10.0, 0.0, -5.0]));
        // The pause of the shot: two seconds less the tick, looking towards it.
        let me = [0.0, 0.0, 0.0];
        let look = p.pause(
            &b,
            true,
            me,
            [30.0, 0.0, 0.0],
            0,
            p.looks_at(&Ai::default()),
        );
        assert!(matches!(look, Some(Some(_))), "{look:?}");
        for _ in 0..120 {
            assert!(p.pause(&b, true, me, [30.0, 0.0, 0.0], 0, None).is_some());
            p.tick(false);
        }
        // 120 ticks in all: the pause is over, the noise (15 s) is remembered.
        assert!(p.pause(&b, true, me, [30.0, 0.0, 0.0], 0, None).is_none());
        assert!(p.noise.is_some());
        // A calm patrol does not pause, and forgets the corner it paused at.
        assert!(p.pause(&b, false, me, [30.0, 0.0, 0.0], 0, None).is_none());
        p.tick(true);
        assert!(p.paused_at.is_none() && p.searched.is_none());
        assert!(
            p.noise.is_some(),
            "the noise is not a calm patrol's to forget"
        );
        // At a corner it has not paused at: once, then never again at that corner.
        let home = [0.5, 0.0, 0.0];
        assert!(p.pause(&b, true, me, home, 1, None).is_some());
        assert!(p.paused_at == Some(1));
        p.tick(false);
        p.pause_s = 0.0;
        assert!(p.pause(&b, true, me, home, 1, None).is_none());
        // Far from the corner: no pause.
        assert!(p.pause(&b, true, me, [40.0, 0.0, 0.0], 2, None).is_none());
        // The noise fades after its time.
        for _ in 0..900 {
            p.tick(false);
        }
        assert!(p.noise.is_none());
    }

    #[test]
    fn the_mode_follows_the_alertness_the_thresholds_and_what_is_known_unseen() {
        let mut ai = Ai::default();
        let mut p = Patrol::default();
        let b = Behaviour::default();
        assert_eq!(p.mode(&ai, &b), PatrolMode::Calm);
        // A glimpse in plain sight, below a quarter, aware as that makes it: not noticed.
        ai.knowledge
            .insert(EntityId(3), Knowledge::first(0.1, [0.0; 3], 0));
        ai.knowledge.get_mut(&EntityId(3)).unwrap().seen = true;
        ai.alertness = Alertness::Aware;
        assert_eq!(p.mode(&ai, &b), PatrolMode::Calm, "a glimpse is no reason");
        // Told, or out of sight: wary.
        ai.knowledge.get_mut(&EntityId(3)).unwrap().seen = false;
        assert_eq!(p.mode(&ai, &b), PatrolMode::Wary);
        // Known well enough to react to, unseen: it leaves the route.
        ai.knowledge.get_mut(&EntityId(3)).unwrap().knowledge = crate::ai::REACT_KNOWLEDGE;
        assert_eq!(p.mode(&ai, &b), PatrolMode::Alert);
        // A shot heard: wary (the knowledge gone).
        ai.knowledge.clear();
        ai.alertness = Alertness::Safe;
        assert_eq!(p.mode(&ai, &b), PatrolMode::Calm);
        p.hears(&b, [0.0; 3]);
        assert_eq!(p.mode(&ai, &b), PatrolMode::Wary);
        // Combat alertness (stress): alert; and the behaviour's own floor makes it wary.
        p.noise = None;
        ai.alertness = Alertness::Combat;
        assert_eq!(p.mode(&ai, &b), PatrolMode::Alert);
        ai.alertness = Alertness::Safe;
        assert_eq!(
            p.mode(
                &ai,
                &Behaviour {
                    alertness: Alertness::Aware,
                    ..b.clone()
                }
            ),
            PatrolMode::Wary
        );
        // Stress alone: wary, whatever the alertness says.
        ai.stress = 0.2;
        assert_eq!(p.mode(&ai, &b), PatrolMode::Wary);
        ai.stress = 0.0;
        // The thresholds are data: wary from safe is always wary; alert from aware searches;
        // wary only from combat is never wary below it.
        assert_eq!(
            p.mode(
                &ai,
                &Behaviour {
                    wary_at: Alertness::Safe,
                    ..b.clone()
                }
            ),
            PatrolMode::Wary
        );
        p.hears(&b, [0.0; 3]);
        assert_eq!(
            p.mode(
                &ai,
                &Behaviour {
                    alert_at: Alertness::Aware,
                    ..b.clone()
                }
            ),
            PatrolMode::Alert
        );
        p.noise = None;
        assert_eq!(
            p.mode(
                &ai,
                &Behaviour {
                    wary_at: Alertness::Combat,
                    ..b.clone()
                }
            ),
            PatrolMode::Calm,
            "never wary below combat"
        );
    }

    #[test]
    fn it_leaves_for_what_it_knows_and_not_twice_for_the_same_place() {
        let b = Behaviour::default();
        let mut p = Patrol::default();
        assert!(p.leaves(&Ai::default()).is_none(), "nothing to go by");
        let mut ai = Ai::default();
        ai.knowledge
            .insert(EntityId(5), Knowledge::first(0.3, [4.0, 1.0, -8.0], 0));
        assert_eq!(p.looks_at(&ai), Some([4.0, 1.0, -8.0]));
        assert_eq!(p.leaves(&ai), Some([4.0, 1.0, -8.0]));
        p.searched = Some([4.0, 1.0, -8.0]);
        assert!(p.leaves(&ai).is_none(), "the same place again: no");
        // The enemy known elsewhere since: yes.
        ai.knowledge.get_mut(&EntityId(5)).unwrap().last_known = [12.0, 1.0, -8.0];
        assert_eq!(p.leaves(&ai), Some([12.0, 1.0, -8.0]));
        // Without an enemy, the shot it heard.
        ai.knowledge.clear();
        assert!(p.leaves(&ai).is_none());
        p.hears(&b, [1.0, 1.5, 2.0]);
        assert_eq!(p.looks_at(&ai), Some([1.0, 1.5, 2.0]));
        assert_eq!(p.leaves(&ai), Some([1.0, 1.5, 2.0]));
    }

    #[test]
    fn a_wary_patrol_walks_at_its_pace_and_a_still_one_is_left_alone() {
        let b = Behaviour::default();
        let mut still = Input::default();
        slow(&mut still, &b);
        assert_eq!(still.pace, 1.0, "nothing moves: nothing to slow");
        let mut input = Input {
            forward: 1.0,
            ..Input::default()
        };
        slow(&mut input, &b);
        assert_eq!(input.pace, 0.5);
        let mut side = Input {
            right: -1.0,
            ..Input::default()
        };
        slow(
            &mut side,
            &Behaviour {
                wary_pace: 0.75,
                ..b.clone()
            },
        );
        assert_eq!(side.pace, 0.75);
        assert!(on_the_route(
            true,
            BehaviourMode::Patrol,
            BrainState::Patrol
        ));
        assert!(!on_the_route(
            false,
            BehaviourMode::Patrol,
            BrainState::Patrol
        ));
        assert!(!on_the_route(true, BehaviourMode::Guard, BrainState::Guard));
        assert!(!on_the_route(
            true,
            BehaviourMode::Patrol,
            BrainState::Return
        ));
    }
}
